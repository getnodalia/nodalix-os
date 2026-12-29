// SPDX-License-Identifier: GPL-3.0-or-later
//! X11 programs, through `xwayland-satellite`: it runs Xwayland and hands their windows to the
//! engine as ordinary ones. It is only started when the first X11 program asks for the display,
//! so it costs nothing until then.

use std::{
    fs,
    io::{self, Write},
    os::{
        fd::{AsFd, AsRawFd},
        linux::net::SocketAddrExt,
        unix::{
            fs::{DirBuilderExt, MetadataExt},
            net::{SocketAddr, UnixListener},
            process::CommandExt,
        },
    },
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

use smithay::reexports::{
    calloop::{
        Interest, LoopHandle, Mode, PostAction, RegistrationToken, channel, generic::Generic,
    },
    rustix::io::{FdFlags, fcntl_setfd},
};

use crate::State;

const PROGRAM: &str = "xwayland-satellite";
/// Ending this many times in a row right after starting is not bad luck.
const TRIES: u32 = 3;
const SETTLED: Duration = Duration::from_secs(30);

/// An X11 display number kept for this engine, with its sockets.
struct Display {
    number: u32,
    sockets: [UnixListener; 2],
    files: [PathBuf; 2],
}

// A shared X11 directory belongs to the system. Never chmod a path in /tmp:
// use the system directory as provided, or create a private one under a
// private root (for nested tests). The Wayland session can run without X11.
fn socket_directory(root: &Path) -> io::Result<PathBuf> {
    let sockets = root.join(".X11-unix");
    let parent = fs::metadata(root)?;
    if parent.mode() & 0o022 == 0
        && let Err(error) = fs::DirBuilder::new().mode(0o700).create(&sockets)
        && error.kind() != io::ErrorKind::AlreadyExists
    {
        return Err(error);
    }
    let dir = fs::symlink_metadata(&sockets)?;
    let writable_by_others = dir.mode() & 0o022 != 0;
    if !dir.is_dir()
        || dir.uid() != parent.uid()
        || (writable_by_others && dir.mode() & 0o1000 == 0)
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "untrusted X11 socket directory",
        ));
    }
    Ok(sockets)
}

impl Display {
    /// The first number nobody holds, under `root` (`/tmp`, except in tests).
    fn claim(root: &Path) -> io::Result<Display> {
        let sockets = socket_directory(root)?;
        for number in 0..64 {
            let lock = root.join(format!(".X{number}-lock"));
            let Ok(mut file) = fs::File::create_new(&lock) else {
                continue;
            };
            writeln!(file, "{:>10}", std::process::id())?;
            let path = sockets.join(format!("X{number}"));
            let bound = UnixListener::bind(&path).and_then(|on_disk| {
                let name = SocketAddr::from_abstract_name(path.as_os_str().as_encoded_bytes())?;
                Ok([on_disk, UnixListener::bind_addr(&name)?])
            });
            match bound {
                Ok(sockets) => {
                    return Ok(Display {
                        number,
                        sockets,
                        files: [lock, path],
                    });
                }
                // Someone else's leftovers: try the next number.
                Err(_) => fs::remove_file(&lock)?,
            }
        }
        Err(io::Error::other("no free X11 display"))
    }
}

impl Drop for Display {
    fn drop(&mut self) {
        for file in &self.files {
            if let Err(error) = fs::remove_file(file) {
                tracing::debug!(?file, %error, "left behind");
            }
        }
    }
}

pub struct X11 {
    program: String,
    display: Display,
    handle: LoopHandle<'static, State>,
    watching: Vec<RegistrationToken>,
    ended: channel::Sender<()>,
    started: Instant,
    failures: u32,
}

impl X11 {
    /// What programs are given as `DISPLAY`.
    pub fn name(&self) -> String {
        format!(":{}", self.display.number)
    }

    /// Waits for the first X11 program to knock.
    fn watch(&mut self) {
        for socket in &self.display.sockets {
            let source = socket.try_clone().map(|socket| {
                self.handle.insert_source(
                    Generic::new(socket, Interest::READ, Mode::Level),
                    |_, _, state: &mut State| {
                        if let Some(x11) = &mut state.x11 {
                            x11.start(&state.socket_name);
                        }
                        Ok(PostAction::Continue)
                    },
                )
            });
            match source {
                Ok(Ok(token)) => self.watching.push(token),
                Ok(Err(error)) => tracing::warn!(%error, "could not wait for X11 programs"),
                Err(error) => tracing::warn!(%error, "could not wait for X11 programs"),
            }
        }
    }

