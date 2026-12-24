use std::path::Path;
use std::sync::mpsc;

use alacritty_terminal::event::{Event, EventListener};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Config, Term};
use alacritty_terminal::vte::ansi::{CursorShape, CursorStyle, Processor, StdSyncHandler};

use crate::charset::{Charset, InputEncoder, OutputDecoder};
use crate::detect::Detector;
use crate::guard::OscGuard;
use crate::keyboard::{KeyboardMode, KeyboardTracker};
use crate::log::{LogMode, SessionLog};
use crate::palette::Palette;

/// Something the terminal needs the host application to act on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalEvent {
    /// Bytes to send back to the remote side (device attribute replies, cursor reports, ...).
    Reply(Vec<u8>),
    /// Window title set by the remote side; `None` resets to the default title.
    Title(Option<String>),
    Bell,
    /// Remote side asked to put text on the clipboard (OSC 52).
    ClipboardStore(String),
    /// Writing the session log failed; logging has stopped.
    LogFailed(String),
}

#[derive(Clone)]
pub struct Listener(mpsc::Sender<Event>);

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        let _ = self.0.send(event);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Size {
    cols: usize,
    rows: usize,
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.rows
    }

    fn screen_lines(&self) -> usize {
        self.rows
    }

    fn columns(&self) -> usize {
        self.cols
    }
}

/// What reached the screen while the charset was still being detected.
enum Segment {
    Remote(Vec<u8>),
    Local(String),
}

/// Most bytes kept for redrawing after detection; beyond this only new output is fixed.
const REPLAY_LIMIT: usize = 512 * 1024;
/// History lines carried over (as plain text) when a tab that already has content starts
/// detecting, e.g. a connection made from the local prompt.
const REPLAY_HISTORY_LINES: usize = 1000;

/// Charset detection in progress ([`Charset::Auto`]).
struct AutoDetect {
    detector: Detector,
    /// The screen before detection started, as plain text.
    prefix: String,
    /// Output since then, to redraw with the detected charset; `None` once too large.
    segments: Option<Vec<Segment>>,
    recorded: usize,
}

impl AutoDetect {
    fn record(&mut self, segment: Segment, len: usize) {
        self.recorded += len;
        if self.recorded > REPLAY_LIMIT {
            self.segments = None;
        } else if let Some(segments) = &mut self.segments {
            segments.push(segment);
        }
    }
}

/// The cursor shape while no program has asked for one: DECSCUSR has no hollow block, so this
/// is never a program's choice (see [`Terminal::requested_cursor`]).
const UNREQUESTED: CursorShape = CursorShape::HollowBlock;

/// The emulator's options: `scrollback` lines of history, and a cursor that blinks until a
/// program asks for another one (alacritty's own default is steady).
fn term_config(scrollback: usize) -> Config {
    let default_cursor_style = CursorStyle { shape: UNREQUESTED, blinking: true };
    Config { scrolling_history: scrollback, default_cursor_style, ..Config::default() }
}

/// Gives the cursor back to the user's settings (`CSI 0 SP q`): its shape, and blinking, the
/// default of [`term_config`].
const OWN_CURSOR: &[u8] = b"\x1b[0 q";

/// Feeds `utf8` to the emulator, and gives the cursor back after each of `alt_screen_exits`:
/// the `cnorm` vi sends on the way in stops the blinking, and nothing it sends on the way out
/// starts it again (#337); a shape a full-screen program asked for ends with it too (#339). It goes in right there, between two sequences, not after `utf8`,
/// which may end inside a sequence or go on with a prompt that asks for a steady cursor.
fn advance_screen(parser: &mut Processor<StdSyncHandler>, term: &mut Term<Listener>, utf8: &[u8], alt_screen_exits: &[usize]) {
    let mut done = 0;
    for &exit in alt_screen_exits {
        parser.advance(term, &utf8[done..exit]);
        parser.advance(term, OWN_CURSOR);
        done = exit;
    }
    parser.advance(term, &utf8[done..]);
}

/// One emulated terminal screen plus its wire-charset conversion.
pub struct Terminal {
    term: Term<Listener>,
    parser: Processor<StdSyncHandler>,
    /// Holds back OSC strings until complete and drops oversized ones (see `guard`).
    guard: OscGuard,
    /// Tracks Kitty keyboard protocol and xterm `modifyOtherKeys` state alongside `term`.
    keyboard: KeyboardTracker,
    decoder: OutputDecoder,
    encoder: InputEncoder,
    events: mpsc::Receiver<Event>,
    /// A sender for a new `Term` when the screen is rebuilt.
    listener: Listener,
    scrollback: usize,
    palette: Palette,
    size: Size,
    log: Option<SessionLog>,
    /// Events raised outside the VT parser (log errors).
    pending: Vec<TerminalEvent>,
    auto: Option<AutoDetect>,
    /// The charset [`Charset::Auto`] settled on.
    detected: Option<Charset>,
    /// Keeps checking the output after detection settles, to follow a host that changes
    /// its encoding (`None` unless [`Charset::Auto`] has settled).
    watch: Option<Detector>,
}

