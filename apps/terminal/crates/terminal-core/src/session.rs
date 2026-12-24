// SPDX-License-Identifier: GPL-3.0-or-later
//! A running terminal: a program in a pseudoterminal and the screen it draws, on the terminal
//! emulation of Alacritty.

use std::collections::HashMap;
use std::fs::File;
use std::os::fd::AsRawFd;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, EventLoopSender, Msg};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Direction, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::search::{Match, RegexIter, RegexSearch};
use alacritty_terminal::term::{viewport_to_point, Config, Term};
use alacritty_terminal::tty;
use alacritty_terminal::vte::ansi::{CursorShape, CursorStyle, Processor, StdSyncHandler};

use crate::colors::Colors;
use crate::{links, shell};

/// How big the screen is, in cells, and a cell in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Size {
    pub columns: u16,
    pub lines: u16,
    pub cell_width: u16,
    pub cell_height: u16,
}

impl Default for Size {
    fn default() -> Self {
        Self {
            columns: 80,
            lines: 24,
            cell_width: 8,
            cell_height: 16,
        }
    }
}

impl Size {
    fn window(self) -> WindowSize {
        WindowSize {
            num_cols: self.columns,
            num_lines: self.lines,
            cell_width: self.cell_width,
            cell_height: self.cell_height,
        }
    }
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.screen_lines()
    }

    fn screen_lines(&self) -> usize {
        usize::from(self.lines.max(1))
    }

    fn columns(&self) -> usize {
        usize::from(self.columns.max(2))
    }
}

/// What the person chose that the emulation has to know.
#[derive(Debug, Clone, Copy)]
pub struct Options {
    /// Lines kept above the screen.
    pub scrollback: u32,
    pub cursor: CursorShape,
    pub blink: bool,
}

impl Options {
    fn config(self) -> Config {
        Config {
            scrolling_history: self.scrollback as usize,
            default_cursor_style: CursorStyle {
                shape: self.cursor,
                blinking: self.blink,
            },
            ..Config::default()
        }
    }
}

/// The program a session runs.
#[derive(Debug, Clone)]
pub struct Start {
    pub dir: PathBuf,
    pub argv: Vec<String>,
}

/// Something the window has to act on. Output only wakes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    /// The program named the window, or gave the name up.
    Title(Option<String>),
    /// The program asked to copy this to the clipboard (OSC 52).
    Copy(String),
    /// The program ended with this exit code; after a signal, 128 and its number.
    Ended(i32),
}

struct Shared {
    sender: OnceLock<EventLoopSender>,
    notices: mpsc::Sender<Notice>,
    wake: Box<dyn Fn() + Send + Sync>,
    colors: Mutex<Colors>,
    size: Mutex<Size>,
    status: Mutex<Option<i32>>,
}

/// What the emulation calls, from the thread that reads the program.
#[derive(Clone)]
pub struct Proxy(Arc<Shared>);

fn locked<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Proxy {
    fn write(&self, bytes: Vec<u8>) {
        if bytes.is_empty() {
            return;
        }
        if let Some(sender) = self.0.sender.get() {
            // The program is gone when this fails, and then there is nobody to tell.
            let _ = sender.send(Msg::Input(bytes.into()));
        }
    }

    fn notice(&self, notice: Notice) {
        let _ = self.0.notices.send(notice);
    }
}

impl EventListener for Proxy {
    fn send_event(&self, event: Event) {
        match event {
            // Answers to what the program asked go straight back: they must not wait for a frame.
            Event::PtyWrite(text) => return self.write(text.into_bytes()),
            Event::ColorRequest(index, format) => {
                let color = locked(&self.0.colors).get(index);
                return self.write(format(color).into_bytes());
            }
            Event::TextAreaSizeRequest(format) => {
                let size = locked(&self.0.size).window();
                return self.write(format(size).into_bytes());
            }
            Event::Title(title) => self.notice(Notice::Title(Some(title))),
            Event::ResetTitle => self.notice(Notice::Title(None)),
            Event::ClipboardStore(_, text) => self.notice(Notice::Copy(text)),
            Event::ChildExit(status) => {
                use std::os::unix::process::ExitStatusExt;
                let code = status
                    .code()
                    .or_else(|| status.signal().map(|s| 128 + s))
                    .unwrap_or(1);
                *locked(&self.0.status) = Some(code);
            }
            // Sent once everything the program wrote has been read.
            Event::Exit => {
                if let Some(code) = *locked(&self.0.status) {
                    self.notice(Notice::Ended(code));
                }
            }
            // A program is not allowed to read the clipboard.
            Event::ClipboardLoad(..) => return,
            Event::Wakeup | Event::MouseCursorDirty | Event::CursorBlinkingChange | Event::Bell => {
            }
        }
        (self.0.wake)();
    }
}

