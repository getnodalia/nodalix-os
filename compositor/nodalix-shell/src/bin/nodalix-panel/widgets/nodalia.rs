// SPDX-License-Identifier: GPL-3.0-or-later
//! Extra content for installed programs. No command, document or media
//! metadata ever goes into the persistent widget layout.
use super::*;
use crate::media::Transport;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Role {
    Generic,
    Files(&'static str, &'static [&'static str]),
    Player(&'static str),
    Abaco,
}
impl Role {
    pub(super) fn subtitle(self) -> Option<&'static str> {
        match self {
            Self::Files(title, _) => Some(title),
            Self::Player(_) => Some("Reproducción"),
            Self::Abaco => Some("Cálculo rápido"),
            Self::Generic => None,
        }
    }
}

pub(super) fn key(id: &str) -> String {
    let name = id.to_ascii_lowercase();
    let id = [
        "os.nodalix.nxpm.",
        "com.nodalix.",
        "dev.danielmiguelt.",
        "com.getnodalia.",
        "org.nodalia.",
        "os.nodalix.",
    ]
    .into_iter()
    .find_map(|prefix| name.strip_prefix(prefix))
    .unwrap_or(&name);
    id.strip_prefix("nodalia-")
        .or_else(|| id.strip_prefix("nodalix-"))
        .unwrap_or(id)
        .to_owned()
}

pub(super) fn role(id: &str) -> Role {
    use Role::*;
    match key(id).as_str() {
        "pluma" => Files("Ilustraciones recientes", &["pluma", "svg"]),
        "lienzo" => Files(
            "Imágenes recientes",
            &["pcraft", "psd", "psb", "png", "jpg", "jpeg", "webp"],
        ),
        "libreoffice-impress" | "lamina" => Files("Presentaciones recientes", &["pptx", "odp"]),
        "forja" => Files("Planos recientes", &["dxf", "dwg"]),
        "torno" => Files(
            "Modelos recientes",
            &[
                "torno", "step", "stp", "stl", "iges", "igs", "3mf", "obj", "gltf", "glb",
            ],
        ),
        "vortia" => Files(
            "Geometría y mallas",
            &[
                "stl", "obj", "ply", "gltf", "glb", "step", "stp", "dxf", "msh", "wbpj", "vstruct",
                "foam",
            ],
        ),
        "trama" => Files("Diseños recientes", &["trama", "fig"]),
        "anima" => Files("Animaciones recientes", &["anima", "fla", "xfl"]),
        "code-insiders"
        | "cursor"
        | "com.cursor.cursor"
        | "sublime_text"
        | "sublime-text"
        | "com.sublimetext.four"
        | "windsurf"
        | "kate"
        | "org.kde.kate"
        | "code"
        | "vscode"
        | "com.visualstudio.code"
        | "codium"
        | "com.vscodium.codium"
        | "code-oss"
        | "zed"
        | "dev.zed.zed"
        | "codigo" => Files(
            "Código reciente",
            &[
                "md", "txt", "rs", "py", "c", "cpp", "h", "js", "ts", "html", "css", "toml",
                "json", "go",
            ],
        ),
        "geany"
        | "org.geany.geany"
        | "kwrite"
        | "org.kde.kwrite"
        | "org.gnome.texteditor"
        | "gedit"
        | "org.gnome.gedit"
        | "mousepad"
        | "org.xfce.mousepad"
        | "xed"
        | "org.x.editor"
        | "pluma-text-editor" => Files(
            "Edición reciente",
            &[
                "txt", "md", "log", "ini", "conf", "csv", "rs", "py", "js", "ts", "html", "css",
                "json", "yaml", "toml", "xml", "c", "cpp",
            ],
        ),
        "typora"
        | "io.typora.typora"
        | "marktext"
        | "com.github.marktext.marktext"
        | "apostrophe"
        | "org.gnome.gitlab.somas.apostrophe"
        | "ghostwriter"
        | "org.kde.ghostwriter" => Files("Notas recientes", &["md", "markdown", "mdown"]),
        "texstudio" | "org.texstudio.texstudio" | "texmaker" | "kile" | "org.kde.kile" => {
            Files("Documentos LaTeX", &["tex", "bib", "sty", "cls"])
        }
        "librecad" | "org.librecad.librecad" | "qcad" => Files("Planos recientes", &["dxf"]),
        "openscad" | "org.openscad.openscad" => Files("Modelos paramétricos", &["scad"]),
        "kicad" | "org.kicad.kicad" => Files("Proyectos electrónicos", &["kicad_pro", "pro"]),
        "shotcut" | "org.shotcut.shotcut" => {
            Files("Montajes recientes", &["mlt", "mp4", "mkv", "mov"])
        }
        "org.openshot.openshot" | "openshot-qt" => Files("Montajes recientes", &["osp"]),
        "musescore" | "musescore4" | "org.musescore.musescore" => {
            Files("Partituras recientes", &["mscz", "mscx", "musicxml", "mxl"])
        }
        "org.gnome.evince" | "evince" | "org.gnome.papers" | "papers" | "org.kde.okular"
        | "okular" => Files("Lecturas recientes", &["pdf", "djvu", "xps", "cbz"]),
        "org.gnome.loupe" | "loupe" | "org.kde.gwenview" | "gwenview" | "org.gnome.eog" | "eog" => {
            Files(
                "Imágenes recientes",
                &["png", "jpg", "jpeg", "webp", "bmp", "tif", "tiff"],
            )
        }
        "darktable" | "org.darktable.darktable" | "rawtherapee" | "com.rawtherapee.rawtherapee" => {
            Files(
                "Fotografías recientes",
                &[
                    "dng", "nef", "arw", "cr2", "cr3", "raf", "jpg", "jpeg", "tif", "tiff",
                ],
            )
        }
        "blender" | "org.blender.blender" => Files("Escenas recientes", &["blend"]),
        "org.freecad.freecad" | "freecad" => {
            Files("Diseños recientes", &["fcstd", "step", "stp", "dxf"])
        }
        "inkscape" | "org.inkscape.inkscape" => {
            Files("Vectores recientes", &["svg", "svgz", "pdf"])
        }
        "krita" | "org.kde.krita" => Files(
            "Lienzos recientes",
            &["kra", "ora", "psd", "png", "jpg", "jpeg"],
        ),
        "gimp" | "gimp-3.0" | "org.gimp.gimp" => Files(
            "Imágenes recientes",
            &["xcf", "psd", "png", "jpg", "jpeg", "webp"],
        ),
        "kdenlive" | "org.kde.kdenlive" => Files("Montajes recientes", &["kdenlive"]),
        "audacity" | "org.audacityteam.audacity" => {
            Files("Sesiones recientes", &["aup3", "wav", "flac", "mp3"])
        }
        "libreoffice-calc" | "celdas" => Files("Hojas de cálculo", &["xlsx", "xls", "ods", "csv"]),
        "libreoffice-writer" | "letra" => Files("Documentos recientes", &["docx", "odt", "rtf"]),
        "papel" => Files("Lecturas recientes", &["pdf"]),
        "rhythmbox" | "org.gnome.rhythmbox3" => Player("Rhythmbox"),
        "audacious" | "org.atheme.audacious" => Player("Audacious"),
        "strawberry" | "org.strawberrymusicplayer.strawberry" => Player("Strawberry"),
        "clementine" | "org.clementine_player.clementine" => Player("Clementine"),
        "elisa" | "org.kde.elisa" => Player("Elisa"),
        "vinilo" => Player("Vinilo"),
        "spotify" | "com.spotify.client" => Player("Spotify"),
        "vlc" | "org.videolan.vlc" => Player("VLC"),
        "abaco" | "calculator" | "calculadora" => Abaco,
        _ => Generic,
    }
}

impl Board {
    fn pinned(&self, check: impl Fn(Role) -> bool) -> bool {
        self.layout.order.iter().any(|kind| {
            matches!(kind,Kind::App(id)
            if check(role(id)) && self.data.apps.iter().any(|app|app.id==*id))
        })
    }
    pub fn needs_files(&self) -> bool {
        self.pinned(|r| matches!(r, Role::Files(..)))
    }
    pub fn needs_git(&self) -> bool {
        self.layout.order.iter().any(|k| {
            matches!(k, Kind::App(id)
            if projects::editor(id) && self.data.apps.iter().any(|a| a.id==*id))
        })
    }

    pub fn players(&self) -> Vec<&'static str> {
        let mut services = Vec::new();
        for kind in &self.layout.order {
            if let Kind::App(id) = kind
                && let Role::Player(service) = role(id)
                && self.data.apps.iter().any(|a| a.id == *id)
                && !services.contains(&service)
            {
                services.push(service);
            }
        }
        services
    }
}

pub(super) fn dimensions(data: &Data, id: &str) -> (f32, f32, f32) {
    let Some(app) = data.apps.iter().find(|app| app.id == id) else {
        return (56., 56., 110.);
    };
    let actions = if app.actions.is_empty() { 0. } else { 34. };
    let (min, default, max) = match role(id) {
        Role::Files(..) => (134., 166., 264.),
        Role::Abaco => (222., 242., 284.),
        Role::Player(_) => (113., 144., 174.),
        Role::Generic => (56., 56., 104.),
    };
    (min + actions, default + actions, max + actions)
}

pub(super) fn extension<'a>(file: &'a Path, formats: &[&str]) -> Option<&'a str> {
    let ext = file.extension()?.to_str()?;
    (file.is_absolute() && formats.iter().any(|f| ext.eq_ignore_ascii_case(f))).then_some(ext)
}

