//! One open tab: a terminal screen, bound to a network session while connected and running
//! the local command prompt ([`crate::console`]) while not.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use playterm_config::{SessionProfile, TabColor};
use playterm_i18n::{t, tr};
use playterm_net::ping::{self, Ping, PingEvent, PingOptions, PingStats};
use playterm_net::zmodem::{self, Outcome, Start};
use playterm_net::{AuthPrompt, ConnectParams, HostKeyCheck, NetRuntime, Protocol, SessionEvent, SessionHandle, Waker};
use playterm_term::{Charset, LogMode, Palette, Point, Terminal, TerminalEvent};
use zeroize::Zeroizing;

use crate::autologin::{LoginAction, LoginRunner, LoginScript};
use crate::console::{self, KeyResult, LineEditor, Parsed, Request};
use crate::local_fs;
use crate::logging::{self, LogPlan};
use crate::macros::{self, MacroRun};
use crate::rdp_view::RdpScreen;
use crate::search_bar::SearchBar;
use crate::sftp_view::{SftpBrowser, human_size};

/// Time one frame spends on received output at most, over all tabs, so a flood does not freeze
/// the window; the rest waits for the next frame. No byte limit: how much fits in that time is
/// up to the machine, and a byte limit left a fast one waiting for the next frame with time to spare.
pub(crate) const POLL_TIME_BUDGET: Duration = Duration::from_millis(12);

/// The part of the frame's output time left (`remaining`) that the next tab gets, with
/// `tabs_left` tabs (itself included) still to go: an even share, so one flooding tab cannot
/// hold the others back, and what a quiet tab leaves goes to the ones after it.
pub(crate) fn output_share(remaining: Duration, tabs_left: usize) -> Duration {
    remaining / tabs_left.max(1) as u32
}

/// How often the progress line of a ZMODEM download is redrawn.
const ZMODEM_REDRAW: Duration = Duration::from_millis(200);

/// How a new tab's terminal starts out (from the app settings).
#[derive(Clone)]
pub struct TermSetup {
    pub palette: Palette,
    pub scrollback: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionState {
    /// Local command prompt; never connected.
    Local,
    Connecting,
    Connected,
    Closed,
}

/// Automatic reconnection of a tab whose connection dropped (#251). `tries` counts the
/// reconnection attempts made since the connection was last up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Retry {
    Off,
    /// The user ended or cancelled the connection: when it closes, it stays closed.
    Never,
    /// The connection dropped; the app decides (see [`Session::auto_reconnect`]).
    Dropped {
        tries: u32,
    },
    /// The next try starts at `at`; a key pressed in the tab stops it.
    Waiting {
        tries: u32,
        at: Instant,
    },
    /// Try number `tries` is connecting.
    Trying {
        tries: u32,
    },
}

/// What [`Session::auto_reconnect`] asks the app for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RetryStep {
    Idle,
    /// Look again at this time.
    Wait(Instant),
    /// Reconnect the tab now.
    Now,
}

/// The wait before reconnection try `tries + 1`: short at first, for a blip, then longer, so a
/// server that is down for a while is not hammered.
pub fn retry_delay(tries: u32) -> Duration {
    const SECS: [u64; 6] = [3, 5, 10, 20, 30, 60];
    Duration::from_secs(SECS[(tries as usize).min(SECS.len() - 1)])
}

/// An authentication prompt waiting for the user, with the answers typed so far.
pub struct PendingAuth {
    pub prompt: AuthPrompt,
    /// Zeroed when dropped.
    pub answers: Vec<Zeroizing<String>>,
    pub focus_requested: bool,
    /// User name as edited in the dialog (see [`AuthPrompt::user`]).
    pub user: String,
    /// Also store an edited user name in the saved site.
    pub save_user: bool,
    /// Save the typed password in the vault once the login succeeds.
    pub save_password: bool,
}

impl PendingAuth {
    /// A login prompt asking for exactly the account password (not a passphrase, not a
    /// one-time code after the password).
    pub fn is_password(&self) -> bool {
        self.prompt.account_password && self.prompt.user.is_some() && matches!(self.prompt.fields.as_slice(), [only] if !only.echo)
    }
}

/// `text` with control characters (escape sequences, carriage returns, ...) made harmless for
/// the terminal: line breaks and tabs stay, anything else becomes `?`.
/// How long a connection has been up: "just now", "12 min", "2 h 5 min".
pub fn elapsed(d: Duration) -> String {
    let minutes = d.as_secs() / 60;
    match minutes {
        0 => t!("session.just_now").into(),
        1..=59 => tr!("session.min", minutes = minutes),
        _ => {
            let (h, m) = (minutes / 60, minutes % 60);
            if m == 0 { tr!("session.h", h = h) } else { tr!("session.h_min", h = h, m = m) }
        }
    }
}

pub fn printable(text: &str) -> String {
    text.replace("\r\n", "\n").chars().map(|c| if c.is_control() && c != '\n' && c != '\t' { '?' } else { c }).collect()
}

/// What a tab was opened with; enough to duplicate it.
#[derive(Clone)]
pub struct SessionSpec {
    pub params: ConnectParams,
    pub charset: Charset,
    /// Saved-profile name, used as the tab title.
    pub name: Option<String>,
    /// Start logging as soon as the tab opens.
    pub log: Option<LogPlan>,
    /// Answer login prompts automatically.
    pub login: Option<LoginScript>,
    /// Id of the saved site this was opened from.
    pub site: Option<String>,
    /// The site's tab color.
    pub tab_color: Option<TabColor>,
    /// The profile the connection was opened from, to open it again in a new window.
    pub profile: Option<Box<SessionProfile>>,
    /// The site's macro run once connected (and logged in): its name and steps.
    pub after_connect: Option<(String, Vec<macros::Step>)>,
}

/// Mouse reporting state (application mouse modes).
#[derive(Default)]
pub struct MouseReport {
    /// Button pressed while reporting, so its release and drags are reported too.
    pub pressed: Option<crate::mouse::MouseButton>,
    /// Last reported cell; motion is only reported when it changes.
    pub last_cell: Option<(usize, usize)>,
    /// Focus state last frame, for DECSET 1004 focus reports.
    pub last_focus: bool,
    /// Fractional wheel notches not yet reported (touchpads scroll in small steps).
    pub wheel_accum: f32,
}

/// Mouse selection gesture state.
#[derive(Default)]
pub struct ClickState {
    /// Time and cell of the last primary press, for double/triple-click detection.
    pub last: Option<(f64, Point)>,
    pub count: u8,
    pub dragging: bool,
}

/// The connection a tab was last opened with.
struct Remote {
    params: ConnectParams,
    handle: SessionHandle,
    /// Serial DTR / RTS levels as last set (from the site settings, then the menu).
    signals: (bool, bool),
}

/// A `ping` running at the prompt.
struct PingRun {
    ping: Ping,
    host: String,
    size: u16,
    /// The address the name resolved to.
    addr: Option<std::net::IpAddr>,
    stats: PingStats,
}

/// A ZMODEM download whose folder the user is asked for. It is received into `staging`
/// meanwhile; the files move to the chosen folder once both the transfer and the choice are done.
struct ZmodemPick {
    staging: PathBuf,
    chosen: Option<PathBuf>,
    /// The transfer is over: the files received completely and how it ended.
    ended: Option<(Vec<PathBuf>, Outcome)>,
    /// Some file could not be moved: the staging folder stays.
    keep: bool,
}

impl ZmodemPick {
    /// A new staging folder (under the system's temporary folder) for a download of tab `id`.
    fn new(id: u64) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let name = format!("{}-{id}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let staging = std::env::temp_dir().join("playterm-zmodem").join(name);
        Self { staging, chosen: None, ended: None, keep: false }
    }
}

impl Drop for ZmodemPick {
    fn drop(&mut self) {
        if !self.keep {
            let _ = std::fs::remove_dir_all(&self.staging);
        }
    }
}

/// A ZMODEM download and what the screen shows of it.
struct ZmodemRun {
    download: zmodem::Download,
    /// Saved files already listed on the screen.
    listed: usize,
    /// When the progress line was last drawn.
    drawn: Option<Instant>,
    /// Its end is not reported (the user was told already).
    silent: bool,
}

/// A ZMODEM upload (`rz` on the server) and what the screen shows of it.
struct UploadRun {
    upload: zmodem::Upload,
    /// Files already listed on the screen.
    listed: usize,
    drawn: Option<Instant>,
}

/// Files dropped onto the terminal while waiting for the remote `rz` to announce `ZRINIT`.
struct PendingZmodemUpload {
    files: Vec<PathBuf>,
    started_at: Instant,
}

/// How long a drop-triggered `rz` waits for the remote ZMODEM header before expiring.
const PENDING_ZMODEM_TIMEOUT: Duration = Duration::from_secs(15);

pub struct Session {
    pub id: u64,
    charset: Charset,
    pub name: Option<String>,
    pub terminal: Terminal,
    pub state: SessionState,
    /// Title set by the remote side via OSC 0/2.
    pub remote_title: Option<String>,
    pub host_key: Option<HostKeyCheck>,
    pub auth: Option<PendingAuth>,
    /// IME composition in progress (not yet sent).
    pub preedit: String,
    /// When the cursor last started a blink, lit (egui time): on input and on focus.
    pub blink_since: f64,
    /// Fractional wheel scroll not yet applied, in pixels.
    pub scroll_accum: f32,
    /// Clipboard text the remote side asked us to store (OSC 52).
    pub clipboard_store: Option<String>,
    /// Several lines waiting for the user to confirm the paste (see `view::request_paste`).
    pub pending_paste: Option<String>,
    pub click: ClickState,
    pub mouse: MouseReport,
    pub sftp: Option<SftpBrowser>,
    /// The find bar, while open.
    pub search: Option<SearchBar>,
    /// Receives what is typed in another tab while simultaneous input is on.
    pub in_broadcast: bool,
    /// Color of the tab in the tab bar.
    pub tab_color: Option<TabColor>,
    /// The window the tab is in: [`crate::app::MAIN_WINDOW`] or one it was moved out to.
    pub window: u64,
    /// The remote screen of an RDP connection.
    pub rdp: RdpScreen,
    /// An SFTP channel was requested and has not answered yet.
    sftp_pending: bool,
    /// Where a new SFTP browser opens: the shell's directory, if it arrived first.
    sftp_start: Option<String>,
    /// A question for the shell's directory is out; `true` if the user asked (reports failure).
    shell_dir_request: Option<bool>,
    /// Why SFTP could not be opened on this connection; the side panel does not retry by itself.
    sftp_error: Option<String>,
    /// Auto-log settings of the profile, kept so duplicates log to their own file.
    log_plan: Option<LogPlan>,
    /// The site's automatic login, kept for reconnects and duplicates.
    login_script: Option<LoginScript>,
    /// Saved site the connection was opened from.
    site: Option<String>,
    /// When the current connection came up.
    connected_since: Option<Instant>,
    /// A fresh local tab nothing was typed into yet: the start screen shows over it.
    pub start_screen: bool,
    /// Profile the connection was opened from.
    profile: Option<Box<SessionProfile>>,
    /// Password typed in the login dialog with "save password" on; stored in the vault for the
    /// site once the connection is up (so a wrong one is never saved).
    save_on_login: Option<Zeroizing<String>>,
    /// Automatic login in progress on the current connection.
    login: Option<LoginRunner>,
    remote: Option<Remote>,
    console: LineEditor,
    /// Current folder of the prompt (`cd`, `ls`).
    cwd: std::path::PathBuf,
    /// Commands typed at the prompt that the app has to carry out.
    pub requests: Vec<Request>,
    /// Bytes received from and sent to the remote side on the current connection.
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    /// Spots `sz` (the start of a ZMODEM download) in the output.
    zmodem_detector: zmodem::Detector,
    /// A ZMODEM download in progress: the output goes to it instead of the screen.
    zmodem: Option<ZmodemRun>,
    /// Where ZMODEM downloads are saved, and whether the folder is asked for each time (the
    /// settings, see [`Session::poll`]).
    zmodem_dir: PathBuf,
    zmodem_ask: bool,
    /// A download whose folder is being asked for (it may be running or over).
    zmodem_pick: Option<ZmodemPick>,
    /// The app has to ask for the folder of `zmodem_pick` (see [`Session::take_zmodem_question`]).
    zmodem_question: bool,
    /// A ZMODEM upload in progress: the output goes to it instead of the screen.
    zmodem_up: Option<UploadRun>,
    /// Files waiting for a drop-triggered `rz` to start on the remote side.
    pending_zmodem_upload: Option<PendingZmodemUpload>,
    /// Files queued to upload as soon as SFTP opens on this session.
    pending_sftp_upload: Vec<PathBuf>,
    /// A macro typing into this tab (Tools → Macros).
    macro_run: Option<MacroRun>,
    /// The site's macro after connecting, and whether it is still to run on this connection.
    after_connect: Option<(String, Vec<macros::Step>)>,
    after_connect_pending: bool,
    /// The app has to ask for the files of `zmodem_up` (see [`Session::take_upload_question`]).
    upload_question: bool,
    /// `ping` running at the prompt (until it ends or Ctrl+C).
    ping: Option<PingRun>,
    /// Automatic reconnection after the connection dropped.
    retry: Retry,
}

