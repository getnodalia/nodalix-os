//! Color: the devices colord manages (screens, printers, scanners, cameras), the profile each one
//! uses and importing profiles. Measuring a screen with an instrument is not here.

use ajustes_core::color::{self as cc, Profile};
use glib::variant::ToVariant;
use nodalix_nui::ui::Ui;
use nodalix_nui::Reply;

use crate::app::{Cx, Page};
use crate::bg::{Bg, Live};
use crate::bus;
use crate::i18n::tr;
use crate::kit;

const COLORD: &str = "org.freedesktop.ColorManager";
const COLORD_PATH: &str = "/org/freedesktop/ColorManager";
const DEVICE: &str = "org.freedesktop.ColorManager.Device";
const PROFILE: &str = "org.freedesktop.ColorManager.Profile";

fn kind_icon(kind: &str) -> &'static str {
    match kind {
        "display" => "monitor",
        "printer" => "print",
        "scanner" => "image",
        "camera" | "webcam" => "camera",
        _ => "droplet",
    }
}

fn kind_name(kind: &str) -> &'static str {
    match kind {
        "display" => "Screen",
        "printer" => "Printer",
        "scanner" => "Scanner",
        "camera" | "webcam" => "Camera",
        _ => "Device",
    }
}

/// What colord says about one device.
#[derive(Clone)]
struct Device {
    path: String,
    kind: String,
    name: String,
    assigned: Vec<String>,
}

async fn read(connection: &gio::DBusConnection) -> Option<(Vec<Device>, Vec<Profile>)> {
    let paths = |reply: glib::Variant| {
        reply
            .get::<(Vec<glib::variant::ObjectPath>,)>()
            .map(|p| p.0)
    };
    let profile_paths = paths(
        bus::call(connection, COLORD, COLORD_PATH, COLORD, "GetProfiles", None)
            .await
            .ok()?,
    )
    .unwrap_or_default();
    let mut profiles = Vec::new();
    for path in profile_paths {
        let Some(all) = bus::properties(connection, COLORD, &path, PROFILE).await else {
            continue;
        };
        let text = |key: &str| {
            all.get(key)
                .and_then(|v| v.str().map(str::to_owned))
                .unwrap_or_default()
        };
        let title = text("Title");
        if title.is_empty() {
            continue;
        }
        profiles.push(Profile {
            path: path.to_string(),
            title,
            colorspace: text("Colorspace"),
        });
    }
    let device_paths = paths(
        bus::call(connection, COLORD, COLORD_PATH, COLORD, "GetDevices", None)
            .await
            .ok()?,
    )?;
    let mut devices = Vec::new();
    for path in device_paths {
        let Some(all) = bus::properties(connection, COLORD, &path, DEVICE).await else {
            continue;
        };
        let text = |key: &str| {
            all.get(key)
                .and_then(|v| v.str().map(str::to_owned))
                .unwrap_or_default()
        };
        let kind = text("Kind");
        devices.push(Device {
            path: path.to_string(),
            name: format!("{} {}", text("Vendor"), text("Model"))
                .trim()
                .to_owned(),
            assigned: all
                .get("Profiles")
                .and_then(|v| v.get::<Vec<glib::variant::ObjectPath>>())
                .unwrap_or_default()
                .into_iter()
                .map(|p| p.to_string())
                .collect(),
            kind,
        });
    }
    Some((devices, profiles))
}

#[derive(Default)]
struct State {
    /// `None` until colord was asked, then `None` if it did not answer.
    read: Option<Option<(Vec<Device>, Vec<Profile>)>>,
}

async fn load(live: &Live<State>) {
    let data = match bus::system().await {
        Some(connection) => read(&connection).await,
        None => None,
    };
    live.set(|s| s.read = Some(data));
}

/// Gives the device the profile and makes it the one it uses.
fn choose(live: &Live<State>, device: String, profile: String, assigned: bool) {
    live.run(move |live| async move {
        let Some(connection) = bus::system().await else {
            return;
        };
        let Some(profile_path) = bus::object_path(&profile) else {
            return;
        };
        let mut result = Ok(());
        if !assigned {
            result = bus::call(
                &connection,
                COLORD,
                &device,
                DEVICE,
                "AddProfile",
                Some(&("hard", &profile_path).to_variant()),
            )
            .await
            .map(|_| ());
        }
        if result.is_ok() {
            result = bus::call(
                &connection,
                COLORD,
                &device,
                DEVICE,
                "MakeProfileDefault",
                Some(&(&profile_path,).to_variant()),
            )
            .await
            .map(|_| ());
        }
        if let Err(error) = result {
            live.bg.toast(error.message().to_string());
        }
        load(&live).await;
    });
}

