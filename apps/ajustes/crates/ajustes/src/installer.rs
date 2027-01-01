// SPDX-License-Identifier: GPL-3.0-or-later
//! Native setup. Only the final confirmed transaction needs elevated privileges.
mod transaction;
use nodalix_nui::ui::{vec2, Rect, Sense};
use transaction::{eligible, sequence, usable, Account, Event, BOOT, STEPS};

use std::collections::HashMap;
use std::path::Path;
use std::process::{Command, ExitCode};

use crate::app::Settings;
use ajustes_core::storage::{drives, Drive};
use nodalix_icons::Icons;
use nodalix_nui::ui::{Align, Layout, RichText, Ui, UiBuilder};
use nodalix_nui::{setup, Reply, Screen, Shell, Spec};

const STEPS_UI: [&str; 5] = ["Equipo", "Disco", "Cuenta", "Revisión", "Instalación"];

use crate::bg::{Bg, Live};
use crate::{cmd, kit};

const LANGUAGES: &[(&str, &str)] = &[
    ("Español de España", "es_ES"),
    ("Español de México", "es_MX"),
    ("English (US)", "en_US"),
    ("English (UK)", "en_GB"),
    ("Français", "fr_FR"),
    ("Deutsch", "de_DE"),
    ("Português do Brasil", "pt_BR"),
];
const KEYBOARDS: &[(&str, &str)] = &[
    ("Español", "es"),
    ("Latinoamericano", "la-latin1"),
    ("Estados Unidos", "us"),
    ("Reino Unido", "uk"),
    ("Francés", "fr"),
    ("Alemán", "de"),
    ("Brasileño", "br-abnt2"),
];
const ZONES: &[(&str, &str)] = &[
    ("Madrid", "Europe/Madrid"),
    ("Canarias", "Atlantic/Canary"),
    ("Ciudad de México", "America/Mexico_City"),
    ("Buenos Aires", "America/Argentina/Buenos_Aires"),
    ("Bogotá", "America/Bogota"),
    ("Londres", "Europe/London"),
    ("Nueva York", "America/New_York"),
    ("París", "Europe/Paris"),
    ("Berlín", "Europe/Berlin"),
    ("São Paulo", "America/Sao_Paulo"),
    ("UTC", "UTC"),
];

#[derive(Default)]
struct Installer {
    stage: Stage,
    network: Option<(&'static str, Box<Settings>)>,
    power_prompt: bool,
    destination: Option<(Drive, u64)>,
    home: bool,
    system_gib: u64,
    btrfs: bool,
    account: Account,
    confirmation: String,
    worker: Option<std::sync::mpsc::Receiver<Event>>,
    progress: usize,
    choice: [usize; 3],
    live: bool,
    computer: String,
    inventory: Option<Live<Inventory>>,
    error: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Stage {
    #[default]
    Region,
    Disk,
    Account,
    Confirm,
    Installing,
    Finished,
}

impl Stage {
    fn index(self) -> usize {
        self as usize
    }
    fn heading(self) -> &'static str {
        match self {
            Self::Region => "Bienvenido a Nodalix",
            Self::Disk => "Revisa tu configuración",
            Self::Account => "Crea tu cuenta",
            Self::Confirm => "Confirma la instalación",
            Self::Installing => "Instalando Nodalix",
            Self::Finished => "Nodalix está listo",
        }
    }
}

#[derive(Clone)]
enum Inventory {
    Loading,
    Unavailable,
    Ready(std::sync::Arc<[ScannedDrive]>),
}

struct ScannedDrive {
    disk: Drive,
    sequence: Option<u64>,
}

impl ScannedDrive {
    fn new(disk: Drive, before: &HashMap<String, u64>, after: Option<u64>) -> Self {
        let sequence = before
            .get(&disk.name)
            .copied()
            .filter(|&id| id > 0 && Some(id) == after && eligible(&disk));
        Self { disk, sequence }
    }
}

// A hot-plugged drive can reuse the previous name and capacity. Bind the
// displayed inventory to the same kernel diskseq on both sides of lsblk.
fn disk_sequences(root: &Path) -> Option<HashMap<String, u64>> {
    let entries = std::fs::read_dir(root).ok()?;
    Some(
        entries
            .filter_map(|entry| {
                let entry = entry.ok()?;
                let name = entry.file_name().into_string().ok()?;
                let id = std::fs::read_to_string(entry.path().join("diskseq")).ok()?;
                Some((name, id.trim().parse().ok()?))
            })
            .collect(),
    )
}

fn scan(inventory: &Live<Inventory>) {
    inventory.set(|state| *state = Inventory::Loading);
    inventory.run(|live| async move {
        let Some(before) = disk_sequences(Path::new("/sys/block")) else {
            live.set(|state| *state = Inventory::Unavailable);
            return;
        };
        let output = cmd::run(&[
            "/usr/bin/timeout",
            "8s",
            "/usr/bin/lsblk",
            "--json",
            "--bytes",
            "--tree",
            "--output",
            "NAME,TYPE,SIZE,RO,RM,TRAN,MODEL,MOUNTPOINTS",
        ])
        .await;
        let result = output.as_deref().and_then(|json| drives(json).ok()).map_or(
            Inventory::Unavailable,
            |list| {
                Inventory::Ready(
                    list.into_iter()
                        .map(|disk| {
                            let after = sequence(&disk);
                            ScannedDrive::new(disk, &before, after)
                        })
                        .collect(),
                )
            },
        );
        live.set(|state| *state = result);
    });
}

fn describe(drive: &Drive) -> String {
    let mut parts = vec![format!("/dev/{}", drive.name)];
    if drive.live {
        parts.push("Medio de arranque".into());
    } else if drive.mounted {
        parts.push("En uso".into());
    }
    if drive.external {
        parts.push("USB o extraíble".into());
    }
    if drive.read_only {
        parts.push("Solo lectura".into());
    }
    parts.join(" · ")
}

fn disk_hint(state: &Inventory) -> &'static str {
    if let Inventory::Ready(disks) = state {
        if !disks.is_empty() && disks.iter().all(|d| d.sequence.is_none()) {
            return "No se ve ningún disco libre para instalar. Conecta otro disco y actualiza la lista.";
        }
    }
    "Elige un disco interno libre de al menos 35 GiB. Se borrará todo su contenido."
}

