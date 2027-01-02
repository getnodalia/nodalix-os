// SPDX-License-Identifier: GPL-3.0-or-later
use super::{
    feeds::{Gpu, Program, Weather},
    *,
};
use nodalix_shell::{apps, icons};

/// Use a bounded single line for all user-controlled labels, including refs.
pub(super) fn line(ui: &Ui, at: Pos2, width: f32, text: &str, size: f32, ink: Color32) {
    let mut job = egui::text::LayoutJob::simple_singleline(
        text.chars()
            .filter(|ch| !ch.is_control())
            .take(160)
            .collect(),
        FontId::proportional(size),
        ink,
    );
    job.wrap.max_width = width.max(1.);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = ui.painter().layout_job(job);
    ui.painter()
        .galley(at - vec2(0., galley.size().y * 0.5), galley, ink);
}

fn sky(ui: &Ui, at: Pos2, icon: &str) {
    let p = ui.painter();
    let night = icon.contains("night");
    let clear = icon.contains("clear");
    let center = if clear { at } else { at + vec2(6., -6.) };
    if clear || icon.contains("few-clouds") {
        let sun = if night {
            Color32::from_rgb(223, 235, 255)
        } else {
            Color32::from_rgb(255, 194, 71)
        };
        for i in (0..10).rev() {
            p.circle_filled(center, 12. + i as f32 * 1.35, sun.gamma_multiply(0.055));
        }
        p.circle_filled(center, 12., sun);
        if night {
            p.circle_filled(center + vec2(5., -4.), 10., Color32::from_rgb(66, 94, 152));
        } else {
            for i in 0..8 {
                let t = std::f32::consts::TAU * i as f32 / 8.;
                let v = vec2(t.cos(), t.sin());
                p.line_segment([center + v * 16., center + v * 19.], Stroke::new(1.7, sun));
            }
        }
    }
    if !clear {
        let cloud = Color32::from_rgb(244, 249, 255);
        let y = if icon.contains("few-clouds") { 6. } else { 0. };
        let at = at + vec2(-3., y);
        for (x, y, r) in [(-11., 3., 7.), (-2., -1., 10.), (9., 3., 7.)] {
            p.circle_filled(at + vec2(x, y), r, cloud);
        }
        p.rect_filled(
            Rect::from_center_size(at + vec2(-1., 6.), vec2(21., 8.)),
            3.,
            cloud,
        );
        for x in [-9., 0., 9.] {
            if icon.contains("showers") || icon.contains("storm") {
                p.line_segment(
                    [at + vec2(x, 14.), at + vec2(x - 2., 18.)],
                    Stroke::new(2., Color32::from_rgb(110, 216, 255)),
                );
            } else if icon.contains("snow") {
                p.circle_filled(at + vec2(x, 16.), 1.8, cloud);
            }
        }
    }
}

