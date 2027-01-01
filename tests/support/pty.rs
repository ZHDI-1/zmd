use std::{
    fs::File,
    io::{self, Read, Write},
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::process::CommandExt,
    },
    path::Path,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

pub struct Pty {
    master: File,
    pub child: Child,
    capture: Vec<u8>,
}

impl Pty {
    pub fn launch(work: &Path, name: &str, options: &[&str], tmux: bool) -> io::Result<Self> {
        Self::with_editor(work, name, options, tmux, None)
    }

    pub fn with_editor(
        work: &Path,
        name: &str,
        options: &[&str],
        tmux: bool,
        editor: Option<&Path>,
    ) -> io::Result<Self> {
        Self::spawn(work, name, options, tmux, editor, true)
    }

    pub fn spawn(
        work: &Path,
        name: &str,
        options: &[&str],
        tmux: bool,
        editor: Option<&Path>,
        ssh: bool,
    ) -> io::Result<Self> {
        let mut master = -1;
        let mut slave = -1;
        let mut size = libc::winsize {
            ws_row: 19,
            ws_col: 82,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        // openpty returns a distinct owned descriptor for each side on success.
        if unsafe {
            libc::openpty(
                &mut master,
                &mut slave,
                std::ptr::null_mut(),
                std::ptr::null_mut() as _,
                std::ptr::addr_of_mut!(size) as _,
            )
        } != 0
        {
            return Err(io::Error::last_os_error());
        }
        let master = unsafe { File::from_raw_fd(master) };
        let slave = unsafe { File::from_raw_fd(slave) };
        let mut command = Command::new(env!("CARGO_BIN_EXE_zmd"));
        command
            .args(options)
            .arg(name)
            .current_dir(work)
            .env("TERM", "xterm-256color")
            .env("COLORTERM", "truecolor")
            .env("XDG_CONFIG_HOME", work.join("config"))
            .env("XDG_STATE_HOME", work.join("state"))
            .env("ZMD_NO_UPDATE_CHECK", "1")
            .env_remove("SSH_CONNECTION")
            .env_remove("SSH_TTY")
            .env_remove("TMUX")
            .env_remove("COLORFGBG")
            .env_remove("NO_COLOR")
            .env_remove("STY")
            .stdin(Stdio::from(slave.try_clone()?))
            .stdout(Stdio::from(slave.try_clone()?))
            .stderr(Stdio::from(slave));
        if ssh {
            command.env("SSH_CONNECTION", "pty test");
        }
        if let Some(editor) = editor {
            command.env("VISUAL", editor);
        }
        if tmux {
            command
                .env("TMUX", "/tmp/pty-test,1,0")
                .env("TMUX_PANE", "%7");
        }
        if name == "-" {
            command.stdin(Stdio::piped());
        }
        // The child needs its own controlling terminal, including when the test runner has one.
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() < 0 || libc::ioctl(1, libc::TIOCSCTTY as _, 0) < 0 {
                    Err(io::Error::last_os_error())
                } else {
                    Ok(())
                }
            });
        }
        let child = command.spawn()?;
        Ok(Self {
            master,
            child,
            capture: Vec::new(),
        })
    }

    pub fn send(&mut self, string: &str) {
        self.master.write_all(string.as_bytes()).unwrap();
    }

    pub fn until(&mut self, needle: &str) -> Vec<u8> {
        let remaining = Duration::from_secs(8);
        let start = Instant::now();
        loop {
            if let Some(at) = self
                .capture
                .windows(needle.len())
                .position(|window| window == needle.as_bytes())
            {
                return self.capture.drain(..at + needle.len()).collect();
            }
            let timeout = remaining.checked_sub(start.elapsed()).unwrap_or_default();
            let mut poll = libc::pollfd {
                fd: self.master.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            if timeout.is_zero()
                || unsafe { libc::poll(&mut poll, 1, timeout.as_millis() as i32) } <= 0
            {
                break;
            }
            let mut data = [0; 4096];
            match self.master.read(&mut data) {
                Ok(n) if n > 0 => self.capture.extend_from_slice(&data[..n]),
                _ => break,
            }
        }
        panic!(
            "PTY did not emit {needle:?}. Received {:?}",
            String::from_utf8_lossy(&self.capture)
        );
    }

    pub fn quit(&mut self) {
        self.send("q");
        self.until("\x1b[?1049l");
        assert!(self.child.wait().unwrap().success());
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}