pub fn run() -> ExitCode {
    let spec = Spec {
        app_id: "os.nodalix.Install",
        title: "Instalar Nodalix",
        size: [1040.0, 736.0],
        min_size: [600.0, 420.0],
    };
    if Path::new("/run/archiso/bootmnt").is_dir()
        && Path::new("/usr/share/nodalix-installer/VERSION").is_file()
        && Path::new("/usr/local/bin/nodalix-install").is_file()
    {
        nodalix_nui::run_setup(spec, |_| Installer {
            live: true,
            ..Default::default()
        })
    } else {
        nodalix_nui::run(spec, |_| Installer::default())
    }
}

impl Installer {
    fn hostname(&self) -> Option<&str> {
        let name = self.computer.trim();
        if name.is_empty() {
            return Some("nodalix");
        }
        (name.len() <= 63
            && name.as_bytes()[0].is_ascii_lowercase()
            && !name.ends_with('-')
            && name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'))
        .then_some(name)
    }

    fn choose_disk(&mut self, row: &ScannedDrive, current: Option<u64>) {
        let Some(id) = row.sequence.filter(|&id| Some(id) == current) else {
            self.reset_disk(
                "El disco ha cambiado o ya no está disponible. Revisa la lista actualizada.",
            );
            return;
        };
        self.confirmation.clear();
        self.home = false;
        self.system_gib = 48.min(usable(&row.disk) / 1024 - 8);
        self.destination = Some((row.disk.clone(), id));
        self.error = None;
    }

    fn storage(&mut self, ui: &mut Ui, shell: &Shell) {
        let look = &shell.look;
        let inventory = self
            .inventory
            .get_or_insert_with(|| {
                let (bg, _) = Bg::start(shell.ctx.clone());
                let inventory = Live::new(&bg, Inventory::Loading);
                scan(&inventory);
                inventory
            })
            .clone();
        let state = inventory.get().clone();
        kit::group(ui, look, "Discos detectados", disk_hint(&state), |rows| {
            match &state {
                Inventory::Loading => rows.row("database", "Buscando discos…", "", |_| {}),
                Inventory::Unavailable => rows.row(
                    "database",
                    "No se pudieron consultar los discos",
                    "Actualiza la lista para volver a intentarlo.",
                    |_| {},
                ),
                Inventory::Ready(disks) if disks.is_empty() => rows.row(
                    "database",
                    "No se detectaron discos",
                    "Comprueba la conexión y actualiza la lista.",
                    |_| {},
                ),
                Inventory::Ready(disks) => {
                    for row in disks.iter() {
                        let disk = &row.disk;
                        let label = if disk.live {
                            "Nodalix Live"
                        } else if disk.model.is_empty() {
                            "Disco"
                        } else {
                            &disk.model
                        };
                        let mut description = describe(disk);
                        if eligible(disk) && row.sequence.is_none() {
                            description.push_str(" · Identidad sin verificar. Actualiza la lista.");
                        }
                        rows.row("database", label, &description, |ui| {
                            let capacity = monitor_core::format_bytes(disk.bytes);
                            if let Some(id) = row.sequence {
                                let current = self
                                    .destination
                                    .as_ref()
                                    .is_some_and(|(selected, seq)| selected == disk && *seq == id);
                                let label = if current {
                                    format!("Elegido · {capacity}")
                                } else {
                                    format!("Elegir · {capacity}")
                                };
                                if kit::button(ui, look, &label).clicked() {
                                    self.choose_disk(row, sequence(disk));
                                }
                            } else {
                                kit::value(ui, look, &capacity);
                            }
                        });
                    }
                }
            }
            if !matches!(state, Inventory::Loading)
                && rows.link("", "Actualizar discos", "").clicked()
            {
                self.destination = None;
                self.confirmation.clear();
                self.error = None;
                scan(&inventory);
            }
        });
    }

    fn options(&self) -> [&'static str; 3] {
        let [lang, keyboard, zone] = self.choice;
        [LANGUAGES[lang].1, KEYBOARDS[keyboard].1, ZONES[zone].1]
    }

    fn region(&mut self, ui: &mut Ui, shell: &Shell) {
        let look = &shell.look;
        let steps = [
            ("flag", "Idioma del sistema", LANGUAGES),
            ("text-box", "Teclado", KEYBOARDS),
            ("clock", "Zona horaria", ZONES),
        ];
        kit::group(ui, look, "", "", |rows| {
            rows.row("", "Nombre del equipo", "", |ui| {
                if self.stage != Stage::Region {
                    kit::value(ui, look, self.hostname().unwrap_or_default());
                } else {
                    kit::entry(ui, look, &mut self.computer, "nodalix", false);
                }
            });
            for (i, (icon, name, choices)) in steps.into_iter().enumerate() {
                rows.row(icon, name, "", |ui| {
                    let current = self.choice[i];
                    if self.stage != Stage::Region {
                        kit::value(ui, look, choices[current].0);
                    } else {
                        let items: Vec<_> = choices.iter().map(|item| item.0).collect();
                        if let Some(at) =
                            kit::pick(ui, look, name, name, &items, Some(current), 222.0)
                        {
                            self.choice[i] = at;
                        }
                    }
                });
            }
        });
        if self.hostname().is_none() {
            kit::banner(ui, look, "Usa hasta 63 letras minúsculas de la a a la z, números y guiones. Empieza por una letra y evita el guion final.");
        }
        if self.stage == Stage::Region {
            kit::group(
                ui,
                look,
                "Conexión a Internet",
                "Se necesita para descargar los paquetes del sistema.",
                |rows| {
                    let links = [
                        ("wifi", "Wi-Fi", "wifi"),
                        ("network", "Red por cable", "globe"),
                    ];
                    for (page, label, icon) in links {
                        if !rows.link(icon, label, "").clicked() {
                            continue;
                        }
                        let (bg, toasts) = Bg::start(shell.ctx.clone());
                        let mut settings =
                            Settings::with(bg, toasts, Icons::new(shell.ctx.clone()));
                        settings.go(page);
                        self.network = Some((label, Box::new(settings)));
                    }
                },
            );
        }
    }
    fn sizes(&self) -> Option<(u64, u64)> {
        let (drive, id) = self.destination.as_ref()?;
        if !eligible(drive) || *id == 0 {
            return None;
        }
        let total = usable(drive);
        if !self.home {
            return Some((total, 0));
        }
        let root = self.system_gib.checked_mul(1024)?;
        (root >= 32768 && root <= total.saturating_sub(8192)).then(|| (root, total - root))
    }

    fn partitions(&mut self, ui: &mut Ui, shell: &Shell, editing: bool) {
        let Some((drive, _)) = &self.destination else {
            return;
        };
        let look = &shell.look;
        let space = usable(drive);
        let title = format!(
            "Particiones de /dev/{} · {}",
            drive.name,
            monitor_core::format_bytes(drive.bytes)
        );
        kit::group(ui, look, &title, "", |rows| {
            rows.row("database", "Sistema de archivos", "", |ui| {
                if editing {
                    if let Some(i) = kit::pick(
                        ui,
                        look,
                        "fs",
                        "Formato",
                        &["Ext4", "Btrfs"],
                        Some(self.btrfs as usize),
                        144.0,
                    ) {
                        self.btrfs = i == 1;
                    }
                } else {
                    kit::value(ui, look, if self.btrfs { "Btrfs" } else { "Ext4" });
                }
            });
            if editing {
                let allowed = space >= 40 * 1024;
                if let Some(on) = kit::switch_row(
                    rows,
                    "folder",
                    "Separar los archivos personales",
                    if allowed {
                        "Crear una partición para /home"
                    } else {
                        "Requiere 8 GiB libres además del sistema"
                    },
                    self.home,
                    allowed,
                ) {
                    self.home = on;
                }
                if self.home {
                    rows.row("", "Espacio del sistema", "GiB", |ui| {
                        if let Some(n) = kit::spin(
                            ui,
                            look,
                            "Sistema en GiB",
                            self.system_gib as f64,
                            (32.0, (space / 1024 - 8) as f64, 1.0),
                        ) {
                            self.system_gib = n as u64;
                        }
                    });
                }
            }
        });
        let Some((root, home)) = self.sizes() else {
            return;
        };
        let boot_color = look.quiet();
        let system_color = look.color(look.palette.accent_default);
        let files_color = look.color(look.palette.status_success_fg);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 14.0), Sense::hover());
        let start = rect.left();
        let boot_end = start + (rect.width() * BOOT as f32 / (space + BOOT) as f32).max(10.0);
        let target = root as f32 / space as f32;
        // The text always reports the exact plan. Animate only the divider while editing.
        let share = if editing && !look.system.reduced_motion {
            ui.ctx().animate_value_with_time(
                ui.scope_id().with(("root allocation", &drive.name)),
                target,
                0.16,
            )
        } else {
            target
        };
        let middle = boot_end + (rect.right() - boot_end) * share;
        for (left, right, color) in [
            (start, boot_end, boot_color),
            (boot_end, middle, system_color),
            (middle, rect.right(), files_color),
        ] {
            if right - left > 2.0 {
                ui.painter().rect_filled(
                    Rect::from_x_y_ranges(left + 1.0..=right - 1.0, rect.y_range()),
                    6,
                    color,
                );
            }
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(20., 6.);
            for (name, size, color) in [
                ("Arranque", BOOT, boot_color),
                ("Sistema", root, system_color),
                ("Archivos · /home", home, files_color),
            ] {
                if size == 0 {
                    continue;
                }
                let size = format!("{:.1}", size as f64 / 1024.);
                let size = nodalix_base::decimals(size, nodalix_base::spanish());
                let text = format!("{name}  {size} GiB");
                let font = look.medium(13.);
                let galley = ui.painter().layout_no_wrap(text.clone(), font, look.ink());
                let (bounds, response) =
                    ui.allocate_exact_size(galley.size() + vec2(16., 0.), Sense::hover());
                response.widget_info(|| {
                    nodalix_nui::ui::WidgetInfo::labeled(nodalix_nui::ui::Role::Label, true, &text)
                });
                ui.painter()
                    .circle_filled(bounds.left_center() + vec2(5., 0.), 4.5, color);
                ui.painter()
                    .galley(bounds.min + vec2(16., 0.), galley, look.ink());
            }
        });
    }

    fn credentials(&mut self, ui: &mut Ui, shell: &Shell) {
        let look = &shell.look;
        let a = &mut self.account;
        kit::group(
            ui,
            look,
            "Administrador",
            "La contraseña te permitirá iniciar sesión y gestionar el equipo.",
            |rows| {
                rows.row("user", "Nombre de usuario", "", |ui| {
                    kit::entry(ui, look, &mut a.name, "usuario", false);
                });
                rows.row("lock", "Contraseña", "", |ui| {
                    kit::entry(ui, look, &mut a.password, "Contraseña de la cuenta", true);
                });
                rows.row("", "Repetir contraseña", "", |ui| {
                    kit::entry(ui, look, &mut a.repeat, "Confirmar contraseña", true);
                });
            },
        );
        kit::group(ui, look, "Protección del disco", "", |rows| {
            if let Some(on) = kit::switch_row(
                rows,
                "lock",
                "Cifrar con LUKS",
                "Protege el sistema y los archivos personales.",
                a.encrypted,
                true,
            ) {
                a.encrypted = on;
                a.clear_keys();
            }
            if a.encrypted {
                rows.row("", "Clave de arranque", "", |ui| {
                    kit::entry(ui, look, &mut a.key, "Clave del disco", true);
                });
                rows.row("", "Repetir clave", "", |ui| {
                    kit::entry(
                        ui,
                        look,
                        &mut a.key_repeat,
                        "Confirmar clave del disco",
                        true,
                    );
                });
            }
        });
        if a.encrypted {
            kit::quiet(ui,look,"Guarda la clave en un lugar seguro. La necesitarás en cada arranque y no se puede recuperar.");
        }
        if let Some(issue) = a.issue() {
            kit::quiet(ui, look, issue);
        }
    }

    fn confirmed(&self) -> bool {
        self.live
            && self.stage == Stage::Confirm
            && self.worker.is_none()
            && self.hostname().is_some()
            && self.account.issue().is_none()
            && self.sizes().is_some()
            && self
                .destination
                .as_ref()
                .is_some_and(|(d, _)| self.confirmation == format!("BORRAR {}", d.name))
    }

    fn request(&self) -> Option<Vec<u8>> {
        if !self.confirmed() {
            return None;
        }
        let (disk, seq) = self.destination.as_ref()?;
        let a = &self.account;
        let root = if self.home { self.sizes()?.0 } else { 0 };
        let [lang, kb, zone] = self.options();
        let mut data = Vec::with_capacity(1024);
        for value in [
            "NODUI1",
            lang,
            kb,
            zone,
            self.hostname()?,
            &disk.name,
            &disk.bytes.to_string(),
            &seq.to_string(),
            if self.btrfs { "btrfs" } else { "ext4" },
            &root.to_string(),
            &a.name,
            &self.confirmation,
            &a.password,
            if a.encrypted { &a.key } else { "" },
        ] {
            data.extend_from_slice(value.as_bytes());
            data.push(b'\n');
        }
        Some(data)
    }

    fn begin(&mut self, ui: &Ui) {
        let Some((disk, seq)) = &self.destination else {
            return;
        };
        if sequence(disk) != Some(*seq) {
            self.reset_disk("El disco ha cambiado. Selecciona de nuevo el destino.");
            return;
        }
        if let Some(data) = self.request() {
            self.account.clear();
            self.confirmation.clear();
            self.stage = Stage::Installing;
            self.progress = 0;
            self.worker = Some(transaction::start(ui.ctx().clone(), data));
        }
    }

    fn reset_disk(&mut self, reason: &str) {
        self.stage = Stage::Disk;
        self.destination = None;
        self.inventory = None;
        self.account.clear();
        self.confirmation.clear();
        self.error = Some(reason.into());
    }

    fn receive(&mut self) {
        use std::sync::mpsc::TryRecvError;
        while let Some(worker) = &self.worker {
            let event = match worker.try_recv() {
                Ok(event) => event,
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => Event::Error(
                    "Se perdió la comunicación con el instalador. Comprueba el estado del disco.",
                ),
            };
            match event {
                Event::Progress(n) => self.progress = n,
                Event::Complete => {
                    self.worker = None;
                    self.stage = Stage::Finished;
                }
                Event::Error(message) => {
                    self.worker = None;
                    let message = if self.progress >= 2 {
                        format!("{message} El disco puede haber quedado parcialmente escrito.")
                    } else {
                        message.into()
                    };
                    self.reset_disk(&message);
                }
            }
        }
    }

    fn summary(&mut self, ui: &mut Ui, shell: &Shell) {
        let look = &shell.look;
        self.partitions(ui, shell, false);
        let Some((disk, _)) = &self.destination else {
            return;
        };
        kit::group(ui, look, "Tu equipo", "", |rows| {
            rows.row(
                "user",
                &self.account.name,
                self.hostname().unwrap_or_default(),
                |ui| {
                    kit::value(
                        ui,
                        look,
                        if self.account.encrypted {
                            "Cifrado LUKS"
                        } else {
                            "Sin cifrar"
                        },
                    );
                },
            );
            rows.row(
                "flag",
                LANGUAGES[self.choice[0]].0,
                KEYBOARDS[self.choice[1]].0,
                |ui| {
                    kit::value(ui, look, ZONES[self.choice[2]].0);
                },
            );
        });
        let device = if disk.model.is_empty() {
            format!("/dev/{}", disk.name)
        } else {
            format!("{} (/dev/{})", disk.model, disk.name)
        };
        let warning = format!("Se borrarán todas las particiones y los archivos de {device}. Comprueba que tienes una copia antes de continuar.");
        kit::banner(ui, look, &warning);
        kit::group(ui, look, "", "", |rows| {
            rows.row("", &format!("Escribe BORRAR {}", disk.name), "", |ui| {
                kit::entry(ui, look, &mut self.confirmation, "Confirmar borrado", false);
            })
        });
    }

    fn navigate(&mut self, ui: &mut Ui, shell: &Shell) {
        let look = &shell.look;
        let (back, next, label, enabled) = match self.stage {
            Stage::Region => (
                Stage::Region,
                Stage::Disk,
                "Elegir disco",
                self.hostname().is_some(),
            ),
            Stage::Disk => (
                Stage::Region,
                Stage::Account,
                "Crear cuenta",
                self.live && self.sizes().is_some(),
            ),
            Stage::Account => (
                Stage::Disk,
                Stage::Confirm,
                "Revisar instalación",
                self.account.issue().is_none(),
            ),
            Stage::Confirm => (
                Stage::Account,
                Stage::Installing,
                "Borrar e instalar",
                self.confirmed(),
            ),
            _ => return,
        };
        ui.with_layout(
            Layout::right_to_left(Align::Center).with_main_wrap(true),
            |ui| {
                if ui
                    .add_enabled_ui(enabled, |ui| kit::primary(ui, look, label))
                    .inner
                    .clicked()
                {
                    self.error = None;
                    if next == Stage::Installing {
                        self.begin(ui);
                    } else {
                        self.stage = next;
                    }
                    return;
                }
                if self.stage == Stage::Region {
                    if self.live && kit::button(ui, look, "Apagar el equipo").clicked() {
                        self.power_prompt = true;
                    }
                } else if kit::button(ui, look, "Atrás").clicked() {
                    self.confirmation.clear();
                    self.error = None;
                    self.stage = back;
                    if back == Stage::Region {
                        self.inventory = None;
                        self.destination = None;
                        self.account.clear();
                    }
                }
            },
        );
    }

    fn power(&mut self, action: &str) {
        if !self.live || self.worker.is_some() || self.stage == Stage::Installing {
            return;
        }
        if !Command::new("/usr/bin/systemctl")
            .arg(action)
            .status()
            .is_ok_and(|s| s.success())
        {
            self.error =
                Some("El sistema no pudo completar la solicitud. Vuelve a intentarlo.".into());
        }
    }

    fn installation_progress(&self, ui: &mut Ui, shell: &Shell) {
        let look = &shell.look;
        let done = self.stage == Stage::Finished;
        let current = if done { STEPS.len() } else { self.progress };
        let success = look.color(look.palette.status_success_fg);
        let active = look.color(look.palette.accent_default);
        let muted = look.color(look.palette.control_bg_pressed);
        let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 7.), Sense::hover());
        let gap = 6.;
        let width = (bar.width() + gap) / STEPS.len() as f32;
        for n in 0..STEPS.len() {
            let color = match n.cmp(&current) {
                std::cmp::Ordering::Less => success,
                std::cmp::Ordering::Equal => active,
                std::cmp::Ordering::Greater => muted,
            };
            let segment = Rect::from_min_size(
                bar.min + vec2(width * n as f32, 0.),
                vec2((width - gap).max(1.), bar.height()),
            );
            ui.painter().rect_filled(segment, 4, color);
        }
        if done {
            self.installed(ui, shell);
            return;
        }
        let heading = format!("Paso {} de {}", current + 1, STEPS.len());
        kit::group(ui, look, &heading, "", |rows| {
            let icons = ["database", "globe", "folder", "user"];
            for (n, title) in STEPS.iter().enumerate() {
                rows.row(
                    if n < current { "check" } else { icons[n] },
                    title,
                    "",
                    |ui| {
                        if n < current {
                            ui.label(RichText::new("Listo").font(look.medium(13.)).color(success));
                        } else if n == current {
                            if !look.system.reduced_motion {
                                kit::spinner(ui, look);
                            }
                            ui.label(
                                RichText::new("En curso")
                                    .font(look.medium(13.))
                                    .color(active),
                            );
                        } else {
                            kit::quiet(ui, look, "Pendiente");
                        }
                    },
                );
            }
        });
        if current >= 2 {
            kit::banner(
                ui,
                look,
                "Se está escribiendo en el disco. No apagues ni reinicies el equipo.",
            );
        }
    }

    fn installed(&self, ui: &mut Ui, shell: &Shell) {
        let look = &shell.look;
        let Some((disk, _)) = &self.destination else {
            return;
        };
        kit::group(ui, look, "Instalación verificada", "", |rows| {
            let target = format!("/dev/{}", disk.name);
            let format = if self.btrfs { "Btrfs" } else { "Ext4" };
            rows.row("database", &target, format, |ui| {
                kit::value(
                    ui,
                    look,
                    if self.home {
                        "/home independiente"
                    } else {
                        "Datos en /"
                    },
                );
            });
            rows.row(
                "user",
                &self.account.name,
                self.hostname().unwrap_or_default(),
                |ui| {
                    kit::value(ui, look, "Administrador");
                },
            );
        });
        if self.account.encrypted {
            kit::quiet(ui, look, "Al arrancar, introduce primero la clave del disco y después la contraseña de tu cuenta.");
        }
    }

    fn page(&mut self, ui: &mut Ui, shell: &Shell, compact: bool) {
        let look = &shell.look;
        let index = self.stage.index();
        if compact {
            let at = index.min(4);
            ui.horizontal(|ui| {
                kit::title(
                    ui,
                    look,
                    &format!("Nodalix   ·   {} de 5   ·   {}", at + 1, STEPS_UI[at]),
                );
                kit::bar(ui, look, (at + 1) as f64 / 5., ui.available_width());
            });
        }
        let title = if self.power_prompt {
            "¿Apagar el equipo?"
        } else {
            self.stage.heading()
        };
        let description = match self.stage {
            Stage::Region if self.power_prompt => {
                "Se perderá la configuración de esta sesión. Apagar no deshace los cambios ya realizados."
            }
            Stage::Region => "Personaliza el equipo y prepara la conexión a Internet.",
            Stage::Disk => "Elige dónde instalar Nodalix y cómo repartir el espacio.",
            Stage::Account => "Esta será la cuenta de administración del equipo.",
            Stage::Confirm => "Comprueba el destino y los datos de tu cuenta antes de continuar.",
            Stage::Installing => "Mantén el equipo conectado a la corriente y a Internet.",
            Stage::Finished => "La instalación ha terminado. Ya puedes iniciar sesión con tu nueva cuenta.",
        };
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 6.;
            ui.label(
                RichText::new(title)
                    .font(look.strong(if compact { 26. } else { 34. }))
                    .color(look.ink()),
            );
            ui.label(
                RichText::new(description)
                    .font(look.regular(15.))
                    .color(look.quiet()),
            );
        });
        if !self.live {
            kit::banner(
                ui,
                look,
                "Vista previa. Para instalar, arranca desde la ISO.",
            );
        }
        if let Some(error) = &self.error {
            kit::banner(ui, look, error);
        }
        if self.power_prompt && self.stage == Stage::Region && self.live {
            ui.horizontal_wrapped(|ui| {
                if kit::button(ui, look, "Volver al instalador").clicked() {
                    self.power_prompt = false;
                    self.error = None;
                } else if kit::primary(ui, look, "Confirmar apagado").clicked() {
                    self.power("poweroff");
                }
            });
            return;
        }
        match self.stage {
            Stage::Region => self.region(ui, shell),
            Stage::Disk => {
                if self.live {
                    self.storage(ui, shell);
                    self.partitions(ui, shell, true);
                }
                if self.destination.is_none() {
                    self.region(ui, shell);
                }
            }
            Stage::Account => self.credentials(ui, shell),
            Stage::Confirm => self.summary(ui, shell),
            Stage::Installing => self.installation_progress(ui, shell),
            Stage::Finished => {
                self.installation_progress(ui, shell);
                kit::quiet(ui, look, "Retira el medio de instalación cuando se apague la pantalla para arrancar desde el disco.");
                if kit::primary(ui, look, "Reiniciar").clicked() {
                    self.power("reboot");
                }
            }
        }
    }
}