fn weather(ui: &Ui, palette: &Palette, r: Rect, w: &Weather) {
    let Some(now) = w.hours.first() else {
        label(
            ui,
            r.min + vec2(16., 32.),
            "Tiempo",
            19.,
            color(palette.text_primary),
        );
        let note = if w.note.is_empty() {
            "Abrir Tiempo y elegir ciudad"
        } else {
            &w.note
        };
        line(
            ui,
            r.min + vec2(16., 64.),
            r.width() - 28.,
            note,
            13.,
            color(palette.text_secondary),
        );
        return;
    };
    let p = ui.painter();
    let night = now.icon.contains("night");
    let id = ui.scope_id().with(("sky", night));
    let tex = ui
        .ctx()
        .data(|d| d.get_temp::<egui::TextureHandle>(id))
        .unwrap_or_else(|| {
            let end = if night {
                Color32::from_rgb(83, 74, 148)
            } else {
                Color32::from_rgb(38, 137, 162)
            };
            let base = if night {
                Color32::from_rgb(18, 30, 74)
            } else {
                Color32::from_rgb(23, 65, 123)
            };
            let colors = (0..64 * 32)
                .map(|i| {
                    let x = (i % 64) as f32 / 63.;
                    let y = (i / 64) as f32 / 31.;
                    let t = 0.15 + 0.69 * x + 0.16 * (1. - y);
                    base.lerp_to_gamma(end, t)
                        .gamma_multiply(if theme::blur_enabled() {
                            0.90 - 0.09 * y
                        } else {
                            1.
                        })
                })
                .collect();
            let texture = ui.ctx().load_texture(
                "weather-sky",
                egui::ColorImage::new([64, 32], colors),
                egui::TextureOptions::LINEAR,
            );
            ui.ctx().data_mut(|d| d.insert_temp(id, texture.clone()));
            texture
        });
    let uv = Rect::from_min_max(Pos2::ZERO, pos2(1., 1.));
    p.add(Shape::Rect(
        egui::epaint::RectShape::filled(r, 20, Color32::WHITE).with_texture(tex.id(), uv),
    ));
    let white = Color32::WHITE;
    let soft = Color32::from_white_alpha(225);
    let at = r.min + vec2(14., 0.);
    line(
        ui,
        at + vec2(0., 19.),
        r.width() - 120.,
        &w.name,
        15.,
        white,
    );
    line(
        ui,
        at + vec2(0., 38.),
        r.width() - 124.,
        &w.description,
        12.,
        soft,
    );
    sky(ui, pos2(r.right() - 89., r.top() + 29.), &now.icon);
    p.text(
        pos2(r.right() - 12., r.top() + 28.),
        Align2::RIGHT_CENTER,
        &now.temperature,
        FontId::proportional(27.),
        white,
    );
    let step = (r.width() - 16.) / w.hours.len() as f32;
    for (i, hour) in w.hours.iter().enumerate() {
        let x = r.left() + 8. + step * (i as f32 + 0.5);
        if r.height() >= 158. && !hour.icon.is_empty() {
            sky(ui, pos2(x, r.center().y - 5.), &hour.icon);
        }
        p.text(
            pos2(x, r.bottom() - 50.),
            Align2::CENTER_CENTER,
            &hour.time,
            FontId::proportional(11.),
            soft,
        );
        p.text(
            pos2(x, r.bottom() - 32.),
            Align2::CENTER_CENTER,
            &hour.temperature,
            FontId::proportional(14.),
            white,
        );
    }
    line(
        ui,
        pos2(at.x + 8., r.bottom() - 11.),
        r.width() - 164.,
        &w.note,
        10.,
        soft,
    );
    p.text(
        pos2(r.right() - 24., r.bottom() - 11.),
        Align2::RIGHT_CENTER,
        "MET Norway · CC BY 4.0",
        FontId::proportional(10.),
        soft,
    );
}

fn gpu(ui: &Ui, palette: &Palette, r: Rect, gpu: Option<&Gpu>, series: &VecDeque<f32>) {
    let secondary = color(palette.text_secondary);
    let ink = color(palette.text_primary);
    let at = r.min + vec2(14., 0.);
    let accent = color(palette.accent_default);
    label(ui, at + vec2(0., 18.), "GPU", 13., accent);
    let Some(g) = gpu else {
        label(
            ui,
            at + vec2(0., 54.),
            "Sin datos del controlador",
            14.,
            secondary,
        );
        return;
    };
    line(
        ui,
        at + vec2(38., 18.),
        r.width() - 68.,
        &g.label,
        13.,
        secondary,
    );
    let value = g
        .busy
        .map(|v| format!("{v} %"))
        .or_else(|| g.mhz.map(|v| format!("{v} MHz")))
        .unwrap_or_else(|| "—".into());
    label(ui, pos2(at.x, r.center().y), value, 23., ink);
    graph(
        ui,
        Rect::from_min_max(at + vec2(126., 34.), r.right_bottom() - vec2(15., 34.)),
        series,
        accent,
    );
    let mem = g
        .vram
        .map(|(used, total)| {
            format!(
                "VRAM  {:.1} / {:.1} GiB",
                used as f32 / 1024.,
                total as f32 / 1024.
            )
        })
        .unwrap_or_default();
    line(
        ui,
        pos2(at.x, r.bottom() - 17.),
        r.width() - 106.,
        &mem,
        11.,
        secondary,
    );
    if let Some(mhz) = g.mhz
        && g.busy.is_some()
    {
        ui.painter().text(
            r.right_bottom() - vec2(15., 17.),
            Align2::RIGHT_CENTER,
            format!("{mhz} MHz"),
            FontId::proportional(11.),
            secondary,
        );
    }
}

