// SPDX-License-Identifier: GPL-3.0-or-later
//! Snapshot providers for the desktop. Never access a repository, launch a
//! program or sample the driver on the Wayland event thread.
use super::model::Profile;
use nodalix_shell::apps;
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Hour {
    pub time: String,
    pub temperature: String,
    pub icon: String,
}

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Weather {
    pub name: String,
    pub description: String,
    pub note: String,
    pub hours: Vec<Hour>,
}

fn text(field: &serde_json::Value) -> String {
    field
        .as_str()
        .unwrap_or("")
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(64)
        .collect()
}

fn forecast(data: &[u8]) -> Weather {
    let mut out = Weather::default();
    let Ok(data) = serde_json::from_slice::<serde_json::Value>(data) else {
        return out;
    };
    if data["status"] != "ok" {
        out.note = match data["status"].as_str() {
            Some("empty") => "Elige una ciudad en Tiempo",
            Some("off") => "Servicio desactivado",
            _ => "Previsión no disponible",
        }
        .into();
        return out;
    }
    out.name = text(&data["name"]);
    out.note = text(&data["note"]);
    if let Some(hours) = data["hours"].as_array() {
        for value in hours.iter().take(5) {
            let hour = Hour {
                time: text(&value["time"]),
                temperature: text(&value["temperature"]),
                icon: text(&value["icon"]),
            };
            if hour.time.is_empty() || hour.temperature.is_empty() {
                continue;
            }
            if out.hours.is_empty() {
                out.description = text(&value["description"]);
            }
            out.hours.push(hour);
        }
    }
    out
}

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Project {
    pub dir: PathBuf,
    pub branch: String,
}

pub(super) fn head(dir: &Path) -> Option<(std::time::SystemTime, Project)> {
    // Do not execute git hooks, resolve refs outside the checkout or start
    // external file monitors just to get a branch name.
    let git = dir.join(".git");
    let file = git.join("HEAD");
    if dir.to_str().is_none() || dir.is_symlink() || git.is_symlink() || file.is_symlink() {
        return None;
    }
    let meta = file.metadata().ok()?;
    if meta.len() > 4096 || !meta.is_file() {
        return None;
    }
    let content = fs::read_to_string(file).ok()?;
    let value = content.trim();
    let branch = if let Some(name) = value.strip_prefix("ref: refs/heads/") {
        if name.is_empty() || name.chars().any(char::is_control) {
            return None;
        }
        name.to_owned()
    } else if matches!(value.len(), 40 | 64) && value.bytes().all(|b| b.is_ascii_hexdigit()) {
        format!("HEAD · {}", &value[..8])
    } else {
        return None;
    };
    let date = git
        .join("index")
        .symlink_metadata()
        .and_then(|m| m.modified())
        .or_else(|_| meta.modified())
        .ok()?;
    Some((
        date,
        Project {
            dir: dir.into(),
            branch,
        },
    ))
}

