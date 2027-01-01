use std::{
    env,
    ffi::OsStr,
    fmt::Write as _,
    fs::OpenOptions,
    io::{self, Write as _},
    os::fd::AsRawFd,
    os::unix::process::CommandExt,
    path::Path,
    process::{Child, Command, Stdio},
    sync::{
        Arc, LazyLock,
        atomic::{AtomicBool, AtomicI32, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use base64::{Engine, engine::general_purpose::STANDARD};
use crossterm::terminal::{disable_raw_mode, enable_raw_mode};
use regex::bytes::Regex;
use unicode_segmentation::UnicodeSegmentation;

use crate::{config::Osc66, text, theme};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Capabilities {
    pub light: bool,
    pub osc66: bool,
    pub enhanced_keys: bool,
    pub color: ColorMode,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ColorMode {
    #[default]
    TrueColor,
    Ansi256,
    None,
}

impl ColorMode {
    pub fn detect() -> Self {
        Self::from_env(|name| env::var_os(name))
    }

    fn from_env(var: impl Fn(&str) -> Option<std::ffi::OsString>) -> Self {
        let nonempty = |name| var(name).is_some_and(|value| !value.is_empty());
        let lower = |name| {
            var(name).map_or_else(String::new, |value| {
                value.to_string_lossy().to_ascii_lowercase()
            })
        };
        if nonempty("NO_COLOR") {
            return Self::None;
        }
        let term = lower("TERM");
        let colorterm = lower("COLORTERM");
        if ["truecolor", "24bit"]
            .iter()
            .any(|value| colorterm.contains(value))
            || ["direct", "kitty", "wezterm", "ghostty", "alacritty", "foot"]
                .iter()
                .any(|value| term.contains(value))
            || [
                "KITTY_WINDOW_ID",
                "WEZTERM_PANE",
                "GHOSTTY_RESOURCES_DIR",
                "WT_SESSION",
                "TMUX",
            ]
            .into_iter()
            .any(nonempty)
        {
            Self::TrueColor
        } else if term == "dumb" {
            Self::None
        } else {
            Self::Ansi256
        }
    }
}

static PENDING_SIGNAL: AtomicI32 = AtomicI32::new(0);
static PANIC_RESTORED: AtomicBool = AtomicBool::new(false);

extern "C" fn request_exit(signal: libc::c_int) {
    let _ = PENDING_SIGNAL.compare_exchange(0, signal, Ordering::Relaxed, Ordering::Relaxed);
}

pub fn install_signal_handlers() -> io::Result<()> {
    // The handler only updates a lock-free atomic. No SA_RESTART keeps TTY reads interruptible.
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = request_exit as *const () as libc::sighandler_t;
        libc::sigemptyset(&mut action.sa_mask);
        for signal in [libc::SIGTERM, libc::SIGHUP] {
            if libc::sigaction(signal, &action, std::ptr::null_mut()) != 0 {
                return Err(io::Error::last_os_error());
            }
        }
    }
    Ok(())
}

pub fn pending_signal() -> Option<libc::c_int> {
    let signal = PENDING_SIGNAL.load(Ordering::Relaxed);
    (signal != 0).then_some(signal)
}

pub fn reraise(signal: libc::c_int) -> ! {
    unsafe {
        libc::signal(signal, libc::SIG_DFL);
        // The handler finished before the main loop observed the signal.
        libc::raise(signal);
    }
    std::process::exit(128 + signal);
}

#[derive(Default)]
struct Reply {
    cursors: Vec<(u16, u16)>,
    light: Option<bool>,
    da: bool,
    dsr: bool,
    enhanced_keys: bool,
}

static RESPONSE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"\x1b(?:\[(?:(\d+);(\d+)R|(\?[\d;]+c)|(0n)|(\?\d+u))|\]11;rgb:([0-9A-Fa-f]{1,4})/([0-9A-Fa-f]{1,4})/([0-9A-Fa-f]{1,4})(?:\x07|\x1b\\))"
).unwrap()
});

