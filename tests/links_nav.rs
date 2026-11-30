use std::{fs, path::Path};

use zmd::{
    app::{Action, App},
    config::{CodeLinks, Config},
    document::Document,
    navigation::{self, Destination, Positions},
    terminal::Capabilities,
    text::Target,
    theme::{Role, Surface},
};

fn app(source: &str, path: Option<&Path>, root: Option<&Path>, size: (usize, usize)) -> App {
    App::new(
        source.into(),
        path.map(Path::to_path_buf),
        root.map(Path::to_path_buf),
        Config {
            live_reload: false,
            ..Config::default()
        },
        Capabilities::default(),
        size,
        Positions::new(None),
    )
}

fn keys(app: &mut App, keys: &[&str]) -> Action {
    keys.iter().fold(Action::None, |_, key| app.key(key))
}

fn search(app: &mut App, input: &str, finish: &str) {
    app.key("/");
    for ch in input.chars() {
        app.key(&ch.to_string());
    }
    if !finish.is_empty() {
        app.key(finish);
    }
}

fn code() -> String {
    (1..=32)
        .map(|line| format!("let source_line_{line:02} = {line};\n"))
        .collect()
}

fn visible(app: &App) -> String {
    app.lines
        .iter()
        .map(|line| line.plain(0, 500))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn wrapped_bare_links_open_the_editor_on_their_markdown_line() {
    let input = "# Notes\n\nIntroductory text\nhttps://example.org/a/long/path/typography\n\n> **https://example.org/other/continuation**\n";
    let path = Path::new("notes.md");
    let mut app = app(input, Some(path), None, (24, 12));
    for (word, line) in [("typography", 4), ("continuation", 6)] {
        search(&mut app, word, "Enter");
        assert!(matches!(app.key("e"), Action::Editor(_, actual, _) if actual == line));
    }
}

#[test]
fn resolver_handles_uri_components_code_modes_directories_and_literal_delimiters() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let from = root.join("From.md");
    let markdown = root.join("README.md");
    let source = root.join("foo.rs");
    let text = root.join("Makefile");
    fs::write(&markdown, "# Setup\n").unwrap();
    fs::write(&source, code()).unwrap();
    fs::write(&text, "all:\n\t@true\n").unwrap();
    fs::write(root.join("a b?中文.md"), "# 中文\n").unwrap();
    fs::write(root.join("small.unknown"), "just UTF-8\n").unwrap();
    fs::write(root.join("binary.unknown"), [0, 1]).unwrap();
    fs::write(root.join("fake.png"), "looks textual").unwrap();
    fs::create_dir(root.join("docs")).unwrap();
    let resolve = |raw: &str, mode| {
        navigation::destination_with_mode(
            &Target::Link(raw.into()),
            Some(&from),
            Some(root),
            &[],
            mode,
        )
    };
    for mode in [CodeLinks::Reader, CodeLinks::Editor] {
        assert_eq!(
            resolve("README.md?plain=1#setup", mode),
            Destination::Document(markdown.clone(), Some("setup".into()))
        );
        assert_eq!(
            resolve(&format!("file://{}#setup", markdown.display()), mode),
            Destination::Document(markdown.clone(), Some("setup".into()))
        );
        assert_eq!(
            resolve("a%20b%3F%E4%B8%AD%E6%96%87.md#%E4%B8%AD%E6%96%87", mode),
            Destination::Document(root.join("a b?中文.md"), Some("中文".into()))
        );
        assert_eq!(
            resolve("./docs/", mode),
            Destination::Directory(root.join("docs"))
        );
        assert_eq!(
            resolve("file://remotehost/a.md", mode),
            Destination::Unsupported
        );
        assert_eq!(resolve("https:garbage", mode), Destination::Unsupported);
        assert_eq!(
            resolve("https:///some/path", mode),
            Destination::Unsupported
        );
        assert_eq!(
            resolve("https://example.org?q=x#y", mode),
            Destination::External("https://example.org?q=x#y".into())
        );
        assert!(!navigation::external_url("-https://example.org"));
    }
    for spec in [
        "foo.rs:10-20".into(),
        format!("file://localhost{}#L10-L20", source.display()),
    ] {
        assert_eq!(
            resolve(&spec, CodeLinks::Reader),
            Destination::Source(source.clone(), Some(10..=20))
        );
        assert_eq!(
            resolve(&spec, CodeLinks::Editor),
            Destination::Editor(source.clone(), 10)
        );
    }
    assert_eq!(
        resolve("Makefile", CodeLinks::Reader),
        Destination::Source(text, None)
    );
    assert_eq!(
        resolve("small.unknown", CodeLinks::Reader),
        Destination::Source(root.join("small.unknown"), None)
    );
    assert_eq!(
        resolve("binary.unknown", CodeLinks::Reader),
        Destination::File(root.join("binary.unknown"))
    );
    assert_eq!(
        resolve("fake.png", CodeLinks::Reader),
        Destination::File(root.join("fake.png"))
    );
    for (input, expected) in [
        ("#L10-L20", Some(10..=20)),
        ("#L10", Some(10..=10)),
        ("#10-20", Some(10..=20)),
        ("#10", Some(10..=10)),
        (":10-20", Some(10..=20)),
        (":10", Some(10..=10)),
        ("L20-L10", None),
        ("0", None),
        ("2026x", None),
    ] {
        assert_eq!(navigation::parse_line_range(input), expected, "{input}");
    }
}

