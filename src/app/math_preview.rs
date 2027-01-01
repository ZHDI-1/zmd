//! Optional MathText preview for a single zoomed formula. The text grid stays
//! in place for navigation, selection and copy, even when rasterization fails.
use super::{App, Kind, View};
use crate::terminal::{ColorMode, position};
use base64::{Engine, engine::general_purpose::STANDARD};
use crossterm::{style::Color, terminal::window_size};
use std::{
    env,
    fmt::Write as _,
    io::{self, Read, Write as _},
    os::fd::AsRawFd,
    process::{Child, Command, Stdio},
    sync::Arc,
    time::{Duration, Instant},
};

const MAX_PNG: usize = 512 * 1024;
const SCRIPT: &str = include_str!("math_preview.py");

fn direct_kitty(present: impl Fn(&str) -> bool, term: &str) -> bool {
    term == "xterm-kitty"
        && present("KITTY_WINDOW_ID")
        && !["SSH_CONNECTION", "SSH_CLIENT", "SSH_TTY", "TMUX", "STY"]
            .into_iter()
            .any(present)
}

#[derive(PartialEq, Eq)]
struct Request {
    source: String,
    color: [u8; 3],
}

impl Request {
    fn from_zoom(app: &App) -> Option<Self> {
        let View::Zoom(id) = app.view else {
            return None;
        };
        if !app.config.kitty_math
            || app.capabilities.color == ColorMode::None
            || app.document.source_blocks.contains(&id)
            || !direct_kitty(
                |key| env::var_os(key).is_some(),
                &env::var("TERM").unwrap_or_default(),
            )
        {
            return None;
        }
        let Kind::Math { text, .. } = &app.doc.blocks.get(id)?.kind else {
            return None;
        };
        let Color::Rgb { r, g, b } = app.palette.text else {
            return None;
        };
        let text = text.trim();
        if text.is_empty() || text.len() > 4096 || text.contains('$') {
            return None;
        }
        Some(Self {
            source: text.to_owned(),
            color: [r, g, b],
        })
    }
}

/// One child at most. Drain the bounded nonblocking pipe from the existing
/// input loop, so a slow import cannot delay Esc, terminal resize or exit.
struct Job {
    child: Child,
    started: Instant,
    png: Vec<u8>,
}

