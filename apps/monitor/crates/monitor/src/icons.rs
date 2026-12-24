//! The icon of a process: the one of the application it belongs to, found from its name or
//! command line among the installed applications. The applications are read once, off the
//! window, and each process name is looked up once, so a refresh never searches again.

use std::collections::HashMap;
use std::sync::mpsc;

use gio::prelude::*;
use nodalix_icons::Icons;
use nodalix_nui::theme::Look;
use nodalix_nui::ui::{Context, Rect, Ui};
use nodalix_nui::widgets;

/// A kernel thread or a system helper: no application owns it.
const SYSTEM: &str = "settings";
/// A program that is not an installed application.
const PROGRAM: &str = "window";

/// A shell or other program that lives in a terminal.
const TERMINAL: &str = "terminal";
/// A service: something the system runs on its own, for no one in particular.
const SERVICE: &str = "run";

/// The icon of a process no application owns, by what kind of program it looks like.
pub fn generic(name: &str, cmdline: &str, user: &str) -> &'static str {
    if cmdline.is_empty() {
        return SYSTEM;
    }
    let program = cmdline
        .split_whitespace()
        .next()
        .and_then(|first| first.rsplit('/').next())
        .unwrap_or(name)
        .trim_start_matches('-');
    if matches!(
        program,
        "bash" | "zsh" | "fish" | "sh" | "dash" | "nu" | "tmux" | "screen" | "sudo" | "ssh"
    ) {
        return TERMINAL;
    }
    // Daemons by convention end in `d` (systemd, dbus-daemon, sshd), and the system's own users
    // run services, not what a person opened.
    if user == "root" || program.ends_with('d') && program.len() > 3 || program.ends_with("daemon")
    {
        return SERVICE;
    }
    PROGRAM
}

/// The names a process may be known by among desktop files, most likely first: the command's
/// file name, then the process name, each also without a `-bin` / `.real` style suffix.
pub fn candidates(name: &str, cmdline: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |text: &str| {
        let text = text.trim().to_lowercase();
        if text.is_empty() || out.contains(&text) {
            return;
        }
        for suffix in ["-bin", ".real", "-wrapped", ".bin"] {
            if let Some(stripped) = text.strip_suffix(suffix) {
                if !stripped.is_empty() && !out.contains(&stripped.to_owned()) {
                    out.push(stripped.to_owned());
                }
            }
        }
        out.push(text);
    };
    // The first word of the command line, without its folders; an interpreter runs a script, so
    // the script's name is the second word then.
    let mut words = cmdline.split_whitespace();
    if let Some(first) = words.next() {
        let program = first.rsplit('/').next().unwrap_or(first);
        let interpreter = program.starts_with("python")
            || matches!(program, "sh" | "bash" | "node" | "perl" | "ruby" | "java");
        if interpreter {
            if let Some(script) = words.find(|w| !w.starts_with('-')) {
                push(script.rsplit('/').next().unwrap_or(script));
            }
        }
        push(program);
    }
    push(name);
    out
}

/// Keys an application can be found by: its name, its desktop id (the last part of a
/// reverse-domain one, then the whole) and its command's file name.
fn keys_for(name: &str, id: Option<&str>, exe: Option<&std::path::Path>) -> Vec<String> {
    let mut keys = vec![name.to_lowercase()];
    if let Some(id) = id {
        let id = id.trim_end_matches(".desktop").to_lowercase();
        if let Some(last) = id.rsplit('.').next() {
            keys.push(last.to_owned());
        }
        keys.push(id);
    }
    if let Some(file) = exe.and_then(|e| e.file_name()).and_then(|n| n.to_str()) {
        keys.push(file.to_lowercase());
    }
    keys
}

/// Every installed application by those keys, with the name or file of its icon.
fn index() -> HashMap<String, String> {
    let mut map = HashMap::new();
    for app in gio::AppInfo::all() {
        let Some(icon) = app.icon().and_then(|i| icon_name(&i)) else {
            continue;
        };
        // An entry without an `Exec` line has no executable: asking for it returns NULL, which
        // the bindings turn into a crash. Such an entry cannot own a process anyway.
        if app.commandline().is_none() {
            continue;
        }
        let id = app.id();
        let exe = app.executable();
        for key in keys_for(&app.name(), id.as_deref(), Some(&exe)) {
            map.entry(key).or_insert_with(|| icon.clone());
        }
    }
    map
}