#[test]
fn named_anchors_take_precedence_over_generated_slugs_and_line_syntax() {
    let doc = Document::parse(
        concat!(
            "# Start\n\n<a id=\"custom-html\"></a>\n\n# 2026\n\n",
            "## Version²\n\n## Something else {#custom-id}\n\n",
            "A paragraph. ^block\n\n$$\na=b \\label{eq:x}\n$$\n",
        )
        .into(),
    );
    for (fragment, line) in [
        ("#custom-html", 3),
        ("#2026", 5),
        ("version", 7),
        ("version²", 7),
        ("custom-id", 9),
        ("^block", 11),
        ("eq:x", 13),
        ("L2-L3", 2),
    ] {
        assert_eq!(
            navigation::anchor_line(&doc, fragment),
            Some(line),
            "{fragment} {:?}",
            doc.anchors
        );
    }
    assert_eq!(navigation::anchor_line(&doc, "#3000"), None);
}

#[test]
fn source_history_round_trips_wrapped_link_cursor_viewport_and_range() {
    let temp = tempfile::tempdir().unwrap();
    let root_buf = fs::canonicalize(temp.path()).unwrap();
    let root = root_buf.as_path();
    let from = root.join("from.md");
    let source = root.join("foo.rs");
    let doc = root.join("other.md");
    fs::write(&source, code()).unwrap();
    fs::write(&doc, "# Main\n\n## Section\n\nContents\n").unwrap();
    let input = format!(
        "First\n\n{}[open source on this visual row](file://{}#L10-L20)\n\n[missing](other.md#bad) [Valid](file://{}#section)\n\n{}",
        "word ".repeat(48),
        source.display(),
        doc.display(),
        "tail\n\n".repeat(20),
    );
    fs::write(&from, &input).unwrap();
    let mut app = app(&input, Some(&from), None, (37, 9));
    keys(&mut app, &["]", "l", "l", "l", "z", "z"]);
    let place = (app.cursor, app.top, app.active_line().plain(0, 100));
    assert!(place.0.col > 0 && place.1 > 0);
    app.key("Enter");
    assert_eq!(app.path.as_deref(), Some(source.as_path()));
    assert!(app.doc.is_source);
    assert_eq!(app.source_line(), 10);
    let highlights: Vec<_> = app
        .lines
        .iter()
        .filter(|line| line.surface == Some(Surface::LineHighlight))
        .map(|line| line.source)
        .collect();
    assert_eq!(highlights, (10..=20).collect::<Vec<_>>());
    assert!(
        app.active_line()
            .content
            .iter()
            .any(|glyph| matches!(glyph.style.role, Role::Syntax(_)))
    );
    app.key("Ctrl-o");
    assert_eq!(
        (app.cursor, app.top, app.active_line().plain(0, 100)),
        place
    );
    app.key("Ctrl-i");
    assert_eq!(app.source_line(), 10);
    app.key("Ctrl-o");
    app.key("Alt-i");
    assert_eq!(app.source_line(), 10);
    app.key("Ctrl-o");
    keys(&mut app, &["]", "l", "Enter"]);
    assert_eq!(app.path.as_deref(), Some(from.as_path()));
    app.key("Alt-i");
    assert_eq!(app.path.as_deref(), Some(source.as_path()));
    app.key("Ctrl-o");
    keys(&mut app, &["]", "l", "]", "l", "Enter"]);
    assert_eq!(app.path.as_deref(), Some(doc.as_path()));
    assert_eq!(app.source_line(), 3);
}