impl Session {
    /// A tab with the local command prompt.
    pub fn local(id: u64, cols: u16, rows: u16, setup: &TermSetup) -> Self {
        let mut session = Self::blank(id, cols, rows, Charset::Utf8, setup);
        // The start screen over the terminal explains the tab (in the UI font: Hangul in the
        // terminal grid would be spread over two cells a letter).
        session.start_screen = true;
        session.prompt();
        session
    }

    /// A new tab connecting right away.
    pub fn connect(id: u64, spec: SessionSpec, net: &NetRuntime, waker: Waker, setup: &TermSetup) -> Self {
        let mut session = Self::blank(id, spec.params.cols, spec.params.rows, spec.charset, setup);
        session.start(spec, net, waker);
        session
    }

    fn blank(id: u64, cols: u16, rows: u16, charset: Charset, setup: &TermSetup) -> Self {
        let mut terminal = Terminal::new(cols.into(), rows.into(), charset, setup.scrollback);
        terminal.set_palette(setup.palette.clone());
        Self {
            id,
            charset,
            name: None,
            terminal,
            state: SessionState::Local,
            remote_title: None,
            host_key: None,
            auth: None,
            preedit: String::new(),
            blink_since: 0.0,
            scroll_accum: 0.0,
            clipboard_store: None,
            pending_paste: None,
            click: ClickState::default(),
            mouse: MouseReport::default(),
            sftp: None,
            search: None,
            in_broadcast: true,
            tab_color: None,
            window: crate::app::MAIN_WINDOW,
            rdp: RdpScreen::default(),
            sftp_pending: false,
            sftp_start: None,
            shell_dir_request: None,
            sftp_error: None,
            log_plan: None,
            login_script: None,
            site: None,
            connected_since: None,
            start_screen: false,
            profile: None,
            save_on_login: None,
            login: None,
            remote: None,
            console: LineEditor::default(),
            cwd: local_fs::home(),
            requests: Vec::new(),
            rx_bytes: 0,
            tx_bytes: 0,
            zmodem_detector: zmodem::Detector::default(),
            zmodem: None,
            zmodem_dir: PathBuf::new(),
            zmodem_ask: false,
            zmodem_pick: None,
            zmodem_question: false,
            zmodem_up: None,
            pending_zmodem_upload: None,
            pending_sftp_upload: Vec::new(),
            macro_run: None,
            after_connect: None,
            after_connect_pending: false,
            upload_question: false,
            ping: None,
            retry: Retry::Off,
        }
    }

    /// Connects this tab (from the prompt, or as a new tab), keeping the screen contents.
    pub fn start(&mut self, spec: SessionSpec, net: &NetRuntime, waker: Waker) {
        self.start_screen = false;
        let SessionSpec { mut params, charset, name, log, login, site, tab_color, profile, after_connect } = spec;
        if let Some(remote) = &self.remote {
            remote.handle.close();
        }
        self.ping = None;
        self.leave_prompt();
        self.end_zmodem();
        // A log belongs to one connection: the new one follows its own profile's setting.
        self.stop_log();
        params.cols = self.terminal.cols() as u16;
        params.rows = self.terminal.rows() as u16;
        self.charset = charset;
        self.terminal.set_charset(charset);
        self.name = name;
        self.remote_title = None;
        self.host_key = None;
        self.auth = None;
        self.forget_sftp();
        self.requests.clear();
        self.log_plan = log.clone();
        self.login = login.clone().map(LoginRunner::new);
        self.login_script = login;
        self.macro_run = None;
        self.after_connect_pending = after_connect.is_some();
        self.after_connect = after_connect;
        self.site = site;
        self.tab_color = tab_color;
        self.profile = profile;
        self.save_on_login = None;
        self.rx_bytes = 0;
        self.tx_bytes = 0;
        // An RDP desktop that follows the tab starts at the tab's size (when it is known).
        if self.rdp.view_px.0 > 0 {
            params.desktop = self.rdp.view_px;
        }
        self.rdp.reset();
        let handle = net.connect(params.clone(), waker);
        let signals = (params.serial.dtr, params.serial.rts);
        self.remote = Some(Remote { params, handle, signals });
        self.state = SessionState::Connecting;
        let target = self.target();
        self.terminal.feed_local(&tr!("session.connecting", target = target));
        if let Some(plan) = log {
            let path = logging::new_log_path(&plan.dir, &self.tab_title());
            self.start_log(&path, plan.mode);
        }
    }

    /// The site's label ("운영"), if it has one.
    pub fn site_label(&self) -> Option<&str> {
        self.profile.as_ref().map(|p| p.tab_label.trim()).filter(|l| !l.is_empty())
    }

    /// Where input goes, to copy: `user@host:22`, `COM3`. `None` for a local tab.
    pub fn address(&self) -> Option<String> {
        let Remote { params: p, .. } = self.remote.as_ref()?;
        Some(match p.protocol {
            Protocol::Serial => p.serial.port.clone(),
            _ if p.username.is_empty() => format!("{}:{}", printable(&p.host), p.port),
            _ => format!("{}@{}:{}", printable(&p.username), printable(&p.host), p.port),
        })
    }

    /// The line above the terminal: `[PROD] · SSH · user@host:22 · Connected 12 min`. The
    /// encoding and the data counts are in the status bar, not repeated here (#148).
    pub fn connection_line(&self) -> Option<String> {
        let Remote { params: p, .. } = self.remote.as_ref()?;
        let state = match self.state {
            SessionState::Connected => match self.connected_since {
                Some(since) => format!("{} {}", t!("common.connected"), elapsed(since.elapsed())),
                None => t!("common.connected").into(),
            },
            SessionState::Connecting => t!("common.connecting").into(),
            SessionState::Closed => t!("common.disconnected").into(),
            SessionState::Local => return None,
        };
        let mut parts = Vec::new();
        if let Some(label) = self.site_label() {
            parts.push(format!("[{label}]"));
        }
        parts.push(p.protocol.to_string());
        parts.push(self.address()?);
        if p.protocol == Protocol::Serial {
            parts.push(p.serial.line_summary());
        }
        parts.push(state);
        Some(parts.join(" · "))
    }

    /// `SSH host:22`, `Serial COM3 (9600 8N1)`.
    pub fn target(&self) -> String {
        let Some(Remote { params: p, .. }) = &self.remote else { return t!("session.local").into() };
        match p.protocol {
            Protocol::Serial => format!("Serial {} ({})", p.serial.port, p.serial.line_summary()),
            proto => format!("{proto} {}:{}", printable(&p.host), p.port),
        }
    }

    pub fn start_log(&mut self, path: &std::path::Path, mode: LogMode) {
        let title = self.tab_title();
        match self.terminal.start_log(path, mode, &title) {
            Ok(()) => self.notice(&tr!("session.logging_started", arg0 = path.display()), "90"),
            Err(e) => self.notice(&tr!("session.cannot_create_the_log_file", arg0 = path.display(), e = e), "31"),
        }
    }

    pub fn stop_log(&mut self) {
        if let Some(path) = self.terminal.stop_log() {
            self.notice(&tr!("session.logging_stopped", arg0 = path.display()), "90");
        }
    }

    pub fn is_logging(&self) -> bool {
        self.terminal.log().is_some()
    }

    fn protocol(&self) -> Option<Protocol> {
        self.remote.as_ref().map(|r| r.params.protocol)
    }

    pub fn is_rdp(&self) -> bool {
        self.protocol() == Some(Protocol::Rdp)
    }

    /// The remote desktop is up and has a picture (before that, the terminal shows progress).
    pub fn shows_rdp(&self) -> bool {
        self.is_rdp() && self.state == SessionState::Connected && self.rdp.has_picture()
    }

    /// The RDP desktop follows the size of the tab.
    pub fn rdp_fits_tab(&self) -> bool {
        self.remote.as_ref().is_some_and(|r| r.params.rdp.fits_tab())
    }

    /// The part of the remote desktop that changed since the last call.
    pub fn take_rdp_frame(&self) -> Option<playterm_net::RdpFrame> {
        self.remote.as_ref()?.handle.take_frame()
    }

    /// Releases keys and buttons held on the remote desktop (the tab is not shown).
    pub fn release_rdp_input(&mut self) {
        let inputs = self.rdp.release_all();
        self.send_rdp(inputs);
    }

    /// Keyboard and mouse for the remote desktop.
    pub fn send_rdp(&mut self, inputs: Vec<playterm_net::RdpInput>) {
        if !inputs.is_empty()
            && self.state == SessionState::Connected
            && let Some(remote) = &self.remote
        {
            remote.handle.send_rdp(inputs);
        }
    }

    pub fn can_break(&self) -> bool {
        self.state == SessionState::Connected && matches!(self.protocol(), Some(Protocol::Serial | Protocol::Telnet | Protocol::TelnetTls))
    }

    /// DTR and RTS of a connected serial tab; RTS is `None` while hardware flow control owns it.
    pub fn serial_signals(&self) -> Option<(bool, Option<bool>)> {
        let remote = self.remote.as_ref().filter(|r| r.params.protocol == Protocol::Serial && self.state == SessionState::Connected)?;
        let (dtr, rts) = remote.signals;
        Some((dtr, remote.params.serial.controls_rts().then_some(rts)))
    }

    /// Turns DTR (`rts` false) or RTS over on a connected serial tab.
    pub fn toggle_serial_signal(&mut self, rts: bool) {
        let Some((_, rts_owned)) = self.serial_signals() else { return };
        if rts && rts_owned.is_none() {
            return;
        }
        let Some(remote) = &mut self.remote else { return };
        if rts {
            remote.signals.1 = !remote.signals.1;
            remote.handle.set_serial_signals(None, Some(remote.signals.1));
        } else {
            remote.signals.0 = !remote.signals.0;
            remote.handle.set_serial_signals(Some(remote.signals.0), None);
        }
    }

    pub fn send_break(&mut self) {
        if self.can_break()
            && let Some(remote) = &self.remote
        {
            remote.handle.send_break();
        }
    }

    /// Whether the tab was ever connected (and so can reconnect or be duplicated).
    pub fn has_target(&self) -> bool {
        self.remote.is_some()
    }

