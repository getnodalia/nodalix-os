// SPDX-License-Identifier: GPL-3.0-or-later
use super::broker::Broker;
use super::*;
use serde_json::{Value, json};
use std::io::{self, Cursor, Read, Write};

struct Seat {
    replies: Cursor<Vec<u8>>,
    sent: Vec<u8>,
}
impl Seat {
    fn with(events: &[Value]) -> Self {
        let mut bytes = Vec::new();
        for event in events {
            let payload = serde_json::to_vec(event).unwrap();
            bytes.extend_from_slice(&(payload.len() as u32).to_ne_bytes());
            bytes.extend(payload);
        }
        Self {
            replies: Cursor::new(bytes),
            sent: Vec::new(),
        }
    }
    fn requests(&self) -> Vec<Value> {
        let mut bytes = &self.sent[..];
        let mut requests = vec![];
        while !bytes.is_empty() {
            let (len, rest) = bytes.split_at(4);
            let (payload, rest) =
                rest.split_at(u32::from_ne_bytes(len.try_into().unwrap()) as usize);
            requests.push(serde_json::from_slice(payload).unwrap());
            bytes = rest;
        }
        requests
    }
}
impl Read for Seat {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = buf.len().min(2);
        self.replies.read(&mut buf[..n])
    }
}
impl Write for Seat {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.sent.write(bytes)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
fn begin(desktop: Desktop) -> Action {
    Action::Begin("demo".into(), desktop)
}
fn ok() -> Value {
    json!({"type":"success"})
}
fn prompt(kind: &str) -> Value {
    json!({"type":"auth_message","auth_message_type":kind,"auth_message":"Pregunta"})
}

#[test]
fn waits_for_every_challenge_before_starting_the_selected_session() {
    for desktop in [Desktop::Native, Desktop::Recovery] {
        let mut seat = Seat::with(&[
            prompt("info"),
            prompt("secret"),
            prompt("visible"),
            ok(),
            ok(),
        ]);
        let mut broker = Broker::new(&mut seat);
        assert!(matches!(
            broker.handle(begin(desktop)).unwrap(),
            Reply::Prompt { hidden: true, .. }
        ));
        assert!(matches!(
            broker
                .handle(Action::Answer(Zeroizing::new("demo".into())))
                .unwrap(),
            Reply::Prompt { hidden: false, .. }
        ));
        assert_eq!(
            broker
                .handle(Action::Answer(Zeroizing::new("test".into())))
                .unwrap(),
            Reply::Started
        );
        let requests = seat.requests();
        assert_eq!(requests.len(), 5);
        assert_eq!(requests[0]["type"], "create_session");
        assert!(requests[1]["response"].is_null());
        assert_eq!(requests[2]["response"], "demo");
        assert_eq!(requests[3]["response"], "test");
        assert_eq!(requests[4]["type"], "start_session");
        let expected = match desktop {
            Desktop::Native => json!(["/usr/lib/nodalix/shell/nodalix-compositor", "--session"]),
            Desktop::Recovery => json!(["/usr/lib/nodalix/nodalix-gnome-session"]),
        };
        assert_eq!(requests[4]["cmd"], expected);
        if desktop == Desktop::Native {
            let env = requests[4]["env"].as_array().unwrap();
            assert!(env.contains(&json!("PATH=/usr/local/sbin:/usr/local/bin:/usr/bin")));
        }
        assert!(!requests[4].to_string().contains("demo"));
    }
}

#[test]
fn refusal_and_escape_both_close_the_conversation() {
    let mut seat = Seat::with(&[
        json!({"type":"error","error_type":"auth_error"}),
        ok(),
        prompt("secret"),
        ok(),
    ]);
    let mut broker = Broker::new(&mut seat);
    assert_eq!(
        broker.handle(begin(Desktop::Native)).unwrap(),
        Reply::Reset(true)
    );
    broker.handle(begin(Desktop::Recovery)).unwrap();
    assert_eq!(broker.handle(Action::Cancel).unwrap(), Reply::Reset(false));
    assert!(broker.handle(Action::Answer(Zeroizing::default())).is_err());
    let messages = seat.requests();
    assert_eq!(messages[1]["type"], "cancel_session");
    assert_eq!(messages[3]["type"], "cancel_session");
    assert!(messages.iter().all(|m| m["type"] != "start_session"));
}

#[test]
fn incomplete_frames_and_unknown_replies_fail_closed() {
    for bytes in [
        vec![5, 0],
        u32::MAX.to_ne_bytes().to_vec(),
        vec![1, 0, 0, 0, b'{'],
    ] {
        let mut seat = Seat {
            replies: Cursor::new(bytes),
            sent: Vec::new(),
        };
        assert!(
            Broker::new(&mut seat)
                .handle(begin(Desktop::Native))
                .is_err()
        );
        assert_eq!(seat.requests().len(), 1);
    }
    let mut seat = Seat::with(&[prompt("unknown")]);
    let mut broker = Broker::new(&mut seat);
    assert!(broker.handle(begin(Desktop::Native)).is_err());
    assert_eq!(seat.requests().len(), 1);
}

#[test]
fn never_confuse_a_failed_launch_with_a_successful_login() {
    let mut seat = Seat::with(&[ok(), json!({"type":"error"}), ok()]);
    assert_eq!(
        Broker::new(&mut seat)
            .handle(begin(Desktop::Native))
            .unwrap(),
        Reply::Reset(true)
    );
}

#[test]
fn reject_ambiguous_names_and_unexpected_commands() {
    for name in ["", "-x", "root", "demo\n", "a;b", "a b", "a/b", "$USER"] {
        assert!(!broker::account(name));
    }
    assert!(!broker::account("greeter"));
    assert!(!broker::account("nodalix-greeter"));
    assert!(broker::account("ana.r-2"));
    let mut seat = Seat::with(&[prompt("secret")]);
    let mut broker = Broker::new(&mut seat);
    broker.handle(begin(Desktop::Native)).unwrap();
    assert!(broker.handle(begin(Desktop::Recovery)).is_err());
    assert_eq!(seat.requests().len(), 1);
}

#[test]
fn preview_neither_collects_input_nor_launches_a_session() {
    let mut login = Login::new(None, None);
    login.typed(None, "discard");
    assert_eq!(login.username, "Demo");
    login.typed(Some(Key::Tab), "");
    assert_eq!(login.desktop, Desktop::Recovery);
    login.typed(Some(Key::Enter), "");
    assert!(matches!(login.page, Page::Preview));
    login.typed(None, "discard");
    assert_eq!(login.secret.length(), 0);
    login.cancel();
    assert!(matches!(login.page, Page::Account));
    login.cancel();
    assert!(matches!(login.page, Page::Finished));
}

#[test]
fn expiry_clears_the_answer_and_prevents_session_switching() {
    let (tx, rx) = mpsc::channel();
    let mut login = Login::new(Some(tx), None);
    login.receive(Reply::Prompt {
        text: "Test".into(),
        hidden: true,
    });
    login.typed(None, "ñ");
    login.typed(Some(Key::Tab), "");
    assert_eq!(login.secret.length(), 1);
    assert_eq!(login.desktop, Desktop::Native);
    login.last = Instant::now() - INACTIVE;
    login.expire();
    assert_eq!(login.secret.length(), 0);
    assert!(matches!(rx.try_recv(), Ok(Action::Cancel)));
    assert!(matches!(login.page, Page::Waiting));
}

#[test]
fn desktop_picker_renders_in_both_themes_at_different_scales() {
    for mode in [nodalia_theme::Mode::Light, nodalia_theme::Mode::Dark] {
        for (w, h, scale) in [(360., 320., 1.), (1280., 720., 1.25), (1920., 1080., 2.)] {
            let ctx = egui::Context::default();
            let palette = nodalix_shell::theme::install(&ctx, mode, None);
            let mut login = Login::new(None, None);
            for _ in 0..2 {
                let mut input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(w, h),
                    )),
                    ..Default::default()
                };
                input
                    .viewports
                    .get_mut(&egui::ViewportId::ROOT)
                    .unwrap()
                    .native_pixels_per_point = Some(scale);
                let mut output = ctx.run_ui(input, |ui| view::paint(&mut login, ui, &palette));
                assert!(
                    !ctx.tessellate(output.shapes, output.pixels_per_point)
                        .is_empty()
                );
                output.textures_delta.clear();
                login.submit();
            }
        }
    }
}