impl Screen for Installer {
    fn ui(&mut self, ui: &mut Ui, shell: &mut Shell) {
        self.receive();
        let look = &shell.look;
        let content = setup::rail(ui, look, &STEPS_UI, self.stage.index());
        let compact = content.left() == ui.ctx().content_rect().left();
        let top = if compact {
            10.
        } else {
            ((content.height() - 620.) * 0.35).clamp(22., 150.)
        };
        let mut area =
            Rect::from_min_max(content.min + vec2(12., top), content.max - vec2(12., 10.));
        // Reserve a finite action bar outside the scrolling form. On short
        // screens the next step stays reachable without hiding any fields.
        let actions = self.network.is_none()
            && !self.power_prompt
            && matches!(
                self.stage,
                Stage::Region | Stage::Disk | Stage::Account | Stage::Confirm
            );
        let mut footer = area;
        if actions {
            footer.min.y = area.bottom() - if compact { 52. } else { 88. };
            footer.max.y = footer.top() + 48.;
            footer = footer.shrink2(vec2(((area.width() - kit::COLUMN) * 0.5).max(8.), 0.));
            area.max.y = footer.top() - 10.;
        }
        let mut body = ui.new_child(
            UiBuilder::new()
                .max_rect(area)
                .layout(Layout::top_down(Align::Min)),
        );
        if let Some((label, settings)) = &mut self.network {
            let mut leave = false;
            body.horizontal(|ui| {
                leave = kit::button(ui, look, "Atrás").clicked();
                ui.label(
                    RichText::new(*label)
                        .font(look.strong(24.))
                        .color(look.ink()),
                );
            });
            body.add_space(16.);
            if leave {
                settings.close(shell);
                self.network = None;
            } else {
                settings.embedded(&mut body, shell);
            }
            return;
        }
        let id = if self.power_prompt {
            "power"
        } else {
            self.stage.heading()
        };
        body.set_clip_rect(body.clip_rect().intersect(area));
        kit::page(&mut body, id, |ui| self.page(ui, shell, compact));
        if actions && self.network.is_none() {
            let mut buttons = ui.new_child(
                UiBuilder::new()
                    .max_rect(footer)
                    .layout(Layout::top_down(Align::Min)),
            );
            self.navigate(&mut buttons, shell);
        }
    }

