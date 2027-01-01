#![cfg(unix)]

#[path = "support/pty.rs"]
mod harness;
use harness::Pty;
use std::{fs, io::Write};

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
    assert!(frame.ends_with("\x1b[2;3H\x1b[?2026l"), "{frame:?}");
    pty.send("j");
    let second_frame = String::from_utf8(pty.until("\x1b[?2026l")).unwrap();
    assert!(
        second_frame.ends_with("\x1b[3;3H\x1b[?2026l"),
        "{second_frame:?}"
    );
    assert!(second_frame.contains("▏"), "blank row must keep left gutter marker: {second_frame:?}");
    pty.send("jVy");
    pty.until("\x1bPtmux;\x1b\x1b]52;c;Q29weSB0aGlzIGxpbmU=\x07\x1b\\");
    pty.quit();
}

#[test]
fn tty_review_pastes_multiline_text_as_one_edit_and_exports_over_tmux() {
    use base64::{Engine, engine::general_purpose::STANDARD};

    let work = tempfile::tempdir().unwrap();
    let path = work.path().join("review.md");
    let original = "first occurrence and second occurrence\n";
    fs::write(&path, original).unwrap();
    let mut pty = Pty::launch(work.path(), "review.md", &["--osc66", "off"], true).unwrap();
    pty.until("\x1b[c");
    pty.send("\x1b]11;rgb:ffff/ffff/ffff\x07\x1b[0n\x1b[?62;1c");
    pty.until("\x1b[?2026l");
    // Select the second occurrence. Undo must remove both pasted lines.
    pty.send("wwwwvec\x1b[200~discard\nthis\x1b[201~\x1a");
    pty.send("\x1b[200~first line\n第二行\x1b[201~\x13");
    pty.until("Comment saved");
    pty.send("gY");
    pty.until("\x1bPtmux;\x1b\x1b]52;c;");
    let mut encoded = pty.until("\x07");
    encoded.pop();
    let feedback = String::from_utf8(STANDARD.decode(encoded).unwrap()).unwrap();
    assert!(feedback.contains("> occurrence\n\n   first line\n   第二行"), "{feedback:?}");
    assert!(!feedback.contains("discard"));
    pty.quit();
    let store = zmd::navigation::Positions::new(Some(work.path().join("state/zmd")));
    let comments = store.reviews(&path);
    assert_eq!(comments[0].anchor.byte_range, Some((28, 38)));
    assert_eq!(comments[0].anchor.prefix_ctx, "first occurrence and second ");
    assert_eq!(fs::read_to_string(path).unwrap(), original);
}

#[test]
fn tty_keeps_a2_cursor_gutter_marker_and_dynamic_footnote_preview() {
    let work = tempfile::tempdir().unwrap();
    fs::write(
        work.path().join("note.md"),
        "See[^2].\n\n|k|\n|-|\n|v|\n\n[^2]: Second footnote text.\n",
    )
    .unwrap();
    let mut pty = Pty::launch(
        work.path(),
        "note.md",
        &[
            "--osc66",
            "off",
            "--theme",
            "paper",
            "--table-style",
            "cards",
            "--card-width",
            "32",
        ],
        false,
    )
    .unwrap();
    pty.until("\x1b[c");
    pty.send("\x1b]11;rgb:ffff/ffff/ffff\x07\x1b[0n\x1b[?62;1c");
    let f1 = String::from_utf8(pty.until("\x1b[?2026l")).unwrap();
    // Footnote preview shows dynamic ² with Nerd Font bookmark icon instead of hardcoded ¹.
    assert!(f1.contains("󰃀 ²  Second footnote text."), "{f1:?}");
    // Cursor starts on prose at col 3, gutter marker ▏ at row 2 col 1.
    assert!(f1.contains("\x1b[2;1H"), "{f1:?}");
    assert!(f1.ends_with("\x1b[2;3H\x1b[?2026l"), "{f1:?}");
    // Move to blank row (row 3): marker ▏ stays at col 1, cursor stays at col 3 (A2).
    pty.send("j");
    let f2 = String::from_utf8(pty.until("\x1b[?2026l")).unwrap();
    assert!(f2.contains("\x1b[3;1H") && f2.contains("▏"), "{f2:?}");
    assert!(f2.ends_with("\x1b[3;3H\x1b[?2026l"), "{f2:?}");
    // Move to narrow centered card caption (row 4): marker ▏ stays anchored at col 1 (document gutter).
    pty.send("j");
    let f3 = String::from_utf8(pty.until("\x1b[?2026l")).unwrap();
    assert!(f3.contains("\x1b[4;1H") && f3.contains("▏"), "{f3:?}");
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
    assert!(frame.contains("\x1b[0;48;2;251;241;199m"));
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
    pty.until("+2 lines");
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
    fs::write(&editor, "#!/bin/sh\nprintf '%s\\n' \"$1\" \"$2\" > editor.args\nprintf '\\nAppended by editor.\\n' >> \"$3\"\n").unwrap();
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
        "+3\n--\n"
    );
    pty.quit();
}

#[test]
fn tty_repeated_adjacent_footnote_preview_does_not_concatenate_marks() {
    let work = tempfile::tempdir().unwrap();
    fs::write(
        work.path().join("repeat.md"),
        "Lead line.\n\nStart[^12][^12] End[^12].\n\n[^12]: RepeatPreview\n",
    )
    .unwrap();
    let mut pty = Pty::launch(
        work.path(),
        "repeat.md",
        &["--osc66", "off", "--theme", "paper"],
        false,
    )
    .unwrap();
    pty.until("\x1b[c");
    pty.send("\x1b]11;rgb:ffff/ffff/ffff\x07\x1b[0n\x1b[?62;1c");
    pty.until("\x1b[?2026l");
    // Move down to `Start¹²¹² End¹².` and right onto `¹` so the footnote hover preview paints.
    pty.send("jjlllll");
    let frame = String::from_utf8(pty.until("RepeatPreview")).unwrap();
    assert!(
        frame.contains(" ¹²  RepeatPreview"),
        "expected single ¹² mark in hover preview: {frame:?}"
    );
    assert!(
        !frame.contains("¹²¹²  RepeatPreview"),
        "hover preview concatenated adjacent footnote marks: {frame:?}"
    );
    pty.quit();
}

#[test]
fn an_older_reader_saving_last_preserves_the_newer_anchor() {
    let work = tempfile::tempdir().unwrap();
    let path = work.path().join("shared.md");
    fs::write(&path, "First\n\nSecond\n\nThird\n").unwrap();
    let open = || {
        let mut pty = Pty::launch(work.path(), "shared.md", &["--osc66", "off"], false).unwrap();
        pty.until("\x1b[c");
        pty.send("\x1b]11;rgb:ffff/ffff/ffff\x07\x1b[0n\x1b[?62;1c");
        pty.until("\x1b[?2026l");
        pty
    };
    let mut older = open();
    older.send("G");
    older.until("L5");
    std::thread::sleep(std::time::Duration::from_millis(5));
    let mut newer = open();
    newer.send("jj");
    newer.until("L3");
    newer.quit();
    older.quit();

    let positions =
        zmd::navigation::Positions::new(Some(work.path().join("state/zmd/positions.json")));
    assert_eq!(positions.get(&path).anchor.source, 3);
}