#[test]
fn wiki_qualification_dotted_names_embeds_ambiguity_and_backlinks() {
    let temp = tempfile::tempdir().unwrap();
    let root_buf = fs::canonicalize(temp.path()).unwrap();
    let root = root_buf.as_path();
    for sub in ["sub", "elsewhere", "nested", "no-index", "with-index"] {
        fs::create_dir(root.join(sub)).unwrap();
    }
    let from = root.join("nested/From.md");
    let sub_page = root.join("sub/Page.md");
    let input = concat!(
        "Go [[sub/Page#Good|qualified]]\n\n[[API.v2]]\n\n[[Page#Good]]\n\n",
        "![[Embed#Included]]\n\n[Index](../with-index/) [Scoped](../no-index/)\n",
    );
    for (file, text) in [
        ("nested/From.md", input),
        ("sub/Page.md", "# Good\n\nChosen page\n"),
        ("elsewhere/Page.md", "# Good\n\nUnrelated page\n"),
        ("API.v2.md", "# Version Two\n"),
        ("Embed.md", "# Included\n"),
        ("no-index/Guide.md", "# Scoped guide\n"),
        ("with-index/README.md", "# Directory index\n"),
        (
            "More.md",
            "# Reference\n\n[Other link](sub/Page.md?plain=1#good)\n\n`[[sub/Page]]`\n",
        ),
    ] {
        fs::write(root.join(file), text).unwrap();
    }
    let files = navigation::files(root);
    let dest = |value| {
        navigation::destination_with_mode(
            &Target::Wiki(value),
            Some(&from),
            Some(root),
            &files,
            CodeLinks::Reader,
        )
    };
    assert_eq!(
        dest("sub/Page".into()),
        Destination::Document(sub_page.clone(), None)
    );
    assert_eq!(
        dest("API.v2".into()),
        Destination::Document(root.join("API.v2.md"), None)
    );
    assert!(
        matches!(dest("Page".into()), Destination::Ambiguous(candidates, _) if candidates.len() == 2)
    );
    assert_eq!(
        dest("wrong/Page".into()),
        Destination::Document(root.join("nested/wrong/Page.md"), None)
    );

    let backlinks = navigation::backlinks(&sub_page, &files, Some(root));
    assert_eq!(backlinks.len(), 2, "{backlinks:?}");
    assert!(
        backlinks
            .iter()
            .any(|link| link.source_path == from && link.line_number == 1)
    );

    let mut app = app(input, Some(&from), Some(root), (80, 15));
    keys(&mut app, &["g", "l", "q", "u", "a", "l", "Enter", "Enter"]);
    assert_eq!(app.path.as_deref(), Some(sub_page.as_path()));
    keys(&mut app, &["g", "b", "M", "o", "r", "e", "Enter"]);
    assert_eq!(app.path.as_deref(), Some(root.join("More.md").as_path()));
    assert_eq!(app.source_line(), 3);
    app.key("Ctrl-o");
    app.key("Ctrl-o");
    keys(&mut app, &["g", "l", "#", "G", "o", "o", "d", "Enter"]);
    // The ambiguous Page entry follows the qualified occurrence in document order.
    if app.source_line() == 1 {
        keys(&mut app, &["]", "l", "]", "l"]);
    }
    assert_eq!(app.source_line(), 5);
    app.key("Enter");
    keys(&mut app, &["s", "u", "b", "Enter"]);
    assert_eq!(app.path.as_deref(), Some(sub_page.as_path()));
    app.key("Ctrl-o");
    keys(&mut app, &["]", "l", "Enter"]);
    assert_eq!(app.path.as_deref(), Some(root.join("Embed.md").as_path()));
    app.key("Ctrl-o");
    keys(&mut app, &["]", "l", "Enter"]);
    assert_eq!(
        app.path.as_deref(),
        Some(root.join("with-index/README.md").as_path())
    );
    app.key("Ctrl-o");
    keys(&mut app, &["]", "l", "Enter", "Enter"]);
    assert_eq!(
        app.path.as_deref(),
        Some(root.join("no-index/Guide.md").as_path())
    );
}