pub(super) fn body(
    ui: &Ui,
    palette: &Palette,
    r: Rect,
    id: &str,
    role: Role,
    board: &mut Board,
) -> Option<Vec<String>> {
    match role {
        Role::Generic => {}
        Role::Abaco if r.height() >= 165. => calculator(ui, palette, r, id),
        Role::Abaco => {}
        Role::Player(service) => {
            let Some(player) = board.data.players.get(service) else {
                tiles::line(
                    ui,
                    r.left_center() + vec2(16., 0.),
                    r.width() - 30.,
                    &format!("Abre {service} para reproducir"),
                    13.,
                    color(palette.text_secondary),
                );
                return None;
            };
            let play = if player.playing {
                signs::PAUSE
            } else {
                signs::PLAY
            };
            let tall = r.height() >= 78.;
            let anchor = if tall {
                r.center_bottom() - vec2(0., 29.)
            } else {
                r.right_center() - vec2(83., 0.)
            };
            let title = if player.title.is_empty() {
                &player.name
            } else {
                &player.title
            };
            let at = if tall {
                r.center_top() + vec2(0., 14.)
            } else {
                r.left_center() + vec2(15., 0.)
            };
            let width = if tall {
                r.width() - 28.
            } else {
                r.width() - 175.
            };
            tiles::line(
                ui,
                if tall { at - vec2(width / 2., 0.) } else { at },
                width,
                title,
                14.,
                color(palette.text_primary),
            );
            for (i, (key, sign)) in [
                (Transport::Previous, signs::PREVIOUS),
                (Transport::Toggle, play),
                (Transport::Next, signs::NEXT),
            ]
            .into_iter()
            .enumerate()
            {
                let area = Rect::from_center_size(
                    anchor + vec2((i as f32 - 1.) * 47., 0.),
                    vec2(40., 40.),
                );
                let enabled = player.allows(key);
                if i == 1 {
                    ui.painter()
                        .circle_filled(area.center(), 20., color(palette.accent_subtle));
                }
                if enabled && hit(ui, palette, area, ("player", id, i)) {
                    board.transport = Some((service, player.owner.clone(), key));
                }
                sign.paint(
                    ui,
                    area.shrink(5.),
                    if enabled {
                        palette.accent_text
                    } else {
                        palette.text_tertiary
                    },
                );
            }
        }
        Role::Files(_, formats) => {
            return project_card(ui, palette, r, id, formats, board);
        }
    }
    None
}

