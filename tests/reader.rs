use std::{collections::HashSet, fs, path::PathBuf};

use zmd::{
    app::{Action, App, headless},
    config::{Config, Frontmatter, Separators, TableStyle, Theme},
    diagram,
    document::{CALLOUTS, Document, FoldKind, FoldState, Kind},
    layout::{self, CopyLine, Cursor, HighlightCache, LayoutOptions, Line, Selection},
    math,
    navigation::{self, Destination, Position, Positions, Search},
    terminal::{self, Capabilities, ClipMode},
    text::{self, Span, Target},
    theme::{self, Palette, Role, Surface},
};

const SHOWCASE: &str = include_str!("../examples/showcase.md");

fn layout(doc: &Document, folds: &FoldState, config: &Config, width: usize) -> Vec<Line> {
    layout::build(
        doc,
        folds,
        LayoutOptions {
            config,
            width,
            osc66: false,
            light: true,
            source_blocks: &HashSet::new(),
            zoom: None,
            raw: None,
        },
        &mut HighlightCache::default(),
    )
}

fn reader(source: &str, width: usize, height: usize) -> App {
    App::new(
        source.into(),
        None,
        None,
        Config::default(),
        Capabilities::default(),
        (width, height),
        Positions::new(None),
    )
}

fn key(app: &mut App, keys: &[&str]) -> Action {
    keys.iter()
        .map(|key| app.key(key))
        .last()
        .unwrap_or(Action::None)
}

fn selection(first: usize, last: usize) -> Selection {
    Selection {
        anchor: Cursor { row: first, col: 0 },
        end: Cursor { row: last, col: 0 },
        linewise: true,
    }
}

fn line_text(line: &Line) -> String {
    line.plain(0, 4096)
}

#[test]
fn typography_preserves_clusters_punctuation_and_urls() {
    assert_eq!(text::width("中文"), 4);
    assert_eq!(text::width("e\u{301}"), 1);
    assert_eq!(text::width("👨‍👩‍👧‍👦"), 2);
    assert_eq!(text::width("ｶﾞﾊﾟ"), 4);
    let sample = "前缀（保留），继续。Markdown中文 and English https://ex.org/a below";
    let input = text::glyphs(&[Span::new(sample)], true);
    let rows: Vec<String> = text::wrap(&input, 18)
        .iter()
        .map(|part| {
            input[part.clone()]
                .iter()
                .map(|glyph| glyph.text.as_str())
                .collect()
        })
        .collect();
    assert!(
        rows.iter()
            .all(|line| !line.starts_with(['）', '，', '。']) && !line.ends_with('（')),
        "{rows:?}"
    );
    assert!(
        rows.iter().any(|line| line.contains("https://ex.org/a")),
        "{rows:?}"
    );
    assert!(
        rows.iter()
            .any(|line| line.contains("Markdown 中") || line.ends_with("Markdown"))
    );
    let plain = text::glyphs(&[Span::new("中文word42混排")], false);
    let pangu = text::glyphs(&[Span::new("中文word42混排")], true);
    assert_eq!(pangu.iter().filter(|g| g.copy.is_none()).count(), 2);
    assert_eq!(plain.iter().filter(|g| g.copy.is_none()).count(), 0);
    assert_eq!(
        pangu.iter().map(|g| g.text.as_str()).collect::<String>(),
        "中文 word42 混排"
    );
}

