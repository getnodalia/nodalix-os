//! The window: a sidebar of pages beside the page that is open.

use std::collections::HashMap;
use std::sync::mpsc;
use std::time::Duration;

use ajustes_core::pages;
use nodalix_icons::Icons;
use nodalix_nui::dialogs::{heading, sheet};
use nodalix_nui::theme::Look;
use nodalix_nui::ui::{self, pos2, vec2, Id, Key, Modifiers, Rect, Ui, UiBuilder, ViewportCommand};
use nodalix_nui::{accel, appmenu, forms, widgets, window, Desktop, Reply, Screen, Shell};

use crate::bg::Bg;
use crate::i18n::tr;
use crate::pages as views;

/// The sidebar's search field.
const SEARCH: &str = "settings search";
/// Width of the sidebar.
const SIDEBAR: f32 = 248.0;
/// A page asked for by another launch travels as an address, so it is not read as a file.
const ARGUMENT: &str = "nodalix-settings:";
const ACTION: &str = "nodalix-action:open-page:";

pub fn argument(page: &str) -> String {
    format!("{ARGUMENT}{page}")
}

/// One page of Settings, built the first time it is shown.
pub trait Page {
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_>);

    /// Another page is shown now.
    fn leave(&mut self) {}

    /// The page is reading the next keys pressed, so the window leaves them alone.
    fn grabs_keys(&self) -> bool {
        false
    }

    /// The window is about to close.
    fn closing(&mut self) {}

    /// The answer to a file or folder chooser this page opened.
    fn reply(&mut self, _reply: Reply, _cx: &mut Cx<'_>) {}
}

/// A question before something is lost.
struct Confirm {
    heading: String,
    body: String,
    accept: String,
    yes: Box<dyn FnOnce()>,
    turn: u64,
}

/// What the window keeps for its pages.
pub struct Parts {
    pub bg: Bg,
    /// The icons of applications.
    pub icons: Icons,
    confirm: Option<Confirm>,
    turn: u64,
    /// The page that is waiting for a chooser to answer.
    asked: Option<&'static str>,
}

/// What a page can reach while it is drawn.
pub struct Cx<'a> {
    pub look: &'a Look,
    pub desktop: &'a Desktop,
    pub parts: &'a mut Parts,
    page: &'static str,
}

impl Cx<'_> {
    /// Asks `heading` and runs `yes` only if the person agrees.
    pub fn confirm(
        &mut self,
        heading: impl Into<String>,
        body: impl Into<String>,
        accept: impl Into<String>,
        yes: impl FnOnce() + 'static,
    ) {
        self.parts.turn += 1;
        self.parts.confirm = Some(Confirm {
            heading: heading.into(),
            body: body.into(),
            accept: accept.into(),
            yes: Box::new(yes),
            turn: self.parts.turn,
        });
    }

    /// A number no sheet has had yet, so that each one starts fresh.
    pub fn sheet_id(&mut self) -> Id {
        self.parts.turn += 1;
        Id::unique(("settings sheet", self.parts.turn))
    }

    /// Asks for files of the kinds in `types`; the answer comes to [`Page::reply`].
    pub fn choose_files(&mut self, title: &str, kind: &str, types: &'static [&'static str]) {
        self.parts.asked = Some(self.page);
        self.desktop.choose_files(title, kind, types);
    }

    /// Asks for a file of any kind.
    pub fn choose_any(&mut self, title: &str) {
        self.parts.asked = Some(self.page);
        self.desktop.open_documents(title, None);
    }

    pub fn choose_folder(&mut self, title: &str, current: &std::path::Path) {
        self.parts.asked = Some(self.page);
        self.desktop.choose_folder(title, current);
    }
}

