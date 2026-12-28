// SPDX-License-Identifier: GPL-3.0-or-later
//! The picture as a file: its name, its folder and its bytes.

use std::{
    io::Write,
    path::{Path, PathBuf},
    process::Command,
};

use nodalix_shell::shot::Picture;

/// `Screenshot from 2026-12-19 01-30-05`, or its Spanish form: the names the Screenshot app
/// gives. No colons, so that the file can go anywhere.
pub fn name(spanish: bool, stamp: &str) -> String {
    if spanish {
        format!("Captura de pantalla del {stamp}")
    } else {
        format!("Screenshot from {stamp}")
    }
}

/// The folder for screenshots, inside the person's pictures.
pub fn folder() -> PathBuf {
    let home = std::env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from);
    let pictures = Command::new("xdg-user-dir")
        .arg("PICTURES")
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| PathBuf::from(String::from_utf8_lossy(&output.stdout).trim()))
        // With none chosen it answers the home folder itself.
        .filter(|folder| folder.is_absolute() && *folder != home)
        .unwrap_or_else(|| home.join("Pictures"));
    pictures.join("Screenshots")
}

/// The picture as the bytes of a PNG.
pub fn encode(picture: &Picture) -> Result<Vec<u8>, png::EncodingError> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, picture.width, picture.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    // Quick to make: the person is waiting.
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(&picture.rgba)?;
    writer.finish()?;
    Ok(bytes)
}

/// Writes the file under its name, or with a number after it: nothing is ever written over.
pub fn write(folder: &Path, name: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(folder)?;
    for number in 1..1000 {
        let file = if number == 1 {
            folder.join(format!("{name}.png"))
        } else {
            folder.join(format!("{name} ({number}).png"))
        };
        match std::fs::File::create_new(&file) {
            Ok(mut made) => {
                made.write_all(bytes)?;
                return Ok(file);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(std::io::Error::other(
        "too many pictures of the same moment",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_is_the_one_the_screenshot_app_gives() {
        assert_eq!(
            name(true, "2026-12-09 01-05-07"),
            "Captura de pantalla del 2026-12-09 01-05-07"
        );
        assert_eq!(
            name(false, "2026-12-09 01-05-07"),
            "Screenshot from 2026-12-09 01-05-07"
        );
    }

    #[test]
    fn nothing_is_written_over() {
        let folder = std::env::temp_dir().join(format!("nodalix-capture-{}", std::process::id()));
        let first = write(&folder, "a", b"one").expect("written");
        let second = write(&folder, "a", b"two").expect("written");
        assert_eq!(first, folder.join("a.png"));
        assert_eq!(second, folder.join("a (2).png"));
        assert_eq!(std::fs::read(first).expect("kept"), b"one");
        std::fs::remove_dir_all(folder).expect("cleaned up");
    }

    #[test]
    fn the_picture_is_a_png() {
        let picture = Picture {
            width: 1,
            height: 1,
            rgba: vec![1, 2, 3, 255],
        };
        let bytes = encode(&picture).expect("encoded");
        assert_eq!(&bytes[..4], b"\x89PNG");
    }
}