#[derive(Default, Clone)]
struct Calculation {
    expression: String,
    result: Option<f64>,
    error: bool,
}
impl Calculation {
    fn press(&mut self, key: &str) {
        self.error = false;
        match key {
            "C" => *self = Self::default(),
            "←" => {
                self.result = None;
                self.expression.pop();
            }
            "=" => {
                match calculadora_core::evaluate(
                    &self.expression,
                    calculadora_core::Angle::Degrees,
                    0.,
                ) {
                    Ok(n) if n.is_finite() => {
                        self.result = Some(n);
                        self.expression = calculadora_core::format_number(n, true);
                    }
                    _ => self.error = true,
                }
            }
            _ => {
                if self.result.take().is_some() && !matches!(key, "+" | "−" | "×" | "÷" | "%") {
                    self.expression.clear();
                }
                if self.expression.chars().count() < 24 {
                    self.expression.push_str(key)
                }
            }
        }
    }
}

fn calculator(ui: &Ui, palette: &Palette, r: Rect, id: &str) {
    let key = ui.scope_id().with(("abaco", id));
    let mut calc = ui
        .ctx()
        .data(|d| d.get_temp::<Calculation>(key))
        .unwrap_or_default();
    let pad = r.shrink2(vec2(12., 9.));
    let cell = vec2(pad.width() / 5., (pad.height() - 27.) / 4.);
    for (i, k) in [
        "7", "8", "9", "÷", "C", "4", "5", "6", "×", "←", "1", "2", "3", "−", "%", "0", ",", "00",
        "+", "=",
    ]
    .into_iter()
    .enumerate()
    {
        let area = Rect::from_min_size(
            pad.min + vec2((i % 5) as f32 * cell.x, 27. + (i / 5) as f32 * cell.y),
            cell,
        )
        .shrink(2.);
        let operator = i % 5 >= 3;
        let (bg, fg) = if k == "=" {
            (palette.accent_default, palette.surface_panel)
        } else if operator {
            (palette.accent_subtle, palette.accent_text)
        } else {
            (palette.surface_raised, palette.text_primary)
        };
        ui.painter().rect_filled(area, 10., color(bg));
        if hit(ui, palette, area, ("key", id, i)) {
            calc.press(k);
            ui.ctx().data_mut(|d| d.insert_temp(key, calc.clone()));
        }
        ui.painter().text(
            area.center(),
            Align2::CENTER_CENTER,
            k,
            FontId::proportional(15.),
            color(fg),
        );
    }
    let text = if calc.error {
        "Revisa la operación"
    } else if calc.expression.is_empty() {
        "0"
    } else {
        &calc.expression
    };
    let size = if text.chars().count() > 16 { 13. } else { 21. };
    ui.painter().text(
        pad.right_top() - vec2(5., -9.),
        Align2::RIGHT_CENTER,
        text,
        FontId::proportional(size),
        color(palette.text_primary),
    );
}