#[test]
fn hanging_indents_and_visual_copy_have_separate_coordinates() {
    let source = "# Root\n\n## Second\n\n### Third\n\n> > 9. 中文word42混排继续阅读文字 English text continues onto multiple visual rows without changing its logical form.\n> > 10. 第二段会在多行显示并对齐 Second paragraph continues in a narrow pane to test indent.\n";
    let doc = Document::parse(source.into());
    let lines = layout(&doc, &FoldState::default(), &Config::default(), 38);
    let wrapped: Vec<_> = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.source == 7 && l.block.is_some())
        .collect();
    assert!(
        wrapped.len() > 2,
        "{:#?}",
        lines.iter().map(line_text).collect::<Vec<_>>()
    );
    assert!(line_text(wrapped[0].1).contains("│ │ ▋ ▋ 9. "));
    assert!(
        wrapped
            .iter()
            .skip(1)
            .all(|(_, line)| line_text(line).contains("│ │ ▋ ▋    "))
    );
    let selected = selection(wrapped.first().unwrap().0, wrapped.last().unwrap().0);
    assert_eq!(
        layout::semantic_copy(&doc, &lines, selected, false),
        "中文word42混排继续阅读文字 English text continues onto multiple visual rows without changing its logical form."
    );
    let first = wrapped[0].0;
    let selected = Selection {
        anchor: Cursor { row: first, col: 0 },
        end: Cursor { row: first, col: 2 },
        linewise: false,
    };
    assert_eq!(layout::semantic_copy(&doc, &lines, selected, false), "中文");
    let numbered: Vec<_> = lines
        .iter()
        .filter(|l| l.source == 8 && l.block.is_some())
        .collect();
    assert!(line_text(numbered[0]).contains("10. "));
    assert_eq!(numbered[0].content_start(), numbered[1].content_start());
}

#[test]
fn table_solver_prioritizes_numbers_and_retains_inline_styles() {
    let source = "| 状态 | count | note |\n| :--- | ---: | :---: |\n| **OK** | 120,300 | 一段没有空格的中文叙述与 *style* 在较窄的表格单元内自动折行 |\n| READY | 208,015 | [link](https://example.org) · 短语 |\n";
    let doc = Document::parse(source.into());
    for width in [60, 80, 100, 140] {
        let lines = layout(&doc, &FoldState::default(), &Config::default(), width);
        let text: Vec<_> = lines.iter().map(line_text).collect();
        assert!(
            text.iter().any(|line| line.contains("120,300")),
            "{width}: {text:?}"
        );
        assert!(
            text.iter().any(|line| line.contains('┌')),
            "{width}: {text:?}"
        );
        assert!(text.iter().any(|line| line.contains("━┤")));
        assert!(text.iter().all(|line| text::width(line) <= width));
        assert!(
            lines
                .iter()
                .any(|line| line.content.iter().any(|g| g.text == "O" && g.style.bold))
        );
        assert!(
            lines
                .iter()
                .any(|line| line.content.iter().any(|g| g.style.italic))
        );
        assert!(
            lines
                .iter()
                .any(|line| line.content.iter().any(|g| g.target.is_some()))
        );
        assert!(
            lines
                .iter()
                .any(|line| line.surface == Some(Surface::Zebra))
        );
        let copied = layout::semantic_copy(&doc, &lines, selection(0, lines.len() - 1), false);
        assert!(copied.contains("| :--- | ---: | :---: |"), "{copied}");
        assert!(copied.contains("| OK | 120,300 | 一段没有空格"), "{copied}");
        let tsv = layout::semantic_copy(&doc, &lines, selection(0, lines.len() - 1), true);
        assert!(tsv.contains("状态\tcount\tnote\nOK\t120,300\t"), "{tsv}");
    }
    let lines = layout(&doc, &FoldState::default(), &Config::default(), 21);
    assert!(
        lines
            .iter()
            .any(|line| line_text(line).contains("card view"))
    );
    let forced = Config {
        table_style: TableStyle::Cards,
        ..Config::default()
    };
    assert!(
        layout(&doc, &FoldState::default(), &forced, 80)
            .iter()
            .any(|line| line_text(line).contains("card view"))
    );
    for (table_row_sep, expected) in [
        (Separators::Always, 2),
        (Separators::Adaptive, 1),
        (Separators::HeaderOnly, 1),
    ] {
        let options = Config {
            table_row_sep,
            ..Config::default()
        };
        let lines = layout(&doc, &FoldState::default(), &options, 140);
        assert_eq!(
            lines
                .iter()
                .filter(|line| line_text(line).contains('├'))
                .count(),
            expected
        );
    }
    let header = headless(
        "| Left | Right |\n| :--- | ---: |\n".into(),
        80,
        &Config::default(),
    );
    assert!(
        header
            .lines()
            .any(|line| line.contains("└━") && line.contains("━┘"))
    );
}