/// The NDL picture of each page.
pub(crate) fn icon(page: &str) -> &'static str {
    match page {
        "appearance" => "palette",
        "desktop" => "panel-bottom",
        "updates" => "refresh",
        "network" => "globe",
        "wifi" => "wifi",
        "bluetooth" => "link",
        "sharing" => "share",
        "localsend" => "send",
        "online-accounts" => "users",
        "cloud" => "cloud",
        "display" => "monitor",
        "sound" => "volume",
        "power" => "battery",
        "keyboard" => "text-box",
        "mouse" => "select",
        "printers" => "print",
        "color" => "droplet",
        "notifications" => "bell",
        "multitasking" => "layout",
        "storage" => "database",
        "applications" => "grid-view",
        "privacy" => "shield",
        "accessibility" => "zoom",
        "datetime" => "clock",
        "region" => "flag",
        "users" => "user",
        _ => "info",
    }
}

pub struct Settings {
    current: &'static str,
    /// The pages shown so far: opening Settings costs one page, and the pages nobody opened
    /// never ask a service for anything.
    built: HashMap<&'static str, Box<dyn Page>>,
    parts: Parts,
    toasts: mpsc::Receiver<String>,
    toast: Option<(String, f64)>,
    /// Bring the chosen page's row into view.
    reveal: bool,
    /// What the sidebar is searched for.
    query: String,
}

impl Settings {
    pub fn new(shell: &mut Shell) -> Self {
        // Settings decides the system's style: an old `default` becomes light.
        views::appearance::settle_style();
        let (bg, toasts) = Bg::start(shell.ctx.clone());
        let mut this = Self::with(bg, toasts, Icons::new(shell.ctx.clone()));
        // For screenshots and tests.
        if let Some(page) = std::env::var("NODALIX_SETTINGS_PAGE")
            .ok()
            .and_then(|id| pages::resolve(&id))
        {
            this.go(page.id);
        }
        this
    }

    pub fn with(bg: Bg, toasts: mpsc::Receiver<String>, icons: Icons) -> Self {
        Self {
            current: pages::SECTIONS
                .first()
                .and_then(|(_, pages)| pages.first())
                .map_or("appearance", |p| p.id),
            built: HashMap::new(),
            parts: Parts {
                bg,
                icons,
                confirm: None,
                turn: 0,
                asked: None,
            },
            toasts,
            toast: None,
            reveal: true,
            query: String::new(),
        }
    }

