// SPDX-License-Identifier: GPL-3.0-or-later
//! Native setup. Only the final confirmed transaction needs elevated privileges.
mod transaction;
use nodalix_nui::ui::{vec2, Rect, Sense};
use transaction::{eligible, sequence, usable, Account, Event, BOOT, STEPS};

use std::path::Path;
use std::process::{Command, ExitCode};

use ajustes_core::storage::{drives, Drive};
use nodalix_nui::ui::{RichText, Ui, UiBuilder, ViewportCommand};
use nodalix_nui::{window, Screen, Shell, Spec};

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
    Ready(std::sync::Arc<[Drive]>),
}

fn scan(inventory: &Live<Inventory>) {
    inventory.set(|state| *state = Inventory::Loading);
    inventory.run(|live| async move {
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
        let result = output
            .as_deref()
            .and_then(|json| drives(json).ok())
            .map_or(Inventory::Unavailable, |list| Inventory::Ready(list.into()));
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
        if !disks.is_empty() && disks.iter().all(|d| !eligible(d)) {
            return "No se ve ningún disco libre para instalar. Conecta otro disco y actualiza la lista.";
        }
    }
    "Elige un disco interno libre de al menos 35 GiB. Se borrará todo su contenido."
}

pub fn run() -> ExitCode {
    nodalix_nui::run(
        Spec {
            app_id: "os.nodalix.Install",
            title: "Instalar Nodalix",
            size: [860.0, 736.0],
            min_size: [600.0, 420.0],
        },
        |_| Installer {
            live: Path::new("/run/archiso/bootmnt").is_dir()
                && Path::new("/usr/share/nodalix-installer/VERSION").is_file()
                && Path::new("/usr/local/bin/nodalix-install").is_file(),
            ..Default::default()
        },
    )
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

    fn storage(&mut self, ui: &mut Ui, shell: &Shell) {
        let look = &shell.look;
        let inventory = self.inventory.get_or_insert_with(|| {
            let (bg, _) = Bg::start(shell.ctx.clone());
            let inventory = Live::new(&bg, Inventory::Loading);
            scan(&inventory);
            inventory
        });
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
                    for disk in disks.iter() {
                        let label = if disk.live {
                            "Nodalix Live"
                        } else if disk.model.is_empty() {
                            "Disco"
                        } else {
                            &disk.model
                        };
                        rows.row("database", label, &describe(disk), |ui| {
                            let capacity = monitor_core::format_bytes(disk.bytes);
                            if eligible(disk) {
                                let current = self
                                    .destination
                                    .as_ref()
                                    .is_some_and(|(selected, _)| selected == disk);
                                let label = if current {
                                    format!("Elegido · {capacity}")
                                } else {
                                    format!("Elegir · {capacity}")
                                };
                                if kit::button(ui, look, &label).clicked() {
                                    self.confirmation.clear();
                                    self.home = false;
                                    self.system_gib = 48.min(usable(disk) / 1024 - 8);
                                    self.destination = sequence(disk).map(|id| (disk.clone(), id));
                                    self.error = self.destination.is_none().then(|| {
                                        "No se pudo identificar el disco de forma segura."
                                            .to_owned()
                                    });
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
                scan(inventory);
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
                        let result = Command::new("/usr/bin/nodalix-settings")
                            .args(["--page", page])
                            .spawn();
                        match result {
                            Ok(mut child) => {
                                std::thread::spawn(move || child.wait());
                            }
                            Err(error) => {
                                self.error = Some(format!("No se pudo abrir Ajustes. {error}"));
                            }
                        }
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
        let accent = look.color(look.palette.accent_default);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 12.0), Sense::hover());
        let start = rect.left();
        let boot_end = start + (rect.width() * BOOT as f32 / (space + BOOT) as f32).max(10.0);
        let middle = boot_end + (rect.right() - boot_end) * root as f32 / space as f32;
        for (left, right, color) in [
            (start, boot_end, look.quiet()),
            (boot_end, middle, accent),
            (
                middle,
                rect.right(),
                look.color(look.palette.status_success_fg),
            ),
        ] {
            if right > left {
                ui.painter().rect_filled(
                    Rect::from_x_y_ranges(left + 1.0..=right - 1.0, rect.y_range()),
                    5,
                    color,
                );
            }
        }
        let mut legend = format!(
            "Arranque  2 GiB     ·     Sistema  {:.1} GiB",
            root as f64 / 1024.0
        );
        if home > 0 {
            legend += &format!("     ·     Archivos  {:.1} GiB", home as f64 / 1024.0);
        }
        kit::quiet(ui, look, &legend);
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
                "Revisar configuración",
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
        ui.horizontal_wrapped(|ui| {
            if self.stage == Stage::Region {
                if kit::button(ui, look, "Probar Nodalix").clicked() {
                    ui.ctx().send_viewport_cmd(ViewportCommand::Close);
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
                return;
            }
            ui.add_enabled_ui(enabled, |ui| {
                if kit::primary(ui, look, label).clicked() {
                    self.error = None;
                    if next == Stage::Installing {
                        self.begin(ui);
                    } else {
                        self.stage = next;
                    }
                }
            });
        });
    }

    fn page(&mut self, ui: &mut Ui, shell: &Shell) {
        let look = &shell.look;
        let accent = look.color(look.palette.accent_default);
        let (track, _) = ui.allocate_exact_size(vec2(ui.available_width(), 5.0), Sense::hover());
        let step = track.width() / 5.0;
        for i in 0..5 {
            let x = track.left() + i as f32 * step;
            let color = if i <= self.stage.index() {
                accent
            } else {
                look.color(look.palette.control_bg_pressed)
            };
            ui.painter().rect_filled(
                Rect::from_x_y_ranges(x..=x + step - 5.0, track.y_range()),
                3,
                color,
            );
        }
        ui.label(
            RichText::new(self.stage.heading())
                .font(look.strong(28.0))
                .color(look.ink()),
        );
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
            Stage::Installing => {
                kit::group(ui, look, "Mantén el equipo conectado", "", |rows| {
                    for (n, title) in STEPS.iter().enumerate() {
                        rows.row("", title, "", |ui| {
                            if self.progress == n {
                                kit::spinner(ui, look);
                            } else {
                                kit::value(
                                    ui,
                                    look,
                                    if self.progress > n {
                                        "Listo"
                                    } else {
                                        "Pendiente"
                                    },
                                );
                            }
                        });
                    }
                });
            }
            Stage::Finished => {
                kit::quiet(ui,look,"Retira el medio de instalación cuando el equipo se apague y entra con tu nueva cuenta.");
                if kit::primary(ui, look, "Reiniciar").clicked() {
                    match Command::new("/usr/bin/systemctl").arg("reboot").status() {
                        Ok(s) if s.success() => {}
                        _ => {
                            self.error =
                                Some("Usa el menú de apagado para reiniciar el equipo.".into())
                        }
                    }
                }
            }
        }
        self.navigate(ui, shell);
    }
}

impl Screen for Installer {
    fn ui(&mut self, ui: &mut Ui, shell: &mut Shell) {
        self.receive();
        let look = &shell.look;
        let (header, content) = window::frame(ui, look);
        let stage = [
            "1 de 5 · Equipo",
            "2 de 5 · Disco",
            "3 de 5 · Cuenta",
            "4 de 5 · Revisión",
            "5 de 5 · Instalación",
            "Finalizado",
        ][self.stage.index()];
        window::header(ui, look, header, "Instalar Nodalix", stage, |_| {}, |_| {});
        let mut body = ui.new_child(UiBuilder::new().max_rect(content));
        kit::page(&mut body, stage, |ui| self.page(ui, shell));
        window::edges(ui);
    }
    fn close(&mut self, _shell: &mut Shell) -> bool {
        self.stage != Stage::Installing
    }
    fn title(&self) -> String {
        "Instalar Nodalix".into()
    }
}
#[cfg(test)]
mod tests {
    use super::*;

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
        let hint = |drive: &Drive| disk_hint(&Inventory::Ready(vec![drive.clone()].into()));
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
            disk_hint(&Inventory::Ready(vec![disk, second].into())),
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
                    Live::new(&bg, Inventory::Ready(vec![disk.clone()].into()))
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