#[test]
fn folding_defaults_hierarchy_and_reload_follow_occurrence() {
    let source = "---\ntitle: Demo\n---\n\n# Root\n\n## Duplicate\n\nfirst\n\n## Duplicate\n\n<details>\n<summary>Details title</summary>\n\n> [!NOTE]+ Custom note\n> Inside callout.\n\n</details>\n\noutside details\n\n### Child\n\nkeep this line\n";
    let mut app = reader(source, 70, 15);
    assert_eq!(app.doc.sections.len(), 4);
    assert_eq!(app.doc.folds[0].kind, FoldKind::Frontmatter);
    assert!(app.doc.folds.iter().any(|f| f.kind == FoldKind::Callout));
    assert!(
        !app.lines
            .iter()
            .map(line_text)
            .any(|s| s.contains("Inside callout"))
    );
    assert!(
        app.lines
            .iter()
            .map(line_text)
            .any(|s| s.contains("Details title"))
    );
    key(&mut app, &["g", "g", "Tab"]);
    assert!(!app.lines.iter().map(line_text).any(|s| s.contains("Demo")));
    key(&mut app, &["z", "R"]);
    assert!(
        app.lines
            .iter()
            .map(line_text)
            .any(|s| s.contains("Inside callout"))
    );
    key(&mut app, &["z", "M"]);
    assert!(
        !app.lines
            .iter()
            .map(line_text)
            .any(|s| s.contains("Duplicate"))
    );
    key(&mut app, &["2"]);
    assert!(app.lines.iter().map(line_text).any(|s| s.contains("Child")));
    assert!(
        !app.lines
            .iter()
            .map(line_text)
            .any(|s| s.contains("keep this line"))
    );
    key(&mut app, &["3", "/", "k", "e", "e", "p", "Enter"]);
    assert_eq!(app.source_line(), 25);
    assert!(app.reload(source.replace("outside details\n", "outside details\n\nnew paragraph\n")));
    assert_eq!(
        app.doc
            .source_range(app.source_line(), app.source_line())
            .trim(),
        "keep this line"
    );
    let duplicate: Vec<_> = app
        .doc
        .folds
        .iter()
        .filter(|f| f.key.title == "Duplicate")
        .collect();
    assert_eq!(duplicate[0].key.occurrence, 0);
    assert_eq!(duplicate[1].key.occurrence, 1);
    assert!(
        app.folds.closed(
            app.doc
                .folds
                .iter()
                .find(|f| f.kind == FoldKind::Details)
                .unwrap()
        )
    );
}

#[test]
fn frontmatter_toml_hidden_and_callout_vocab() {
    let source = "+++\ntitle = 'A document'\n[section]\ncount = 3\n+++\n\n# Body\n";
    let config = Config {
        frontmatter: Frontmatter::Closed,
        ..Config::default()
    };
    let output = headless(source.into(), 75, &config);
    assert!(output.contains("TOML frontmatter") && !output.contains("A document"));
    let config = Config {
        frontmatter: Frontmatter::Hidden,
        ..Config::default()
    };
    assert!(!headless(source.into(), 75, &config).contains("frontmatter"));
    let doc = Document::parse(SHOWCASE.into());
    let calls: HashSet<_> = doc
        .blocks
        .iter()
        .filter_map(|block| match block.kind {
            Kind::Summary {
                callout: Some(callout),
                ..
            } => Some(callout.name.to_ascii_lowercase()),
            _ => None,
        })
        .collect();
    assert_eq!(calls.len(), CALLOUTS.len(), "{calls:?}");
    assert_eq!(doc.sections.iter().map(|s| s.level).max(), Some(6));
    assert!(doc.footnotes.contains_key("1"));
}