impl Job {
    fn spawn(request: &Request) -> Option<Self> {
        let [r, g, b] = request.color;
        let python = env::split_paths(&env::var_os("PATH")?)
            .filter(|dir| dir.is_absolute())
            .map(|dir| dir.join("python3"))
            .find(|path| path.is_file())?;
        let child = Command::new(python)
            .args(["-I", "-c", SCRIPT])
            .arg(format!("#{r:02x}{g:02x}{b:02x}"))
            .current_dir("/")
            .env_remove("MATPLOTLIBRC")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let mut job = Self {
            child,
            started: Instant::now(),
            png: Vec::new(),
        };
        let fd = job.child.stdout.as_ref()?.as_raw_fd();
        // SAFETY: the pipe belongs to the live child handle and is not shared.
        unsafe {
            let flags = libc::fcntl(fd, libc::F_GETFL);
            if flags < 0 || libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) < 0 {
                return None;
            }
        }
        job.child
            .stdin
            .take()?
            .write_all(request.source.as_bytes())
            .ok()?;
        Some(job)
    }

    fn finished(&mut self) -> io::Result<bool> {
        if self.started.elapsed() > Duration::from_secs(6) {
            return Err(io::ErrorKind::TimedOut.into());
        }
        let remaining = MAX_PNG + 1 - self.png.len();
        let result = self
            .child
            .stdout
            .as_mut()
            .unwrap()
            .take(remaining as u64)
            .read_to_end(&mut self.png);
        if self.png.len() > MAX_PNG {
            return Err(io::ErrorKind::InvalidData.into());
        }
        match result {
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(false),
            Err(e) => Err(e),
            Ok(_) => match self.child.try_wait()? {
                Some(status) if !status.success() => Err(io::ErrorKind::InvalidData.into()),
                status => Ok(status.is_some()),
            },
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(Default)]
pub(super) struct Preview {
    request: Option<Request>,
    job: Option<Job>,
    png: Vec<u8>,
}

impl Preview {
    pub(super) fn poll(&mut self) -> bool {
        let Some(job) = &mut self.job else {
            return false;
        };
        match job.finished() {
            Ok(false) => return false,
            Ok(true) => self.png = std::mem::take(&mut job.png),
            Err(_) => self.png.clear(),
        }
        self.job = None;
        true
    }

    pub(super) fn frame(&mut self, app: &App) -> Option<Arc<str>> {
        let request = Request::from_zoom(app);
        if self.request != request {
            self.job = None;
            self.png.clear();
            self.job = request.as_ref().and_then(Job::spawn);
            self.request = request;
        }
        if self.png.is_empty() || app.overlay.is_some() || app.reviews_expanded {
            return None;
        }
        let y = app.lines.len() + 2;
        let available_rows = app.height.checked_sub(y + 1)?;
        let cell = window_size()
            .ok()
            .and_then(|s| {
                let w = s.width.checked_div(s.columns)?;
                let h = s.height.checked_div(s.rows)?;
                (w > 0 && h > 0).then_some((usize::from(w), usize::from(h)))
            })
            .unwrap_or((9, 18));
        placement(&self.png, app.width, y, available_rows, cell)
    }
}

fn placement(
    png: &[u8],
    width: usize,
    y: usize,
    available: usize,
    cell: (usize, usize),
) -> Option<Arc<str>> {
    if !png.starts_with(b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR") || png.len() > MAX_PNG {
        return None;
    }
    let w = u32::from_be_bytes(png.get(16..20)?.try_into().ok()?) as usize;
    let h = u32::from_be_bytes(png.get(20..24)?.try_into().ok()?) as usize;
    if !(1..=4096).contains(&w) || !(1..=2048).contains(&h) || available < 2 || width < 8 {
        return None;
    }
    let (cw, ch) = cell;
    let scale = (width.saturating_sub(4) as f64 * cw as f64 / w as f64)
        .min(available as f64 * ch as f64 / h as f64)
        .min(1.0);
    let cols = (w as f64 * scale / cw as f64).round().max(1.0) as usize;
    let rows = (h as f64 * scale / ch as f64).round().max(1.0) as usize;
    let mut out = position((width - cols) / 2, y);
    let data = STANDARD.encode(png);
    let mut chunks = data.as_bytes().chunks(4096).peekable();
    let mut first = true;
    while let Some(chunk) = chunks.next() {
        out.push_str("\x1b_G");
        if first {
            let _ = write!(
                out,
                "a=T,f=100,i={},C=1,c={cols},r={rows},",
                std::process::id()
            );
            first = false;
        }
        let more = usize::from(chunks.peek().is_some());
        let _ = write!(
            out,
            "q=2,m={more};{}\x1b\\",
            std::str::from_utf8(chunk).ok()?
        );
    }
    Some(out.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kitty_requires_direct_local_terminal() {
        let kitty = |name: &str| name == "KITTY_WINDOW_ID";
        assert!(direct_kitty(kitty, "xterm-kitty"));
        assert!(!direct_kitty(kitty, "screen-256color"));
        assert!(!direct_kitty(|_| false, "xterm-kitty"));
        for remote in ["SSH_CONNECTION", "SSH_TTY", "SSH_CLIENT", "TMUX", "STY"] {
            assert!(!direct_kitty(
                |key| kitty(key) || key == remote,
                "xterm-kitty"
            ));
        }
    }

    #[test]
    fn protocol_uses_bounded_chunks_and_stays_inside_free_rows() {
        let mut png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR".to_vec();
        png.extend(320_u32.to_be_bytes());
        png.extend(160_u32.to_be_bytes());
        png.resize(8000, 0xff);
        let wire = placement(&png, 40, 6, 4, (8, 16)).unwrap();
        assert!(wire.starts_with("\x1b[7;13H\x1b_Ga=T,f=100,"));
        assert!(wire.contains("C=1,c=16,r=4,q=2,m=1;"));
        let mut encoded = String::new();
        for chunk in wire.split("\x1b_G").skip(1) {
            let payload = chunk
                .strip_suffix("\x1b\\")
                .unwrap()
                .split_once(';')
                .unwrap()
                .1;
            assert!(payload.len() <= 4096);
            encoded.push_str(payload);
        }
        assert_eq!(wire.matches("m=0;").count(), 1);
        assert_eq!(STANDARD.decode(encoded).unwrap(), png);
        assert!(placement(&png, 40, 6, 1, (8, 16)).is_none());
        assert!(placement(&png[..20], 40, 6, 4, (8, 16)).is_none());
        assert!(placement(b"not PNG", 40, 6, 4, (8, 16)).is_none());
    }
}
