//! Appearance: colour scheme, accent, backgrounds, themes, fonts, text size and animations, all
//! GNOME settings the shell and the apps already read.

use ajustes_core::themes::{self, Theme};
use gio::prelude::*;
use nodalix_icons::{roots, Icons, Lookup};
use nodalix_nui::accent::{icons, Tone, ACCENTS};
use nodalix_nui::dialogs::{heading, sheet};
use nodalix_nui::theme::{focus_ring, Look};
use nodalix_nui::ui::{self, pos2, vec2, CornerRadius, Id, Rect, Sense, Stroke, Ui, WidgetInfo};
use nodalix_nui::{forms, widgets, Reply};
use pango::prelude::*;

use super::backgrounds::Backgrounds;
use crate::app::{Cx, Page};
use crate::bg::Bg;
use crate::gs::{self, Gs};
use crate::i18n::tr;
use crate::kit;

const SCHEMA: &str = "org.gnome.desktop.interface";

/// `(label, gsettings value)` for the colour scheme. There is no "follow the system" choice: this
/// is where the system's style is decided, so it is always one of the two.
const SCHEMES: [(&str, &str); 2] = [("Light", "prefer-light"), ("Dark", "prefer-dark")];
/// The bar and the rest of each style's preview, which look light or dark whatever the window's
/// own theme is.
const PREVIEWS: [(&str, &str); 2] = [("#ffffff", "#f2f2f2"), ("#3a3a3e", "#242428")];
const FONTS: [(&str, &str, &str); 3] = [
    ("font-name", "Interface font", "text"),
    ("document-font-name", "Document font", "file"),
    ("monospace-font-name", "Monospace font", "terminal"),
];

/// Where `value` is among `values`; the first one when it is none of them, as for a `default`.
fn index_of<'a>(values: impl IntoIterator<Item = &'a str>, value: &str) -> usize {
    values.into_iter().position(|v| v == value).unwrap_or(0)
}

/// What a stored colour scheme becomes. GNOME's `default` means "no preference", which every app
/// draws as light, so a desktop that has it is light and is saved as such; the page no longer
/// offers it.
fn settled_scheme(stored: &str) -> Option<&'static str> {
    match stored {
        "prefer-light" | "prefer-dark" => None,
        _ => Some("prefer-light"),
    }
}

/// Saves a `default` colour scheme (what an older Settings could leave) as light. Call once at
/// startup.
pub fn settle_style() {
    let Some(interface) = gs::open(SCHEMA).filter(|g| g.has("color-scheme")) else {
        return;
    };
    let settings = interface.settings();
    if !settings.is_writable("color-scheme") {
        return;
    }
    if let Some(wanted) = settled_scheme(&settings.string("color-scheme")) {
        let _ = settings.set_string("color-scheme", wanted);
    }
}

/// The themes in the system and user icon folders.
fn installed_themes() -> Vec<Theme> {
    let mut roots = vec![
        glib::user_data_dir().join("icons"),
        glib::home_dir().join(".icons"),
        std::path::PathBuf::from("/usr/local/share/icons"),
        std::path::PathBuf::from("/usr/share/icons"),
    ];
    for dir in glib::system_data_dirs() {
        roots.push(dir.join("icons"));
    }
    let languages = glib::language_names();
    let languages: Vec<&str> = languages.iter().map(|l| l.as_str()).collect();
    let mut out = Vec::new();
    for root in roots {
        let Ok(entries) = std::fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(index) = std::fs::read_to_string(path.join("index.theme")) else {
                continue;
            };
            let Some(id) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if let Some(theme) =
                themes::classify(id, &index, path.join("cursors").is_dir(), &languages)
            {
                out.push(theme);
            }
        }
    }
    out
}

/// A font and its styles.
struct Family {
    name: String,
    /// The style's name and what it stands for.
    faces: Vec<(String, pango::FontDescription)>,
}