/// A search of the screen and what is above it, whatever the case of the letters.
pub struct Search {
    pub query: String,
    regex: Option<RegexSearch>,
    pub current: Option<Match>,
}

impl Search {
    pub fn new(query: &str) -> Self {
        let mut pattern = String::from("(?i)");
        for c in query.chars() {
            if "\\.+*?()|[]{}^$#&-~".contains(c) {
                pattern.push('\\');
            }
            pattern.push(c);
        }
        let regex = (!query.is_empty())
            .then(|| RegexSearch::new(&pattern).ok())
            .flatten();
        Self {
            query: query.to_string(),
            regex,
            current: None,
        }
    }
}

/// One terminal.
pub struct Session {
    pub term: Arc<FairMutex<Term<Proxy>>>,
    proxy: Proxy,
    notices: Receiver<Notice>,
    master: Option<File>,
    pid: Option<u32>,
    size: Size,
    ended: bool,
}

impl Session {
    /// Starts `start`. A program that cannot be started leaves the reason on the screen.
    pub fn spawn(
        start: &Start,
        options: Options,
        size: Size,
        colors: Colors,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let (sender, notices) = mpsc::channel();
        let proxy = Proxy(Arc::new(Shared {
            sender: OnceLock::new(),
            notices: sender,
            wake: Box::new(wake),
            colors: Mutex::new(colors),
            size: Mutex::new(size),
            status: Mutex::new(None),
        }));
        let term = Arc::new(FairMutex::new(Term::new(
            options.config(),
            &size,
            proxy.clone(),
        )));
        let mut session = Self {
            term,
            proxy,
            notices,
            master: None,
            pid: None,
            size,
            ended: false,
        };
        if let Err(error) = session.start(start) {
            session.note(&format!("{error}\r\n"));
            session.ended = true;
        }
        session
    }

    fn start(&mut self, start: &Start) -> std::io::Result<()> {
        let (program, args) = shell::command(&start.argv);
        let options = tty::Options {
            shell: Some(tty::Shell::new(program, args)),
            working_directory: Some(start.dir.clone()),
            drain_on_exit: true,
            env: HashMap::from(shell::ADDED_ENV.map(|(k, v)| (k.to_string(), v.to_string()))),
        };
        let pty = tty::new(&options, self.size.window(), 0)?;
        self.pid = Some(pty.child().id());
        self.master = pty.file().try_clone().ok();
        let reader = EventLoop::new(self.term.clone(), self.proxy.clone(), pty, true, false)?;
        let _ = self.proxy.0.sender.set(reader.channel());
        drop(reader.spawn());
        Ok(())
    }

    /// Writes `text` on the screen as if the program had.
    pub fn note(&self, text: &str) {
        let mut parser = Processor::<StdSyncHandler>::new();
        parser.advance(&mut *self.term.lock(), text.as_bytes());
    }

    pub fn notices(&mut self) -> Vec<Notice> {
        let all: Vec<Notice> = self.notices.try_iter().collect();
        self.ended |= all.iter().any(|n| matches!(n, Notice::Ended(_)));
        all
    }

    /// Sends what was typed or pasted.
    pub fn write(&self, bytes: Vec<u8>) {
        self.proxy.write(bytes);
    }

    /// Sends what was typed, showing the line it lands on.
    pub fn type_in(&self, bytes: Vec<u8>) {
        if bytes.is_empty() {
            return;
        }
        {
            let mut term = self.term.lock();
            term.scroll_display(Scroll::Bottom);
            term.selection = None;
        }
        self.write(bytes);
    }