#[test]
fn diagram_families_directions_and_source_fallback() {
    let examples = [
        (
            "flowchart TD\nA[开始] -->|read| B{解析}\nB --> C[Finish]",
            "解析",
            "▾",
        ),
        (
            "sequenceDiagram\nparticipant A as 客户端\nA->>B: Request\nB-->>A: 回复",
            "回复",
            "╌",
        ),
        (
            "stateDiagram-v2\n[*] --> Idle\nIdle --> Work: request\nWork --> [*]",
            "request",
            "◎",
        ),
        (
            "classDiagram\nclass Doc {\n+String name\n}\nDoc --|> Base",
            "+String name",
            "△",
        ),
        (
            "erDiagram\nDOC ||--o{ SECTION : owns\nDOC {\nint id PK\n}",
            "int id PK",
            "⋔",
        ),
    ];
    for (source, label, edge) in examples {
        let rows = diagram::render(source, 80).unwrap_or_else(|| panic!("{source}"));
        let rendered = rows
            .iter()
            .flatten()
            .map(|span| span.text.as_str())
            .collect::<String>();
        assert!(
            rendered.contains(label) && rendered.contains(edge),
            "{rendered}"
        );
        assert!(
            rows.iter()
                .flatten()
                .any(|span| span.style.role == Role::Node)
        );
        assert!(
            rows.iter()
                .flatten()
                .any(|span| span.style.role == Role::Edge)
        );
        assert!(diagram::render(source, 3).is_none());
    }
    let centers: Vec<_> = ["TD", "BT", "LR", "RL"]
        .iter()
        .map(|dir| {
            let output =
                diagram::render(&format!("flowchart {dir}\nA[left] --> B[right]"), 80).unwrap();
            output
                .iter()
                .map(|row| {
                    row.iter()
                        .map(|span| span.text.as_str())
                        .collect::<String>()
                })
                .collect::<Vec<_>>()
        })
        .collect();
    assert!(
        centers[0].iter().position(|s| s.contains("left"))
            < centers[0].iter().position(|s| s.contains("right"))
    );
    assert!(
        centers[1].iter().position(|s| s.contains("left"))
            > centers[1].iter().position(|s| s.contains("right"))
    );
    let lr = centers[2]
        .iter()
        .find(|s| s.contains("left") && s.contains("right"))
        .unwrap();
    let rl = centers[3]
        .iter()
        .find(|s| s.contains("left") && s.contains("right"))
        .unwrap();
    assert!(lr.find("left") < lr.find("right") && rl.find("left") > rl.find("right"));
    assert!(diagram::render("pie\nA : 4", 80).is_none());
    assert!(diagram::render("erDiagram\nA ééé", 80).is_none());
    let mut app = reader("~~~mermaid\nflowchart LR\nA --> B\n~~~\n", 80, 15);
    assert!(app.lines.iter().any(|line| line_text(line).contains('┌')));
    key(&mut app, &["s"]);
    assert!(
        app.lines
            .iter()
            .any(|line| line_text(line).contains("A --> B"))
    );
    key(&mut app, &["s"]);
    assert!(app.lines.iter().any(|line| line_text(line).contains('┌')));
    assert!(
        headless("~~~mermaid\npie\nA : 4\n~~~".into(), 60, &Config::default())
            .contains("source fallback")
    );
}