impl Terminal {
    pub fn new(cols: usize, rows: usize, charset: Charset, scrollback: usize) -> Self {
        let (tx, rx) = mpsc::channel();
        let size = Size { cols: cols.max(2), rows: rows.max(1) };
        let listener = Listener(tx);
        let mut terminal = Self {
            term: Term::new(term_config(scrollback), &size, listener.clone()),
            parser: Processor::new(),
            guard: OscGuard::default(),
            keyboard: KeyboardTracker::default(),
            decoder: OutputDecoder::new(charset),
            encoder: InputEncoder::new(charset),
            events: rx,
            listener,
            scrollback,
            palette: Palette::default(),
            size,
            log: None,
            pending: Vec::new(),
            auto: None,
            detected: None,
            watch: None,
        };
        terminal.set_charset(charset);
        terminal
    }

    /// Feeds raw bytes received from the remote side.
    pub fn feed(&mut self, bytes: &[u8]) {
        let detected = match &mut self.auto {
            Some(auto) => {
                auto.record(Segment::Remote(bytes.to_vec()), bytes.len());
                auto.detector.push(bytes)
            }
            None => {
                if let Some(charset) = self.watch.as_mut().and_then(|w| w.push_strict(bytes))
                    && Some(charset) != self.detected
                {
                    self.switch_to(charset);
                }
                None
            }
        };
        self.feed_decoded(bytes);
        if let Some(charset) = detected {
            self.settle(charset);
        }
    }

    fn feed_decoded(&mut self, bytes: &[u8]) {
        let mut log_error = None;
        if let Some(log) = &mut self.log
            && let Err(e) = log.record_raw(bytes)
        {
            log_error = Some(e);
        }
        let utf8 = self.guard.filter(self.decoder.decode(bytes));
        if let Some(log) = &mut self.log
            && let Err(e) = log.record_decoded(utf8)
        {
            log_error = Some(e);
        }
        // Run the keyboard protocol tracker before `self.parser` so a combined query like
        // `CSI ? u` + `CSI c` replies in the expected order (Kitty reply before DA1).
        for reply in self.keyboard.advance(utf8, true) {
            self.listener.send_event(Event::PtyWrite(reply));
        }
        advance_screen(&mut self.parser, &mut self.term, utf8, self.keyboard.alt_screen_exits());
        if let Some(e) = log_error {
            self.fail_log(e);
        }
    }

    /// Starts writing received output to `path` (appending if it exists).
    pub fn start_log(&mut self, path: &Path, mode: LogMode, title: &str) -> std::io::Result<()> {
        self.stop_log();
        self.log = Some(SessionLog::create(path, mode, title)?);
        Ok(())
    }

    /// Stops logging; returns the file that was written.
    pub fn stop_log(&mut self) -> Option<std::path::PathBuf> {
        let mut log = self.log.take()?;
        let _ = log.flush();
        Some(log.path().to_owned())
    }

    pub fn log(&self) -> Option<&SessionLog> {
        self.log.as_ref()
    }

    fn fail_log(&mut self, error: std::io::Error) {
        if let Some(log) = self.log.take() {
            self.pending.push(TerminalEvent::LogFailed(format!("{}: {error}", log.path().display())));
        }
    }

    /// Feeds locally generated UTF-8 text (status messages), bypassing the wire charset.
    pub fn feed_local(&mut self, text: &str) {
        if let Some(auto) = &mut self.auto {
            auto.record(Segment::Local(text.to_owned()), text.len());
        }
        let utf8 = self.guard.filter(text.as_bytes());
        let _ = self.keyboard.advance(utf8, false);
        advance_screen(&mut self.parser, &mut self.term, utf8, self.keyboard.alt_screen_exits());
    }

    /// Switches the wire charset (when a tab connects to a different host). With
    /// [`Charset::Auto`] the output is read as UTF-8 until it shows which charset it is in.
    pub fn set_charset(&mut self, charset: Charset) {
        self.decoder = OutputDecoder::new(charset);
        self.encoder = InputEncoder::new(charset);
        self.detected = None;
        self.watch = None;
        self.auto = (charset == Charset::Auto).then(|| AutoDetect {
            detector: Detector::default(),
            prefix: self.screen_text(),
            segments: Some(Vec::new()),
            recorded: 0,
        });
    }

    /// The charset [`Charset::Auto`] detected, once it has.
    pub fn detected_charset(&self) -> Option<Charset> {
        self.detected
    }

    /// Switches decoding and input to `charset` without redrawing (the host changed its
    /// encoding mid-session, e.g. after `export LANG=...`).
    fn switch_to(&mut self, charset: Charset) {
        self.decoder = OutputDecoder::new(charset);
        self.encoder = InputEncoder::new(charset);
        self.detected = Some(charset);
    }

    /// Uses `charset` from now on. Output already shown in the wrong one is redrawn.
    fn settle(&mut self, charset: Charset) {
        let Some(auto) = self.auto.take() else { return };
        self.detected = Some(charset);
        // Utf8 output may have been cut mid-character; the watch starts with that tail.
        self.watch = Some(if charset == Charset::Utf8 { auto.detector.watcher() } else { Detector::default() });
        if charset == Charset::Utf8 {
            return; // what was shown was decoded as UTF-8 already
        }
        self.switch_to(charset);
        if let Some(segments) = auto.segments {
            self.rebuild(&auto.prefix, segments);
        }
    }