#[test]
fn disconnected_broker_erases_pending_input_and_cannot_report_success() {
    let (tx, rx) = mpsc::channel();
    let mut login = Login::new(Some(tx), None);
    login.receive(Reply::Prompt {
        text: "Test".into(),
        hidden: true,
    });
    login.typed(None, "demo");
    drop(rx);
    login.submit();
    assert!(matches!(login.page, Page::Failed));
    assert_eq!(login.secret.length(), 0);
    login.typed(Some(Key::Enter), "");
    assert!(matches!(login.page, Page::Failed));
}

#[test]
fn feedback_loop_from_daemon_never_starts_a_desktop() {
    let mut seat = Seat::with(&vec![prompt("info"); 33]);
    assert!(
        Broker::new(&mut seat)
            .handle(begin(Desktop::Native))
            .is_err()
    );
    let messages = seat.requests();
    assert_eq!(messages.len(), 33);
    assert!(messages.iter().all(|m| m["type"] != "start_session"));
}

#[test]
fn reconnect_requires_an_explicit_action_and_a_fresh_account() {
    let (tx, rx) = mpsc::channel();
    let mut login = Login::new(Some(tx), None);
    login.username = "demo".into();
    login.desktop = Desktop::Recovery;
    login.receive(Reply::Prompt {
        text: "PIN".into(),
        hidden: true,
    });
    login.typed(None, "1234");
    login.receive(Reply::Unavailable);
    assert!(matches!(login.page, Page::Offline));
    assert!(login.username.is_empty());
    assert_eq!(login.secret.length(), 0);
    login.typed(None, "discard");
    assert!(rx.try_recv().is_err());
    login.typed(Some(Key::Enter), "");
    login.typed(Some(Key::Enter), "");
    assert!(matches!(rx.try_recv(), Ok(Action::Connect)));
    login.receive(Reply::Reset(false));
    login.typed(Some(Key::Enter), "");
    assert!(matches!(login.page, Page::Account));
    assert!(rx.try_recv().is_err());
    assert_eq!(login.desktop, Desktop::Recovery);
}

