// SPDX-License-Identifier: GPL-3.0-or-later
//! Global menus. The session bus and the helper's pipes never block a panel frame.
//! Selection always refers back to the exact focus and model revision drawn.
use std::{
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::Duration,
};

use super::{
    Anchor, App, Event, Host, KeyboardInteractivity, Layer, LoopHandle, Palette, Surface, channel,
    host, wl_seat,
};

type Item = (String, bool, usize);
pub type Section = (String, Vec<Item>);
type Snapshot = (u64, u64, Vec<Section>);

pub fn app_name(id: &str) -> &str {
    let tail = id.trim().rsplit('.').next().unwrap_or_default();
    tail.strip_prefix("nodalix-").unwrap_or(tail)
}

#[derive(Default)]
pub struct Menus {
    pub sections: Vec<Section>,
    serial: u64,
    revision: u64,
    current: Arc<AtomicU64>,
    send: Option<mpsc::Sender<String>>,
}

impl Menus {
    pub fn listen(&mut self, handle: &LoopHandle<'static, Host>) {
        let (sender, events) = channel::channel();
        if let Err(error) = handle.insert_source(events, |event, (), host: &mut Host| {
            match event {
                Event::Msg(snapshot) => host.app.menus.receive(snapshot),
                Event::Closed => host.app.menus.focus(0),
            }
            host.redraw();
        }) {
            tracing::warn!(%error, "cannot monitor app menus");
            return;
        }
        let (send, commands) = mpsc::channel::<String>();
        self.send = Some(send);
        std::thread::spawn(move || {
            let Ok(path) = std::env::current_exe() else {
                return;
            };
            let mut broker = match Command::new(path.with_file_name("nodalix-appmenu"))
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
            {
                Ok(child) => child,
                Err(error) => {
                    tracing::warn!(%error,"application menu unavailable");
                    return;
                }
            };
            let (Some(mut input), Some(output)) = (broker.stdin.take(), broker.stdout.take())
            else {
                return;
            };
            std::thread::spawn(move || {
                for command in commands {
                    if writeln!(input, "{command}").is_err() {
                        break;
                    }
                }
            });
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                if let Ok(snapshot) = serde_json::from_str::<Snapshot>(&line)
                    && sender.send(snapshot).is_err()
                {
                    break;
                }
            }
            drop(sender);
            let _ = broker.wait();
        });
    }

    pub fn focus(&mut self, pid: u32) {
        self.serial = self.serial.wrapping_add(1);
        self.sections.clear();
        self.current.store(0, Ordering::Release);
        if let Some(send) = &self.send {
            let _ = send.send(format!("{pid} {}", self.serial));
        }
    }

    fn receive(&mut self, (serial, revision, sections): Snapshot) {
        if serial == self.serial && revision > self.revision {
            self.revision = revision;
            self.sections = sections;
            self.current.store(revision, Ordering::Release);
        }
    }

    pub fn open(&self, index: Option<usize>, left: i32) {
        let Some(send) = self.send.clone() else {
            return;
        };
        let sections = match index {
            Some(i) => self.sections.get(i).cloned().into_iter().collect(),
            None => self.sections.clone(),
        };
        if sections.is_empty() {
            return;
        }
        let popup = Popup {
            left: left as f32,
            sections,
            send,
            serial: self.serial,
            revision: self.revision,
            current: self.current.clone(),
            card: None,
        };
        std::thread::spawn(move || {
            let surface = Surface {
                namespace: "appmenu",
                layer: Layer::Overlay,
                anchor: Anchor::LEFT | Anchor::RIGHT | Anchor::TOP | Anchor::BOTTOM,
                width: 0,
                height: 0,
                margin_bottom: 0,
                exclusive_zone: 0,
                keyboard: KeyboardInteractivity::Exclusive,
            };
            if let Err(error) = host::run(surface, |_, _| popup) {
                tracing::warn!(%error,"could not open application menu");
            }
        });
    }
}

struct Popup {
    left: f32,
    sections: Vec<Section>,
    send: mpsc::Sender<String>,
    serial: u64,
    revision: u64,
    current: Arc<AtomicU64>,
    card: Option<host::Shape>,
}

impl App for Popup {
    fn ui(&mut self, ui: &mut egui::Ui, _: &Palette, _: Option<&wl_seat::WlSeat>) -> bool {
        if self.current.load(Ordering::Acquire) != self.revision
            || ui.input(|i| i.key_pressed(egui::Key::Escape))
        {
            return false;
        }
        let whole = ui.max_rect();
        let width = (whole.width() - 16.).clamp(1., 300.);
        let left = self.left.clamp(4., (whole.width() - width - 4.).max(4.));
        let area = egui::Rect::from_min_size(
            egui::pos2(left, 4.),
            egui::vec2(width, (whole.height() - 8.).max(1.)),
        );
        let mut action = None;
        let body = ui
            .scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
                egui::Frame::popup(ui.style())
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .max_height((area.height() - 20.).max(1.))
                            .show(ui, |ui| {
                                ui.set_width((width - 24.).max(1.));
                                for (title, items) in &self.sections {
                                    if self.sections.len() > 1 {
                                        ui.strong(title);
                                    }
                                    for (label, enabled, id) in items {
                                        let button = egui::Button::new(label)
                                            .min_size(egui::vec2(ui.available_width(), 28.))
                                            .frame(false);
                                        if ui.add_enabled(*enabled, button).clicked() {
                                            action = Some(*id);
                                        }
                                    }
                                }
                            });
                    })
                    .response
                    .rect
            })
            .inner;
        self.card = Some(host::Shape::card(body, whole));
        if let Some(id) = action {
            if self.current.load(Ordering::Acquire) == self.revision {
                let _ = self
                    .send
                    .send(format!("{} {} {id}", self.serial, self.revision));
            }
            return false;
        }
        !ui.input(|i| {
            i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !body.contains(p))
        })
    }

    fn shape(&self) -> Option<host::Shape> {
        self.card
    }
    fn next_change(&self) -> Option<Duration> {
        Some(Duration::from_millis(150))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn focus_and_revision_fence_late_menus() {
        let mut menus = Menus::default();
        let items = vec![("Archivo".into(), vec![("Guardar".into(), true, 0)])];
        menus.focus(21);
        menus.receive((1, 2, items.clone()));
        menus.receive((1, 1, vec![]));
        assert_eq!(menus.sections, items);
        menus.focus(36);
        menus.receive((1, 3, items));
        assert!(menus.sections.is_empty());
        assert_eq!(menus.current.load(Ordering::Acquire), 0);
    }
    #[test]
    fn labels_use_the_application_instead_of_document_titles() {
        assert_eq!(app_name("os.nodalix.Archivador"), "Archivador");
        assert_eq!(app_name("nodalix-terminal"), "terminal");
        assert_eq!(app_name(""), "");
    }
}