/// Copies a profile into the user's profile folder, where colord picks it up.
fn import(live: &Live<State>, source: std::path::PathBuf) {
    let Some(name) = source
        .file_name()
        .and_then(|n| n.to_str().map(str::to_owned))
    else {
        return;
    };
    if !cc::is_profile_file(&name) {
        live.bg.toast(tr("That is not a color profile"));
        return;
    }
    live.run(move |live| async move {
        // Copying a file blocks, so it runs on a worker thread.
        let result = gio::spawn_blocking(move || {
            let folder = glib::user_data_dir().join("icc");
            std::fs::create_dir_all(&folder)?;
            // A bare file name, never a path from the picker's text.
            let target = folder.join(std::path::Path::new(&name).file_name().unwrap_or_default());
            std::fs::copy(source, target).map(|_| ())
        })
        .await
        .unwrap_or_else(|_| Err(std::io::Error::other("the copy did not finish")));
        match result {
            Ok(()) => {
                live.bg.toast(tr("Profile imported"));
                // colord notices the new file a moment later.
                glib::timeout_future_seconds(2).await;
                load(&live).await;
            }
            Err(error) => live.bg.toast(error.to_string()),
        }
    });
}

pub struct Color {
    state: Live<State>,
    /// The chooser that is open is for a profile to import.
    asked: bool,
}

impl Color {
    pub fn new(bg: &Bg) -> Self {
        let state = Live::new(bg, State::default());
        state.run(|live| async move { load(&live).await });
        Self {
            state,
            asked: false,
        }
    }
}

impl Page for Color {
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        let look = cx.look;
        let data = self.state.get().read.clone();
        kit::group(
            ui,
            look,
            tr("Devices"),
            tr("Pick the profile each device uses"),
            |rows| match &data {
                None => {
                    rows.row("droplet", tr("Looking for devices…"), "", |ui| {
                        kit::spinner(ui, look);
                    });
                }
                Some(None) => {
                    rows.row(
                        "warning",
                        tr("The color service is not available"),
                        "",
                        |_| {},
                    );
                }
                Some(Some((devices, _))) if devices.is_empty() => {
                    rows.row("droplet", tr("No devices"), "", |_| {});
                }
                Some(Some((devices, profiles))) => {
                    for device in devices {
                        let choices = cc::choices(&device.kind, &device.assigned, profiles);
                        let title = if device.name.is_empty() {
                            tr(kind_name(&device.kind))
                        } else {
                            device.name.as_str()
                        };
                        let kind = tr(kind_name(&device.kind));
                        rows.row(kind_icon(&device.kind), title, kind, |ui| {
                            if choices.is_empty() {
                                kit::value(ui, look, tr("No profile"));
                                return;
                            }
                            let labels: Vec<&str> =
                                choices.iter().map(|(p, _)| p.title.as_str()).collect();
                            let picked =
                                kit::pick(ui, look, &device.path, title, &labels, Some(0), 260.0);
                            if let Some((profile, assigned)) = picked.and_then(|at| choices.get(at))
                            {
                                choose(
                                    &self.state,
                                    device.path.clone(),
                                    profile.path.clone(),
                                    *assigned,
                                );
                            }
                        });
                    }
                }
            },
        );
        let mut open = false;
        kit::group(ui, look, "", "", |rows| {
            open = rows
                .link(
                    "import",
                    tr("Import a profile…"),
                    tr("Add an ICC file for a screen or printer"),
                )
                .clicked();
        });
        if open {
            self.asked = true;
            cx.choose_files(
                tr("Import a profile"),
                tr("Color profiles"),
                &["application/vnd.iccprofile"],
            );
        }
    }

    fn reply(&mut self, reply: Reply, _cx: &mut Cx<'_>) {
        if !std::mem::take(&mut self.asked) {
            return;
        }
        match reply {
            Reply::Files(files) => {
                if let Some(path) = files.into_iter().next() {
                    import(&self.state, path);
                }
            }
            Reply::Failed(_, why) => self.state.bg.toast(why),
            _ => {}
        }
    }
}