fn projects(home: &Path) -> Vec<Project> {
    let mut found = Vec::new();
    for folder in [
        "Proyectos",
        "Projects",
        "Code",
        "Código",
        "Dev",
        "Desarrollo",
        "GitHub",
        "src",
        "Documents/GitHub",
        "Documentos/GitHub",
        "",
    ] {
        let root = home.join(folder);
        if root.is_symlink() {
            continue;
        }
        if let Some(project) = head(&root) {
            found.push(project);
        }
        let Ok(dirs) = root.read_dir() else { continue };
        for dir in dirs.flatten().take(128) {
            if dir.file_name().to_string_lossy().starts_with('.')
                || !dir.file_type().is_ok_and(|t| t.is_dir())
            {
                continue;
            }
            if let Some(project) = head(&dir.path()) {
                found.push(project);
            }
        }
    }
    found.sort_by(|(time, a), (other, b)| other.cmp(time).then(a.dir.cmp(&b.dir)));
    found.dedup_by(|a, b| a.1.dir == b.1.dir);
    found
        .into_iter()
        .take(6)
        .map(|(_, project)| project)
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Gpu {
    pub label: String,
    pub busy: Option<u32>,
    pub vram: Option<(u64, u64)>,
    pub mhz: Option<u32>,
}

fn nvidia(csv: &str) -> Option<Gpu> {
    csv.lines()
        .filter_map(|line| {
            let mut fields = line.rsplitn(5, ',').map(str::trim);
            let mhz = fields.next()?.parse().ok();
            let total = fields.next()?.parse::<u64>().ok();
            let used = fields.next()?.parse::<u64>().ok();
            let busy = fields.next()?.parse::<u32>().ok().filter(|p| *p <= 100);
            let label = fields.next()?.to_owned();
            let vram = used
                .zip(total)
                .filter(|(used, total)| *total > 0 && used <= total);
            (!label.is_empty() && (busy.is_some() || mhz.is_some() || vram.is_some())).then_some(
                Gpu {
                    label,
                    busy,
                    vram,
                    mhz,
                },
            )
        })
        .max_by_key(|gpu| gpu.busy)
}

fn drm(root: &Path) -> Option<Gpu> {
    root.read_dir()
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let index = name.to_str()?.strip_prefix("card")?;
            if index.is_empty() || !index.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let card = entry.path();
            let dev = card.join("device");
            let value = |name: &str| {
                fs::read_to_string(dev.join(name))
                    .ok()?
                    .trim()
                    .parse::<u64>()
                    .ok()
            };
            let label = match fs::read_to_string(dev.join("vendor")).ok()?.trim() {
                "0x1002" => "AMD Radeon",
                "0x8086" => "Intel Graphics",
                "0x10de" => "NVIDIA",
                _ => "GPU",
            }
            .to_owned();
            let busy = value("gpu_busy_percent")
                .filter(|p| *p <= 100)
                .map(|p| p as u32);
            let vram = value("mem_info_vram_used")
                .zip(value("mem_info_vram_total"))
                .filter(|(used, total)| used <= total && *total >= 1 << 20)
                .map(|(used, total)| (used >> 20, total >> 20));
            let mhz = ["gt_cur_freq_mhz", "gt/gt0/rps_cur_freq_mhz"]
                .iter()
                .find_map(|file| {
                    fs::read_to_string(card.join(file))
                        .ok()?
                        .trim()
                        .parse()
                        .ok()
                });
            (busy.is_some() || mhz.is_some() || vram.is_some()).then_some(Gpu {
                label,
                busy,
                vram,
                mhz,
            })
        })
        .max_by_key(|gpu| gpu.busy)
}

// Only known, small, non-interactive queries. A stalled provider cannot pin a
// worker indefinitely, and a full output pipe also triggers the deadline.
pub(super) fn query(command: &str, args: &[&str], seconds: u64) -> Option<Vec<u8>> {
    let mut process = Command::new(command)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let start = Instant::now();
    loop {
        match process.try_wait() {
            Ok(Some(status)) => {
                if !status.success() {
                    return None;
                }
                let mut bytes = Vec::new();
                process
                    .stdout
                    .take()?
                    .take(32769)
                    .read_to_end(&mut bytes)
                    .ok()?;
                return (bytes.len() <= 32768).then_some(bytes);
            }
            Ok(None) if start.elapsed() < Duration::from_secs(seconds) => {
                std::thread::sleep(Duration::from_millis(40))
            }
            _ => {
                let _ = process.kill();
                let _ = process.wait();
                return None;
            }
        }
    }
}

fn gpu() -> Option<Gpu> {
    if Path::new("/proc/driver/nvidia/gpus").is_dir()
        && let Some(csv) = query(
            "/usr/bin/nvidia-smi",
            &[
                "--query-gpu=name,utilization.gpu,memory.used,memory.total,clocks.current.graphics",
                "--format=csv,noheader,nounits",
            ],
            2,
        )
        && let Some(sample) = nvidia(&String::from_utf8_lossy(&csv))
    {
        return Some(sample);
    }
    drm(Path::new("/sys/class/drm"))
}

fn recent() -> Vec<PathBuf> {
    let pref = query(
        "gsettings",
        &["get", "org.gnome.desktop.privacy", "remember-recent-files"],
        2,
    );
    if pref
        .as_deref()
        .is_none_or(|value| value.trim_ascii() != b"true")
    {
        return vec![];
    }
    let Some(bytes) = query("nodalix-archivador", &["--widget-library"], 4) else {
        return vec![];
    };
    serde_json::from_slice::<Vec<PathBuf>>(&bytes)
        .unwrap_or_default()
        .into_iter()
        .filter(|p| p.is_absolute())
        .take(32)
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    pub id: String,
    pub name: String,
    pub icon: String,
    pub exec: Vec<String>,
    pub slot: super::projects::Slot,
    pub group: String,
    pub actions: Vec<(String, Vec<String>)>,
}