    /// Starts a fresh connection with the same parameters, keeping the screen contents.
    pub fn reconnect(&mut self, net: &NetRuntime, waker: Waker) {
        let Some(remote) = &mut self.remote else { return };
        remote.handle.close();
        remote.params.cols = self.terminal.cols() as u16;
        remote.params.rows = self.terminal.rows() as u16;
        if self.rdp.view_px.0 > 0 {
            remote.params.desktop = self.rdp.view_px;
        }
        self.rdp.reset();
        remote.handle = net.connect(remote.params.clone(), waker);
        self.ping = None;
        self.leave_prompt();
        self.end_zmodem();
        // SFTP ran over the old connection (its `Closed` is never read now that the handle is
        // replaced): the panel opens a new channel on the new one.
        if self.sftp.as_ref().is_some_and(|b| b.has_running_transfers()) {
            self.notice(t!("session.reconnected_the_sftp_transfers_in_progress_stopped"), "31");
        }
        self.forget_sftp();
        let target = self.target();
        self.terminal.feed_local(&tr!("session.reconnecting", target = target));
        self.state = SessionState::Connecting;
        self.host_key = None;
        self.auth = None;
        self.requests.clear();
        self.login = self.login_script.clone().map(LoginRunner::new);
        self.macro_run = None;
        self.after_connect_pending = self.after_connect.is_some();
        self.rx_bytes = 0;
        self.tx_bytes = 0;
        // A reconnect of the user's own starts over; an automatic one goes on counting.
        if !matches!(self.retry, Retry::Trying { .. }) {
            self.retry = Retry::Off;
        }
    }

    /// Moves the automatic reconnection of a dropped connection along: `attempts` is the
    /// most tries the settings allow, `None` when it is off. Reports what the app has to do.
    pub fn auto_reconnect(&mut self, attempts: Option<u32>, now: Instant) -> RetryStep {
        match (self.retry, attempts) {
            (Retry::Dropped { tries } | Retry::Waiting { tries, .. }, Some(max)) if tries >= max => {
                self.retry = Retry::Off;
                if tries > 0 {
                    self.retry_line(&tr!("session.auto_reconnect_gave_up", n = tries));
                }
                RetryStep::Idle
            }
            (Retry::Dropped { tries }, Some(max)) => {
                let wait = retry_delay(tries);
                self.retry = Retry::Waiting { tries, at: now + wait };
                self.retry_line(&tr!("session.auto_reconnect_waiting", max = max, n = tries + 1, secs = wait.as_secs()));
                RetryStep::Wait(now + wait)
            }
            (Retry::Waiting { tries, at }, Some(_)) if now >= at => {
                self.retry = Retry::Trying { tries: tries + 1 };
                RetryStep::Now
            }
            (Retry::Waiting { at, .. }, Some(_)) => RetryStep::Wait(at),
            // Turned off in the settings meanwhile.
            (Retry::Dropped { .. } | Retry::Waiting { .. }, None) => {
                self.retry = Retry::Off;
                RetryStep::Idle
            }
            _ => RetryStep::Idle,
        }
    }

    /// The connection ended; `reason` is the error, if it ended with one.
    fn closed(&mut self, reason: Option<String>) {
        if self.end_zmodem() {
            self.notice(t!("session.the_connection_closed_the_zmodem_transfer_stopped"), "31");
        }
        // Only a connection that was up and ended with an error is tried again
        // (not a logout, not a site that never answered), and so are the
        // failed tries after it.
        let was_up = self.connected_since.is_some();
        self.retry = match self.retry {
            Retry::Trying { tries } if reason.is_some() => Retry::Dropped { tries },
            Retry::Off if reason.is_some() && was_up => Retry::Dropped { tries: 0 },
            _ => Retry::Off,
        };
        self.state = SessionState::Closed;
        self.connected_since = None;
        self.rdp.reset();
        self.save_on_login = None;
        self.host_key = None;
        self.auth = None;
        self.forget_sftp();
        self.terminal.reset_modes();
        match reason {
            Some(reason) => self.notice(&tr!("session.disconnected", reason = reason), "31"),
            None => self.notice(t!("session.disconnected_2"), "90"),
        }
        self.terminal.feed_local(t!("session.reconnect_hint"));
        self.prompt();
    }

    /// Whether an automatic reconnection is waiting for its time.
    pub fn reconnect_pending(&self) -> bool {
        matches!(self.retry, Retry::Dropped { .. } | Retry::Waiting { .. })
    }

    /// Stops a waiting automatic reconnection (a key was pressed in the tab).
    fn stop_retry(&mut self) {
        if self.reconnect_pending() {
            self.retry = Retry::Off;
            self.retry_line(t!("session.auto_reconnect_stopped"));
        }
    }

    /// A gray line above the prompt of a closed tab.
    fn retry_line(&mut self, text: &str) {
        self.leave_prompt();
        self.terminal.feed_local(&format!("\x1b[90m{}\x1b[0m\r\n", printable(text)));
        self.prompt();
    }

    /// Whether this tab's site saves its password but the tab has none (the saved passwords
    /// were not open when it connected).
    pub fn lacks_saved_password(&self) -> bool {
        self.profile.as_ref().is_some_and(|p| p.save_password) && self.remote.as_ref().is_some_and(|r| r.params.password.is_none())
    }

    /// Gives the tab its saved password (the saved passwords were opened to reconnect).
    pub fn restore_password(&mut self, password: playterm_net::Password) {
        if let Some(script) = &mut self.login_script {
            script.password = Some(password.clone().into_zeroizing());
        }
        if let Some(remote) = &mut self.remote {
            remote.params.password = Some(password);
        }
    }

    /// What this tab is connected with; `None` for a tab that never connected.
    pub fn spec(&self) -> Option<SessionSpec> {
        Some(SessionSpec {
            params: self.remote.as_ref()?.params.clone(),
            charset: self.charset,
            name: self.name.clone(),
            log: self.log_plan.clone(),
            login: self.login_script.clone(),
            site: self.site.clone(),
            tab_color: self.tab_color,
            profile: self.profile.clone(),
            after_connect: self.after_connect.clone(),
        })
    }

    /// The profile this tab's connection was opened from; `None` for a local prompt.
    pub fn profile(&self) -> Option<&SessionProfile> {
        self.profile.as_deref()
    }

    /// Saved site this tab's connection was opened from.
    pub fn site(&self) -> Option<&str> {
        self.site.as_deref()
    }

    /// Remembers (or forgets, with `None`) a password to save once the login succeeds.
    pub fn save_password_on_login(&mut self, password: Option<Zeroizing<String>>) {
        self.save_on_login = password;
    }

    /// The site and password to save, once the connection is up.
    pub fn take_password_to_save(&mut self) -> Option<(String, Zeroizing<String>)> {
        if self.state != SessionState::Connected {
            return None;
        }
        let password = self.save_on_login.take()?;
        Some((self.site.clone()?, password))
    }

    /// Connects again as another user (the user name was mistyped), with `password` if one was
    /// typed for them.
    pub fn relogin(&mut self, user: String, password: Option<playterm_net::Password>, net: &NetRuntime, waker: Waker) {
        let Some(remote) = &mut self.remote else { return };
        remote.params.username = user.clone();
        remote.params.password = password;
        if let Some(script) = &mut self.login_script {
            script.user = user;
        }
        self.reconnect(net, waker);
    }

    /// The tabs' titles as the tab bar shows them: a title several tabs have gets a number from
    /// the second one on (`Local`, `Local 2`, `web01 2`), so they can be told apart (#150).
    pub fn numbered_titles(sessions: &[Session]) -> Vec<String> {
        let titles: Vec<String> = sessions.iter().map(Session::tab_title).collect();
        let mut seen: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
        titles
            .iter()
            .map(|title| {
                let n = seen.entry(title.as_str()).or_insert(0);
                *n += 1;
                if *n == 1 { title.clone() } else { format!("{title} {n}") }
            })
            .collect()
    }

    pub fn tab_title(&self) -> String {
        if let Some(name) = &self.name {
            return name.clone();
        }
        let Some(Remote { params, .. }) = &self.remote else { return t!("session.local").into() };
        match &self.remote_title {
            Some(t) if !t.is_empty() => t.clone(),
            _ if params.username.is_empty() => params.host.clone(),
            _ => format!("{}@{}", params.username, params.host),
        }
    }

    /// [`poll_for`](Self::poll_for) with a whole frame's time, as a tab alone in the window.
    #[cfg(test)]
    pub fn poll(&mut self, downloads: &Path, ask: bool) -> bool {
        self.poll_for(downloads, ask, POLL_TIME_BUDGET)
    }

    /// Processes pending network and terminal events, spending at most `budget` on received
    /// output; a ZMODEM download saves into `downloads`, or with `ask` into the folder the user
    /// picks (see [`Session::take_zmodem_question`]). Returns `true` if anything changed.
    pub fn poll_for(&mut self, downloads: &Path, ask: bool, budget: Duration) -> bool {
        if self.zmodem_dir != downloads {
            self.zmodem_dir = downloads.to_owned();
        }
        self.zmodem_ask = ask;
        let mut changed = false;
        changed |= self.ping_output();
        // A quiet ZMODEM sender is reminded, and given up after a while.
        if let Some(run) = &mut self.zmodem {
            let reply = run.download.tick(Instant::now());
            changed |= !reply.is_empty() || run.download.outcome().is_some();
            self.send_raw(reply);
            self.zmodem_show();
        }
        // The site's macro, once connected and the automatic login is through.
        if self.after_connect_pending && self.state == SessionState::Connected && self.login.is_none() {
            self.after_connect_pending = false;
            if let Some((name, steps)) = self.after_connect.clone() {
                self.run_macro(&name, steps);
                changed = true;
            }
        }
        changed |= self.macro_step();
        if let Some(run) = &mut self.zmodem_up {
            let reply = run.upload.tick(Instant::now());
            changed |= !reply.is_empty() || run.upload.outcome().is_some();
            self.send_raw(reply);
            self.upload_show();
        }
        if self.pending_zmodem_upload.as_ref().is_some_and(|p| p.started_at.elapsed() >= PENDING_ZMODEM_TIMEOUT) {
            self.pending_zmodem_upload = None;
        }
        // The SFTP browser's "terminal's folder" button.
        if self.sftp.as_mut().is_some_and(|b| std::mem::take(&mut b.follow_requested)) {
            self.follow_shell_dir(true);
        }
        // The first picture of an RDP connection (the view takes later changes itself).
        if !self.rdp.has_picture()
            && let Some(frame) = self.remote.as_ref().and_then(|r| r.handle.take_frame())
        {
            self.rdp.pending = Some(frame);
            changed = true;
        }
        // A flood of output is drawn over several frames, so the window keeps answering: each
        // frame takes events for a while, then asks for the next frame to go on.
        let started = Instant::now();
        loop {
            if started.elapsed() >= budget {
                if let Some(remote) = &self.remote {
                    remote.handle.wake();
                }
                break;
            }
            let Some(event) = self.remote.as_ref().and_then(|r| r.handle.try_recv()) else { break };
            changed = true;
            match event {
                SessionEvent::Connected => {
                    self.state = SessionState::Connected;
                    self.connected_since = Some(Instant::now());
                    if self.retry != Retry::Never {
                        self.retry = Retry::Off;
                    }
                }
                SessionEvent::Data(bytes) => {
                    self.rx_bytes += bytes.len() as u64;
                    self.output(&bytes);
                }
                SessionEvent::Notice(text) => self.notice(&text, "33"),
                SessionEvent::HostKeyCheck(check) => {
                    // A question for the user: no more tries by themselves.
                    self.retry = Retry::Off;
                    self.host_key = Some(check);
                }
                SessionEvent::AuthPrompt(prompt) => {
                    self.retry = Retry::Off;
                    let answers = (0..prompt.fields.len()).map(|_| Zeroizing::new(String::new())).collect();
                    let user = prompt.user.clone().unwrap_or_default();
                    // Ticked already when it was ticked at the last (wrong) try, or when the site
                    // saves its password (then the saved one was wrong).
                    let save_password = self.save_on_login.is_some() || self.profile.as_ref().is_some_and(|p| p.save_password);
                    self.auth = Some(PendingAuth { prompt, answers, focus_requested: false, user, save_user: false, save_password });
                }
                SessionEvent::ShellDir(dir) => {
                    let asked = self.shell_dir_request.take().unwrap_or(false);
                    match (dir, &mut self.sftp) {
                        (Some(dir), Some(browser)) => browser.go_to(&dir),
                        (Some(dir), None) => self.sftp_start = Some(dir),
                        (None, Some(browser)) if asked => {
                            browser.set_status(t!("session.the_terminal_s_current_directory_is_not_known"), true)
                        }
                        _ => {}
                    }
                }
                SessionEvent::Sftp(result) => {
                    self.sftp_pending = false;
                    match result {
                        Ok(conn) => {
                            let mut browser = SftpBrowser::new(conn, self.sftp_start.take());
                            if !self.pending_sftp_upload.is_empty() {
                                browser.upload_paths(std::mem::take(&mut self.pending_sftp_upload));
                            }
                            self.sftp = Some(browser);
                        }
                        Err(e) => {
                            self.pending_sftp_upload.clear();
                            self.notice(&tr!("session.could_not_open_sftp", e = e), "31");
                            self.sftp_error = Some(e);
                        }
                    }
                }
                SessionEvent::Closed(reason) => self.closed(reason),
            }
        }

        for event in self.terminal.take_events() {
            changed = true;
            match event {
                TerminalEvent::Reply(bytes) => {
                    if let Some(remote) = &self.remote {
                        self.tx_bytes += bytes.len() as u64;
                        remote.handle.send(bytes);
                    }
                }
                TerminalEvent::Title(title) => self.remote_title = title,
                TerminalEvent::ClipboardStore(text) => self.clipboard_store = Some(text),
                TerminalEvent::LogFailed(e) => self.notice(&tr!("session.logging_failed_and_was_stopped", e = e), "31"),
                TerminalEvent::Bell => {}
            }
        }
        changed
    }