#[test]
fn math_baseline_inline_and_fallback() {
    assert_eq!(
        math::inline(r"\mathbb{R}+\mathcal{A}+\alpha_i^2").unwrap(),
        "ℝ+𝒜+α²ᵢ"
    );
    let rows = math::display(r"\boxed{\frac{1+\sqrt{x}}{2}} = \frac{a}{b}", 80).unwrap();
    assert!(rows.iter().any(|line| line.contains('√')));
    assert!(rows.iter().any(|line| line.contains('┌')));
    assert!(
        rows.iter()
            .any(|line| line.contains('=') && line.contains('─'))
    );
    assert!(
        rows.iter()
            .any(|line| line.contains('2') && line.contains('b'))
    );
    let rows = math::display(r"\begin{pmatrix}1 & \frac{a}{b} \\ 2 & 3\end{pmatrix} \begin{aligned}x &= 1 \\ xy &= 2\end{aligned}", 80).unwrap();
    assert!(rows[0].starts_with('⎛'));
    assert_eq!(rows.last().unwrap().chars().next(), Some('⎝'));
    let equals: Vec<_> = rows
        .iter()
        .filter_map(|s| s.find('=').map(|idx| text::width(&s[..idx])))
        .collect();
    assert_eq!(equals.len(), 2);
    assert_eq!(equals[0], equals[1]);
    assert!(math::display(r"\unknown{x}", 80).is_none());
    let rendered = headless("$$\n\\frac{1}{2}\n$$".into(), 50, &Config::default());
    assert!(
        rendered.contains("─") && !rendered.contains("\\frac"),
        "{rendered}"
    );
}

#[test]
fn terminal_sequences_are_protocol_safe() {
    let reply = b"\x1b]11;rgb:ffff/eeee/dddd\x07\x1b[1;3R\x1b[1;5R\x1b[1;7R\x1b[0n\x1b[?62;1c";
    assert!(terminal::osc66_supported(reply));
    assert!(!terminal::osc66_supported(b"\x1b[1;3R\x1b[1;3R\x1b[1;3R"));
    assert!(!terminal::osc66_supported(b"\x1b[1;3R\x1b[1;5R\x1b[2;7R"));
    let runs = terminal::scaled_runs("ASCII中文🙂end", 1);
    assert_eq!(runs.iter().map(|(n, _)| n).sum::<usize>(), 28);
    for letter in ['中', '文', '🙂'] {
        assert!(
            runs.iter()
                .any(|(n, sequence)| *n == 4 && sequence.contains(&format!(";{letter}\x1b\\"))),
            "{runs:?}"
        );
    }
    assert_eq!(
        terminal::osc52("abc", ClipMode::Tmux).as_deref(),
        Some("\x1bPtmux;\x1b\x1b]52;c;YWJj\x07\x1b\\")
    );
    let screen = terminal::osc52(&"a".repeat(200), ClipMode::Screen).unwrap();
    let unwrapped = screen
        .strip_prefix("\x1bP")
        .unwrap()
        .strip_suffix("\x1b\\")
        .unwrap()
        .replace("\x1b\\\x1bP", "");
    assert_eq!(
        Some(unwrapped),
        terminal::osc52(&"a".repeat(200), ClipMode::Direct)
    );
    assert!(terminal::osc52(&"a".repeat(74_995), ClipMode::Direct).is_none());
    assert_eq!(
        terminal::uri_escape("https://ex.org/\x1b]8;evil"),
        "https://ex.org/%1B]8;evil"
    );
}