    pub fn size(&self) -> Size {
        self.size
    }

    pub fn resize(&mut self, size: Size) {
        if size == self.size {
            return;
        }
        self.size = size;
        *locked(&self.proxy.0.size) = size;
        self.term.lock().resize(size);
        if let Some(sender) = self.proxy.0.sender.get() {
            let _ = sender.send(Msg::Resize(size.window()));
        }
    }

    pub fn configure(&self, options: Options) {
        self.term.lock().set_options(options.config());
    }

    pub fn set_colors(&self, colors: Colors) {
        *locked(&self.proxy.0.colors) = colors;
    }

    /// Whether something other than the program first started is in the foreground, which closing
    /// would end.
    pub fn is_busy(&self) -> bool {
        let (Some(pid), Some(master), false) = (self.pid, &self.master, self.ended) else {
            return false;
        };
        // SAFETY: the descriptor is open for as long as `master` lives.
        let foreground = unsafe { libc::tcgetpgrp(master.as_raw_fd()) };
        foreground > 0 && u32::try_from(foreground).is_ok_and(|f| f != pid)
    }

    /// The folder the shell is in.
    pub fn cwd(&self) -> Option<PathBuf> {
        if self.ended {
            return None;
        }
        std::fs::read_link(format!("/proc/{}/cwd", self.pid?)).ok()
    }

    // ----- the view ------------------------------------------------------------------------

    /// Moves the view by `lines`: up into the history when positive.
    pub fn scroll(&self, lines: i32) {
        self.term.lock().scroll_display(Scroll::Delta(lines));
    }

    /// Lines of history, and how many of them the view is scrolled up by.
    pub fn history(&self) -> (usize, usize) {
        let term = self.term.lock();
        (term.grid().history_size(), term.grid().display_offset())
    }

    fn point(term: &Term<Proxy>, column: usize, row: usize) -> Point {
        let row = row.min(term.screen_lines().saturating_sub(1));
        let column = column.min(term.columns().saturating_sub(1));
        viewport_to_point(
            term.grid().display_offset(),
            Point::new(row, Column(column)),
        )
    }

    /// Starts selecting at a cell of the view; `right` is its right half.
    pub fn select(&self, kind: SelectionType, column: usize, row: usize, right: bool) {
        let mut term = self.term.lock();
        let point = Self::point(&term, column, row);
        term.selection = Some(Selection::new(kind, point, side(right)));
    }

    /// Takes the selection to another cell of the view.
    pub fn select_to(&self, column: usize, row: usize, right: bool) {
        let mut term = self.term.lock();
        let point = Self::point(&term, column, row);
        if let Some(selection) = term.selection.as_mut() {
            selection.update(point, side(right));
        }
    }

    pub fn select_all(&self) {
        let mut term = self.term.lock();
        let start = Point::new(term.topmost_line(), Column(0));
        let end = Point::new(term.bottommost_line(), term.last_column());
        let mut selection = Selection::new(SelectionType::Simple, start, Side::Left);
        selection.update(end, Side::Right);
        term.selection = Some(selection);
    }

    pub fn clear_selection(&self) {
        self.term.lock().selection = None;
    }

    /// The selected text, without the blank lines a screen ends with.
    pub fn selection(&self) -> Option<String> {
        let text = self.term.lock().selection_to_string()?;
        let text = text.trim_end_matches('\n');
        (!text.is_empty()).then(|| text.to_string())
    }