fn parse(data: &[u8]) -> Reply {
    let mut reply = Reply::default();
    for c in RESPONSE.captures_iter(data) {
        let number = |idx| -> Option<u16> {
            std::str::from_utf8(c.get(idx)?.as_bytes())
                .ok()?
                .parse()
                .ok()
        };
        let color = |idx| -> Option<u8> {
            let hex = std::str::from_utf8(c.get(idx)?.as_bytes()).ok()?;
            let value = u32::from_str_radix(hex, 16).ok()?;
            let max = (1 << (hex.len() * 4)) - 1;
            Some(((value * 255 + max / 2) / max) as u8)
        };
        if let (Some(row), Some(col)) = (number(1), number(2))
            && reply.cursors.len() < 3
        {
            reply.cursors.push((row, col));
        }
        reply.da |= c.get(3).is_some();
        reply.dsr |= c.get(4).is_some();
        reply.enhanced_keys |= c.get(5).is_some();
        if let (Some(r), Some(g), Some(b)) = (color(6), color(7), color(8)) {
            reply.light = Some(theme::light_background(r, g, b));
        }
    }
    reply
}

pub fn osc66_supported(data: &[u8]) -> bool {
    matches!(parse(data).cursors.as_slice(), [(r1, c1), (r2, c2), (r3, c3)]
        if r1 == r2 && r2 == r3 && c1.checked_add(2) == Some(*c2) && c2.checked_add(2) == Some(*c3))
}

pub fn fallback_light() -> bool {
    env::var("COLORFGBG")
        .ok()
        .and_then(|value| value.rsplit(';').next()?.parse::<u8>().ok())
        .is_some_and(|bg| matches!(bg, 7 | 11 | 14 | 15 | 230..=255))
}

enum WaitRead {
    Ready,
    Timeout,
    Closed,
}

fn wait_readable(fd: i32, timeout_ms: i32) -> io::Result<WaitRead> {
    if fd >= 0 && (fd as usize) < libc::FD_SETSIZE {
        let mut set = std::mem::MaybeUninit::<libc::fd_set>::uninit();
        let mut tv = libc::timeval {
            tv_sec: (timeout_ms / 1000) as libc::time_t,
            tv_usec: ((timeout_ms % 1000) * 1000) as libc::suseconds_t,
        };
        let ready = unsafe {
            libc::FD_ZERO(set.as_mut_ptr());
            libc::FD_SET(fd, set.as_mut_ptr());
            libc::select(
                fd + 1,
                set.as_mut_ptr(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut tv,
            )
        };
        if ready < 0 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                return Ok(WaitRead::Timeout);
            }
            return Err(error);
        }
        return Ok(if ready > 0 {
            WaitRead::Ready
        } else {
            WaitRead::Timeout
        });
    }
    let mut probe = libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    let ready = unsafe { libc::poll(&mut probe, 1, timeout_ms) };
    if ready < 0 {
        let error = io::Error::last_os_error();
        if error.kind() == io::ErrorKind::Interrupted {
            return Ok(WaitRead::Timeout);
        }
        return Err(error);
    }
    if ready == 0 {
        return Ok(WaitRead::Timeout);
    }
    if probe.revents & libc::POLLIN != 0 {
        Ok(WaitRead::Ready)
    } else if probe.revents & (libc::POLLNVAL | libc::POLLERR | libc::POLLHUP) != 0 {
        Ok(WaitRead::Closed)
    } else {
        Ok(WaitRead::Timeout)
    }
}