#[test]
fn normalization_incremental_search_toc_history_and_scrolloff() {
    let pattern = Search::new("abc,中文。").unwrap().unwrap();
    assert_eq!(
        pattern.ranges("ＡＢＣ，中文。"),
        std::slice::from_ref(&(0.."ＡＢＣ，中文。".len()))
    );
    assert_eq!(
        Search::new(r"re:node-\d+")
            .unwrap()
            .unwrap()
            .hits("node-1\nnode-x\nnode-22")
            .iter()
            .map(|hit| hit.source)
            .collect::<Vec<_>>(),
        [1, 3]
    );
    let mut app = reader(
        "# Alpha\n\nfirst node-1\n\n## Middle\n\nsecond node-2 node-3\n\n## 中文末尾\n\nthird node-4\n",
        80,
        9,
    );
    key(&mut app, &["/", "n", "o", "d", "e", "Enter"]);
    assert_eq!(app.source_line(), 3);
    key(&mut app, &["n"]);
    assert_eq!(app.source_line(), 7);
    let previous = app.cursor;
    key(&mut app, &["0", "n"]);
    assert_eq!(app.cursor, previous);
    key(&mut app, &["n"]);
    assert_eq!(app.source_line(), 7);
    assert!(app.cursor.col > previous.col);
    key(&mut app, &["n"]);
    assert_eq!(app.source_line(), 11);
    key(&mut app, &["N"]);
    assert_eq!(app.source_line(), 7);
    key(&mut app, &["t", "中", "末", "Enter"]);
    assert_eq!(app.source_line(), 9);
    key(&mut app, &["Ctrl-o"]);
    assert_eq!(app.source_line(), 7);
    key(&mut app, &["Ctrl-i"]);
    assert_eq!(app.source_line(), 9);
    key(&mut app, &["m", "a", "g", "g", "'", "a"]);
    assert_eq!(app.source_line(), 9);
    let mut long = reader(
        &(1..=80)
            .map(|i| format!("Line {i}\n\n"))
            .collect::<String>(),
        80,
        14,
    );
    for _ in 0..14 {
        long.key("j");
    }
    assert!(long.top > 0);
    assert_eq!(long.cursor.row - long.top, 6);
    key(&mut long, &["z", "t"]);
    assert_eq!(long.cursor.row, long.top);
    key(&mut long, &["L"]);
    assert_eq!(long.cursor.row - long.top, 11);
}

#[test]
fn links_and_path_state_round_trip() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path();
    fs::write(base.join(".gitignore"), "hidden.md\n").unwrap();
    fs::write(base.join("hidden.md"), "ignored").unwrap();
    let doc_one = base.join("One.md");
    let doc_two = base.join("Two.md");
    fs::write(&doc_one, "# Start\n\n[Open](Two.md#target)\n").unwrap();
    fs::write(&doc_two, "# Target\n\n[code](src/main.rs#L42)\n").unwrap();
    let files = navigation::files(base);
    assert!(!files.contains(&base.join("hidden.md")));
    assert!(files.contains(&doc_two));
    assert_eq!(
        navigation::destination(&Target::Wiki("Two#target".into()), Some(&doc_one), &files),
        Destination::Document(doc_two.clone(), Some("target".into()))
    );
    assert_eq!(
        navigation::destination(
            &Target::Link("src/main.rs#L42".into()),
            Some(&doc_one),
            &files
        ),
        Destination::Editor(base.join("src/main.rs"), 42)
    );
    assert_eq!(
        navigation::destination(
            &Target::Link("javascript:alert(1)".into()),
            Some(&doc_one),
            &files
        ),
        Destination::Unsupported
    );
    let config = Config {
        live_reload: false,
        ..Config::default()
    };
    let state = base.join("state/positions.json");
    let mut app = App::new(
        fs::read_to_string(&doc_one).unwrap(),
        Some(doc_one.clone()),
        Some(base.to_path_buf()),
        config.clone(),
        Capabilities::default(),
        (90, 12),
        Positions::new(Some(state.clone())),
    );
    key(&mut app, &["f", "a"]);
    assert_eq!(app.path.as_ref(), Some(&doc_two));
    key(&mut app, &["Ctrl-o"]);
    assert_eq!(app.path.as_ref(), Some(&doc_one));
    key(&mut app, &["Ctrl-i"]);
    assert_eq!(app.path.as_ref(), Some(&doc_two));
    key(
        &mut app,
        &["r", "O", "n", "e", "Enter", "m", "b", "z", "c", "C"],
    );
    assert_eq!(app.path.as_ref(), Some(&doc_one));
    app.save().unwrap();
    let stored = Positions::new(Some(state));
    let Position {
        marks,
        folds,
        theme,
        ..
    } = stored.get(&doc_one);
    assert!(marks.contains_key(&'b') && folds[0].1 && theme.is_some());
    let editor =
        navigation::editor_command("nvim -f", &PathBuf::from("space name.md"), 42).unwrap();
    assert_eq!(
        editor.get_args().collect::<Vec<_>>(),
        ["-f", "+42", "space name.md"]
    );
    let editor = navigation::editor_command("code", &PathBuf::from("space name.md"), 42).unwrap();
    assert_eq!(editor.get_args().last().unwrap(), "space name.md:42");
}

