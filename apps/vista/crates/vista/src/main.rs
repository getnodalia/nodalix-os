//! Nodalix Vista: the viewer for photos, PDFs, video, audio and text, and the window Archivador
//! opens with the space bar.

mod app;
mod document;
mod fsutil;
mod i18n;
mod markup;
mod media;
mod pdf;
mod photo;
mod picture;
mod pixels;
#[cfg(test)]
mod tests;
mod thumbs;

use std::path::PathBuf;
use std::process::ExitCode;

use archivador_core::launch::{target, Target};
use nodalix_nui::{Spec, Start};

pub const APP_ID: &str = "os.nodalix.Vista";
pub const SIZE: [f32; 2] = [1000.0, 720.0];
pub const MIN_SIZE: [f32; 2] = [480.0, 320.0];

fn main() -> ExitCode {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
    let arguments: Vec<String> = std::env::args_os()
        .skip(1)
        // `--` ends the options; it is not a file.
        .filter(|a| a.as_encoded_bytes() != b"--")
        .filter_map(|a| match target(&a.to_string_lossy(), &cwd)? {
            Target::Path(path) => path.into_os_string().into_string().ok(),
            _ => None,
        })
        .collect();
    nodalix_nui::run_with(
        Spec {
            app_id: APP_ID,
            title: i18n::tr("Preview"),
            size: SIZE,
            min_size: MIN_SIZE,
        },
        Start::default(),
        arguments,
        app::Vista::new,
    )
}
