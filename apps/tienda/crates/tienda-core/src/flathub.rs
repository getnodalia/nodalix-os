//! Where flatpak keeps Flathub's catalogue, and what to run when it is not there yet.

use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use flate2::bufread::GzDecoder;

pub const REMOTE: &str = "flathub";
pub const REPOSITORY: &str = "https://dl.flathub.org/repo/flathub.flatpakrepo";

/// The catalogue of one installation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Appstream {
    pub file: PathBuf,
    pub icons: PathBuf,
}

/// The newest catalogue of the user's and the system's installations.
pub fn find(user_data: &Path, system: &Path) -> Option<Appstream> {
    let arch = std::env::consts::ARCH;
    let mut found: Vec<(SystemTime, Appstream)> = [user_data.join("flatpak"), system.to_path_buf()]
        .into_iter()
        .filter_map(|root| {
            let active = root
                .join("appstream")
                .join(REMOTE)
                .join(arch)
                .join("active");
            let file = ["appstream.xml.gz", "appstream.xml"]
                .iter()
                .map(|name| active.join(name))
                .find(|p| p.is_file())?;
            let changed = file.metadata().and_then(|m| m.modified()).ok()?;
            let icons = active.join("icons").join("128x128");
            Some((changed, Appstream { file, icons }))
        })
        .collect();
    found.sort_by_key(|(changed, _)| *changed);
    found.pop().map(|(_, appstream)| appstream)
}

/// The catalogue's text, unpacked while it is read.
pub fn open(appstream: &Appstream) -> std::io::Result<Box<dyn BufRead>> {
    let file = BufReader::new(File::open(&appstream.file)?);
    Ok(if appstream.file.extension().is_some_and(|e| e == "gz") {
        Box::new(BufReader::new(GzDecoder::new(file)))
    } else {
        Box::new(file)
    })
}

/// Whether `flatpak remotes --user --columns=name` names Flathub.
pub fn lists_flathub(remotes: &str) -> bool {
    remotes.lines().any(|line| line.trim() == REMOTE)
}

/// The commands that give the user's installation Flathub and its catalogue. Neither needs an
/// administrator, and both do nothing when already done.
pub fn setup() -> [Vec<&'static str>; 2] {
    [
        vec![
            "flatpak",
            "remote-add",
            "--user",
            "--if-not-exists",
            REMOTE,
            REPOSITORY,
        ],
        vec!["flatpak", "update", "--user", "--appstream", REMOTE],
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn finds_and_unpacks_the_catalogue() {
        let root = std::env::temp_dir().join(format!("tienda-flathub-{}", std::process::id()));
        let active = root
            .join("user/flatpak/appstream/flathub")
            .join(std::env::consts::ARCH)
            .join("active");
        std::fs::create_dir_all(&active).expect("folders");
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(b"<components/>").expect("gzip");
        std::fs::write(active.join("appstream.xml.gz"), gz.finish().expect("gzip"))
            .expect("catalogue");
        let found = find(&root.join("user"), &root.join("system")).expect("found");
        assert!(found.icons.ends_with("active/icons/128x128"));
        let mut text = String::new();
        open(&found)
            .expect("open")
            .read_to_string(&mut text)
            .expect("read");
        assert_eq!(text, "<components/>");
        std::fs::remove_dir_all(root).expect("clean");
    }

    #[test]
    fn knows_whether_flathub_is_there() {
        assert!(lists_flathub("fedora\nflathub\n"));
        assert!(!lists_flathub("flathub-beta\n"));
    }
}