#[test]
fn raw_code_panning_wrapping_and_semantic_tabs() {
    let mut app = reader(
        "# Code\n\n~~~rust demo.rs\n\t// a very long line in code 1234567890abcdefghijklmnopqrstuvwxyz01\n\tlet x = 14;\n~~~\n",
        29,
        12,
    );
    key(&mut app, &["/", "l", "e", "t", "Enter", "#", "W"]);
    assert!(app.lines.iter().any(|line| line_text(line).contains("↪ ")));
    assert!(app.lines.iter().any(|line| {
        line.content
            .iter()
            .any(|glyph| matches!(glyph.style.role, Role::Syntax(_)))
    }));
    let selected: Vec<_> = app
        .lines
        .iter()
        .enumerate()
        .filter(|(_, line)| matches!(line.copy, CopyLine::Text { .. }) && line.source == 4)
        .map(|(i, _)| i)
        .collect();
    assert_eq!(
        layout::semantic_copy(
            &app.doc,
            &app.lines,
            selection(selected[0], *selected.last().unwrap()),
            false
        ),
        "\t// a very long line in code 1234567890abcdefghijklmnopqrstuvwxyz01"
    );
    key(&mut app, &["R"]);
    assert_eq!(app.lines.len(), 2);
    assert!(
        app.lines
            .iter()
            .all(|line| line.x == 0 && line.surface.is_none() && line.prefix.is_empty())
    );
    key(&mut app, &["Esc"]);
    assert!(
        app.lines
            .iter()
            .any(|line| line_text(line).contains("demo.rs"))
    );
}

#[test]
fn built_in_palettes_guard_normal_and_muted_contrast() {
    for theme in zmd::theme::THEMES {
        let palette = Palette::new(theme, true);
        if theme == Theme::Terminal {
            assert_eq!(palette.bg, crossterm::style::Color::Reset);
            continue;
        }
        for surface in [
            None,
            Some(Surface::Code),
            Some(Surface::Selected),
            Some(Surface::Callout(0)),
        ] {
            let bg = surface.map_or(palette.bg, |s| palette.surface(s));
            for role in [
                Role::Text,
                Role::Muted,
                Role::Link,
                Role::Heading(4),
                Role::Syntax([127, 128, 128]),
            ] {
                for focused in [true, false] {
                    let fg = palette.foreground(role, surface, focused);
                    assert!(
                        theme::contrast(fg, bg).unwrap() >= 4.5,
                        "{} {surface:?} {role:?}",
                        palette.name
                    );
                }
            }
        }
    }
}

#[test]
fn showcase_smoke_covers_all_widths_and_stays_plain_text() {
    for width in [50, 80, 100, 140] {
        let output = headless(SHOWCASE.into(), width, &Config::default());
        assert!(output.contains("zmd 分屏阅读手册"));
        assert!(output.contains("[IMG]"));
        assert!(output.contains("LaTeX") && output.contains("Mermaid"));
        assert!(output.contains("layout.patch"));
        assert!(!output.contains('\x1b'));
        assert!(output.lines().all(|line| text::width(line) <= width));
        assert!(output.lines().all(|line| !line.ends_with(' ')));
    }
}