fn probe_bytes(osc: Osc66, timeout: Duration) -> io::Result<Vec<u8>> {
    let mut tty = OpenOptions::new().read(true).write(true).open("/dev/tty")?;
    let mut query = String::from("\x1b[H\x1b]11;?\x07");
    if osc == Osc66::Auto {
        query.push_str("\x1b[6n\x1b]66;w=2; \x07\x1b[6n\x1b]66;s=2; \x07\x1b[6n");
    }
    query.push_str("\x1b[?u\x1b[5n\x1b[c");
    tty.write_all(query.as_bytes())?;
    tty.flush()?;
    let fd = tty.as_raw_fd();
    let start = Instant::now();
    let mut response = Vec::with_capacity(256);
    while let Some(remaining) = timeout.checked_sub(start.elapsed()) {
        if remaining.is_zero() || response.len() >= 4096 || pending_signal().is_some() {
            break;
        }
        // Use select(2) because macOS XNU poll(2) returns POLLNVAL on /dev/tty.
        match wait_readable(fd, remaining.as_millis().clamp(1, 20) as i32)? {
            WaitRead::Ready => {}
            WaitRead::Timeout => continue,
            WaitRead::Closed => break,
        }
        let mut bytes = [0; 256];
        let n = unsafe { libc::read(fd, bytes.as_mut_ptr().cast(), bytes.len()) };
        if n <= 0 {
            break;
        }
        response.extend_from_slice(&bytes[..n as usize]);
        let reply = parse(&response);
        if reply.da && (osc != Osc66::Auto || reply.cursors.len() == 3 || reply.dsr) {
            break;
        }
    }
    Ok(response)
}

