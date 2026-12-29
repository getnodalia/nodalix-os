//! The storage report: how full the disk is and what fills it, by kind, as the storage helper
//! (`/usr/lib/nodalix/storage-manager scan`) prints it. Measuring a home folder takes a while, so
//! the page asks for it in the background; this module only reads the answer.

use serde::Deserialize;

/// A read-only summary for the live installer. Disk names are display labels,
/// never arguments to an installation command. Do not retain mount paths.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drive {
    pub name: String,
    pub model: String,
    pub bytes: u64,
    pub external: bool,
    pub read_only: bool,
    pub mounted: bool,
    pub live: bool,
}

#[derive(Deserialize)]
struct Device {
    name: String,
    #[serde(rename = "type")]
    kind: String,
    size: u64,
    ro: bool,
    rm: bool,
    model: Option<String>,
    tran: Option<String>,
    mountpoints: Vec<Option<String>>,
    #[serde(default)]
    children: Vec<Device>,
}

impl Device {
    fn mounts(&self, mounted: &mut bool, live: &mut bool) {
        for path in self.mountpoints.iter().flatten().filter(|s| !s.is_empty()) {
            *mounted = true;
            *live |= std::path::Path::new(path).starts_with("/run/archiso");
        }
        for child in &self.children {
            child.mounts(mounted, live);
        }
    }
}