#[test]
fn disclosure_inside_callout_keeps_body_and_source_order() {
    let source = "# Document\n\n> [!TIP]+ First fold\n> <details open><summary>Shown</summary>Inline body</details>\n>\n> <details>\n> <summary>More &amp; notes</summary>\n>\n> Hidden paragraph.\n>\n> </details>\n>\n> Callout tail.\n\nOutside.\n";
    let doc = Document::parse(source.into());
    let rendered = headless(source.into(), 80, &Config::default());
    assert!(
        rendered.contains("Shown") && rendered.contains("Inline body"),
        "{rendered}"
    );
    assert!(
        rendered.contains("More & notes") && !rendered.contains("Hidden paragraph"),
        "{rendered}"
    );
    assert!(rendered.contains("Callout tail") && rendered.contains("Outside."));
    let folded = doc
        .folds
        .iter()
        .find(|fold| fold.key.title == "More & notes")
        .unwrap();
    assert_eq!(
        folded.parent.map(|id| doc.folds[id].kind),
        Some(FoldKind::Callout)
    );
    let literal = "> ~~~html\n> <details><summary>literal</summary></details>\n> ~~~\n";
    assert!(Document::parse(literal.into()).folds.is_empty());
}

#[test]
fn table_zoom_and_yank_dispatch_keep_other_vim_prefixes() {
    let source = "| ID | Description |\n| --- | --- |\n| 126 | Very long table content xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx |\n";
    let mut app = reader(source, 36, 13);
    key(&mut app, &["T"]);
    assert!(app.lines.iter().any(|l| line_text(l).contains("card view")));
    key(&mut app, &["z", "S"]);
    assert!(app.lines.iter().any(|l| line_text(l).contains("card view")));
    key(&mut app, &["Enter"]);
    assert!(app.lines.iter().any(|line| line.content_width() > 36));
    key(&mut app, &["l", "l", "Esc"]);
    assert!(app.lines.iter().any(|l| line_text(l).contains("card view")));
    let result = key(&mut app, &["g", "g", "V", "G", "y", "t"]);
    let Action::Copy(text) = result else {
        panic!("{result:?}")
    };
    assert!(
        text.starts_with("ID\tDescription\n126\tVery long"),
        "{text}"
    );
}

#[test]
fn reflow_retains_the_visible_part_of_a_long_source_line() {
    let paragraph = (1..=24)
        .map(|i| format!("word{i:02}"))
        .collect::<Vec<_>>()
        .join(" ");
    let mut app = reader(
        &format!("# Document\n\n{paragraph}\n\nLast line.\n"),
        33,
        10,
    );
    key(&mut app, &["/", "w", "o", "r", "d", "1", "6", "Enter"]);
    assert!(line_text(app.active_line()).contains("word16"));
    app.resize(37, 10);
    let output = line_text(app.active_line());
    assert!(
        output.contains("word15") || output.contains("word16"),
        "{output}"
    );
    app.reload(format!(
        "# Document\n\nInserted first.\n\n{paragraph}\n\nLast line.\n"
    ));
    assert_eq!(app.source_line(), 5);
    assert_eq!(line_text(app.active_line()), output);
}

#[test]
fn diff_colors_distinguish_file_headers_from_three_sign_changes() {
    let doc = Document::parse("~~~diff\n--- a/doc\n+++ b/doc\n---old\n+++new\n~~~\n".into());
    let lines = layout(&doc, &FoldState::default(), &Config::default(), 80);
    let surface = |needle: &str| {
        lines
            .iter()
            .find(|line| line_text(line).contains(needle))
            .unwrap()
            .surface
    };
    assert_eq!(surface("--- a/doc"), Some(Surface::Code));
    assert_eq!(surface("+++ b/doc"), Some(Surface::Code));
    assert_eq!(surface("---old"), Some(Surface::Delete));
    assert_eq!(surface("+++new"), Some(Surface::Insert));
}
