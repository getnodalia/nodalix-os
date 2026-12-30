//! Backgrounds: still pictures (GSettings `org.gnome.desktop.background`) and animated ones,
//! which the session service `com.nodalix.Settings` sets up and plays through the animated
//! background player. It is the middle of the Appearance page.

use std::path::{Path, PathBuf};

use ajustes_core::wallpapers::{self, PlayerState, Wallpaper, PAUSE_CHOICES};
use gio::prelude::*;
use glib::variant::ToVariant;
use nodalix_nui::theme::Look;
use nodalix_nui::ui::{self, vec2, CornerRadius, Rect, Response, Sense, Ui, WidgetInfo};
use nodalix_nui::{widgets, Reply};

use crate::app::Cx;
use crate::bg::{Bg, Every, Live};
use crate::gs::{self, s, Gs};
use crate::i18n::tr;
use crate::kit;
use crate::thumbs::{Thumbs, HEIGHT, WIDTH};

const BUS: &str = "com.nodalix.Settings";
const PATH: &str = "/com/nodalix/Settings";
const INTERFACE: &str = "com.nodalix.Settings1";
const BACKGROUND: &str = "org.gnome.desktop.background";
const IMAGES: &[&str] = &["image/*"];

const MAX_PICTURES: usize = 60;
const EXTENSIONS: [&str; 6] = ["jpg", "jpeg", "png", "webp", "jxl", "svg"];
/// How many times, and how far apart, the gallery asks again while pictures are being made.
const POLLS: u32 = 15;
const POLL_SECONDS: u32 = 4;

const FIT: [(&str, gs::Val); 5] = [
    s("Fill the screen", "zoom"),
    s("Fit inside", "scaled"),
    s("Stretch", "stretched"),
    s("Center", "centered"),
    s("Tile", "wallpaper"),
];

const COLLECTION: &str = "/usr/share/backgrounds/nodalix/static";

fn original(path: &Path) -> Option<(u8, &'static str)> {
    if path.parent()? != Path::new(COLLECTION) {
        return None;
    }
    match path.file_name()?.to_str()? {
        "nodalix-pliegue.jpg" => Some((0, "Pliegue")),
        "nodalix-caliza.jpg" => Some((1, "Caliza")),
        "nodalix-umbria.jpg" => Some((2, "Umbría")),
        "nodalix-paramo.jpg" => Some((3, "Páramo")),
        _ => None,
    }
}

/// Show the collection first, retaining the folder order for the other pictures.
pub fn pictures(roots: &[PathBuf]) -> Vec<PathBuf> {
    fn walk(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
        entries.sort();
        for path in entries {
            if path.is_dir() {
                if depth > 0 {
                    walk(&path, depth - 1, out);
                }
            } else if path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
            {
                out.push(path);
            }
        }
    }
    let mut out = Vec::new();
    for root in roots {
        walk(root, 1, &mut out);
    }
    out.sort_by_key(|path| original(path).map_or(u8::MAX, |(rank, _)| rank));
    out.truncate(MAX_PICTURES);
    out
}

fn roots() -> Vec<PathBuf> {
    vec![
        // The general scan stops one level above static and its Estáticos alias.
        PathBuf::from(COLLECTION),
        PathBuf::from("/usr/share/backgrounds"),
        glib::user_data_dir().join("backgrounds"),
    ]
}

fn uri_of(path: &Path) -> String {
    gio::File::for_path(path).uri().to_string()
}

/// What the session service says about animated backgrounds.
#[derive(Clone, Default)]
struct Animated {
    /// The player is installed.
    available: bool,
    catalog: Vec<Wallpaper>,
    player: PlayerState,
}

async fn service() -> Option<gio::DBusProxy> {
    gio::DBusProxy::for_bus_future(
        gio::BusType::Session,
        gio::DBusProxyFlags::DO_NOT_LOAD_PROPERTIES,
        None,
        BUS,
        PATH,
        INTERFACE,
    )
    .await
    .ok()
}

