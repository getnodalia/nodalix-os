//! Nodalix Settings.

mod accelerator;
mod app;
mod bg;
mod bus;
mod cmd;
mod gs;
mod i18n;
mod installer;
mod kit;
mod nm;
mod pages;
mod search_provider;
#[cfg(test)]
mod tests;
mod thumbs;

use std::process::ExitCode;

use nodalix_nui::{Spec, Start};

const APP_ID: &str = "os.nodalix.Settings";

/// Writes a panic where it can be found afterwards: the standard error (the journal, when the
/// app starts from the launcher) and `~/.cache/nodalix/settings-crash.log`.
fn keep_panics() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let text = format!("{info}\n{}\n", std::backtrace::Backtrace::force_capture());
        let folder = glib::user_cache_dir().join("nodalix");
        use std::io::Write;
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
        // Private to the user: a backtrace can name paths and values.
        if std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&folder)
            .is_ok()
        {
            if let Ok(mut file) = std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o600)
                .open(folder.join("settings-crash.log"))
            {
                let _ = file.write_all(text.as_bytes());
            }
        }
        previous(info);
    }));
}

/// `1000x1400` as a size.
fn size(text: &str) -> Option<[f32; 2]> {
    let (w, h) = text.split_once('x')?;
    let (w, h): (u16, u16) = (w.parse().ok()?, h.parse().ok()?);
    Some([w.into(), h.into()])
}

fn main() -> ExitCode {
    keep_panics();
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--install")
    {
        return installer::run();
    }
    // The Shell's search of Settings: a small process with no window.
    if std::env::args().nth(1).as_deref() == Some("--search-provider") {
        return search_provider::run();
    }
    // `nodalix-settings wifi`, `nodalix-settings --page wifi`: the command line of
    // `gnome-control-center`, so what launches that keeps working. A name that is no page opens
    // the first one, without an error. A second launch is passed to the first one.
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let arguments = ajustes_core::pages::from_args(&args)
        .map(|page| app::argument(page.id))
        .into_iter()
        .collect();
    // `NODALIX_SETTINGS_SIZE=1000x1400` opens a taller window, to see a whole page in one
    // picture.
    let window = std::env::var("NODALIX_SETTINGS_SIZE")
        .ok()
        .and_then(|v| size(&v))
        .unwrap_or([1000.0, 700.0]);
    nodalix_nui::run_with(
        Spec {
            app_id: APP_ID,
            title: i18n::tr("Settings"),
            size: window,
            min_size: [720.0, 480.0],
        },
        Start::default(),
        arguments,
        app::Settings::new,
    )
}