pub fn probe(osc: Osc66, timeout: Duration) -> (Capabilities, Vec<u8>) {
    let bytes = probe_bytes(osc, timeout).unwrap_or_default();
    let reply = parse(&bytes);
    let other = RESPONSE.replace_all(&bytes, &[][..]).into_owned();
    let capabilities = Capabilities {
        light: reply.light.unwrap_or_else(fallback_light),
        osc66: osc == Osc66::On || osc == Osc66::Auto && osc66_supported(&bytes),
        enhanced_keys: reply.enhanced_keys,
        color: ColorMode::detect(),
    };
    (capabilities, other)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClipMode {
    Direct,
    Tmux,
    Screen,
}

impl ClipMode {
    pub fn detect() -> Self {
        if env::var_os("TMUX").is_some_and(|s| !s.is_empty()) {
            Self::Tmux
        } else if env::var_os("STY").is_some_and(|s| !s.is_empty())
            || env::var("TERM").is_ok_and(|s| s.starts_with("screen"))
        {
            Self::Screen
        } else {
            Self::Direct
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Direct => "OSC 52",
            Self::Tmux => "OSC 52 (tmux)",
            Self::Screen => "OSC 52 (screen)",
        }
    }
}

pub fn osc52(text: &str, mode: ClipMode) -> Option<String> {
    if text.len() > 74_994 {
        return None;
    }
    let data = STANDARD.encode(text);
    Some(match mode {
        ClipMode::Direct => format!("\x1b]52;c;{data}\x07"),
        ClipMode::Tmux => format!("\x1bPtmux;\x1b\x1b]52;c;{data}\x07\x1b\\"),
        ClipMode::Screen => {
            let mut output = String::from("\x1bP\x1b]52;c;");
            for (i, chunk) in data.as_bytes().chunks(76).enumerate() {
                if i > 0 {
                    output.push_str("\x1b\\\x1bP");
                }
                output.push_str(std::str::from_utf8(chunk).expect("Base64 is ASCII"));
            }
            output.push_str("\x07\x1b\\");
            output
        }
    })
}

pub fn over_ssh() -> bool {
    env::var_os("SSH_CONNECTION").is_some() || env::var_os("SSH_TTY").is_some()
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum ClipboardResult {
    Copied(&'static str),
    Unavailable,
    TimedOut,
}

pub(crate) struct Clipboard {
    pub result: mpsc::Receiver<ClipboardResult>,
    cancelled: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl Clipboard {
    pub fn start(text: String) -> io::Result<Self> {
        let (send, result) = mpsc::sync_channel(1);
        let cancelled = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&cancelled);
        let worker = thread::Builder::new()
            .name("zmd-clipboard".into())
            .spawn(move || {
                let _ = send.send(local_clipboard(&text, &stop));
            })?;
        Ok(Self {
            result,
            cancelled,
            worker: Some(worker),
        })
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        self.cancel();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn local_clipboard(text: &str, cancelled: &AtomicBool) -> ClipboardResult {
    let deadline = Instant::now() + Duration::from_millis(1500);
    let candidates: &[(&str, &[&str])] = if cfg!(target_os = "macos") {
        &[("pbcopy", &[])]
    } else {
        &[
            ("wl-copy", &[]),
            ("xclip", &["-selection", "clipboard"]),
            ("xsel", &["--clipboard", "--input"]),
        ]
    };
    for &(program, args) in candidates {
        if cancelled.load(Ordering::Relaxed) {
            break;
        }
        if Instant::now() >= deadline {
            return ClipboardResult::TimedOut;
        }
        let child = Command::new(program)
            .args(args)
            .process_group(0)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        if let Ok(mut child) = child {
            match send_clipboard(&mut child, text.as_bytes(), cancelled, deadline) {
                Ok(true) => return ClipboardResult::Copied(program),
                Ok(false) => (),
                Err(error) => {
                    // Include shell wrappers' descendants in timeout cleanup.
                    unsafe { libc::kill(-(child.id() as libc::pid_t), libc::SIGKILL) };
                    let _ = child.wait();
                    if error.kind() == io::ErrorKind::TimedOut {
                        return ClipboardResult::TimedOut;
                    }
                }
            }
        }
    }
    ClipboardResult::Unavailable
}

fn send_clipboard(
    child: &mut Child,
    mut remaining: &[u8],
    cancelled: &AtomicBool,
    deadline: Instant,
) -> io::Result<bool> {
    let mut stdin = child.stdin.take();
    if let Some(pipe) = &stdin {
        let fd = pipe.as_raw_fd();
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
        if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
            return Err(io::Error::last_os_error());
        }
    }
    loop {
        if cancelled.load(Ordering::Relaxed) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let Some(time_left) = deadline.checked_duration_since(Instant::now()) else {
            return Err(io::ErrorKind::TimedOut.into());
        };
        if let Some(pipe) = &mut stdin {
            match pipe.write(remaining) {
                Ok(written) => {
                    remaining = &remaining[written..];
                    if written > 0 && !remaining.is_empty() {
                        continue;
                    }
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                    ) =>
                {
                    ()
                }
                Err(error) => return Err(error),
            }
            if remaining.is_empty() {
                stdin = None;
            }
        }
        if let Some(status) = child.try_wait()? {
            return Ok(status.success() && remaining.is_empty());
        }
        thread::sleep(time_left.min(Duration::from_millis(10)));
    }
}

pub fn uri_escape(value: &str) -> String {
    let mut output = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~:/?#[]@!$&'()*+,;=%".contains(&byte) {
            output.push(char::from(byte));
        } else {
            let _ = write!(output, "%{byte:02X}");
        }
    }
    output
}

pub fn file_uri(path: &Path) -> String {
    let mut uri = String::from("file://");
    for byte in path.as_os_str().as_encoded_bytes().iter().copied() {
        if byte.is_ascii_alphanumeric() || b"-._~/".contains(&byte) {
            uri.push(char::from(byte));
        } else {
            let _ = write!(uri, "%{byte:02X}");
        }
    }
    uri
}

pub fn open_url(url: &OsStr) -> io::Result<()> {
    if url.is_empty() || url.as_encoded_bytes().starts_with(b"-") {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid opener target",
        ));
    }
    let command = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let mut child = Command::new(command)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

pub fn osc66_scale(level: u8) -> (usize, usize) {
    [(1, 1), (5, 6), (3, 4), (2, 3), (3, 5), (1, 3)][usize::from(level.saturating_sub(1)).min(5)]
}

pub(crate) const MAX_OSC66_TEXT_BYTES: usize = 4096;

pub(crate) fn osc66_clusters_fit(input: &str) -> bool {
    text::safe(input)
        .graphemes(true)
        .all(|grapheme| grapheme.len() <= MAX_OSC66_TEXT_BYTES)
}

pub fn scaled_runs(input: &str, level: u8) -> Option<Vec<(usize, String)>> {
    let (n, d) = osc66_scale(level);
    let mut ascii = String::new();
    let mut runs = Vec::new();
    let flush = |value: &mut String, exact: bool| -> Option<(usize, String)> {
        if value.is_empty() {
            return None;
        }
        let natural = text::width(value);
        let cells = if exact {
            natural * 2
        } else {
            (natural * n).div_ceil(d).max(1) * 2
        };
        let frac = if n < d {
            format!(":n={n}:d={d}:v=2")
        } else {
            String::new()
        };
        let code = format!("\x1b]66;s=2{frac}:w={};{}\x1b\\", cells / 2, value);
        value.clear();
        Some((cells, code))
    };
    for grapheme in text::safe(input).graphemes(true) {
        if grapheme.len() > MAX_OSC66_TEXT_BYTES {
            return None;
        }
        if grapheme.len() == 1 && grapheme.as_bytes()[0].is_ascii_graphic() || grapheme == " " {
            ascii.push_str(grapheme);
            if ascii.len() >= 7 {
                runs.extend(flush(&mut ascii, false));
            }
        } else {
            runs.extend(flush(&mut ascii, false));
            if text::grapheme_width(grapheme) > 0 {
                runs.extend(flush(&mut grapheme.to_owned(), true));
            }
        }
    }
    runs.extend(flush(&mut ascii, false));
    Some(runs)
}

#[derive(Clone, Default, Eq, PartialEq)]
pub struct Row {
    pub clear: String,
    pub base: String,
    pub scaled: Option<String>,
    pub pair: Option<usize>,
}

pub fn position(x: usize, y: usize) -> String {
    format!("\x1b[{};{}H", y + 1, x + 1)
}

const RESTORE_MODES: &str = "\x1b[?2004l\x1b[?2026l\x1b[?7h";
const RESTORE_MOUSE: &str = "\x1b[?1006l\x1b[?1002l\x1b[?1000l";
const LEAVE_SCREEN: &str = "\x1b[?25h\x1b[0m\x1b[?1049l";

pub fn panic_teardown() {
    if crossterm::terminal::is_raw_mode_enabled().unwrap_or(false) {
        let _ = restore_terminal(&mut io::stdout(), true, true);
        PANIC_RESTORED.store(true, Ordering::Relaxed);
    }
}

fn restore_terminal(out: &mut impl io::Write, mouse: bool, enhanced_keys: bool) -> io::Result<()> {
    let output = (|| {
        if enhanced_keys {
            out.write_all(b"\x1b[<u")?;
        }
        out.write_all(RESTORE_MODES.as_bytes())?;
        if mouse {
            out.write_all(RESTORE_MOUSE.as_bytes())?;
        }
        out.write_all(LEAVE_SCREEN.as_bytes())?;
        out.flush()
    })();
    output.and(disable_raw_mode())
}

pub struct Terminal {
    out: io::Stdout,
    mouse: bool,
    active: bool,
    enhanced_keys: bool,
    rows: Vec<Row>,
    cursor: Option<(usize, usize)>,
    preview: Option<Arc<str>>,
}

impl Terminal {
    pub fn new(mouse: bool) -> io::Result<Self> {
        let mut result = Self {
            out: io::stdout(),
            mouse,
            active: false,
            enhanced_keys: false,
            rows: Vec::new(),
            cursor: None,
            preview: None,
        };
        result.resume()?;
        Ok(result)
    }

    pub fn resume(&mut self) -> io::Result<()> {
        enable_raw_mode()?;
        PANIC_RESTORED.store(false, Ordering::Relaxed);
        self.active = true;
        self.rows.clear();
        self.cursor = None;
        self.write(if self.mouse {
            "\x1b[?1049h\x1b[?2004h\x1b[?1000h\x1b[?1002h\x1b[?1006h\x1b[?25h\x1b[0m\x1b[2J"
        } else {
            "\x1b[?1049h\x1b[?2004h\x1b[?25h\x1b[0m\x1b[2J"
        })?;
        if self.enhanced_keys {
            self.write("\x1b[>1u")?;
        }
        Ok(())
    }

    pub fn enable_enhanced_keys(&mut self) -> io::Result<()> {
        self.write("\x1b[>1u")?;
        self.enhanced_keys = true;
        Ok(())
    }

    pub fn suspend(&mut self) -> io::Result<()> {
        if !self.active {
            return Ok(());
        }
        self.active = false;
        if PANIC_RESTORED.swap(false, Ordering::Relaxed) {
            return Ok(());
        }
        let cleanup = if self.preview.take().is_some() {
            self.write(&delete_preview())
        } else {
            Ok(())
        };
        let restored = restore_terminal(&mut self.out.lock(), self.mouse, self.enhanced_keys);
        cleanup.and(restored)
    }

    pub fn write(&mut self, bytes: &str) -> io::Result<()> {
        let mut out = self.out.lock();
        out.write_all(bytes.as_bytes())?;
        out.flush()
    }

    pub fn invalidate(&mut self) {
        self.rows.clear();
        self.cursor = None;
    }

    pub fn draw(&mut self, rows: Vec<Row>, cursor: (usize, usize)) -> io::Result<()> {
        self.draw_with_preview(rows, cursor, None)
    }

    pub(crate) fn draw_with_preview(
        &mut self,
        rows: Vec<Row>,
        cursor: (usize, usize),
        preview: Option<Arc<str>>,
    ) -> io::Result<()> {
        let height = rows.len();
        let mut changed: Vec<_> = rows
            .iter()
            .enumerate()
            .map(|(i, row)| self.rows.get(i) != Some(row))
            .collect();
        for i in 0..height {
            if !changed[i] {
                continue;
            }
            for pair in [self.rows.get(i).and_then(|r| r.pair), rows[i].pair]
                .into_iter()
                .flatten()
            {
                if pair < height {
                    changed[pair] = true;
                }
            }
        }
        let clear = self.rows.is_empty() || self.rows.len() > height;
        let repaint = preview != self.preview || clear;
        if !repaint && !changed.iter().any(|dirty| *dirty) && self.cursor == Some(cursor) {
            return Ok(());
        }
        let mut frame = String::from("\x1b[?2026h");
        if repaint && self.preview.is_some() {
            frame.push_str(&delete_preview());
        }
        if clear {
            frame.push_str("\x1b[0m\x1b[2J");
        }
        for (y, row) in rows.iter().enumerate().filter(|(y, _)| changed[*y]) {
            frame.push_str(&position(0, y));
            frame.push_str(&row.clear);
            frame.push_str("\x1b[K");
            frame.push_str(&row.base);
        }
        for (_, row) in rows.iter().enumerate().filter(|(y, _)| changed[*y]) {
            if let Some(scaled) = &row.scaled {
                frame.push_str(scaled);
            }
        }
        if repaint && let Some(image) = &preview {
            frame.push_str(image);
        }
        frame.push_str("\x1b[0m\x1b[?7h");
        frame.push_str(&position(cursor.0, cursor.1));
        frame.push_str("\x1b[?2026l");
        self.write(&frame)?;
        self.rows = rows;
        self.preview = preview;
        self.cursor = Some(cursor);
        Ok(())
    }
}

fn delete_preview() -> String {
    // Remove only this reader's placement and image data, never the user's images.
    format!("\x1b_Ga=d,d=I,i={},q=2;\x1b\\", std::process::id())
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.suspend();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn advertised_color_depth_and_no_color_precedence() {
        for (vars, expected) in [
            (vec![("TERM", "xterm-256color")], ColorMode::Ansi256),
            (vec![("TERM", "dumb")], ColorMode::None),
            (vec![], ColorMode::Ansi256),
            (vec![("TERM", "xterm-direct")], ColorMode::TrueColor),
            (vec![("COLORTERM", "TRUECOLOR")], ColorMode::TrueColor),
            (vec![("COLORTERM", "24BIT")], ColorMode::TrueColor),
            (
                vec![("TERM", "tmux-256color"), ("TMUX", "socket,1,0")],
                ColorMode::TrueColor,
            ),
            (
                vec![("TERM", "xterm-kitty"), ("NO_COLOR", "")],
                ColorMode::TrueColor,
            ),
            (
                vec![("TERM", "xterm-kitty"), ("NO_COLOR", "1")],
                ColorMode::None,
            ),
        ] {
            let mode = ColorMode::from_env(|name| {
                vars.iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| (*value).into())
            });
            assert_eq!(mode, expected, "{vars:?}");
        }
    }

    #[test]
    fn oversized_cluster_rejects_all_osc66_runs() {
        let cluster = format!("a{}", "\u{301}".repeat(2050));
        assert!(scaled_runs(&format!("first {cluster} last"), 1).is_none());
    }
}