/// What to look for in the icon theme, or the file the entry names.
fn icon_name(icon: &gio::Icon) -> Option<String> {
    if let Some(themed) = icon.downcast_ref::<gio::ThemedIcon>() {
        return themed.names().first().map(ToString::to_string);
    }
    let file = icon.downcast_ref::<gio::FileIcon>()?.file().path()?;
    Some(file.to_string_lossy().into_owned())
}

/// The icons of the process table.
pub struct ProcessIcons {
    icons: Option<Icons>,
    reading: Option<mpsc::Receiver<HashMap<String, String>>>,
    apps: HashMap<String, String>,
    /// The application's icon for each process name already looked up.
    found: HashMap<String, Option<String>>,
}

impl ProcessIcons {
    /// Only the generic pictures, for tests.
    pub fn plain() -> Self {
        Self {
            icons: None,
            reading: None,
            apps: HashMap::new(),
            found: HashMap::new(),
        }
    }

    /// Reads the installed applications off the window.
    pub fn new(ctx: Context) -> Self {
        let (tell, reading) = mpsc::channel();
        let repaint = ctx.clone();
        std::thread::spawn(move || {
            if tell.send(index()).is_ok() {
                repaint.request_repaint();
            }
        });
        Self {
            icons: Some(Icons::new(ctx)),
            reading: Some(reading),
            ..Self::plain()
        }
    }

    /// Draws the icon of a process in `rect`.
    pub fn paint(
        &mut self,
        ui: &Ui,
        look: &Look,
        rect: Rect,
        name: &str,
        cmdline: &str,
        user: &str,
    ) {
        if let Some(apps) = self.reading.as_ref().and_then(|r| r.try_recv().ok()) {
            self.apps = apps;
            self.reading = None;
            self.found.clear();
        }
        let apps = &self.apps;
        let app = self.found.entry(name.to_string()).or_insert_with(|| {
            candidates(name, cmdline)
                .iter()
                .find_map(|c| apps.get(c).cloned())
        });
        if let (Some(app), Some(icons)) = (app.as_ref(), self.icons.as_mut()) {
            if icons.paint(ui, rect, app) {
                return;
            }
        }
        widgets::icon(
            ui,
            rect.shrink(2.0),
            generic(name, cmdline, user),
            look.quiet(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_comes_before_the_truncated_process_name() {
        let c = candidates("firefox-bi", "/usr/lib/firefox/firefox-bin --new-window");
        assert_eq!(c[0], "firefox");
        assert!(c.contains(&"firefox-bin".to_owned()));
        assert!(c.contains(&"firefox-bi".to_owned()));
    }

    #[test]
    fn a_script_is_named_by_the_script_not_the_interpreter() {
        let c = candidates(
            "python3",
            "/usr/bin/python3 -u /usr/bin/nodalix-updater --x",
        );
        assert_eq!(c[0], "nodalix-updater");
    }

    #[test]
    fn a_process_without_an_application_gets_the_icon_of_its_kind() {
        assert_eq!(generic("kworker/0:1", "", "root"), SYSTEM);
        assert_eq!(generic("bash", "-bash", "daniel"), TERMINAL);
        assert_eq!(generic("sshd", "/usr/bin/sshd -D", "daniel"), SERVICE);
        assert_eq!(generic("Xorg", "/usr/lib/Xorg", "root"), SERVICE);
        assert_eq!(generic("mytool", "/opt/mytool/mytool", "daniel"), PROGRAM);
        // A word that merely ends in `d` and is short is a program, not a daemon.
        assert_eq!(generic("od", "/usr/bin/od", "daniel"), PROGRAM);
    }

    #[test]
    fn a_kernel_thread_has_only_its_name() {
        assert_eq!(candidates("kworker/0:1", ""), ["kworker/0:1"]);
    }

    #[test]
    fn an_application_is_found_by_its_name_id_and_command() {
        let keys = keys_for(
            "Brújula",
            Some("os.nodalix.Brujula.desktop"),
            Some(std::path::Path::new("/usr/bin/nodalix-brujula")),
        );
        assert_eq!(
            keys,
            [
                "brújula",
                "brujula",
                "os.nodalix.brujula",
                "nodalix-brujula"
            ]
        );
    }

    #[test]
    fn an_application_without_an_id_or_command_has_only_its_name() {
        assert_eq!(keys_for("Tool", None, None), ["tool"]);
    }
}
