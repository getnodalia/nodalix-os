// SPDX-License-Identifier: GPL-3.0-or-later
//! The screenshot portal (`org.freedesktop.impl.portal.Screenshot`): how other programs, the
//! Screenshot app among them, ask for a picture without seeing the screens themselves.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::Command,
};

use nodalix_shell::shot::{self, Picture};
use zbus::{
    blocking::connection,
    interface,
    zvariant::{ObjectPath, OwnedValue, Value},
};

use crate::save;

const NAME: &str = "org.freedesktop.impl.portal.desktop.nodalix";
const PATH: &str = "/org/freedesktop/portal/desktop";

/// What the portal answers: done, or given up by the person.
const DONE: u32 = 0;
const LEFT: u32 = 1;
const FAILED: u32 = 2;

/// Screens side by side, as one picture.
pub fn joined(pictures: &[Picture]) -> Picture {
    let width = pictures.iter().map(|picture| picture.width).sum();
    let height = pictures
        .iter()
        .map(|picture| picture.height)
        .max()
        .unwrap_or_default();
    let mut rgba = vec![0; width as usize * height as usize * 4];
    let mut left = 0;
    for picture in pictures {
        let row = picture.width as usize * 4;
        for (line, pixels) in picture.rgba.chunks_exact(row.max(4)).enumerate() {
            let at = (line * width as usize + left) * 4;
            rgba[at..at + row].copy_from_slice(pixels);
        }
        left += picture.width as usize;
    }
    Picture {
        width,
        height,
        rgba,
    }
}

/// A file's address, with what addresses cannot hold written as numbers.
pub fn address(file: &Path) -> String {
    let mut address = String::from("file://");
    for &byte in file.as_os_str().as_encoded_bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte) {
            address.push(char::from(byte));
        } else {
            address.push_str(&format!("%{byte:02X}"));
        }
    }
    address
}

/// Where a picture waits for whoever asked for it to take it.
fn waiting_place() -> PathBuf {
    let cache = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|folder| folder.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))
        .unwrap_or_else(std::env::temp_dir);
    cache.join("nodalix/screenshots")
}

/// Takes the picture into a file: the screens whole, or what the person marks.
fn take(interactive: bool) -> Result<Option<PathBuf>, Box<dyn std::error::Error>> {
    let folder = waiting_place();
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S-%3f").to_string();
    if interactive {
        // A program of its own draws the frozen screens, and leaves with them.
        std::fs::create_dir_all(&folder)?;
        let file = folder.join(format!("{stamp}.png"));
        let asked = Command::new(std::env::current_exe()?)
            .arg("--pick")
            .arg(&file)
            .status()?;
        return Ok((asked.success() && file.is_file()).then_some(file));
    }
    let pictures: Vec<Picture> = shot::screens()?
        .into_iter()
        .map(|screen| screen.picture)
        .collect();
    let bytes = save::encode(&joined(&pictures))?;
    Ok(Some(save::write(&folder, &stamp, &bytes)?))
}

struct Screenshot;

#[interface(name = "org.freedesktop.impl.portal.Screenshot")]
impl Screenshot {
    fn screenshot(
        &self,
        _handle: ObjectPath<'_>,
        _app_id: &str,
        _parent_window: &str,
        options: HashMap<String, OwnedValue>,
    ) -> (u32, HashMap<String, OwnedValue>) {
        let interactive = options
            .get("interactive")
            .and_then(|value| value.downcast_ref::<bool>().ok())
            == Some(true);
        let mut answer = HashMap::new();
        let response = match take(interactive) {
            Ok(Some(file)) => match Value::from(address(&file)).try_to_owned() {
                Ok(uri) => {
                    answer.insert("uri".to_owned(), uri);
                    DONE
                }
                Err(error) => {
                    tracing::warn!(%error, "could not answer");
                    FAILED
                }
            },
            Ok(None) => LEFT,
            Err(error) => {
                tracing::warn!(%error, "could not take the picture");
                FAILED
            }
        };
        (response, answer)
    }

    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        2
    }
}

/// Answers on the session's bus until the session ends.
pub fn serve() -> zbus::Result<()> {
    let _connection = connection::Builder::session()?
        .serve_at(PATH, Screenshot)?
        .name(NAME)?
        .build()?;
    loop {
        std::thread::park();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screens_are_joined_side_by_side() {
        let one = Picture {
            width: 1,
            height: 2,
            rgba: vec![1; 8],
        };
        let two = Picture {
            width: 1,
            height: 1,
            rgba: vec![2; 4],
        };
        let both = joined(&[one, two]);
        assert_eq!((both.width, both.height), (2, 2));
        assert_eq!(both.rgba, [1, 1, 1, 1, 2, 2, 2, 2, 1, 1, 1, 1, 0, 0, 0, 0]);
        assert_eq!(joined(&[]).rgba, Vec::<u8>::new());
    }

    #[test]
    fn an_address_writes_spaces_and_accents_as_numbers() {
        assert_eq!(
            address(Path::new("/home/a b/é.png")),
            "file:///home/a%20b/%C3%A9.png"
        );
    }
}
