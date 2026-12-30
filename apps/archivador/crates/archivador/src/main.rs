// SPDX-License-Identifier: GPL-3.0-or-later
//! Archivador, the Nodalix file manager. One process, one window: the desktop's two requests
//! (choose a file, show a folder) come to services without a window, which start these.

mod actions;
mod app;
mod choose;
mod external;
mod fileicons;
mod folders;
mod giothread;
mod i18n;
mod icons;
mod locale;
mod ops;
mod pane;
mod pictures;
mod platform;
mod portal;
mod selection;
mod service;
mod sheets;
mod sidebar;
mod system;
mod thumbnailers;
mod thumbs;
mod views;
mod widget;

use std::io::Read;
use std::path::PathBuf;
use std::process::ExitCode;

use archivador_core::launch::{self, Target};
use nodalix_nui::{Spec, Start};

use crate::app::{Archivador, Launch};

pub const APP_ID: &str = "os.nodalix.Archivador";

/// One window, showing what `launch` says.
fn window(launch: &Launch) -> ExitCode {
    open_window(launch, false)
}

fn open_window(launch: &Launch, ask_empty: bool) -> ExitCode {
    let argument = match serde_json::to_string(launch) {
        Ok(text) => text,
        Err(error) => {
            eprintln!("nodalix-archivador: {error}");
            return ExitCode::FAILURE;
        }
    };
    let choosing = launch.choose.is_some();
    let spec = Spec {
        app_id: if choosing {
            "os.nodalix.Archivador.Portal"
        } else {
            APP_ID
        },
        title: if i18n::tr("Files") == "Files" {
            "Files"
        } else {
            "Archivos"
        },
        size: if choosing {
            [960.0, 640.0]
        } else {
            [1100.0, 720.0]
        },
        min_size: [560.0, 400.0],
    };
    let start = Start {
        apart: true,
        ..Start::default()
    };
    let mut args = vec![argument];
    if ask_empty {
        args.push("--confirm-empty-trash".into());
    }
    nodalix_nui::run_with(spec, start, args, Archivador::new)
}

/// The windows of a command line: the first is this process, the rest get their own.
fn command_line(arguments: &[String]) -> ExitCode {
    let command = launch::parse(arguments);
    for option in &command.unknown {
        eprintln!("nodalix-archivador: {option} is not known, left alone");
    }
    if command.quit {
        external::quit();
        return ExitCode::SUCCESS;
    }
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
    let targets: Vec<Target> = command
        .locations
        .iter()
        .filter_map(|l| launch::target(l, &cwd))
        .collect();
    let selected: Vec<PathBuf> = command
        .select
        .iter()
        .filter_map(|s| launch::target(s, &cwd))
        .filter_map(|t| match t {
            Target::Path(path) => Some(path),
            _ => None,
        })
        .collect();
    let mut windows = external::locations(targets, selected).into_iter();
    let first = windows.next().unwrap_or_default();
    for other in windows {
        if let Some(arguments) = service::window_arguments(&other) {
            if let Some((program, rest)) = arguments.split_first() {
                if let Err(error) = system::spawn(std::process::Command::new(program).args(rest)) {
                    eprintln!("nodalix-archivador: {error}");
                }
            }
        }
    }
    window(&first)
}

fn main() -> ExitCode {
    // First of all: it is not safe once there are threads.
    locale::use_the_persons();
    let arguments: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    match arguments.first().map(String::as_str) {
        // The file chooser the desktop asks for, started by D-Bus: see `portal`.
        Some("--portal") => portal::run(),
        Some(mode @ ("--widget-recent" | "--widget-library")) if arguments.len() == 1 => {
            let paths = widget::documents(
                &system::recent_list(),
                if mode == "--widget-recent" { 3 } else { 32 },
            );
            println!("{}", serde_json::json!(paths));
            ExitCode::SUCCESS
        }
        Some("--confirm-empty-trash") if arguments.len() == 1 => {
            let Some(trash) = external::locations(vec![Target::Trash], Vec::new()).pop() else {
                return ExitCode::FAILURE;
            };
            open_window(&trash, true)
        }
        // "Show in folder", started by D-Bus: see `external`.
        Some("--gapplication-service") => external::run(),
        // One of the chooser's dialogs, with its question on the standard input.
        Some("--choose") => {
            let mut text = String::new();
            let question = std::io::stdin()
                .read_to_string(&mut text)
                .map_err(|e| e.to_string())
                .and_then(|_| serde_json::from_str(&text).map_err(|e| e.to_string()));
            match question {
                Ok(question) => window(&Launch {
                    choose: Some(question),
                    ..Launch::default()
                }),
                Err(error) => {
                    eprintln!("nodalix-archivador: {error}");
                    ExitCode::FAILURE
                }
            }
        }
        Some("--launch") => {
            let launch = arguments
                .get(1)
                .and_then(|text| serde_json::from_str(text).ok());
            window(&launch.unwrap_or_default())
        }
        _ => command_line(&arguments),
    }
}