fn listing(ui: &Ui, palette: &Palette, r: Rect, data: &Data, git: bool) -> Option<Vec<String>> {
    let ink = color(palette.text_primary);
    let secondary = color(palette.text_secondary);
    let accent = color(palette.accent_text);
    let title = if git { "Proyectos Git" } else { "Recientes" };
    let head = Rect::from_min_size(r.min, vec2(r.width(), 30.));
    label(
        ui,
        head.left_center() + vec2(14., 0.),
        title,
        13.,
        secondary,
    );
    let mut launch = None;
    if !git {
        ui.painter().text(
            head.right_center() - vec2(12., 0.),
            Align2::RIGHT_CENTER,
            "Archivos  ↗",
            FontId::proportional(12.),
            accent,
        );
        if hit(ui, palette, head, "all-recent") {
            launch = Some(vec!["nodalix-archivador".into(), "recent:///".into()]);
        }
    }
    let count = if git {
        data.projects.len()
    } else {
        data.files.len()
    };
    if count == 0 {
        let message = if git {
            "Guarda un repositorio en ~/Proyectos"
        } else {
            "Sin documentos recientes visibles"
        };
        line(
            ui,
            r.min + vec2(14., r.height().min(88.) - 20.),
            r.width() - 28.,
            message,
            13.,
            secondary,
        );
    }
    for i in 0..count.min(((r.height() - 30.) / 30.) as usize) {
        let row = Rect::from_min_size(
            r.min + vec2(6., 30. + 30. * i as f32),
            vec2(r.width() - 12., 29.),
        );
        let path = if git {
            &data.projects[i].dir
        } else {
            &data.files[i]
        };
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let mut open = row;
        if git {
            open.max.x -= 38.;
            let terminal = Rect::from_min_size(open.right_top(), vec2(38., row.height()));
            let at = terminal.center();
            let stroke = Stroke::new(1.6, accent);
            ui.painter().add(Shape::line(
                vec![at + vec2(-7., -5.), at + vec2(-2., 0.), at + vec2(-7., 5.)],
                stroke,
            ));
            ui.painter()
                .line_segment([at + vec2(0., 5.), at + vec2(7., 5.)], stroke);
            if hit(ui, palette, terminal, ("terminal", path)) {
                launch = Some(vec![
                    "nodalix-terminal".into(),
                    "--working-directory".into(),
                    path.display().to_string(),
                ]);
            }
            line(
                ui,
                open.left_center() + vec2(7., 0.),
                open.width() * 0.49,
                &name,
                13.,
                ink,
            );
            let branch = &data.projects[i].branch;
            let x = open.width() * 0.54;
            line(
                ui,
                open.left_center() + vec2(x, 0.),
                open.width() - x,
                branch,
                12.,
                accent,
            );
        } else {
            let (_, symbol) = signs::file_kind(path);
            symbol.paint(
                ui,
                Rect::from_center_size(row.left_center() + vec2(16., 0.), vec2(18., 18.)),
                palette.accent_text,
            );
            line(
                ui,
                row.left_center() + vec2(32., 0.),
                row.width() - 38.,
                &name,
                13.,
                ink,
            );
        }
        if hit(ui, palette, open, ("folder", path)) {
            let mut command = vec!["nodalix-archivador".into()];
            if !git {
                command.push("--select".into());
            }
            command.push(path.display().to_string());
            launch = Some(command);
        }
    }
    launch
}

#[derive(Default)]
pub struct Artwork {
    pub revision: u64,
    pub dirs: Vec<std::path::PathBuf>,
    pub themes: Vec<String>,
}