fn folder(ui: &Ui, at: Pos2, ink: Color32) {
    let p = ui.painter();
    p.rect_filled(
        Rect::from_min_size(at - vec2(8., 6.), vec2(8., 4.)),
        2.,
        ink,
    );
    p.rect_stroke(
        Rect::from_center_size(at + vec2(0., 1.), vec2(16., 11.)),
        2.,
        Stroke::new(1.35, ink),
        egui::StrokeKind::Middle,
    );
    p.hline(at.x - 7.5..=at.x + 7.5, at.y - 1.6, Stroke::new(1., ink));
}

/// Use a quieter tint for the file type and a stronger one for the main action.
fn project_ink(id: &str, palette: &Palette) -> Color32 {
    let (day, night) = match key(id).as_str() {
        "torno" | "freecad" | "org.freecad.freecad" | "blender" | "org.blender.blender" => {
            ([148, 80, 10], [255, 191, 102])
        }
        "lienzo" | "krita" | "org.kde.krita" | "anima" | "gimp" | "trama" => {
            ([114, 65, 161], [213, 170, 255])
        }
        "pluma" | "lamina" | "libreoffice-impress" | "inkscape" | "org.inkscape.inkscape" => {
            ([165, 50, 82], [255, 158, 179])
        }
        "letra"
        | "code"
        | "vscode"
        | "com.visualstudio.code"
        | "codigo"
        | "dev.zed.zed"
        | "zed" => ([35, 85, 162], [133, 197, 255]),
        _ => return color(palette.accent_default),
    };
    let [red, green, blue] = if color(palette.text_primary).r() > color(palette.surface_panel).r() {
        night
    } else {
        day
    };
    Color32::from_rgb(red, green, blue)
}

/// Keep the current list and page local to this display. Never save paths in the layout.
#[derive(Clone, Copy, Default)]
struct Page {
    git: bool,
    index: usize,
}

