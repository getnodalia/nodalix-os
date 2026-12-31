// SPDX-License-Identifier: GPL-3.0-or-later
use super::{
    policy::{BANNERS, MODES, Mode},
    *,
};

pub(super) fn status(ui: &Ui, palette: &Palette, r: Rect, board: &mut Board) {
    let s = board.status;
    let ink = if s.error {
        palette.accent_text
    } else {
        palette.text_secondary
    };
    let at = r.min + vec2(20., 48.);
    let msg = if board.applying {
        Some("Aplicando ajustes…")
    } else if !s.ready {
        Some("Leyendo ajustes…")
    } else if s.error {
        Some("Revisar ajustes del perfil")
    } else {
        None
    };
    if let Some(msg) = msg {
        label(ui, at, msg, 12., color(ink));
    } else {
        let power = s.power.map_or("Sin perfil", policy::Power::name);
        let icon = signs::profile(s.power.map_or("", policy::Power::id));
        let point = |x| Rect::from_center_size(at + vec2(x, 0.), vec2(16., 16.));
        icon.paint(ui, point(7.), ink);
        label(ui, at + vec2(19., 0.), power, 11.5, color(ink));
        let bell = if s.banners == Some(false) {
            signs::QUIET
        } else {
            signs::BELL
        };
        bell.paint(ui, point(111.), ink);
        let text = match s.banners {
            Some(true) => "Avisos",
            Some(false) => "Solo urgentes",
            None => "Sin datos",
        };
        label(ui, at + vec2(123., 0.), text, 11.5, color(ink));
    }
}

fn caption(ui: &Ui, r: Rect, text: &str, ink: Color32, size: f32) {
    ui.painter().text(
        r.center(),
        Align2::CENTER_CENTER,
        text,
        FontId::proportional(size),
        ink,
    );
}

fn options(
    ui: &Ui,
    palette: &Palette,
    r: Rect,
    key: &str,
    items: &[&str],
    chosen: usize,
) -> Option<usize> {
    let mut selected = None;
    let width = r.width() / items.len() as f32;
    ui.painter().rect_filled(
        r,
        14.,
        color(palette.control_bg_pressed).gamma_multiply(0.6),
    );
    for (i, text) in items.iter().enumerate() {
        let cell = Rect::from_min_size(r.min + vec2(i as f32 * width, 0.), vec2(width, r.height()));
        let mut ink = palette.text_secondary;
        if i == chosen {
            ui.painter()
                .rect_filled(cell.shrink(2.), 12., color(palette.surface_raised));
            ink = palette.accent_text;
        }
        if hit(ui, palette, cell, (key, i)) {
            selected = Some(i)
        }
        caption(ui, cell, text, color(ink), 11.5);
    }
    selected
}

pub(super) fn settings(ui: &Ui, palette: &Palette, r: Rect, board: &mut Board) {
    let profile = board.layout.profile as usize;
    let plan = &mut board.layout.plans[profile];
    let compact = r.height() < 284.;
    let row = |y| Rect::from_min_size(r.min + vec2(2., y), vec2(r.width() - 4., 32.));
    let ink = color(palette.text_primary);
    let muted = color(palette.text_secondary);
    let title = |y, text: &str| label(ui, r.min + vec2(8., y), text, 13., ink);
    let note =
        |y, text: &str| tiles::line(ui, r.min + vec2(8., y), r.width() - 16., text, 11.5, muted);
    title(13., "Energía y rendimiento");
    if let Some(index) = options(
        ui,
        palette,
        row(if compact { 22. } else { 30. }),
        "energy",
        &["Sistema", "Auto", "Eco", "Normal", "Máx."],
        plan.encode().0,
    ) {
        plan.mode = MODES[index];
        board.change.power = true;
        board.applying = true;
        ui.ctx().request_repaint();
    }
    let status = board.status;
    let info = match plan.mode {
        _ if status.ready && status.power.is_none() => "Control de energía no disponible",
        Mode::System => "Recupera el ajuste anterior del sistema",
        Mode::Adaptive => "Ahorro con batería y equilibrio al cargar",
        Mode::Fixed(policy::Power::Fast) if status.on_battery.is_some() => {
            "Con batería se limita el rendimiento"
        }
        Mode::Fixed(policy::Power::Fast) if !status.fast => {
            "Máximo no disponible · modo equilibrado"
        }
        Mode::Fixed(policy::Power::Fast) => "Máximo rendimiento con alimentación",
        Mode::Fixed(policy::Power::Saver) => "Prioriza la duración de la batería",
        Mode::Fixed(policy::Power::Balanced) => "Equilibrio entre autonomía y velocidad",
    };
    if !compact {
        note(79., info);
    }
    title(if compact { 65. } else { 111. }, "Notificaciones");
    let chosen = BANNERS
        .iter()
        .position(|v| *v == plan.banners)
        .unwrap_or_default();
    if let Some(index) = options(
        ui,
        palette,
        row(if compact { 76. } else { 128. }),
        "alerts",
        &["Sistema", "Todas", "Urgentes"],
        chosen,
    ) {
        plan.banners = BANNERS[index];
        board.change.banners = true;
        board.applying = true;
        ui.ctx().request_repaint();
    }
    if !compact {
        note(
            177.,
            if status.ready && status.banners.is_none() {
                "Control de avisos no disponible"
            } else {
                "Los avisos críticos siempre se muestran"
            },
        );
        ui.painter().hline(
            r.shrink(8.).x_range(),
            r.top() + 200.,
            Stroke::new(1., color(palette.border_default)),
        );
    }
    let reset = row(if compact { 109. } else { 212. });
    if hit(ui, palette, reset, "reset-positions") {
        board.layout.positions[profile].clear();
        board.layout.sizes[profile].clear();
        ui.ctx().request_repaint();
    }
    caption(
        ui,
        reset,
        "Restablecer tamaño y posición",
        color(palette.accent_text),
        13.,
    );
    if !compact {
        note(262., "Arrastra una esquina para cambiar el tamaño");
    }
}