fn families() -> Vec<Family> {
    let mut families: Vec<Family> = pangocairo::FontMap::default()
        .list_families()
        .iter()
        .map(|family| Family {
            name: family.name().to_string(),
            faces: family
                .list_faces()
                .iter()
                .map(|face| (face.face_name().to_string(), face.describe()))
                .collect(),
        })
        .collect();
    families.sort_by_key(|f| f.name.to_lowercase());
    families
}

/// The sheet where a font, its style and its size are chosen.
struct FontPicker {
    id: Id,
    key: &'static str,
    title: &'static str,
    families: Vec<Family>,
    filter: String,
    /// Where `families` has the chosen one.
    family: Option<usize>,
    face: usize,
    size: f64,
    /// What is stored, kept for what the sheet does not offer.
    current: pango::FontDescription,
    /// The list has not been moved to the chosen family yet.
    reveal: bool,
}

impl FontPicker {
    fn new(id: Id, key: &'static str, title: &'static str, stored: &str) -> Self {
        let current = pango::FontDescription::from_string(stored);
        let families = families();
        let name = current.family().map(|f| f.to_string()).unwrap_or_default();
        let family = families.iter().position(|f| f.name == name);
        let face = family
            .and_then(|at| {
                families[at].faces.iter().position(|(_, face)| {
                    face.weight() == current.weight() && face.style() == current.style()
                })
            })
            .unwrap_or(0);
        let size = if current.size() > 0 {
            f64::from(current.size()) / f64::from(pango::SCALE)
        } else {
            11.0
        };
        Self {
            id,
            key,
            title,
            families,
            filter: String::new(),
            family,
            face,
            size,
            current,
            reveal: true,
        }
    }

    /// The choice as the string GNOME stores.
    fn chosen(&self) -> String {
        let mut font = match self.family.map(|at| &self.families[at]) {
            Some(family) => {
                let mut font = family
                    .faces
                    .get(self.face)
                    .map_or_else(|| self.current.clone(), |(_, face)| face.clone());
                font.set_family(&family.name);
                font
            }
            None => self.current.clone(),
        };
        font.set_size((self.size * f64::from(pango::SCALE)).round() as i32);
        font.to_string()
    }

    /// Draws the sheet. `Some(Some(font))` when a font was accepted, `Some(None)` when the sheet
    /// was left.
    fn show(&mut self, ctx: &ui::Context, look: &Look) -> Option<Option<String>> {
        let mut answer = None;
        let left = sheet(ctx, look, self.id, 440.0, |ui| {
            heading(ui, look, tr(self.title));
            forms::field(ui, look, &mut self.filter, tr("Search"), 1);
            ui.add_space(8.0);
            let wanted = self.filter.to_lowercase();
            ui::ScrollArea::vertical()
                .id_salt("font families")
                .max_height(240.0)
                .auto_shrink(false)
                .show(ui, |ui| {
                    for (at, family) in self.families.iter().enumerate() {
                        if !family.name.to_lowercase().contains(&wanted) {
                            continue;
                        }
                        let selected = self.family == Some(at);
                        let response = widgets::row(ui, look, "", &family.name, "", selected);
                        if response.clicked() {
                            self.family = Some(at);
                            self.face = family
                                .faces
                                .iter()
                                .position(|(name, _)| name == "Regular")
                                .unwrap_or(0);
                        }
                        if selected && self.reveal {
                            response.scroll_to_me(Some(ui::Align::Center));
                        }
                    }
                });
            self.reveal = false;
            ui.add_space(8.0);
            let faces: Vec<&str> = self
                .family
                .map(|at| {
                    self.families[at]
                        .faces
                        .iter()
                        .map(|(n, _)| n.as_str())
                        .collect()
                })
                .unwrap_or_default();
            forms::row(ui, look, tr("Style"), |ui| {
                if let Some(face) = kit::pick(
                    ui,
                    look,
                    "font face",
                    tr("Style"),
                    &faces,
                    Some(self.face),
                    240.0,
                ) {
                    self.face = face;
                }
            });
            forms::row(ui, look, tr("Size"), |ui| {
                if let Some(size) = kit::spin(ui, look, tr("Size"), self.size, (6.0, 72.0, 1.0)) {
                    self.size = size;
                }
            });
            let pressed = forms::foot(
                ui,
                look,
                forms::Buttons {
                    accept: tr("Choose"),
                    cancel: tr("Cancel"),
                    delete: None,
                },
                true,
            );
            if pressed.accept {
                answer = Some(Some(self.chosen()));
            } else if pressed.cancel {
                answer = Some(None);
            }
        });
        answer.or(left.then_some(None))
    }
}