    /// The web address at a cell of the view: a hyperlink the program wrote, or one in the text.
    pub fn link_at(&self, column: usize, row: usize) -> Option<String> {
        let term = self.term.lock();
        let point = Self::point(&term, column, row);
        if let Some(link) = term.grid()[point].hyperlink() {
            return Some(link.uri().to_string());
        }
        // The whole line, over the rows it was wrapped on.
        let start = term.line_search_left(point);
        let end = term.line_search_right(point);
        let mut text = Vec::new();
        let mut here = None;
        let mut line = start.line;
        while line <= end.line {
            for column in 0..term.columns() {
                let cell = &term.grid()[line][Column(column)];
                let at = Point::new(line, Column(column));
                if at == point {
                    here = Some(text.len());
                }
                if !cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                    text.push(cell.c);
                }
            }
            line += 1;
        }
        links::find(&text)
            .into_iter()
            .find(|range| here.is_some_and(|here| range.contains(&here)))
            .map(|range| text[range].iter().collect())
    }

    // ----- search --------------------------------------------------------------------------

    /// Goes to the match after the current one, down or up, coming round at the ends.
    pub fn find(&self, search: &mut Search, down: bool) {
        let mut term = self.term.lock();
        let Some(regex) = search.regex.as_mut() else {
            search.current = None;
            term.selection = None;
            return;
        };
        let direction = if down {
            Direction::Right
        } else {
            Direction::Left
        };
        let origin = match &search.current {
            Some(found) if down => {
                found
                    .end()
                    .add(&*term, alacritty_terminal::index::Boundary::None, 1)
            }
            Some(found) => found
                .start()
                .sub(&*term, alacritty_terminal::index::Boundary::None, 1),
            None if down => Point::new(Line(-(term.grid().display_offset() as i32)), Column(0)),
            None => Point::new(term.bottommost_line(), term.last_column()),
        };
        let side = if down { Side::Left } else { Side::Right };
        search.current = term.search_next(regex, origin, direction, side, None);
        if let Some(found) = &search.current {
            term.scroll_to_point(*found.start());
        }
    }

    /// The matches on the rows in view.
    pub fn matches(term: &Term<Proxy>, search: &mut Search) -> Vec<Match> {
        let Some(regex) = search.regex.as_mut() else {
            return Vec::new();
        };
        let offset = term.grid().display_offset() as i32;
        let top = term.line_search_left(Point::new(Line(-offset), Column(0)));
        let bottom = Line(term.screen_lines() as i32 - 1 - offset);
        let end = term.line_search_right(Point::new(bottom, term.last_column()));
        RegexIter::new(top, end, Direction::Right, term, regex)
            .take(500)
            .collect()
    }
}

