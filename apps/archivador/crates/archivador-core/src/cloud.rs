//! The cloud accounts the user set up in Settings, which show up in the sidebar.
//!
//! Settings keeps them in `~/.config/nodalix/cloud.json`, a list of `{id, provider, name}`; each
//! one is an rclone remote called `nodalix-<id>`, mounted by the user service
//! `nodalix-cloud@<id>.service` at `~/Nube/<name>`. Archivador only reads that list, and starts
//! and stops the service. It never writes the configuration.

use std::path::{Path, PathBuf};

use serde::Deserialize;

/// The folder, in the home folder, that holds the mounts.
pub const FOLDER: &str = "Nube";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Drive,
    Onedrive,
    Dropbox,
    Iclouddrive,
    Nodalia,
}

impl Provider {
    /// The name of the icon the service is known by.
    pub fn icon(self) -> &'static str {
        match self {
            Provider::Nodalia => GENERIC_ICON,
            Provider::Drive => "nodalix-cloud-drive-symbolic",
            Provider::Onedrive => "nodalix-cloud-onedrive-symbolic",
            Provider::Dropbox => "nodalix-cloud-dropbox-symbolic",
            Provider::Iclouddrive => "nodalix-cloud-icloud-symbolic",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Provider::Nodalia => "Nodalia Cloud",
            Provider::Drive => "Google Drive",
            Provider::Onedrive => "OneDrive",
            Provider::Dropbox => "Dropbox",
            Provider::Iclouddrive => "iCloud Drive",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub id: String,
    pub provider: Provider,
    pub name: String,
}

#[derive(Deserialize)]
struct Raw {
    id: String,
    provider: Provider,
    #[serde(default)]
    name: String,
}

/// An id is part of a service name and of a command, so it is plain or nothing.
fn plain_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// A name that is safe as a folder: no slashes, and not `.` or `..`.
fn folder_name(name: &str, provider: Provider) -> String {
    let clean: String = name
        .trim()
        .chars()
        .map(|c| if c == '/' || c.is_control() { '-' } else { c })
        .collect();
    if clean.is_empty() || clean == "." || clean == ".." {
        provider.title().to_owned()
    } else {
        clean
    }
}

/// The accounts in `text`, the JSON Settings writes. An entry that does not make sense is left
/// out, and anything unreadable gives no accounts: a broken file must not keep the app from
/// opening.
pub fn parse(text: &str) -> Vec<Account> {
    let Ok(values) = serde_json::from_str::<Vec<serde_json::Value>>(text) else {
        return Vec::new();
    };
    let mut accounts: Vec<Account> = Vec::new();
    for value in values {
        let Ok(raw) = serde_json::from_value::<Raw>(value) else {
            continue;
        };
        if !plain_id(&raw.id) || accounts.iter().any(|a| a.id == raw.id) {
            continue;
        }
        let name = folder_name(&raw.name, raw.provider);
        accounts.push(Account {
            id: raw.id,
            provider: raw.provider,
            name,
        });
    }
    accounts
}

impl Account {
    /// Where the account is mounted.
    pub fn mount_point(&self, home: &Path) -> PathBuf {
        home.join(FOLDER).join(&self.name)
    }

    /// The user service that mounts it.
    pub fn unit(&self) -> String {
        format!("nodalix-cloud@{}.service", self.id)
    }
}

/// The service a folder belongs to, if it is an account's mount or something inside one, so a
/// folder pinned from the cloud can show that service's icon. A folder in `~/Nube` named after a
/// service counts too, for a mount that Settings does not list.
pub fn provider_of(accounts: &[Account], home: &Path, path: &Path) -> Option<Provider> {
    if let Some(account) = accounts
        .iter()
        .find(|a| path.starts_with(a.mount_point(home)))
    {
        return Some(account.provider);
    }
    let name = path
        .strip_prefix(home.join(FOLDER))
        .ok()?
        .components()
        .next()?;
    let name = name.as_os_str().to_string_lossy().to_lowercase();
    [
        Provider::Drive,
        Provider::Onedrive,
        Provider::Dropbox,
        Provider::Iclouddrive,
        Provider::Nodalia,
    ]
    .into_iter()
    .find(|p| name == p.title().to_lowercase())
    .or_else(|| provider_named(&name))
}

/// The service a mount's folder name speaks of, for a mount that Settings does not list and that
/// was named by hand ("iCloud", "Google Drive - work", "dropbox-2").
fn provider_named(name: &str) -> Option<Provider> {
    let name = name.to_lowercase();
    let has = |word: &str| name.contains(word);
    if has("icloud") {
        Some(Provider::Iclouddrive)
    } else if has("onedrive") {
        Some(Provider::Onedrive)
    } else if has("dropbox") {
        Some(Provider::Dropbox)
    } else if has("drive") || has("gdrive") || has("google") {
        Some(Provider::Drive)
    } else {
        None
    }
}

/// The icon of the icon-less cloud: anything in the cloud folder that no service claims.
pub const GENERIC_ICON: &str = "nodalix-cloud-symbolic";

/// The icon for a place in the cloud: its service's, or a plain cloud for something in the cloud
/// folder that no service claims. `None` for a place outside it.
pub fn icon_of(accounts: &[Account], home: &Path, path: &Path) -> Option<&'static str> {
    provider_of(accounts, home, path)
        .map(Provider::icon)
        .or_else(|| path.starts_with(home.join(FOLDER)).then_some(GENERIC_ICON))
}

