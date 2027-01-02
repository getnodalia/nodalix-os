// SPDX-License-Identifier: GPL-3.0-or-later
//! Each monitor gets its own texture cache and uses logical coordinates.
use super::{Desktop, Login, Page};
use egui::{Align2, Color32, FontId, Rect, Sense, Ui, pos2, vec2};
use nodalia_theme::{Palette, for_egui::color};
use nodalix_shell::{icons, theme};

fn backdrop(ui: &Ui, area: Rect, p: &Palette) {
    let base = color(p.surface_window);
    // A soft fold of light echoes the native wallpaper. Shared vertices
    // keep the glow continuous across the screen at fractional scales.
    let blue = Color32::from_rgb(25, 87, 211);
    let aqua = Color32::from_rgb(25, 188, 219);
    let mut wash = egui::Mesh::default();
    const STEPS: u32 = 48;
    for j in 0..=STEPS {
        let v = j as f32 / STEPS as f32;
        for i in 0..=STEPS {
            let u = i as f32 / STEPS as f32;
            let crest = 0.21 + 0.52 * u * u + 0.08 * (u * 5.).sin();
            let distance = v - crest;
            let falloff = if distance > 0. { 6. } else { 14. };
            let glow = (-distance.abs() * falloff).exp();
            let ink = base
                .lerp_to_gamma(blue, 0.08 + 0.42 * glow + 0.16 * (1. - u) * v)
                .lerp_to_gamma(aqua, 0.55 * u * glow);
            let point = area.min + vec2(u * area.width(), v * area.height());
            wash.colored_vertex(point, ink);
            if i > 0 && j > 0 {
                let k = j * (STEPS + 1) + i;
                let top = k - STEPS - 1;
                wash.add_triangle(top - 1, top, k);
                wash.add_triangle(top - 1, k, k - 1);
            }
        }
    }
    ui.painter().add(wash);
}

fn wordmark(ui: &Ui, at: egui::Pos2, ink: Color32) {
    let id = egui::Id::unique("login-logo");
    let texture = ui
        .ctx()
        .data_mut(|d| d.get_temp::<Option<egui::TextureHandle>>(id));
    let texture = texture.unwrap_or_else(|| {
        let side = 192;
        let logo = icons::render(
            std::path::Path::new("/usr/share/pixmaps/nodalix-logo.png"),
            side,
        )
        .map(|rgba| {
            let image = egui::ColorImage::from_rgba_premultiplied([side as usize; 2], &rgba);
            ui.ctx()
                .load_texture("Nodalix", image, egui::TextureOptions::LINEAR)
        });
        ui.ctx().data_mut(|d| d.insert_temp(id, logo.clone()));
        logo
    });
    let x = if let Some(texture) = texture {
        egui::Image::new(&texture).paint_at(
            ui,
            Rect::from_center_size(at - vec2(57., 0.), vec2(40., 40.)),
        );
        18.
    } else {
        0.
    };
    ui.painter().text(
        at + vec2(x, 0.),
        Align2::CENTER_CENTER,
        "Nodalix",
        FontId::proportional(27.),
        ink,
    );
}

fn line(ui: &Ui, rect: Rect, text: &str, size: f32, ink: Color32) {
    let mut job =
        egui::text::LayoutJob::simple_singleline(text.to_owned(), FontId::proportional(size), ink);
    job.wrap = egui::text::TextWrapping::truncate_at_width((rect.width() - 8.).max(1.));
    let galley = ui.painter().layout_job(job);
    ui.painter()
        .with_clip_rect(rect)
        .galley(rect.center() - galley.size() * 0.5, galley, ink);
}

/// No account name, PAM messages or answer length on secondary monitors.
pub fn standby(ui: &Ui, p: &Palette) {
    let area = ui.max_rect();
    backdrop(ui, area, p);
    wordmark(ui, area.center(), color(p.text_primary));
}