    /// Redraws the screen from scratch: `prefix` (the earlier screen), then the recorded output.
    fn rebuild(&mut self, prefix: &str, segments: Vec<Segment>) {
        let mut kept = self.channel_events();
        self.term = Term::new(term_config(self.scrollback), &self.size, self.listener.clone());
        self.parser = Processor::new();
        self.guard = OscGuard::default();
        self.keyboard = KeyboardTracker::default();
        // The log has this output already; replaying must not write it twice.
        let log = self.log.take();
        let prefix_utf8 = self.guard.filter(prefix.as_bytes());
        let _ = self.keyboard.advance(prefix_utf8, false);
        advance_screen(&mut self.parser, &mut self.term, prefix_utf8, self.keyboard.alt_screen_exits());
        for segment in segments {
            match segment {
                Segment::Remote(bytes) => {
                    let utf8 = self.guard.filter(self.decoder.decode(&bytes));
                    let _ = self.keyboard.advance(utf8, false);
                    advance_screen(&mut self.parser, &mut self.term, utf8, self.keyboard.alt_screen_exits());
                }
                Segment::Local(text) => {
                    let utf8 = self.guard.filter(text.as_bytes());
                    let _ = self.keyboard.advance(utf8, false);
                    advance_screen(&mut self.parser, &mut self.term, utf8, self.keyboard.alt_screen_exits());
                }
            }
        }
        self.log = log;
        // Replies the redraw produced were sent the first time; titles are kept.
        kept.extend(self.channel_events().into_iter().filter(|e| matches!(e, TerminalEvent::Title(_))));
        self.pending.extend(kept);
    }

