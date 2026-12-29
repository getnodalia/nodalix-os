// SPDX-License-Identifier: GPL-3.0-or-later
//! The connection is a lease on the preview. Closing it is the cancel operation.
use ajustes_core::screen_profile::{endpoint, CATALOG_LIMIT, PREVIEW, QUERY, VERSION, WATCH};
use std::{
    io::{self, Read, Write},
    os::unix::net::UnixStream,
    time::{Duration, Instant},
};

use super::{store::Editor, watch::Watch};
use crate::bg::Bg;
const WAIT: Duration = Duration::from_secs(5);

fn connect() -> io::Result<UnixStream> {
    let name = std::env::var_os("WAYLAND_DISPLAY").ok_or(io::ErrorKind::NotFound)?;
    UnixStream::connect(endpoint(&name)?)
}

pub(super) fn catalog(bg: &Bg) -> io::Result<(String, Option<Watch>)> {
    let (source, stream) = query(connect)?;
    Ok((source, stream.and_then(|s| Watch::new(s, bg))))
}

fn query(
    mut open: impl FnMut() -> io::Result<UnixStream>,
) -> io::Result<(String, Option<UnixStream>)> {
    let mut stream = open()?;
    // Subscribe and read a snapshot in the same compositor turn. An older
    // session rejects the extended request and still accepts a plain query.
    match read_catalog(&mut stream, WATCH) {
        Ok(source) => Ok((source, Some(stream))),
        Err(_) => Ok((read_catalog(&mut open()?, QUERY)?, None)),
    }
}

fn read_catalog(stream: &mut UnixStream, request: &[u8]) -> io::Result<String> {
    stream.set_write_timeout(Some(WAIT))?;
    stream.set_read_timeout(Some(WAIT))?;
    stream.write_all(request)?;
    let mut header = [0; 4];
    stream.read_exact(&mut header)?;
    let size = u32::from_be_bytes(header) as usize;
    if !(1..=CATALOG_LIMIT).contains(&size) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut data = vec![0; size];
    stream.read_exact(&mut data)?;
    String::from_utf8(data).map_err(|_| io::ErrorKind::InvalidData.into())
}

pub(super) struct Preview {
    stream: UnixStream,
    until: Instant,
}

