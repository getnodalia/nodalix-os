//! The client against a server of our own on this computer.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use nodalix_online::{Client, Error, Rules};
use soup::prelude::*;

const RULES: Rules = Rules {
    fresh: Duration::from_secs(60),
    gap: Duration::ZERO,
};
const DATE: &str = "Tue, 01 Dec 2026 00:00:00 GMT";

#[test]
fn answers_are_kept_revalidated_and_survive_the_server_going_away() {
    let context = glib::MainContext::new();
    let dir = std::env::temp_dir().join(format!("nodalix-online-{}", std::process::id()));
    // The server and the client both need this context to be the thread's own.
    context
        .with_thread_default(|| {
            let seen: Rc<RefCell<Vec<(String, String)>>> = Rc::default();
            let server = soup::Server::builder().build();
            let log = seen.clone();
            server.add_handler(None, move |_, message, path, _| {
                let header = |name| {
                    message
                        .request_headers()
                        .and_then(|h| h.one(name))
                        .map_or_else(String::new, |s| s.to_string())
                };
                log.borrow_mut()
                    .push((header("User-Agent"), header("If-Modified-Since")));
                let headers = message.response_headers().unwrap();
                match path {
                    "/kept" => {
                        headers.replace("Cache-Control", "max-age=600");
                        message.set_status(200, None);
                        message.set_response(Some("text/plain"), soup::MemoryUse::Copy, b"one");
                    }
                    "/changed" if header("If-Modified-Since") == DATE => {
                        headers.replace("Cache-Control", "no-cache");
                        message.set_status(304, None);
                    }
                    "/changed" => {
                        headers.replace("Cache-Control", "no-cache");
                        headers.replace("Last-Modified", DATE);
                        message.set_status(200, None);
                        message.set_response(Some("text/plain"), soup::MemoryUse::Copy, b"two");
                    }
                    _ => message.set_status(404, None),
                }
            });
            server
                .listen_local(0, soup::ServerListenOptions::empty())
                .unwrap();
            let base = server.uris()[0].to_string();
            let base = base.trim_end_matches('/');
            let client = Client::keeping_in("Test", dir.clone());
            let get = |path: &str| context.block_on(client.get(&format!("{base}{path}"), RULES));

            assert_eq!(get("/kept").unwrap().body, b"one");
            assert_eq!(get("/kept").unwrap().body, b"one");
            assert_eq!(seen.borrow().len(), 1, "a fresh answer is not asked again");
            assert!(seen.borrow()[0].0.starts_with("NodalixTest/"));

            assert_eq!(get("/changed").unwrap().body, b"two");
            let again = get("/changed").unwrap();
            assert_eq!((again.body.as_slice(), again.stale), (&b"two"[..], false));
            assert_eq!(seen.borrow()[2].1, DATE);

            assert!(matches!(get("/missing"), Err(Error::Refused(404))));

            soup::prelude::ServerExt::disconnect(&server);
            drop(server);
            let offline = get("/changed").unwrap();
            assert!(offline.stale);
            assert_eq!(offline.body, b"two");
        })
        .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}