#[test]
fn link_keys_spoilers_rich_footnotes_and_deferred_reload() {
    let temp = tempfile::tempdir().unwrap();
    let root_buf = fs::canonicalize(temp.path()).unwrap();
    let root = root_buf.as_path();
    let path = root.join("read.md");
    fs::write(root.join("foo.rs"), code()).unwrap();
    fs::write(root.join("dest.md"), "# Destination\n").unwrap();
    let input = concat!(
        "Lead [one](dest.md \"First title\")[two](dest.md)\n\n",
        "foo.rs:10-20\n\n||Secret||\n\n",
        "Footnote[^a].\n\n",
        "[^a]: A rich note.\n\n",
        "    - [open note link](dest.md)\n\n",
        "    | Column |\n    | ------ |\n    | Value  |\n\n",
        "    ```rust\n    let inside_note = 42;\n    ```\n",
    );
    fs::write(&path, input).unwrap();
    let mut app = app(input, Some(&path), None, (80, 13));
    keys(&mut app, &["]", "l"]);
    let first = app.cursor;
    assert_eq!(
        keys(&mut app, &["g", "y"]),
        Action::Copy(root.join("dest.md").display().to_string())
    );
    assert_eq!(app.last_yank.as_deref(), root.join("dest.md").to_str());
    assert_eq!(
        keys(&mut app, &["g", "x"]),
        Action::OpenFile(root.join("dest.md"))
    );
    keys(&mut app, &["]", "l"]);
    assert!(app.cursor.col > first.col);
    keys(&mut app, &["[", "l"]);
    assert_eq!(app.cursor, first);

    app.start_at(3, None);
    keys(&mut app, &["g", "f"]);
    assert!(app.doc.is_source);
    assert_eq!(app.source_line(), 10);
    app.key("Ctrl-o");
    app.start_at(5, None);
    assert!(visible(&app).contains("░░░░░░"));
    app.key("Enter");
    assert!(visible(&app).contains("Secret"));
    keys(&mut app, &["g", "s"]);
    assert!(visible(&app).contains("░░░░░░"));

    app.start_at(7, None);
    let reference = (app.cursor, app.top);
    app.key("Enter");
    let rendered = visible(&app);
    for text in [
        "rich note",
        "open note link",
        "Column",
        "Value",
        "inside_note",
    ] {
        assert!(rendered.contains(text), "{text}: {rendered}");
    }
    keys(&mut app, &["]", "l", "Enter"]);
    assert_eq!(app.path.as_deref(), Some(root.join("dest.md").as_path()));
    app.key("Ctrl-o");
    assert!(visible(&app).contains("inside_note"));
    app.key("Esc");
    assert_eq!(app.path.as_deref(), Some(path.as_path()));
    assert_eq!((app.cursor, app.top), reference);

    app.key("v");
    assert!(app.reload("Updated source".into()));
    assert_eq!(app.doc.source, input);
    app.key("Esc");
    assert_eq!(app.doc.source, "Updated source");
}

#[test]
fn incremental_search_finds_hidden_text_after_reflow() {
    let input = "# Folded\n\nA long sentence that wraps differently at each width. Hidden needle.\n";
    let mut app = app(input, None, None, (32, 12));
    keys(&mut app, &["z", "M"]);
    search(&mut app, "absent", "");
    app.resize(72, 14);
    for _ in 0.."absent".len() {
        app.key("Backspace");
    }
    keys(&mut app, &["n", "e", "e", "d", "l", "e"]);
    assert_eq!(app.source_line(), 3);
    assert!(app.active_line().plain(0, 72).contains("needle"));
    app.key("Esc");
    assert!(!visible(&app).contains("Hidden needle"));
}

#[test]
fn visible_search_ignores_link_urls_restores_folds_and_keeps_yank_motion_pure() {
    let input = "[xyz](xyz) xyz\n\n# Folded\n\nHidden needle\n\n## Inner\n\nOther text\n";
    let mut app = app(input, None, None, (50, 10));
    search(&mut app, "xyz", "Enter");
    let first = app.cursor;
    app.key("n");
    assert!(app.cursor.col > first.col);
    app.key("n");
    assert_eq!(app.cursor, first);
    search(&mut app, "raw:re:^\\[xyz\\]\\(xyz\\)", "Enter");
    assert_eq!(app.source_line(), 1);

    keys(&mut app, &["z", "M", "g", "g"]);
    assert!(!visible(&app).contains("Hidden needle"));
    search(&mut app, "needle", "");
    assert_eq!(app.source_line(), 5);
    assert!(visible(&app).contains("Hidden needle"));
    app.key("Esc");
    assert_eq!(app.source_line(), 1);
    assert!(!visible(&app).contains("Hidden needle"));

    keys(&mut app, &["]", "h", "Ctrl-o"]);
    assert_eq!(app.source_line(), 1);
    let _ = keys(&mut app, &["y", "2", "]", "h"]);
    assert_eq!(app.source_line(), 1);
    assert!(!visible(&app).contains("Hidden needle"));
    app.key("Alt-i");
    assert_eq!(app.source_line(), 3);
    app.key("Ctrl-o");
    let _ = keys(&mut app, &["y", "]", "]"]);
    app.key("Alt-i");
    assert_eq!(app.source_line(), 3);
}