pub fn paint(login: &mut Login, ui: &mut Ui, p: &Palette) {
    let area = ui.max_rect();
    backdrop(ui, area, p);
    let ink = color(p.text_primary);
    let sub = color(p.text_secondary);
    let accent = color(p.accent_default);
    let on_accent = color(p.text_on_accent);
    let preview = login.worker.is_none();
    let account = matches!(login.page, Page::Account);
    let compact = area.height() < 480.;
    let width = (area.width() - 24.).clamp(200., 420.);
    let height = if compact { 290. } else { 356. };
    let card = Rect::from_center_size(area.center(), vec2(width, height));
    let inside = width - 36.;
    let row = |y, h| Rect::from_center_size(pos2(card.center().x, card.top() + y), vec2(inside, h));
    let halo = card.expand(8.);
    ui.painter()
        .rect_filled(halo, 28., accent.gamma_multiply(0.06));
    ui.painter()
        .add(theme::floating(ui.ctx(), card, p, theme::Finish::Panel));
    let start = if compact { 56. } else { 84. };
    wordmark(ui, row(start * 0.49, 40.).center(), ink);
    let heading = match &login.page {
        Page::Account if preview => "Vista previa · Cuenta ficticia",
        Page::Account => "Nombre de usuario",
        Page::Challenge {
            prompt,
            hidden: true,
        } if prompt.trim().eq_ignore_ascii_case("password:") => "Contraseña",
        Page::Challenge { prompt, .. } => prompt,
        Page::Offline => "Sin conexión con el servicio de acceso",
        Page::Failed => "Acceso no disponible",
        Page::Preview => "Simulación completada",
        Page::Waiting => "Comprobando…",
        Page::Finished => "Iniciando sesión…",
    };
    line(ui, row(start + 7., 24.), heading, 15., ink);
    let field = row(start + 46., 42.);
    if account || matches!(login.page, Page::Challenge { .. }) {
        theme::password_field(ui, field, p, login.refused);
    }
    match &login.page {
        Page::Challenge { hidden: true, .. } => {
            theme::password_dots(ui, field, p, login.secret.length(), true)
        }
        Page::Challenge { hidden: false, .. } => line(ui, field, &login.visible, 16., ink),
        Page::Account if login.username.is_empty() => {
            line(ui, field, "Escribe tu usuario", 15., sub)
        }
        Page::Account => line(ui, field, &login.username, 17., ink),
        Page::Offline => line(ui, field, "Vuelve a conectar para iniciar sesión", 15., sub),
        Page::Failed => line(ui, field, "Revisa el servicio de acceso", 15., sub),
        _ => line(ui, field, login.desktop.label(), 15., ink),
    }
    let choice = row(start + 98., 40.);
    if account && !login.recovery {
        line(ui, choice, "Nodalix Wayland", 14., sub);
    } else if account {
        let half = (choice.width() - 6.) * 0.5;
        for (i, desktop) in [Desktop::Native, Desktop::Recovery].into_iter().enumerate() {
            let tile = Rect::from_min_size(
                choice.min + vec2(i as f32 * (half + 6.), 0.),
                vec2(half, choice.height()),
            );
            let response = ui.interact(tile, ui.scope_id().with(i), Sense::click());
            if response.clicked() {
                login.desktop = desktop;
            }
            let fill = if login.desktop == desktop {
                accent.gamma_multiply(0.19)
            } else if response.hovered() {
                color(p.control_bg_hover)
            } else {
                color(p.control_bg)
            };
            ui.painter().rect_filled(tile, 12., fill);
            line(ui, tile, desktop.label(), 14., ink);
        }
    } else if matches!(login.page, Page::Challenge { .. }) {
        line(
            ui,
            choice,
            &format!("{} · {}", login.username, login.desktop.label()),
            14.,
            sub,
        );
    }
    let action = row(start + 150., 42.);
    if account
        || matches!(
            login.page,
            Page::Challenge { .. } | Page::Preview | Page::Offline
        )
    {
        let enabled = !account || preview || super::broker::account(&login.username);
        let button = ui.interact(action, ui.scope_id().with("submit"), Sense::click());
        let caption = if matches!(login.page, Page::Offline) {
            "Reconectar"
        } else if account && preview {
            "Simular acceso"
        } else if preview {
            "Volver"
        } else {
            "Continuar"
        };
        ui.painter().rect_filled(
            action,
            12.,
            if enabled { accent } else { color(p.control_bg) },
        );
        line(
            ui,
            action,
            caption,
            16.,
            if enabled { on_accent } else { sub },
        );
        if enabled && button.clicked() {
            login.submit();
            ui.ctx().request_repaint();
        }
    }
    let note = row(height - 27., 32.);
    let hint = if preview {
        "Esc para volver · Sin acceso al sistema"
    } else if login.refused {
        "Acceso rechazado. Vuelve a intentarlo"
    } else if account && !login.recovery {
        "Ctrl + Alt + F2 para la consola"
    } else if account {
        "Tab para cambiar de sesión"
    } else if matches!(login.page, Page::Challenge { .. }) {
        "Cancelar · Esc"
    } else {
        ""
    };
    line(
        ui,
        note,
        hint,
        13.,
        if login.refused {
            color(p.status_danger_fg)
        } else {
            sub
        },
    );
    if (preview || matches!(login.page, Page::Challenge { .. }))
        && ui
            .interact(note, ui.scope_id().with("cancel"), Sense::click())
            .clicked()
    {
        login.cancel();
        ui.ctx().request_repaint();
    }
}
