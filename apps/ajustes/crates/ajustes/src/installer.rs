// SPDX-License-Identifier: GPL-3.0-or-later
//! Live ISO only. Run as the desktop user until the explicit installer handover.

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
    review: bool,
    choice: [usize; 3],
    live: bool,
    computer: String,
    inventory: Option<Live<Inventory>>,
    error: Option<String>,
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
        if !disks.is_empty() && disks.iter().all(|d| d.live || d.read_only || d.mounted) {
            return "No se ve ningún disco libre para instalar. Conecta otro disco y actualiza la lista.";
        }
    }
    "La selección del destino se hace en Archinstall."
}

pub fn run() -> ExitCode {
    nodalix_nui::run(
        Spec {
            app_id: "os.nodalix.Install",
            title: "Instalar Nodalix",
            size: [800.0, 644.0],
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
                    "Puedes revisarlos en Archinstall.",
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
                            kit::value(ui, look, &monitor_core::format_bytes(disk.bytes));
                        });
                    }
                }
            }
            if !matches!(state, Inventory::Loading)
                && rows.link("", "Actualizar discos", "").clicked()
            {
                scan(inventory);
            }
        });
    }

    fn options(&self) -> [&'static str; 3] {
        let [lang, keyboard, zone] = self.choice;
        [LANGUAGES[lang].1, KEYBOARDS[keyboard].1, ZONES[zone].1]
    }

    fn launch(&mut self, ui: &Ui) {
        if !self.live || !self.review {
            return;
        }
        let Some(hostname) = self.hostname() else {
            return;
        };
        let result = Command::new("/usr/bin/nodalix-terminal")
            .args([
                "--title=Install-Nodalix",
                "--",
                "/usr/bin/sudo",
                "/usr/local/bin/nodalix-install",
                "--regional",
            ])
            .args(self.options())
            .args(["--hostname", hostname])
            .spawn();
        match result {
            Ok(_) => ui.ctx().send_viewport_cmd(ViewportCommand::Close),
            Err(error) => self.error = Some(format!("No se pudo abrir la instalación. {error}")),
        }
    }

    fn page(&mut self, ui: &mut Ui, shell: &Shell) {
        let look = &shell.look;
        let heading = if self.review {
            "Revisa tu configuración"
        } else {
            "Bienvenido a Nodalix"
        };
        ui.label(
            RichText::new(heading)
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
        let steps = [
            ("flag", "Idioma del sistema", LANGUAGES),
            ("text-box", "Teclado", KEYBOARDS),
            ("clock", "Zona horaria", ZONES),
        ];
        kit::group(ui, look, "", "", |rows| {
            rows.row("", "Nombre del equipo", "", |ui| {
                if self.review {
                    kit::value(ui, look, self.hostname().unwrap_or_default());
                } else {
                    kit::entry(ui, look, &mut self.computer, "nodalix", false);
                }
            });
            for (i, (icon, name, choices)) in steps.into_iter().enumerate() {
                rows.row(icon, name, "", |ui| {
                    let current = self.choice[i];
                    if self.review {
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
        if self.review {
            if self.live {
                self.storage(ui, shell);
            }
            kit::group(ui, look, "Antes de instalar", "", |rows| {
                rows.row(
                    "database",
                    "Disco y cifrado",
                    "Comprueba el destino y guarda una copia de tus archivos.",
                    |_| {},
                );
                rows.row(
                    "user",
                    "Cuenta y contraseña",
                    "Se crearán en el siguiente paso.",
                    |_| {},
                );
            });
            kit::quiet(
                ui,
                look,
                "Archinstall se abrirá en Terminal. Podrás revisar los cambios antes de instalarlos.",
            );
        } else {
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
        if let Some(error) = &self.error {
            kit::banner(ui, look, error);
        }
        ui.horizontal_wrapped(|ui| {
            if self.review {
                if kit::button(ui, look, "Atrás").clicked() {
                    self.review = false;
                    self.error = None;
                }
                ui.add_enabled_ui(self.live && self.hostname().is_some(), |ui| {
                    if kit::primary(ui, look, "Continuar en Terminal").clicked() {
                        self.launch(ui);
                    }
                });
            } else {
                if kit::button(ui, look, "Probar Nodalix").clicked() {
                    ui.ctx().send_viewport_cmd(ViewportCommand::Close);
                }
                ui.add_enabled_ui(self.hostname().is_some(), |ui| {
                    if kit::primary(ui, look, "Revisar configuración").clicked() {
                        self.error = None;
                        self.review = true;
                        if let Some(inventory) = &self.inventory {
                            let busy = matches!(*inventory.get(), Inventory::Loading);
                            if !busy {
                                scan(inventory);
                            }
                        }
                    }
                });
            }
        });
    }
}

impl Screen for Installer {
    fn ui(&mut self, ui: &mut Ui, shell: &mut Shell) {
        let look = &shell.look;
        let (header, content) = window::frame(ui, look);
        let stage = if self.review { "2 de 2" } else { "1 de 2" };
        window::header(ui, look, header, "Instalar Nodalix", stage, |_| {}, |_| {});
        let mut body = ui.new_child(UiBuilder::new().max_rect(content));
        let id = if self.review { "review" } else { "setup" };
        kit::page(&mut body, id, |ui| self.page(ui, shell));
        window::edges(ui);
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
        let normal = "La selección del destino se hace en Archinstall.";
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
                    review: true,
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
        screen.state_mut().0.review = true;
        screen.run_steps(3);
        screen.get_by_label("Revisa tu configuración");
        assert!(!screen.state_mut().0.live);
    }

    #[test]
    fn selections_are_independent_and_survive_review() {
        let mut setup = Installer::default();
        assert_eq!(setup.options(), ["es_ES", "es", "Europe/Madrid"]);
        setup.choice = [2, 1, 4];
        setup.review = true;
        assert_eq!(setup.options(), ["en_US", "la-latin1", "America/Bogota"]);
        assert!(!setup.live);
    }
}