/// The outline of a preview card, which says whether it is the chosen one, and its name below.
fn card_frame(
    ui: &Ui,
    look: &Look,
    rect: Rect,
    preview: Rect,
    response: &ui::Response,
    chosen: bool,
    label: &str,
) {
    let round = CornerRadius::same(10);
    let (width, color) = if chosen {
        (3.0, look.color(look.palette.accent_default))
    } else {
        (1.0, look.color(look.palette.border_subtle))
    };
    ui.painter().rect_stroke(
        preview,
        round,
        Stroke::new(width, color),
        ui::StrokeKind::Outside,
    );
    if response.has_focus() {
        ui.painter().rect_stroke(
            preview.expand(3.0),
            round,
            focus_ring(look),
            ui::StrokeKind::Outside,
        );
    }
    ui.painter().text(
        pos2(rect.center().x, rect.bottom() - 10.0),
        ui::Align2::CENTER_CENTER,
        label,
        look.regular(13.0),
        look.ink(),
    );
}

/// The two style choices as preview cards: what each would look like.
fn style_cards(ui: &mut Ui, look: &Look, interface: &gio::Settings) {
    const CARD: ui::Vec2 = ui::Vec2::new(148.0, 116.0);
    const GAP: f32 = 16.0;
    let current = interface.string("color-scheme");
    let selected = index_of(SCHEMES.iter().map(|(_, value)| *value), &current);
    ui.add_enabled_ui(interface.is_writable("color-scheme"), |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            ui.add_space(((ui.available_width() - (CARD.x * 2.0 + GAP)) / 2.0).max(0.0));
            for (at, ((label, value), (bar, body))) in SCHEMES.iter().zip(PREVIEWS).enumerate() {
                let (rect, response) = ui.allocate_exact_size(CARD, Sense::click());
                let chosen = at == selected;
                response.widget_info(|| {
                    WidgetInfo::selected(ui::Role::RadioButton, true, chosen, tr(label))
                });
                let preview = Rect::from_min_size(rect.min + vec2(10.0, 6.0), vec2(128.0, 84.0));
                let round = CornerRadius::same(10);
                ui.painter().rect_filled(preview, round, widgets::hex(body));
                let top = Rect::from_min_size(preview.min, vec2(preview.width(), 15.0));
                ui.painter().rect_filled(
                    top,
                    CornerRadius {
                        nw: 10,
                        ne: 10,
                        sw: 0,
                        se: 0,
                    },
                    widgets::hex(bar),
                );
                card_frame(ui, look, rect, preview, &response, chosen, tr(label));
                if response.clicked() && !chosen {
                    let _ = interface.set_string("color-scheme", value);
                }
            }
        });
    });
}

/// One drawing of the system's own applications: its theme and the files of its samples.
struct IconStyle {
    theme: Theme,
    samples: [Option<String>; SAMPLES.len()],
}