    /// Output of the remote side: onto the screen, or into a ZMODEM download.
    fn output(&mut self, bytes: &[u8]) {
        if let Some(run) = &mut self.zmodem {
            let reply = run.download.feed(bytes, Instant::now());
            self.send_raw(reply);
            self.zmodem_show();
            return;
        }
        if let Some(run) = &mut self.zmodem_up {
            let reply = run.upload.feed(bytes, Instant::now());
            self.send_raw(reply);
            self.upload_show();
            self.maybe_start_pending_zmodem_upload();
            return;
        }
        match self.zmodem_detector.scan(bytes) {
            None => {
                self.terminal.feed(bytes);
                self.auto_login(bytes.contains(&b'\n'));
                if let Some(run) = &mut self.macro_run {
                    run.output(&String::from_utf8_lossy(bytes));
                    self.macro_step();
                }
            }
            Some(Start::Download { at, rest }) => {
                self.terminal.feed(&bytes[..at]);
                self.login = None;
                // The sender gives up when it is not answered for about 20 seconds, so the
                // download starts right away, into a staging folder while the folder is asked
                // for. (Not when the files of an earlier one still wait for their folder.)
                if self.zmodem_ask && self.zmodem_pick.is_none() {
                    let pick = ZmodemPick::new(self.id);
                    let staging = pick.staging.clone();
                    self.zmodem_pick = Some(pick);
                    self.zmodem_question = true;
                    let line = t!("session.zmodem_download_received_into_a_temporary_folder_while");
                    self.begin_zmodem(staging, &bytes[rest..], line);
                } else {
                    let dir = self.zmodem_dir.clone();
                    let line = tr!("session.zmodem_download_into_ctrl_c_cancels", arg0 = dir.display());
                    self.begin_zmodem(dir, &bytes[rest..], &line);
                }
            }
            Some(Start::Upload { at, rest }) => {
                // `rz` waits for files from us: if files were dropped onto the terminal, send
                // them automatically once `ZRINIT` is parsed; otherwise ask the user to pick.
                self.terminal.feed(&bytes[..at]);
                self.login = None;
                let has_pending = self.pending_zmodem_upload.as_ref().is_some_and(|p| p.started_at.elapsed() < PENDING_ZMODEM_TIMEOUT);
                if !has_pending {
                    self.pending_zmodem_upload = None;
                    let line = t!("session.zmodem_upload_choose_the_files_to_send_ctrl");
                    self.terminal.feed_local(&format!("\r\n\x1b[36m[{}]\x1b[0m\r\n", printable(line)));
                } else {
                    self.terminal.feed_local("\r\n");
                }
                let (upload, reply) = zmodem::Upload::begin(&bytes[rest..], Instant::now());
                self.zmodem_up = Some(UploadRun { upload, listed: 0, drawn: None });
                self.upload_question = !has_pending;
                self.send_raw(reply);
                self.upload_show();
                self.maybe_start_pending_zmodem_upload();
            }
        }
    }

    /// Starts receiving into `dir`, with the output after the sender's first header; `line`
    /// tells the user.
    fn begin_zmodem(&mut self, dir: PathBuf, rest: &[u8], line: &str) {
        self.terminal.feed_local(&format!("\r\n\x1b[36m[{}]\x1b[0m\r\n", printable(line)));
        let (download, reply) = zmodem::Download::begin(dir, rest, Instant::now());
        self.zmodem = Some(ZmodemRun { download, listed: 0, drawn: None, silent: false });
        self.send_raw(reply);
        self.zmodem_show();
    }

    /// Whether the app has to ask for the files of a ZMODEM upload that just started (once),
    /// and answer with [`Session::zmodem_files_chosen`].
    pub fn take_upload_question(&mut self) -> bool {
        std::mem::take(&mut self.upload_question)
    }

    /// Whether a ZMODEM transfer is already active in a way that prevents starting a dropped upload.
    pub fn zmodem_busy_for_drop(&self) -> bool {
        self.zmodem.is_some() || self.zmodem_up.as_ref().is_some_and(|r| !r.upload.choosing())
    }

    /// Sends dropped files via ZMODEM (`rz`): if `rz` is already waiting for files on the remote
    /// side they are sent right away; otherwise `rz` is typed into the terminal and the files are
    /// sent as soon as `ZRINIT` arrives.
    pub fn start_zmodem_drop_upload(&mut self, paths: Vec<PathBuf>) {
        let files: Vec<PathBuf> = paths.into_iter().filter(|p| p.is_file()).collect();
        if files.is_empty() || self.zmodem_busy_for_drop() || self.state != SessionState::Connected || self.is_rdp() {
            return;
        }
        if self.zmodem_up.as_ref().is_some_and(|r| r.upload.choosing()) {
            self.upload_question = false;
            self.pending_zmodem_upload = Some(PendingZmodemUpload { files, started_at: Instant::now() });
            self.maybe_start_pending_zmodem_upload();
            return;
        }
        self.pending_zmodem_upload = Some(PendingZmodemUpload { files, started_at: Instant::now() });
        self.send_bytes(b"rz\r".to_vec());
    }

    fn maybe_start_pending_zmodem_upload(&mut self) {
        if !self.zmodem_up.as_ref().is_some_and(|r| r.upload.ready()) {
            return;
        }
        let Some(pending) = self.pending_zmodem_upload.take() else { return };
        if pending.started_at.elapsed() >= PENDING_ZMODEM_TIMEOUT {
            return;
        }
        self.upload_question = false;
        self.zmodem_files_chosen(Some(pending.files));
    }

    /// The files the user picked for the ZMODEM upload; none (or `None`) cancels it.
    pub fn zmodem_files_chosen(&mut self, files: Option<Vec<PathBuf>>) {
        let Some(run) = &mut self.zmodem_up else { return };
        if !run.upload.choosing() {
            return;
        }
        let files = files.unwrap_or_default();
        if !files.is_empty() {
            let count = files.len();
            self.terminal.feed_local(&format!("\x1b[36m[{}]\x1b[0m\r\n", printable(&tr!("session.zmodem_sending_file_s", count = count))));
        }
        let Some(run) = &mut self.zmodem_up else { return };
        let reply = run.upload.choose(files, Instant::now());
        self.send_raw(reply);
        self.upload_show();
    }

