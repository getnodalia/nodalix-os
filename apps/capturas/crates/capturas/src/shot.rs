//! Taking the picture without a window, and what comes after.

use std::cell::RefCell;
use std::path::Path;
use std::process::Command;
use std::rc::Rc;
use std::time::Duration;

use capturas_core::{Mode, Moment};
use nodalix_nui::desktop;

use crate::portal::{self, Outcome};
use crate::APP_ID;

/// How long a window that was closed gets to leave the screen before the picture is taken.
const LEAVE: Duration = Duration::from_millis(450);
/// Asks the window to open again if the person cancels.
pub const BACK: &str = "--back";
/// Asks a running window to get out of the picture.
pub const AWAY: &str = "--away";
/// Says the picture could not be taken, with why after it.
pub const FAILED: &str = "--failed";

/// Where the picture goes: the person's screenshots folder, under the time it was taken.
fn store(path: &Path) -> Option<std::path::PathBuf> {
    let at = glib::DateTime::now_local().ok();
    let name = at.map_or_else(
        || "Screenshot.png".to_string(),
        |t| {
            let part = |v: i32| u32::try_from(v).unwrap_or_default();
            capturas_core::file_name(
                Moment {
                    year: t.year(),
                    month: part(t.month()),
                    day: part(t.day_of_month()),
                    hour: part(t.hour()),
                    minute: part(t.minute()),
                    second: part(t.second()),
                },
                nodalix_base::spanish(),
            )
        },
    );
    let pictures = glib::user_special_dir(glib::UserDirectory::Pictures);
    let home = glib::home_dir();
    let dir = capturas_core::folder(pictures.as_deref(), Some(&home))?;
    capturas_core::keep(path, &dir, &name)
        .map_err(|error| eprintln!("screenshot: {error}"))
        .ok()
}

fn ask_portal(mode: Mode) -> Outcome {
    let main = glib::MainLoop::new(None, false);
    let answer: Rc<RefCell<Option<Outcome>>> = Rc::default();
    let done = {
        let (answer, main) = (answer.clone(), main.clone());
        move |outcome| {
            *answer.borrow_mut() = Some(outcome);
            main.quit();
        }
    };
    portal::capture(mode, done);
    main.run();
    let outcome = answer.borrow_mut().take();
    outcome.unwrap_or(Outcome::Cancelled)
}

/// Starts this program again to show a window.
pub fn start(arguments: &[String]) {
    let started = std::env::current_exe().and_then(|exe| Command::new(exe).args(arguments).spawn());
    if let Err(error) = started {
        eprintln!("screenshot: {error}");
    }
}

/// Takes the picture, keeps it and opens the window on it.
pub fn take(mode: Mode, delay: u32, back: bool) {
    std::thread::sleep(Duration::from_secs(u64::from(delay)));
    desktop::tell_running(APP_ID, &[AWAY.to_string()]);
    std::thread::sleep(LEAVE);
    match ask_portal(mode) {
        Outcome::Taken(path) => match store(&path) {
            Some(kept) => start(&[kept.to_string_lossy().into_owned()]),
            None => start(&[format!("{FAILED}=save")]),
        },
        Outcome::Cancelled => {
            if back {
                start(&[]);
            }
        }
        Outcome::Failed(reason) => {
            // A path separator would not survive the way to a running window.
            start(&[format!("{FAILED}={}", reason.replace('/', " "))]);
        }
    }
}