#[test]
fn link_picker_unfolds_and_zoom_follows_links_with_history() {
    let temp = tempfile::tempdir().unwrap();
    let root_buf = fs::canonicalize(temp.path()).unwrap();
    let root = root_buf.as_path();
    let from = root.join("from.md");
    let dest = root.join("next.md");
    fs::write(&dest, "# Next\n").unwrap();
    let input = concat!(
        "Outside needle\n\n# Folded\n\n[Deep target](next.md)\n\n",
        "| Header | Description |\n| --- | --- |\n",
        "| Value | [Zoom target](next.md) |\n",
    );
    fs::write(&from, input).unwrap();
    let mut app = app(input, Some(&from), None, (38, 12));
    keys(&mut app, &["z", "M"]);
    assert!(!visible(&app).contains("Deep target"));
    keys(&mut app, &["g", "l", "D", "e", "e", "p", "Enter"]);
    assert_eq!(app.source_line(), 5);
    assert_eq!(
        app.active_line().target(app.cursor.col).unwrap().label(),
        "next.md"
    );

    app.start_at(7, None);
    app.key("Enter");
    assert!(!visible(&app).contains("Outside needle"));
    let before = app.cursor;
    search(&mut app, "Outside needle", "Enter");
    assert_eq!(app.cursor, before);
    keys(&mut app, &["]", "l"]);
    let link = (app.cursor, app.top);
    app.key("Enter");
    assert_eq!(app.path.as_deref(), Some(dest.as_path()));
    app.key("Ctrl-o");
    assert_eq!((app.cursor, app.top), link);
    assert!(!visible(&app).contains("Outside needle"));

    app.reload("Reloaded after zoom".into());
    assert_eq!(app.doc.source, input);
    app.key("Esc");
    assert_eq!(app.doc.source, "Reloaded after zoom");
    app.key("K");
    app.key("F1");
    app.reload("Reloaded after overlay".into());
    assert_eq!(app.doc.source, "Reloaded after zoom");
    app.key("Esc");
    assert_eq!(app.doc.source, "Reloaded after overlay");
}

#[test]
fn table_exports_preserve_inline_markdown_and_quote_csv_cells() {
    let source = concat!(
        "| one | two | three | four | five |\n| --- | --- | --- | --- | --- |\n",
        "| **bold** | *italic* | `code` | [link](https://example.org) | ~~strike~~ \"x,y\" |\n",
    );
    let mut app = app(source, None, None, (96, 14));
    let Action::Copy(csv) = keys(&mut app, &["V", "G", "y", "c"]) else {
        panic!("CSV");
    };
    assert_eq!(
        csv,
        "one,two,three,four,five\nbold,italic,code,link,\"strike \"\"x,y\"\"\""
    );
    let Kind::Table(table) = &app.doc.blocks[0].kind else {
        panic!("table");
    };
    let markdown = zmd::layout::table::copy(table, [1], false);
    assert_eq!(markdown, source.trim_end());
}

use zmd::document::Kind;

#[cfg(unix)]
#[path = "support/pty.rs"]
mod harness;

#[cfg(unix)]
mod terminal {
    use super::{code, fs};
    use crate::harness::Pty;
    use std::{io::Write, os::unix::fs::PermissionsExt, path::Path};

    const FRAME: &str = "\x1b[?2026l";

    fn ready(pty: &mut Pty) -> String {
        pty.until("\x1b[c");
        pty.send("\x1b]11;rgb:ffff/ffff/ffff\x07\x1b[?0u\x1b[0n\x1b[?62c");
        String::from_utf8(pty.until(FRAME)).unwrap()
    }