    /// Shows how the ZMODEM upload goes (each file done, the file being sent) and wraps it up
    /// when it is over.
    fn upload_show(&mut self) {
        let Some(run) = &mut self.zmodem_up else { return };
        let mut text = String::new();
        for sent in &run.upload.sent()[run.listed..] {
            let (mark, path) = match sent {
                zmodem::Sent::Done(path) => ("\x1b[32m✓\x1b[0m", path),
                zmodem::Sent::Skipped(path) => ("\x1b[33m–\x1b[0m", path),
            };
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let note = match sent {
                zmodem::Sent::Done(path) => human_size(std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)),
                zmodem::Sent::Skipped(_) => t!("session.skipped_by_the_server").into(),
            };
            text += &format!("\r\x1b[K  {mark} {} ({note})\r\n", printable(&name));
            run.drawn = None;
        }
        run.listed = run.upload.sent().len();
        if let Some(outcome) = run.upload.outcome().cloned() {
            let done = run.upload.sent().iter().filter(|s| matches!(s, zmodem::Sent::Done(_))).count();
            let rest = run.upload.take_passthrough();
            self.zmodem_up = None;
            self.upload_question = false;
            self.terminal.feed_local(&format!("{text}\r\x1b[K"));
            match outcome {
                Outcome::Finished => self.notice(&tr!("session.zmodem_upload_done_file_s", done = done), "32"),
                Outcome::Cancelled => self.notice(&tr!("session.zmodem_upload_cancelled_file_s_sent_completely", done = done), "33"),
                Outcome::Failed(e) => self.notice(&tr!("session.zmodem_upload_failed", e = e), "31"),
            }
            if !rest.is_empty() {
                self.output(&rest);
            }
            return;
        }
        let now = Instant::now();
        if let Some(p) = run.upload.progress()
            && run.drawn.is_none_or(|at| now.duration_since(at) >= ZMODEM_REDRAW)
        {
            run.drawn = Some(now);
            let size = p.size.unwrap_or(0);
            let amount = if size > 0 {
                format!("{} / {} ({}%)", human_size(p.received), human_size(size), (p.received.min(size) * 100) / size)
            } else {
                human_size(p.received)
            };
            text += &format!("\r\x1b[K  ↑ {}  {amount}", printable(p.name));
        }
        if !text.is_empty() {
            self.terminal.feed_local(&text);
        }
    }

    /// Whether the app has to ask for the folder of a ZMODEM download that just started (once),
    /// and answer with [`Session::zmodem_folder_chosen`].
    pub fn take_zmodem_question(&mut self) -> bool {
        std::mem::take(&mut self.zmodem_question)
    }

    /// The folder the user picked for the ZMODEM download asked about, or `None` (cancelled):
    /// the download is cancelled then and what it received deleted.
    pub fn zmodem_folder_chosen(&mut self, dir: Option<PathBuf>) {
        let Some(pick) = &mut self.zmodem_pick else { return };
        let running = pick.ended.is_none();
        match dir {
            Some(dir) if running => {
                let line = tr!("session.zmodem_the_files_go_to_when_the_download", arg0 = dir.display());
                pick.chosen = Some(dir);
                // Below the progress line, which goes on.
                self.terminal.feed_local(&format!("\r\x1b[K\x1b[36m[{}]\x1b[0m\r\n", printable(&line)));
                if let Some(run) = &mut self.zmodem {
                    run.drawn = None;
                }
                self.zmodem_show();
            }
            Some(dir) => self.zmodem_move(&dir),
            None => {
                let pick = self.zmodem_pick.take();
                if running && let Some(run) = &mut self.zmodem {
                    // It goes on until what the sender had sent is dropped; its end says nothing.
                    let reply = run.download.cancel(Instant::now());
                    run.silent = true;
                    self.send_raw(reply);
                    self.terminal.feed_local("\r\x1b[K");
                }
                drop(pick);
                self.notice(
                    if running {
                        t!("session.no_folder_was_chosen_the_zmodem_download_was")
                    } else {
                        t!("session.no_folder_was_chosen_the_files_received_with")
                    },
                    "33",
                );
            }
        }
    }

    /// The transfer of the download asked about is over: its files move now if the folder is
    /// known, or wait for it.
    fn zmodem_pick_ended(&mut self, files: Vec<PathBuf>, outcome: Outcome) {
        let Some(pick) = &mut self.zmodem_pick else { return };
        let chosen = pick.chosen.clone();
        let count = files.len();
        if count == 0 {
            self.zmodem_pick = None;
            match outcome {
                Outcome::Finished => self.notice(t!("session.zmodem_download_done_no_files_were_received"), "32"),
                outcome => self.zmodem_notice(&outcome, 0, Path::new("")),
            }
            return;
        }
        pick.ended = Some((files, outcome.clone()));
        if let Some(dir) = chosen {
            self.zmodem_move(&dir);
            return;
        }
        let wait = t!("session.they_move_to_the_folder_you_choose");
        match outcome {
            Outcome::Finished => self.notice(&tr!("session.zmodem_download_done_file_s", count = count, wait = wait), "36"),
            Outcome::Cancelled => {
                self.notice(&tr!("session.zmodem_download_cancelled_file_s_received_completely", count = count, wait = wait), "33")
            }
            Outcome::Failed(e) => {
                self.notice(&tr!("session.zmodem_download_failed_file_s_received_completely", count = count, e = e, wait = wait), "31")
            }
        }
    }

    /// Moves the files of the finished download asked about into `dir`.
    fn zmodem_move(&mut self, dir: &Path) {
        let Some(mut pick) = self.zmodem_pick.take() else { return };
        let Some((files, outcome)) = pick.ended.take() else { return };
        let mut failed = Vec::new();
        for file in &files {
            if let Err(e) = zmodem::move_into(file, dir) {
                let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                failed.push(format!("{name}: {e}"));
            }
        }
        self.zmodem_notice(&outcome, files.len() - failed.len(), dir);
        if !failed.is_empty() {
            pick.keep = true;
            let (staging, failed) = (pick.staging.display(), failed.join(", "));
            self.notice(&tr!("session.files_that_could_not_be_moved_are_left", failed = failed, staging = staging), "31");
        }
    }

    /// How a ZMODEM download ended, with `saved` files in `dir`.
    fn zmodem_notice(&mut self, outcome: &Outcome, saved: usize, dir: &Path) {
        let dir = dir.display();
        match outcome {
            Outcome::Finished => self.notice(&tr!("session.zmodem_download_done_file_s_saved_in", dir = dir, saved = saved), "32"),
            Outcome::Cancelled => self.notice(&tr!("session.zmodem_download_cancelled_file_s_received_completely_2", saved = saved), "33"),
            Outcome::Failed(e) => self.notice(&tr!("session.zmodem_download_failed", e = e), "31"),
        }
    }

    /// Whether a ZMODEM download is running (it needs regular [`Session::poll`]s).
    pub fn in_zmodem(&self) -> bool {
        self.zmodem.is_some() || self.zmodem_up.is_some()
    }

    /// Shows how the ZMODEM download goes (each saved file, the file being received) and wraps
    /// it up when it is over.
    fn zmodem_show(&mut self) {
        let Some(run) = &mut self.zmodem else { return };
        let mut text = String::new();
        for path in &run.download.saved()[run.listed..] {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
            text += &format!("\r\x1b[K  \x1b[32m✓\x1b[0m {} ({})\r\n", printable(&name), human_size(size));
            run.drawn = None;
        }
        run.listed = run.download.saved().len();
        if let Some(outcome) = run.download.outcome().cloned() {
            let saved = run.download.saved().to_vec();
            let dir = run.download.dir().to_owned();
            let rest = run.download.take_passthrough();
            let silent = run.silent;
            self.zmodem = None;
            self.terminal.feed_local(&format!("{text}\r\x1b[K"));
            if silent {
            } else if self.zmodem_pick.as_ref().is_some_and(|p| p.ended.is_none()) {
                self.zmodem_pick_ended(saved, outcome);
            } else {
                self.zmodem_notice(&outcome, saved.len(), &dir);
            }
            // What the server printed after the transfer (its prompt).
            if !rest.is_empty() {
                self.output(&rest);
            }
            return;
        }
        let now = Instant::now();
        if let Some(p) = run.download.progress()
            && run.drawn.is_none_or(|at| now.duration_since(at) >= ZMODEM_REDRAW)
        {
            run.drawn = Some(now);
            let amount = match p.size {
                Some(size) if size > 0 => {
                    format!("{} / {} ({}%)", human_size(p.received), human_size(size), (p.received.min(size) * 100) / size)
                }
                _ => human_size(p.received),
            };
            text += &format!("\r\x1b[K  {}  {amount}", printable(p.name));
        }
        if !text.is_empty() {
            self.terminal.feed_local(&text);
        }
    }

    /// Stops a ZMODEM download without a word (the connection is going away); its unfinished
    /// file is deleted. Returns whether one was running.
    fn end_zmodem(&mut self) -> bool {
        self.zmodem_detector = zmodem::Detector::default();
        self.upload_question = false;
        self.pending_zmodem_upload = None;
        let running = self.zmodem.take().is_some() | self.zmodem_up.take().is_some();
        // Files received completely still wait for their folder; a cut transfer is dropped.
        if self.zmodem_pick.as_ref().is_some_and(|p| p.ended.is_none()) {
            self.zmodem_pick = None;
        }
        running
    }

    /// Starts a macro in this tab (a running one stops).
    pub fn run_macro(&mut self, name: &str, steps: Vec<macros::Step>) {
        if macros::uses_password(&steps) {
            self.notice(&tr!("session.macro_automatic_run_stopped_the_password_may_be", name = name), "33");
            return;
        }
        self.run_macro_confirmed(name, steps);
    }

    /// The caller has confirmed the password echo warning, or this macro has no password.
    pub fn run_macro_confirmed(&mut self, name: &str, steps: Vec<macros::Step>) {
        if self.state != SessionState::Connected || self.remote.is_none() {
            return;
        }
        // The prompt already on the screen counts for a first @wait (read before the notice
        // below moves the cursor).
        let prompt = self.terminal.cursor_line_text();
        let line = tr!("session.macro_running_press_a_key_to_stop", name = name);
        self.notice(&line, "36");
        let mut run = MacroRun::new(name.to_owned(), steps);
        run.output(&prompt);
        self.macro_run = Some(run);
        self.macro_step();
    }

    /// The name of the macro running in this tab.
    pub fn macro_name(&self) -> Option<&str> {
        self.macro_run.as_ref().map(|r| r.name.as_str())
    }

    /// When the running macro next has something to do by itself.
    pub fn macro_wake(&self) -> Option<Instant> {
        self.macro_run.as_ref().and_then(MacroRun::wake_at)
    }

    /// Stops the running macro (the user typed, or chose Stop).
    pub fn stop_macro(&mut self) {
        if let Some(run) = self.macro_run.take() {
            self.notice(&tr!("session.macro_stopped", arg0 = run.name), "33");
        }
    }

    pub fn macro_target_label(&self) -> String {
        let Some(remote) = &self.remote else { return self.tab_title() };
        let params = &remote.params;
        format!("{} — {}://{}@{}:{}", self.tab_title(), params.protocol, params.username, params.host, params.port)
    }

    /// Lets the running macro go on: types its next lines, reports its end. Returns whether
    /// anything changed.
    fn macro_step(&mut self) -> bool {
        let Some(run) = &mut self.macro_run else { return false };
        if self.state != SessionState::Connected || self.zmodem.is_some() || self.zmodem_up.is_some() {
            if self.state != SessionState::Connected {
                self.macro_run = None;
                return true;
            }
            return false;
        }
        let actions = run.step(Instant::now());
        let name = run.name.clone();
        let changed = !actions.is_empty();
        for action in actions {
            match action {
                macros::Action::Send(text) => {
                    let Some(remote) = &self.remote else { continue };
                    // {user} and {password}: this connection's (the site's saved password, or
                    // the one typed at the prompt). Never shown, never in the macro's file.
                    let password = remote
                        .params
                        .password
                        .as_deref()
                        .or_else(|| self.login_script.as_ref().and_then(|l| l.password.as_deref().map(String::as_str)));
                    let Some(text) = macros::expand(&text, &remote.params.username, password) else {
                        self.macro_run = None;
                        self.notice(&tr!("session.macro_stopped_no_password_for_none_saved_or", name = name), "31");
                        return true;
                    };
                    let bytes = Zeroizing::new(self.terminal.encode_input(&text));
                    self.tx_bytes += bytes.len() as u64;
                    remote.handle.send(bytes.to_vec());
                }
                macros::Action::Done => {
                    self.macro_run = None;
                    self.notice(&tr!("session.macro_done", name = name), "32");
                }
                macros::Action::Failed(why) => {
                    self.macro_run = None;
                    self.notice(&tr!("session.macro_stopped_2", name = name, why = why), "31");
                }
            }
        }
        changed
    }

    /// Whether `text` is on the screen or in the scrollback (tests).
    #[cfg(test)]
    pub fn screen_contains(&mut self, text: &str) -> bool {
        let mut search = playterm_term::TextSearch::new(text).expect("search text");
        !self.terminal.all_matches(&mut search, 1).is_empty()
    }

    /// Protocol bytes (not typed input) for the remote side.
    fn send_raw(&mut self, bytes: Vec<u8>) {
        if bytes.is_empty() {
            return;
        }
        if let Some(remote) = &self.remote {
            self.tx_bytes += bytes.len() as u64;
            remote.handle.send(bytes);
        }
    }

    /// Answers the prompt the output now ends at, if it is the next login step.
    fn auto_login(&mut self, newline: bool) {
        let Some(runner) = &mut self.login else { return };
        let action = runner.on_output(newline, &self.terminal.cursor_line_text(), std::time::Instant::now());
        if runner.done() {
            self.login = None;
        }
        match action {
            Some(LoginAction::Send(text)) => {
                if let Some(remote) = &self.remote {
                    let bytes = self.terminal.encode_input(&text);
                    self.tx_bytes += bytes.len() as u64;
                    remote.handle.send(bytes);
                }
            }
            Some(LoginAction::Stop(message)) => self.notice(&message, "33"),
            None => {}
        }
    }

    /// Writes a local status line into the terminal, in the given SGR color. The text can come
    /// from a server (an SSH banner, an error message): its control characters are shown, not
    /// run, so it cannot set the clipboard or title or draw fake status lines.
    fn notice(&mut self, text: &str, sgr: &str) {
        let body = printable(text.trim_end()).replace('\n', "\r\n");
        self.terminal.feed_local(&format!("\r\n\x1b[{sgr}m[{body}]\x1b[0m\r\n"));
    }

    /// Whether keyboard input goes to the local prompt.
    pub fn in_console(&self) -> bool {
        matches!(self.state, SessionState::Local | SessionState::Closed)
    }

    /// Key presses and other control input (already encoded).
    pub fn send_bytes(&mut self, bytes: Vec<u8>) {
        self.send_input(bytes, false);
    }

    /// Typed input, or pasted text (`paste`: sent with the site's paste delay).
    fn send_input(&mut self, bytes: Vec<u8>, paste: bool) {
        if bytes.is_empty() {
            return;
        }
        self.start_screen = false;
        // Connecting has no remote shell to interrupt yet. Cancel the background
        // attempt instead of ignoring Ctrl+C until the connection timeout expires.
        if self.state == SessionState::Connecting && bytes == [0x03] {
            self.close();
            return;
        }
        // Typing takes over from a running macro (focus and mouse reports are not typing).
        if !(bytes == b"\x1b[I" || bytes == b"\x1b[O" || bytes.starts_with(b"\x1b[<") || bytes.starts_with(b"\x1b[M")) {
            self.stop_macro();
        }
        if bytes.contains(&0x03) {
            self.pending_zmodem_upload = None;
        }
        // During a ZMODEM download typing does not reach the server; Ctrl+C, Ctrl+X or Esc
        // cancel the download.
        if let Some(run) = &mut self.zmodem {
            if bytes.contains(&0x03) || bytes.contains(&0x18) || bytes == [0x1b] {
                let reply = run.download.cancel(Instant::now());
                self.send_raw(reply);
                self.zmodem_show();
            }
            return;
        }
        if let Some(run) = &mut self.zmodem_up {
            if bytes.contains(&0x03) || bytes.contains(&0x18) || bytes == [0x1b] {
                let reply = run.upload.cancel(Instant::now());
                self.send_raw(reply);
                self.upload_show();
            }
            return;
        }
        // Any input of the user's own ends a pending automatic login, except Enter, which
        // wakes up consoles that only show their prompt then.
        if bytes == b"\r" {
            if let Some(login) = &mut self.login {
                login.extend(std::time::Instant::now());
            }
        } else {
            self.login = None;
        }
        if self.in_console() {
            self.console_key(&bytes);
            return;
        }
        if self.state == SessionState::Connected
            && let Some(remote) = &self.remote
        {
            self.terminal.scroll_to_bottom();
            self.terminal.clear_selection();
            if remote.params.protocol == Protocol::Serial && remote.params.serial.local_echo {
                let echo = local_echo(&bytes);
                if !echo.is_empty() {
                    self.terminal.feed(&echo);
                }
            }
            self.tx_bytes += bytes.len() as u64;
            if paste {
                remote.handle.paste(bytes);
            } else {
                remote.handle.send(bytes);
            }
        }
    }

    /// The encoding setting (`Auto` while detecting).
    pub fn charset(&self) -> Charset {
        self.charset
    }

    /// Whether the encoding can be changed here: a terminal connection, not an RDP desktop.
    pub fn can_change_charset(&self) -> bool {
        self.has_target() && !self.is_rdp()
    }

    /// Switches the encoding of the running session; `Charset::Auto` detects it again.
    pub fn set_charset(&mut self, charset: Charset) {
        self.charset = charset;
        self.terminal.set_charset(charset);
    }

    /// The encoding for the status bar: the setting, or what automatic detection found.
    pub fn charset_label(&self) -> String {
        match (self.charset, self.terminal.detected_charset()) {
            // "Detecting" only while output can still come in (#147).
            (Charset::Auto, None) if self.state == SessionState::Connected => t!("session.detecting_shown_as_utf_8").into(),
            (Charset::Auto, None) => t!("session.auto_utf_8").into(),
            (Charset::Auto, Some(found)) => tr!("session.auto_detected", found = found),
            (set, _) => set.to_string(),
        }
    }

    /// Typed or pasted text.
    pub fn send_text(&mut self, text: &str) {
        // Typing yourself takes over from an automatic login still waiting for its prompt.
        self.login = None;
        self.start_screen = false;
        if self.in_console() {
            self.console_text(text);
            return;
        }
        let bytes = self.terminal.encode_input(text);
        self.send_bytes(bytes);
    }

    /// Pasted text (already made ready by `paste_bytes`): like [`Session::send_text`], but
    /// sent with the site's paste delay.
    pub fn send_paste(&mut self, text: &str) {
        self.login = None;
        self.start_screen = false;
        if self.in_console() {
            self.console_text(text);
            return;
        }
        let bytes = self.terminal.encode_input(text);
        self.send_input(bytes, true);
    }

    pub fn resize(&mut self, cols: usize, rows: usize) {
        if self.terminal.resize(cols, rows)
            && let Some(remote) = &self.remote
        {
            remote.handle.resize(cols as u16, rows as u16);
        }
    }

    pub fn can_sftp(&self) -> bool {
        self.protocol() == Some(Protocol::Ssh) && self.state == SessionState::Connected
    }

    // -- local prompt ---------------------------------------------------------------------------

    /// Makes room for connection output: removes the prompt (and anything typed after it)
    /// when it is showing, or else starts a new line.
    fn leave_prompt(&mut self) {
        if self.in_console() {
            let mut out = String::new();
            self.console.set_width(self.terminal.cols());
            self.console.erase(&mut out);
            self.terminal.feed_local(&out);
        } else {
            self.terminal.feed_local("\r\n");
        }
    }

    /// Shows a fresh prompt line.
    pub fn prompt(&mut self) {
        self.console.set_width(self.terminal.cols());
        let folder = local_fs::display(&self.cwd);
        // Default colors (see `console::PROMPT`).
        self.console.set_prompt(format!("\x1b[1mplayterm\x1b[0m {folder}> "));
        let mut out = String::new();
        self.console.prompt(&mut out);
        self.terminal.feed_local(&out);
    }

    /// Prints command output (plain `\n` line breaks) above the prompt.
    pub fn print(&mut self, text: &str) {
        let mut body = text.replace("\r\n", "\n").replace('\n', "\r\n");
        if !body.ends_with("\r\n") {
            body.push_str("\r\n");
        }
        self.terminal.feed_local(&body);
    }

    fn console_text(&mut self, text: &str) {
        if !self.requests.is_empty() || self.ping.is_some() {
            return;
        }
        self.stop_retry();
        self.terminal.scroll_to_bottom();
        self.terminal.clear_selection();
        self.console.set_width(self.terminal.cols());
        let mut out = String::new();
        let lines = self.console.text(text, &mut out);
        self.terminal.feed_local(&out);
        for line in lines {
            // Once a command is handed to the app (it may connect), the rest of a paste is dropped.
            if !self.requests.is_empty() || !self.in_console() {
                break;
            }
            self.run_line(&line);
        }
    }

    fn console_key(&mut self, bytes: &[u8]) {
        // A running ping takes no input but Ctrl+C, which stops it.
        if self.ping.is_some() {
            if bytes.contains(&0x03) {
                self.terminal.feed_local("^C\r\n");
                self.end_ping();
            }
            return;
        }
        if !self.requests.is_empty() {
            return;
        }
        self.stop_retry();
        self.terminal.scroll_to_bottom();
        self.terminal.clear_selection();
        self.console.set_width(self.terminal.cols());
        let mut out = String::new();
        let result = self.console.key(bytes, &mut out);
        self.terminal.feed_local(&out);
        match result {
            KeyResult::None => {}
            KeyResult::Line(line) => self.run_line(&line),
            KeyResult::Clear => self.clear_screen(),
        }
    }

    fn clear_screen(&mut self) {
        self.terminal.feed_local("\x1b[H\x1b[2J");
        self.terminal.clear_scrollback();
        self.prompt();
    }

    fn run_line(&mut self, line: &str) {
        match console::parse(line) {
            Parsed::Empty => self.prompt(),
            Parsed::Help => {
                self.print(console::help());
                self.prompt();
            }
            Parsed::Clear => self.clear_screen(),
            Parsed::Ls(opts) => {
                match local_fs::list(&self.cwd, &opts, self.terminal.cols()) {
                    Ok(text) => self.print(&text),
                    Err(e) => self.print(&format!("\x1b[31m{e}\x1b[0m")),
                }
                self.prompt();
            }
            Parsed::Cd(dir) => {
                match local_fs::change_dir(&self.cwd, dir.as_deref()) {
                    Ok(dir) => self.cwd = dir,
                    Err(e) => self.print(&format!("\x1b[31m{e}\x1b[0m")),
                }
                self.prompt();
            }
            Parsed::Pwd => {
                let cwd = self.cwd.display().to_string();
                self.print(&cwd);
                self.prompt();
            }
            Parsed::Error(e) => {
                self.print(&format!("\x1b[31m{e}\x1b[0m"));
                self.prompt();
            }
            // The app answers with output and a new prompt, or connects.
            Parsed::Request(request) => self.requests.push(request),
        }
    }

    /// Starts `ping` at the prompt; its lines appear as the answers come (see `ping_output`).
    pub fn start_ping(&mut self, host: String, options: PingOptions, waker: Waker) {
        let size = options.size;
        let ping = Ping::start(host.clone(), options, waker);
        self.ping = Some(PingRun { ping, host, size, addr: None, stats: PingStats::default() });
    }

    /// Prints what the running ping reports. Returns whether anything came.
    fn ping_output(&mut self) -> bool {
        let Some(run) = &mut self.ping else { return false };
        let mut text = String::new();
        let mut ended = false;
        while let Some(event) = run.ping.try_recv() {
            run.stats.record(&event);
            match event {
                PingEvent::Start(addr) => {
                    run.addr = Some(addr);
                    let target = if run.host == addr.to_string() { run.host.clone() } else { format!("{} [{addr}]", run.host) };
                    let size = run.size;
                    text += &tr!("session.pinging_with_bytes_of_data_90m_ctrl_c", size = size, target = target);
                }
                PingEvent::Reply { from, bytes, time_ms, ttl } => {
                    let time = if time_ms == 0 { "<1ms".to_owned() } else { format!("={time_ms}ms") };
                    let ttl = ttl.map(|ttl| format!(" TTL={ttl}")).unwrap_or_default();
                    text += &tr!("session.reply_from_bytes_time", bytes = bytes, from = from, time = time, ttl = ttl);
                }
                PingEvent::TimedOut => {
                    text += &format!("\x1b[33m{}\x1b[0m\n", t!("session.request_timed_out"));
                }
                PingEvent::Failed { from, status } => {
                    let what = ping::status_text(status);
                    text += &match from {
                        Some(from) => tr!("session.ping_reply", from = from, what = what),
                        None => format!("\x1b[33m{what}\x1b[0m\n"),
                    };
                }
                PingEvent::Error(e) => {
                    text += &format!("\x1b[31m{}\x1b[0m\n", printable(&e));
                    ended = true;
                }
                PingEvent::Done => ended = true,
            }
        }
        let changed = !text.is_empty() || ended;
        if !text.is_empty() {
            self.print(text.trim_end_matches('\n'));
        }
        if ended {
            self.end_ping();
        }
        changed
    }

    /// Ends the ping (it finished, or Ctrl+C): prints its statistics and the prompt again.
    fn end_ping(&mut self) {
        let Some(run) = self.ping.take() else { return };
        let stats = &run.stats;
        if let Some(addr) = run.addr
            && stats.sent > 0
        {
            let (sent, received, lost, loss) = (stats.sent, stats.received, stats.lost(), stats.loss_percent());
            let mut text = tr!(
                "session.ping_statistics_for_packets_sent_received_lost_loss",
                addr = addr,
                loss = loss,
                lost = lost,
                received = received,
                sent = sent
            );
            if stats.received > 0 {
                let (min, max, average) = (stats.min_ms, stats.max_ms, stats.average_ms());
                text += &tr!("session.approximate_round_trip_times_in_milli_seconds_minimum", average = average, max = max, min = min);
            }
            self.print(&text);
        }
        drop(run);
        self.prompt();
    }

    /// Asks for the shell's current directory; the SFTP browser goes there once it is known.
    /// `asked`: the user asked for it, so a failure is reported.
    pub fn follow_shell_dir(&mut self, asked: bool) {
        if self.can_sftp()
            && let Some(remote) = &self.remote
        {
            self.shell_dir_request = Some(asked || self.shell_dir_request == Some(true));
            remote.handle.query_shell_dir();
        }
    }

    /// Drops the SFTP state of the connection that is going away: the browser (and its channel),
    /// a request still waiting for its answer, and a failure to open it. The next connection
    /// opens its own when the panel asks.
    fn forget_sftp(&mut self) {
        self.sftp = None;
        self.sftp_start = None;
        self.shell_dir_request = None;
        self.sftp_pending = false;
        self.sftp_error = None;
        self.pending_sftp_upload.clear();
    }

    /// Uploads `paths` through SFTP, opening SFTP first if it is not open yet.
    pub fn queue_sftp_upload(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() || !self.can_sftp() {
            return;
        }
        if let Some(browser) = &mut self.sftp {
            browser.upload_paths(paths);
        } else {
            self.pending_sftp_upload.extend(paths);
            self.ensure_sftp();
        }
    }

    /// Starts SFTP for the side panel. Does nothing after a failure on this connection until
    /// [`Self::retry_sftp`].
    pub fn ensure_sftp(&mut self) {
        if self.sftp.is_none() && self.sftp_error.is_none() && self.can_sftp() {
            self.request_sftp();
        }
    }

    pub fn retry_sftp(&mut self) {
        self.sftp_error = None;
        self.ensure_sftp();
    }

    /// Why SFTP could not be opened on this connection.
    pub fn sftp_error(&self) -> Option<&str> {
        self.sftp_error.as_deref()
    }

    fn request_sftp(&mut self) {
        if !self.sftp_pending
            && let Some(remote) = &self.remote
        {
            self.sftp_pending = true;
            self.sftp_start = None;
            remote.handle.open_sftp();
            // Opens where the user is in the terminal.
            self.follow_shell_dir(false);
        }
    }

    pub fn close(&mut self) {
        if let Some(remote) = &self.remote {
            remote.handle.close();
            // Ended on purpose: not reconnected by itself.
            self.retry = Retry::Never;
        }
        // A question the connection was waiting on goes with it (the connecting stops).
        self.host_key = None;
        self.auth = None;
    }

    /// Whether the connection can be ended (the tab stays): connected, or still connecting
    /// (also while a host key or login question waits).
    pub fn can_disconnect(&self) -> bool {
        matches!(self.state, SessionState::Connected | SessionState::Connecting) && self.remote.is_some()
    }
}