/// Each slot keeps its position even if a theme omits an app. Draw the
/// corresponding NodUI glyph while the native icon is loading or unavailable.
const SAMPLES: [(&str, &str); 6] = [
    ("os.nodalix.Notes", "note"),
    ("os.nodalix.Calendar", "calendar"),
    ("os.nodalix.Weather", "sun"),
    ("dev.danielmiguelt.Brujula", "globe"),
    ("os.nodalix.Settings", "settings"),
    ("os.nodalix.Store", "package"),
];

/// The styles there are to choose from; none when there is only the one.
fn icon_styles(themes: &[Theme]) -> Vec<IconStyle> {
    let styles = themes::styles(themes);
    if styles.len() < 2 {
        return Vec::new();
    }
    styles
        .into_iter()
        .map(|theme| {
            let lookup = Lookup::new(&theme.id, roots());
            let samples =
                SAMPLES.map(|(name, _)| lookup.find(name, 64)?.to_str().map(str::to_owned));
            IconStyle { theme, samples }
        })
        .collect()
}

/// The styles of the system's applications as cards with some of their icons.
fn icon_cards(
    ui: &mut Ui,
    look: &Look,
    interface: &gio::Settings,
    icons: &mut Icons,
    styles: &[IconStyle],
) {
    const CARD: ui::Vec2 = ui::Vec2::new(196.0, 156.0);
    const GAP: f32 = 16.0;
    const ICON: f32 = 48.0;
    const STEP: f32 = 56.0;
    let current = interface.string("icon-theme");
    ui.add_enabled_ui(interface.is_writable("icon-theme"), |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(GAP, GAP);
            let used = styles.len() as f32 * (CARD.x + GAP) - GAP;
            ui.add_space(((ui.available_width() - used) / 2.0).max(0.0));
            for style in styles {
                let (rect, response) = ui.allocate_exact_size(CARD, Sense::click());
                let chosen = style.theme.id == current.as_str();
                response.widget_info(|| {
                    WidgetInfo::selected(ui::Role::RadioButton, true, chosen, &style.theme.name)
                });
                let preview = Rect::from_min_size(
                    rect.min + vec2(4.0, 6.0),
                    vec2(CARD.x - 8.0, CARD.y - 32.0),
                );
                ui.painter().rect_filled(
                    preview,
                    CornerRadius::same(10),
                    look.color(look.palette.surface_sunken),
                );
                let first = preview.center() - vec2(STEP + ICON / 2.0, (STEP + ICON) / 2.0);
                for (at, file) in style.samples.iter().enumerate() {
                    let place = vec2((at % 3) as f32, (at / 3) as f32) * STEP;
                    let place = Rect::from_min_size(first + place, ui::Vec2::splat(ICON));
                    if !file
                        .as_deref()
                        .is_some_and(|path| icons.paint(ui, place, path))
                    {
                        let ink = if chosen {
                            look.color(look.palette.accent_default)
                        } else {
                            look.quiet()
                        };
                        ui.painter()
                            .rect_filled(place, 12, look.color(look.palette.surface_panel));
                        widgets::icon(ui, place.shrink(8.), SAMPLES[at].1, ink);
                    }
                }
                card_frame(
                    ui,
                    look,
                    rect,
                    preview,
                    &response,
                    chosen,
                    &style.theme.name,
                );
                if response.clicked() && !chosen {
                    let _ = interface.set_string("icon-theme", &style.theme.id);
                }
            }
        });
    });
}