impl Artwork {
    pub fn refresh(&mut self) {
        self.dirs = apps::data_dirs(|key| std::env::var(key).ok());
        self.themes = icons::themes(theme::icon_theme(), &self.dirs);
        self.revision = self.revision.wrapping_add(1);
    }
    pub(super) fn icon(&self, ui: &Ui, palette: &Palette, program: &Program, rect: Rect) {
        let key = ui
            .scope_id()
            .with(("app-icon", &program.icon, self.revision));
        let image = ui
            .ctx()
            .data(|d| d.get_temp::<Option<egui::TextureHandle>>(key))
            .unwrap_or_else(|| {
                let texture = icons::find(&program.icon, &self.dirs, &self.themes)
                    .and_then(|path| icons::render(&path, 96))
                    .map(|rgba| {
                        ui.ctx().load_texture(
                            "program",
                            egui::ColorImage::from_rgba_premultiplied([96; 2], &rgba),
                            egui::TextureOptions::LINEAR,
                        )
                    });
                ui.ctx().data_mut(|d| d.insert_temp(key, texture.clone()));
                texture
            });
        if let Some(tex) = image {
            egui::Image::new(&tex).paint_at(ui, rect);
        } else {
            ui.painter()
                .rect_filled(rect, 9., color(palette.accent_subtle));
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                program.name.chars().next().unwrap_or('?'),
                FontId::proportional(17.),
                color(palette.accent_text),
            );
        }
    }
}

fn shelf(ui: &Ui, palette: &Palette, r: Rect, board: &Board) -> Option<Vec<String>> {
    let programs = board.data.shelf(board.layout.profile);
    if programs.is_empty() {
        label(
            ui,
            r.left_center() + vec2(14., 0.),
            "Sin aplicaciones en este perfil",
            13.,
            color(palette.text_secondary),
        );
        return None;
    }
    let columns = programs.len().min(4);
    let rows = if programs.len() > 4 && r.height() >= 140. {
        2
    } else {
        1
    };
    let width = r.width() / columns as f32;
    let height = r.height() / rows as f32;
    for (i, app) in programs.into_iter().take(columns * rows).enumerate() {
        let slot = Rect::from_min_size(
            r.min + vec2(width * (i % columns) as f32, height * (i / columns) as f32),
            vec2(width, height),
        );
        if hit(ui, palette, slot, ("open-shelf", &app.id)) {
            return Some(app.exec.clone());
        }
        board.art.icon(
            ui,
            palette,
            app,
            Rect::from_center_size(slot.center() - vec2(0., 8.), vec2(39., 39.)),
        );
        let name = app.name.chars().take(11).collect::<String>();
        ui.painter().with_clip_rect(slot.shrink(2.)).text(
            slot.center() + vec2(0., 21.),
            Align2::CENTER_CENTER,
            name,
            FontId::proportional(11.),
            color(palette.text_primary),
        );
    }
    None
}