    /// The history and screen up to the cursor as plain text lines (colors are not kept).
    fn screen_text(&self) -> String {
        let grid = self.term.grid();
        let cursor = grid.cursor.point;
        let first = (-(grid.history_size() as i32)).max(cursor.line.0 - REPLAY_HISTORY_LINES as i32);
        let mut out = String::new();
        for line in first..=cursor.line.0 {
            let row = &grid[Line(line)];
            let end = if line == cursor.line.0 { cursor.column.0 } else { self.size.cols };
            let text: String = (0..end.min(self.size.cols))
                .map(|c| &row[Column(c)])
                .filter(|cell| !cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER))
                .map(|cell| if cell.c == '\0' { ' ' } else { cell.c })
                .collect();
            if line == cursor.line.0 {
                out.push_str(&text);
            } else {
                out.push_str(text.trim_end());
                out.push_str("\r\n");
            }
        }
        // Nothing but empty lines: a new tab.
        if out.trim().is_empty() { String::new() } else { out }
    }

    /// Turns off what a remote program may have left on: alternate screen, origin mode and
    /// scroll region, line-drawing character set, insert mode, application keys, mouse
    /// reporting, bracketed paste, extended keyboard protocols, the cursor's look and color, text
    /// colors. The cursor stays where it is.
    pub fn reset_modes(&mut self) {
        self.keyboard.reset();
        // Back to the normal screen first; that also restores its cursor.
        self.feed_local("\x1b[?1049l");
        let cursor = self.term.grid().cursor.point;
        // Origin mode and the scroll region reset move the cursor home, so put it back after.
        self.feed_local(
            "\x1b[?6l\x1b[r\x1b(B\x0f\x1b[4l\x1b[?7h\x1b[0 q\x1b]112\x07\x1b[?25h\x1b[0m\x1b[?1l\x1b>\x1b[?2004l\
             \x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1004l\x1b[?1005l\x1b[?1006l",
        );
        self.feed_local(&format!("\x1b[{};{}H", cursor.line.0 + 1, cursor.column.0 + 1));
    }

    /// Whether the cursor should blink: programs choose with DECSCUSR (`CSI Ps SP q`) or
    /// `CSI ? 12 h/l`; it blinks while they have not, and again once a full-screen one has quit.
    pub fn cursor_blinking(&self) -> bool {
        self.term.cursor_style().blinking
    }

    /// The cursor shape the program asked for (DECSCUSR), or `None` to show the user's.
    pub fn requested_cursor(&self) -> Option<CursorShape> {
        Some(self.term.cursor_style().shape).filter(|&shape| shape != UNREQUESTED)
    }

    /// Active keyboard encoding modes (`APP_CURSOR`, Kitty keyboard protocol, `modifyOtherKeys`).
    pub fn keyboard_mode(&self) -> KeyboardMode {
        KeyboardMode {
            app_cursor: self.term.mode().contains(alacritty_terminal::term::TermMode::APP_CURSOR),
            kitty_flags: self.keyboard.kitty_flags(),
            modify_other_keys: self.keyboard.modify_other_keys(),
        }
    }

    /// Encodes user-typed text into the wire charset.
    pub fn encode_input(&self, text: &str) -> Vec<u8> {
        self.encoder.encode(text)
    }

    /// Returns `true` if the size actually changed.
    pub fn resize(&mut self, cols: usize, rows: usize) -> bool {
        let size = Size { cols: cols.max(2), rows: rows.max(1) };
        if size == self.size {
            return false;
        }
        self.size = size;
        self.term.resize(size);
        true
    }

    pub fn cols(&self) -> usize {
        self.size.cols
    }

    pub fn rows(&self) -> usize {
        self.size.rows
    }

    pub fn scroll_lines(&mut self, delta: i32) {
        self.term.scroll_display(Scroll::Delta(delta));
    }

    pub fn scroll_to_bottom(&mut self) {
        self.term.scroll_display(Scroll::Bottom);
    }

    /// Grid point for a cell of the visible screen (row 0 = top of the viewport).
    pub fn viewport_point(&self, row: usize, col: usize) -> Point {
        let row = row.min(self.size.rows - 1) as i32;
        let offset = self.term.grid().display_offset() as i32;
        Point::new(Line(row - offset), Column(col.min(self.size.cols - 1)))
    }

    /// The link (OSC 8 or an http(s) URL in the text) at grid `point`, if any.
    pub fn link_at(&self, point: Point) -> Option<crate::links::Link> {
        crate::links::link_at(&self.term, point)
    }

    pub fn start_selection(&mut self, ty: SelectionType, point: Point, side: Side) {
        self.term.selection = Some(Selection::new(ty, point, side));
    }

    pub fn update_selection(&mut self, point: Point, side: Side) {
        if let Some(selection) = &mut self.term.selection {
            selection.update(point, side);
        }
    }

    /// Selects the whole scrollback and screen.
    pub fn select_all(&mut self) {
        let top = Line(-(self.term.grid().history_size() as i32));
        let bottom = Line(self.size.rows as i32 - 1);
        let mut selection = Selection::new(SelectionType::Lines, Point::new(top, Column(0)), Side::Left);
        selection.update(Point::new(bottom, Column(self.size.cols - 1)), Side::Right);
        self.term.selection = Some(selection);
    }

    /// The text on the cursor's line before the cursor: the prompt a program is waiting at.
    pub fn cursor_line_text(&self) -> String {
        let grid = self.term.grid();
        let cursor = grid.cursor.point;
        let row = &grid[cursor.line];
        let mut text = String::new();
        for col in 0..cursor.column.0.min(self.size.cols) {
            let cell = &row[Column(col)];
            if !cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                text.push(if cell.c == '\0' { ' ' } else { cell.c });
            }
        }
        text
    }

    /// Drops the scrollback history (the visible screen stays).
    pub fn clear_scrollback(&mut self) {
        self.term.scroll_display(Scroll::Bottom);
        self.term.grid_mut().clear_history();
        self.term.selection = None;
    }

    pub fn clear_selection(&mut self) {
        self.term.selection = None;
    }

    pub fn has_selection(&self) -> bool {
        self.term.selection.as_ref().is_some_and(|s| !s.is_empty())
    }

    /// Selected text. Empty rows at the end (e.g. the unused bottom of the screen after
    /// "select all") collapse into a single trailing newline.
    pub fn selection_text(&self) -> Option<String> {
        if !self.has_selection() {
            return None;
        }
        let mut text = self.term.selection_to_string()?;
        while text.ends_with("\n\n") {
            text.pop();
        }
        (!text.is_empty()).then_some(text)
    }

    pub fn term(&self) -> &Term<Listener> {
        &self.term
    }

    pub fn term_mut(&mut self) -> &mut Term<Listener> {
        &mut self.term
    }

    pub fn palette(&self) -> &Palette {
        &self.palette
    }

    /// Switches the color scheme (colors the remote set with OSC 4/10/11 still win).
    pub fn set_palette(&mut self, palette: Palette) {
        self.palette = palette;
    }

    /// Changes how many lines of history are kept; shrinking drops the oldest lines.
    pub fn set_scrollback(&mut self, lines: usize) {
        self.scrollback = lines;
        // This also re-announces the current title, which leaves the tab title unchanged.
        self.term.set_options(term_config(lines));
    }

    /// Drains pending terminal events, translating them for the host application.
    pub fn take_events(&mut self) -> Vec<TerminalEvent> {
        if let Some(log) = &mut self.log
            && let Err(e) = log.flush()
        {
            self.fail_log(e);
        }
        let mut out = std::mem::take(&mut self.pending);
        out.extend(self.channel_events());
        out
    }

    /// Events the terminal emulator raised, translated for the host.
    fn channel_events(&mut self) -> Vec<TerminalEvent> {
        let mut out = Vec::new();
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::PtyWrite(text) => out.push(TerminalEvent::Reply(self.encoder.encode(&text))),
                Event::ColorRequest(index, format) => {
                    let rgb = self.palette.index(index, self.term.colors());
                    out.push(TerminalEvent::Reply(format(rgb).into_bytes()));
                }
                Event::Title(title) => out.push(TerminalEvent::Title(Some(title))),
                Event::ResetTitle => out.push(TerminalEvent::Title(None)),
                Event::Bell => out.push(TerminalEvent::Bell),
                Event::ClipboardStore(_, text) => out.push(TerminalEvent::ClipboardStore(text)),
                // Clipboard reads by the remote side are refused on purpose: they would let any
                // host silently exfiltrate the local clipboard.
                Event::ClipboardLoad(..) => {}
                _ => {}
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use alacritty_terminal::index::{Column, Line, Point};
    use alacritty_terminal::term::TermMode;

    use super::*;

    fn row_text(t: &Terminal, line: i32) -> String {
        let grid = t.term().grid();
        (0..t.cols())
            .map(|c| &grid[Point::new(Line(line), Column(c))])
            .filter(|cell| !cell.flags.contains(Flags::WIDE_CHAR_SPACER))
            .map(|cell| cell.c)
            .collect::<String>()
            .trim_end()
            .to_string()
    }

    #[test]
    fn international_charsets_render_text_and_vt_commands() {
        for (charset, text) in [(Charset::ShiftJis, "日本語"), (Charset::Gb18030, "中文"), (Charset::Windows1251, "Привет")] {
            let mut terminal = Terminal::new(30, 5, charset, 100);
            let bytes = terminal.encode_input(&format!("\x1b[31m{text}\x1b[0m\r\nnext"));
            for byte in bytes {
                terminal.feed(&[byte]);
            }
            assert_eq!(row_text(&terminal, 0), text, "{charset}");
            assert_eq!(row_text(&terminal, 1), "next", "{charset}");
        }
    }

    #[test]
    fn prints_text_and_moves_cursor() {
        let mut t = Terminal::new(20, 5, Charset::Utf8, 100);
        t.feed(b"hello\r\nworld");
        assert_eq!(row_text(&t, 0), "hello");
        assert_eq!(row_text(&t, 1), "world");
    }

    #[test]
    fn cp949_hangul_is_wide() {
        let mut t = Terminal::new(20, 5, Charset::Cp949, 100);
        t.feed(&[0xC7, 0xD1, b'A']);
        let grid = t.term().grid();
        let first = &grid[Point::new(Line(0), Column(0))];
        assert_eq!(first.c, '한');
        assert!(first.flags.contains(crate::Flags::WIDE_CHAR));
        assert_eq!(grid[Point::new(Line(0), Column(2))].c, 'A');
    }

    #[test]
    fn reset_modes_keeps_cursor() {
        let mut t = Terminal::new(20, 5, Charset::Utf8, 100);
        t.feed(b"one\r\ntwo");
        // A full-screen program: alternate screen, scroll region, origin mode, line drawing,
        // insert mode, mouse reporting.
        t.feed(b"\x1b[?1049h\x1b[2;4r\x1b[?6h\x1b(0\x1b[4h\x1b[?1000h\x1b[?2004h");
        t.reset_modes();
        assert!(!t.term().mode().intersects(TermMode::MOUSE_MODE | TermMode::BRACKETED_PASTE | TermMode::INSERT));
        // Back on the normal screen, after "two"; "q" is a plain q again, not a line.
        t.feed(b"q");
        assert_eq!(row_text(&t, 0), "one");
        assert_eq!(row_text(&t, 1), "twoq");
        // Without a scroll region, new lines reach the bottom row.
        t.feed(b"\r\n3\r\n4\r\n5");
        assert_eq!(row_text(&t, 4), "5");
    }

    #[test]
    fn cursor_line_text() {
        let mut t = Terminal::new(20, 3, Charset::Utf8, 100);
        t.feed("Welcome\r\n\x1b[1mrouter\x1b[0m login: ".as_bytes());
        assert_eq!(t.cursor_line_text(), "router login: ");
        t.feed(b"admin\r\n");
        assert_eq!(t.cursor_line_text(), "");
        t.feed("암호: ".as_bytes());
        assert_eq!(t.cursor_line_text(), "암호: ", "wide characters once each");
    }

    fn cp949(text: &str) -> Vec<u8> {
        encoding_rs::EUC_KR.encode(text).0.into_owned()
    }

    #[test]
    fn auto_detects_cp949_and_redraws() {
        let mut t = Terminal::new(30, 5, Charset::Auto, 100);
        t.feed_local("연결 중...\r\n");
        // A device-attributes query: answered once, not again when the screen is redrawn.
        t.feed(b"\x1b[c\x1b]0;router\x07");
        t.feed(&cp949("환영합니다\r\n"));
        assert_eq!(t.detected_charset(), Some(Charset::Cp949));
        assert_eq!(row_text(&t, 0), "연결 중...");
        assert_eq!(row_text(&t, 1), "환영합니다", "the first Hangul is redrawn correctly");
        let events = t.take_events();
        assert_eq!(events.iter().filter(|e| matches!(e, TerminalEvent::Reply(_))).count(), 1);
        assert!(events.contains(&TerminalEvent::Title(Some("router".into()))));
        // Output and input use CP949 from now on.
        t.feed(&cp949("암호: "));
        assert_eq!(row_text(&t, 2), "암호:");
        assert_eq!(t.encode_input("한"), cp949("한"));
    }

    #[test]
    fn auto_detects_utf8() {
        let mut t = Terminal::new(30, 3, Charset::Auto, 100);
        t.feed("안녕하세요\r\n".as_bytes());
        assert_eq!(t.detected_charset(), Some(Charset::Utf8));
        assert_eq!(row_text(&t, 0), "안녕하세요");
        assert_eq!(t.encode_input("한"), "한".as_bytes());
    }

    #[test]
    fn auto_utf8_settle_cut_mid_character_keeps_utf8() {
        // The chunk that settles detection ends inside the second character; the next one
        // starts with its continuation bytes, which look like CP949 lead bytes.
        let text = "걢갋 갰겑곲굓궴긕깶껗\r\n";
        let bytes = text.as_bytes();
        let mut t = Terminal::new(40, 3, Charset::Auto, 100);
        t.feed(&bytes[..4]);
        assert_eq!(t.detected_charset(), Some(Charset::Utf8));
        t.feed(&bytes[4..]);
        assert_eq!(t.detected_charset(), Some(Charset::Utf8));
        assert_eq!(row_text(&t, 0), "걢갋 갰겑곲굓궴긕깶껗");
        assert_eq!(t.encode_input("한"), "한".as_bytes());
    }

    #[test]
    fn auto_follows_cp949_to_utf8_switch() {
        let mut t = Terminal::new(30, 5, Charset::Auto, 100);
        t.feed(&cp949("환영합니다\r\n"));
        assert_eq!(t.detected_charset(), Some(Charset::Cp949));
        t.feed(b"$ ls\r\n");
        t.feed("파일목록\r\n".as_bytes());
        assert_eq!(t.detected_charset(), Some(Charset::Utf8));
        assert_eq!(row_text(&t, 0), "환영합니다");
        assert_eq!(row_text(&t, 2), "파일목록");
        assert_eq!(t.encode_input("한"), "한".as_bytes());
    }

    #[test]
    fn auto_follows_utf8_to_cp949_switch() {
        let mut t = Terminal::new(30, 5, Charset::Auto, 100);
        t.feed("안녕하세요\r\n".as_bytes());
        assert_eq!(t.detected_charset(), Some(Charset::Utf8));
        t.feed(&cp949("파일목록\r\n"));
        assert_eq!(t.detected_charset(), Some(Charset::Cp949));
        assert_eq!(row_text(&t, 0), "안녕하세요");
        assert_eq!(row_text(&t, 1), "파일목록");
        assert_eq!(t.encode_input("한"), cp949("한"));
    }

    #[test]
    fn fixed_charset_does_not_switch() {
        let mut t = Terminal::new(30, 3, Charset::Cp949, 100);
        t.feed("안녕하세요".as_bytes());
        assert_eq!(t.detected_charset(), None);
        assert_eq!(t.encode_input("한"), cp949("한"));
    }

    #[test]
    fn binary_garbage_does_not_switch() {
        let mut t = Terminal::new(30, 3, Charset::Auto, 100);
        t.feed(&cp949("환영합니다\r\n"));
        assert_eq!(t.detected_charset(), Some(Charset::Cp949));
        t.feed(&[0xFF, 0xFE, 0x80, 0x80, 0xFF, 0xFE]);
        assert_eq!(t.detected_charset(), Some(Charset::Cp949));
        assert_eq!(t.encode_input("한"), cp949("한"));
    }

    #[test]
    fn auto_keeps_earlier_screen_text() {
        // A tab with a local prompt connects; the prompt history stays after the redraw.
        let mut t = Terminal::new(30, 6, Charset::Utf8, 100);
        t.feed_local("playterm> ls\r\nfile.txt\r\nplayterm> telnet r\r\n");
        t.set_charset(Charset::Auto);
        assert_eq!(t.detected_charset(), None);
        t.feed(&cp949("사용자: "));
        assert_eq!(t.detected_charset(), Some(Charset::Cp949));
        assert_eq!(row_text(&t, 0), "playterm> ls");
        assert_eq!(row_text(&t, 2), "playterm> telnet r");
        assert_eq!(row_text(&t, 3), "사용자:");
        // A fixed charset ends detection.
        t.set_charset(Charset::Utf8);
        assert_eq!(t.detected_charset(), None);
    }

    #[test]
    fn scrollback_can_shrink_and_grow() {
        let mut t = Terminal::new(20, 5, Charset::Utf8, 100);
        for i in 0..50 {
            t.feed(format!("line {i}\r\n").as_bytes());
        }
        assert_eq!(t.term().grid().history_size(), 46);
        t.set_scrollback(10);
        assert_eq!(t.term().grid().history_size(), 10);
        t.set_scrollback(1000);
        for i in 0..50 {
            t.feed(format!("more {i}\r\n").as_bytes());
        }
        assert_eq!(t.term().grid().history_size(), 60);
        assert!(t.take_events().iter().all(|e| matches!(e, TerminalEvent::Title(None))));
    }

    #[test]
    fn device_attributes_reply() {
        let mut t = Terminal::new(20, 5, Charset::Utf8, 100);
        t.feed(b"\x1b[c");
        let events = t.take_events();
        assert!(matches!(events.as_slice(), [TerminalEvent::Reply(r)] if r.starts_with(b"\x1b[?")));
    }

    #[test]
    fn selection_kinds() {
        let mut t = Terminal::new(20, 3, Charset::Utf8, 100);
        t.feed(b"hello world\r\nsecond line");

        t.start_selection(SelectionType::Simple, t.viewport_point(0, 0), Side::Left);
        assert!(!t.has_selection(), "a click without drag selects nothing");
        t.update_selection(t.viewport_point(0, 4), Side::Right);
        assert_eq!(t.selection_text().as_deref(), Some("hello"));

        t.start_selection(SelectionType::Semantic, t.viewport_point(0, 8), Side::Left);
        assert_eq!(t.selection_text().as_deref(), Some("world"));

        t.start_selection(SelectionType::Lines, t.viewport_point(1, 3), Side::Left);
        assert_eq!(t.selection_text().as_deref(), Some("second line\n"));

        t.select_all();
        assert_eq!(t.selection_text().as_deref(), Some("hello world\nsecond line\n"));
        t.clear_selection();
        assert_eq!(t.selection_text(), None);
    }

    #[test]
    fn hangul_selection() {
        let mut t = Terminal::new(20, 2, Charset::Utf8, 100);
        t.feed("가나 다라".as_bytes());
        t.start_selection(SelectionType::Simple, t.viewport_point(0, 0), Side::Left);
        t.update_selection(t.viewport_point(0, 3), Side::Right);
        assert_eq!(t.selection_text().as_deref(), Some("가나"));
    }

    #[test]
    fn title_event() {
        let mut t = Terminal::new(20, 5, Charset::Utf8, 100);
        t.feed(b"\x1b]0;my title\x07");
        assert_eq!(t.take_events(), vec![TerminalEvent::Title(Some("my title".into()))]);
    }

    #[test]
    fn remote_cannot_flood_titles() {
        let mut t = Terminal::new(20, 5, Charset::Utf8, 100);
        // A huge title, then pushed onto the title stack again and again: dropped, so nothing
        // is copied, and the output after it shows normally.
        let huge = [b"\x1b]0;".as_slice(), &vec![b'x'; 1 << 20], b"\x07"].concat();
        t.feed(&huge);
        t.feed(&b"\x1b[22t".repeat(4096));
        t.feed(b"ok");
        assert!(t.take_events().iter().all(|e| !matches!(e, TerminalEvent::Title(Some(_)))));
        assert!(t.cursor_line_text().starts_with("ok"), "{:?}", t.cursor_line_text());
    }

    #[test]
    fn logs_decoded_cp949_and_stops() {
        let dir = tempfile::tempdir().unwrap();
        let text_path = dir.path().join("text.log");
        let mut t = Terminal::new(20, 5, Charset::Cp949, 100);
        t.start_log(&text_path, LogMode::Text { timestamps: false }, "장비").unwrap();
        t.feed(&[0x1b, b'[', b'1', b'm', 0xC7, 0xD1, b'\r', b'\n']);
        t.feed_local("local notices are not logged\r\n");
        assert!(t.take_events().is_empty());
        assert_eq!(t.stop_log().as_deref(), Some(text_path.as_path()));
        t.feed(b"after stop\r\n");

        let text = std::fs::read_to_string(&text_path).unwrap();
        assert!(text.ends_with("\r\n한\r\n"), "{text:?}");
        assert!(!text.contains("local") && !text.contains("after"));
    }

    #[test]
    fn kitty_keyboard_query_replies_before_da1_and_resets() {
        let mut t = Terminal::new(20, 5, Charset::Utf8, 100);
        // Typical TUI probe: Kitty query followed by Primary DA.
        t.feed(b"\x1b[?u\x1b[c");
        let events = t.take_events();
        assert!(
            matches!(events.as_slice(), [TerminalEvent::Reply(kitty), TerminalEvent::Reply(da)] if kitty == b"\x1b[?0u" && da.starts_with(b"\x1b[?")),
            "{events:?}"
        );

        t.feed(b"\x1b[>1u\x1b[>4;2m");
        let mode = t.keyboard_mode();
        assert!(mode.kitty_disambiguate());
        assert_eq!(mode.modify_other_keys, crate::ModifyOtherKeys::All);

        t.reset_modes();
        let after = t.keyboard_mode();
        assert!(!after.kitty_disambiguate());
        assert_eq!(after.modify_other_keys, crate::ModifyOtherKeys::Off);
    }

    #[test]
    fn programs_choose_whether_the_cursor_blinks() {
        let mut t = Terminal::new(20, 5, Charset::Utf8, 100);
        assert!(t.cursor_blinking(), "blinks until a program says otherwise");
        for (style, blinks) in [(2, false), (1, true), (4, false), (3, true), (6, false), (5, true), (2, false), (0, true)] {
            t.feed(format!("\x1b[{style} q").as_bytes());
            assert_eq!(t.cursor_blinking(), blinks, "CSI {style} SP q");
        }
        t.feed(b"\x1b[?12l");
        assert!(!t.cursor_blinking());
        t.feed(b"\x1b[?12h");
        assert!(t.cursor_blinking());
    }

    /// What vi sends with TERM=xterm-256color, between two shell prompts: its `cnorm` stops the
    /// blinking, and nothing on the way out starts it again (#337).
    const VI_SESSION: &[u8] = b"$ vi\r\n\x1b[?1049h\x1b[?12h\x1b[?12l\x1b[?25h~\x1b[?1049l\x1b[?25h$ ";

    #[test]
    fn the_cursor_is_steady_in_vi_and_blinks_again_after_it() {
        let quit = VI_SESSION.windows(8).position(|w| w == b"\x1b[?1049l").unwrap();
        let mut t = Terminal::new(20, 5, Charset::Utf8, 100);
        t.feed(&VI_SESSION[..quit]);
        assert!(!t.cursor_blinking(), "vi asked for a steady cursor");
        t.feed(&VI_SESSION[quit..]);
        assert!(t.cursor_blinking());
    }

    #[test]
    fn the_cursor_blinks_again_after_vi_however_the_output_is_cut() {
        for cut in 0..=VI_SESSION.len() {
            let mut t = Terminal::new(20, 5, Charset::Utf8, 100);
            t.feed(&VI_SESSION[..cut]);
            t.feed(&VI_SESSION[cut..]);
            assert!(t.cursor_blinking(), "cut at {cut}");
            assert_eq!(row_text(&t, 1), "$", "cut at {cut}");
        }
    }

    #[test]
    fn a_shell_that_asks_for_a_steady_cursor_after_vi_gets_it() {
        // The prompt often arrives together with the end of vi, or in one synchronized update.
        for prompt in [&b"\x1b[?1049l\x1b[2 q$ "[..], b"\x1b[?2026h\x1b[?1049l\x1b[2 q$ \x1b[?2026l"] {
            let mut t = Terminal::new(20, 5, Charset::Utf8, 100);
            t.feed(b"\x1b[?1049h\x1b[?12l");
            t.feed(prompt);
            assert!(!t.cursor_blinking());
        }
    }

    #[test]
    fn the_cursor_blinks_again_after_the_connection_ends() {
        let mut t = Terminal::new(20, 5, Charset::Utf8, 100);
        t.feed(b"\x1b[?12l");
        t.reset_modes();
        assert!(t.cursor_blinking());
    }

    #[test]
    fn the_cursor_blinks_after_vi_and_a_charset_redraw() {
        let mut t = Terminal::new(30, 5, Charset::Auto, 100);
        t.feed(VI_SESSION);
        t.feed(&cp949("환영합니다\r\n"));
        assert_eq!(t.detected_charset(), Some(Charset::Cp949));
        assert!(t.cursor_blinking());
    }

    #[test]
    fn programs_choose_the_cursor_shape_until_they_give_it_back() {
        let mut t = Terminal::new(20, 5, Charset::Utf8, 100);
        assert_eq!(t.requested_cursor(), None, "nobody asked");
        for (style, shape) in [(1, CursorShape::Block), (2, CursorShape::Block), (4, CursorShape::Underline), (5, CursorShape::Beam)] {
            t.feed(format!("\x1b[{style} q").as_bytes());
            assert_eq!(t.requested_cursor(), Some(shape), "CSI {style} SP q");
        }
        t.feed(b"\x1b[0 q");
        assert_eq!(t.requested_cursor(), None);
        // Blinking is not a shape.
        t.feed(b"\x1b[?12l");
        assert_eq!(t.requested_cursor(), None);
    }

    #[test]
    fn the_cursor_shape_of_a_full_screen_program_goes_with_it() {
        let mut t = Terminal::new(20, 5, Charset::Utf8, 100);
        t.feed(b"\x1b[?1049h\x1b[6 q");
        assert_eq!(t.requested_cursor(), Some(CursorShape::Beam));
        t.feed(b"\x1b[?1049l$ ");
        assert_eq!(t.requested_cursor(), None);
        assert!(t.cursor_blinking());
        // The shell's own request right behind it counts.
        t.feed(b"\x1b[?1049h\x1b[2 q\x1b[?1049l\x1b[6 q$ ");
        assert_eq!(t.requested_cursor(), Some(CursorShape::Beam));
    }

    #[test]
    fn the_cursor_is_the_users_again_after_the_connection_ends() {
        let mut t = Terminal::new(20, 5, Charset::Utf8, 100);
        t.feed(b"\x1b[6 q\x1b]12;#00ff00\x07");
        t.reset_modes();
        assert_eq!(t.requested_cursor(), None);
        assert_eq!(t.palette().cursor(t.term().colors()), Palette::default().cursor(&Default::default()));
    }

    #[test]
    fn the_cursor_still_blinks_after_the_scrollback_setting_changes() {
        let mut t = Terminal::new(20, 5, Charset::Utf8, 100);
        t.set_scrollback(1000);
        assert!(t.cursor_blinking());
    }

    #[test]
    fn the_cursor_still_blinks_after_a_charset_redraw() {
        let mut t = Terminal::new(30, 5, Charset::Auto, 100);
        t.feed(&cp949("환영합니다\r\n"));
        assert_eq!(t.detected_charset(), Some(Charset::Cp949));
        assert!(t.cursor_blinking());
    }

    #[test]
    fn auto_charset_redraw_preserves_keyboard_mode_without_duplicate_replies() {
        let mut t = Terminal::new(30, 5, Charset::Auto, 100);
        t.feed(b"\x1b[?u\x1b[>1u");
        t.feed(&cp949("환영합니다\r\n"));
        assert_eq!(t.detected_charset(), Some(Charset::Cp949));
        assert!(t.keyboard_mode().kitty_disambiguate());
        let replies: Vec<_> = t.take_events().into_iter().filter(|e| matches!(e, TerminalEvent::Reply(_))).collect();
        assert_eq!(replies, vec![TerminalEvent::Reply(b"\x1b[?0u".to_vec())]);
    }
}
