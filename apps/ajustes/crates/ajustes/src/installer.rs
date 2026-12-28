// SPDX-License-Identifier: GPL-3.0-or-later
//! Live ISO only. Run as the desktop user until the explicit installer handover.

use std::path::Path;
use std::process::{Command, ExitCode};

use nodalix_nui::ui::{RichText, Ui, UiBuilder, ViewportCommand};
use nodalix_nui::{window, Screen, Shell, Spec};

use crate::kit;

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
    error: Option<String>,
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
    fn options(&self) -> [&'static str; 3] {
        let [lang, keyboard, zone] = self.choice;
        [LANGUAGES[lang].1, KEYBOARDS[keyboard].1, ZONES[zone].1]
    }

    fn launch(&mut self, ui: &Ui) {
        if !self.live || !self.review {
            return;
        }
        let result = Command::new("/usr/bin/nodalix-terminal")
            .args([
                "--title=Install-Nodalix",
                "--",
                "/usr/bin/sudo",
                "/usr/local/bin/nodalix-install",
                "--regional",
            ])
            .args(self.options())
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
        if self.review {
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
                ui.add_enabled_ui(self.live, |ui| {
                    if kit::primary(ui, look, "Continuar en Terminal").clicked() {
                        self.launch(ui);
                    }
                });
            } else {
                if kit::button(ui, look, "Probar Nodalix").clicked() {
                    ui.ctx().send_viewport_cmd(ViewportCommand::Close);
                }
                if kit::primary(ui, look, "Revisar configuración").clicked() {
                    self.error = None;
                    self.review = true;
                }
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
    fn both_live_pages_render_without_an_installation_medium() {
        use egui_kittest::kittest::Queryable;
        use egui_kittest::Harness;

        let mut screen = Harness::builder()
            .with_size([800.0, 720.0])
            .build_ui_state(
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