fn side(right: bool) -> Side {
    if right {
        Side::Right
    } else {
        Side::Left
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(sender) = self.proxy.0.sender.get() {
            let _ = sender.send(Msg::Shutdown);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;
    use crate::colors::Colors;

    const OPTIONS: Options = Options {
        scrollback: 100,
        cursor: CursorShape::Block,
        blink: false,
    };

    fn run(script: &str) -> Session {
        Session::spawn(
            &Start {
                dir: PathBuf::from("/"),
                argv: vec!["/bin/sh".into(), "-c".into(), script.into()],
            },
            OPTIONS,
            Size::default(),
            Colors::default(),
            || {},
        )
    }

    fn screen(session: &Session) -> String {
        let term = session.term.lock();
        let mut out = String::new();
        let offset = term.grid().display_offset() as i32;
        for row in 0..term.screen_lines() as i32 {
            let line = &term.grid()[Line(row - offset)];
            for column in 0..term.columns() {
                out.push(line[Column(column)].c);
            }
            out.push('\n');
        }
        out
    }

    /// Waits for the notices until `done` is happy, or gives up.
    fn until(
        session: &mut Session,
        mut done: impl FnMut(&Session, &[Notice]) -> bool,
    ) -> Vec<Notice> {
        let start = Instant::now();
        let mut seen = Vec::new();
        while !done(session, &seen) {
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "nothing: {seen:?}\n{}",
                screen(session)
            );
            std::thread::sleep(Duration::from_millis(10));
            seen.extend(session.notices());
        }
        seen
    }

    fn ended(notices: &[Notice]) -> bool {
        notices.iter().any(|n| matches!(n, Notice::Ended(_)))
    }

    #[test]
    fn a_program_writes_on_the_screen_and_ends_with_its_code() {
        let mut session =
            run(r"printf 'hello %s\n' $TERM $TERM_PROGRAM; printf '\033]0;named\007'; exit 3");
        let notices = until(&mut session, |_, n| ended(n));
        assert!(notices.contains(&Notice::Title(Some("named".into()))));
        assert!(notices.contains(&Notice::Ended(3)));
        assert!(screen(&session).contains("hello xterm-256color"));
        assert!(screen(&session).contains("hello nodalix-terminal"));
        assert!(!session.is_busy());
    }

    #[test]
    fn what_is_typed_reaches_the_program_and_it_runs_in_the_folder() {
        let mut session =
            run(r#"pwd; read name; echo "got $name"; echo ${ALACRITTY_WINDOW_ID:-clean}"#);
        until(&mut session, |s, _| screen(s).starts_with("/ "));
        assert_eq!(session.cwd(), Some(PathBuf::from("/")));
        session.type_in(b"Ana\r".to_vec());
        until(&mut session, |_, n| ended(n));
        assert!(screen(&session).contains("got Ana"));
        assert!(screen(&session).contains("clean"));
    }

    #[test]
    fn a_command_in_the_foreground_makes_it_busy() {
        // With job control a shell gives its commands their own foreground group.
        let mut session = Session::spawn(
            &Start {
                dir: PathBuf::from("/"),
                argv: vec![
                    "/bin/bash".into(),
                    "--norc".into(),
                    "--noprofile".into(),
                    "-i".into(),
                ],
            },
            OPTIONS,
            Size::default(),
            Colors::default(),
            || {},
        );
        until(&mut session, |s, _| {
            screen(s).contains('$') || screen(s).contains('#')
        });
        assert!(!session.is_busy());
        session.type_in(b"sleep 30\r".to_vec());
        until(&mut session, |s, _| s.is_busy());
    }

    #[test]
    fn selecting_searching_and_links() {
        let mut session = run(
            r"seq 1 60; echo 'see https://example.org/a_(b). Done'; printf '\033]8;;https://nodalia.org\007here\033]8;;\007\n'",
        );
        until(&mut session, |_, n| ended(n));
        let rows: Vec<String> = screen(&session).lines().map(String::from).collect();
        let row = rows
            .iter()
            .position(|r| r.starts_with("see "))
            .expect("the line");
        assert_eq!(
            session.link_at(6, row).as_deref(),
            Some("https://example.org/a_(b")
        );
        assert_eq!(session.link_at(0, row), None);
        assert_eq!(
            session.link_at(1, row + 1).as_deref(),
            Some("https://nodalia.org")
        );
        session.select(SelectionType::Semantic, 0, row, false);
        assert_eq!(session.selection().as_deref(), Some("see"));
        session.select(SelectionType::Lines, 0, row, false);
        assert_eq!(
            session.selection().as_deref(),
            Some("see https://example.org/a_(b). Done")
        );

        // Line 7 is in the history: the view goes up to it.
        let mut search = Search::new("7");
        session.find(&mut search, false);
        assert!(search.current.is_some());
        let mut search = Search::new("DONE");
        session.find(&mut search, false);
        let found = search.current.clone().expect("whatever the case");
        session.find(&mut search, false);
        assert_eq!(search.current, Some(found), "it comes round");
        let mut none = Search::new("(nothing");
        session.find(&mut none, true);
        assert_eq!(none.current, None);

        session.select_all();
        let all = session.selection().expect("text");
        assert!(all.starts_with("1\n2\n") && all.ends_with("here"), "{all}");
        assert!(session.history().0 > 0);
        session.scroll(1000);
        assert!(screen(&session).starts_with("1 "));
    }

    #[test]
    fn a_program_that_is_not_there_says_so() {
        let mut session = run_argv(&["/no/such/program"]);
        let notices = until(&mut session, |_, n| ended(n));
        assert!(notices.contains(&Notice::Ended(127)));
        assert!(screen(&session).contains("/no/such/program"));
    }

    fn run_argv(argv: &[&str]) -> Session {
        Session::spawn(
            &Start {
                dir: PathBuf::from("/"),
                argv: argv.iter().map(|a| a.to_string()).collect(),
            },
            OPTIONS,
            Size::default(),
            Colors::default(),
            || {},
        )
    }
}
