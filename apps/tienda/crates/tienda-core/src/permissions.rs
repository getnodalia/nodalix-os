//! What a Flatpak may reach outside its sandbox, read from its metadata.

/// In the order they matter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Permission {
    /// It can run programs outside the sandbox, so none of the other limits hold.
    Unrestricted,
    AllFiles,
    HomeFiles,
    /// Only these folders.
    Folders(Vec<String>),
    Devices,
    Network,
    /// The old way of drawing windows, where an app can watch the others.
    OldWindows,
    SystemServices,
}

/// Reads the `[Context]` and bus policy groups of `flatpak info --show-permissions` or of
/// `flatpak remote-info --show-metadata`.
pub fn read(metadata: &str) -> Vec<Permission> {
    let mut group = "";
    let (mut unrestricted, mut all, mut home, mut devices) = (false, false, false, false);
    let (mut network, mut x11, mut wayland, mut system) = (false, false, false, false);
    let mut folders: Vec<String> = Vec::new();
    for line in metadata.lines() {
        let line = line.trim();
        if let Some(name) = line.strip_prefix('[') {
            group = name.trim_end_matches(']');
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        // `!x` takes something away.
        let values = value
            .split(';')
            .filter(|v| !v.is_empty() && !v.starts_with('!'));
        match (group, key) {
            ("Context", "shared") => network = values.into_iter().any(|v| v == "network"),
            ("Context", "sockets") => {
                for socket in values {
                    x11 |= socket == "x11";
                    wayland |= socket == "wayland";
                    // Either bus, whole, reaches the service that starts programs outside.
                    unrestricted |= socket == "session-bus";
                    system |= socket == "system-bus";
                }
            }
            ("Context", "devices") => devices = values.into_iter().any(|v| v == "all"),
            ("Context", "filesystems") => {
                for folder in values {
                    let place = folder.split(':').next().unwrap_or(folder);
                    match place {
                        "host" | "host-os" | "host-etc" => all = true,
                        "home" | "~" => home = true,
                        _ => folders.push(place.to_string()),
                    }
                }
            }
            ("Session Bus Policy", "org.freedesktop.Flatpak") => {
                unrestricted |= value == "talk" || value == "own";
            }
            ("System Bus Policy", _) => system |= value == "talk" || value == "own",
            _ => {}
        }
    }
    let mut found = Vec::new();
    if unrestricted {
        found.push(Permission::Unrestricted);
    }
    if all {
        found.push(Permission::AllFiles);
    } else if home {
        found.push(Permission::HomeFiles);
    } else if !folders.is_empty() {
        found.push(Permission::Folders(folders));
    }
    if devices {
        found.push(Permission::Devices);
    }
    if network {
        found.push(Permission::Network);
    }
    // With Wayland too, X11 is only the fallback of a session without it.
    if x11 && !wayland {
        found.push(Permission::OldWindows);
    }
    if system {
        found.push(Permission::SystemServices);
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_that_reaches_everything_says_so_first() {
        let metadata = "[Context]\nshared=network;ipc;\nsockets=x11;pulseaudio;\ndevices=all;\n\
                        filesystems=host;xdg-download;\n\n[Session Bus Policy]\n\
                        org.freedesktop.Flatpak=talk\n\n[System Bus Policy]\n\
                        org.freedesktop.UPower=talk\n";
        assert_eq!(
            read(metadata),
            [
                Permission::Unrestricted,
                Permission::AllFiles,
                Permission::Devices,
                Permission::Network,
                Permission::OldWindows,
                Permission::SystemServices,
            ]
        );
    }

    #[test]
    fn a_contained_app_lists_only_its_folders() {
        let metadata = "[Application]\nname=org.x\n[Context]\nshared=ipc;\n\
                        sockets=wayland;fallback-x11;x11;!session-bus;\n\
                        filesystems=xdg-pictures:ro;!home;\ndevices=dri;\n";
        assert_eq!(
            read(metadata),
            [Permission::Folders(vec!["xdg-pictures".into()])]
        );
        assert!(read("").is_empty());
    }
}