#[test]
fn service_loss_and_fresh_login_over_unix_streams() {
    use std::os::unix::net::UnixStream;
    fn read_request(peer: &mut UnixStream) -> Value {
        let mut size = [0; 4];
        peer.read_exact(&mut size).unwrap();
        let size = u32::from_ne_bytes(size) as usize;
        assert!(size <= 4096);
        let mut payload = vec![0; size];
        peer.read_exact(&mut payload).unwrap();
        serde_json::from_slice(&payload).unwrap()
    }
    let (first, mut old) = UnixStream::pair().unwrap();
    let (second, mut new) = UnixStream::pair().unwrap();
    let timeout = Duration::from_secs(5);
    for stream in [&first, &second, &old, &new] {
        stream.set_read_timeout(Some(timeout)).unwrap();
    }
    let (tx, rx) = mpsc::channel();
    let (out, replies) = mpsc::channel();
    let worker = thread::spawn(move || {
        let mut sockets = [first, second].into_iter();
        broker::serve(
            rx,
            || Ok(sockets.next().unwrap()),
            |reply| out.send(reply).is_ok(),
        );
    });
    let next = || replies.recv_timeout(timeout).unwrap();
    tx.send(Action::Connect).unwrap();
    assert_eq!(next(), Reply::Reset(false));
    tx.send(begin(Desktop::Native)).unwrap();
    assert_eq!(read_request(&mut old)["type"], "create_session");
    old.write_all(Seat::with(&[prompt("secret")]).replies.get_ref())
        .unwrap();
    assert!(matches!(next(), Reply::Prompt { hidden: true, .. }));
    tx.send(Action::Answer(Zeroizing::new("one-use".into())))
        .unwrap();
    assert_eq!(read_request(&mut old)["type"], "post_auth_message_response");
    drop(old);
    assert_eq!(next(), Reply::Unavailable);
    tx.send(begin(Desktop::Native)).unwrap();
    assert_eq!(next(), Reply::Unavailable);
    tx.send(Action::Connect).unwrap();
    assert_eq!(next(), Reply::Reset(false));
    tx.send(Action::Begin("fresh".into(), Desktop::Recovery))
        .unwrap();
    assert_eq!(
        read_request(&mut new),
        json!({"type":"create_session","username":"fresh"})
    );
    new.write_all(Seat::with(&[ok(), ok()]).replies.get_ref())
        .unwrap();
    let start = read_request(&mut new);
    assert_eq!(start["type"], "start_session");
    assert_eq!(
        start["cmd"],
        json!(["/usr/lib/nodalix/nodalix-gnome-session"])
    );
    assert_eq!(next(), Reply::Started);
    worker.join().unwrap();
    assert!(replies.try_recv().is_err());
}

