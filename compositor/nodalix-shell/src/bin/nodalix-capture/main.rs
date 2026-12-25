// SPDX-License-Identifier: GPL-3.0-or-later
//! Screenshots. With nothing more, the screens freeze and the person marks what to keep;
//! `--screen` keeps them whole and `--window NAME` one window. What is kept is saved, put in
//! the clipboard and told of. `--portal` answers other programs that ask for a picture and
//! `--choose` asks what to share of the screen.

mod choose;
mod portal;
mod save;
mod select;

use std::{cell::RefCell, collections::HashMap, error::Error, path::Path, rc::Rc};

use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, TextureHandle, vec2};
use nodalia_theme::{Palette, for_egui::color};
use nodalix_shell::{
    clipboard,
    host::{self, App, Screen as View, Surface},
    launch,
    shot::{self, Picture, Screen},
    toolkit::{
        reexports::client::protocol::wl_seat,
        shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer},
    },
};
use zbus::{blocking::Connection, zvariant::Value};

/// How dark what is left out goes.
const DIM: Color32 = Color32::from_black_alpha(110);

/// What the person settled on.
type Chosen = Rc<RefCell<Option<Picture>>>;

struct Overlay {
    spanish: bool,
    screens: Vec<Screen>,
    /// Which of the pictures each surface shows.
    on: HashMap<View, usize>,
    textures: HashMap<View, TextureHandle>,
    turn: View,
    /// Where the press that is being dragged began, and on which surface.
    from: Option<(View, Pos2)>,
    chosen: Chosen,
}

impl App for Overlay {
    fn turn_to(&mut self, screen: View) {
        self.turn = screen;
    }

    fn placed(&mut self, screen: View, name: &str) {
        if let Some(index) = self.screens.iter().position(|s| s.name == name) {
            self.on.insert(screen, index);
        }
    }

    fn forget(&mut self, screen: View) {
        self.on.remove(&screen);
        self.textures.remove(&screen);
    }

    fn ui(&mut self, ui: &mut egui::Ui, palette: &Palette, _: Option<&wl_seat::WlSeat>) -> bool {
        let turn = self.turn;
        let Some(shown) = self.on.get(&turn).and_then(|i| self.screens.get(*i)) else {
            return true;
        };
        let picture = &shown.picture;
        let texture = self.textures.entry(turn).or_insert_with(|| {
            let size = [picture.width as usize, picture.height as usize];
            let image = egui::ColorImage::from_rgba_unmultiplied(size, &picture.rgba);
            ui.ctx()
                .load_texture("screen", image, egui::TextureOptions::LINEAR)
        });
        let whole = ui.max_rect();
        let painter = ui.painter().clone();
        let all = Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0));
        painter.image(texture.id(), whole, all, Color32::WHITE);

        let response = ui.interact(whole, ui.scope_id().with("mark"), Sense::drag());
        let (pointer, pressed, released, left) = ui.input(|input| {
            (
                input.pointer.latest_pos(),
                input.pointer.primary_pressed(),
                input.pointer.primary_released(),
                input.key_pressed(egui::Key::Escape) || input.pointer.secondary_clicked(),
            )
        });
        if left {
            return false;
        }
        if pressed && response.contains_pointer() {
            self.from = pointer.map(|at| (turn, at));
        }
        let marking = self
            .from
            .filter(|(screen, _)| *screen == turn)
            .zip(pointer)
            .map(|((_, from), to)| (from, to));
        let area = marking
            .map(|(from, to)| Rect::from_two_pos(from, to).intersect(whole))
            .filter(|area| area.width() > 1.0 && area.height() > 1.0);
        match area {
            Some(area) => {
                for part in around(whole, area) {
                    painter.rect_filled(part, 0.0, DIM);
                }
                painter.rect_stroke(
                    area,
                    0.0,
                    Stroke::new(1.0, Color32::WHITE),
                    StrokeKind::Outside,
                );
                let [_, _, width, height] =
                    select::dots(area, whole.size(), [picture.width, picture.height]);
                pill(
                    &painter,
                    palette,
                    area.center_bottom() + vec2(0.0, 24.0),
                    &format!("{width} × {height}"),
                );
            }
            None => {
                painter.rect_filled(whole, 0.0, DIM);
                let words = if self.spanish {
                    "Arrastra para elegir una zona · Clic para toda la pantalla · Esc para salir"
                } else {
                    "Drag to choose an area · Click for the whole screen · Esc to leave"
                };
                pill(
                    &painter,
                    palette,
                    whole.center_top() + vec2(0.0, 56.0),
                    words,
                );
            }
        }
        if released && let Some((from, to)) = marking {
            let area = select::marked(from, to, whole.size());
            let [left, top, width, height] =
                select::dots(area, whole.size(), [picture.width, picture.height]);
            if width > 0 && height > 0 {
                *self.chosen.borrow_mut() = Some(picture.part(left, top, width, height));
                return false;
            }
            self.from = None;
        }
        true
    }
}

/// The four bands of `whole` that are not `area`.
fn around(whole: Rect, area: Rect) -> [Rect; 4] {
    [
        Rect::from_min_max(whole.min, egui::pos2(whole.right(), area.top())),
        Rect::from_min_max(egui::pos2(whole.left(), area.bottom()), whole.max),
        Rect::from_min_max(
            egui::pos2(whole.left(), area.top()),
            egui::pos2(area.left(), area.bottom()),
        ),
        Rect::from_min_max(
            egui::pos2(area.right(), area.top()),
            egui::pos2(whole.right(), area.bottom()),
        ),
    ]
}