    fn launch(work: &Path, file: &str, args: &[&str]) -> Pty {
        let mut options = vec!["--osc66", "off", "--theme", "terminal", "--no-watch"];
        options.extend_from_slice(args);
        Pty::launch(work, file, &options, false).unwrap()
    }

    #[test]
    fn cli_line_pattern_range_stdin_base_and_multiple_files() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let doc = (1..=25)
            .map(|i| format!("- Paragraph at line {i:02}\n"))
            .collect::<String>();
        fs::write(root.join("a.md"), doc).unwrap();
        fs::write(root.join("b.md"), "# Second page\n").unwrap();
        fs::write(root.join("foo.rs"), code()).unwrap();

        let file_uri = format!("file://{}/foo.rs#L10-L20", root.display());
        for (file, args, expected) in [
            ("a.md", vec!["+12"], "L12"),
            ("+12", vec!["a.md"], "L12"),
            ("a.md", vec!["+/Paragraph at line 09"], "L9"),
            ("foo.rs:10-20", vec![], "L10"),
            ("foo.rs#L10-L20", vec![], "L10"),
            (file_uri.as_str(), vec![], "L10"),
        ] {
            let mut pty = launch(root, file, &args);
            let frame = ready(&mut pty);
            assert!(frame.contains(expected), "{expected}: {frame:?}");
            if file.contains("foo.rs") {
                assert!(frame.contains("source_line_10"), "{frame:?}");
            }
            pty.quit();
        }

        let mut pty = launch(root, "b.md", &["a.md", "foo.rs"]);
        assert!(ready(&mut pty).contains("a.md"));
        pty.send("rb\r");
        pty.until("b.md");
        pty.until("Second page");
        pty.quit();