/// Whether `path` is a mount point, going by the text of `/proc/self/mountinfo`.
pub fn is_mounted(mountinfo: &str, path: &Path) -> bool {
    mountinfo
        .lines()
        .filter_map(|line| line.split(' ').nth(4))
        .any(|point| unescape(point) == path.as_os_str().to_string_lossy())
}

/// The mount points, going by the text of `/proc/self/mountinfo`, whose files live on another
/// machine: network file systems and the FUSE ones that reach a server (cloud drives, SSH, GVfs).
/// Looking at a file there takes as long as the network does, and for ever if it dropped.
pub fn remote_mounts(mountinfo: &str) -> Vec<PathBuf> {
    const REMOTE: &[&str] = &[
        "nfs",
        "nfs4",
        "cifs",
        "smb3",
        "smbfs",
        "9p",
        "afs",
        "ceph",
        "glusterfs",
        "davfs",
        "lustre",
    ];
    mountinfo
        .lines()
        .filter_map(|line| {
            let (before, after) = line.split_once(" - ")?;
            let point = before.split(' ').nth(4)?;
            let kind = after.split(' ').next()?;
            let remote = REMOTE.contains(&kind)
                || kind.strip_prefix("fuse.").is_some_and(|fuse| {
                    [
                        "rclone",
                        "sshfs",
                        "gvfsd-fuse",
                        "s3fs",
                        "davfs2",
                        "curlftpfs",
                        "gcsfuse",
                    ]
                    .contains(&fuse)
                });
            remote.then(|| PathBuf::from(unescape(point)))
        })
        .collect()
}

/// Whether `path` is somewhere whose files live on another machine: inside one of `mounts` (see
/// [`remote_mounts`]), in the cloud folder, or in GVfs' folder. Reading a folder there takes as
/// long as the network does, so it must not be done on the thread that draws the window.
pub fn is_remote(mounts: &[PathBuf], home: &Path, gvfs: &Path, path: &Path) -> bool {
    path.starts_with(home.join(FOLDER))
        || path.starts_with(gvfs)
        || mounts.iter().any(|mount| path.starts_with(mount))
}