/// The service's reply as text, or `None` (service not running, call refused).
async fn ask(proxy: &gio::DBusProxy, method: &str) -> Option<String> {
    let reply = proxy
        .call_future(method, None, gio::DBusCallFlags::NONE, 4_000)
        .await
        .ok()?;
    reply.child_value(0).str().map(str::to_owned)
}

async fn state(proxy: &gio::DBusProxy) -> Option<PlayerState> {
    PlayerState::parse(&ask(proxy, "GetWallpaperState").await?).ok()
}

/// Fills the animated gallery, then asks again while the service is still making the first
/// frame of a video that was just imported.
fn load(live: &Live<Animated>) {
    live.run(|live| async move {
        let Some(proxy) = service().await else {
            return;
        };
        let Some(now) = state(&proxy).await.filter(|s| s.available) else {
            return;
        };
        live.set(|a| {
            a.available = true;
            a.player = now;
        });
        for attempt in 0..POLLS {
            let catalog = match ask(&proxy, "GetWallpapers").await {
                Some(text) => wallpapers::parse_catalog(&text).unwrap_or_default(),
                None => Vec::new(),
            };
            let pending = catalog.iter().any(Wallpaper::awaits_preview);
            live.set(|a| a.catalog = catalog);
            if !pending || attempt + 1 == POLLS {
                break;
            }
            glib::timeout_future_seconds(POLL_SECONDS).await;
        }
    });
}

/// Reads the player's state again: the wallpaper can change from somewhere else.
fn refresh(live: &Live<Animated>) {
    live.refresh(|live| async move {
        let Some(proxy) = service().await else {
            return;
        };
        if let Some(now) = state(&proxy).await {
            live.set(|a| a.player = now);
        }
    });
}

/// Calls a method of the service, says what went wrong and reads the state again.
fn call(
    live: &Live<Animated>,
    method: &'static str,
    parameters: Option<glib::Variant>,
    timeout: i32,
    report: bool,
) {
    live.run(move |live| async move {
        let Some(proxy) = service().await else {
            return;
        };
        let answer = proxy
            .call_future(
                method,
                parameters.as_ref(),
                gio::DBusCallFlags::NONE,
                timeout,
            )
            .await;
        if let Err(mut error) = answer {
            if report {
                gio::DBusError::strip_remote_error(&mut error);
                live.bg.toast(error.message().to_string());
            }
        }
        if let Some(now) = state(&proxy).await {
            live.set(|a| a.player = now);
        }
    });
}

/// Which picture the chooser that is open is for.
#[derive(Clone, Copy, PartialEq)]
enum Asked {
    Desktop,
    LockScreen,
}

pub struct Backgrounds {
    background: Option<Gs>,
    screensaver: Option<Gs>,
    pictures: Vec<PathBuf>,
    animated: Live<Animated>,
    thumbs: Thumbs,
    every: Every,
    asked: Option<Asked>,
}

/// One picture of a gallery: a button that shows a check when it is the one in use.
fn tile(
    ui: &mut Ui,
    look: &Look,
    thumb: Option<&ui::TextureHandle>,
    chosen: bool,
    name: &str,
) -> Response {
    let (rect, response) =
        ui.allocate_exact_size(vec2(WIDTH as f32, HEIGHT as f32), Sense::click());
    response.widget_info(|| WidgetInfo::selected(ui::Role::Button, true, chosen, name));
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let round = CornerRadius::same(10);
    ui.painter()
        .rect_filled(rect, round, look.color(look.palette.surface_panel));
    match thumb {
        Some(texture) => {
            ui::Image::new(texture)
                .corner_radius(round)
                .paint_at(ui, rect);
        }
        None => {
            let mark = Rect::from_center_size(rect.center(), vec2(32.0, 32.0));
            widgets::icon(ui, mark, "image", look.faint());
        }
    }
    if response.has_focus() || response.hovered() {
        let mark = Rect::from_center_size(rect.center_bottom() + vec2(0.0, 5.0), vec2(32.0, 3.0));
        ui.painter()
            .rect_filled(mark, 2.0, look.color(look.palette.accent_default));
    }
    if chosen {
        let at = rect.right_bottom() - vec2(16.0, 16.0);
        ui.painter()
            .circle_filled(at, 11.0, look.color(look.palette.accent_default));
        widgets::icon(
            ui,
            Rect::from_center_size(at, vec2(14.0, 14.0)),
            "check",
            look.color(look.palette.text_on_accent),
        );
    }
    response.on_hover_text(name)
}