    #[cfg(test)]
    pub fn current(&self) -> &'static str {
        self.current
    }

    pub fn go(&mut self, page: &'static str) {
        if pages::find(page).is_some() && page != self.current {
            self.show_page(page);
            self.reveal = true;
        }
    }

    fn show_page(&mut self, page: &'static str) {
        if page == self.current {
            return;
        }
        if let Some(left) = self.built.get_mut(self.current) {
            left.leave();
        }
        self.current = page;
    }

    /// The field over the sidebar. Enter opens the first page found, Esc empties it.
    fn search(&mut self, ui: &mut Ui, look: &Look) {
        let id = Id::unique(SEARCH);
        let typing = ui.memory(|m| m.has_focus(id));
        // Read before the field sees them.
        let enter = typing && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
        if !self.query.is_empty()
            && typing
            && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            self.query.clear();
        }
        widgets::search_field(
            ui,
            look,
            id,
            &mut self.query,
            tr("Search"),
            tr("Search settings"),
        );
        if enter {
            if let Some(page) = pages::search(&self.query, tr).first() {
                self.show_page(page.id);
            }
        }
    }

    fn sidebar(&mut self, ui: &mut Ui, look: &Look) {
        ui.spacing_mut().item_spacing.y = 2.0;
        let reveal = std::mem::take(&mut self.reveal);
        let mut chosen = None;
        if !self.query.trim().is_empty() {
            let found = pages::search(&self.query, tr);
            if found.is_empty() {
                ui.add_space(8.0);
                ui.add(
                    ui::Label::new(
                        ui::RichText::new(tr("Nothing found."))
                            .font(look.regular(12.5))
                            .color(look.quiet()),
                    )
                    .wrap(),
                );
            }
            for page in found {
                let selected = page.id == self.current;
                if widgets::row(ui, look, icon(page.id), tr(page.title), "", selected).clicked() {
                    chosen = Some(page.id);
                }
            }
            if let Some(page) = chosen {
                self.show_page(page);
            }
            return;
        }
        for (section, list) in pages::SECTIONS {
            if !section.is_empty() {
                ui.add_space(12.0);
                ui.label(
                    ui::RichText::new(format!("  {}", tr(section).to_uppercase()))
                        .font(look.strong(11.0))
                        .color(look.faint()),
                );
                ui.add_space(2.0);
            }
            for page in list.iter() {
                let selected = page.id == self.current;
                let response = widgets::row(ui, look, icon(page.id), tr(page.title), "", selected);
                if response.clicked() {
                    chosen = Some(page.id);
                }
                if selected && reveal {
                    response.scroll_to_me(None);
                }
            }
        }
        if let Some(page) = chosen {
            self.show_page(page);
        }
    }

    fn page(&mut self, ui: &mut Ui, look: &Look, desktop: &Desktop) {
        let id = self.current;
        let bg = self.parts.bg.clone();
        let page = self
            .built
            .entry(id)
            .or_insert_with(|| views::build(id, &bg));
        let mut cx = Cx {
            look,
            desktop,
            parts: &mut self.parts,
            page: id,
        };
        kit_page(ui, id, |ui| page.show(ui, &mut cx));
    }

    fn poll(&mut self, ctx: &ui::Context) {
        // What GSettings and GIO left for this thread.
        let main = glib::MainContext::default();
        for _ in 0..32 {
            if !main.iteration(false) {
                break;
            }
        }
        // Settings may be changed elsewhere while this window is open.
        ctx.request_repaint_after(Duration::from_secs(2));
        if let Some(text) = self.toasts.try_iter().last() {
            self.toast = Some((text, ctx.input(|i| i.time)));
        }
    }

    /// Show just the chosen page with its own sheets and feedback inside setup.
    pub(crate) fn embedded(&mut self, ui: &mut Ui, shell: &Shell) {
        let ctx = ui.ctx().clone();
        self.poll(&ctx);
        self.page(ui, &shell.look, &shell.desktop);
        self.confirm(&ctx, &shell.look);
        if let Some((text, since)) = &self.toast {
            widgets::toast(&ctx, &shell.look, text, *since);
        }
    }

    fn confirm(&mut self, ctx: &ui::Context, look: &Look) {
        let Some(confirm) = &self.parts.confirm else {
            return;
        };
        let mut answer = None;
        let id = Id::unique(("settings confirm", confirm.turn));
        let left = sheet(ctx, look, id, 400.0, |ui| {
            heading(ui, look, &confirm.heading);
            ui.add(
                ui::Label::new(ui::RichText::new(confirm.body.as_str()).color(look.quiet())).wrap(),
            );
            let pressed = forms::foot(
                ui,
                look,
                forms::Buttons {
                    accept: &confirm.accept,
                    cancel: tr("Cancel"),
                    delete: None,
                },
                true,
            );
            if pressed.accept {
                answer = Some(true);
            } else if pressed.cancel {
                answer = Some(false);
            }
        });
        if let Some(yes) = answer.or(left.then_some(false)) {
            let confirm = self.parts.confirm.take();
            if let (true, Some(confirm)) = (yes, confirm) {
                (confirm.yes)();
            }
            ctx.request_repaint();
        }
    }
}

fn kit_page(ui: &mut Ui, id: &str, add: impl FnOnce(&mut Ui)) {
    crate::kit::page(ui, id, add);
}

impl Screen for Settings {
    fn app_menu(&self) -> Vec<appmenu::Item> {
        // Use the very same page IDs and translations as the sidebar.
        let mut menu = vec![(tr("Settings"), tr("Search settings"), "search")];
        for &(heading, pages) in pages::SECTIONS {
            let label = if heading.is_empty() {
                tr("Settings")
            } else {
                tr(heading)
            };
            menu.extend(pages.iter().map(|page| (label, tr(page.title), page.id)));
        }
        menu.extend(appmenu::standard());
        menu
    }

    fn app_menu_enabled(&self) -> bool {
        self.parts.confirm.is_none()
            && self.parts.asked.is_none()
            && !self
                .built
                .get(self.current)
                .is_some_and(|page| page.grabs_keys())
    }