/// The kernel writes a space, a tab, a newline and a backslash in a path as `\040`, `\011`,
/// `\012` and `\134`.
fn unescape(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let octal = (bytes[i] == b'\\' && i + 3 < bytes.len())
            .then(|| std::str::from_utf8(&bytes[i + 1..i + 4]).ok())
            .flatten()
            .and_then(|digits| u8::from_str_radix(digits, 8).ok());
        match octal {
            Some(byte) => {
                out.push(byte);
                i += 4;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[test]
fn nodalia_workspace_in_sidebar() {
    let accounts = parse(r#"[{"id":"lab","provider":"nodalia","name":"Aula"}]"#);
    let path = Path::new("/home/u/Nube/Aula/informe.docx");
    assert_eq!(
        provider_of(&accounts, Path::new("/home/u"), path),
        Some(Provider::Nodalia)
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_in_the_cloud_is_known_by_its_service() {
        let home = Path::new("/home/u");
        let accounts = parse(r#"[{"id":"a1","provider":"dropbox","name":"Work"}]"#);
        let of = |p: &str| provider_of(&accounts, home, Path::new(p));
        assert_eq!(of("/home/u/Nube/Work"), Some(Provider::Dropbox));
        assert_eq!(of("/home/u/Nube/Work/Photos"), Some(Provider::Dropbox));
        assert_eq!(of("/home/u/Nube/iCloud Drive"), Some(Provider::Iclouddrive));
        assert_eq!(of("/home/u/Nube/onedrive/x"), Some(Provider::Onedrive));
        assert_eq!(of("/home/u/Documents"), None);
        assert_eq!(of("/home/u/Nube/Other"), None);
        // A mount named by hand is still known by what its name says.
        assert_eq!(of("/home/u/Nube/iCloud/Docs"), Some(Provider::Iclouddrive));
        assert_eq!(
            of("/home/u/Nube/Google Drive - work"),
            Some(Provider::Drive)
        );
        assert_eq!(of("/home/u/Nube/dropbox-2"), Some(Provider::Dropbox));
    }

    #[test]
    fn anything_in_the_cloud_folder_gets_a_cloud_and_nothing_else_does() {
        let home = Path::new("/home/u");
        let icon = |p: &str| icon_of(&[], home, Path::new(p));
        assert_eq!(icon("/home/u/Nube/Other/x"), Some(GENERIC_ICON));
        assert_eq!(
            icon("/home/u/Nube/iCloud"),
            Some("nodalix-cloud-icloud-symbolic")
        );
        assert_eq!(icon("/home/u/Documents"), None);
        assert_eq!(icon("/home/u/Nubes"), None);
    }

    #[test]
    fn reads_the_accounts_settings_writes() {
        let accounts = parse(
            r#"[{"id":"a1","provider":"drive","name":"Work"},
                {"id":"b2","provider":"iclouddrive","name":""}]"#,
        );
        assert_eq!(accounts.len(), 2);
        assert_eq!(accounts[0].provider, Provider::Drive);
        assert_eq!(accounts[0].name, "Work");
        assert_eq!(accounts[1].name, "iCloud Drive");
        assert_eq!(accounts[0].unit(), "nodalix-cloud@a1.service");
        assert_eq!(
            accounts[0].mount_point(Path::new("/home/u")),
            Path::new("/home/u/Nube/Work")
        );
    }

    #[test]
    fn leaves_out_what_does_not_make_sense() {
        let text = r#"[
            {"id":"ok","provider":"dropbox","name":"A"},
            {"id":"ok","provider":"dropbox","name":"Again"},
            {"id":"a b","provider":"dropbox","name":"Spaces"},
            {"id":"x@y","provider":"dropbox","name":"At"},
            {"id":"","provider":"dropbox","name":"Empty"},
            {"id":"p","provider":"mega","name":"Unknown"},
            {"provider":"drive"},
            7
        ]"#;
        let accounts = parse(text);
        assert_eq!(accounts.len(), 1);
        assert_eq!(accounts[0].name, "A");
        assert!(parse("not json").is_empty());
        assert!(parse("{}").is_empty());
    }

    #[test]
    fn a_name_cannot_leave_the_mount_folder() {
        let accounts = parse(
            r#"[{"id":"a","provider":"drive","name":"../../etc"},
                {"id":"b","provider":"onedrive","name":".."}]"#,
        );
        for account in &accounts {
            let point = account.mount_point(Path::new("/home/u"));
            assert_eq!(point.parent(), Some(Path::new("/home/u/Nube")));
            assert_ne!(point.file_name().unwrap(), "..");
        }
    }

    #[test]
    fn remote_mounts_are_the_ones_on_a_network() {
        let info = "36 35 98:0 / /home/u/Nube/My\\040Drive rw,nosuid - fuse.rclone remote rw\n\
                    25 1 8:1 / / rw - ext4 /dev/sda1 rw\n\
                    40 25 0:50 / /mnt/nas rw - nfs4 nas:/share rw\n\
                    41 25 0:51 / /run/user/1000/gvfs rw - fuse.gvfsd-fuse gvfsd-fuse rw\n\
                    42 25 0:52 / /mnt/usb rw - fuse.ntfs-3g /dev/sdb1 rw\n";
        assert_eq!(
            remote_mounts(info),
            [
                PathBuf::from("/home/u/Nube/My Drive"),
                PathBuf::from("/mnt/nas"),
                PathBuf::from("/run/user/1000/gvfs"),
            ]
        );
        assert!(remote_mounts("").is_empty());
    }

    #[test]
    fn a_place_on_the_network_is_remote() {
        let home = Path::new("/home/u");
        let gvfs = Path::new("/run/user/1000/gvfs");
        let mounts = [PathBuf::from("/mnt/nas")];
        let remote = |p: &str| is_remote(&mounts, home, gvfs, Path::new(p));
        assert!(remote("/home/u/Nube/iCloud Drive/Documents"));
        assert!(remote("/mnt/nas/films"));
        assert!(remote("/run/user/1000/gvfs/sftp:host=x"));
        assert!(!remote("/home/u/Documents"));
        assert!(!remote("/mnt/nas2"));
    }

    #[test]
    fn finds_mount_points() {
        let info = "36 35 98:0 / /home/u/Nube/My\\040Drive rw,nosuid - fuse.rclone remote rw\n\
                    25 1 8:1 / / rw - ext4 /dev/sda1 rw\n";
        assert!(is_mounted(info, Path::new("/home/u/Nube/My Drive")));
        assert!(is_mounted(info, Path::new("/")));
        assert!(!is_mounted(info, Path::new("/home/u/Nube")));
        assert!(!is_mounted("", Path::new("/")));
    }
}