/// Lays `count` tiles out in centred rows.
fn gallery(ui: &mut Ui, count: usize, mut draw: impl FnMut(&mut Ui, usize)) {
    const GAP: f32 = 12.0;
    let width = ui.available_width();
    let columns = (((width + GAP) / (WIDTH as f32 + GAP)) as usize).clamp(1, 8);
    let used = columns as f32 * (WIDTH as f32 + GAP) - GAP;
    ui.spacing_mut().item_spacing.y = GAP;
    for start in (0..count).step_by(columns) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            ui.add_space(((width - used) / 2.0).max(0.0));
            for index in start..(start + columns).min(count) {
                draw(ui, index);
            }
        });
    }
}

impl Backgrounds {
    pub fn new(bg: &Bg) -> Self {
        let animated = Live::new(bg, Animated::default());
        load(&animated);
        Self {
            background: gs::open(BACKGROUND),
            screensaver: gs::open("org.gnome.desktop.screensaver"),
            pictures: pictures(&roots()),
            animated,
            thumbs: Thumbs::new(bg.window().clone()),
            every: Every::default(),
            asked: None,
        }
    }

    fn set_still(&self, path: &Path) {
        let Some(background) = &self.background else {
            return;
        };
        let uri = uri_of(path);
        let settings = background.settings();
        let _ = settings.set_string("picture-uri", &uri);
        if background.has("picture-uri-dark") {
            let _ = settings.set_string("picture-uri-dark", &uri);
        }
        // A still picture replaces an animated one.
        call(&self.animated, "StopWallpaper", None, 4_000, false);
    }

    pub fn reply(&mut self, reply: Reply) {
        let Some(asked) = self.asked.take() else {
            return;
        };
        let file = match reply {
            Reply::Files(files) => files.into_iter().next(),
            Reply::Failed(_, why) => {
                self.animated.bg.toast(why);
                None
            }
            _ => None,
        };
        let Some(path) = file else {
            return;
        };
        match asked {
            Asked::Desktop => self.set_still(&path),
            Asked::LockScreen => {
                if let Some(lock) = &self.screensaver {
                    let _ = lock.settings().set_string("picture-uri", &uri_of(&path));
                }
            }
        }
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        let look = cx.look;
        self.stills(ui, cx);
        self.lock_screen(ui, cx);
        if self.every.due(ui.ctx(), 5.0) && self.animated.get().available {
            refresh(&self.animated);
        }
        self.animations(ui, look);
    }

    fn stills(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        let look = cx.look;
        let Some(background) = &self.background else {
            return;
        };
        let mut choose = false;
        let fit = background.choice("picture-options", tr("Fit"), &FIT);
        kit::group(ui, look, tr("Desktop background"), "", |rows| {
            choose = rows.link("image", tr("Choose a picture…"), "").clicked();
            if let Some(fit) = fit.map(|row| row.icon("fit-width")) {
                fit.draw(rows);
            }
        });
        if choose {
            self.asked = Some(Asked::Desktop);
            cx.choose_files(tr("Choose a picture…"), tr("Pictures"), IMAGES);
        }
        let current = background.settings().string("picture-uri").to_string();
        let mut picked = None;
        let (pictures, thumbs) = (&self.pictures, &mut self.thumbs);
        gallery(ui, pictures.len(), |ui, index| {
            let path = &pictures[index];
            let name = original(path)
                .map(|(_, title)| title.to_owned())
                .or_else(|| path.file_stem().map(|n| n.to_string_lossy().into_owned()))
                .unwrap_or_default();
            let thumb = if ui.is_rect_visible(Rect::from_min_size(
                ui.cursor().min,
                vec2(WIDTH as f32, HEIGHT as f32),
            )) {
                thumbs.get(path, None)
            } else {
                None
            };
            if tile(ui, look, thumb, uri_of(path) == current, &name).clicked() {
                picked = Some(path.clone());
            }
        });
        if let Some(path) = picked {
            self.set_still(&path);
        }
    }