    fn reply(&mut self, reply: Reply, shell: &mut Shell) {
        if let Some((_, settings)) = &mut self.network {
            settings.reply(reply, shell);
        }
    }

    fn close(&mut self, _shell: &mut Shell) -> bool {
        !self.live && self.stage != Stage::Installing
    }
    fn title(&self) -> String {
        "Instalar Nodalix".into()
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn observed(disk: Drive) -> ScannedDrive {
        let before = HashMap::from([(disk.name.clone(), 19)]);
        ScannedDrive::new(disk, &before, Some(19))
    }

    #[test]
    fn unreadable_or_incomplete_scans_never_invent_an_identity() {
        let root = std::env::temp_dir().join(format!("nodalix-scan-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        assert!(disk_sequences(&root.join("missing")).is_none());
        for (name, value) in [("sda", "19\n"), ("sdb", "invalid")] {
            std::fs::create_dir(root.join(name)).unwrap();
            std::fs::write(root.join(name).join("diskseq"), value).unwrap();
        }
        std::fs::create_dir(root.join("sdc")).unwrap();
        let ids = disk_sequences(&root).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(ids, HashMap::from([("sda".into(), 19)]));
    }

    #[test]
    fn replacing_a_disk_between_scan_and_click_cannot_select_the_replacement() {
        let row = observed(Drive {
            name: "vda".into(),
            model: "Identical model".into(),
            bytes: 64 << 30,
            live: false,
            mounted: false,
            read_only: false,
            external: false,
        });
        for current in [Some(20), None] {
            let mut setup = Installer {
                live: true,
                stage: Stage::Disk,
                ..Installer::default()
            };
            setup.choose_disk(&row, Some(19));
            assert_eq!(setup.destination, Some((row.disk.clone(), 19)));
            setup.confirmation = "BORRAR vda".into();
            setup.account.password = "only test data".into();
            setup.choose_disk(&row, current);
            assert!(setup.destination.is_none());
            assert!(setup.sizes().is_none());
            assert!(setup.confirmation.is_empty());
            assert!(setup.account.password.is_empty());
            assert!(setup.error.is_some());
            assert!(setup.worker.is_none());
        }
    }

    #[test]
    fn a_disk_must_have_one_positive_identity_throughout_the_scan() {
        let disk = Drive {
            name: "nvme0n1".into(),
            model: "Test drive".into(),
            bytes: 64 << 30,
            live: false,
            mounted: false,
            read_only: false,
            external: false,
        };
        let ids = HashMap::from([(disk.name.clone(), 19), ("nvme1n1".into(), 20)]);
        for (before, after) in [
            (&ids, Some(20)),
            (&ids, None),
            (&HashMap::new(), Some(19)),
            (&HashMap::from([(disk.name.clone(), 0)]), Some(0)),
        ] {
            let row = ScannedDrive::new(disk.clone(), before, after);
            assert_eq!(row.sequence, None);
            let mut setup = Installer::default();
            setup.choose_disk(&row, Some(19));
            assert!(setup.destination.is_none());
        }
        assert_eq!(ScannedDrive::new(disk, &ids, Some(19)).sequence, Some(19));
    }

    #[test]
    fn only_a_preview_outside_the_transaction_can_be_closed() {
        let mut shell = Shell::detached(Default::default());
        for stage in [
            Stage::Region,
            Stage::Disk,
            Stage::Account,
            Stage::Confirm,
            Stage::Installing,
            Stage::Finished,
        ] {
            let mut setup = Installer {
                stage,
                live: true,
                ..Default::default()
            };
            assert!(!setup.close(&mut shell), "{stage:?}");
            setup.live = false;
            assert_eq!(setup.close(&mut shell), stage != Stage::Installing);
        }
    }

    #[test]
    fn setup_has_no_window_controls_or_exit_and_power_is_confirmed() {
        use egui_kittest::{kittest::Queryable, Harness};
        for size in [[600., 420.], [1440., 900.]] {
            let mut screen = Harness::builder().with_size(size).build_ui_state(
                |ui: &mut Ui, state: &mut (Installer, Option<Shell>)| {
                    let shell = state
                        .1
                        .get_or_insert_with(|| Shell::detached(ui.ctx().clone()));
                    state.0.ui(ui, shell);
                },
                (
                    Installer {
                        live: true,
                        ..Default::default()
                    },
                    None,
                ),
            );
            screen.run_steps(3);
            screen.get_by_label("Bienvenido a Nodalix");
            for unwanted in [
                "Minimize",
                "Maximize",
                "Close",
                "Minimizar",
                "Maximizar",
                "Cerrar",
                "Probar Nodalix",
                "Confirmar apagado",
            ] {
                assert!(screen.query_by_label(unwanted).is_none(), "{unwanted}");
            }
            {
                screen.get_by_label("Apagar el equipo").click();
                screen.run_steps(3);
                screen.get_by_label("Confirmar apagado");
                screen.get_by_label("Volver al instalador").click();
                screen.run_steps(3);
                assert!(!screen.state_mut().0.power_prompt);
                screen.get_by_label("Elegir disco");
            }
        }
    }

    #[test]
    fn both_network_pages_return_to_the_same_installation() {
        use egui_kittest::{kittest::Queryable, Harness};
        for (page, label) in [("wifi", "Wi-Fi"), ("network", "Red por cable")] {
            let mut screen = Harness::builder().with_size([1100., 760.]).build_ui_state(
                |ui: &mut Ui, state: &mut (Installer, Option<Shell>)| {
                    let shell = state
                        .1
                        .get_or_insert_with(|| Shell::detached(ui.ctx().clone()));
                    state.0.ui(ui, shell);
                },
                (
                    Installer {
                        live: true,
                        computer: "portatil".into(),
                        ..Default::default()
                    },
                    None,
                ),
            );
            screen.run_steps(3);
            let ctx = screen.state_mut().1.as_ref().unwrap().ctx.clone();
            let (bg, toasts) = Bg::detached(ctx.clone());
            let mut settings = Settings::with(bg, toasts, Icons::new(ctx));
            settings.go(page);
            assert_eq!(settings.current(), page);
            screen.state_mut().0.network = Some((label, Box::new(settings)));
            screen.run_steps(3);
            assert!(screen.query_by_label("Elegir disco").is_none());
            screen.get_by_label("Atrás").click();
            screen.run_steps(3);
            screen.get_by_label("Elegir disco");
            assert!(screen.state_mut().0.network.is_none());
            assert_eq!(screen.state_mut().0.computer, "portatil");
        }
    }

    #[test]
    fn the_host_label_is_optional_and_cannot_supply_extra_options() {
        let mut setup = Installer::default();
        assert_eq!(setup.hostname(), Some("nodalix"));
        setup.computer = "  torre-2  ".into();
        assert_eq!(setup.hostname(), Some("torre-2"));
        setup.computer = "n".repeat(63);
        assert!(setup.hostname().is_some());
        setup.computer.push('a');
        assert!(setup.hostname().is_none());
        for invalid in [
            "--silent",
            "equipo.local",
            "a-",
            "a b",
            "a/b",
            "0",
            "ñ",
            "A",
        ] {
            setup.computer = invalid.into();
            assert!(setup.hostname().is_none());
        }
    }

    #[test]
    fn disk_hint_distinguishes_busy_disks_from_missing_or_incomplete_scans() {
        let normal =
            "Elige un disco interno libre de al menos 35 GiB. Se borrará todo su contenido.";
        assert_eq!(disk_hint(&Inventory::Loading), normal);
        assert_eq!(disk_hint(&Inventory::Unavailable), normal);
        assert_eq!(disk_hint(&Inventory::Ready(vec![].into())), normal);
        let mut disk = Drive {
            name: "vda".into(),
            model: String::new(),
            bytes: 64000000000,
            live: false,
            mounted: false,
            read_only: false,
            external: false,
        };
        let hint =
            |drive: &Drive| disk_hint(&Inventory::Ready(vec![observed(drive.clone())].into()));
        assert_eq!(hint(&disk), normal);
        disk.mounted = true;
        assert_ne!(hint(&disk), normal);
        disk.mounted = false;
        disk.read_only = true;
        assert_ne!(hint(&disk), normal);
        disk.read_only = false;
        disk.live = true;
        assert_ne!(hint(&disk), normal);
        let mut second = disk.clone();
        second.live = false;
        assert_eq!(
            disk_hint(&Inventory::Ready(
                vec![observed(disk), observed(second)].into()
            )),
            normal
        );
    }

    #[test]
    fn reviewing_a_live_drive_uses_display_data_without_starting_a_worker() {
        use egui_kittest::kittest::Queryable;
        use egui_kittest::Harness;
        let disk = Drive {
            name: "sdb".into(),
            model: "Memoria USB".into(),
            bytes: 16_000_000_000,
            live: true,
            mounted: true,
            read_only: true,
            external: true,
        };
        assert_eq!(
            describe(&disk),
            "/dev/sdb · Medio de arranque · USB o extraíble · Solo lectura"
        );
        let mut screen = Harness::builder().with_size([800.0, 960.0]).build_ui_state(
            move |ui: &mut Ui, state: &mut (Installer, Option<Shell>)| {
                let ctx = ui.ctx().clone();
                let shell = state.1.get_or_insert_with(|| Shell::detached(ctx.clone()));
                state.0.inventory.get_or_insert_with(|| {
                    let (bg, _) = Bg::detached(ctx);
                    Live::new(&bg, Inventory::Ready(vec![observed(disk.clone())].into()))
                });
                state.0.ui(ui, shell);
            },
            (
                Installer {
                    live: true,
                    stage: Stage::Disk,
                    computer: "torre-2".into(),
                    ..Installer::default()
                },
                None,
            ),
        );
        screen.run_steps(3);
        screen.get_by_label("torre-2");
        screen.get_by_label("Discos detectados");
        screen.get_by_label("Nodalix Live");
    }

    #[test]
    fn both_live_pages_render_without_an_installation_medium() {
        use egui_kittest::kittest::Queryable;
        use egui_kittest::Harness;

        let mut screen = Harness::builder().with_size([800.0, 720.0]).build_ui_state(
            |ui: &mut Ui, state: &mut (Installer, Option<Shell>)| {
                let ctx = ui.ctx().clone();
                let shell = state.1.get_or_insert_with(|| Shell::detached(ctx));
                state.0.ui(ui, shell);
            },
            (Installer::default(), None),
        );
        screen.run_steps(3);
        screen.get_by_label("Bienvenido a Nodalix");
        screen.state_mut().0.stage = Stage::Disk;
        screen.run_steps(3);
        screen.get_by_label("Revisa tu configuración");
        assert!(!screen.state_mut().0.live);
    }

    #[test]
    fn selections_are_independent_and_survive_review() {
        let mut setup = Installer::default();
        assert_eq!(setup.options(), ["es_ES", "es", "Europe/Madrid"]);
        setup.choice = [2, 1, 4];
        setup.stage = Stage::Disk;
        assert_eq!(setup.options(), ["en_US", "la-latin1", "America/Bogota"]);
        assert!(!setup.live);
    }
}

#[cfg(test)]
mod installation_tests {
    use super::*;
    #[test]
    fn only_a_confirmed_live_internal_disk_produces_a_request() {
        let disk = Drive {
            name: "vda".into(),
            model: "QA".into(),
            bytes: 64 << 30,
            external: false,
            live: false,
            read_only: false,
            mounted: false,
        };
        let mut setup = Installer {
            stage: Stage::Confirm,
            home: true,
            system_gib: 40,
            destination: Some((disk.clone(), 19)),
            ..Installer::default()
        };
        setup.account.name = "ana".into();
        setup.account.password = "only test data".into();
        setup.account.repeat = setup.account.password.clone();
        setup.confirmation = "BORRAR vda".into();
        assert_eq!(setup.sizes(), Some((40960, 22523)));
        assert!(setup.request().is_none());
        setup.live = true;
        let message = setup.request().unwrap();
        assert_eq!(message,b"NODUI1\nes_ES\nes\nEurope/Madrid\nnodalix\nvda\n68719476736\n19\next4\n40960\nana\nBORRAR vda\nonly test data\n\n");
        setup.system_gib = 55;
        assert!(setup.request().is_none());
        setup.home = false;
        setup.confirmation = "BORRAR vdb".into();
        assert!(setup.request().is_none());
        setup.confirmation = "BORRAR vda".into();
        for unsafe_disk in [
            Drive {
                read_only: true,
                ..disk.clone()
            },
            Drive {
                mounted: true,
                ..disk.clone()
            },
            Drive {
                live: true,
                ..disk.clone()
            },
            Drive {
                external: true,
                ..disk.clone()
            },
            Drive {
                bytes: 30 << 30,
                ..disk.clone()
            },
        ] {
            setup.destination = Some((unsafe_disk, 19));
            assert!(setup.request().is_none());
        }
    }

    #[test]
    fn only_a_verified_transaction_offers_restart_and_shows_the_installed_account() {
        use egui_kittest::{kittest::Queryable, Harness};
        let (tx, rx) = std::sync::mpsc::channel();
        let mut setup = Installer {
            live: true,
            stage: Stage::Installing,
            worker: Some(rx),
            home: true,
            destination: Some((
                Drive {
                    name: "vda".into(),
                    model: "QA".into(),
                    bytes: 64 << 30,
                    external: false,
                    live: false,
                    read_only: false,
                    mounted: false,
                },
                1,
            )),
            ..Default::default()
        };
        setup.account.name = "marina".into();
        let mut view = Harness::builder().with_size([1440., 900.]).build_ui_state(
            |ui: &mut Ui, state: &mut (Installer, Option<Shell>)| {
                let shell = state
                    .1
                    .get_or_insert_with(|| Shell::detached(ui.ctx().clone()));
                shell.look.system.reduced_motion = true;
                state.0.ui(ui, shell);
            },
            (setup, None),
        );
        for n in 0..STEPS.len() {
            tx.send(Event::Progress(n)).unwrap();
            view.run_steps(3);
            view.get_by_label(&format!("Paso {} de 4", n + 1));
            view.get_by_label("En curso");
            for action in [
                "Reiniciar",
                "Atrás",
                "Apagar el equipo",
                "Instalación verificada",
            ] {
                assert!(view.query_by_label(action).is_none());
            }
        }
        tx.send(Event::Complete).unwrap();
        view.run_steps(3);
        for text in [
            "Instalación verificada",
            "marina",
            "/dev/vda",
            "/home independiente",
            "Reiniciar",
        ] {
            view.get_by_label(text);
        }
        assert!(view.query_by_label("En curso").is_none());
    }

    #[test]
    fn interrupted_writes_never_show_success_or_keep_confirmation() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut setup = Installer {
            stage: Stage::Installing,
            worker: Some(rx),
            confirmation: "BORRAR vda".into(),
            ..Installer::default()
        };
        tx.send(Event::Progress(2)).unwrap();
        tx.send(Event::Error("Error")).unwrap();
        setup.receive();
        assert_eq!(setup.stage, Stage::Disk);
        assert!(setup.confirmation.is_empty());
        assert!(setup.error.unwrap().contains("parcialmente"));
    }

    #[test]
    fn all_additional_steps_render_in_a_small_window() {
        use egui_kittest::{kittest::Queryable, Harness};
        let mut view = Harness::builder().with_size([600.0, 480.0]).build_ui_state(
            |ui: &mut Ui, state: &mut (Installer, Option<Shell>)| {
                let shell = state
                    .1
                    .get_or_insert_with(|| Shell::detached(ui.ctx().clone()));
                state.0.ui(ui, shell);
            },
            (Installer::default(), None),
        );
        let disk = Drive {
            name: "vda".into(),
            model: "QA".into(),
            bytes: 64 << 30,
            external: false,
            live: false,
            read_only: false,
            mounted: false,
        };
        view.state_mut().0.destination = Some((disk, 1));
        view.state_mut().0.account.encrypted = true;
        for stage in [
            Stage::Account,
            Stage::Confirm,
            Stage::Installing,
            Stage::Finished,
        ] {
            view.state_mut().0.stage = stage;
            view.run_steps(3);
            view.get_by_label(stage.heading());
            assert!(view.state_mut().0.request().is_none());
        }
    }
}