fn actions(desktop: &str, lang: &str) -> Vec<(String, Vec<String>)> {
    let mut sections =
        std::collections::HashMap::<&str, std::collections::HashMap<&str, &str>>::new();
    let mut section = "";
    for line in desktop.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            section = name;
        } else if let Some((key, value)) = line.split_once('=') {
            sections
                .entry(section)
                .or_default()
                .insert(key.trim(), value.trim());
        }
    }
    let Some(keys) = sections.get("Desktop Entry").and_then(|d| d.get("Actions")) else {
        return vec![];
    };
    let key = format!(
        "Name[{}]",
        lang.split(['_', '.', '@']).next().unwrap_or_default()
    );
    keys.split(';')
        .filter(|s| !s.is_empty())
        .filter_map(|action| {
            let values = sections.get(format!("Desktop Action {action}").as_str())?;
            let title = values.get(key.as_str()).or_else(|| values.get("Name"))?;
            let cmd = apps::arguments(values.get("Exec")?);
            (!cmd.is_empty() && !title.is_empty()).then(|| (title.to_string(), cmd))
        })
        .take(8)
        .collect()
}

pub(super) fn catalog() -> Vec<Program> {
    let dirs = apps::data_dirs(|key| std::env::var(key).ok());
    let lang = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .find_map(|key| std::env::var(key).ok().filter(|s| !s.is_empty()))
        .unwrap_or_default();
    apps::scan_with(&dirs, &lang, |app, text| {
        let actions = actions(text, &lang);
        Program {
            id: app.id,
            name: app.name,
            icon: app.icon.unwrap_or_default(),
            group: app.folder.into(),
            slot: super::projects::Slot::parse(text, &app.exec),
            exec: app.exec,
            actions,
        }
    })
}

#[derive(Default)]
pub struct Data {
    pub apps: Vec<Program>,
    pub players: crate::media::WidgetPlayers,
    pub weather: Weather,
    pub gpu: Option<Gpu>,
    pub files: Vec<PathBuf>,
    pub projects: Vec<Project>,
}

