use std::{collections::HashSet, fs, path::PathBuf};

use zmd::{
    app::{Action, App, headless},
    config::{Config, Frontmatter, Separators, TableBorder, TableStyle, Theme},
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
            breakout_right: None,
            config,
            icons: None,
            width,
            osc66: false,
            syntax: theme::SyntaxTheme::GruvboxLight,
            source_blocks: &HashSet::new(),
            zoom: None,
            raw: None,
            headless: false,
            revealed_spoilers: None,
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
fn streamed_layout_matches_collected_layout_at_list_and_table_boundaries() {
    use zmd::config::ListSpacing;

    let source = "# Start\n\n> - First with a long paragraph that wraps at narrow widths.\n>\n>   Child paragraph\n> - Next\n\n| Key | Value |\n| --- | --- |\n| key<br>line | one<br>two |\n\nEnd";
    for list_spacing in [
        ListSpacing::Structural,
        ListSpacing::Source,
        ListSpacing::Wrapped,
    ] {
        let config = Config {
            list_spacing,
            table_style: TableStyle::Cards,
            ..Config::default()
        };
        let doc = Document::parse_with_config(source.into(), &config);
        let expected: String = layout(&doc, &FoldState::default(), &config, 48)
            .iter()
            .map(|line| format!("{}\n", line.plain(0, 48).trim_end()))
            .collect();
        assert_eq!(headless(source.into(), 48, &config), expected);
    }
}

#[test]
fn excessive_quote_markers_remain_literal_text_and_preserve_code() {
    let markers = "> ".repeat(1_000);
    let source = format!("{markers}quoted tail\n\n```text\n{markers}code tail\n```\n");
    let doc = Document::parse(source);
    let [quote, code] = doc.blocks.as_slice() else {
        panic!("expected a quote and a fenced code block");
    };
    assert!(quote.prefixes.len() <= 64);
    let Kind::Prose(spans) = &quote.kind else {
        panic!("expected quoted prose")
    };
    assert_eq!(
        text::plain(spans),
        format!("{}quoted tail", "> ".repeat(936))
    );
    assert_eq!(
        code.kind.snippet(),
        Some(format!("{markers}code tail").as_str())
    );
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
    let org_config = Config {
        org_indent: true,
        ..Config::default()
    };
    let lines = layout(&doc, &FoldState::default(), &org_config, 38);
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
    assert!(line_text(wrapped[0].1).contains("│ ▎ ▎ 9. "));
    assert!(
        wrapped
            .iter()
            .skip(1)
            .all(|(_, line)| line_text(line).contains("│ ▎ ▎    "))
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
fn clean_reading_uses_spacing_and_classic_keeps_bands() {
    let doc = Document::parse(
        "# Start\n\nIntro text.\n\n> Quoted text.\n\n## Second\n\n### Third\n\nNested text.".into(),
    );
    let default_rendered = layout(&doc, &FoldState::default(), &Config::default(), 80);
    let default_nested = default_rendered
        .iter()
        .find(|line| line_text(line).contains("Nested text"))
        .unwrap();
    assert_eq!(line_text(default_nested).matches('│').count(), 0);
    let org_clean = Config {
        org_indent: true,
        ..Config::default()
    };
    let rendered = layout(&doc, &FoldState::default(), &org_clean, 80);
    assert!(rendered.iter().all(|line| line.surface.is_none()));
    let quote = rendered
        .iter()
        .position(|line| line_text(line).contains("Quoted text"))
        .unwrap();
    assert!(line_text(&rendered[quote - 1]).is_empty());
    let nested = rendered
        .iter()
        .find(|line| line_text(line).contains("Nested text"))
        .unwrap();
    assert_eq!(line_text(nested).matches('│').count(), 1);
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
            text.iter().any(|line| line.contains("────")),
            "{width}: {text:?}"
        );
        assert!(text.iter().any(|line| line.contains("─━")), "{width}: {text:?}");
        assert!(
            !text.iter().any(|line| line.contains('╭') || line.contains('│')),
            "default Booktabs has no outer box or vertical bars: {text:?}"
        );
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
                .any(|line| line.content.iter().any(|g| g.target().is_some()))
        );
        assert!(
            lines
                .iter()
                .any(|line| line.surface == Some(Surface::Zebra))
        );
        let copied = layout::semantic_copy(&doc, &lines, selection(0, lines.len() - 1), false);
        assert!(copied.contains("| :--- | ---: | :---: |"), "{copied}");
        assert!(
            copied.contains("| **OK** | 120,300 | 一段没有空格"),
            "{copied}"
        );
        let tsv = layout::semantic_copy(&doc, &lines, selection(0, lines.len() - 1), true);
        assert!(tsv.contains("状态\tcount\tnote\nOK\t120,300\t"), "{tsv}");
    }
    let lines = layout(&doc, &FoldState::default(), &Config::default(), 21);
    assert!(lines.iter().any(|line| line.table_cards && line_text(line).contains('󰓫')));
    let forced = Config {
        table_style: TableStyle::Cards,
        ..Config::default()
    };
    assert!(
        layout(&doc, &FoldState::default(), &forced, 80)
            .iter()
            .any(|line| line.table_cards && line_text(line).contains("󰓫 状态"))
    );
    for (table_row_sep, expected) in [
        (Separators::Always, 2),
        (Separators::Adaptive, 1),
        (Separators::HeaderOnly, 1),
    ] {
        let options = Config {
            table_row_sep,
            table_border: TableBorder::Box,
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
            .any(|line| line.contains("━─") && line.contains("─━")),
        "{header}"
    );
    let box_header = headless(
        "| Left | Right |\n| :--- | ---: |\n".into(),
        80,
        &Config {
            table_border: TableBorder::Box,
            ..Config::default()
        },
    );
    assert!(
        box_header
            .lines()
            .any(|line| line.contains("╰━") && line.contains("━╯")),
        "{box_header}"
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
            "▼",
        ),
        (
            "sequenceDiagram\nparticipant A as 客户端\nA->>B: Request\nB-->>A: 回复",
            "回复",
            "╌",
        ),
        (
            "stateDiagram-v2\n[*] --> Idle\nIdle --> Work: request\nWork --> [*]",
            "request",
            "",
        ),
        (
            "classDiagram\nclass Doc {\n+String name\n}\nDoc --|> Base",
            "+String name",
            "󰚶",
        ),
        (
            "erDiagram\nDOC ||--o{ SECTION : owns\nDOC {\nint id PK\n}",
            "int id PK",
            "○{",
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
    let bad_pie_out = headless("~~~mermaid\npie\nA : 4\n~~~".into(), 60, &Config::default());
    assert!(bad_pie_out.contains("unsupported pie syntax"), "{bad_pie_out}");
    let unknown_out = headless("~~~mermaid\nunknownDiagram\nA : 4\n~~~".into(), 60, &Config::default());
    assert!(unknown_out.contains("unsupported diagram: unknownDiagram"), "{unknown_out}");
    let narrow_seq = headless(
        "~~~mermaid\nsequenceDiagram\nparticipant AlphaService\nparticipant BetaService\nAlphaService->>BetaService: VeryLongMessagePayloadName\n~~~"
            .into(),
        32,
        &Config::default(),
    );
    assert!(narrow_seq.contains("too wide"), "{narrow_seq}");
    let wide_lr = r#"flowchart LR
    A["Input<br/>File / Stdin / Parent-Dir notify"] --> B["comrak AST<br/>GFM + Math + Alerts + sourcepos"]
    B --> C["Section & Fold Tree<br/>HeadingKey + FoldState + TOC"]
    C --> D["Layout Engine (Block-Cached)<br/>CJK Grapheme Wrap + Kinsoku +<br/>3-Tier Table + Mermaid/Math"]
    D --> E["VisualLine Cache<br/>StyledSpans + Out-of-band Links/Copy + SourceMap"]
    E --> F["Ratatui Viewport<br/>CSI 2026 Sync Output + Sticky Bar + Scrollbar Ticks"]"#;
    for width in [40, 80, 100] {
        let rows = diagram::render(wide_lr, width).unwrap_or_else(|| panic!("width {width}"));
        let text: Vec<String> = rows
            .iter()
            .map(|r| r.iter().map(|s| s.text.as_str()).collect())
            .collect();
        assert!(text.iter().any(|l| l.contains("comrak AST")), "{text:?}");
        assert!(text.iter().any(|l| l.contains("Ratatui Viewport")), "{text:?}");
        assert!(text.iter().all(|l| text::width(l) <= width), "{text:?}");
    }
}

#[test]
fn math_baseline_inline_and_fallback() {
    assert_eq!(
        math::inline(r"\mathbb{R}+\mathcal{A}+\alpha_i^2").unwrap(),
        "ℝ + 𝒜 + α²ᵢ"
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
    let runs = terminal::scaled_runs("ASCII中文🙂end", 1).unwrap();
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
    let base_buf = fs::canonicalize(temp.path()).unwrap();
    let base = base_buf.as_path();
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
        ["-f", "+42", "--", "space name.md"]
    );
    let editor = navigation::editor_command("code", &PathBuf::from("space name.md"), 42).unwrap();
    assert_eq!(editor.get_args().last().unwrap(), "space name.md:42");
}

#[test]
fn outline_filters_exact_levels_without_losing_query_or_stealing_digits() {
    let mut app = reader(
        "# Top\n\n## One\n\n### Item 1\n\n## Item 2\n\n###### Item 6\n",
        80,
        20,
    );
    key(
        &mut app,
        &["t", "I", "t", "e", "m", "Right", "Right", "Enter"],
    );
    assert_eq!(app.source_line(), 7);
    key(&mut app, &["Ctrl-o"]);
    assert_eq!(app.source_line(), 1);
    key(&mut app, &["t", "Left", "Enter"]);
    assert_eq!(app.source_line(), 9);
    key(&mut app, &["t", "Left", "Left", "Enter"]);
    assert_eq!(app.source_line(), 9, "an empty level must not jump");
    key(&mut app, &["t", "1", "Enter"]);
    assert_eq!(app.source_line(), 5, "reopening resets the level");
    let cursor = app.cursor;
    key(&mut app, &["t", "Left", "Right", "Down", "Esc"]);
    assert_eq!(app.cursor, cursor);
    key(&mut app, &["t", "Right", "Right", "Down", "Enter"]);
    assert_eq!(app.source_line(), 7, "Down uses the same filtered order");
}

#[test]
fn center_whole_block_keeps_cursor_and_aligns_oversize_blocks_to_header() {
    let filler = "Context paragraph.\n\n".repeat(20);
    for block in [
        "```rust\nfn main() {}\nlet a = 1;\n```",
        "| Key | Value |\n| --- | --- |\n| One | Two |",
        "```mermaid\nsequenceDiagram\nA->>B: message\n```",
    ] {
        let source = format!("{filler}{block}\n\n{filler}");
        let mut app = reader(&source, 96, 28);
        let start = app
            .lines
            .iter()
            .position(|line| {
                line.block.is_some_and(|id| {
                    matches!(
                        app.doc.blocks[id].kind,
                        Kind::Code { .. } | Kind::Diagram { .. } | Kind::Table(_)
                    )
                })
            })
            .unwrap();
        let id = app.lines[start].block;
        let rows = app.lines[start..]
            .iter()
            .take_while(|line| line.block == id)
            .count();
        assert!((2..26).contains(&rows));
        app.cursor.row = start + rows - 1;
        let cursor = app.cursor;
        key(&mut app, &["z", "Z"]);
        assert_eq!(app.cursor, cursor);
        assert_eq!(app.top, start - (26 - rows) / 2);
        key(&mut app, &["z", "t"]);
        assert_eq!(app.top, cursor.row, "zt still targets the cursor");
        app.resize(96, 3);
        app.cursor.row = start + rows - 1;
        key(&mut app, &["z", "Z"]);
        assert_eq!((app.top, app.cursor.row), (start, start));
    }
}

#[test]
fn reopening_restores_the_character_in_a_wrapped_paragraph() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("paragraph.md");
    let state = temp.path().join("positions.json");
    let source = (0..24)
        .map(|i| format!("Section{i:02} has a short sentence."))
        .collect::<Vec<_>>()
        .join(" ");
    fs::write(&path, &source).unwrap();
    let open = |width| {
        App::new(
            source.clone(),
            Some(path.clone()),
            None,
            Config::default(),
            Capabilities::default(),
            (width, 20),
            Positions::new(Some(state.clone())),
        )
    };
    let mut app = open(54);
    app.start_search("Section23");
    let saved = app.cursor;
    assert!(saved.row > 0);
    app.save().unwrap();
    assert_eq!(open(54).cursor, saved);
    let mut wider = open(72);
    let restored = wider.cursor;
    wider.start_search("Section23");
    assert_eq!(restored, wider.cursor);
}

#[test]
fn raw_code_panning_wrapping_and_semantic_tabs() {
    let mut app = reader(
        "# Code\n\n~~~rust demo.rs\n\t// a very long line in code 1234567890abcdefghijklmnopqrstuvwxyz01\n\tlet x = 14;\n~~~\n",
        29,
        12,
    );
    key(&mut app, &["/", "l", "e", "t", "Enter", "#", "W"]);
    assert!(app.lines.iter().any(|line| line_text(line).contains("󰘍 ")));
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
            Some(Surface::CodeHeader),
            Some(Surface::InlineCode),
            Some(Surface::Highlight),
            Some(Surface::Spoiler),
            Some(Surface::LineHighlight),
            Some(Surface::Insert),
            Some(Surface::Delete),
            Some(Surface::Card),
            Some(Surface::CardAlt),
            Some(Surface::CardBand),
            Some(Surface::Folded),
            Some(Surface::Selected),
            Some(Surface::Callout(0)),
            Some(Surface::Callout(1)),
            Some(Surface::Callout(2)),
            Some(Surface::Callout(3)),
            Some(Surface::Callout(4)),
            Some(Surface::Callout(5)),
        ] {
            let bg = surface.map_or(palette.bg, |s| palette.surface(s));
            for role in [
                Role::Text,
                Role::Muted,
                Role::Link,
                Role::Code,
                Role::Heading(1),
                Role::Heading(2),
                Role::Heading(3),
                Role::Heading(4),
                Role::Heading(5),
                Role::Heading(6),
                Role::Callout(0),
                Role::Callout(1),
                Role::Callout(2),
                Role::Callout(3),
                Role::Callout(4),
                Role::Callout(5),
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
fn one_light_and_github_light_parse_from_config_and_use_dedicated_syntax_themes() {
    let dir = tempfile::tempdir().unwrap();
    for (slug, expected, syntax) in [
        ("one-light", Theme::OneLight, theme::SyntaxTheme::OneHalfLight),
        ("github-light", Theme::GithubLight, theme::SyntaxTheme::Github),
    ] {
        let path = dir.path().join(format!("{slug}.toml"));
        std::fs::write(&path, format!("theme = \"{slug}\"\n")).unwrap();
        let config = Config::load(Some(&path)).unwrap();
        assert_eq!(config.theme, expected);
        let palette = Palette::new(expected, false);
        assert_eq!(palette.name, slug);
        assert!(palette.light);
        assert_eq!(palette.syntax, syntax);
    }

    let mut app = reader("```rust\npub fn commit() {}\n```\n", 80, 16);
    app.override_theme(Theme::GruvboxLight);
    let gruv_colors: Vec<_> = app
        .lines
        .iter()
        .flat_map(|line| &line.content)
        .filter_map(|g| match g.style.role {
            Role::Syntax(rgb) => Some(rgb),
            _ => None,
        })
        .collect();
    app.override_theme(Theme::OneLight);
    let one_colors: Vec<_> = app
        .lines
        .iter()
        .flat_map(|line| &line.content)
        .filter_map(|g| match g.style.role {
            Role::Syntax(rgb) => Some(rgb),
            _ => None,
        })
        .collect();
    app.override_theme(Theme::GithubLight);
    let gh_colors: Vec<_> = app
        .lines
        .iter()
        .flat_map(|line| &line.content)
        .filter_map(|g| match g.style.role {
            Role::Syntax(rgb) => Some(rgb),
            _ => None,
        })
        .collect();
    assert!(!gruv_colors.is_empty());
    assert_ne!(gruv_colors, one_colors);
    assert_ne!(gruv_colors, gh_colors);
    assert_ne!(one_colors, gh_colors);
}

#[test]
fn showcase_smoke_covers_all_widths_and_stays_plain_text() {
    for width in [50, 80, 100, 140] {
        let output = headless(SHOWCASE.into(), width, &Config::default());
        assert!(output.contains("zmd 分屏阅读手册"));
        assert!(output.contains("󰋩"));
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
    assert!(
        !Document::parse(literal.into())
            .folds
            .iter()
            .any(|f| f.kind == FoldKind::Details)
    );
}

#[test]
fn table_zoom_and_yank_dispatch_keep_other_vim_prefixes() {
    let source = "| ID | Description |\n| --- | --- |\n| 126 | Very long table content xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx |\n";
    let mut app = reader(source, 36, 13);
    key(&mut app, &["T"]);
    assert!(app.lines.iter().any(|l| l.table_cards && line_text(l).contains("󰓫 ID")));
    key(&mut app, &["z", "S"]);
    assert!(app.lines.iter().any(|l| l.table_cards));
    key(&mut app, &["Enter"]);
    assert!(app.lines.iter().any(|line| line.content_width() > 36));
    key(&mut app, &["l", "l", "Esc"]);
    assert!(app.lines.iter().any(|l| l.table_cards));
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

#[test]
fn vim_motions_text_objects_and_yank_operator_combinations() {
    let source = "alpha-beta \"quoted text\" (inner [nested]) 中文词组 end.\n\nSecond paragraph line.\n";
    let mut app = reader(source, 80, 15);
    // `ye` yanks inclusive to end of word (`alpha`), cursor stays at col 0
    assert_eq!(key(&mut app, &["y", "e"]), Action::Copy("alpha".into()));
    assert_eq!(app.cursor.col, 0);
    // `yE` yanks inclusive to end of WORD (`alpha-beta`)
    assert_eq!(
        key(&mut app, &["y", "E"]),
        Action::Copy("alpha-beta".into())
    );
    // `ve` in Visual mode selects inclusive `alpha`, then `y` copies it
    assert_eq!(
        key(&mut app, &["v", "e", "y"]),
        Action::Copy("alpha".into())
    );
    // `v2e` with count in Visual mode selects `alpha-` (word 1: alpha, word 2: -)
    assert_eq!(
        key(&mut app, &["0", "v", "2", "e", "y"]),
        Action::Copy("alpha-".into())
    );
    // `vEy` selects WORD `alpha-beta`
    assert_eq!(
        key(&mut app, &["0", "v", "E", "y"]),
        Action::Copy("alpha-beta".into())
    );
    // `yw` yanks exclusive up to next word (`-`)
    assert_eq!(
        key(&mut app, &["0", "y", "w"]),
        Action::Copy("alpha".into())
    );
    // `yW` yanks exclusive up to next WORD including trailing space
    assert_eq!(
        key(&mut app, &["0", "y", "W"]),
        Action::Copy("alpha-beta ".into())
    );
    // `yf"` yanks inclusive through closing quote; `yt"` stops before `"`
    assert_eq!(
        key(&mut app, &["0", "y", "t", "\""]),
        Action::Copy("alpha-beta ".into())
    );
    assert_eq!(
        key(&mut app, &["0", "v", "f", "\"", "y"]),
        Action::Copy("alpha-beta \"".into())
    );
    // Text objects: `yi"` / `ya"` / `vi(` / `va(` / `yiw` / `yiW` / `vip` / `yy`
    assert_eq!(
        key(&mut app, &["0", "W", "l", "y", "i", "\""]),
        Action::Copy("quoted text".into())
    );
    assert_eq!(
        key(&mut app, &["0", "W", "l", "y", "a", "\""]),
        Action::Copy("\"quoted text\"".into())
    );
    assert_eq!(
        key(&mut app, &["0", "W", "l", "y", "i", "w"]),
        Action::Copy("quoted".into())
    );
    assert_eq!(
        key(&mut app, &["0", "y", "i", "W"]),
        Action::Copy("alpha-beta".into())
    );
    // Jump into `(inner [nested])` via `(` and test `vi(` + `y%`
    assert_eq!(
        key(&mut app, &["0", "v", "f", "(", "Esc", "y", "%"]),
        Action::Copy("(inner [nested])".into())
    );
    assert_eq!(
        key(&mut app, &["l", "v", "i", "(", "y"]),
        Action::Copy("inner [nested]".into())
    );
    assert_eq!(
        key(&mut app, &["l", "y", "a", "("]),
        Action::Copy("(inner [nested])".into())
    );
    // `yy` yanks current line, `y$` yanks to EOL, `g_` lands on last non-blank
    assert_eq!(
        key(&mut app, &["0", "y", "y"]),
        Action::Copy("alpha-beta \"quoted text\" (inner [nested]) 中文词组 end.".into())
    );
    assert_eq!(
        key(&mut app, &["0", "y", "$"]),
        Action::Copy("alpha-beta \"quoted text\" (inner [nested]) 中文词组 end.".into())
    );
    // `ge` moves backward to end of previous word
    key(&mut app, &["$", "g", "e"]);
    assert_eq!(key(&mut app, &["y", "i", "w"]), Action::Copy("end".into()));
    // `vo` swaps visual anchor and cursor
    key(&mut app, &["0", "v", "e", "o", "h"]);
    assert_eq!(key(&mut app, &["y"]), Action::Copy("alpha".into()));
    // `yip` yanks inner paragraph
    key(&mut app, &["j", "j"]);
    assert_eq!(
        key(&mut app, &["y", "i", "p"]),
        Action::Copy("Second paragraph line.".into())
    );
}

#[test]
fn adaptive_list_spacing_rules_balanced_table_and_centered_cards() {
    // 1. Plan 1A list spacing: compact 1-line list stays tight; wrapped/nested list adds 1 blank line.
    let compact = "- Apple\n- Banana\n- Cherry\n";
    let compact_out = headless(compact.into(), 80, &Config::default());
    assert_eq!(compact_out.lines().count(), 3, "{compact_out}");

    let nested = "1. Parent one\n   - Child a\n   - Child b\n2. Parent two\n   - Child c\n";
    let nested_out = headless(nested.into(), 80, &Config::default());
    let nested_lines: Vec<_> = nested_out.lines().collect();
    let p2 = nested_lines
        .iter()
        .position(|l| l.contains("2. Parent two"))
        .unwrap();
    assert!(nested_lines[p2 - 1].is_empty(), "{nested_lines:#?}");
    // Single-line children stay compact (no blank between Child a and Child b).
    let cb = nested_lines
        .iter()
        .position(|l| l.contains("Child b"))
        .unwrap();
    assert!(nested_lines[cb - 1].contains("Child a"), "{nested_lines:#?}");

    // Quoted multi-line list in Wrapped mode inserts a clean quote rail without leaking the next list marker.
    let quoted_list = "> > 9. First quoted item with enough prose to wrap across at least two lines in a narrow pane.\n> > 10. Second quoted item.\n";
    let ql_out = headless(
        quoted_list.into(),
        48,
        &Config {
            list_spacing: zmd::config::ListSpacing::Wrapped,
            ..Config::default()
        },
    );
    let ql_lines: Vec<_> = ql_out.lines().collect();
    let item10 = ql_lines.iter().position(|l| l.contains("10. Second")).unwrap();
    assert_eq!(ql_lines[item10 - 1].trim(), "▎ ▎", "{ql_lines:#?}");

    // Structural (default): flat wrapped bullets stay compact (no blank between plain prose items),
    // and top-level lists indent +2 relative to their intro paragraph.
    let flat_wrapped = "Intro paragraph:\n\n- First bullet with enough text to wrap across two lines inside a sixty column pane.\n- Second bullet with enough text to wrap across two lines too.\n";
    let fw_out = headless(flat_wrapped.into(), 60, &Config::default());
    let fw_lines: Vec<_> = fw_out.lines().collect();
    let intro_idx = fw_lines.iter().position(|l| l.contains("Intro")).unwrap();
    let b1 = fw_lines.iter().position(|l| l.contains("First bullet")).unwrap();
    let b2 = fw_lines.iter().position(|l| l.contains("Second bullet")).unwrap();
    let lead = |s: &str| s.chars().take_while(|&c| c == ' ').count();
    assert_eq!(lead(fw_lines[b1]), lead(fw_lines[intro_idx]) + 2, "{fw_lines:#?}");
    assert!(!fw_lines[b2 - 1].is_empty(), "plain flat bullets stay compact in Structural mode: {fw_lines:#?}");

    // 2. All 3 RuleStyle options centered with top & bottom blank lines.
    for (style, needle) in [
        (zmd::config::RuleStyle::Tapered, "╌"),
        (zmd::config::RuleStyle::Diamond, "󰜌"),
        (zmd::config::RuleStyle::Dot, "─  ·  ─"),
    ] {
        let cfg = Config {
            rule_style: style,
            ..Config::default()
        };
        let out = headless("Above\n\n---\nBelow\n".into(), 80, &cfg);
        let rows: Vec<_> = out.lines().collect();
        let idx = rows.iter().position(|l| l.contains(needle)).unwrap();
        assert!(rows[idx - 1].is_empty(), "{rows:#?}");
        assert!(rows[idx + 1].is_empty(), "{rows:#?}");
        assert!(rows[idx].starts_with("   "), "rule should be centered: {rows:#?}");
    }

    // 3. Narrow forced-grid table balances dense prose column instead of starving it.
    let table_md = "| 模块 | 推荐选型 | 源码验证理由 |\n| :--- | :--- | :--- |\n| Markdown 解析 | comrak（ink 同款） | 原生内置全套 GFM、Alerts、Frontmatter、Footnotes、Math、Wikilinks、sourcepos 树形 AST；记得加上 ink 同款的深度/DoS 保护上限。 |\n| TUI 框架 | ratatui + crossterm | 自管 Vec<VisualLine> 虚拟行缓存与视口切片，绝不用 Paragraph::wrap；外包 CSI ?2026h/l；用 usize 存文档行号。 |\n| 语法高亮 | syntect (+ two-face 扩展语法) | codex/ink/treemd 全部验证稳定；自带优质浅色主题；按 (lang, code_hash) 缓存。 |\n";
    let grid_cfg = Config {
        table_style: TableStyle::Grid,
        table_border: TableBorder::Box,
        ..Config::default()
    };
    let doc = Document::parse(table_md.into());
    let grid_lines = layout(&doc, &FoldState::default(), &grid_cfg, 84);
    let top = grid_lines
        .iter()
        .map(line_text)
        .find(|l| l.contains('╭'))
        .unwrap();
    let segs: Vec<usize> = top
        .trim()
        .trim_start_matches('╭')
        .trim_end_matches('╮')
        .split('┬')
        .map(text::width)
        .collect();
    assert_eq!(segs.len(), 3, "{top}");
    assert!(
        segs[2] > segs[1] && segs[2] >= 36,
        "prose column should dominate over sparse column: {segs:?}\n{top}"
    );

    // 4. Card view: Rule (Fusion A) centers symmetrically with Swiss top-rule & dotted inner hairline;
    //    Bands alternates CardAlt/CardBand surfaces per field with zero inner divider rows.
    let card_cfg = Config {
        table_style: TableStyle::Cards,
        card_width: 60,
        card_align: zmd::config::Alignment::Center,
        card_style: zmd::config::CardStyle::Rule,
        ..Config::default()
    };
    let card_lines = layout(&doc, &FoldState::default(), &card_cfg, 120);
    let top_rule = card_lines
        .iter()
        .find(|l| line_text(l).contains("━━━"))
        .unwrap();
    assert_eq!(top_rule.x, 30, "60-col card in 120-col pane must center at x=30");
    assert_eq!(top_rule.width, 60);
    assert!(card_lines.iter().any(|l| line_text(l).contains("┄┄┄")));
    assert!(card_lines.iter().any(|l| {
        line_text(l).contains("Markdown 解析") && l.surface == Some(Surface::Card)
    }));
    assert!(card_lines.iter().any(|l| line_text(l).contains("│ 原生内置")));

    let bands_cfg = Config {
        card_style: zmd::config::CardStyle::Bands,
        ..card_cfg
    };
    let bands_lines = layout(&doc, &FoldState::default(), &bands_cfg, 120);
    assert!(!bands_lines.iter().any(|l| line_text(l).contains("┄┄┄")));
    assert!(bands_lines.iter().any(|l| l.surface == Some(Surface::CodeHeader)));
    assert!(bands_lines.iter().any(|l| l.surface == Some(Surface::CardAlt)));
    assert!(bands_lines.iter().any(|l| l.surface == Some(Surface::CardBand)));
}

#[test]
fn spacing_bugfixes_editorial_rhythm_neovim_folding_and_fuse_mermaid() {
    // 1. Spacing bug fixes: list->para gets 1 blank, separate blockquotes don't weld with ▎,
    //    callout para1->para2 gets railed blank, closed frontmatter->para gets 1 blank,
    //    H2 gets 2 blanks before & 1 after, H3 gets 1 before & 0 after.
    let doc_src = "# Title\n\nIntro\n\n## Section\n\n### Sub\n\nBody under sub.\n\n### Sub Two\n\n- item one\n- item two\n\nAfter list.\n\n> quote one\n\n> quote two\n\n> [!NOTE] Callout\n> First line.\n>\n> Second line.\n";
    let out = headless(doc_src.into(), 88, &Config::default());
    let rows: Vec<_> = out.lines().collect();
    let h2 = rows.iter().position(|l| l.contains("Section")).unwrap();
    assert!(rows[h2 - 2].is_empty(), "H2 needs blank above micro-rule: {rows:#?}");
    assert!(rows[h2 - 1].contains('▔'), "H2 gets 1/8 top micro-rule: {rows:#?}");
    assert!(rows[h2 + 1].is_empty(), "H2 needs 1 blank after: {rows:#?}");
    let h3 = rows.iter().position(|l| l.contains("■ Sub\n") || l.trim() == "■ Sub").unwrap();
    assert!(rows[h3 + 1].is_empty(), "H3 needs 1 blank after: {rows:#?}");
    assert!(rows[h3 + 2].contains("Body under sub"), "{rows:#?}");
    // Clean stepped indentation without │ bars: H3 is +2 right of H2, H3 body is +2 right of H3.
    let lead = |s: &str| s.chars().take_while(|&c| c == ' ').count();
    assert_eq!(lead(rows[h3]), lead(rows[h2]) + 2, "H3 indents +2 from H2: {rows:#?}");
    assert_eq!(lead(rows[h3 + 2]), lead(rows[h3]) + 2, "H3 body indents +2 from H3: {rows:#?}");
    let h3_two = rows.iter().position(|l| l.contains("Sub Two")).unwrap();
    assert!(rows[h3_two - 1].is_empty(), "H3 after body gets clean blank (no underline collision): {rows:#?}");
    let after_list = rows.iter().position(|l| l.contains("After list")).unwrap();
    assert!(rows[after_list - 1].is_empty(), "list->para must have blank: {rows:#?}");
    let q2 = rows.iter().position(|l| l.contains("quote two")).unwrap();
    assert!(rows[q2 - 1].is_empty(), "separate blockquotes must not share ▎ rail: {rows:#?}");
    let c1 = rows.iter().position(|l| l.contains("First line")).unwrap();
    assert!(rows[c1].contains("┃   First line"), "callout body aligns under title: {rows:#?}");
    let c2 = rows.iter().position(|l| l.contains("Second line")).unwrap();
    assert_eq!(rows[c2 - 1].trim(), "┃", "callout para1->para2 needs railed blank: {rows:#?}");

    // Closed frontmatter -> paragraph gets 1 blank.
    let fm_out = headless(
        "---\ntitle: Demo\n---\n\nFirst para.\n".into(),
        80,
        &Config {
            frontmatter: Frontmatter::Closed,
            ..Config::default()
        },
    );
    let fm_rows: Vec<_> = fm_out.lines().collect();
    let fp = fm_rows.iter().position(|l| l.contains("First para")).unwrap();
    assert!(fm_rows[fp - 1].is_empty(), "{fm_rows:#?}");

    // 2. Neovim-aligned multi-level folding (nested lists + code block + zm/zr + Surface::Folded UI).
    let fold_src = "# Chain\n\n- a\n  - b\n    - c\n- d\n\n```c\nworker_thread();\n-> delayed_work();\n:4701 mutex_lock();\n```\n";
    let mut app = reader(fold_src, 80, 20);
    assert!(app.doc.folds.iter().any(|f| matches!(f.kind, FoldKind::ListItem(1))));
    assert!(app.doc.folds.iter().any(|f| matches!(f.kind, FoldKind::ListItem(2))));
    assert!(app.doc.folds.iter().any(|f| f.kind == FoldKind::Code));
    // `zm` folds deepest level first (nested `- b` and code block), leaving `- a` visible.
    key(&mut app, &["z", "m"]);
    assert!(app.lines.iter().any(|l| line_text(l).contains(" a")));
    assert!(app.lines.iter().any(|l| l.surface == Some(Surface::Folded) && line_text(l).contains("󰅂")));
    assert!(!app.lines.iter().any(|l| line_text(l).contains("󰨐 c")));
    // `zr` opens back up cleanly.
    key(&mut app, &["z", "r"]);
    assert!(app.lines.iter().any(|l| line_text(l).contains("󰨐 c")));

    // 3. Real-world dense 10-node FUSE/VirtioFS Mermaid flowchart renders cleanly at 80/100/120 cols
    //    with `\n` unescaped, dotted `-.->` preserved, zero label loss, and Diagram Zoom via Enter.
    let fuse_mermaid = r#"```mermaid
flowchart TD
    VFS["Guest VFS (inode/file/dir/dax)"] --> FUSE["fuse.ko 核心 (inode.c / file.c / dir.c / dev.c / dax.c)"]
    FUSE -->|"fiq->ops (struct fuse_iqueue_ops)"| SWITCH{"传输后端分派"}
    SWITCH -->|"/dev/fuse: fuse_dev_fiq_ops"| DEVFUSE["dev.c: 唤醒 fiq->waitq\n用户态 read()/write() 拉取"]
    SWITCH -->|"VirtioFS: virtio_fs_fiq_ops"| VFSDRV["virtiofs.ko (virtio_fs.c)"]
    VFSDRV -->|"FORGET (1个/次, 无 batch)"| VQ0["vqs[0]: VQ_HIPRIO"]
    VFSDRV -->|"普通 FUSE 请求 (硬编码单队列!)"| VQ1["vqs[1]: VQ_REQUEST (requests.0)"]
    VFSDRV -.->|"已创建但未使用 (TODO multiqueue)"| VQN["vqs[2..N]: requests.1..(N-1)"]
    VQ0 --> VRING["Virtio PCI Virtqueue (SG 映射 req->argbuf + pages)"]
    VQ1 --> VRING
    FUSE -.->|"FUSE_IS_DAX(inode) -> dax.c (2MiB 块)"| DAX["FUSE_SETUPMAPPING / REMOVEMAPPING\nPCI SHM Window (VIRTIO_FS_SHMCAP_ID_CACHE)"]
```"#;
    for width in [80, 100, 120] {
        let rendered = headless(fuse_mermaid.into(), width, &Config::default());
        assert!(!rendered.contains("too wide"), "width {width}:\n{rendered}");
        assert!(!rendered.contains("\\n"), "literal \\n leaked at {width}:\n{rendered}");
        assert!(rendered.contains("┌"), "expected drawn diagram at {width}:\n{rendered}");
        assert!(rendered.contains("FORGET"), "FORGET edge label dropped at {width}:\n{rendered}");
        assert!(rendered.contains("┆") || rendered.contains("┄"), "dashed -.-> missing at {width}:\n{rendered}");
        assert!(
            rendered.lines().all(|l| text::width(l) <= width),
            "line overflowed width {width}:\n{rendered}"
        );
    }
    let mut diag_app = reader(fuse_mermaid, 80, 24);
    key(&mut diag_app, &["j", "Enter"]);
    assert!(diag_app.lines.iter().any(|l| line_text(l).contains("Guest VFS")));
}

#[test]
fn audit_fixes_cover_details_containers_tables_mermaid_frontmatter_and_a2_cursor() {
    use zmd::config::{Alignment, ListSpacing};

    // H1: Closed <details> at the start of a blockquote (or list item) hides its body & closing tag.
    let details_quote = "> <details><summary>S</summary>\n> x\n> </details>\n";
    let dq_out = headless(details_quote.into(), 52, &Config::default());
    assert!(dq_out.contains("󰅂 S"), "{dq_out}");
    assert!(!dq_out.contains("▎ x"), "{dq_out}");
    assert!(!dq_out.contains("</details>"), "{dq_out}");
    let details_list = "-\n  <details><summary>ItemS</summary>\n  hidden_in_list\n  </details>\n";
    let dl_out = headless(details_list.into(), 52, &Config::default());
    assert!(dl_out.contains("󰅂 ItemS"), "{dl_out}");
    assert!(!dl_out.contains("hidden_in_list"), "{dl_out}");
    assert!(!dl_out.contains("</details>"), "{dl_out}");

    // H2: Mermaid parallel edges keep both labels; directed self-loop keeps arrow and label.
    let parallel_lr = "flowchart LR\nA -->|one| B\nA -->|two| B\n";
    let plr_rows = diagram::render(parallel_lr, 52).unwrap();
    let plr_text: String = plr_rows
        .iter()
        .map(|r| r.iter().map(|s| s.text.as_str()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(plr_text.contains("one") && plr_text.contains("two"), "{plr_text}");

    let parallel_tb = "flowchart TB\nA -->|one| B\nA -->|two| B\n";
    let ptb_rows = diagram::render(parallel_tb, 52).unwrap();
    let ptb_text: String = ptb_rows
        .iter()
        .map(|r| r.iter().map(|s| s.text.as_str()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(ptb_text.contains("one") && ptb_text.contains("two"), "{ptb_text}");

    for dir in ["TB", "LR"] {
        let loop_rows = diagram::render(&format!("flowchart {dir}\nA -->|retry| A\n"), 52).unwrap();
        let loop_text: String = loop_rows
            .iter()
            .map(|r| r.iter().map(|s| s.text.as_str()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            loop_text.contains("retry") && loop_text.contains('◄'),
            "{dir}:\n{loop_text}"
        );
    }

    // H3: Mermaid legend continuations never silently drop trailing characters.
    let legend_md = "```mermaid\nflowchart TB\nA -->|xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxZ| B\nA -->|12345678901234| C\nA -->|12345678901234| D\n```\n";
    let leg_out = headless(legend_md.into(), 52, &Config::default());
    assert!(leg_out.contains('Z'), "legend dropped Z:\n{leg_out}");
    assert!(
        leg_out.lines().all(|l| text::width(l) <= 52),
        "legend overflowed 52:\n{leg_out}"
    );

    // M1: Table inside a list item only emits the bullet on its very first rendered row.
    let list_table = "- | k |\n  | - |\n  | v |\n";
    for style in [TableStyle::Grid, TableStyle::Cards] {
        let out = headless(
            list_table.into(),
            52,
            &Config {
                table_style: style,
                ..Config::default()
            },
        );
        assert_eq!(out.matches('').count(), 1, "{style:?}:\n{out}");
    }

    // M2: Forced grid never silently drops columns in headless output.
    let wide_12 = "|a|b|c|d|e|f|g|h|i|j|k|l|\n|-|-|-|-|-|-|-|-|-|-|-|-|\n|1|2|3|4|5|6|7|8|9|A|B|C|\n";
    let m2_out = headless(
        wide_12.into(),
        52,
        &Config {
            table_style: TableStyle::Grid,
            ..Config::default()
        },
    );
    for ch in ['a', 'l', '1', 'B', 'C'] {
        assert!(m2_out.contains(ch), "missing {ch}:\n{m2_out}");
    }
    assert!(m2_out.lines().all(|l| text::width(l) <= 52), "{m2_out}");

    // M3: Quoted table at width 120 (and under H3) keeps a rock-steady quote rail on every row.
    let quoted_tbl = "### Section\n\n> a\n>\n> | k |\n> | - |\n> | v |\n>\n> b\n";
    let qt_out = headless(quoted_tbl.into(), 120, &Config::default());
    let rail_cols: Vec<usize> = qt_out
        .lines()
        .filter_map(|l| l.find('▎').map(|i| text::width(&l[..i])))
        .collect();
    assert!(rail_cols.len() >= 7, "{qt_out}");
    assert!(
        rail_cols.iter().all(|&c| c == rail_cols[0]),
        "quote rail jumped: {rail_cols:?}\n{qt_out}"
    );

    // M4: Loose quoted list keeps blank separator in Source list_spacing mode.
    let loose_quoted = "> - a\n>\n> - b\n";
    let lq_out = headless(
        loose_quoted.into(),
        52,
        &Config {
            list_spacing: ListSpacing::Source,
            ..Config::default()
        },
    );
    let lq_rows: Vec<_> = lq_out.lines().collect();
    assert_eq!(lq_rows.len(), 3, "{lq_rows:#?}");
    assert_eq!(lq_rows[1].trim(), "▎", "{lq_rows:#?}");

    // M5: Quote nested inside a list inside a quote preserves inner rail on blank lines.
    let nested_q = "> - a\n>\n>   > b\n>   >\n>   > c\n";
    let nq_out = headless(nested_q.into(), 52, &Config::default());
    let nq_rows: Vec<_> = nq_out.lines().collect();
    let idx_b = nq_rows.iter().position(|l| l.contains("▎ b")).unwrap();
    let idx_c = nq_rows.iter().position(|l| l.contains("▎ c")).unwrap();
    assert_eq!(idx_c, idx_b + 2, "{nq_rows:#?}");
    assert_eq!(nq_rows[idx_b + 1].matches('▎').count(), 2, "{nq_rows:#?}");
    assert_eq!(
        nq_rows[idx_b + 1].rfind('▎'),
        nq_rows[idx_b].rfind('▎'),
        "{nq_rows:#?}"
    );

    // M6: Callout rail keeps continuous Callout surface across spacers and nested code blocks,
    // without bleeding tint into leading section_indent whitespace.
    let callout_code = "## Sec\n\n> [!NOTE]\n> a\n>\n> ```txt\n> b\n> ```\n>\n> c\n";
    let cc_doc = Document::parse(callout_code.into());
    let cc_lines = layout(&cc_doc, &FoldState::default(), &Config::default(), 60);
    let note_rows: Vec<_> = cc_lines
        .iter()
        .filter(|l| l.prefix.iter().any(|g| g.text == "┃"))
        .collect();
    assert!(note_rows.len() >= 6, "expected a, spacer, header, b, spacer, c");
    for row in &note_rows {
        let rail_idx = row.prefix.iter().position(|g| g.text == "┃").unwrap();
        for before in 0..rail_idx {
            assert_eq!(
                row.prefix_surfaces.get(before).copied().flatten(),
                None,
                "section indent must stay unpainted: {:?}",
                line_text(row)
            );
        }
        assert!(
            matches!(
                row.prefix_surfaces.get(rail_idx).copied().flatten(),
                Some(Surface::Callout(_))
            ),
            "callout rail lost tint on {:?}",
            line_text(row)
        );
    }

    // M7: Narrow card caption fits post-prefix budget cleanly.
    let narrow_card = headless(
        "> | a |\n> | - |\n> | b |\n".into(),
        52,
        &Config {
            table_style: TableStyle::Cards,
            card_width: 20,
            ..Config::default()
        },
    );
    let cap_line = narrow_card.lines().next().unwrap();
    assert!(
        text::width(cap_line) <= 22,
        "caption exceeded 20-col card frame + margin: {cap_line:?}"
    );

    // M8: Mermaid horizontal multiline edge label never injects a literal newline into a canvas row.
    let ml_rows = diagram::render("flowchart LR\nA -->|line1<br/>line2| B\n", 52).unwrap();
    for row in &ml_rows {
        let s: String = row.iter().map(|sp| sp.text.as_str()).collect();
        assert!(!s.contains('\n'), "newline leaked in canvas row: {s:?}");
    }
    let ml_all: String = ml_rows
        .iter()
        .map(|r| r.iter().map(|s| s.text.as_str()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(ml_all.contains("line1") && ml_all.contains("line2"), "{ml_all}");
    assert!(ml_all.lines().any(|l| l.matches("┌───┐").count() == 2), "{ml_all}");

    // M9: ER diagram outline fallback preserves cardinality endpoints (no spurious directional ▸).
    let er_src = "erDiagram\nA ||--o{ BBBBBBBBBB : owns\nA ||--o{ CCCCCCCCCC : owns\nA ||--o{ DDDDDDDDDD : owns\n";
    let er_rows = diagram::render(er_src, 30).unwrap();
    let er_text: String = er_rows
        .iter()
        .map(|r| r.iter().map(|s| s.text.as_str()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(er_text.contains("║") && er_text.contains("○{"), "{er_text}");
    assert!(!er_text.contains('►'), "ER outline must not turn cardinality into ►:\n{er_text}");

    // L2: Left-aligned cards share document margin (2 cols at width 52, 1 col at width 32).
    let left_card = headless(
        "A\n\n|k|\n|-|\n|v|\n".into(),
        52,
        &Config {
            alignment: Alignment::Left,
            table_style: TableStyle::Cards,
            card_align: Alignment::Left,
            ..Config::default()
        },
    );
    let lc_rows: Vec<_> = left_card.lines().collect();
    assert_eq!(lc_rows[0], "  A", "{lc_rows:#?}");
    assert!(
        lc_rows[2].starts_with("  󰓫"),
        "Left card must align at col 2: {lc_rows:#?}"
    );
    let narrow_card = headless(
        "A\n\n|k|\n|-|\n|v|\n".into(),
        32,
        &Config {
            alignment: Alignment::Left,
            table_style: TableStyle::Cards,
            card_align: Alignment::Left,
            ..Config::default()
        },
    );
    let nc_rows: Vec<_> = narrow_card.lines().collect();
    assert_eq!(nc_rows[0], " A", "{nc_rows:#?}");
    assert!(
        nc_rows[2].starts_with(" 󰓫"),
        "Narrow left card must align at col 1: {nc_rows:#?}"
    );

    // L3: Quoted H2 never receives a top-level micro-rule ▔.
    let quoted_h2 = headless("a\n\n> ## b\n".into(), 52, &Config::default());
    assert!(!quoted_h2.contains('▔'), "{quoted_h2}");

    // Bonus + L4: Open frontmatter has zero stray blank between Summary and Properties,
    // and inline frontmatter uses its full first-line budget without double-subtracting indent.
    let fm_src = "---\na: '1234567890 1234567890 1234567890 123456789'\n---\n\nBody.\n";
    let fm_out = headless(
        fm_src.into(),
        52,
        &Config {
            frontmatter: Frontmatter::Open,
            ..Config::default()
        },
    );
    let fm_rows: Vec<_> = fm_out.lines().collect();
    let hdr_idx = fm_rows.iter().position(|l| l.contains("YAML frontmatter")).unwrap();
    assert!(
        fm_rows[hdr_idx + 1].contains("│ a:"),
        "no stray blank between open frontmatter header and properties: {fm_rows:#?}"
    );
    assert!(
        fm_rows[hdr_idx + 1].contains("123456789"),
        "42-col value must fit on one line at width 52 (body 48): {fm_rows:#?}"
    );

    // L1 / A2: Blank lines carry contextual cursor_x instead of jumping to col 0,
    // while keeping plain() empty (zero trailing spaces).
    let a2_doc = Document::parse("# Title\n\nIntro\n\nMore\n".into());
    let a2_lines = layout(&a2_doc, &FoldState::default(), &Config::default(), 60);
    let intro_idx = a2_lines.iter().position(|l| line_text(l).contains("Intro")).unwrap();
    let more_idx = a2_lines.iter().position(|l| line_text(l).contains("More")).unwrap();
    assert_eq!(more_idx, intro_idx + 2);
    let blank = &a2_lines[intro_idx + 1];
    assert_eq!(blank.plain(0, 60), "");
    assert_eq!(
        blank.cursor_x,
        Some(a2_lines[intro_idx].x + a2_lines[intro_idx].prefix.iter().map(|g| g.width()).sum::<usize>())
    );
}

#[test]
fn adaptive_figure_framing_centers_in_normal_text_areas_and_aligns_small_figs_in_wide_areas() {
    use zmd::config::Alignment;

    let small_md = "# Arch\n\nIntro prose.\n\n```mermaid\nflowchart LR\nA --> B\n```\n\n$$\n\\frac{1}{2}\n$$\n";
    let small_doc = Document::parse(small_md.into());

    // 1. Normal / split text area (body <= 104): B-mode centered with body-proportional min width.
    for (pane, expected_min_w) in [(60, 33), (80, 45), (100, 56), (120, 56), (140, 56)] {
        let lines = layout(&small_doc, &FoldState::default(), &Config::default(), pane);
        for lang in ["Mermaid", "LaTeX"] {
            let hdr = lines
                .iter()
                .find(|l| line_text(l).contains(lang))
                .unwrap_or_else(|| panic!("missing {lang} at {pane}"));
            assert_eq!(hdr.width, expected_min_w, "{lang} width at pane {pane}");
            assert_eq!(
                hdr.x,
                (pane - expected_min_w) / 2,
                "{lang} should be centered at pane {pane}"
            );
        }
    }

    // 2. Large diagram in 120-col pane (body=96) breaks out past prose measure and centers cleanly.
    let fuse_md = "# Kernel\n\nIntro.\n\n```mermaid\nflowchart TD\n    VFS[\"Guest VFS (inode/file/dir/dax)\"] --> FUSE[\"fuse.ko 核心 (inode.c / file.c / dir.c / dev.c / dax.c)\"]\n    FUSE -->|\"fiq->ops (struct fuse_iqueue_ops)\"| SWITCH{\"传输后端分派\"}\n    SWITCH -->|\"/dev/fuse: fuse_dev_fiq_ops\"| DEVFUSE[\"dev.c: 唤醒 fiq->waitq\\n用户态 read()/write() 拉取\"]\n    SWITCH -->|\"VirtioFS: virtio_fs_fiq_ops\"| VFSDRV[\"virtiofs.ko (virtio_fs.c)\"]\n    VFSDRV -->|\"FORGET (1个/次, 无 batch)\"| VQ0[\"vqs[0]: VQ_HIPRIO\"]\n    VFSDRV -->|\"普通 FUSE 请求 (硬编码单队列!)\"| VQ1[\"vqs[1]: VQ_REQUEST (requests.0)\"]\n    VFSDRV -.->|\"已创建但未使用 (TODO multiqueue)\"| VQN[\"vqs[2..N]: requests.1..(N-1)\"]\n    VQ0 --> VRING[\"Virtio PCI Virtqueue (SG 映射 req->argbuf + pages)\"]\n    VQ1 --> VRING\n    FUSE -.->|\"FUSE_IS_DAX(inode) -> dax.c (2MiB 块)\"| DAX[\"FUSE_SETUPMAPPING / REMOVEMAPPING\\nPCI SHM Window (VIRTIO_FS_SHMCAP_ID_CACHE)\"]\n```\n";
    let fuse_doc = Document::parse(fuse_md.into());
    let fuse_120 = layout(&fuse_doc, &FoldState::default(), &Config::default(), 120);
    let fuse_hdr = fuse_120
        .iter()
        .find(|l| line_text(l).contains("Mermaid"))
        .unwrap();
    assert!(fuse_hdr.width > 96 && fuse_hdr.width <= 116, "{fuse_hdr:?}");
    assert_eq!(fuse_hdr.x, (120 - fuse_hdr.width) / 2);

    // 3. Ultra-wide text area (body > 104, e.g. Full at 150 cols):
    //    small/medium diagrams align with prose + section_indent; large diagrams center.
    let wide_cfg = Config {
        alignment: Alignment::Full,
        ..Config::default()
    };
    let small_wide = layout(&small_doc, &FoldState::default(), &wide_cfg, 150);
    let intro_wide = small_wide
        .iter()
        .find(|l| line_text(l).contains("Intro prose"))
        .unwrap();
    let intro_text_col =
        intro_wide.x + intro_wide.prefix.iter().map(|g| g.width()).sum::<usize>();
    let m_wide = small_wide
        .iter()
        .find(|l| line_text(l).contains("Mermaid"))
        .unwrap();
    assert_eq!(m_wide.x, intro_text_col, "small diagram aligns with prose in ultra-wide area");
    assert_eq!(m_wide.width, 40, "small diagram uses compact min_w=40 in ultra-wide area");

    let fuse_wide = layout(&fuse_doc, &FoldState::default(), &wide_cfg, 150);
    let fuse_wide_hdr = fuse_wide
        .iter()
        .find(|l| line_text(l).contains("Mermaid"))
        .unwrap();
    assert!(
        fuse_wide_hdr.width * 3 > 146 * 2,
        "large FUSE diagram exceeds 2/3 of wide body: {}",
        fuse_wide_hdr.width
    );
    assert_eq!(
        fuse_wide_hdr.x,
        (150 - fuse_wide_hdr.width) / 2,
        "large diagram centers in ultra-wide area"
    );

    // 4. Folded and source-fallback Mermaid stay at prose measure (not full-pane 116 cols).
    let mut app = App::new(
        small_md.into(),
        None,
        None,
        Config::default(),
        Capabilities::default(),
        (120, 24),
        Positions::new(None),
    );
    let intro_x = app
        .lines
        .iter()
        .find(|l| line_text(l).contains("Intro prose"))
        .unwrap()
        .x;
    key(&mut app, &["/", "m", "e", "r", "m", "a", "i", "d", "Enter"]);
    key(&mut app, &["s"]);
    let src_hdr = app
        .lines
        .iter()
        .find(|l| line_text(l).contains("source view"))
        .unwrap();
    assert_eq!(src_hdr.width, 96, "source view snaps to prose measure");
    assert_eq!(src_hdr.x, intro_x, "source view aligns to prose doc_x");
    key(&mut app, &["s", "z", "a"]);
    let fold_hdr = app
        .lines
        .iter()
        .find(|l| line_text(l).contains("󰅂 󰒪 Mermaid"))
        .unwrap();
    assert_eq!(fold_hdr.width, 96, "folded Mermaid snaps to prose measure");
    assert_eq!(fold_hdr.x, intro_x, "folded Mermaid aligns to prose doc_x");
}

#[test]
fn booktabs_minimal_box_borders_auto_cards_engine_and_c2_indented_caption() {
    use zmd::config::Alignment;

    // 1. Border styles (Booktabs default, Minimal inner guides only, Box rounded) + live `zB` cycle.
    let metrics_md = "| Shard | QPS | p99 | Note |\n| :--- | ---: | ---: | :--- |\n| A | 243,180 | 8.6 ms | Retains emphasis. |\n| B | 109,432 | 19.2 ms | Compact metric row. |\n";
    let bt = headless(metrics_md.into(), 100, &Config::default());
    assert!(bt.contains("────") && bt.contains("━─") && bt.contains("─━"), "{bt}");
    assert!(!bt.contains('│') && !bt.contains('╭'), "Booktabs omits vertical/outer bars:\n{bt}");

    let min_out = headless(
        metrics_md.into(),
        100,
        &Config {
            table_border: TableBorder::Minimal,
            ..Config::default()
        },
    );
    assert!(min_out.contains('│') && min_out.contains('┼'), "{min_out}");
    assert!(!min_out.contains('╭') && !min_out.contains('╰'), "Minimal omits outer corners:\n{min_out}");

    let mut app = reader(metrics_md, 100, 20);
    assert!(!app.lines.iter().any(|l| line_text(l).contains('│')));
    key(&mut app, &["z", "B"]);
    assert!(app.lines.iter().any(|l| line_text(l).contains('│')));
    assert!(!app.lines.iter().any(|l| line_text(l).contains('╭')));
    key(&mut app, &["z", "B"]);
    assert!(app.lines.iter().any(|l| line_text(l).contains('╭')));
    key(&mut app, &["z", "B"]);
    assert!(!app.lines.iter().any(|l| line_text(l).contains('│')));

    // 2. Wide-screen prose-measure priority + Narrative soft cap + centered framing (no x=2 drift).
    let long_remark_md = "# Wide\n\nProse line.\n\n| Key | Value | Remark |\n| :--- | :--- | :--- |\n| alpha | 42 | This is a moderately long remark that should stay comfortably inside the reading measure instead of stretching across the entire 140 column screen. |\n";
    let lr_doc = Document::parse(long_remark_md.into());
    let lr_140 = layout(&lr_doc, &FoldState::default(), &Config::default(), 140);
    let top_rule = lr_140.iter().find(|l| line_text(l).contains("──────")).unwrap();
    assert!(
        top_rule.width <= 96,
        "Narrative soft cap keeps table inside 96-col measure: {}",
        top_rule.width
    );
    assert_eq!(
        top_rule.x,
        (140 - top_rule.width) / 2,
        "table must be centered in 140-col pane"
    );

    // Ultra-wide Full mode (body=146 > 104): small table aligns with prose + section_indent.
    let small_tbl_md = "# Wide\n\nIntro prose.\n\n| K | V |\n| - | - |\n| a | 1 |\n";
    let st_doc = Document::parse(small_tbl_md.into());
    let full_cfg = Config {
        alignment: Alignment::Full,
        ..Config::default()
    };
    let st_lines = layout(&st_doc, &FoldState::default(), &full_cfg, 150);
    let intro = st_lines.iter().find(|l| line_text(l).contains("Intro prose")).unwrap();
    let intro_col = intro.x + intro.prefix.iter().map(|g| g.width()).sum::<usize>();
    let st_hdr = st_lines
        .iter()
        .find(|l| line_text(l).contains("K") && line_text(l).contains("V"))
        .unwrap();
    assert_eq!(st_hdr.x, intro_col, "small table aligns with prose in ultra-wide area");

    // 3. Auto-Cards Engine + C2 caption rules:
    //    - Dense prose table auto-switches to Cards at 120 cols AND shows `cols`;
    //    - Manual Cards does NOT show `cols`;
    //    - Narrow pane auto-cards does NOT show `cols`;
    //    - C2 caption left title aligns with Card 1 title (col 2), right attrs align with `1 / N` (limit - 2).
    let dense_prose_md = "| 能力维度 | 方案 A | 方案 B | 方案 C |\n| :--- | :--- | :--- | :--- |\n| 渲染架构 | 自管虚拟行缓存与增量局部重绘，外包 CSI 2026 同步帧彻底避免 SSH 分屏闪屏。 | 每次输入全量重排整棵段落树并重新推流整个屏幕，长文滚动会出现明显抖动。 | 依赖外部无头渲染器按块输出位图再回传终端，对跨跳板机 SSH 兼容性很差。 |\n| 中英文混排 | 融合逐字折行、中文避头尾禁则与虚拟盘古之白，复制时自动还原纯净原文。 | 仅按空格分词导致长段中文在窄窗下硬截断或标点落到行首影响阅读节奏。 | 支持基本宽字符测量但缺少 URL 保护与组合字符修正，复杂表格经常错位。 |\n";
    // 3a. Auto-triggered by prose density -> Cards WITH `4 cols` and aligned C2 caption!
    let dense_out = headless(dense_prose_md.into(), 120, &Config::default());
    let dense_rows: Vec<_> = dense_out.lines().collect();
    let cap = dense_rows.iter().find(|l| l.contains("󰓫 能力维度")).unwrap();
    assert!(cap.contains("2 items · 4 cols · T grid"), "dense auto-cards must show cols:\n{cap}");
    let card1_title = dense_rows.iter().find(|l| l.contains("渲染架构") && l.contains("1 / 2")).unwrap();
    let col_of = |row: &str, needle: &str| text::width(&row[..row.find(needle).unwrap()]);
    assert_eq!(
        col_of(cap, "能力维度"),
        col_of(card1_title, "渲染架构"),
        "C2 caption primary title must align vertically with card title:\n{cap}\n{card1_title}"
    );
    assert_eq!(
        text::width(cap),
        text::width(card1_title),
        "C2 caption right attributes must indent 2 cols to align vertically with `1 / N`:\n{cap}\n{card1_title}"
    );

    // 3b. Manual Cards -> NO `cols` shown!
    let manual_out = headless(
        metrics_md.into(),
        120,
        &Config {
            table_style: TableStyle::Cards,
            ..Config::default()
        },
    );
    let manual_cap = manual_out.lines().find(|l| l.contains("󰓫 Shard")).unwrap();
    assert!(manual_cap.contains("2 items · T grid"), "{manual_cap}");
    assert!(!manual_cap.contains("cols"), "manual cards must NOT show cols:\n{manual_cap}");

    // 3c. Narrow pane triggered auto-cards -> NO `cols` shown!
    let narrow_out = headless(metrics_md.into(), 32, &Config::default());
    let narrow_cap = narrow_out.lines().find(|l| l.contains("󰓫 Shard")).unwrap();
    assert!(!narrow_cap.contains("cols"), "narrow auto-cards must NOT show cols:\n{narrow_cap}");
}

#[test]
fn codex_exhaustive_audit_regressions() {
    use zmd::config::Alignment;

    // Bug 1: Quoted compound list keeps topological fold parent < id and never panics.
    let quoted_compound = "> - x\n> - x\n>\n>   x\n";
    let qdoc = Document::parse(quoted_compound.into());
    for (id, fold) in qdoc.folds.iter().enumerate() {
        assert!(
            fold.parent.is_none_or(|p| p < id),
            "fold {id} has non-topological parent {:?}",
            fold.parent
        );
    }
    let qout = headless(quoted_compound.into(), 80, &Config::default());
    assert!(qout.contains("x"), "{qout}");

    // Bug 2: Blank-line A2 cursor never lands left of document gutter margin `default_x`
    // above wide breakout tables or wide centered Mermaid diagrams.
    let breakout_md = "## Section\n\nProseAnchor\n\n| ColA | ColB | ColC | ColD | ColE | ColF | ColG | ColH |\n| --- | --- | --- | --- | --- | --- | --- | --- |\n| alpha001 | bravo002 | charlie3 | delta004 | echo0005 | foxtrot6 | golf0007 | hotel008 |\n";
    let bdoc = Document::parse(breakout_md.into());
    let blines = layout(&bdoc, &FoldState::default(), &Config::default(), 120);
    let doc_x = zmd::layout::document_x(&Config::default(), 120, false);
    let prose_idx = blines
        .iter()
        .position(|l| line_text(l).contains("ProseAnchor"))
        .unwrap();
    let blank_after_prose = &blines[prose_idx + 1];
    assert!(blank_after_prose.content.is_empty());
    assert!(
        blank_after_prose.cursor_x.unwrap() >= doc_x,
        "blank cursor {:?} landed left of doc_x {doc_x}",
        blank_after_prose.cursor_x
    );

    // Bug 3: Pressing `s` (Source) or `za` (Fold) on a nested Mermaid diagram keeps the
    // cursor on the diagram block instead of jumping up 1 row to the blank spacer.
    let nested_mermaid = "> [!NOTE]\n> Lead line.\n>\n> ```mermaid\n> graph TD\n> A --> B\n> ```\n";
    let mut app = reader(nested_mermaid, 80, 24);
    let mermaid_row = app
        .lines
        .iter()
        .position(|l| line_text(l).contains("Mermaid"))
        .unwrap();
    app.cursor.row = mermaid_row;
    key(&mut app, &["s"]);
    assert!(
        app.active_line().block.is_some() && line_text(app.active_line()).contains("Mermaid"),
        "expected cursor to stay on Mermaid after `s`, landed on row {}: {:?}",
        app.cursor.row,
        line_text(app.active_line())
    );
    key(&mut app, &["z", "a"]);
    assert!(
        app.active_line().block.is_some() && line_text(app.active_line()).contains("Mermaid"),
        "expected cursor to stay on Mermaid after `za`, landed on row {}: {:?}",
        app.cursor.row,
        line_text(app.active_line())
    );

    // Bug 4: Wider Full pane (160 cols) matches narrower Center pane (140 cols) by using
    // Pass 2 breakout (124 cols) to keep a 6-col table as a Grid instead of degrading to Cards.
    let breakout_cap_md = "| LongIdentifierAlpha | LongIdentifierBetaZ | LongIdentifierGamma | LongIdentifierDelta | LongIdentifierEpsil | Narrative |\n| --- | --- | --- | --- | --- | --- |\n| Aa | Bb | Cc | Dd | Ee | A small team compares latency and retry behavior while tracking the cost of ev BreakoutTail |\n";
    let full_cfg = Config {
        alignment: Alignment::Full,
        ..Config::default()
    };
    let center_140 = headless(breakout_cap_md.into(), 140, &Config::default());
    let full_160 = headless(breakout_cap_md.into(), 160, &full_cfg);
    assert!(
        center_140.contains("BreakoutTail")
            && center_140.contains("──────")
            && !center_140.contains("󰓫 "),
        "{center_140}"
    );
    assert!(
        full_160.contains("BreakoutTail")
            && full_160.contains("──────")
            && !full_160.contains("󰓫 "),
        "wider 160-col Full pane must not degrade to Cards when 124-col breakout fits:\n{full_160}"
    );

    // Bug 5: Single-column unbreakable-token table is classified as Narrow, never `1 cols`.
    let token_only_md = format!("| Token |\n| --- |\n| {}Tail |\n", "Q".repeat(380));
    let token_out = headless(token_only_md, 100, &Config::default());
    assert!(token_out.contains("󰓫 Table"), "{token_out}");
    assert!(
        !token_out.contains("col"),
        "1-col token table must not show `cols` / DenseProse:\n{token_out}"
    );

    // Bug 6: `<details>` starting inline on bullet or numbered list lines parses as folded Details.
    let bullet_details = "- <details>\n  <summary>DetailsTitle</summary>\n\n  DetailsBodyToken\n\n  </details>\n\nAfterDetailsToken\n";
    let bd_out = headless(bullet_details.into(), 80, &Config::default());
    assert!(bd_out.contains("󰅂 DetailsTitle"), "{bd_out}");
    assert!(!bd_out.contains("<details>"), "{bd_out}");
    assert!(!bd_out.contains("</details>"), "{bd_out}");
    assert!(!bd_out.contains("DetailsBodyToken"), "{bd_out}");
    assert!(bd_out.contains("AfterDetailsToken"), "{bd_out}");

    let num_details = "10. <details>\n    <summary>NumTitle</summary>\n\n    NumBodyToken\n\n    </details>\n\nAfterNumToken\n";
    let nd_out = headless(num_details.into(), 80, &Config::default());
    assert!(nd_out.contains("󰅂 NumTitle"), "{nd_out}");
    assert!(!nd_out.contains("<details>"), "{nd_out}");
    assert!(!nd_out.contains("</details>"), "{nd_out}");
    assert!(!nd_out.contains("NumBodyToken"), "{nd_out}");
    assert!(nd_out.contains("AfterNumToken"), "{nd_out}");

    // Bug 7: Adjacent repeated footnote references keep a single `¹²` mark on `Footnote`.
    let repeat_fn = "Start[^12][^12] End[^12].\n\n[^12]: RepeatPreview\n";
    let fdoc = Document::parse(repeat_fn.into());
    assert_eq!(fdoc.footnotes.get("12").unwrap().mark, "¹²");
}

#[test]
fn mermaid_chaining_subgraphs_bidirectional_arrows_and_source_tightening() {
    let arch = r#"```mermaid
flowchart TB
    subgraph Ingress["1. 统一接入与确定性快路径 (Gateway / Trigger Plane)"]
        CH["IM 渠道 (飞书/Slack/CLI)"] & EV["事件源 (告警/CI/Git/Cron/Webhook)"]
        CH & EV --> GW["Gateway: 鉴权 / 去重 / 安静时段 / 确定性 gate() 过滤"]
    end

    subgraph Control["2. 持久化控制面 (Durable Control Plane)"]
        GW --> INBOX["Durable Inbox + Lane FIFO 队列 (按 session_key 串行)"]
        INBOX --> ROUTER["长驻无写权限 Router (Supervisor)\n批处理 / 全局定序 / 签发不可变 Mandate / 模型分级路由"]
        ROUTER --> FSM["Ticket 状态机 + Transactional Outbox + DLQ"]
        WD["外置独立 Watchdog\n活性 + 语义死循环 + 4 级预算熔断"] -.-> FSM
    end

    subgraph Exec["3. 隔离执行与安全数据面 (Execution & Security Plane)"]
        FSM --> SUB_RO["只读并发 Subagent (调研/指标/日志/复现)"]
        FSM --> WRK["单线程写 Worker (Firecracker / Worktree / BYOM Daemon)\n严禁访问 127.0.0.1 控制面"]
        WRK --> PROXY["Host / Sidecar 凭证代理 (CB4A)\n占位符替换 + Host/Path 白名单 + 响应脱敏"]
        WRK --> GATE["Tier 1 Auto-Reviewer / Tier 2 异步 HITL 审批卡片"]
    end

    subgraph State["4. 分层状态、记忆与可观测面 (State & Observability)"]
        MEM["Git-Markdown (SOUL/MEMORY/SKILL/Logs) + FTS5\n+ 空闲期 Sleep-Time 反思压缩"]
        AUDIT["三重审计账本 (Event Log + Git Diff + OCSF Egress) + OTel GenAI"]
        ROUTER <--> MEM
        SUB_RO <--> MEM
        PROXY --> AUDIT
        FSM --> AUDIT
    end
```"#;
    for width in [40, 80, 120, 140] {
        let out = headless(arch.into(), width, &Config::default());
        assert!(!out.contains("unsupported"), "width {width}:\n{out}");
        assert!(!out.contains("\\n"), "literal \\n at {width}:\n{out}");
        assert!(out.contains("1. 统一接入"), "missing subgraph 1 at {width}:\n{out}");
        assert!(out.contains("2. 持久化控制面"), "missing subgraph 2 at {width}:\n{out}");
        assert!(out.contains("3. 隔离执行"), "missing subgraph 3 at {width}:\n{out}");
        assert!(out.contains("4. 分层状态"), "missing subgraph 4 at {width}:\n{out}");
        assert!(
            out.lines().all(|l| text::width(l) <= width),
            "width {width} overflowed:\n{out}"
        );
    }
    let out140 = headless(arch.into(), 140, &Config::default());
    assert!(out140.contains("╭─ 1. 统一接入与确定性快路径"), "{out140}");
    assert!(out140.contains("▲"), "bidirectional <--> must render vertical ▲ head:\n{out140}");
    assert!(!out140.contains('‹'), "vertical <--> must not leak sideways ‹:\n{out140}");

    // Styling directives & inline :::class syntax parse cleanly without falling back to source.
    let styled = "flowchart LR\nclassDef hi fill:#f9f\nA[Start]:::hi & B[Alt] --> C[End]\nstyle A stroke:#333\nclass A hi\n";
    let rows = diagram::render(styled, 80).expect("styled flowchart with & must render");
    let text: String = rows.iter().flatten().map(|s| s.text.as_str()).collect();
    assert!(text.contains("Start") && text.contains("Alt") && text.contains("End"), "{text}");
}

#[test]
fn nerd_icons_are_default_and_fallbacks_work() {
    let default_cfg = Config::default();
    assert_eq!(default_cfg.icons, zmd::config::Icons::Nerd);
    let nerd_icons = zmd::icons::IconSet::nerd();
    for callout in zmd::document::CALLOUTS {
        assert_eq!(
            text::width(callout.icon(&nerd_icons)),
            1,
            "Nerd Font callout icon for {} must occupy 1 cell",
            callout.name
        );
    }
    let md = "> [!TIP] Use Nerd Font\n> Default icon mode.\n";
    let nerd_out = headless(md.into(), 80, &default_cfg);
    assert!(nerd_out.contains("󰌶 Use Nerd Font"), "{nerd_out}");

    let unicode_cfg = Config {
        icons: zmd::config::Icons::Unicode,
        ..Config::default()
    };
    let unicode_out = headless(md.into(), 80, &unicode_cfg);
    assert!(unicode_out.contains("★ Use Nerd Font"), "{unicode_out}");

    // All 4 curated HeadingMarkers presets render expected H3/H4 pairs.
    let h_md = "### Third\n\n#### Fourth\n";
    for (preset, h3, h4) in [
        (zmd::config::HeadingMarkers::Square, "■ Third", "□ Fourth"),
        (zmd::config::HeadingMarkers::Rounded, "󱓻 Third", "󱓼 Fourth"),
        (zmd::config::HeadingMarkers::Diamond, "󰜋 Third", "󰜌 Fourth"),
        (zmd::config::HeadingMarkers::Circle, "● Third", "○ Fourth"),
    ] {
        let out = headless(
            h_md.into(),
            80,
            &Config {
                heading_markers: preset,
                ..Config::default()
            },
        );
        assert!(out.contains(h3) && out.contains(h4), "{preset:?}:\n{out}");
    }
    // Rounded and Diamond fall back gracefully in Unicode mode.
    for (preset, h3, h4) in [
        (zmd::config::HeadingMarkers::Rounded, "■ Third", "□ Fourth"),
        (zmd::config::HeadingMarkers::Diamond, "◆ Third", "◇ Fourth"),
    ] {
        let out = headless(
            h_md.into(),
            80,
            &Config {
                icons: zmd::config::Icons::Unicode,
                heading_markers: preset,
                ..Config::default()
            },
        );
        assert!(out.contains(h3) && out.contains(h4), "{preset:?}:\n{out}");
    }
    // Unordered 4-level list bullets route through IconSet cleanly across Nerd / Unicode / Ascii.
    let bullets_md = "- a\n  - b\n    - c\n      - d\n";
    let nerd_bullets = headless(bullets_md.into(), 80, &default_cfg);
    assert!(
        nerd_bullets.contains(" a")
            && nerd_bullets.contains(" b")
            && nerd_bullets.contains("󰨐 c")
            && nerd_bullets.contains("󱓜 d"),
        "{nerd_bullets}"
    );
    let unicode_bullets = headless(bullets_md.into(), 80, &unicode_cfg);
    assert!(
        unicode_bullets.contains("● a")
            && unicode_bullets.contains("○ b")
            && unicode_bullets.contains("◆ c")
            && unicode_bullets.contains("◇ d"),
        "{unicode_bullets}"
    );

    let ascii_cfg = Config {
        icons: zmd::config::Icons::Ascii,
        ..Config::default()
    };
    let ascii_out = headless(md.into(), 80, &ascii_cfg);
    assert!(ascii_out.contains("+ Use Nerd Font"), "{ascii_out}");
}

#[test]
fn ascii_icons_produce_pure_ascii_structural_output() {
    use zmd::config::{Icons, RuleStyle};

    let md = "\
---
author: Ada
status: draft
---

# Title

Intro paragraph with ||secret spoiler||.

![diagram](https://example.org/a.png)

## Section Two

> Quoted thought line.

> [!TIP] Helpful Note
> Callout body text.

---

| Key | Count | Description |
| :--- | ---: | :---: |
| alpha | 42 | Short description text that wraps cleanly across lines when narrow |
| beta | 108 | Another multi-word cell value for separator coverage |

### Subheading

<table><tr><td>One</td><td>Two</td></tr><tr><td>Three</td></tr></table>
";

    for (border, sep, style, rule_style, org_indent) in [
        (
            TableBorder::Booktabs,
            Separators::Adaptive,
            TableStyle::Grid,
            RuleStyle::Tapered,
            false,
        ),
        (
            TableBorder::Minimal,
            Separators::Adaptive,
            TableStyle::Grid,
            RuleStyle::Diamond,
            true,
        ),
        (
            TableBorder::Box,
            Separators::Always,
            TableStyle::Grid,
            RuleStyle::Dot,
            false,
        ),
        (
            TableBorder::Booktabs,
            Separators::Adaptive,
            TableStyle::Cards,
            RuleStyle::Tapered,
            false,
        ),
    ] {
        let cfg = Config {
            icons: Icons::Ascii,
            frontmatter: Frontmatter::Open,
            table_border: border,
            table_row_sep: sep,
            table_style: style,
            rule_style,
            org_indent,
            ..Config::default()
        };
        let rendered = headless(md.into(), 60, &cfg);
        assert!(
            rendered.is_ascii(),
            "expected pure ASCII for ({border:?}, {sep:?}, {style:?}, {rule_style:?}, org={org_indent}), got non-ASCII chars: {:?}\n{rendered}",
            rendered.chars().filter(|c| !c.is_ascii()).collect::<Vec<_>>()
        );
        // Verify expected ASCII structural glyphs are present.
        assert!(rendered.contains("##############"), "expected ASCII spoiler shade:\n{rendered}");
        assert!(rendered.contains("| Quoted thought"), "expected ASCII quote rail:\n{rendered}");
        assert!(rendered.contains("| + Helpful Note"), "expected ASCII callout rail:\n{rendered}");
        assert!(rendered.contains("[IMG] diagram - https://example.org/a.png"), "expected ASCII em-dash:\n{rendered}");
        assert!(rendered.contains("One . Two"), "expected ASCII mid-dot in HTML fallback:\n{rendered}");
        if border == TableBorder::Box && style == TableStyle::Grid {
            assert!(rendered.contains('+'), "expected ASCII box corners:\n{rendered}");
            assert!(rendered.contains('='), "expected ASCII alignment accent:\n{rendered}");
        }
        if style == TableStyle::Cards {
            assert!(rendered.contains("==="), "expected ASCII card top accent:\n{rendered}");
            assert!(rendered.contains("# Key"), "expected ASCII card icon:\n{rendered}");
        }
    }

    // Verify folded section badge and fold separator stay strictly ASCII too.
    let cfg = Config {
        icons: Icons::Ascii,
        ..Config::default()
    };
    let doc = Document::parse_with_config(md.into(), &cfg);
    let mut folds = FoldState::default();
    for fold in &doc.folds {
        if matches!(fold.kind, FoldKind::Heading(2)) {
            folds.set(fold, true);
        }
    }
    let lines = layout(&doc, &folds, &cfg, 72);
    let folded_out: String = lines
        .iter()
        .map(|l| format!("{}\n", l.plain(0, 72)))
        .collect();
    assert!(
        folded_out.is_ascii(),
        "folded ASCII output contained non-ASCII: {:?}\n{folded_out}",
        folded_out
            .chars()
            .filter(|c| !c.is_ascii())
            .collect::<Vec<_>>()
    );
    assert!(
        folded_out.contains("  ...  "),
        "expected ASCII fold dots:\n{folded_out}"
    );
    assert!(
        folded_out.contains(" . 1 section"),
        "expected ASCII mid-dot in fold badge:\n{folded_out}"
    );
}

#[test]
fn codex_review_regressions_anchors_tasks_overrides_and_narrow_fallback() {
    use zmd::{config::Icons, icons::IconOverrides};

    // 1. Heading anchors containing images/embeds remain invariant across icon presets.
    let heading_md = "# ![Logo](logo.png)\n\n## ![[diagram.png]]\n\n### ![[notes]]\n";
    for style in [Icons::Nerd, Icons::Unicode, Icons::Ascii] {
        let cfg = Config {
            icons: style,
            ..Config::default()
        };
        let doc = Document::parse_with_config(heading_md.into(), &cfg);
        assert_eq!(
            doc.sections[0].slug, "img-logo--logopng",
            "image heading slug drifted for {style:?}"
        );
        assert_eq!(
            doc.sections[1].slug, "img-diagrampng",
            "image embed heading slug drifted for {style:?}"
        );
        assert_eq!(
            doc.sections[2].slug, "embed-notes",
            "note embed heading slug drifted for {style:?}"
        );
    }

    // 2. Custom task `[~]` keeps exact 4-cell indent on continuation paragraphs.
    let task_md = "- [~] First paragraph\n\n  Second paragraph\n";
    let rendered = headless(task_md.into(), 80, &Config::default());
    let first_line = rendered
        .lines()
        .find(|line| line.contains("First paragraph"))
        .unwrap();
    let second_line = rendered
        .lines()
        .find(|line| line.contains("Second paragraph"))
        .unwrap();
    assert_eq!(
        first_line.find("First paragraph"),
        second_line.find("Second paragraph"),
        "custom task continuation misaligned:\n{rendered}"
    );

    // 3. App::icons overrides flow into document layout (e.g. folded heading marker).
    let mut app = reader("# Section\n\nBody text.\n", 80, 20);
    app.icons.apply_overrides(&IconOverrides {
        fold_collapsed: Some(">".into()),
        ..IconOverrides::default()
    });
    key(&mut app, &["z", "a"]);
    let heading_line = app
        .lines
        .iter()
        .find(|line| line_text(line).contains("Section"))
        .unwrap();
    assert!(
        line_text(heading_line).contains("> Section"),
        "expected overridden fold marker in layout: {}",
        line_text(heading_line)
    );
}

#[test]
fn scheme_a_mermaid_canvas_2d_navigation_and_curswant() {
    let md = "\
# Diagram

```mermaid
---
title: Flow Title
---
flowchart TD
    A[AlphaWideServiceNode] --> B[X]
    B --> C[GammaWideServiceNode]
```

After prose.
";
    let mut app = reader(md, 100, 30);
    let header_row = app
        .lines
        .iter()
        .position(|l| line_text(l).contains("Mermaid"))
        .unwrap();
    let diagram_block = app.lines[header_row].block.unwrap();
    let canvas_rows: Vec<usize> = app
        .lines
        .iter()
        .enumerate()
        .filter(|&(i, l)| i > header_row && l.block == Some(diagram_block))
        .map(|(i, _)| i)
        .collect();
    assert!(canvas_rows.len() >= 5, "expected multi-row Mermaid canvas");

    // Pick a wide row (top box), a shorter row (arrow / narrow box), and another wide row.
    let wide_row = canvas_rows
        .iter()
        .copied()
        .find(|&r| line_text(&app.lines[r]).contains("AlphaWideServiceNode"))
        .unwrap();
    let second_wide_row = canvas_rows
        .iter()
        .copied()
        .find(|&r| line_text(&app.lines[r]).contains("GammaWideServiceNode"))
        .unwrap();
    let wide_w = app.lines[wide_row].content_width();
    assert!(wide_w >= 16, "expected wide box row, got width {wide_w}");

    // Move cursor to the first wide Mermaid canvas row.
    while app.cursor.row < wide_row {
        app.key("j");
    }
    assert_eq!(app.cursor.row, wide_row);
    assert_eq!(app.cursor.col, 0);
    assert_eq!(app.pan_offset(), 0);

    // `l` and `h` move freely cell-by-cell across the Mermaid canvas (no pan hijack).
    key(&mut app, &["l", "l", "l", "l", "l", "l", "l", "l"]);
    assert_eq!(app.cursor.col, 8);
    assert_eq!(app.pan_offset(), 0);
    key(&mut app, &["h", "h"]);
    assert_eq!(app.cursor.col, 6);
    assert_eq!(app.pan_offset(), 0);

    // `0` / `^` / `w` / `b` / `$` work on the Mermaid canvas.
    key(&mut app, &["0"]);
    assert_eq!(app.cursor.col, 0);
    key(&mut app, &["^"]);
    let first_nb = app.cursor.col;
    key(&mut app, &["w"]);
    let after_w = app.cursor.col;
    assert!(after_w > first_nb, "w should advance past {first_nb} on Mermaid canvas row");
    key(&mut app, &["b"]);
    assert_eq!(app.cursor.col, first_nb);
    key(&mut app, &["0"]);
    assert_eq!(app.cursor.col, 0);

    // Move to a column near the right half of the wide row to test curswant across shorter rows.
    let target_col = wide_w - 2;
    for _ in 0..target_col {
        app.key("l");
    }
    let sticky_col = app.cursor.col;
    assert!(sticky_col >= 10, "expected sticky col >= 10, got {sticky_col}");

    // Stepping down with `j` retains curswant: clamps on shorter rows, restores on wide rows.
    let mut saw_clamped = false;
    while app.cursor.row < second_wide_row {
        app.key("j");
        let line = app.active_line();
        if !line.content.is_empty() && line.content_width() <= sticky_col {
            assert!(
                app.cursor.col < sticky_col,
                "row {} width {} should clamp cursor below {sticky_col}, got {}",
                app.cursor.row,
                line.content_width(),
                app.cursor.col
            );
            saw_clamped = true;
        }
    }
    assert_eq!(app.cursor.row, second_wide_row);
    assert_eq!(
        app.cursor.col, sticky_col,
        "curswant must restore on wider row after clamping on shorter rows"
    );
    assert!(
        saw_clamped || canvas_rows.iter().all(|&r| app.lines[r].content_width() > sticky_col),
        "expected shorter intermediate rows in vertical flowchart"
    );

    // `$` sets sticky EOL (`curswant = usize::MAX`), so `k`/`j` stick to each row's last cell.
    app.key("$");
    let end_second = app.cursor.col;
    assert_eq!(end_second, app.lines[second_wide_row].content_width() - 1);
    app.key("k");
    let prev_line = app.active_line();
    if !prev_line.content.is_empty() {
        assert_eq!(app.cursor.col, prev_line.content_width() - 1);
    }

    // Empty rows inside centered figures align `cursor_x` with column 0 of canvas rows (not card border).
    let canvas_left = app.lines[wide_row].x
        + app.lines[wide_row]
            .prefix
            .iter()
            .map(|g| g.width())
            .sum::<usize>();
    assert!(
        canvas_left > app.lines[wide_row].x,
        "small diagram in 100-col pane should have target_left > 0"
    );
    let mut saw_empty = false;
    for &r in &canvas_rows {
        if app.lines[r].content.is_empty() {
            saw_empty = true;
            assert_eq!(
                app.lines[r].cursor_x,
                Some(canvas_left),
                "empty figure row {r} must align cursor_x with canvas left ({canvas_left}), not card border ({})",
                app.lines[r].x
            );
        }
    }
    assert!(saw_empty, "expected at least one empty row inside titled Mermaid figure");

    // Moving vertically across an empty figure row preserves curswant on the canvas below.
    let title_row = canvas_rows
        .iter()
        .copied()
        .find(|&r| line_text(&app.lines[r]).contains("Flow Title"))
        .unwrap();
    while app.cursor.row > title_row {
        app.key("k");
    }
    app.key("0");
    key(&mut app, &["l", "l", "l", "l", "l"]);
    assert_eq!(app.cursor.col, 5);
    // Step down over the empty separator row onto the top border of AlphaWideServiceNode.
    app.key("j");
    assert!(app.active_line().content.is_empty());
    assert_eq!(app.cursor.col, 0);
    app.key("j");
    assert!(!app.active_line().content.is_empty());
    assert_eq!(
        app.cursor.col, 5,
        "curswant must survive crossing an empty figure row"
    );
}

#[test]
fn scheme_a_wide_code_and_zoom_table_auto_pan_and_zh_zl() {
    // Part A: Wide unwrapped code block (including double-width CJK characters).
    let long_ascii = "0123456789abcdefghij0123456789ABCDEFGHIJ0123456789tail";
    let cjk_line = format!("{}中文测试尾", "a".repeat(26));
    let md = format!("# Wide\n\n```text\n{long_ascii}\n{cjk_line}\nshort\n```\n");
    let mut app = reader(&md, 34, 14);
    let code_row = app
        .lines
        .iter()
        .position(|l| line_text(l).contains("0123456789abcdefghij"))
        .unwrap();
    while app.cursor.row < code_row {
        app.key("j");
    }
    assert_eq!(app.cursor.row, code_row);
    assert_eq!(app.cursor.col, 0);
    assert_eq!(app.pan_offset(), 0);

    let line = app.active_line();
    let prefix_w: usize = line.prefix.iter().map(|g| g.width()).sum();
    let visible_w = line.width.saturating_sub(prefix_w);
    assert!(
        line.content_width() > visible_w,
        "code line must overflow viewport for auto-pan test"
    );

    // Move right up to the last visible cell: pan stays 0.
    for _ in 0..visible_w - 1 {
        app.key("l");
    }
    assert_eq!(app.cursor.col, visible_w - 1);
    assert_eq!(app.pan_offset(), 0);

    // One more `l` crosses the right edge -> viewport smoothly auto-pans by 1!
    app.key("l");
    assert_eq!(app.cursor.col, visible_w);
    assert_eq!(app.pan_offset(), 1);

    // Move further right by 5 cells -> pan tracks 1-for-1.
    for _ in 0..5 {
        app.key("l");
    }
    assert_eq!(app.cursor.col, visible_w + 5);
    assert_eq!(app.pan_offset(), 6);

    // `h` moves left inside the viewport first without panning, then pans left at left edge.
    app.key("h");
    assert_eq!(app.cursor.col, visible_w + 4);
    assert_eq!(app.pan_offset(), 6);
    while app.cursor.col > 6 {
        app.key("h");
    }
    assert_eq!(app.pan_offset(), 6);
    app.key("h");
    assert_eq!(app.cursor.col, 5);
    assert_eq!(app.pan_offset(), 5);

    // `$` jumps to EOL and auto-pans so the tail is visible; `0` resets cursor and pan to 0.
    app.key("$");
    assert_eq!(app.cursor.col, long_ascii.len() - 1);
    assert_eq!(app.pan_offset(), long_ascii.len() - visible_w);
    assert!(
        app.active_line()
            .plain(app.pan_offset(), 34)
            .contains("tail"),
        "tail must be visible after `$`"
    );

    // `y$` on col 0 keeps yank-operator pure (does NOT leave pan or curswant mutated).
    app.key("0");
    assert_eq!(app.cursor.col, 0);
    assert_eq!(app.pan_offset(), 0);
    assert_eq!(key(&mut app, &["y", "$"]), Action::Copy(long_ascii.into()));
    assert_eq!(app.cursor.col, 0);
    assert_eq!(app.pan_offset(), 0);

    // `zl` / `zh` pan explicitly while keeping cursor inside visible window `[pan, pan + visible_w)`.
    key(&mut app, &["z", "l"]);
    assert_eq!(app.pan_offset(), 4);
    assert_eq!(app.cursor.col, 4);
    key(&mut app, &["z", "l"]);
    assert_eq!(app.pan_offset(), 8);
    assert_eq!(app.cursor.col, 8);
    // Advance cursor near right edge of `[8, 8 + visible_w)`, then `zh` clamps cursor into new window.
    for _ in 0..visible_w - 1 {
        app.key("l");
    }
    assert_eq!(app.pan_offset(), 8);
    assert_eq!(app.cursor.col, 8 + visible_w - 1);
    key(&mut app, &["z", "h"]);
    assert_eq!(app.pan_offset(), 4);
    assert!(
        app.cursor.col >= 4 && app.cursor.col < 4 + visible_w,
        "cursor {} must remain inside [4, {}) after zh",
        app.cursor.col,
        4 + visible_w
    );

    // Double-width CJK char at right edge keeps full 2-cell glyph visible (`end_col <= pan + visible_w`).
    app.key("0");
    app.key("j");
    assert_eq!(app.cursor.row, code_row + 1);
    assert_eq!(app.pan_offset(), 0);
    // Step right until onto the first CJK char (`中` at col 26..28).
    while app.cursor.col < 26 {
        app.key("l");
    }
    assert_eq!(app.cursor.col, 26);
    let pan = app.pan_offset();
    assert!(
        26 >= pan && 28 <= pan + visible_w,
        "full 2-cell CJK glyph [26..28) must be visible in [{pan}..{})",
        pan + visible_w
    );

    // Part B: Wide table in `View::Zoom`.
    let table_md = "\
| ColAlpha | ColBravo | ColCharlie | ColDelta | ColEcho | ColFoxtrot |
| --- | --- | --- | --- | --- | --- |
| val_a_01 | val_b_02 | val_c_03 | val_d_04 | val_e_05 | val_f_tail |
";
    let mut tapp = reader(table_md, 42, 14);
    // Open Zoom on the table.
    tapp.key("Enter");
    let data_row = tapp
        .lines
        .iter()
        .position(|l| line_text(l).contains("val_a_01"))
        .unwrap();
    while tapp.cursor.row < data_row {
        tapp.key("j");
    }
    let zline = tapp.active_line();
    let zprefix: usize = zline.prefix.iter().map(|g| g.width()).sum();
    let zvis = zline.width.saturating_sub(zprefix);
    assert!(
        zline.content_width() > zvis,
        "zoomed wide table must overflow 42-col pane"
    );

    tapp.key("0");
    assert_eq!(tapp.pan_offset(), 0);
    // `l` moves cell-by-cell and auto-pans after crossing `zvis`.
    for _ in 0..zvis + 3 {
        tapp.key("l");
    }
    assert_eq!(tapp.cursor.col, zvis + 3);
    assert_eq!(tapp.pan_offset(), 4);

    // `$` jumps to end and auto-pans; `0` resets pan to 0.
    tapp.key("$");
    assert!(tapp.pan_offset() > 4);
    assert!(
        tapp.active_line()
            .plain(tapp.pan_offset(), 42)
            .contains("val_f_tail")
    );
    tapp.key("0");
    assert_eq!(tapp.cursor.col, 0);
    assert_eq!(tapp.pan_offset(), 0);

    // `zl` / `zh` pan explicitly by 1 in Zoom while keeping cursor inside visible window.
    key(&mut tapp, &["z", "l"]);
    assert_eq!(tapp.pan_offset(), 1);
    assert_eq!(tapp.cursor.col, 1);
    key(&mut tapp, &["z", "h"]);
    assert_eq!(tapp.pan_offset(), 0);
    assert!(tapp.cursor.col < zvis);
    tapp.key("Esc");
}

#[test]
fn scheme_a_visual_selection_on_mermaid_and_wide_code_with_auto_pan() {
    // Part A: Visual selection on a Mermaid diagram canvas (`v` + `l`/`j`/`h` + `y`).
    let mermaid_md = "\
```mermaid
flowchart TD
    TopBox[WideTopNode] --> BotBox[WideBotNode]
```
";
    let mut mapp = reader(mermaid_md, 90, 24);
    let top_row = mapp
        .lines
        .iter()
        .position(|l| line_text(l).contains("WideTopNode"))
        .unwrap();
    while mapp.cursor.row < top_row {
        mapp.key("j");
    }
    key(&mut mapp, &["v", "l", "l", "l", "l", "j", "h"]);
    assert_eq!(mapp.cursor.row, top_row + 1);
    assert_eq!(mapp.cursor.col, 3);
    let copied = mapp.key("y");
    let Action::Copy(text) = copied else {
        panic!("expected Copy from visual yank on Mermaid, got {copied:?}");
    };
    assert!(text.contains("flowchart TD") && text.contains("WideTopNode"), "{text}");

    // Part B: Visual selection on a wide unwrapped code block with automatic horizontal pan.
    let line1 = "alpha_0123456789_beta_0123456789_gamma_0123456789_end";
    let line2 = "second_0123456789_line_0123456789_delta_0123456789_end";
    let code_md = format!("```text\n{line1}\n{line2}\n```\n");
    let mut capp = reader(&code_md, 32, 12);
    let r1 = capp
        .lines
        .iter()
        .position(|l| line_text(l).contains("alpha_0123456789"))
        .unwrap();
    while capp.cursor.row < r1 {
        capp.key("j");
    }
    assert_eq!(capp.pan_offset(), 0);

    // Enter visual mode at col 0, move right 35 cells (past viewport edge -> auto-pans), then `h` back 5.
    capp.key("v");
    for _ in 0..35 {
        capp.key("l");
    }
    assert_eq!(capp.cursor.col, 35);
    assert!(
        capp.pan_offset() > 0,
        "visual `l` past right edge must auto-pan"
    );
    for _ in 0..5 {
        capp.key("h");
    }
    assert_eq!(capp.cursor.col, 30);
    let yanked = capp.key("y");
    assert_eq!(yanked, Action::Copy(line1[..=30].to_owned()));

    // Visual multi-line selection (`v` + `l` + `j` + `h` + `y`) preserves curswant across lines.
    capp.key("0");
    assert_eq!(capp.pan_offset(), 0);
    key(&mut capp, &["v", "l", "l", "l", "l", "l", "j", "h"]);
    assert_eq!(capp.cursor.row, r1 + 1);
    assert_eq!(capp.cursor.col, 4);
    let multi = capp.key("y");
    assert_eq!(multi, Action::Copy(format!("{line1}\n{}", &line2[..=4])));
}

#[test]
fn codex_round2_regressions_cursor_pan_footnotes_folds_and_media_overrides() {
    use zmd::{config::Icons, icons::IconOverrides};

    // 1. `zl` on a short line (`hi`) inside a wide code block keeps active glyph visible.
    let code = format!("~~~text\n{}\nhi\n~~~\n", "a".repeat(80));
    let mut app = reader(&code, 36, 14);
    let hi_row = app
        .lines
        .iter()
        .position(|line| line_text(line).trim() == "hi")
        .unwrap();
    while app.cursor.row < hi_row {
        app.key("j");
    }
    key(&mut app, &["z", "l"]);
    assert!(
        app.pan_offset() <= app.cursor.col && app.pan_offset() <= 1,
        "zl hid all glyphs on short row `hi`: pan={}, col={}",
        app.pan_offset(),
        app.cursor.col
    );

    // 2. Widening terminal by 1 col preserves a valid horizontal pan offset.
    let mut wide_app = reader(&code, 36, 14);
    let long_row = wide_app
        .lines
        .iter()
        .position(|line| line_text(line).contains("aaaaaaaaaa"))
        .unwrap();
    while wide_app.cursor.row < long_row {
        wide_app.key("j");
    }
    key(&mut wide_app, &["z", "l"]);
    assert_eq!(wide_app.pan_offset(), 4);
    wide_app.resize(37, 14);
    assert_eq!(
        wide_app.pan_offset(),
        4,
        "1-col resize must preserve valid pan offset"
    );

    // 3. Explicit `0` stays sticky on `j` across Booktabs rows with leading padding.
    let tbl = "| Col |\n| --- |\n| Val |\n";
    let mut tapp = reader(tbl, 60, 14);
    let sep_row = tapp
        .lines
        .iter()
        .position(|line| line_text(line).contains('─'))
        .unwrap();
    while tapp.cursor.row < sep_row {
        tapp.key("j");
    }
    tapp.key("0");
    assert_eq!(tapp.cursor.col, 0);
    tapp.key("j");
    assert_eq!(
        tapp.cursor.col, 0,
        "explicit col 0 must remain sticky on next table row"
    );

    // 4. Failed `n` (no search matches) must NOT clobber `curswant`.
    let three = "~~~text\n01234567890\nhi\n01234567890\n~~~\n";
    let mut napp = reader(three, 60, 14);
    let first_code = napp
        .lines
        .iter()
        .position(|line| line_text(line).contains("01234567890"))
        .unwrap();
    while napp.cursor.row < first_code {
        napp.key("j");
    }
    for _ in 0..8 {
        napp.key("l");
    }
    assert_eq!(napp.cursor.col, 8);
    napp.key("j");
    assert_eq!(napp.cursor.col, 1);
    napp.key("n");
    napp.key("j");
    assert_eq!(
        napp.cursor.col, 8,
        "failed search `n` must not overwrite curswant"
    );

    // 5. `--icons ascii` renders strictly 7-bit ASCII footnote marks in body and hover.
    let fn_md = "| Key | Val |\n| --- | --- |\n| Note[^n] | ok |\n\n[^n]: Footnote body\n";
    let ascii_cfg = Config {
        icons: Icons::Ascii,
        ..Config::default()
    };
    let ascii_out = headless(fn_md.into(), 60, &ascii_cfg);
    assert!(
        ascii_out.is_ascii(),
        "ASCII table with footnote emitted non-ASCII: {:?}\n{ascii_out}",
        ascii_out
            .chars()
            .filter(|c| !c.is_ascii())
            .collect::<Vec<_>>()
    );
    assert!(ascii_out.contains("Note[1]"), "{ascii_out}");
    let fn_doc = Document::parse_with_config(fn_md.into(), &ascii_cfg);
    assert_eq!(fn_doc.footnotes["n"].mark, "[1]");

    // 6. Persisted `Fold.key` for image headings is invariant across icon presets,
    //    and ordinary HTML links in headings are not mistaken for images.
    let img_and_link = "# ![Logo](logo.png)\n\nBody\n\n## <a href=\"logo.png\">[IMG] Logo - logo.png</a>\n";
    let nerd_doc = Document::parse_with_config(img_and_link.into(), &Config::default());
    let ascii_doc = Document::parse_with_config(img_and_link.into(), &ascii_cfg);
    assert_eq!(nerd_doc.folds[0].key, ascii_doc.folds[0].key);
    assert_eq!(nerd_doc.folds[0].key.title, "[IMG] Logo — logo.png");
    assert!(nerd_doc.folds[0].title.contains("󰋩"));
    assert!(ascii_doc.folds[0].title.contains("[IMG]"));
    assert_eq!(
        nerd_doc.sections[1].slug, ascii_doc.sections[1].slug,
        "HTML link in heading must keep identical slug across presets"
    );
    assert_eq!(ascii_doc.sections[1].slug, "img-logo---logopng");

    // 7. `IconOverrides.media_image` on `App::icons` updates rendered images on relayout.
    let mut mapp = reader("Look ![Chart](chart.png)\n", 80, 14);
    mapp.icons.apply_overrides(&IconOverrides {
        media_image: Some("PIC".into()),
        ..IconOverrides::default()
    });
    mapp.resize(79, 14);
    assert!(
        mapp.lines
            .iter()
            .any(|line| line_text(line).contains("PIC Chart")),
        "media_image override must update existing rendered image on relayout"
    );
}

#[test]
fn review_picker_reopens_the_selected_occurrence_after_reflow_and_markdown_edits() {
    let mut app = reader("first occurrence and second occurrence\n", 80, 24);
    key(&mut app, &["w", "w", "w", "w", "v", "e", "c", "A", "Ctrl-s"]);
    assert_eq!(app.reviews[0].anchor.byte_range, Some((28, 38)));
    let edited = "new first occurrence and second **occurrence**\n";
    assert!(app.reload(edited.to_owned()));
    assert_eq!(app.reviews[0].anchor.byte_range, Some((32, 42)));
    assert_eq!(app.reviews[0].anchor.source_start, 1);
    app.resize(30, 24);
    key(&mut app, &["g", "g", "g", "r", "Enter"]);
    assert!(app.reviews_expanded);
    assert!(app.cursor.row > 0);
    assert!(line_text(&app.lines[app.cursor.row]).contains("occurrence"));
    key(&mut app, &["g", "g", "0", "w", "w", "v", "e", "c", "B", "Ctrl-s"]);
    assert_eq!(app.reviews.len(), 2);
    key(&mut app, &["]", "c"]);
    assert!(app.cursor.row > 0);
    key(&mut app, &["[", "c"]);
    assert_eq!(app.cursor.row, 0);
}

#[test]
fn document_review_workflow_persists_relocates_exports_and_resolves() {
    use zmd::review::{CommentKind, CommentStatus};

    let temp = tempfile::tempdir().unwrap();
    let doc_path = temp.path().join("design.md");
    let state_dir = temp.path().join("state");
    let source = "# Architecture\n\nThe worker writes directly to the shared buffer.\n\n## API\n\nfn open(path: String)\n";
    fs::write(&doc_path, source).unwrap();

    let mut app = App::new(
        source.into(),
        Some(doc_path.clone()),
        None,
        Config::default(),
        Capabilities::default(),
        (80, 24),
        Positions::new(Some(state_dir.clone())),
    );

    // 1. Visual selection comment (`v` + `e` + `c`) with Alt-2 (Issue) & multi-line Emacs editing
    app.start_search("shared");
    key(
        &mut app,
        &[
            "v", "w", "e", "c", "Alt-2", "U", "s", "e", "Space", "c", "h", "a", "n", "Enter",
            "n", "o", "w", "Ctrl-s",
        ],
    );
    assert_eq!(app.reviews.len(), 1);
    assert_eq!(app.reviews[0].kind, CommentKind::Issue);
    assert_eq!(app.reviews[0].status, CommentStatus::Open);
    assert!(app.reviews[0].anchor.quote.contains("shared"));
    assert_eq!(app.reviews[0].body, "Use chan\nnow");

    // 2. Normal-mode `c` comment on another line
    app.start_search("open");
    key(
        &mut app,
        &["c", "Alt-3", "A", "s", "R", "e", "f", "Alt-Enter"],
    );
    assert_eq!(app.reviews.len(), 2);
    assert_eq!(app.reviews[1].kind, CommentKind::Suggestion);

    // 3. Reload from sharded state dir preserves both comments
    let mut reopened = App::new(
        source.into(),
        Some(doc_path.clone()),
        None,
        Config::default(),
        Capabilities::default(),
        (80, 24),
        Positions::new(Some(state_dir.clone())),
    );
    assert_eq!(reopened.reviews.len(), 2);

    // 4. AI rewrites line 3 and inserts lines above -> #1 becomes Outdated, #2 shifts and stays Open
    let updated = "# Preface\n\nIntro line.\n\n# Architecture\n\nThe worker uses a bounded channel.\n\n## API\n\nfn open(path: String)\n";
    assert!(reopened.reload(updated.into()));
    assert_eq!(reopened.reviews[0].status, CommentStatus::Outdated);
    assert_eq!(reopened.reviews[1].status, CommentStatus::Open);
    assert_eq!(reopened.reviews[1].anchor.source_start, 11);

    // 5. `gY` exports only Open comments as structured Markdown
    let Action::Copy(exported) = key(&mut reopened, &["g", "Y"]) else {
        panic!("expected gY to copy open review comments");
    };
    assert!(exported.contains("**[suggestion]**"));
    assert!(exported.contains("L11"));
    assert!(exported.contains("AsRef"));
    assert!(!exported.contains("Use chan"));

    // 6. `gr` picker: `X` batch-resolves outdated, `x` resolves open
    key(&mut reopened, &["g", "r", "X", "x", "Esc"]);
    assert!(reopened
        .reviews
        .iter()
        .all(|c| c.status == CommentStatus::Resolved));
}

#[test]
fn code_block_breaks_out_past_measure_and_preserves_short_and_nested_blocks() {
    let short_line = "let x = 42;";
    let wide_line = "let result = compute_long_pipeline_metric(alpha, beta, gamma, delta, epsilon, zeta, eta, theta, iota, kappa, lambda);";
    assert_eq!(wide_line.len(), 117);
    let ultra_wide = "x".repeat(210);
    let md = format!(
        "# Title\n\n## Section\n\nProse line.\n\n```rust\n{short_line}\n```\n\n```rust\n{wide_line}\n```\n\n```text\n{ultra_wide}\n```\n\n> ```rust\n> {wide_line}\n> ```\n"
    );

    // 1. Center alignment on a 160-col terminal (1 col scrollbar -> pane = 159, measure = 96, max_avail = 155).
    let app = reader(&md, 160, 40);
    let pane = 159;
    let doc_x = layout::document_x(&app.config, pane, false);
    assert_eq!(doc_x, 31);

    let short_row = app
        .lines
        .iter()
        .find(|l| line_text(l).contains(short_line))
        .unwrap();
    // Short code block stays flush with prose measure + H2 section indent (+2).
    assert_eq!(short_row.x, doc_x);
    assert_eq!(short_row.width, 96);
    assert_eq!(
        short_row.prefix.iter().map(|g| g.width()).sum::<usize>(),
        3, // 2 section indent + 1 inner pad
        "short code block should retain section indent"
    );

    let wide_row = app
        .lines
        .iter()
        .find(|l| line_text(l).contains("compute_long_pipeline_metric") && l.container_ends.is_empty())
        .unwrap();
    let expected_wide_w = wide_line.len() + 2; // 119 cols (1 left pad + 1 right breathing)
    assert_eq!(wide_row.width, expected_wide_w);
    assert_eq!(wide_row.x, (pane - expected_wide_w) / 2);
    assert_eq!(
        wide_row.prefix.iter().map(|g| g.width()).sum::<usize>(),
        1, // only 1 inner pad, section indent cleared for centered breakout
    );
    // Code header for the wide block shares the exact same breakout x & width.
    let wide_idx = app
        .lines
        .iter()
        .position(|l| std::ptr::eq(l, wide_row))
        .unwrap();
    let wide_header = &app.lines[wide_idx - 1];
    assert_eq!(wide_header.x, wide_row.x);
    assert_eq!(wide_header.width, wide_row.width);

    // Ultra-wide block caps at pane - margins * 2 = 155, centered at x = 2.
    let ultra_row = app
        .lines
        .iter()
        .find(|l| line_text(l).contains(&"x".repeat(40)))
        .unwrap();
    assert_eq!(ultra_row.x, 2);
    assert_eq!(ultra_row.width, pane - 4);

    // Nested wide code block inside blockquote MUST NOT break out.
    let quoted_wide = app
        .lines
        .iter()
        .find(|l| line_text(l).contains("compute_long_pipeline_metric") && !l.container_ends.is_empty())
        .unwrap();
    assert_eq!(quoted_wide.x, doc_x);
    assert_eq!(quoted_wide.width, 96);

    // 2. Left alignment expands rightward from section indent while it fits, then pulls to margins.
    let mut left_cfg = Config::default();
    left_cfg.alignment = zmd::config::Alignment::Left;
    let left_app = App::new(
        md.clone(),
        None,
        None,
        left_cfg,
        Capabilities::default(),
        (160, 40),
        Positions::default(),
    );
    let left_wide = left_app
        .lines
        .iter()
        .find(|l| line_text(l).contains("compute_long_pipeline_metric") && l.container_ends.is_empty())
        .unwrap();
    // Under H2 (`sec_pad = 2`), left edge stays aligned with section prose (`margins + 2 = 4`)
    // because `4 + 119 = 123 <= pane - 2 (157)`.
    assert_eq!(left_wide.x, 4);
    assert_eq!(left_wide.width, expected_wide_w);
    let left_ultra = left_app
        .lines
        .iter()
        .find(|l| line_text(l).contains(&"x".repeat(40)))
        .unwrap();
    assert_eq!(left_ultra.x, 2);
    assert_eq!(left_ultra.width, pane - 4);

    // 3. Headless mode renders the 117-col wide line on a single unwrapped row within --width 160.
    let plain = headless(md.clone(), 160, &Config::default());
    assert!(
        plain.lines().any(|l| l.contains(wide_line)),
        "wide code line should fit unwrapped in 160-col headless breakout"
    );
    assert!(
        plain.lines().all(|l| text::width(l) <= 160),
        "headless output must never exceed pane width"
    );

    // 4. Folded wide code block header stays at prose measure.
    let mut folded_app = reader(&md, 160, 40);
    folded_app.cursor.row = wide_idx;
    key(&mut folded_app, &["z", "a"]);
    let folded_hdr = folded_app
        .lines
        .iter()
        .find(|l| l.surface == Some(zmd::theme::Surface::Folded))
        .unwrap();
    assert_eq!(folded_hdr.x, doc_x);
    assert_eq!(folded_hdr.width, 96);

    // 5. org_indent keeps guide-aligned measure without breaking out.
    let mut org_cfg = Config::default();
    org_cfg.org_indent = true;
    let org_app = App::new(
        md,
        None,
        None,
        org_cfg,
        Capabilities::default(),
        (160, 40),
        Positions::default(),
    );
    let org_wide = org_app
        .lines
        .iter()
        .find(|l| line_text(l).contains("compute_long_pipeline_metric") && l.container_ends.is_empty())
        .unwrap();
    assert_eq!(org_wide.x, doc_x);
    assert_eq!(org_wide.width, 96);

    // 6. Direct SourceFile view also breaks out past measure for wide code lines.
    let src_doc = Document::from_source_file(
        format!("{wide_line}\n"),
        std::path::Path::new("src/demo.rs"),
        None,
    );
    let src_lines = layout(&src_doc, &FoldState::default(), &Config::default(), 160);
    let src_code = src_lines
        .iter()
        .find(|l| line_text(l).contains("compute_long_pipeline_metric"))
        .unwrap();
    // 117 chars + 3 line-number margin ("1  ") + 2 inner pad = 122 cols centered in 160.
    assert_eq!(src_code.width, wide_line.len() + 3 + 2);
    assert_eq!(src_code.x, (160 - src_code.width) / 2);
}

#[test]
fn comment_modal_close_restores_centered_layout() {
    let md = "# Review Title\n\nBody paragraph text for testing comment rail reflow restoration.\n";
    let mut app = reader(md, 130, 30);
    let prose_geom = |app: &App| {
        let line = app
            .lines
            .iter()
            .find(|l| line_text(l).contains("Body paragraph"))
            .unwrap();
        (line.x, line.width)
    };
    let initial = prose_geom(&app);
    assert!(
        initial.0 > 4,
        "expected centered document margin at width 130, got {initial:?}"
    );

    // Move onto body paragraph and open comment editor (`c`) — shifts prose left for wide rail.
    let body_row = app
        .lines
        .iter()
        .position(|l| line_text(l).contains("Body paragraph"))
        .unwrap();
    app.cursor.row = body_row;
    key(&mut app, &["c"]);
    let shifted = prose_geom(&app);
    assert!(
        shifted.0 < initial.0,
        "opening comment rail at width 130 should shift prose left: initial={initial:?}, shifted={shifted:?}"
    );

    // 1. Immediately pressing Esc with empty input must restore original centered layout.
    key(&mut app, &["Esc"]);
    assert_eq!(
        prose_geom(&app),
        initial,
        "cancelling empty comment with Esc must restore prose layout"
    );

    // 2. Typing text and confirming discard (Esc twice) must also restore layout.
    key(&mut app, &["c", "a", "b", "Esc", "Esc"]);
    assert_eq!(
        prose_geom(&app),
        initial,
        "discarding dirty comment must restore prose layout"
    );

    // 3. Saving a comment while `reviews_expanded == false` must also restore layout.
    key(&mut app, &["c", "h", "i", "Ctrl-s"]);
    assert_eq!(app.reviews.len(), 1);
    assert_eq!(
        prose_geom(&app),
        initial,
        "saving comment with collapsed rail must restore prose layout"
    );
}