/// Keep the two preferences independent from the selected icon theme.
/// The same controls work for both the glass and flat bundles.
fn app_icon_options(ui: &mut Ui, look: &Look, settings: &gio::Settings, failed: &mut bool) {
    let colors = [
        (tr("Original colors"), "original"),
        (tr("System accent"), "accent"),
    ];
    let modes = [
        (tr("Automatic"), "auto"),
        (tr("Light"), "light"),
        (tr("Dark"), "dark"),
    ];
    kit::group(ui, look, "", "", |rows| {
        for (key, title, choices) in [
            (icons::COLOR, tr("Icon colors"), colors.as_slice()),
            (icons::MODE, tr("Icon mode"), modes.as_slice()),
        ] {
            let current = settings.string(key);
            let mut selected = choices
                .iter()
                .position(|&(_, value)| current == value)
                .unwrap_or(0);
            let names: Vec<_> = choices.iter().map(|&(name, _)| name).collect();
            let available = rows.next();
            ui::Frame::NONE
                .inner_margin(ui::Margin::symmetric(14, 8))
                .show(available, |ui| {
                    let width = ui.available_width();
                    let control = look.size(292.).min(width);
                    let mut select = |ui: &mut Ui| {
                        ui.add_enabled_ui(settings.is_writable(key), |ui| {
                            ui.push_id(key, |ui| {
                                let next = if control < look.size(255.) {
                                    kit::pick(ui, look, key, title, &names, Some(selected), control)
                                } else {
                                    widgets::segmented(
                                        ui,
                                        look,
                                        vec2(control, look.size(34.)),
                                        &names,
                                        &mut selected,
                                    )
                                    .then_some(selected)
                                };
                                if let Some(at) = next {
                                    *failed = settings.set_string(key, choices[at].1).is_err();
                                    ui.ctx().request_repaint();
                                }
                            });
                        });
                    };
                    if width >= control + look.size(105.) {
                        ui.horizontal(|ui| {
                            ui.label(
                                ui::RichText::new(title)
                                    .font(look.medium(14.))
                                    .color(look.ink()),
                            );
                            ui.with_layout(ui::Layout::right_to_left(ui::Align::Center), select);
                        });
                    } else {
                        ui.vertical(|ui| {
                            kit::quiet(ui, look, title);
                            ui.add_space(5.);
                            select(ui);
                        });
                    }
                });
        }
    });
    if *failed {
        kit::banner(ui, look, tr("Could not save icon settings."));
    }
}

/// Keep complete rows centred even in the narrow pane of a tiled window.
fn accent_columns(width: f32) -> usize {
    let fits = ((width - 12.0) / 44.).floor() as usize;
    [9, 5, 3, 2, 1]
        .into_iter()
        .find(|&n| n <= fits)
        .unwrap_or(1)
}

fn accent_swatches(ui: &mut Ui, look: &Look, interface: &gio::Settings, failed: &mut bool) {
    let current = interface.string("accent-color");
    let selected = Tone::from_key(&current);
    let writable = interface.is_writable("accent-color");
    kit::group(
        ui,
        look,
        tr("Accent color"),
        tr("Applies to controls, system icons and compatible apps."),
        |rows| {
            let ui = rows.next();
            ui.add_space(12.);
            ui.add_enabled_ui(writable, |ui| {
                let columns = accent_columns(ui.available_width());
                ui.spacing_mut().item_spacing.y = 12.;
                for row in ACCENTS.chunks(columns) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 12.;
                        let used = row.len() as f32 * 44. - 12.;
                        ui.add_space(((ui.available_width() - used) / 2.).max(0.));
                        for &(label, key, hex) in row {
                            let chosen = current == key;
                            let response = ui
                                .push_id(key, |ui| {
                                    kit::swatch(ui, look, widgets::hex(hex), chosen, tr(label))
                                })
                                .inner;
                            if response.clicked() && !chosen {
                                *failed = interface.set_string("accent-color", key).is_err();
                                ui.ctx().request_repaint();
                            }
                        }
                    });
                }
            });
            ui.add_space(12.);
            let name = selected
                .map(|tone| tr(tone.label()))
                .unwrap_or(tr("Default"));
            rows.row("", name, "", |ui| {
                let overridden = interface.user_value("accent-color").is_some();
                ui.add_enabled_ui(writable && overridden, |ui| {
                    if kit::button(ui, look, tr("Reset color")).clicked() {
                        interface.reset("accent-color");
                        *failed = false;
                        ui.ctx().request_repaint();
                    }
                });
            });
        },
    );
    if *failed {
        kit::banner(ui, look, tr("Could not save the accent color."));
    }
}