    fn lock_screen(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        let look = cx.look;
        let Some(lock) = self.screensaver.as_ref().filter(|l| l.has("picture-uri")) else {
            return;
        };
        let settings = lock.settings();
        let uri = settings.string("picture-uri");
        let name = if uri.is_empty() {
            tr("Same as desktop").to_owned()
        } else {
            gio::File::for_uri(&uri)
                .basename()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        let mut choose = false;
        kit::group(ui, look, tr("Lock screen"), "", |rows| {
            rows.row("lock", tr("Lock screen picture"), &name, |ui| {
                choose = kit::button(ui, look, tr("Choose…")).clicked();
                if kit::button(ui, look, tr("Same as desktop")).clicked() {
                    let _ = settings.set_string("picture-uri", "");
                }
            });
        });
        if choose {
            self.asked = Some(Asked::LockScreen);
            cx.choose_files(tr("Lock screen picture"), tr("Pictures"), IMAGES);
        }
    }

    /// Only when the service says the player is installed.
    fn animations(&mut self, ui: &mut Ui, look: &Look) {
        let animated = self.animated.get().clone();
        if !animated.available {
            return;
        }
        let player = &animated.player;
        kit::group(ui, look, tr("Animated backgrounds"), "", |rows| {
            rows.row("play", &player.message, "", |ui| {
                ui.add_enabled_ui(player.requested, |ui| {
                    if kit::button(ui, look, tr("Stop")).clicked() {
                        call(&self.animated, "StopWallpaper", None, 10_000, true);
                    }
                });
            });
            let labels: Vec<&str> = PAUSE_CHOICES.iter().map(|l| tr(l)).collect();
            rows.row("pause", tr("Pause automatically"), "", |ui| {
                let now = player.options.pause;
                ui.add_enabled_ui(now.is_some(), |ui| {
                    let picked = kit::pick(
                        ui,
                        look,
                        "wallpaper-pause",
                        tr("Pause automatically"),
                        &labels,
                        now.map(|p| p as usize),
                        260.0,
                    );
                    if let Some(value) = picked {
                        let args = ("pause-on-maximize-or-fullscreen", value as i32).to_variant();
                        call(
                            &self.animated,
                            "SetWallpaperOption",
                            Some(args),
                            4_000,
                            true,
                        );
                    }
                });
            });
        });
        let mut picked = None;
        let thumbs = &mut self.thumbs;
        gallery(ui, animated.catalog.len(), |ui, index| {
            let item = &animated.catalog[index];
            let area = Rect::from_min_size(ui.cursor().min, vec2(WIDTH as f32, HEIGHT as f32));
            let thumb = if ui.is_rect_visible(area) {
                thumbs.get(Path::new(&item.preview), Some(Path::new(&item.path)))
            } else {
                None
            };
            let chosen = player.is_active(&item.path);
            if tile(ui, look, thumb, chosen, &item.details()).clicked() {
                picked = Some(item.path.clone());
            }
        });
        if let Some(path) = picked {
            // Setting one can take a while: the service prepares the video first.
            call(
                &self.animated,
                "SetWallpaper",
                Some((path.as_str(),).to_variant()),
                60_000,
                true,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_installed_artwork_has_collection_priority() {
        let root = Path::new(COLLECTION);
        assert_eq!(roots()[0], root);
        assert_eq!(
            original(&root.join("nodalix-pliegue.jpg")),
            Some((0, "Pliegue"))
        );
        assert_eq!(
            original(&root.join("nodalix-paramo.jpg")),
            Some((3, "Páramo"))
        );
        assert_eq!(original(Path::new("/tmp/nodalix-paramo.jpg")), None);
    }
}