    fn menu_action(&mut self, name: &str, shell: &mut Shell) {
        if !self.app_menu_enabled() {
            return;
        }
        if name == "search" {
            shell
                .ctx
                .memory_mut(|m| m.request_focus(Id::unique(SEARCH)));
        } else if let Some(page) = pages::find(name) {
            self.query.clear();
            self.go(page.id);
        } else {
            appmenu::perform(&shell.ctx, ui::ViewportId::ROOT, name);
        }
    }

    fn ui(&mut self, ui: &mut Ui, shell: &mut Shell) {
        let ctx = ui.ctx().clone();
        self.poll(&ctx);
        let grabbed = self
            .built
            .get(self.current)
            .is_some_and(|page| page.grabs_keys());
        if !grabbed {
            for key in ["<Control>w", "<Control>q"] {
                if accel::parse(key).is_some_and(|s| ctx.input_mut(|i| i.consume_shortcut(&s))) {
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            }
        }
        if !grabbed && ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F)) {
            ctx.memory_mut(|m| m.request_focus(Id::unique(SEARCH)));
        }
        if self.parts.confirm.is_some()
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            self.parts.confirm = None;
        }

        let look = &shell.look;
        let (header, content) = window::frame(ui, look);
        window::header(ui, look, header, "", "", |_| {}, |_| {});
        let side = Rect::from_min_max(
            pos2(content.left(), header.top() + window::GAP),
            pos2(content.left() + SIDEBAR, content.bottom()),
        );
        let body = Rect::from_min_max(pos2(side.right() + window::GAP, content.top()), content.max);
        window::island(ui, look, side);
        ui.painter().text(
            pos2(side.center().x, header.center().y),
            ui::Align2::CENTER_CENTER,
            tr("Settings"),
            look.strong(14.0),
            look.ink(),
        );
        if let Some(page) = pages::find(self.current) {
            ui.painter().text(
                pos2(body.center().x, header.center().y),
                ui::Align2::CENTER_CENTER,
                tr(page.title),
                look.strong(14.0),
                look.ink(),
            );
        }
        let inner = Rect::from_min_max(
            pos2(side.left() + 6.0, header.bottom()),
            side.max - vec2(6.0, 6.0),
        );
        let mut list = ui.new_child(
            UiBuilder::new()
                .id_salt("sidebar")
                .max_rect(inner)
                .layout(ui::Layout::top_down(ui::Align::Min)),
        );
        self.search(&mut list, look);
        list.add_space(6.0);
        ui::ScrollArea::vertical()
            .id_salt("sidebar")
            .auto_shrink(false)
            .show(&mut list, |ui| self.sidebar(ui, look));
        let mut page = ui.new_child(
            UiBuilder::new()
                .id_salt(("body", self.current))
                .max_rect(body)
                .layout(ui::Layout::top_down(ui::Align::Min)),
        );
        self.page(&mut page, look, &shell.desktop);
        self.confirm(&ctx, look);
        if let Some((text, since)) = &self.toast {
            widgets::toast(&ctx, look, text, *since);
        }
        window::edges(ui);
    }

    fn open(&mut self, arguments: &[String], _shell: &mut Shell) {
        for argument in arguments {
            let name = argument
                .strip_prefix(ARGUMENT)
                .or_else(|| argument.strip_prefix(ACTION));
            if let Some(page) = name.and_then(pages::resolve) {
                self.go(page.id);
            }
        }
    }

    fn reply(&mut self, reply: Reply, shell: &mut Shell) {
        let Some(id) = self.parts.asked.take() else {
            return;
        };
        if let Some(page) = self.built.get_mut(id) {
            let mut cx = Cx {
                look: &shell.look,
                desktop: &shell.desktop,
                parts: &mut self.parts,
                page: id,
            };
            page.reply(reply, &mut cx);
        }
    }

    fn close(&mut self, _shell: &mut Shell) -> bool {
        for page in self.built.values_mut() {
            page.closing();
        }
        // What was just chosen is written before the process ends.
        gio::Settings::sync();
        true
    }

    fn title(&self) -> String {
        tr("Settings").to_string()
    }
}