/// A list of installed themes for a key that stores a theme's folder name.
fn theme_row(
    rows: &mut kit::Rows<'_>,
    interface: &Gs,
    key: &'static str,
    title: &str,
    icon: &str,
    list: &[Theme],
) {
    if !interface.has(key) {
        return;
    }
    let settings = interface.settings();
    let current = settings.string(key).to_string();
    let mut ids: Vec<&str> = list.iter().map(|t| t.id.as_str()).collect();
    let mut names: Vec<&str> = list.iter().map(|t| t.name.as_str()).collect();
    // The theme in use is shown even when it was not found in the folders.
    if !ids.contains(&current.as_str()) {
        ids.push(&current);
        names.push(&current);
    }
    let selected = ids.iter().position(|i| *i == current);
    let look = rows.look();
    rows.row(icon, title, "", |ui| {
        ui.add_enabled_ui(settings.is_writable(key), |ui| {
            if let Some(at) = kit::pick(ui, look, key, title, &names, selected, 240.0) {
                if let Some(id) = ids.get(at) {
                    let _ = settings.set_string(key, id);
                }
            }
        });
    });
}

pub struct Appearance {
    accent_failed: bool,
    icons_failed: bool,
    app_icons: Option<Gs>,
    interface: Option<Gs>,
    icon_themes: Vec<Theme>,
    cursor_themes: Vec<Theme>,
    icon_styles: Vec<IconStyle>,
    backgrounds: Backgrounds,
    font: Option<FontPicker>,
}

impl Appearance {
    pub fn new(bg: &Bg) -> Self {
        let all = installed_themes();
        Self {
            accent_failed: false,
            icons_failed: false,
            app_icons: gs::open(icons::SCHEMA)
                .filter(|s| s.has(icons::COLOR) && s.has(icons::MODE)),
            interface: gs::open(SCHEMA),
            icon_styles: icon_styles(&all),
            icon_themes: themes::sorted(all.clone(), false),
            cursor_themes: themes::sorted(all, true),
            backgrounds: Backgrounds::new(bg),
            font: None,
        }
    }
}

impl Page for Appearance {
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        let look = cx.look;
        let Some(interface) = self.interface.clone() else {
            gs::nothing(ui, look, &[]);
            return;
        };
        let settings = interface.settings();

        // Style: how the system looks.
        if interface.has("color-scheme") {
            ui.vertical(|ui| {
                kit::title(ui, look, tr("Style"));
                style_cards(ui, look, settings);
            });
        }
        if interface.has("accent-color") {
            accent_swatches(ui, look, settings, &mut self.accent_failed);
        }

        if (self.app_icons.is_some() || !self.icon_styles.is_empty()) && interface.has("icon-theme")
        {
            ui.vertical(|ui| {
                kit::title(ui, look, tr("App icons"));
                if !self.icon_styles.is_empty() {
                    icon_cards(ui, look, settings, &mut cx.parts.icons, &self.icon_styles);
                }
                if let Some(prefs) = &self.app_icons {
                    app_icon_options(ui, look, prefs.settings(), &mut self.icons_failed);
                }
            });
        }

        // Backgrounds: still pictures, the lock screen and animated ones.
        self.backgrounds.show(ui, cx);

        // The pieces the desktop is made of.
        let cursor_size = interface.spin("cursor-size", tr("Cursor size"), (16.0, 64.0, 8.0));
        kit::group(ui, look, tr("Desktop"), "", |rows| {
            theme_row(
                rows,
                &interface,
                "icon-theme",
                tr("Icons"),
                "grid-view",
                &self.icon_themes,
            );
            theme_row(
                rows,
                &interface,
                "cursor-theme",
                tr("Cursor"),
                "select",
                &self.cursor_themes,
            );
            if let Some(row) = cursor_size {
                row.icon("zoom").draw(rows);
            }
        });