fn current(ui: &Ui, id: &str) -> Page {
    ui.ctx()
        .data(|d| d.get_temp::<Page>(ui.scope_id().with(("shelf-page", id))))
        .unwrap_or_default()
}

pub(super) fn git_view(ui: &Ui, id: &str) -> bool {
    current(ui, id).git
}

fn capacity(r: Rect) -> usize {
    (((r.height() - 44.) / 32.) as usize).max(1)
}

pub(super) fn pages(
    ui: &Ui,
    palette: &Palette,
    head: &mut Rect,
    r: Rect,
    id: &str,
    formats: &[&str],
    board: &Board,
) {
    let key = ui.scope_id().with(("shelf-page", id));
    let mut page = current(ui, id);
    let mut chip = |caption: &str, width: f32| {
        let rect = Rect::from_center_size(
            head.right_center() - vec2(12. + width * 0.5, 0.),
            vec2(width, 26.),
        );
        head.max.x -= width + 6.;
        ui.painter()
            .rect_filled(rect, 11., color(palette.accent_subtle));
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            caption,
            FontId::proportional(11.),
            color(palette.accent_text),
        );
        hit(ui, palette, rect, ("shelf-chip", id, caption))
    };
    if projects::editor(id) && !board.data.projects.is_empty() {
        if chip(
            if page.git { "Archivos" } else { "Git" },
            if page.git { 58. } else { 40. },
        ) {
            page = Page {
                git: !page.git,
                index: 0,
            };
        }
    } else {
        page.git = false;
    }
    let len = if page.git {
        board.data.projects.len()
    } else {
        board
            .data
            .files
            .iter()
            .filter(|p| extension(p, formats).is_some())
            .count()
    };
    let total = len.div_ceil(capacity(r)).max(1);
    page.index = page.index.min(total - 1);
    if total > 1 && chip(&format!("{}/{}", page.index + 1, total), 42.) {
        page.index = (page.index + 1) % total;
    }
    ui.ctx().data_mut(|d| d.insert_temp(key, page));
}

fn repositories(ui: &Ui, palette: &Palette, r: Rect, id: &str, board: &mut Board, page: Page) {
    let limit = capacity(r);
    for (i, project) in board
        .data
        .projects
        .iter()
        .skip(page.index * limit)
        .take(limit)
        .enumerate()
    {
        let row = Rect::from_min_size(r.min + vec2(8., 32. * i as f32), vec2(r.width() - 16., 30.));
        let name = project
            .dir
            .file_name()
            .unwrap_or_default()
            .to_string_lossy();
        let split = row.width() * 0.54;
        let label = Rect::from_min_max(
            row.left_top() + vec2(split, 3.),
            row.right_bottom() - vec2(6., 3.),
        );
        ui.painter()
            .rect_filled(label, 8., color(palette.accent_subtle));
        tiles::line(
            ui,
            row.left_center() + vec2(8., 0.),
            split - 16.,
            &name,
            13.,
            color(palette.text_primary),
        );
        tiles::line(
            ui,
            label.left_center() + vec2(8., 0.),
            label.width() - 16.,
            &project.branch,
            12.,
            color(palette.accent_text),
        );
        if hit(ui, palette, row, ("workspace", id, &project.dir)) {
            board
                .actions
                .ask(id, projects::Intent::Workspace(project.dir.clone()));
        }
    }
}