#[test]
fn losing_a_display_wipes_only_its_own_answer() {
    let (tx, rx) = mpsc::channel();
    let mut login = Login::new(Some(tx), None);
    login.receive(Reply::Prompt {
        text: "PIN".into(),
        hidden: true,
    });
    login.turn_to(2);
    login.typed(None, "pin");
    login.forget(1);
    assert_eq!(login.secret.length(), 3);
    login.turn_to(3);
    login.typed(Some(Key::Enter), "");
    assert!(rx.try_recv().is_err());
    assert_eq!(login.secret.length(), 0);
    login.typed(None, "new");
    login.forget(3);
    assert_eq!(login.secret.length(), 0);
    assert!(matches!(login.page, Page::Challenge { .. }));
}

#[test]
fn secondary_screen_never_displays_account_or_pam_conversation() {
    let (tx, _rx) = mpsc::channel();
    let mut login = Login::new(Some(tx), None);
    let ctx = egui::Context::default();
    let palette = nodalix_shell::theme::install(&ctx, nodalia_theme::Mode::Dark, None);
    login.username = "demo-user".into();
    login.receive(Reply::Prompt {
        text: "Example challenge".into(),
        hidden: false,
    });
    login.turn_to(1);
    login.typed(None, "sample-response");
    let mut draw = |screen, focused| {
        login.turn_to(screen);
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280., 720.),
            )),
            focused,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            login.ui(ui, &palette, None);
        });
        output.textures_delta.clear();
        output
            .shapes
            .into_iter()
            .filter_map(|s| {
                if let egui::Shape::Text(t) = s.shape {
                    Some(t.galley.text().to_owned())
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    };
    let active = draw(1, true);
    for expected in ["demo-user", "Example challenge", "sample-response"] {
        assert!(active.contains(expected), "{active}");
    }
    assert_eq!(draw(2, false), "Nodalix");
    assert_eq!(draw(1, false), "Nodalix");
    assert!(!draw(2, true).contains("sample-response"));
}

#[test]
fn a_native_only_machine_never_offers_a_missing_session() {
    let (tx, rx) = mpsc::channel();
    let mut login = Login::new(Some(tx), None);
    login.recovery = false;
    for key in [Key::Tab, Key::ArrowLeft, Key::ArrowRight] {
        login.typed(Some(key), "");
        assert_eq!(login.desktop, Desktop::Native);
    }
    login.typed(None, "marina");
    login.typed(Some(Key::Enter), "");
    assert!(matches!(
        rx.try_recv(),
        Ok(Action::Begin(_, Desktop::Native))
    ));
}

#[test]
fn refusal_with_an_exited_pam_worker_requires_a_confirmed_reset() {
    let refused = json!({"type":"error","error_type":"auth_error"});
    let gone = json!({"type":"error","error_type":"error"});
    let mut seat = Seat::with(&[refused.clone(), gone.clone(), ok(), prompt("secret")]);
    let mut broker = Broker::new(&mut seat);
    assert_eq!(
        broker.handle(begin(Desktop::Native)).unwrap(),
        Reply::Reset(true)
    );
    assert!(matches!(
        broker.handle(begin(Desktop::Native)).unwrap(),
        Reply::Prompt { hidden: true, .. }
    ));
    let messages = seat.requests();
    assert_eq!(messages[1]["type"], "cancel_session");
    assert_eq!(messages[2]["type"], "cancel_session");
    assert_eq!(messages[3]["type"], "create_session");
    assert!(messages.iter().all(|m| m["type"] != "start_session"));

    let mut seat = Seat::with(&[refused, gone.clone(), gone, ok()]);
    assert!(
        Broker::new(&mut seat)
            .handle(begin(Desktop::Native))
            .is_err()
    );
    assert_eq!(seat.requests().len(), 3);
}