        // Text.
        let scale = interface.spin("text-scaling-factor", tr("Text size"), (0.5, 3.0, 0.05));
        let mut open = None;
        kit::group(ui, look, tr("Text"), "", |rows| {
            for (key, title, icon) in FONTS {
                if !interface.has(key) {
                    continue;
                }
                let value = settings.string(key);
                rows.row(icon, tr(title), "", |ui| {
                    ui.add_enabled_ui(settings.is_writable(key), |ui| {
                        let pressed = kit::button(ui, look, &value);
                        ui.ctx().accesskit_node_builder(pressed.id, |node| {
                            node.set_label(format!("{}: {value}", tr(title)));
                        });
                        if pressed.clicked() {
                            open = Some((key, title, value.to_string()));
                        }
                    });
                });
            }
            if let Some(row) = scale {
                row.icon("font-size").draw(rows);
            }
        });
        if let Some((key, title, value)) = open {
            self.font = Some(FontPicker::new(cx.sheet_id(), key, title, &value));
        }

        // Motion.
        gs::group(
            ui,
            look,
            tr("Motion"),
            vec![interface.switch(
                "enable-animations",
                tr("Play animations in the interface"),
                "",
            )],
        );

        if let Some(picker) = &mut self.font {
            if let Some(answer) = picker.show(ui.ctx(), look) {
                if let Some(font) = answer {
                    let _ = settings.set_string(picker.key, &font);
                }
                self.font = None;
                ui.ctx().request_repaint();
            }
        }
    }

    fn reply(&mut self, reply: Reply, _cx: &mut Cx<'_>) {
        self.backgrounds.reply(reply);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_style_in_multiple_search_paths_does_not_create_a_picker() {
        let theme = themes::classify(
            "Nodalix-Icons",
            "[Icon Theme]\nDirectories=apps",
            false,
            &[],
        )
        .unwrap();
        assert!(icon_styles(&[theme.clone(), theme]).is_empty());
    }

    #[test]
    fn each_preview_slot_has_a_vector_icon_before_the_image_arrives() {
        for (app, icon) in SAMPLES {
            assert!(nodalix_nui::ndl::icons::get(icon).is_some(), "{app}");
        }
    }

    #[test]
    fn finds_the_index_of_a_value_and_falls_back_to_the_first() {
        let schemes = SCHEMES.iter().map(|(_, value)| *value);
        assert_eq!(index_of(schemes.clone(), "prefer-dark"), 1);
        assert_eq!(index_of(schemes.clone(), "prefer-light"), 0);
        assert_eq!(index_of(schemes.clone(), "default"), 0);
        assert_eq!(index_of(schemes, "nonsense"), 0);
        let accents = ACCENTS.iter().map(|(_, value, _)| *value);
        assert_eq!(index_of(accents, "purple"), 7);
    }

    #[test]
    fn original_icons_and_scheme_are_independent_even_in_a_narrow_pane() {
        use egui_kittest::{kittest::Queryable, Harness};
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../../compositor/data/os.nodalix.appearance.gschema.xml");
        let dir = std::env::temp_dir().join(format!("nodalix-app-icons-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        assert!(std::process::Command::new("glib-compile-schemas")
            .args(["--strict", "--schema-file"])
            .arg(path)
            .arg("--targetdir")
            .arg(&dir)
            .status()
            .unwrap()
            .success());
        let schema = gio::SettingsSchemaSource::from_directory(&dir, None, false)
            .unwrap()
            .lookup(icons::SCHEMA, false)
            .unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        for width in [320., 590.] {
            let backend = gio::memory_settings_backend_new();
            let settings = gio::Settings::new_full(&schema, Some(&backend), None);
            assert_eq!(settings.string(icons::COLOR), "original");
            assert_eq!(settings.string(icons::MODE), "auto");
            let mut shell = None;
            let mut failed = false;
            let mut harness = Harness::builder().with_size([width, 300.]).build_ui(|ui| {
                let shell =
                    shell.get_or_insert_with(|| nodalix_nui::Shell::detached(ui.ctx().clone()));
                app_icon_options(ui, &shell.look, &settings, &mut failed);
            });
            harness.run_steps(3);
            for (label, color, mode) in [
                ("System accent", "accent", "auto"),
                ("Dark", "accent", "dark"),
                ("Original colors", "original", "dark"),
                ("Light", "original", "light"),
                ("Automatic", "original", "auto"),
            ] {
                harness.get_by_label(tr(label)).click();
                harness.run_steps(3);
                assert_eq!(settings.string(icons::COLOR), color);
                assert_eq!(settings.string(icons::MODE), mode);
            }
        }
    }

    #[test]
    fn narrow_windows_wrap_the_swatches_without_cutting_the_last_one() {
        for width in 64..=1600 {
            let count = accent_columns(width as f32);
            assert!(count * 44 - 12 <= width);
        }
        assert_eq!(accent_columns(240.), 5);
        assert_eq!(accent_columns(500.), 9);
    }

    #[test]
    fn choosing_and_resetting_the_accent_uses_the_desktop_key() {
        use egui_kittest::{kittest::Queryable, Harness};
        let Some(schema) = gio::SettingsSchemaSource::default()
            .and_then(|s| s.lookup(SCHEMA, true))
            .filter(|s| s.has_key("accent-color"))
        else {
            return;
        };
        let backend = gio::memory_settings_backend_new();
        let settings = gio::Settings::new_full(&schema, Some(&backend), None);
        let initial = settings.string("accent-color");
        let (name, value) = if initial == "purple" {
            ("Red", "red")
        } else {
            ("Purple", "purple")
        };
        let mut shell = None;
        let mut failed = false;
        let mut harness = Harness::builder().with_size([320., 340.]).build_ui(|ui| {
            let shell = shell.get_or_insert_with(|| nodalix_nui::Shell::detached(ui.ctx().clone()));
            accent_swatches(ui, &shell.look, &settings, &mut failed);
        });
        harness.run_steps(3);
        harness.get_by_label(tr(name)).click();
        harness.run_steps(3);
        assert_eq!(settings.string("accent-color"), value);
        harness.get_by_label(tr("Reset color")).click();
        harness.run_steps(3);
        assert_eq!(settings.string("accent-color"), initial);
        assert!(settings.user_value("accent-color").is_none());
    }

    #[test]
    fn every_accent_has_a_colour_of_its_own() {
        let mut seen = std::collections::HashSet::new();
        for (_, value, color) in ACCENTS {
            assert!(
                color.len() == 7
                    && color.starts_with('#')
                    && color[1..].chars().all(|c| c.is_ascii_hexdigit()),
                "{value}: {color}"
            );
            assert!(seen.insert(color), "{value} repeats {color}");
        }
    }

    #[test]
    fn a_default_colour_scheme_is_saved_as_light_and_the_two_choices_are_left_alone() {
        assert_eq!(settled_scheme("default"), Some("prefer-light"));
        assert_eq!(settled_scheme(""), Some("prefer-light"));
        assert_eq!(settled_scheme("prefer-light"), None);
        assert_eq!(settled_scheme("prefer-dark"), None);
    }

    #[test]
    fn every_label_is_translated() {
        // A label without a translation would show in English on a Spanish desktop.
        let labels = SCHEMES
            .iter()
            .map(|(label, _)| *label)
            .chain(ACCENTS.iter().map(|(label, ..)| *label))
            .chain(FONTS.iter().map(|(_, label, _)| *label))
            .chain(["App icons"]);
        for label in labels {
            assert!(crate::i18n::has_translation(label), "{label}");
        }
    }
}