fn project_card(
    ui: &Ui,
    palette: &Palette,
    r: Rect,
    id: &str,
    formats: &[&str],
    board: &mut Board,
) -> Option<Vec<String>> {
    use projects::Intent;
    let accent = project_ink(id, palette);
    let subtle = color(palette.surface_raised).lerp_to_gamma(accent, 0.12);
    let at = r.bottom() - 44.;
    let limit = capacity(r);
    let page = current(ui, id);
    if page.git {
        repositories(ui, palette, r, id, board, page);
    }
    let mut rows = 0;
    for (file, ext) in board
        .data
        .files
        .iter()
        .filter_map(|path| Some((path, extension(path, formats)?)))
        .skip(page.index * limit)
        .take(if page.git { 0 } else { limit })
    {
        let row = Rect::from_min_size(
            r.min + vec2(7., 32. * rows as f32),
            vec2(r.width() - 14., 30.),
        );
        let chip = Rect::from_center_size(row.left_center() + vec2(31., 0.), vec2(49., 21.));
        ui.painter().rect_filled(chip, 7., subtle);
        ui.painter().text(
            chip.center(),
            Align2::CENTER_CENTER,
            ext.to_ascii_uppercase(),
            FontId::proportional(if ext.len() > 6 { 8.5 } else { 10. }),
            accent,
        );
        let name = file.file_stem().unwrap_or_default().to_string_lossy();
        tiles::line(
            ui,
            row.left_center() + vec2(66., 0.),
            row.width() - 112.,
            &name,
            13.,
            color(palette.text_primary),
        );
        let mut open = row;
        open.max.x -= 36.;
        let reveal = Rect::from_min_max(open.right_top(), row.max);
        folder(ui, reveal.center(), color(palette.text_secondary));
        if hit(ui, palette, reveal, ("reveal", id, file)) {
            return Some(vec![
                "nodalix-archivador".into(),
                "--select".into(),
                file.display().to_string(),
            ]);
        }
        if hit(ui, palette, open, ("open-file", id, file)) {
            board.actions.ask(id, Intent::Recent(file.clone()));
        }
        rows += 1;
    }
    if !page.git && rows == 0 {
        tiles::line(
            ui,
            pos2(r.left() + 16., (r.top() + at) * 0.5),
            r.width() - 30.,
            "Sin archivos recientes visibles",
            13.,
            color(palette.text_secondary),
        );
    }
    let create = projects::starter(id);
    let folder_ok = projects::folders(id);
    let width = (r.width()
        - 26.
        - if folder_ok { 43. } else { 0. }
        - if create.is_some() { 7. } else { 0. })
        / if create.is_some() { 2. } else { 1. };
    let mut x = r.left() + 13.;
    let mut button = |caption: &str, intent: Intent, primary: bool, span: f32| {
        let area = Rect::from_min_size(pos2(x, at), vec2(span, 32.));
        let fill = if primary { accent } else { subtle };
        let ink = if primary {
            color(palette.surface_panel)
        } else {
            accent
        };
        ui.painter().rect_filled(area, 12., fill);
        if hit(ui, palette, area, ("action", id, caption)) {
            board.actions.ask(id, intent);
        }
        if caption.is_empty() {
            folder(ui, area.center(), ink);
        } else {
            ui.painter().text(
                area.center(),
                Align2::CENTER_CENTER,
                caption,
                FontId::proportional(13.),
                ink,
            );
        }
        x += span + 7.;
    };
    if let Some(ext) = create {
        let caption = match ext {
            "caso" => "+  Nuevo caso",
            "png" => "+  Lienzo",
            "md" => "+  Archivo",
            _ => "+  Nuevo",
        };
        button(caption, Intent::New, true, width);
    }
    button("Abrir…", Intent::Open, create.is_none(), width);
    if folder_ok {
        button("", Intent::Folder, false, 36.);
    }
    None
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn file_cards_match_only_their_formats() {
        let Role::Files(_, types) = role("dev.danielmiguelt.Torno") else {
            panic!()
        };
        assert_eq!(
            extension(Path::new("/a b/Asamblea.StEp"), types),
            Some("StEp")
        );
        assert!(extension(Path::new("/a/archivo.stl.desktop"), types).is_none());
        assert!(extension(Path::new("relativo.stl"), types).is_none());
        assert_eq!(role("nodalix-calculator"), Role::Abaco);
        assert_eq!(role("nodalia-vinilo"), Role::Player("Vinilo"));
        assert_eq!(role("otro-vinilo"), Role::Generic);
        assert_eq!(role("org.other.Torno"), Role::Generic);
        assert_eq!(
            role("os.nodalix.nxpm.torno"),
            role("dev.danielmiguelt.Torno")
        );
    }
    #[test]
    fn pad_supports_chaining_correction_and_recovery() {
        let mut calc = Calculation::default();
        for key in ["1", ",", "5", "×", "4", "=", "+", "7", "←", "3", "="] {
            calc.press(key);
        }
        assert_eq!(calc.result, Some(9.));
        for key in ["÷", "0", "="] {
            calc.press(key);
        }
        assert!(calc.error);
        for key in ["C", "2", "+", "2", "="] {
            calc.press(key);
        }
        assert_eq!(calc.result, Some(4.));
    }
}