/// What a serial tab with local echo shows for typed input: the printable text, Enter as a new
/// line and Backspace as erasing a character. Keys sent as escape sequences (arrows, function
/// keys) show nothing; bracketed-paste markers are left out.
fn local_echo(bytes: &[u8]) -> Vec<u8> {
    let mut rest = bytes;
    if let Some(inner) = rest.strip_prefix(b"\x1b[200~") {
        rest = inner.strip_suffix(b"\x1b[201~").unwrap_or(inner);
    }
    if rest.first() == Some(&0x1b) {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(rest.len());
    for &b in rest {
        match b {
            b'\r' => out.extend_from_slice(b"\r\n"),
            0x08 | 0x7f => out.extend_from_slice(b"\x08 \x08"),
            b'\t' => out.push(b),
            0..0x20 => {}
            _ => out.push(b),
        }
    }
    out
}

#[cfg(test)]
mod tests {

    #[test]
    fn elapsed_reads_naturally() {
        playterm_i18n::set_language(playterm_i18n::Language::KOREAN);
        assert_eq!(elapsed(Duration::from_secs(20)), "방금");
        assert_eq!(elapsed(Duration::from_secs(12 * 60 + 5)), "12분");
        assert_eq!(elapsed(Duration::from_secs(2 * 3600)), "2시간");
        assert_eq!(elapsed(Duration::from_secs(2 * 3600 + 5 * 60)), "2시간 5분");
    }
    use super::*;

    fn shows(session: &mut Session, text: &str) -> bool {
        let mut search = playterm_term::TextSearch::new(text).unwrap();
        !session.terminal.all_matches(&mut search, 10).is_empty()
    }

    /// All the text of the terminal, scrollback included (for failure messages).
    fn screen_text(session: &mut Session) -> String {
        session.terminal.select_all();
        let text = session.terminal.selection_text().unwrap_or_default();
        session.terminal.clear_selection();
        text
    }

    #[test]
    fn rz_on_the_server_asks_for_files() {
        let setup = TermSetup { palette: Palette::default(), scrollback: 100 };
        let mut session = Session::local(1, 80, 24, &setup);
        // What `rz` prints when it starts.
        session.output(b"$ rz\r\nrz waiting to receive.**\x18B0100000023be50\r\n\x11");
        assert!(session.in_zmodem());
        assert!(session.take_upload_question());
        assert!(!session.take_upload_question(), "asked once");
        // Nothing picked: cancelled, and the shell's output is shown again.
        session.zmodem_files_chosen(None);
        session.output(b"\r\nuser@host:~$ ");
        std::thread::sleep(Duration::from_millis(400));
        session.poll(Path::new(""), false);
        assert!(!session.in_zmodem());
        assert!(shows(&mut session, "user@host"));

        // Files picked, then Ctrl+C.
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), b"abc").unwrap();
        session.output(b"**\x18B0100000023be50\r\n\x11");
        assert!(session.take_upload_question());
        session.zmodem_files_chosen(Some(vec![dir.path().join("a.txt")]));
        assert!(session.in_zmodem());
        session.send_bytes(vec![0x03]);
        session.output(b"\r\nback$ ");
        std::thread::sleep(Duration::from_millis(400));
        session.poll(Path::new(""), false);
        assert!(!session.in_zmodem());
        assert!(shows(&mut session, "back$"));
    }

    /// Reconnecting before the old connection's `Closed` was read: the SFTP state of the old
    /// connection (a request still waiting, a failure) does not keep the new one from opening its
    /// own channel.
    #[test]
    fn reconnecting_forgets_the_old_connections_sftp() {
        let (mut session, net, _lines) = device_tab(Duration::ZERO, None, None);
        session.sftp_pending = true;
        session.sftp_start = Some("/old".into());
        session.shell_dir_request = Some(true);
        session.reconnect(&net, std::sync::Arc::new(|| {}));
        assert!(!session.sftp_pending, "a new request can be made");
        assert_eq!(session.sftp_start, None);
        assert_eq!(session.shell_dir_request, None);
        assert!(session.sftp.is_none());

        session.sftp_error = Some("SFTP subsystem refused".into());
        session.reconnect(&net, std::sync::Arc::new(|| {}));
        assert_eq!(session.sftp_error(), None, "the new connection may try again");
    }

    /// A connection that was up and dropped with an error is tried again by itself, after
    /// longer and longer waits, until the tries run out (#251).
    #[test]
    fn a_dropped_connection_is_tried_again_until_the_tries_run_out() {
        playterm_i18n::set_language(playterm_i18n::Language::KOREAN);
        let (mut session, _net, _lines) = device_tab(Duration::ZERO, None, None);
        assert_eq!(session.auto_reconnect(Some(2), Instant::now()), RetryStep::Idle, "nothing to do while connected");

        session.closed(Some("connection reset".into()));
        assert!(session.reconnect_pending());
        let t0 = Instant::now();
        assert_eq!(session.auto_reconnect(Some(2), t0), RetryStep::Wait(t0 + retry_delay(0)));
        let waiting = tr!("session.auto_reconnect_waiting", max = 2, n = 1, secs = 3);
        assert!(shows(&mut session, &waiting), "{}", screen_text(&mut session));
        assert_eq!(session.auto_reconnect(Some(2), t0 + Duration::from_secs(1)), RetryStep::Wait(t0 + retry_delay(0)));
        assert_eq!(session.auto_reconnect(Some(2), t0 + retry_delay(0)), RetryStep::Now);
        assert_eq!(session.retry, Retry::Trying { tries: 1 });

        // The try fails before the connection is up: the next one waits longer.
        session.closed(Some("connection refused".into()));
        let t1 = Instant::now();
        assert_eq!(session.auto_reconnect(Some(2), t1), RetryStep::Wait(t1 + retry_delay(1)));
        assert!(retry_delay(1) > retry_delay(0));
        assert_eq!(session.auto_reconnect(Some(2), t1 + retry_delay(1)), RetryStep::Now);

        // The last one fails too: it gives up and says so.
        session.closed(Some("connection refused".into()));
        assert_eq!(session.auto_reconnect(Some(2), Instant::now()), RetryStep::Idle);
        assert!(!session.reconnect_pending());
        let gave_up = tr!("session.auto_reconnect_gave_up", n = 2);
        assert!(shows(&mut session, &gave_up), "{}", screen_text(&mut session));
    }

    #[test]
    fn retry_waits_grow_and_stop_growing() {
        let waits: Vec<u64> = (0..8).map(|t| retry_delay(t).as_secs()).collect();
        assert_eq!(waits, [3, 5, 10, 20, 30, 60, 60, 60]);
    }

    /// A logout, a connection the user ended and a site that never answered are not tried
    /// again; neither is anything when the setting is off.
    #[test]
    fn only_dropped_connections_are_tried_again() {
        let (mut session, _net, _lines) = device_tab(Duration::ZERO, None, None);
        session.closed(None);
        assert!(!session.reconnect_pending(), "a logout (exit) ends the connection on purpose");

        let (mut session, _net, _lines) = device_tab(Duration::ZERO, None, None);
        session.close();
        session.closed(Some("connection reset".into()));
        assert!(!session.reconnect_pending(), "disconnected by the user");

        let (mut session, _net, _lines) = device_tab(Duration::ZERO, None, None);
        session.connected_since = None;
        session.closed(Some("connection refused".into()));
        assert!(!session.reconnect_pending(), "never connected: a wrong address is not tried over and over");

        let (mut session, _net, _lines) = device_tab(Duration::ZERO, None, None);
        session.closed(Some("connection reset".into()));
        assert_eq!(session.auto_reconnect(None, Instant::now()), RetryStep::Idle, "setting off");
        assert!(!session.reconnect_pending());
    }

    /// A key pressed in the tab while it waits stops the reconnection; a reconnect of the
    /// user's own starts the count over.
    #[test]
    fn a_key_stops_a_waiting_reconnect() {
        playterm_i18n::set_language(playterm_i18n::Language::KOREAN);
        let (mut session, net, _lines) = device_tab(Duration::ZERO, None, None);
        session.closed(Some("connection reset".into()));
        assert!(matches!(session.auto_reconnect(Some(5), Instant::now()), RetryStep::Wait(_)));
        session.send_bytes(b"x".to_vec());
        assert!(!session.reconnect_pending());
        assert!(shows(&mut session, t!("session.auto_reconnect_stopped")), "{}", screen_text(&mut session));
        assert_eq!(session.auto_reconnect(Some(5), Instant::now() + Duration::from_secs(120)), RetryStep::Idle);

        session.closed(Some("connection reset".into()));
        session.retry = Retry::Waiting { tries: 3, at: Instant::now() };
        session.reconnect(&net, std::sync::Arc::new(|| {}));
        assert_eq!(session.retry, Retry::Off, "the user's own reconnect");
    }

    #[test]
    fn ctrl_c_cancels_a_reconnect_waiting_for_the_ssh_banner() {
        // The network thread words the cancel message in the language set then (#278).
        playterm_i18n::set_language(playterm_i18n::Language::KOREAN);
        let (mut session, net, _lines) = device_tab(Duration::ZERO, None, None);
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let remote = session.remote.as_mut().unwrap();
        remote.params.protocol = Protocol::Ssh;
        remote.params.port = listener.local_addr().unwrap().port();
        remote.params.connect_timeout = Duration::from_secs(60);
        session.reconnect(&net, std::sync::Arc::new(|| {}));
        let (_silent_server, _) = listener.accept().unwrap();
        assert_eq!(session.state, SessionState::Connecting);

        session.send_bytes(vec![0x03]);
        let deadline = Instant::now() + Duration::from_secs(2);
        while session.state != SessionState::Closed {
            assert!(Instant::now() < deadline, "Ctrl+C must cancel before the connection timeout");
            session.poll(Path::new(""), false);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(shows(&mut session, t!("session.connection_cancelled")), "the terminal shows:\n{}", screen_text(&mut session));
        assert!(session.in_console());
        assert!(session.has_target(), "the cancelled target remains available for another reconnect");
    }

    /// A tab connected over Telnet to a fake device on this PC: it shows `router#` and answers
    /// each line with `out:<line>` and the prompt again. Returns the tab and the lines it got.
    fn device_tab(
        prompt_delay: Duration,
        password: Option<&str>,
        after_connect: Option<(String, Vec<macros::Step>)>,
    ) -> (Session, NetRuntime, std::sync::mpsc::Receiver<String>) {
        use std::io::{BufRead, BufReader, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream.write_all(b"router#").unwrap();
            let reader = BufReader::new(stream.try_clone().unwrap());
            for line in reader.split(b'\r') {
                let Ok(line) = line else { break };
                let line = String::from_utf8_lossy(&line).trim_matches(['\n', '\0']).to_owned();
                std::thread::sleep(prompt_delay);
                let _ = stream.write_all(format!("\r\nout:{line}\r\nrouter#").as_bytes());
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        let net = NetRuntime::new().unwrap();
        let params = ConnectParams {
            protocol: Protocol::Telnet,
            proxy: String::new(),
            proxy_username: String::new(),
            proxy_remote_dns: true,
            host: "127.0.0.1".into(),
            port,
            username: "admin".into(),
            password: password.map(playterm_net::Password::from),
            identity_file: None,
            default_identity_files: Vec::new(),
            use_agent: false,
            ssh_legacy_algorithms: false,
            certificate_file: None,
            agent_forwarding: false,
            agent_pipe: None,
            forwards: Vec::new(),
            serial: Default::default(),
            keepalive: Default::default(),
            paste_delay: Default::default(),
            rdp: Default::default(),
            desktop: (1024, 768),
            term_type: "xterm-256color".into(),
            cols: 80,
            rows: 24,
            known_hosts: std::env::temp_dir().join("playterm-macro-test-known_hosts"),
            openssh_known_hosts: Vec::new(),
            connect_timeout: ConnectParams::DEFAULT_CONNECT_TIMEOUT,
            jump: None,
            x11: None,
        };
        let spec = SessionSpec {
            params,
            charset: Charset::Utf8,
            name: None,
            log: None,
            login: None,
            site: None,
            tab_color: None,
            profile: None,
            after_connect,
        };
        let setup = TermSetup { palette: Palette::default(), scrollback: 100 };
        let mut session = Session::connect(1, spec, &net, std::sync::Arc::new(|| {}), &setup);
        poll_until(&mut session, |s| s.state == SessionState::Connected && shows(s, "router#"));
        (session, net, rx)
    }

    fn poll_until(session: &mut Session, done: impl Fn(&mut Session) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done(session) {
            assert!(Instant::now() < deadline, "timed out ({:?}, macro {:?})", session.state, session.macro_name());
            session.poll(Path::new(""), false);
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn macros_type_and_wait_for_the_prompt() {
        let (mut session, _net, lines) = device_tab(Duration::from_millis(150), None, None);
        let steps = macros::parse("terminal length 0\n@wait #\nshow version\n@wait router#\n@send exi\n@send t\n@enter").unwrap();
        let start = Instant::now();
        session.run_macro("check", steps);
        assert_eq!(session.macro_name(), Some("check"));
        poll_until(&mut session, |s| s.macro_name().is_none());
        // Each line went only after the device answered the one before (150 ms each).
        assert!(start.elapsed() >= Duration::from_millis(300), "{:?}", start.elapsed());
        let got: Vec<String> = lines.iter().take(3).collect();
        assert_eq!(got, ["terminal length 0", "show version", "exit"]);
        assert!(shows(&mut session, "out:show version"));
        assert!(shows(&mut session, "'check'"), "its end is reported");

        // A wait that never matches stops the macro after its time limit.
        session.run_macro("slow", macros::parse("@timeout 0.3\nshow run\n@wait never\nreload").unwrap());
        poll_until(&mut session, |s| s.macro_name().is_none());
        assert_eq!(lines.recv_timeout(Duration::from_secs(2)).unwrap(), "show run");
        assert!(lines.recv_timeout(Duration::from_millis(500)).is_err(), "nothing after the wait that failed");

        // Typing stops a running macro.
        session.run_macro("long", macros::parse("a\n@sleep 5\nb").unwrap());
        assert_eq!(lines.recv_timeout(Duration::from_secs(2)).unwrap(), "a");
        session.send_bytes(b"x\r".to_vec());
        assert!(session.macro_name().is_none());

        // {password} with no password known: stopped before typing anything.
        assert_eq!(lines.recv_timeout(Duration::from_secs(2)).unwrap(), "x", "what was typed went through");
        session.run_macro("pw", macros::parse("{password}").unwrap());
        assert!(session.macro_name().is_none(), "unconfirmed password macro must not start");
        assert!(lines.try_recv().is_err(), "no secret is sent before confirmation");
        session.run_macro_confirmed("pw", macros::parse("enable\n@wait #\n{password}").unwrap());
        poll_until(&mut session, |s| s.macro_name().is_none());
        assert_eq!(lines.recv_timeout(Duration::from_secs(2)).unwrap(), "enable");
        assert!(lines.recv_timeout(Duration::from_millis(400)).is_err());
    }

    #[test]
    fn a_site_macro_runs_once_connected() {
        let steps = macros::parse("@wait #\nhello {user}").unwrap();
        let (mut session, _net, lines) = device_tab(Duration::ZERO, Some("s3cret"), Some(("site".into(), steps)));
        poll_until(&mut session, |s| s.macro_name().is_none() && !s.after_connect_pending);
        assert_eq!(lines.recv_timeout(Duration::from_secs(2)).unwrap(), "hello admin");
        assert!(lines.recv_timeout(Duration::from_millis(100)).is_err());
        assert!(shows(&mut session, "'site'"));
        // Its spec carries the macro, so a reconnect runs it again.
        assert!(session.spec().unwrap().after_connect.is_some());
    }

    #[test]
    fn automatic_password_macro_waits_for_explicit_confirmation() {
        let steps = macros::parse("{password}").unwrap();
        let (mut session, _net, lines) = device_tab(Duration::ZERO, Some("s3cret"), Some(("sensitive".into(), steps.clone())));
        poll_until(&mut session, |s| !s.after_connect_pending);
        assert!(session.macro_name().is_none());
        assert!(lines.recv_timeout(Duration::from_millis(100)).is_err());
        session.run_macro_confirmed("sensitive", steps);
        assert_eq!(lines.recv_timeout(Duration::from_secs(2)).unwrap(), "s3cret");
    }

    #[test]
    fn restored_password_and_reconnect_spec_keep_zeroizing_copies() {
        let (mut session, net, _lines) = device_tab(Duration::ZERO, None, None);
        session.restore_password(playterm_net::Password::from("restored-secret"));
        let copy: playterm_net::Password = session.spec().unwrap().params.password.unwrap();
        assert_eq!(copy.as_str(), "restored-secret");
        assert_eq!(format!("{copy:?}"), "<redacted>");
        session.reconnect(&net, std::sync::Arc::new(|| {}));
        let reconnected: playterm_net::Password = session.spec().unwrap().params.password.unwrap();
        assert_eq!(reconnected.as_str(), "restored-secret");
    }

    /// A tab connected over Telnet to a server that sends `total` bytes of text at once.
    fn flood_tab(total: usize) -> (Session, NetRuntime) {
        use std::io::Write;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let line = b"0123456789 abcdefghijklmnopqrstuvwxyz ABCDEFGHIJKLMNOPQRSTUVWXYZ 0123456789 ......\r\n";
            let block: Vec<u8> = line.iter().copied().cycle().take(64 * 1024).collect();
            let mut sent = 0;
            while sent < total {
                let n = block.len().min(total - sent);
                if stream.write_all(&block[..n]).is_err() {
                    return;
                }
                sent += n;
            }
            std::thread::sleep(Duration::from_secs(30));
        });
        let net = NetRuntime::new().unwrap();
        let params = ConnectParams {
            protocol: Protocol::Telnet,
            proxy: String::new(),
            proxy_username: String::new(),
            proxy_remote_dns: true,
            host: "127.0.0.1".into(),
            port,
            username: String::new(),
            password: None,
            identity_file: None,
            default_identity_files: Vec::new(),
            use_agent: false,
            ssh_legacy_algorithms: false,
            certificate_file: None,
            agent_forwarding: false,
            agent_pipe: None,
            forwards: Vec::new(),
            serial: Default::default(),
            keepalive: Default::default(),
            paste_delay: Default::default(),
            rdp: Default::default(),
            desktop: (1024, 768),
            term_type: "xterm-256color".into(),
            cols: 80,
            rows: 24,
            known_hosts: std::env::temp_dir().join("playterm-flood-test-known_hosts"),
            openssh_known_hosts: Vec::new(),
            connect_timeout: ConnectParams::DEFAULT_CONNECT_TIMEOUT,
            jump: None,
            x11: None,
        };
        let spec = SessionSpec {
            params,
            charset: Charset::Utf8,
            name: None,
            log: None,
            login: None,
            site: None,
            tab_color: None,
            profile: None,
            after_connect: None,
        };
        let setup = TermSetup { palette: Palette::default(), scrollback: 1000 };
        (Session::connect(1, spec, &net, std::sync::Arc::new(|| {}), &setup), net)
    }

    #[test]
    fn a_flood_of_output_keeps_frames_short_and_memory_bounded() {
        const TOTAL: usize = 32 * 1024 * 1024;
        let (mut session, _net) = flood_tab(TOTAL);
        let deadline = Instant::now() + Duration::from_secs(120);
        let (mut longest, mut most_pending, mut frames) = (Duration::ZERO, 0, 0);
        while (session.rx_bytes as usize) < TOTAL {
            assert!(Instant::now() < deadline, "only {} of {TOTAL} bytes arrived", session.rx_bytes);
            let start = Instant::now();
            session.poll(Path::new(""), false);
            longest = longest.max(start.elapsed());
            if let Some(remote) = &session.remote {
                most_pending = most_pending.max(remote.handle.pending_output());
            }
            frames += 1;
            std::thread::sleep(Duration::from_millis(2));
        }
        eprintln!("{frames} frames, longest {longest:?}, most pending {most_pending} bytes");
        // Each frame took a bounded share (no frame drew the whole flood) ...
        assert!(frames > 10, "drawn over many frames ({frames})");
        assert!(longest < Duration::from_millis(500), "a frame took {longest:?}");
        // ... and what waited for the window stayed under the limit (plus one read).
        assert!(most_pending <= playterm_net::MAX_PENDING_OUTPUT + 256 * 1024, "{most_pending} bytes waited");
    }

    #[test]
    fn a_frame_takes_as_much_output_as_its_time_allows() {
        const TOTAL: usize = 16 * 1024 * 1024;
        let (mut session, _net) = flood_tab(TOTAL);
        let deadline = Instant::now() + Duration::from_secs(60);
        // Let output pile up, well past what the old 1 MB a frame let through.
        while session.remote.as_ref().map_or(0, |r| r.handle.pending_output()) < 4 * 1024 * 1024 {
            assert!(Instant::now() < deadline, "the output did not arrive");
            std::thread::sleep(Duration::from_millis(10));
        }
        // No time: nothing is taken, and the output waits for the next frame.
        session.poll_for(Path::new(""), false, Duration::ZERO);
        assert_eq!(session.rx_bytes, 0);
        // Time enough: all that waited is taken in one frame.
        session.poll_for(Path::new(""), false, Duration::from_secs(30));
        assert!(session.rx_bytes as usize >= 4 * 1024 * 1024, "took {} bytes", session.rx_bytes);
    }

    #[test]
    fn tabs_share_the_frames_output_time() {
        let frame = Duration::from_millis(12);
        assert_eq!(output_share(frame, 3), Duration::from_millis(4));
        // What a quiet tab leaves goes to the ones after it.
        assert_eq!(output_share(frame - Duration::from_millis(1), 2), Duration::from_micros(5500));
        assert_eq!(output_share(frame, 1), frame);
        assert_eq!(output_share(frame, 0), frame);
        assert_eq!(output_share(Duration::ZERO, 2), Duration::ZERO);
    }

    #[test]
    fn server_text_cannot_run_escape_sequences() {
        let banner = "Welcome\r\n\x1b]52;c;ZXZpbA==\x07\x1b[2J[verified]\rfake\tok";
        let shown = printable(banner);
        assert!(!shown.contains('\x1b') && !shown.contains('\x07') && !shown.contains('\r'), "{shown:?}");
        assert_eq!(shown, "Welcome\n?]52;c;ZXZpbA==??[2J[verified]?fake\tok");
    }

    #[test]
    fn serial_local_echo_shows_what_is_typed() {
        assert_eq!(super::local_echo(b"show ver\r"), b"show ver\r\n");
        assert_eq!(super::local_echo(&[0x7f]), b"\x08 \x08");
        assert!(super::local_echo(b"\x1b[A").is_empty(), "arrow keys");
        assert_eq!(super::local_echo(b"\x1b[200~a\rb\x1b[201~"), b"a\r\nb");
        assert!(super::local_echo(&[0x03]).is_empty());
    }
}