/// Read the tree, not just the parent. The live medium is often a partition.
pub fn drives(json: &str) -> Result<Vec<Drive>, serde_json::Error> {
    #[derive(Deserialize)]
    struct Inventory {
        blockdevices: Vec<Device>,
    }
    let tree: Inventory = serde_json::from_str(json)?;
    let mut drives = Vec::new();
    for disk in tree.blockdevices {
        let optical = disk.kind == "rom";
        if !(disk.kind == "disk" || optical)
            || disk.size == 0
            || disk.name.is_empty()
            || !disk
                .name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        {
            continue;
        }
        let (mut mounted, mut live) = (false, false);
        disk.mounts(&mut mounted, &mut live);
        // A virtual CD is the boot medium in ISO installs. Other optical
        // drives do not belong in the list of disks to review.
        if optical && !live {
            continue;
        }
        let model = disk
            .model
            .as_deref()
            .unwrap_or("")
            .trim()
            .chars()
            .filter(|c| {
                !c.is_control() && !matches!(*c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
            })
            .take(64)
            .collect();
        drives.push(Drive {
            name: disk.name,
            model,
            bytes: disk.size,
            external: !optical && (disk.rm || disk.tran.as_deref() == Some("usb")),
            read_only: optical || disk.ro,
            mounted,
            live,
        });
    }
    Ok(drives)
}

/// The kinds of thing that use space, in the order they are shown, with the icon of each.
pub const CATEGORIES: [(&str, &str); 6] = [
    ("apps", "view-app-grid-symbolic"),
    ("documents", "x-office-document-symbolic"),
    ("music", "audio-speakers-symbolic"),
    ("media", "image-x-generic-symbolic"),
    ("downloads", "folder-download-symbolic"),
    ("development", "application-x-executable-symbolic"),
];

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Volume {
    pub total: u64,
    pub used: u64,
    pub free: u64,
}

impl Volume {
    /// How full the disk is, from 0 to 1.
    pub fn fraction(&self) -> f64 {
        if self.total == 0 {
            0.0
        } else {
            (self.used as f64 / self.total as f64).clamp(0.0, 1.0)
        }
    }
}

/// One thing that takes space: a file or folder, or an application.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Item {
    pub name: String,
    /// A file or folder.
    #[serde(default)]
    pub path: String,
    /// An application's identifier.
    #[serde(default)]
    pub id: String,
    /// Where a file is, or what kind of application it is.
    #[serde(default)]
    pub detail: String,
    /// Not every kind of application can be measured.
    #[serde(default)]
    pub size: Option<u64>,
    #[serde(default)]
    pub icon: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Report {
    pub volume: Volume,
    #[serde(default)]
    pub categories: std::collections::HashMap<String, Vec<Item>>,
    #[serde(default)]
    pub totals: std::collections::HashMap<String, u64>,
    /// The measuring stopped at its limit, so the figures are a lower bound.
    #[serde(default)]
    pub partial: bool,
}

impl Report {
    pub fn parse(text: &str) -> Result<Report, serde_json::Error> {
        serde_json::from_str(text)
    }

    pub fn total(&self, category: &str) -> u64 {
        self.totals.get(category).copied().unwrap_or(0)
    }

    pub fn items(&self, category: &str) -> &[Item] {
        self.categories
            .get(category)
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    /// What the categories add up to, which is a part of what the disk holds.
    pub fn measured(&self) -> u64 {
        CATEGORIES.iter().map(|(key, _)| self.total(key)).sum()
    }

    /// The part of the disk used by something the report does not list (the system itself).
    pub fn other(&self) -> u64 {
        self.volume.used.saturating_sub(self.measured())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_media_and_nested_mounts_are_identified_without_exposing_paths() {
        let json = r#"{"blockdevices":[
          {"name":"sda","type":"disk","size":64000000000,"rm":false,"ro":false,"tran":"usb","mountpoints":[null],
           "children":[{"name":"sda1","type":"part","size":32000000000,"ro":true,"rm":false,"mountpoints":["/run/archiso/bootmnt"]}]},
          {"name":"nvme0n1","type":"disk","size":1000204886016,"rm":false,"ro":false,"model":"  NVMe\nTest  ","mountpoints":[null],
           "children":[{"name":"nvme0n1p2","type":"part","size":40,"ro":false,"rm":false,"mountpoints":[null],
            "children":[{"name":"home","type":"crypt","size":30,"ro":false,"rm":false,"mountpoints":["/run/archiso-other","/home"]}]}]},
          {"name":"vda","type":"disk","size":80,"ro":true,"rm":false,"model":null,"mountpoints":[null]}
        ]}"#;
        let disks = drives(json).unwrap();
        assert_eq!(disks.len(), 3);
        assert!(disks[0].live && disks[0].external && disks[0].mounted);
        assert!(disks[1].mounted && !disks[1].live && !disks[1].external);
        assert_eq!(disks[1].bytes, 1_000_204_886_016);
        assert_eq!(disks[1].model, "NVMeTest");
        assert!(disks[2].read_only && !disks[2].mounted);
        assert_eq!(disks[2].model, "");
    }

    #[test]
    fn an_iso_is_shown_as_boot_media_only_even_if_the_drive_is_writable() {
        let json = r#"{"blockdevices":[
          {"name":"sr0","type":"rom","size":3000000000,"ro":false,"rm":true,"mountpoints":["/run/archiso/bootmnt"]},
          {"name":"sr1","type":"rom","size":12345,"ro":true,"rm":true,"mountpoints":["/run/archiso-other"]},
          {"name":"loop0","type":"loop","size":999,"ro":true,"rm":false,"mountpoints":["/run/archiso/airootfs"]}
        ]}"#;
        let disks = drives(json).unwrap();
        assert_eq!(disks.len(), 1);
        let iso = &disks[0];
        assert_eq!(iso.name, "sr0");
        assert!(iso.live && iso.read_only && iso.mounted && !iso.external);
    }

    #[test]
    fn empty_slots_loop_devices_and_non_device_names_are_not_disks() {
        let json = r#"{"blockdevices":[
          {"name":"loop0","type":"loop","size":100,"ro":true,"rm":false,"mountpoints":[null]},
          {"name":"sdb","type":"disk","size":0,"ro":false,"rm":true,"mountpoints":[null]},
          {"name":"../sda","type":"disk","size":100,"ro":false,"rm":false,"mountpoints":[null]}
        ]}"#;
        assert!(drives(json).unwrap().is_empty());
        assert!(drives("{}").is_err());
        assert!(drives(r#"{"blockdevices":[{"type":"disk"}]}"#).is_err());
    }

    const SAMPLE: &str = r#"{"volume":{"total":1000,"used":600,"free":400},
        "categories":{"documents":[{"name":"a.pdf","path":"/h/a.pdf","detail":"/h","size":50}],
                      "apps":[{"name":"Firefox","id":"firefox.desktop","detail":"Paquete del sistema","size":null,"icon":"firefox"}]},
        "totals":{"documents":50,"apps":0,"music":10},"partial":true,"extra":1}"#;

    #[test]
    fn a_report_is_read_with_its_categories() {
        let report = Report::parse(SAMPLE).unwrap();
        assert_eq!(report.volume.total, 1000);
        assert!(report.partial);
        assert_eq!(report.items("documents")[0].name, "a.pdf");
        assert_eq!(report.items("apps")[0].size, None);
        assert!(report.items("music").is_empty());
        assert_eq!(report.total("music"), 10);
        assert_eq!(report.total("media"), 0);
    }

    #[test]
    fn what_the_categories_do_not_cover_is_other() {
        let report = Report::parse(SAMPLE).unwrap();
        assert_eq!(report.measured(), 60);
        assert_eq!(report.other(), 540);
        assert!((report.volume.fraction() - 0.6).abs() < 1e-9);
    }

    #[test]
    fn an_empty_disk_is_not_a_division_by_zero() {
        assert_eq!(Volume::default().fraction(), 0.0);
        assert!(Report::parse("nope").is_err());
    }
}
