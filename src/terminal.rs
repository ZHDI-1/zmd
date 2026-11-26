use std::{
    env,
    ffi::OsStr,
    fmt::Write as _,
    fs::OpenOptions,
    io::{self, Write as _},
    os::fd::AsRawFd,
    path::Path,
    process::{Command, Stdio},
    sync::LazyLock,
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

fn probe_bytes(osc: Osc66, timeout: Duration) -> io::Result<Vec<u8>> {
    let mut tty = OpenOptions::new().read(true).write(true).open("/dev/tty")?;
    let mut query = String::from("\x1b[H\x1b]11;?\x07");
    if osc == Osc66::Auto {
        query.push_str("\x1b[6n\x1b]66;w=2; \x07\x1b[6n\x1b]66;s=2; \x07\x1b[6n");
    }
    query.push_str("\x1b[?u\x1b[5n\x1b[c");
    tty.write_all(query.as_bytes())?;
    tty.flush()?;
    let mut probe = libc::pollfd {
        fd: tty.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    let start = Instant::now();
    let mut response = Vec::with_capacity(256);
    while let Some(remaining) = timeout.checked_sub(start.elapsed()) {
        if remaining.is_zero() || response.len() >= 4096 {
            break;
        }
        // The live file owns the descriptor. poll and read borrow it only within this loop.
        let ready = unsafe { libc::poll(&mut probe, 1, remaining.as_millis().max(1) as i32) };
        if ready == 0 {
            break;
        }
        if ready < 0 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(error);
        }
        if probe.revents & libc::POLLIN == 0 {
            break;
        }
        let mut bytes = [0; 256];
        let n = unsafe { libc::read(probe.fd, bytes.as_mut_ptr().cast(), bytes.len()) };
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

pub fn local_clipboard(text: &str) -> Option<&'static str> {
    if env::var_os("SSH_CONNECTION").is_some() || env::var_os("SSH_TTY").is_some() {
        return None;
    }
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
        let child = Command::new(program)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        if let Ok(mut child) = child {
            let sent = child
                .stdin
                .take()
                .is_some_and(|mut pipe| pipe.write_all(text.as_bytes()).is_ok());
            let success = child.wait().is_ok_and(|status| status.success());
            if sent && success {
                return Some(program);
            }
        }
    }
    None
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

pub fn scaled_runs(input: &str, level: u8) -> Vec<(usize, String)> {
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
        if grapheme.len() == 1 && grapheme.as_bytes()[0].is_ascii_graphic() || grapheme == " " {
            ascii.push_str(grapheme);
            if ascii.len() >= 7 {
                runs.extend(flush(&mut ascii, false));
            }
        } else {
            runs.extend(flush(&mut ascii, false));
            if text::grapheme_width(grapheme) > 0 && grapheme.len() <= 4096 {
                runs.extend(flush(&mut grapheme.to_owned(), true));
            }
        }
    }
    runs.extend(flush(&mut ascii, false));
    runs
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

pub struct Terminal {
    out: io::Stdout,
    mouse: bool,
    active: bool,
    enhanced_keys: bool,
    rows: Vec<Row>,
    cursor: Option<(usize, usize)>,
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
        };
        result.resume()?;
        Ok(result)
    }

    pub fn resume(&mut self) -> io::Result<()> {
        enable_raw_mode()?;
        self.active = true;
        self.rows.clear();
        self.cursor = None;
        self.write(if self.mouse {
            "\x1b[?1049h\x1b[?1000h\x1b[?1002h\x1b[?1006h\x1b[?25h\x1b[0m\x1b[2J"
        } else {
            "\x1b[?1049h\x1b[?25h\x1b[0m\x1b[2J"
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
        let sequence = if self.mouse {
            "\x1b[?2026l\x1b[?7h\x1b[?1006l\x1b[?1002l\x1b[?1000l\x1b[?25h\x1b[0m\x1b[?1049l"
        } else {
            "\x1b[?2026l\x1b[?7h\x1b[?25h\x1b[0m\x1b[?1049l"
        };
        let output = if self.enhanced_keys {
            self.write("\x1b[<u").and(self.write(sequence))
        } else {
            self.write(sequence)
        };
        let raw = disable_raw_mode();
        self.active = false;
        output.and(raw)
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
        if !changed.iter().any(|dirty| *dirty) && self.cursor == Some(cursor) {
            return Ok(());
        }
        let mut frame = String::from("\x1b[?2026h");
        if self.rows.is_empty() || self.rows.len() > height {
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
        frame.push_str("\x1b[0m\x1b[?7h");
        frame.push_str(&position(cursor.0, cursor.1));
        frame.push_str("\x1b[?2026l");
        self.write(&frame)?;
        self.rows = rows;
        self.cursor = Some(cursor);
        Ok(())
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.suspend();
    }
}
