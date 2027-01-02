// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use chrono::Timelike;

/// Kernel byte counters since each interface was created. Ignore loopback.
pub fn traffic(raw: &str) -> Option<(u64, u64)> {
    let mut total = None;
    for (device, fields) in raw.lines().filter_map(|line| line.split_once(':')) {
        if device.trim() == "lo" {
            continue;
        }
        let mut fields = fields.split_ascii_whitespace();
        let rx = fields.next()?.parse::<u64>().ok()?;
        let tx = fields.nth(7)?.parse::<u64>().ok()?;
        let (down, up) = total.unwrap_or((0, 0));
        total = Some((rx.saturating_add(down), tx.saturating_add(up)));
    }
    total
}

fn bytes(n: u64) -> String {
    let mb = n as f64 / 1048576.;
    if mb >= 1024. {
        format!("{:.1} GiB", mb / 1024.)
    } else {
        format!("{mb:.1} MiB")
    }
}

pub(super) fn paint(ui: &Ui, p: &Palette, r: Rect, board: &Board, kind: &Kind) {
    let now = chrono::Local::now();
    let day = now.num_seconds_from_midnight() as f32 / 86400.;
    let year = (now.ordinal0() as f32 + day)
        / if now.date_naive().leap_year() {
            366.
        } else {
            365.
        };
    let (a, b, left, right, meter) = match kind {
        Kind::Clocks => (
            "Local",
            "UTC",
            now.format("%H:%M").to_string(),
            now.to_utc().format("%H:%M").to_string(),
            day,
        ),
        Kind::Progress => (
            "Día",
            "Año",
            format!("{:.0} %", day * 100.),
            format!("{:.1} %", year * 100.),
            day,
        ),
        Kind::Charge => {
            if let Some((charge, charging)) = board.charge {
                (
                    "Batería",
                    "Estado",
                    format!("{charge} %"),
                    if charging { "Cargando" } else { "En uso" }.into(),
                    charge as f32 / 100.,
                )
            } else {
                ("Batería", "", "Sin datos".into(), String::new(), 0.)
            }
        }
        Kind::Traffic => {
            if let Some((rx, tx)) = board.network {
                (
                    "Recibido",
                    "Enviado",
                    bytes(rx),
                    bytes(tx),
                    rx as f32 / (rx.saturating_add(tx).max(1) as f32),
                )
            } else {
                ("Red", "", "Sin datos".into(), String::new(), 0.)
            }
        }
        _ => return,
    };
    let inner = r.shrink(18.);
    let width = inner.width() / 2.;
    for (x, title, value) in [(0., a, left), (width, b, right)] {
        let start = inner.min + vec2(x, 7.);
        tiles::line(ui, start, width - 3., title, 12., color(p.text_secondary));
        tiles::line(
            ui,
            start + vec2(0., 26.),
            width - 3.,
            &value,
            if value.len() > 7 { 16. } else { 21. },
            color(p.text_primary),
        );
    }
    let track = Rect::from_min_size(inner.left_bottom() - vec2(0., 4.), vec2(inner.width(), 4.));
    ui.painter()
        .rect_filled(track, 2., color(p.control_bg_pressed));
    if meter > 0. {
        ui.painter().rect_filled(
            Rect::from_min_size(track.min, vec2(track.width() * meter, 4.)),
            2.,
            color(p.accent_default),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_fabricated_data_and_no_local_traffic() {
        assert_eq!(traffic("lo: 88 0 0 0 0 0 0 0 77"), None);
        assert_eq!(
            traffic("eth0: 42 0 0 0 0 0 0 0 5\nwlan: 8 0 0 0 0 0 0 0 2"),
            Some((50, 7))
        );
        assert_eq!(traffic("broken: 8"), None);
    }
    #[test]
    fn new_cards_survive_a_profile_switch_and_restart() {
        let mut layout = Layout::default();
        for kind in [Kind::Clocks, Kind::Traffic, Kind::Progress, Kind::Charge] {
            layout.toggle(kind)
        }
        layout.select(Profile::Play);
        let mut saved = Layout::parse(&layout.encode());
        assert!(!saved.order.contains(&Kind::Traffic));
        saved.select(Profile::Today);
        assert!(saved.order.contains(&Kind::Clocks));
        assert!(saved.order.contains(&Kind::Charge));
    }
}