fn expect(stream: &mut UnixStream, ack: u8) -> io::Result<()> {
    let mut reply = [0];
    stream.read_exact(&mut reply)?;
    if reply[0] != ack {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(())
}

pub(super) enum Kept {
    Saved(Editor),
    SessionOnly,
}

impl Preview {
    pub fn request(editor: &Editor) -> io::Result<Self> {
        let text = editor.checked_text()?;
        Self::begin(connect()?, &text)
    }

    fn begin(mut stream: UnixStream, text: &str) -> io::Result<Self> {
        stream.set_write_timeout(Some(WAIT))?;
        stream.set_read_timeout(Some(WAIT))?;
        stream.write_all(VERSION)?;
        stream.write_all(&(text.len() as u32).to_be_bytes())?;
        stream.write_all(text.as_bytes())?;
        expect(&mut stream, b'P')?;
        stream.set_nonblocking(true)?;
        Ok(Self {
            stream,
            until: Instant::now() + PREVIEW,
        })
    }

    pub fn expired(&self, now: Instant) -> bool {
        now >= self.until
    }

    /// The UI never waits on the compositor. EOF also covers hotplug, a seat switch or a lock.
    pub fn remaining(&mut self, now: Instant) -> Option<u64> {
        let left = self.until.checked_duration_since(now)?;
        if left.is_zero() {
            return None;
        }
        match self.stream.read(&mut [0]) {
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                Some(left.as_secs_f64().ceil() as u64)
            }
            _ => None,
        }
    }

    pub fn keep(mut self, mut editor: Editor) -> io::Result<Kept> {
        editor.check_original()?;
        if self.remaining(Instant::now()).is_none() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        self.stream.set_nonblocking(false)?;
        self.stream.write_all(b"K")?;
        // Never persist a rejected or expired trial.
        expect(&mut self.stream, b'K')?;
        Ok(if editor.save().is_ok() {
            Kept::Saved(editor)
        } else {
            Kept::SessionOnly
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, thread};

    #[test]
    fn a_legacy_session_can_still_send_a_snapshot_without_a_watch() {
        for legacy in [false, true] {
            let (client, mut server) = UnixStream::pair().unwrap();
            let (fallback, mut old) = UnixStream::pair().unwrap();
            let worker = thread::spawn(move || {
                let mut watch = [0; 8];
                server.read_exact(&mut watch).unwrap();
                assert_eq!(&watch, WATCH);
                if legacy {
                    drop(server);
                    let mut request = [0; 4];
                    old.read_exact(&mut request).unwrap();
                    assert_eq!(&request, QUERY);
                    server = old;
                }
                server.write_all(b"\0\0\0\x04DP-1").unwrap();
            });
            let mut sockets = [client, fallback].into_iter();
            let (snapshot, watch) = query(|| Ok(sockets.next().unwrap())).unwrap();
            assert_eq!(snapshot, "DP-1");
            assert_eq!(watch.is_some(), !legacy);
            assert_eq!(sockets.len(), usize::from(!legacy));
            worker.join().unwrap();
        }
    }

    #[test]
    fn short_and_oversized_catalogs_are_rejected() {
        for size in [0u32, 33, u32::MAX] {
            let (mut client, mut server) = UnixStream::pair().unwrap();
            let reply = thread::spawn(move || {
                let mut query = [0; 4];
                server.read_exact(&mut query).unwrap();
                assert_eq!(&query, b"NXQ1");
                server.write_all(&size.to_be_bytes()).unwrap();
            });
            assert!(read_catalog(&mut client, QUERY).is_err());
            reply.join().unwrap();
        }
    }

    #[test]
    fn losing_the_preview_connection_is_distinct_from_expiry() {
        let (client, mut server) = UnixStream::pair().unwrap();
        server.write_all(b"P").unwrap();
        let mut preview = Preview::begin(client, "row start").unwrap();
        let mut sent = [0; 17];
        server.read_exact(&mut sent).unwrap();
        drop(server);
        let now = preview.until - PREVIEW;
        assert!(preview.remaining(now).is_none());
        assert!(!preview.expired(now));
        assert!(preview.expired(preview.until));
    }

    #[test]
    fn closing_a_preview_sends_no_confirmation() {
        let (client, mut server) = UnixStream::pair().unwrap();
        let reply = thread::spawn(move || {
            let mut request = [0; 17];
            server.read_exact(&mut request).unwrap();
            assert_eq!(&request, b"NXS1\0\0\0\x09row start");
            server.write_all(b"P").unwrap();
            assert_eq!(server.read(&mut [0]).unwrap(), 0);
        });
        let mut trial = Preview::begin(client, "row start").unwrap();
        assert_eq!(
            trial.remaining(trial.until - PREVIEW),
            Some(PREVIEW.as_secs())
        );
        assert_eq!(trial.remaining(trial.until), None);
        drop(trial);
        reply.join().unwrap();
    }

    #[test]
    fn only_a_confirmed_live_layout_reaches_disk() {
        for ack in [false, true] {
            let dir =
                std::env::temp_dir().join(format!("nodalix-confirm-{}-{ack}", std::process::id()));
            fs::create_dir(&dir).unwrap();
            let path = dir.join("screens.conf");
            let mut editor = Editor::example_at(path.clone());
            editor.draft.vertical = true;
            let source = editor.checked_text().unwrap();
            let expected = source.clone();
            let (client, mut server) = UnixStream::pair().unwrap();
            let response = thread::spawn(move || {
                let mut header = [0; 8];
                server.read_exact(&mut header).unwrap();
                let mut buf = vec![0; expected.len()];
                server.read_exact(&mut buf).unwrap();
                assert_eq!(buf, expected.as_bytes());
                server.write_all(b"P").unwrap();
                let mut ask = [0];
                server.read_exact(&mut ask).unwrap();
                assert_eq!(&ask, b"K");
                if ack {
                    server.write_all(b"K").unwrap();
                }
            });
            let trial = Preview::begin(client, &source).unwrap();
            assert!(!path.exists());
            let finished = trial.keep(editor);
            response.join().unwrap();
            if ack {
                assert!(matches!(finished, Ok(Kept::Saved(_))));
                assert_eq!(fs::read_to_string(path).unwrap(), source);
            } else {
                assert!(finished.is_err());
                assert!(!path.exists());
            }
            fs::remove_dir_all(dir).unwrap();
        }
    }
}