impl Data {
    pub fn shelf(&self, profile: Profile) -> Vec<&Program> {
        let groups = match profile {
            Profile::Today => ["Utilidades", "Organización", "Música", "Internet"],
            Profile::Work => ["Desarrollo", "Organización", "Ciencia", "Internet"],
            Profile::Play => ["Juegos", "Música", "Imagen y vídeo", "Sistema"],
        };
        let mut out = Vec::new();
        for group in groups {
            for program in self.apps.iter().filter(|app| app.group == group) {
                out.push(program);
                if out.len() == 8 {
                    return out;
                }
            }
        }
        out
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Feed {
    Catalog,
    Weather,
    Gpu,
    Recent,
    Git,
    Players,
}

pub enum Reply {
    Catalog(Vec<Program>),
    Weather(Weather),
    Gpu(Option<Gpu>),
    Recent(Vec<PathBuf>),
    Git(Vec<Project>),
    Players(crate::media::WidgetPlayers),
}

impl Feed {
    pub fn read(
        self,
        transport: Option<crate::media::WidgetCommand>,
        services: Vec<&'static str>,
    ) -> Reply {
        match self {
            Self::Catalog => Reply::Catalog(catalog()),
            Self::Weather => Reply::Weather(
                query("nodalix-weather", &["--clock"], 12)
                    .map(|bytes| forecast(&bytes))
                    .unwrap_or_default(),
            ),
            Self::Gpu => Reply::Gpu(gpu()),
            Self::Recent => Reply::Recent(recent()),
            Self::Players => Reply::Players(crate::media::widget_players(services, transport)),
            Self::Git => Reply::Git(
                std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .filter(|home| home.is_absolute())
                    .map(|home| projects(&home))
                    .unwrap_or_default(),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "nodalix-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&path).unwrap();
        path
    }

    #[test]
    fn forecast_requires_actual_hours_and_keeps_service_states() {
        assert_eq!(forecast(b"{"), Weather::default());
        assert!(forecast(br#"{"status":"empty"}"#).note.contains("ciudad"));
        assert!(
            forecast(br#"{"status":"off"}"#)
                .note
                .contains("desactivado")
        );
        assert!(
            forecast(br#"{"status":"ok","hours":[{"time":"16:00"}]}"#)
                .hours
                .is_empty()
        );
        let hour = serde_json::json!({"time":"17:00","temperature":"9°","description":"  Nubes  ","icon":"weather-clouds"});
        let data = serde_json::json!({"name":"León","status":"ok","hours":vec![hour;12]});
        let weather = forecast(data.to_string().as_bytes());
        assert_eq!(weather.hours.len(), 5);
        assert_eq!(weather.description, "Nubes");
        assert_eq!(weather.hours[0].temperature, "9°");
    }

    #[test]
    fn missing_gpu_metrics_are_never_converted_to_load() {
        assert!(nvidia("bad input").is_none());
        assert!(nvidia("GPU, 101, 2, 1, N/A").is_none());
        let frame = nvidia("First, 0, 2048, 4096, 300\nOther, 92, 2500, 8192, 1800").unwrap();
        assert_eq!(frame.label, "Other");
        assert_eq!(frame.busy, Some(92));
        assert_eq!(frame.vram, Some((2500, 8192)));
        let root = fixture("drm");
        let card = root.join("card1");
        let dev = card.join("device");
        fs::create_dir_all(&dev).unwrap();
        fs::write(dev.join("vendor"), "0x8086\n").unwrap();
        fs::write(dev.join("gpu_busy_percent"), "203").unwrap();
        assert!(drm(&root).is_none());
        fs::write(card.join("gt_cur_freq_mhz"), "750\n").unwrap();
        let data = drm(&root).unwrap();
        assert_eq!((data.busy, data.mhz), (None, Some(750)));
        fs::write(dev.join("gpu_busy_percent"), "0\n").unwrap();
        fs::write(dev.join("mem_info_vram_used"), "2097152").unwrap();
        fs::write(dev.join("mem_info_vram_total"), "4194304").unwrap();
        let data = drm(&root).unwrap();
        assert_eq!((data.busy, data.vram), (Some(0), Some((2, 4))));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn projects_read_only_local_branches_and_detached_heads() {
        let home = fixture("projects");
        let root = home.join("Proyectos");
        let create = |name: &str, content: &str| {
            let git = root.join(name).join(".git");
            fs::create_dir_all(&git).unwrap();
            fs::write(git.join("HEAD"), content).unwrap();
        };
        create("uno", "ref: refs/heads/editor/nuevo\n");
        create("dos", &"ab".repeat(20));
        create(".oculto", "ref: refs/heads/privado");
        create("tres", "ref: refs/heads/main\nmalformed");
        std::os::unix::fs::symlink(root.join("uno"), root.join("enlace")).unwrap();
        let all = projects(&home);
        assert_eq!(all.len(), 2);
        assert!(all.iter().any(|p| p.branch == "editor/nuevo"));
        assert!(all.iter().any(|p| p.branch == "HEAD · abababab"));
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn only_listed_actions_from_the_winning_desktop_entry_are_available() {
        let home = fixture("catalog");
        let dirs = [home.join("local"), home.join("system")];
        for (dir, action) in dirs.iter().zip(["Primera", "Segunda"]) {
            let folder = dir.join("applications");
            fs::create_dir_all(&folder).unwrap();
            fs::write(
                folder.join("browser.desktop"),
                format!(
                    r#"[Desktop Entry]
Type=Application
Name=Browser
Exec=browser %U
Actions=Private;Missing;
[Desktop Action Hidden]
Name=Hidden
Exec=hidden
[Desktop Action Private]
Name=Private
Name[es]={action}
Exec=browser "--new window" %U
"#
                ),
            )
            .unwrap();
        }
        let rows = apps::scan_with(&dirs, "es_ES", |entry, text| {
            (entry.id, actions(text, "es_ES.UTF-8"))
        });
        assert_eq!(
            rows,
            vec![(
                "browser".to_string(),
                vec![(
                    "Primera".to_string(),
                    vec!["browser".to_string(), "--new window".to_string()]
                )]
            )]
        );
        fs::remove_dir_all(home).unwrap();
    }
}