    fn start(&mut self, wayland: &std::ffi::OsStr) {
        if self.watching.is_empty() {
            return;
        }
        for token in self.watching.drain(..) {
            self.handle.remove(token);
        }
        let mut command = Command::new(&self.program);
        command
            .arg(self.name())
            .env("WAYLAND_DISPLAY", wayland)
            .env_remove("DISPLAY");
        let mut passed = Vec::new();
        for socket in &self.display.sockets {
            command.args(["-listenfd", &socket.as_fd().as_raw_fd().to_string()]);
            match socket.try_clone() {
                Ok(socket) => passed.push(socket),
                Err(error) => tracing::warn!(%error, "could not hand over a socket"),
            }
        }
        let keep: Vec<_> = self.display.sockets.iter().map(|s| s.as_raw_fd()).collect();
        // SAFETY: between fork and exec this only changes a flag of descriptors that the
        // engine holds open, which is safe to do there.
        unsafe {
            command.pre_exec(move || {
                for &fd in &keep {
                    let fd = std::os::fd::BorrowedFd::borrow_raw(fd);
                    fcntl_setfd(fd, FdFlags::empty())?;
                }
                Ok(())
            });
        }
        self.started = Instant::now();
        match command.spawn() {
            Ok(mut child) => {
                tracing::info!(display = self.name(), "starting X11 support");
                let ended = self.ended.clone();
                std::thread::spawn(move || {
                    let status = child.wait();
                    tracing::warn!(?status, "X11 support ended");
                    // Nobody left to tell when the engine is closing.
                    let _ = ended.send(());
                });
            }
            Err(error) => tracing::warn!(%error, "could not start X11 support"),
        }
    }

    /// It ended: wait for the next program, unless it cannot stay up.
    fn ended(&mut self) {
        self.failures = if self.started.elapsed() < SETTLED {
            self.failures + 1
        } else {
            0
        };
        if self.failures < TRIES {
            self.watch();
        } else {
            tracing::error!("X11 support keeps failing; it stays off");
        }
    }
}

fn installed(program: &str) -> bool {
    program.contains('/') && Path::new(program).is_file()
        || std::env::var_os("PATH")
            .is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(program).is_file()))
}

/// Keeps a display for X11 programs, if there is what it takes to serve them.
pub fn init(state: &mut State, handle: &LoopHandle<'static, State>) {
    let program = std::env::var("NODALIX_XWAYLAND").unwrap_or_else(|_| PROGRAM.into());
    if !installed(&program) {
        tracing::info!("X11 programs will not open: install xwayland-satellite");
        return;
    }
    let display = match Display::claim(Path::new("/tmp")) {
        Ok(display) => display,
        Err(error) => {
            tracing::warn!(%error, "no X11 display for this session");
            return;
        }
    };
    let (ended, receive) = channel::channel();
    let added = handle.insert_source(receive, |event, (), state: &mut State| {
        if let (channel::Event::Msg(()), Some(x11)) = (event, &mut state.x11) {
            x11.ended();
        }
    });
    if let Err(error) = added {
        tracing::warn!(%error, "no X11 support for this session");
        return;
    }
    let mut x11 = X11 {
        program,
        display,
        handle: handle.clone(),
        watching: Vec::new(),
        ended,
        started: Instant::now(),
        failures: 0,
    };
    x11.watch();
    state.x11 = Some(x11);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn socket_directory_is_private_and_never_follows_a_link() {
        let root = std::env::temp_dir().join(format!("nodalix-x11-dir-{}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
        let sockets = socket_directory(&root).unwrap();
        assert_eq!(fs::metadata(&sockets).unwrap().mode() & 0o077, 0);
        assert_eq!(socket_directory(&root).unwrap(), sockets);
        fs::remove_dir(&sockets).unwrap();
        std::os::unix::fs::symlink(&root, &sockets).unwrap();
        assert_eq!(
            socket_directory(&root).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        fs::remove_file(sockets).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn takes_a_free_number_and_gives_it_back() {
        let root = std::env::temp_dir().join(format!("nodalix-x11-{}", std::process::id()));
        fs::create_dir_all(&root).expect("a folder");
        let first = Display::claim(&root).expect("a display");
        let second = Display::claim(&root).expect("another");
        assert_eq!((first.number, second.number), (0, 1));
        assert!(root.join(".X0-lock").exists());
        drop(first);
        assert!(!root.join(".X0-lock").exists());
        assert_eq!(Display::claim(&root).expect("the first again").number, 0);
        drop(second);
        fs::remove_dir_all(&root).expect("removed");
    }
}
