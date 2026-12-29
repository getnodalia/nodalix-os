// SPDX-License-Identifier: GPL-3.0-or-later
//! One bounded, non-blocking exchange per trial. The socket itself owns
//! the right to confirm. A later connection cannot confirm an older trial.
use super::{Profile, Timing, profile};
use std::{
    ffi::OsStr,
    fs,
    io::{self, Read, Write},
    os::unix::{
        fs::{FileTypeExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::PathBuf,
    time::{Duration, Instant},
};

pub struct Socket(PathBuf);
impl Drop for Socket {
    fn drop(&mut self) {
        if self
            .0
            .symlink_metadata()
            .is_ok_and(|m| m.file_type().is_socket())
        {
            let _ = fs::remove_file(&self.0);
        }
    }
}

/// The Wayland listener already holds the exclusive lock for this display.
pub fn listen(display: &OsStr) -> io::Result<(UnixListener, Socket)> {
    bind(profile::endpoint(display)?)
}

fn bind(path: PathBuf) -> io::Result<(UnixListener, Socket)> {
    if let Ok(meta) = path.symlink_metadata() {
        if !meta.file_type().is_socket() {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        fs::remove_file(&path)?;
    }
    let socket = UnixListener::bind(&path)?;
    let cleanup = Socket(path);
    fs::set_permissions(&cleanup.0, fs::Permissions::from_mode(0o600))?;
    socket.set_nonblocking(true)?;
    Ok((socket, cleanup))
}

/// The saved connection order matters even without an explicit profile.
pub struct Previous {
    pub profile: Profile,
    pub order: Vec<String>,
    pub actual: std::collections::BTreeMap<String, Timing>,
}

pub struct Trial {
    stream: UnixStream,
    input: Vec<u8>,
    deadline: Instant,
    pub previous: Option<Previous>,
    settling: bool,
}

pub enum Step {
    Wait,
    Query,
    Watch,
    Apply(Profile),
    Verify,
    Keep,
    Stop,
}

/// Bounded, one-shot subscriptions. There is no timer while the desktop is
/// idle. A rescan closes the streams after the complete layout is installed.
#[derive(Default)]
pub struct Watchers(Vec<UnixStream>);

impl Watchers {
    pub fn subscribe(&mut self, trial: &mut Trial, text: &str) -> io::Result<()> {
        self.0.retain_mut(
            |s| matches!(s.read(&mut [0]), Err(e) if e.kind() == io::ErrorKind::WouldBlock),
        );
        if self.0.len() >= 16 {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        let stream = trial.stream.try_clone()?;
        trial.catalog(if text.is_empty() { "\n" } else { text })?;
        self.0.push(stream);
        Ok(())
    }

    pub fn changed(&mut self) {
        self.0.clear();
    }
}

impl Trial {
    pub fn new(stream: UnixStream, now: Instant) -> io::Result<Self> {
        stream.set_nonblocking(true)?;
        Ok(Self {
            stream,
            input: Vec::new(),
            deadline: now + Duration::from_secs(2),
            previous: None,
            settling: false,
        })
    }

    pub fn step(&mut self, now: Instant) -> Step {
        if now >= self.deadline {
            return Step::Stop;
        }
        let mut buf = [0u8; 4096];
        loop {
            let count = match self.stream.read(&mut buf) {
                Ok(0) => return Step::Stop,
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    return if self.settling {
                        Step::Verify
                    } else {
                        Step::Wait
                    };
                }
                Err(_) => return Step::Stop,
            };
            if self.settling {
                return Step::Stop;
            }
            if self.previous.is_some() {
                return if &buf[..count] == b"K" && self.stream.write_all(b"K").is_ok() {
                    Step::Keep
                } else {
                    Step::Stop
                };
            }
            self.input.extend_from_slice(&buf[..count]);
            if self.input.as_slice() == profile::QUERY {
                return Step::Query;
            }
            if self.input.len() < 8 {
                continue;
            }
            if self.input.as_slice() == profile::WATCH {
                return Step::Watch;
            }
            if !self.input.starts_with(profile::VERSION) {
                return Step::Stop;
            }
            let n = u32::from_be_bytes(self.input[4..8].try_into().unwrap()) as usize;
            if n == 0 || n > profile::LIMIT as usize || self.input.len() > n + 8 {
                return Step::Stop;
            }
            if self.input.len() == n + 8 {
                return std::str::from_utf8(&self.input[8..])
                    .ok()
                    .and_then(Profile::parse)
                    .map_or(Step::Stop, Step::Apply);
            }
        }
    }

    pub fn catalog(&mut self, text: &str) -> io::Result<()> {
        if text.is_empty() || text.len() > profile::CATALOG_LIMIT {
            return Err(io::ErrorKind::InvalidData.into());
        }
        self.stream.write_all(&(text.len() as u32).to_be_bytes())?;
        self.stream.write_all(text.as_bytes())
    }

    /// The client cannot confirm until every changed output has shown a frame.
    pub fn stage(&mut self, previous: Previous, now: Instant) {
        self.previous = Some(previous);
        self.settling = true;
        self.deadline = now + Duration::from_secs(3);
    }

    pub fn started(&mut self, now: Instant) -> io::Result<()> {
        self.settling = false;
        self.input = Vec::new();
        self.deadline = now + profile::PREVIEW;
        self.stream.write_all(b"P")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(target_os = "linux")]
    #[test]
    fn native_listener_accepts_a_private_connection_and_leaves_existing_files_alone() {
        let dir = std::env::temp_dir().join(format!("nodalix-listener-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
        let path = dir.join("wayland-7.screens");
        fs::write(&path, "keep").unwrap();
        assert!(bind(path.clone()).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "keep");
        fs::remove_file(&path).unwrap();
        let (listener, cleanup) = bind(path.clone()).unwrap();
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        let mut client = UnixStream::connect(&path).unwrap();
        let (stream, _) = listener.accept().unwrap();
        let now = Instant::now();
        let mut trial = Trial::new(stream, now).unwrap();
        client.write_all(b"NXS1\0\0\0\x09row start").unwrap();
        assert!(matches!(trial.step(now), Step::Apply(_)));
        drop(cleanup);
        assert!(!path.exists());
        fs::remove_dir(&dir).unwrap();
    }

    fn pair() -> (UnixStream, Trial, Instant) {
        let now = Instant::now();
        let (client, server) = UnixStream::pair().unwrap();
        let trial = Trial::new(server, now).unwrap();
        (client, trial, now)
    }
    fn previous() -> Previous {
        Previous {
            profile: Profile::default(),
            order: vec!["eDP-1".into(), "DP-1".into()],
            actual: Default::default(),
        }
    }

    #[test]
    fn watches_are_idle_until_rescan_and_do_not_own_the_trial() {
        let mut watchers = Watchers::default();
        let (mut client, mut request, now) = pair();
        client.write_all(&profile::WATCH[..4]).unwrap();
        assert!(matches!(request.step(now), Step::Wait));
        client.write_all(&profile::WATCH[4..]).unwrap();
        assert!(matches!(request.step(now), Step::Watch));
        watchers.subscribe(&mut request, "").unwrap();
        assert!(request.previous.is_none());
        drop(request);
        let mut buf = [0; 5];
        client.read_exact(&mut buf).unwrap();
        assert_eq!(&buf, b"\0\0\0\x01\n");
        client.set_nonblocking(true).unwrap();
        assert_eq!(
            client.read(&mut buf).unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        watchers.changed();
        assert_eq!(client.read(&mut buf).unwrap(), 0);
    }

    #[test]
    fn abandoned_watches_are_reclaimed_and_the_limit_never_evicts_a_client() {
        let mut watchers = Watchers::default();
        let mut clients = Vec::new();
        for _ in 0..16 {
            let (mut client, mut trial, _) = pair();
            watchers.subscribe(&mut trial, "x").unwrap();
            client.read_exact(&mut [0; 5]).unwrap();
            clients.push(client);
        }
        let (_next, mut trial, _) = pair();
        assert!(watchers.subscribe(&mut trial, "x").is_err());
        clients.pop();
        watchers.subscribe(&mut trial, "x").unwrap();
        assert_eq!(watchers.0.len(), 16);
        watchers.changed();
        for mut client in clients {
            assert_eq!(client.read(&mut [0]).unwrap(), 0);
        }
    }

    #[test]
    fn query_is_read_only_and_returns_a_length_delimited_catalog() {
        let (mut client, mut trial, now) = pair();
        client.write_all(b"NX").unwrap();
        assert!(matches!(trial.step(now), Step::Wait));
        client.write_all(b"Q1").unwrap();
        assert!(matches!(trial.step(now), Step::Query));
        let reply = "DP-1 800x600@60000 800x600@60000 800x600@60000:1\n";
        trial.catalog(reply).unwrap();
        let mut data = vec![0; 4 + reply.len()];
        client.read_exact(&mut data).unwrap();
        assert_eq!(&data[..4], &(reply.len() as u32).to_be_bytes());
        assert_eq!(&data[4..], reply.as_bytes());
        assert!(trial.previous.is_none());
    }

    #[test]
    fn a_missing_frame_or_early_confirmation_cannot_keep_a_mode() {
        let (mut client, mut trial, now) = pair();
        trial.stage(previous(), now);
        client.write_all(b"K").unwrap();
        assert!(matches!(trial.step(now), Step::Stop));
        let (_client, mut trial, now) = pair();
        trial.stage(previous(), now);
        assert!(matches!(trial.step(now), Step::Verify));
        assert!(matches!(
            trial.step(now + Duration::from_secs(3)),
            Step::Stop
        ));
        assert!(trial.previous.is_some());
    }

    fn begin() -> (UnixStream, Trial, Instant) {
        let (mut client, mut trial, now) = pair();
        let text = b"column center\nDP-1 1.5\neDP-1 auto";
        client.write_all(b"NX").unwrap();
        assert!(matches!(trial.step(now), Step::Wait));
        client.write_all(b"S1").unwrap();
        client
            .write_all(&(text.len() as u32).to_be_bytes())
            .unwrap();
        client.write_all(&text[..7]).unwrap();
        assert!(matches!(trial.step(now), Step::Wait));
        client.write_all(&text[7..]).unwrap();
        let Step::Apply(p) = trial.step(now) else {
            panic!("no preview")
        };
        assert!(p.vertical);
        assert_eq!(p.scale("DP-1"), Some(1.5));
        trial.stage(previous(), now);
        assert!(matches!(trial.step(now), Step::Verify));
        trial.started(now).unwrap();
        let mut reply = [0];
        client.read_exact(&mut reply).unwrap();
        assert_eq!(&reply, b"P");
        assert!(matches!(trial.step(now), Step::Wait));
        (client, trial, now)
    }

    #[test]
    fn only_a_live_trial_accepts_confirmation() {
        let (mut client, mut trial, now) = begin();
        client.write_all(b"K").unwrap();
        assert!(matches!(
            trial.step(now + profile::PREVIEW - Duration::from_millis(1)),
            Step::Keep
        ));
        let mut ack = [0];
        client.read_exact(&mut ack).unwrap();
        assert_eq!(&ack, b"K");
        let (mut late, mut trial, now) = begin();
        late.write_all(b"K").unwrap();
        assert!(matches!(trial.step(now + profile::PREVIEW), Step::Stop));
        let old = trial.previous.unwrap();
        assert_eq!(old.order[0], "eDP-1");
        assert_eq!(old.profile, Profile::default());
    }

    #[test]
    fn closing_settings_or_sending_an_invalid_answer_restores_the_session() {
        let (client, mut trial, now) = begin();
        drop(client);
        assert!(matches!(trial.step(now), Step::Stop));
        assert!(trial.previous.is_some());
        let (mut client, mut trial, now) = begin();
        client.write_all(b"no").unwrap();
        assert!(matches!(trial.step(now), Step::Stop));
        assert!(trial.previous.is_some());
    }

    #[test]
    fn bounded_header_rejects_bad_profiles_and_expires_even_without_traffic() {
        let (_client, mut trial, now) = pair();
        assert!(matches!(
            trial.step(now + Duration::from_secs(2)),
            Step::Stop
        ));
        for data in [
            b"PASS0000".as_slice(),
            b"NXS1\xff\xff\xff\xff",
            b"NXS1\0\0\0\0",
            b"NXS1\0\0\0\x01\xff",
            b"NXS1\0\0\0\x03bad",
            b"NXS1\0\0\0\x09row startK",
        ] {
            let (mut client, mut trial, now) = pair();
            client.write_all(data).unwrap();
            assert!(matches!(trial.step(now), Step::Stop));
            assert!(trial.previous.is_none());
        }
    }
}
