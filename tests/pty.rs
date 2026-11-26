#![cfg(unix)]

use std::{
    fs::{self, File},
    io::{self, Read, Write},
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::process::CommandExt,
    },
    path::Path,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

struct Pty {
    master: File,
    child: Child,
    capture: Vec<u8>,
}

impl Pty {
    fn launch(work: &Path, name: &str, options: &[&str], tmux: bool) -> io::Result<Self> {
        Self::with_editor(work, name, options, tmux, None)
    }

    fn with_editor(
        work: &Path,
        name: &str,
        options: &[&str],
        tmux: bool,
        editor: Option<&Path>,
    ) -> io::Result<Self> {
        let mut master = -1;
        let mut slave = -1;
        let size = libc::winsize {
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
                std::ptr::null(),
                &size,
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
            .env("XDG_CONFIG_HOME", work.join("config"))
            .env("XDG_STATE_HOME", work.join("state"))
            .env("SSH_CONNECTION", "pty test")
            .env_remove("TMUX")
            .env_remove("COLORFGBG")
            .env_remove("STY")
            .stdin(Stdio::from(slave.try_clone()?))
            .stdout(Stdio::from(slave.try_clone()?))
            .stderr(Stdio::from(slave));
        if let Some(editor) = editor {
            command.env("VISUAL", editor);
        }
        if tmux {
            command.env("TMUX", "/tmp/pty-test,1,0");
        }
        if name == "-" {
            command.stdin(Stdio::piped());
        }
        // The child needs its own controlling terminal, including when the test runner has one.
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() < 0 || libc::ioctl(1, libc::TIOCSCTTY, 0) < 0 {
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

    fn send(&mut self, string: &str) {
        self.master.write_all(string.as_bytes()).unwrap();
    }

    fn until(&mut self, needle: &str) -> Vec<u8> {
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

    fn quit(&mut self) {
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

#[test]
fn tty_uses_real_cursor_no_mouse_and_semantic_osc52() {
    let work = tempfile::tempdir().unwrap();
    fs::write(
        work.path().join("reader.md"),
        "First line\n\nCopy this line\n\nLast line\n",
    )
    .unwrap();
    let mut pty = Pty::launch(
        work.path(),
        "reader.md",
        &["--osc66", "off", "--theme", "terminal"],
        true,
    )
    .unwrap();
    let query = pty.until("\x1b[c");
    assert!(!query.windows(3).any(|window| window == b"66;"));
    assert!(!String::from_utf8_lossy(&query).contains("\x1b[?1000h"));
    pty.send("\x1b]11;rgb:ffff/ffff/ffff\x07\x1b[0n\x1b[?62;1c");
    let first_frame = pty.until("\x1b[?2026l");
    let frame = String::from_utf8_lossy(&first_frame);
    assert!(frame.contains("\x1b[?2026h"));
    assert!(frame.contains("First line"));
    assert!(!frame.contains("First line  "));
    assert!(frame.ends_with("\x1b[2;2H\x1b[?2026l"), "{frame:?}");
    pty.send("j");
    let second_frame = String::from_utf8(pty.until("\x1b[?2026l")).unwrap();
    assert!(
        second_frame.ends_with("\x1b[3;1H\x1b[?2026l"),
        "{second_frame:?}"
    );
    pty.send("jVy");
    pty.until("\x1bPtmux;\x1b\x1b]52;c;Q29weSB0aGlzIGxpbmU=\x07\x1b\\");
    pty.quit();
}

#[test]
fn tty_detects_osc66_under_tmux_and_restores_terminal() {
    let work = tempfile::tempdir().unwrap();
    fs::write(
        work.path().join("reader.md"),
        "# 标题 Heading\n\nSome text.\n",
    )
    .unwrap();
    let mut pty = Pty::launch(work.path(), "reader.md", &["--mouse"], true).unwrap();
    let query = String::from_utf8(pty.until("\x1b[c")).unwrap();
    assert!(query.contains("\x1b[?1000h"));
    assert!(query.contains("\x1b[6n\x1b]66;w=2; \x07\x1b[6n\x1b]66;s=2; \x07\x1b[6n"));
    pty.send("\x1b]11;rgb:ffff/ffff/ffff\x1b\\\x1b[1;1R\x1b[1;3R\x1b[1;5R\x1b[0n\x1b[?62;1c");
    let frame = String::from_utf8(pty.until("\x1b[?2026l")).unwrap();
    assert!(frame.contains("\x1b]66;s=2:w=2;标\x1b\\"));
    assert!(frame.contains("\x1b]66;s=2:w=2;题\x1b\\"));
    assert!(frame.contains("gruvbox-light"));
    assert!(!frame.contains("\x1b[?7l"));
    assert!(frame.contains("\x1b[?7h"));
    pty.quit();
}

#[test]
fn parent_directory_watch_handles_atomic_rename_and_keeps_the_heading_anchor() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("live.md");
    fs::write(
        &path,
        "# Heading\n\nThe watched phrase\n\n## Another\n\nEnd.\n",
    )
    .unwrap();
    let mut pty = Pty::launch(temp.path(), "live.md", &["--osc66", "off"], false).unwrap();
    pty.until("\x1b[c");
    pty.send("\x1b]11;rgb:1111/1111/1111\x07\x1b[0n\x1b[?62c");
    pty.until("\x1b[?2026l");
    pty.send("/watched\r");
    pty.until("Match 1 / 1");
    let updated = temp.path().join("editor-tmp");
    fs::write(&updated, "# Intro\n\nInserted ahead of the reading anchor.\n\n# Heading\n\nThe watched phrase\n\n## Another\n\nEnd.\n").unwrap();
    fs::rename(updated, path).unwrap();
    let frame = String::from_utf8_lossy(&pty.until("Reloaded")).into_owned();
    assert!(frame.contains("L7"), "{frame:?}");
    let csi = regex::Regex::new(r"\x1b\[[?;0-9]*[a-zA-Z]").unwrap();
    assert!(csi.replace_all(&frame, "").contains("The watched phrase"));
    pty.quit();
}

#[test]
fn piped_markdown_keeps_the_tty_and_disambiguates_ctrl_i_and_tab() {
    let temp = tempfile::tempdir().unwrap();
    let mut pty = Pty::launch(
        temp.path(),
        "-",
        &["--osc66", "off", "--theme", "terminal"],
        false,
    )
    .unwrap();
    pty.child
        .stdin
        .take()
        .unwrap()
        .write_all(b"# First\n\nInitial prose.\n\n# Second\n\nLast prose.\n")
        .unwrap();
    pty.until("\x1b[c");
    pty.send("\x1b]11;rgb:0000/0000/0000\x07\x1b[?0u\x1b[0n\x1b[?62c");
    pty.until("\x1b[>1u");
    pty.until("\x1b[?2026l");
    pty.send("]h");
    pty.until("L5");
    pty.until("\x1b[?2026l");
    pty.send("\x0f");
    pty.until("L1");
    pty.until("\x1b[?2026l");
    pty.send("\x1b[105;5u");
    pty.until("L5");
    pty.until("\x1b[?2026l");
    pty.send("\t");
    pty.until("0 sections");
    pty.send("q");
    pty.until("\x1b[<u");
    pty.until("\x1b[?1049l");
    assert!(pty.child.wait().unwrap().success());
}

#[test]
fn editor_gets_the_active_source_line_and_returns_to_the_updated_document() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("edit.md");
    fs::write(&source, "# Root\n\nNeedle at this source line.\n").unwrap();
    let editor = temp.path().join("editor");
    fs::write(&editor, "#!/bin/sh\nprintf '%s\\n' \"$1\" > editor.args\nprintf '\\nAppended by editor.\\n' >> \"$2\"\n").unwrap();
    fs::set_permissions(&editor, fs::Permissions::from_mode(0o700)).unwrap();
    let mut pty = Pty::with_editor(
        temp.path(),
        "edit.md",
        &["--osc66", "off"],
        false,
        Some(&editor),
    )
    .unwrap();
    pty.until("\x1b[c");
    pty.send("\x1b]11;rgb:1111/1111/1111\x07\x1b[0n\x1b[?62c");
    pty.until("\x1b[?2026l");
    pty.send("/Needle\re");
    pty.until("\x1b[?1049l");
    pty.until("\x1b[?1049h");
    let frame = String::from_utf8_lossy(&pty.until("Reloaded")).into_owned();
    assert!(frame.contains("Appended by editor."));
    assert!(frame.contains("L3"));
    assert_eq!(
        fs::read_to_string(temp.path().join("editor.args")).unwrap(),
        "+3\n"
    );
    pty.quit();
}