        let base = root.join("base");
        fs::create_dir(&base).unwrap();
        fs::write(base.join("from-stdin.md"), "# Found through stdin base\n").unwrap();
        let mut pty = launch(root, "-", &["--base", base.to_str().unwrap()]);
        pty.child
            .stdin
            .take()
            .unwrap()
            .write_all(b"[Second](from-stdin.md)\n")
            .unwrap();
        ready(&mut pty);
        pty.send("\r");
        pty.until("Found through stdin base");
        pty.quit();
    }

    #[test]
    fn editor_override_uses_neovim_arguments_and_hook_expands_end_line() {
        let temp = tempfile::tempdir().unwrap();
        let root_buf = fs::canonicalize(temp.path()).unwrap();
        let root = root_buf.as_path();
        let source = root.join("foo.rs");
        fs::write(&source, code()).unwrap();
        fs::write(
            root.join("read.md"),
            format!("[Source](file://{}#L10-L20)\n", source.display()),
        )
        .unwrap();
        let editor = root.join("nvim");
        fs::write(&editor, "#!/bin/sh\nprintf '%s\\n' \"$@\" > nvim.args\n").unwrap();
        fs::set_permissions(&editor, fs::Permissions::from_mode(0o700)).unwrap();
        let mut pty = launch(
            root,
            "read.md",
            &[
                "--code-links",
                "editor",
                "--editor",
                editor.to_str().unwrap(),
            ],
        );
        ready(&mut pty);
        pty.send("\r");
        pty.until("\x1b[?1049l");
        pty.until("\x1b[?1049h");
        assert_eq!(
            fs::read_to_string(root.join("nvim.args")).unwrap(),
            format!("+10\n--\n{}\n", source.display())
        );
        pty.quit();

        let command = format!("{} --server example --remote --", editor.display());
        let mut pty = launch(
            root,
            "read.md",
            &["--code-links", "editor", "--editor", &command],
        );
        ready(&mut pty);
        pty.send("\r");
        pty.until("\x1b[?1049l");
        pty.until("\x1b[?1049h");
        assert_eq!(
            fs::read_to_string(root.join("nvim.args")).unwrap(),
            format!(
                "--server\nexample\n--remote-expr\nexecute('drop +10 ' . fnameescape(\"{}\"))\n",
                source.display()
            )
        );
        pty.quit();

        let config = root.join("hook.toml");
        fs::write(
            &config,
            format!(
                "tmux_hook = [{:?}, \"{{file}}\", \"{{line}}\", \"{{end_line}}\", \"{{pane}}\"]",
                editor.display().to_string()
            ),
        )
        .unwrap();
        let mut pty = Pty::launch(
            root,
            "read.md",
            &[
                "--osc66",
                "off",
                "--code-links",
                "editor",
                "--config",
                config.to_str().unwrap(),
            ],
            true,
        )
        .unwrap();
        ready(&mut pty);
        pty.send("\r");
        pty.until("Opened ");
        assert_eq!(
            fs::read_to_string(root.join("nvim.args")).unwrap(),
            format!("{}\n10\n20\n%7\n", source.display())
        );
        pty.quit();
    }

    #[test]
    fn osc8_uses_resolved_paths_and_omits_local_file_links_over_ssh() {
        let temp = tempfile::tempdir().unwrap();
        let root_buf = fs::canonicalize(temp.path()).unwrap();
        let root = root_buf.as_path();
        let source = root.join("f ?.rs");
        fs::write(&source, code()).unwrap();
        fs::write(root.join("read.md"), "[Local](f%20%3F.rs#L10-L20) [Web](https://example.org \"Web tooltip\")\n\n<abbr title=\"Remote Procedure Call\">RPC</abbr>\n").unwrap();
        for ssh in [false, true] {
            let mut pty =
                Pty::spawn(root, "read.md", &["--osc66", "off"], false, None, ssh).unwrap();
            let frame = ready(&mut pty);
            let urls: Vec<_> = frame
                .split("\x1b]8;id=z")
                .skip(1)
                .filter_map(|opening| {
                    let (_, uri) = opening.split_once(';')?;
                    uri.split_once("\x1b\\").map(|(uri, _)| uri)
                })
                .collect();
            assert!(urls.contains(&"https://example.org"), "{frame:?}");
            let file_url = format!("{}#L10-L20", zmd::terminal::file_uri(&source));
            assert_eq!(urls.contains(&file_url.as_str()), !ssh, "{frame:?}");
            if ssh {
                pty.send("]lgy");
                pty.until("Sent via OSC 52");
                pty.send("K");
                pty.until("Web tooltip");
                pty.send("\x1b");
                pty.until("󰏌 https://example.org");
                pty.send("GK");
                pty.until("Remote Procedure Call");
                pty.send("\x1b");
                pty.until("abbr: Remote Procedure Call");
            }
            pty.quit();
        }
    }

    #[test]
    fn unified_search_reports_visible_counts_and_pans_to_offscreen_code() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        fs::write(
            root.join("read.md"),
            format!(
                "[xyz](xyz) xyz\n\n```rust\n// {} PAN_NEEDLE tail\n```\n",
                "x".repeat(240),
            ),
        )
        .unwrap();
        let mut pty = launch(root, "read.md", &[]);
        ready(&mut pty);
        pty.send("/xyz\r");
        pty.until("Match 1 / 2");
        pty.send("n");
        pty.until("Match 2 / 2");
        pty.send("/raw:xyz\r");
        pty.until("Match 1 / 3");
        pty.send("/PAN_NEEDLE\rC");
        let redraw = String::from_utf8(pty.until("gruvbox-light")).unwrap();
        let (_, frame) = redraw.rsplit_once("\x1b[?2026h").unwrap();
        assert!(frame.contains("PAN_NEEDLE"), "{frame:?}");
        pty.quit();
    }

    #[test]
    fn quick_footnote_preview_clamps_and_scrolls_back_immediately() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let note: String = (1..=25)
            .map(|line| format!("Paragraph {line:02} of the note.\n\n    "))
            .collect();
        fs::write(
            root.join("read.md"),
            format!("Footnote[^n].\n\n[^n]: {note}\n"),
        )
        .unwrap();
        let mut pty = launch(root, "read.md", &[]);
        ready(&mut pty);
        pty.send("K");
        pty.until("Paragraph 01 of the note.");
        pty.send(&"j".repeat(75));
        pty.until("Paragraph 25 of the note.");
        pty.until(FRAME);
        pty.send("k");
        pty.until("Paragraph 18 of the note.");
        pty.send("\x1b");
        pty.until("¹  Paragraph 01");
        pty.quit();
    }
}

#[test]
fn initial_search_uses_the_cursor_column_in_both_directions() {
    let source = "ahead needle middle cursor here then needle tail\n\nafter needle\n";
    for (direction, column) in [("/", 37), ("?", 6)] {
        let mut app = app(source, None, None, (80, 20));
        search(&mut app, "cursor", "Enter");
        keys(
            &mut app,
            &[direction, "n", "e", "e", "d", "l", "e", "Enter"],
        );
        assert_eq!(app.cursor.col, column);
    }
}