fn app_tile(
    ui: &Ui,
    palette: &Palette,
    r: Rect,
    board: &mut Board,
    id: &str,
) -> Option<Vec<String>> {
    let Some(app) = board.data.apps.iter().find(|p| p.id == id) else {
        line(
            ui,
            r.left_center() + vec2(12., 0.),
            r.width() - 22.,
            "Aplicación no instalada",
            13.,
            color(palette.text_secondary),
        );
        return None;
    };
    let role = nodalia::role(id);
    let tasks = !app.actions.is_empty()
        && (!matches!(role, nodalia::Role::Files(..)) || r.height() >= 168.);
    let bottom = r.bottom() - if tasks { 34. } else { 0. };
    let head_h = if matches!(role, nodalia::Role::Generic) {
        bottom - r.top()
    } else {
        55.
    };
    let mut head = Rect::from_min_size(r.min, vec2(r.width(), head_h));
    let content = Rect::from_min_max(head.left_bottom(), pos2(r.right(), bottom));
    if let nodalia::Role::Files(_, formats) = role {
        nodalia::pages(ui, palette, &mut head, content, id, formats, board);
    }
    board.art.icon(
        ui,
        palette,
        app,
        Rect::from_center_size(head.left_center() + vec2(30., 0.), vec2(36., 36.)),
    );
    line(
        ui,
        head.left_center() + vec2(60., -8.),
        head.width() - 76.,
        &app.name,
        15.,
        color(palette.text_primary),
    );
    line(
        ui,
        head.left_center() + vec2(60., 10.),
        head.width() - 76.,
        board
            .actions
            .status(id)
            .or_else(|| nodalia::git_view(ui, id).then_some("Repositorios Git"))
            .or_else(|| role.subtitle())
            .unwrap_or(&app.group),
        11.,
        color(palette.text_secondary),
    );
    if hit(ui, palette, head, ("program", id)) {
        return Some(app.exec.clone());
    }
    // Keep each action readable. Launchers such as browsers and mail clients
    // may offer several extra actions, ordered by the desktop file.
    let pages = app.actions.len().div_ceil(2);
    let more = tasks && pages > 1;
    let page = if more {
        let key = ui.scope_id().with(("app-actions", id));
        let current = ui
            .ctx()
            .data(|d| d.get_temp::<usize>(key))
            .unwrap_or_default()
            % pages;
        let next = Rect::from_center_size(pos2(r.right() - 34., bottom + 14.), vec2(36., 28.));
        if hit(ui, palette, next, ("next-actions", id)) {
            ui.ctx()
                .data_mut(|d| d.insert_temp(key, (current + 1) % pages));
            ui.ctx().request_repaint();
        }
        ui.painter().text(
            next.center(),
            Align2::CENTER_CENTER,
            format!("{}/{}", current + 1, pages),
            FontId::proportional(11.),
            color(palette.accent_text),
        );
        current
    } else {
        0
    };
    let actions = if tasks {
        app.actions.chunks(2).nth(page).unwrap_or_default()
    } else {
        &[]
    };
    for (i, (name, exec)) in actions.iter().enumerate() {
        let width = (r.width() - 12. - if more { 50. } else { 0. }) / actions.len() as f32;
        let action = Rect::from_min_size(
            pos2(r.left() + 6. + width * i as f32, bottom),
            vec2(width - 2., 28.),
        );
        ui.painter()
            .rect_filled(action, 10., color(palette.accent_subtle));
        line(
            ui,
            action.left_center() + vec2(8., 0.),
            width - 17.,
            name,
            12.,
            color(palette.accent_text),
        );
        if hit(ui, palette, action, ("task", id, name, exec)) {
            return Some(exec.clone());
        }
    }
    nodalia::body(ui, palette, content, id, role, board)
}

pub(super) fn card(
    ui: &Ui,
    palette: &Palette,
    r: Rect,
    board: &mut Board,
    kind: &Kind,
    today: NaiveDate,
    now: Instant,
) -> Option<Vec<String>> {
    let accent = match kind {
        Kind::Focus => Color32::from_rgb(113, 131, 244),
        Kind::Git => Color32::from_rgb(255, 151, 80),
        Kind::Gpu => Color32::from_rgb(67, 205, 158),
        _ => color(palette.accent_default),
    };
    ui.painter()
        .add(theme::floating(ui.ctx(), r, palette, theme::Finish::Widget));
    ui.painter()
        .rect_filled(r, 20., accent.gamma_multiply(0.045));
    match kind {
        Kind::Clocks | Kind::Charge | Kind::Traffic | Kind::Progress => {
            glance::paint(ui, palette, r, board, kind)
        }
        Kind::Week => return calendar::show(ui, palette, r, today),
        Kind::Stopwatch => stopwatch::show(ui, palette, r, &mut board.stopwatch, now),
        Kind::Focus => focus(ui, palette, r, &mut board.focus, now),
        Kind::Usage | Kind::Gpu => {
            if kind == &Kind::Usage {
                usage(ui, palette, r, &board.history);
            } else {
                gpu(ui, palette, r, board.data.gpu.as_ref(), &board.gpu_samples);
            }
            if hit(ui, palette, r, kind) {
                return Some(vec!["nodalix-monitor".into()]);
            }
        }
        Kind::Weather => {
            weather(ui, palette, r, &board.data.weather);
            if hit(ui, palette, r, "weather") {
                return Some(vec!["nodalix-weather".into()]);
            }
        }
        Kind::Recent | Kind::Git => {
            return listing(ui, palette, r, &board.data, kind == &Kind::Git);
        }
        Kind::Shelf => return shelf(ui, palette, r, board),
        Kind::App(id) => return app_tile(ui, palette, r, board, id),
    }
    None
}