/// Words on a rounded ground of their own.
fn pill(painter: &egui::Painter, palette: &Palette, centre: Pos2, words: &str) {
    let text = painter.layout_no_wrap(
        words.to_owned(),
        FontId::proportional(13.0),
        color(palette.text_primary),
    );
    let area = Rect::from_center_size(centre, text.size() + vec2(28.0, 14.0));
    painter.rect(
        area,
        area.height() / 2.0,
        color(palette.surface_panel),
        Stroke::new(1.0, color(palette.border_default)),
        StrokeKind::Inside,
    );
    painter.text(
        centre,
        Align2::CENTER_CENTER,
        words,
        FontId::proportional(13.0),
        color(palette.text_primary),
    );
}

/// Has the person mark a part of the frozen screens.
fn ask(spanish: bool) -> Result<Vec<Picture>, Box<dyn Error>> {
    let screens = shot::screens()?;
    let chosen: Chosen = Rc::default();
    let keep = Rc::clone(&chosen);
    let surface = Surface {
        namespace: "capture",
        layer: Layer::Overlay,
        anchor: Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
        width: 0,
        height: 0,
        margin_bottom: 0,
        // Over the bar and the dock too.
        exclusive_zone: -1,
        keyboard: KeyboardInteractivity::Exclusive,
    };
    host::run_everywhere(surface, move |_, _| Overlay {
        spanish,
        screens,
        on: HashMap::new(),
        textures: HashMap::new(),
        turn: 0,
        from: None,
        chosen: keep,
    })?;
    let picture = chosen.borrow_mut().take();
    Ok(picture.into_iter().collect())
}

/// Says that the picture is kept; a press on the banner opens it.
fn tell(spanish: bool, file: &Path) -> zbus::Result<()> {
    const NAME: &str = "org.freedesktop.Notifications";
    const PATH: &str = "/org/freedesktop/Notifications";
    let bus = Connection::session()?;
    let shown = file.to_string_lossy();
    let hints = HashMap::from([("image-path", Value::from(shown.as_ref()))]);
    let (app, title, open) = if spanish {
        ("Capturas", "Captura guardada", "Abrir")
    } else {
        ("Screenshot", "Screenshot saved", "Open")
    };
    let name = file
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let answered = zbus::blocking::Proxy::new(&bus, NAME, PATH, NAME)?;
    let presses = answered.receive_signal("ActionInvoked")?;
    let id: u32 = answered.call(
        "Notify",
        &(
            app,
            0_u32,
            "os.nodalix.Screenshot",
            title,
            name.as_str(),
            vec!["default", open],
            hints,
            -1_i32,
        ),
    )?;
    let file = file.to_path_buf();
    std::thread::spawn(move || {
        for press in presses {
            if let Ok((pressed, _)) = press.body().deserialize::<(u32, String)>()
                && pressed == id
            {
                launch(&["xdg-open".to_owned(), file.to_string_lossy().into_owned()]);
                break;
            }
        }
    });
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    tracing_subscriber::fmt::init();
    let spanish = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .find_map(|name| std::env::var(name).ok().filter(|value| !value.is_empty()))
        .is_some_and(|value| value.starts_with("es"));
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if let [flag, file] = arguments.as_slice()
        && flag == "--hold"
    {
        return hold(spanish, Path::new(file));
    }
    match arguments.as_slice() {
        [flag] if flag == "--portal" => return Ok(portal::serve()?),
        [flag] if flag == "--choose" => {
            let lines = std::io::read_to_string(std::io::stdin())?;
            if let Some(line) = choose::ask(spanish, &lines)? {
                println!("{line}");
            }
            return Ok(());
        }
        // For the portal: what is marked goes to its file and nowhere else.
        [flag, file] if flag == "--pick" => {
            if let Some(picture) = ask(spanish)?.first() {
                std::fs::write(file, save::encode(picture)?)?;
            }
            return Ok(());
        }
        _ => {}
    }
    let pictures = match arguments.first().map(String::as_str) {
        None => ask(spanish)?,
        Some("--screen") => shot::screens()?
            .into_iter()
            .map(|screen| screen.picture)
            .collect(),
        Some("--window") => {
            let name = arguments.get(1).ok_or("--window needs the window's name")?;
            vec![shot::window(name)?]
        }
        Some(other) => return Err(format!("unknown argument {other}").into()),
    };
    let stamp = chrono::Local::now().format("%Y-%m-%d %H-%M-%S").to_string();
    let folder = save::folder();
    let mut kept = None;
    for picture in &pictures {
        let bytes = save::encode(picture)?;
        let file = save::write(&folder, &save::name(spanish, &stamp), &bytes)?;
        kept.get_or_insert(file);
    }
    // Nothing marked: the person changed their mind.
    if let Some(file) = kept {
        // Another program of its own holds the picture: this one leaves, and with it the
        // frozen screens and the graphics card's memory.
        let own = std::env::current_exe()?;
        launch(&[
            own.to_string_lossy().into_owned(),
            "--hold".to_owned(),
            file.to_string_lossy().into_owned(),
        ]);
    }
    Ok(())
}

/// Tells of a kept picture and holds it in the clipboard until something else is copied.
fn hold(spanish: bool, file: &Path) -> Result<(), Box<dyn Error>> {
    let bytes = std::fs::read(file)?;
    if let Err(error) = tell(spanish, file) {
        tracing::warn!(%error, "the picture is kept, but it could not be told");
    }
    clipboard::hold(clipboard::PICTURE, bytes)
}
