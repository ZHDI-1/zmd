use std::{collections::HashSet, path::Path};

use zmd::{
    app::headless,
    config::{CodeLinks, Config, TableStyle, Theme},
    document::{Block, Document, FoldKind, FoldState, Kind, Prefix, github_slug},
    layout::{self, CopyLine, Cursor, HighlightCache, LayoutOptions, Line, Selection},
    text::{self, Span, Target},
    theme::{self, Palette, Role, Surface},
};

fn build(
    doc: &Document,
    config: &Config,
    width: usize,
    revealed: Option<&HashSet<usize>>,
) -> Vec<Line> {
    layout::build(
        doc,
        &FoldState::default(),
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
            headless: true,
            revealed_spoilers: revealed,
        },
        &mut HighlightCache::default(),
    )
}

fn prose(blocks: &[Block]) -> impl Iterator<Item = &Span> {
    blocks
        .iter()
        .filter_map(|block| match &block.kind {
            Kind::Prose(spans) => Some(spans),
            _ => None,
        })
        .flatten()
}

fn plain(line: &Line) -> String {
    line.prefix
        .iter()
        .chain(&line.content)
        .map(|glyph| glyph.text.as_str())
        .collect()
}

#[test]
fn details_prepass_preserves_code_and_comments_and_parses_rich_summaries() {
    let mut source = r#" - ~~~html
   <details open>
   <summary>Example</summary>
   </details>
   ~~~

> - ```html
>   <details open>
>   <summary>Quoted example</summary>
>   </details>
>   ```

<!--
<details open>
<summary>Hidden comment</summary>
</details>
-->
Before <!-- <details open>secret</details> --> after.

<details title="show open files > now">
<summary>**Setup** `v2` &amp; &lt; &gt; &quot; &apos; &#39; &#65; &#x41; &nbsp; &mdash; &ndash; &hellip;
"#.to_owned();
    source.push_str(&"continuation\n".repeat(40));
    source.push_str("Done</summary>\n\nHidden body.\n</details>\n\n<details open=\"open\"><summary>Visible</summary>Open body.</details>\n");
    let doc = Document::parse(source.clone());
    let code: Vec<_> = doc
        .blocks
        .iter()
        .filter_map(|block| match &block.kind {
            Kind::Code { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(code.len(), 2);
    assert!(
        code.iter()
            .all(|text| text.contains("<details open>") && !text.contains("zmd:details"))
    );
    let disclosures: Vec<_> = doc
        .folds
        .iter()
        .filter(|fold| fold.kind == FoldKind::Details)
        .collect();
    assert_eq!(disclosures.len(), 2);
    assert!(disclosures[0].closed);
    assert!(!disclosures[1].closed);
    let Kind::Summary { title, .. } = &doc.blocks[disclosures[0].block].kind else {
        panic!()
    };
    assert!(
        title
            .iter()
            .any(|span| span.text == "Setup" && span.style.bold)
    );
    assert!(
        title
            .iter()
            .any(|span| span.text == "v2" && span.style.role == Role::Code)
    );
    assert!(text::plain(title).contains("& < > \" ' ' A A \u{a0} — – …"));
    assert!(text::plain(title).ends_with("Done"));
    let view = headless(source, 96, &Config::default());
    for hidden in ["Hidden body", "Hidden comment", "secret", "zmd:details"] {
        assert!(!view.contains(hidden), "{view}");
    }
    let crossed = headless(
        "Before <!-- comment start\n\n<details open><summary>LeakTitle</summary>LeakBody</details>\n\nend comment --> after\n".into(),
        80,
        &Config::default(),
    );
    assert!(crossed.contains("Before") && crossed.contains("after"));
    assert!(!crossed.contains("Leak") && !crossed.contains("comment"));
    assert!(view.contains("Open body"));
}

#[test]
fn frontmatter_requires_a_mapping_and_ignores_delimiters_in_toml_strings() {
    for source in [
        "---\n\nSetext\n---\n",
        "+++\nnot a table\n+++\n",
        "---\n[a, b]\n---\n",
    ] {
        let doc = Document::parse(source.into());
        assert!(
            doc.blocks
                .iter()
                .all(|b| !matches!(b.kind, Kind::Properties(_)))
        );
    }
    let source = r#"+++ 
basic = """
+++
"brackets"
"""
literal = '''
+++
'''
items = ["a, b", "c"]
+++ 

# After
"#;
    let doc = Document::parse(source.into());
    let Kind::Properties(props) = &doc.blocks[1].kind else {
        panic!("{:#?}", doc.blocks)
    };
    assert_eq!(props[0], ("basic".into(), "+++\n\"brackets\"\n".into(), 2));
    assert_eq!(props[1], ("literal".into(), "+++\n".into(), 6));
    assert_eq!(props[2], ("items".into(), "\"a, b\", c".into(), 9));
    assert_eq!(doc.github_slugs["after"], 12);
    let doc = Document::parse("--- \nitems: ['a, b', c]\n--- \n".into());
    let Kind::Properties(props) = &doc.blocks[1].kind else {
        panic!()
    };
    assert_eq!(props[0].1, "\"a, b\", c");
    let empty = Document::parse("---\n# metadata comment\n---\n\nBody\n".into());
    assert!(matches!(&empty.blocks[1].kind, Kind::Properties(values) if values.is_empty()));
}

#[test]
fn rich_footnotes_keep_structured_blocks_folds_and_targets() {
    let source = r#"Useful[^note].

[^note]: First **paragraph** with [reference](https://example.org "Spec").

    Second paragraph.

    - one
    - two

    ~~~rust
    let timeout_ms = 42;
    let limit = 10;
    ~~~

    | key | value |
    | --- | --- |
    | p99 | 42 |

    > quoted

    $$x^2$$
"#;
    let doc = Document::parse(source.into());
    let note = &doc.footnotes["note"];
    assert_eq!((note.source, note.mark.as_str()), (3, "¹"));
    assert!(note.text.contains("one\n two"));
    assert!(note.text.contains("key value\np99 42"));
    assert!(note.text.contains("let timeout_ms = 42;"));
    assert!(note.text.contains("Second paragraph."));
    assert!(note.blocks.iter().any(|b| matches!(b.kind, Kind::Table(_))));
    assert!(
        note.blocks
            .iter()
            .any(|b| matches!(b.kind, Kind::Code { .. }))
    );
    assert!(
        note.blocks
            .iter()
            .any(|b| matches!(b.kind, Kind::Math { .. }))
    );
    assert!(
        note.blocks
            .iter()
            .any(|b| matches!(b.prefixes.last(), Some(Prefix::Quote)))
    );
    assert!(note.folds.iter().any(|fold| fold.kind == FoldKind::Code));
    assert!(note.folds.iter().all(|fold| fold.block < note.blocks.len()));
    let spec = prose(&note.blocks)
        .find(|span| span.text == "reference")
        .unwrap();
    assert_eq!(
        spec.target,
        Some(Target::Link("https://example.org".into()))
    );
    assert_eq!(spec.title.as_deref(), Some("Spec"));
    assert_eq!(doc.blocks.len(), 1);
}

#[test]
fn description_lists_keep_hanging_indent_and_child_blocks() {
    let source =
        "Service\n: First definition\n\n  - Nested bullet\n\n  ~~~text\n  example\n  ~~~\n";
    let doc = Document::parse(source.into());
    assert_eq!(doc.blocks[0].source, 1);
    assert!(matches!(&doc.blocks[0].kind, Kind::Prose(spans) if spans[0].style.bold));
    assert!(matches!(
        doc.blocks[1].prefixes.last(),
        Some(Prefix::Description)
    ));
    assert!(doc.blocks.iter().any(|block| matches!(
        block.prefixes.as_slice(),
        [Prefix::Description, Prefix::Bullet { depth: 0, shown: true }]
    )));
    assert!(
        doc.blocks
            .iter()
            .any(|block| matches!(block.kind, Kind::Code { .. })
                && matches!(block.prefixes.last(), Some(Prefix::Description)))
    );
    let lines = build(&doc, &Config::default(), 60, None);
    let definition = lines
        .iter()
        .find(|line| plain(line).contains("First definition"))
        .unwrap();
    assert_eq!(plain(definition), "  First definition");
}

#[test]
fn semantic_inline_html_preserves_attributes_and_exact_tags() {
    let source = r#"Prefix <a href="/one?a=1&amp;b=2" title="Link &quot;tip&quot;">link <strong>boldlink</strong></a> <a id="inline"></a><img src="x.png" alt="A &amp; B" title="Image tip"> <kbd>Ctrl</kbd> <mark>hot</mark> H<sub>2</sub> x<sup>2</sup> <del>old</del> <ins>new</ins> <abbr title="Remote Procedure Call">RPC</abbr> <u>under</u> <b>bold</b> <i>italic</i> <code>x*y*</code> a<brunch>b<br/>c<BR>d<br >e<!-- secret -->f.

[Markdown](https://example.org "Link title") ![plot](plot.png "Plot title")
"#;
    let doc = Document::parse(source.into());
    let span = |value: &str| {
        prose(&doc.blocks)
            .find(|span| span.text == value)
            .unwrap_or_else(|| panic!("missing {value}: {:#?}", doc.blocks))
    };
    assert_eq!(doc.anchors["inline"], 1);
    assert_eq!(
        span("boldlink").target,
        Some(Target::Link("/one?a=1&b=2".into()))
    );
    assert_eq!(span("boldlink").title.as_deref(), Some("Link \"tip\""));
    assert!(span("boldlink").style.bold);
    assert_eq!(
        span("󰋩 A & B — x.png").title.as_deref(),
        Some("Image tip")
    );
    assert_eq!(span("Ctrl").style.role, Role::Code);
    assert!(span("hot").style.highlight);
    assert!(span("old").style.strike);
    assert!(span("new").style.underline);
    assert!(span("under").style.underline);
    assert!(span("bold").style.bold);
    assert!(span("italic").style.italic);
    assert_eq!(span("RPC").title.as_deref(), Some("Remote Procedure Call"));
    assert!(
        prose(&doc.blocks)
            .filter(|span| span.target == Some(Target::Link("https://example.org".into())))
            .all(|span| span.title.as_deref() == Some("Link title"))
    );
    assert_eq!(
        span("󰋩 plot — plot.png").title.as_deref(),
        Some("Plot title")
    );
    let shown: String = prose(&doc.blocks).map(|span| span.text.as_str()).collect();
    assert!(
        shown.contains("H₂ x²") && shown.contains("x*y* ab\nc\nd\nef."),
        "{shown:?}"
    );
    assert!(!shown.contains("secret"));
}

#[test]
fn block_html_renders_tables_figures_rules_and_anchors() {
    let source = r#"<a id="Alpha"></a>
<a name="Beta"></a>

<div id="wrapper">
<h2 id="section">Read &amp; <em>write</em></h2>
<p id="paragraph">Paragraph <a href="/path">target</a>.</p>
<blockquote id="quote">Quoted text.</blockquote>
</div>

<hr />

<table>
<thead><tr><th>Key</th><th>Value</th></tr></thead>
<tbody><tr><td><b>bold</b></td><td><a href="/value"><code>42</code></a></td></tr></tbody>
</table>

<figure>
  <img src="plot.svg" alt="Plot">
  <figcaption>An <strong>important</strong> caption.</figcaption>
</figure>

<table><tr><td colspan="2">Wide cell</td></tr><tr><td>One</td><td>Two</td></tr></table>
"#;
    let doc = Document::parse(source.into());
    for (id, line) in [
        ("Alpha", 1),
        ("Beta", 2),
        ("wrapper", 4),
        ("section", 5),
        ("paragraph", 6),
        ("quote", 7),
    ] {
        assert_eq!(doc.anchors[id], line);
    }
    assert_eq!(doc.github_slugs["read--write"], 5);
    assert_eq!(doc.blocks[0].source, 5);
    assert!(matches!(doc.blocks[0].kind, Kind::Heading { level: 2, .. }));
    assert!(
        doc.blocks
            .iter()
            .any(|block| matches!(block.kind, Kind::Rule))
    );
    assert!(
        doc.blocks
            .iter()
            .any(|block| matches!(block.prefixes.last(), Some(Prefix::Quote)))
    );
    let tables: Vec<_> = doc
        .blocks
        .iter()
        .filter_map(|block| match &block.kind {
            Kind::Table(table) => Some(table),
            _ => None,
        })
        .collect();
    assert_eq!(tables.len(), 1);
    let table = tables[0];
    assert_eq!(table.sources, [13, 14]);
    assert!(table.rows[1][0][0].style.bold);
    assert_eq!(
        table.rows[1][1][0].target,
        Some(Target::Link("/value".into()))
    );
    assert_eq!(table.rows[1][1][0].style.role, Role::Code);
    assert!(prose(&doc.blocks).any(|span| span.text.contains("caption")
        && span.style.role == Role::Muted
        && span.style.italic));
    assert!(prose(&doc.blocks).any(|span| span.text == "󰋩 Plot — plot.svg"));
    let grid = build(
        &doc,
        &Config {
            table_style: TableStyle::Grid,
            ..Config::default()
        },
        75,
        None,
    );
    assert!(grid.iter().any(|line| {
        plain(line).contains("──")
            && line
                .block
                .is_some_and(|id| matches!(doc.blocks[id].kind, Kind::Table(_)))
    }));
    let cards = build(
        &doc,
        &Config {
            table_style: TableStyle::Cards,
            ..Config::default()
        },
        45,
        None,
    );
    assert!(
        cards
            .iter()
            .any(|line| line.table_cards && plain(line).contains("42"))
    );
    let shown = grid.iter().map(plain).collect::<Vec<_>>().join("\n");
    assert!(shown.contains("One · Two") && shown.contains("Wide cell"));
    assert!(!shown.contains("<table"));
}

#[test]
fn tasks_and_opt_in_dialects_preserve_the_default_contract() {
    let source = "- [ ] open\n- [x] done\n- [X] done\n- [-] cancel\n- [/] active\n- [?] question\n- [!] important\n- [>] deferred\n- [o] other\n";
    let doc = Document::parse(source.into());
    let states: Vec<_> = doc
        .blocks
        .iter()
        .map(|block| match &block.prefixes[0] {
            Prefix::Task { state, shown: true } => *state,
            other => panic!("{other:?}"),
        })
        .collect();
    use zmd::icons::{IconSet, TaskState};
    assert_eq!(
        states,
        [
            TaskState::Todo,
            TaskState::Done,
            TaskState::Done,
            TaskState::Cancelled,
            TaskState::InProgress,
            TaskState::Question,
            TaskState::Important,
            TaskState::Deferred,
            TaskState::Custom('o'),
        ]
    );
    let nerd_marks: Vec<_> = states
        .iter()
        .map(|&s| IconSet::nerd().task_prefix(s))
        .collect();
    assert_eq!(
        nerd_marks,
        ["󰄱 ", "󰱒 ", "󰱒 ", "󰅘 ", "󰪡 ", "󰘥 ", "󰓎 ", " ", "[o] "]
    );
    let unicode_marks: Vec<_> = states
        .iter()
        .map(|&s| IconSet::unicode().task_prefix(s))
        .collect();
    assert_eq!(
        unicode_marks,
        ["☐ ", "☑ ", "☑ ", "⊟ ", "◒ ", "⍰ ", "◈ ", "▸ ", "[o] "]
    );

    let config = Config::default();
    assert_eq!(config.code_links, CodeLinks::Reader);
    assert!(config.editor.is_none());
    let source = "H~2~ x^2^ __strong__ \"quote\" -- ... [[Page|Alias]]\n\n>greentext\n";
    let default = Document::parse(source.into());
    let off: String = prose(&default.blocks).map(|s| s.text.as_str()).collect();
    assert!(off.contains("H2 x^2^ strong \"quote\" -- ... Alias"));
    assert!(prose(&default.blocks).any(|span| span.text == "2" && span.style.strike));
    assert!(prose(&default.blocks).any(|span| span.text == "strong" && span.style.bold));
    assert!(prose(&default.blocks).any(|span| span.target == Some(Target::Wiki("Page".into()))));
    assert!(matches!(
        default.blocks[1].prefixes.last(),
        Some(Prefix::Quote)
    ));
    let config = Config {
        subscript: true,
        superscript: true,
        underline: true,
        smart_punctuation: true,
        wikilinks_title_before_pipe: true,
        greentext: true,
        ..config
    };
    let opt_in = Document::parse_with_config(source.into(), &config);
    let on: String = prose(&opt_in.blocks).map(|s| s.text.as_str()).collect();
    assert!(on.contains("H₂ x² strong “quote” – … Page"), "{on:?}");
    assert!(
        prose(&opt_in.blocks)
            .any(|span| span.text == "strong" && span.style.underline && !span.style.bold)
    );
    assert!(prose(&opt_in.blocks).any(|span| span.target == Some(Target::Wiki("Alias".into()))));
    assert!(opt_in.blocks[1].prefixes.is_empty() && on.contains(">greentext"));
    assert!(headless(source.into(), 80, &config).contains("H₂ x²"));
}

#[test]
fn callouts_and_balanced_divs_keep_rich_titles_and_display_math() {
    let source = r#"> [!tip]+ **Recovery** `v2`
> $$
> \frac{1}{2}
> $$

:::note [**Checklist** `v3`]
Use the checklist.

::: {.warning title="Disk &amp; **cache**"}
Keep space free.
:::
:::

:::details [**Only on demand**]
Hidden.
:::

:::danger
This div is unclosed.
"#;
    let doc = Document::parse(source.into());
    let titles: Vec<_> = doc
        .blocks
        .iter()
        .filter_map(|block| match &block.kind {
            Kind::Summary { title, callout } => Some((text::plain(title), title, *callout)),
            _ => None,
        })
        .collect();
    assert_eq!(
        titles
            .iter()
            .map(|(title, _, _)| title.as_str())
            .collect::<Vec<_>>(),
        [
            "Recovery v2",
            "Checklist v3",
            "Disk & cache",
            "Only on demand"
        ]
    );
    for (_, spans, _) in &titles[..2] {
        assert!(spans.iter().any(|span| span.style.bold));
        assert!(spans.iter().any(|span| span.style.role == Role::Code));
    }
    assert_eq!(titles[2].2.unwrap().name, "Warning");
    let equation = &doc.blocks[1];
    assert_eq!(equation.source, 2);
    assert!(matches!(&equation.kind, Kind::Math { text, first_line: 3 } if text == r"\frac{1}{2}"));
    assert!(matches!(equation.prefixes.last(), Some(Prefix::Callout(_))));
    assert!(
        doc.folds
            .iter()
            .any(|fold| fold.kind == FoldKind::Details && fold.closed)
    );
    assert!(headless(source.into(), 80, &Config::default()).contains(":::danger"));
}

#[test]
fn inline_extensions_mask_display_and_preserve_copy_and_math_delimiters() {
    let source = r#"==mark== ||秘密 **secret**|| ||two|| :rocket: ![[Embed.md]] ![[plot.PNG|diagram]].

\(x^2\) $\unsupported$ $`\unsupported`$ \(\unsupported\) `\(code\) ==raw== ![[raw]]` \\(literal\\).

\[
\frac{1}{2}\tag{1}\label{eq:x}
\]

    \(indented\)

~~~txt
\[fenced\]
~~~
"#;
    let doc = Document::parse(source.into());
    assert_eq!(doc.anchors["eq:x"], 5);
    let spans: Vec<_> = prose(&doc.blocks).collect();
    assert!(
        spans
            .iter()
            .any(|span| span.text == "mark" && span.style.highlight)
    );
    assert!(spans.iter().any(|span| span.text.contains('🚀')));
    assert!(spans.iter().any(|span| span.text == "󰈙 Embed.md"
        && span.target == Some(Target::Embed("Embed.md".into()))));
    assert!(spans.iter().any(|span| span.text == "󰋩 diagram"
        && span.target == Some(Target::Embed("plot.PNG".into()))));
    assert!(
        spans
            .iter()
            .any(|span| span.text == "x²" && span.style.role == Role::Code)
    );
    for literal in [
        r"$\unsupported$",
        r"$`\unsupported`$",
        r"\(\unsupported\)",
        r"\(code\) ==raw== ![[raw]]",
    ] {
        assert!(
            spans.iter().any(|span| span.text == literal),
            "missing {literal}: {spans:?}"
        );
    }
    let ids: HashSet<_> = spans.iter().filter_map(|span| span.spoiler).collect();
    assert_eq!(ids.len(), 2);
    let config = Config::default();
    let masked = build(&doc, &config, 90, None);
    let visible = build(&doc, &config, 90, Some(&ids));
    assert!(plain(&masked[0]).contains("░░░░") && !plain(&masked[0]).contains("secret"));
    assert!(plain(&visible[0]).contains("秘密 secret") && plain(&visible[0]).contains("two"));
    assert_eq!(
        text::width(&plain(&masked[0])),
        text::width(&plain(&visible[0]))
    );
    assert!(matches!(&masked[0].copy, CopyLine::Text { text, .. } if text.contains("秘密 secret")));
    assert!(
        masked
            .iter()
            .any(|line| plain(line).contains("(1)") && plain(line).contains('─'))
    );
    assert!(
        doc.blocks
            .iter()
            .any(|block| matches!(&block.kind, Kind::Code { text, .. } if text == r"\(indented\)"))
    );
}

#[test]
fn anchor_index_strips_custom_and_block_ids_and_deduplicates_github_slugs() {
    let source = "# Read **path** {#read-path-v2}\n\n## Version² / 中文!\n## Version² / 中文!\n## Version² / 中文!\n\nRetry here ^retry\n\n- List block ^item\n\n> Quote block ^quote\n";
    let doc = Document::parse(source.into());
    assert_eq!(doc.anchors["read-path-v2"], 1);
    assert_eq!(doc.anchors["^retry"], 7);
    assert_eq!(doc.anchors["^item"], 9);
    assert_eq!(doc.anchors["^quote"], 11);
    assert_eq!(github_slug("Version²"), "version");
    assert_eq!(github_slug("Version² / 中文!"), "version--中文");
    assert_eq!(
        github_slug("Café__e\u{301} — emoji 🚀"),
        "café__e\u{301}--emoji-"
    );
    assert_eq!(doc.github_slugs["version--中文"], 3);
    assert_eq!(doc.github_slugs["version--中文-1"], 4);
    assert_eq!(doc.github_slugs["version--中文-2"], 5);
    assert_eq!(doc.folds[doc.sections[0].fold].key.title, "Read path");
    let view = headless(source.into(), 80, &Config::default());
    assert!(
        !view.contains("read-path-v2")
            && !view.contains("^retry")
            && !view.contains("^item")
            && !view.contains("^quote")
    );
}

#[test]
fn code_fence_metadata_highlights_wraps_and_infers_only_unlabeled_code() {
    let long = "0123456789abcdef".repeat(12);
    let source = format!(
        "~~~rust title=\"src/main.rs\" hl_lines={{1,3-5}}\n{long}\n2\n3\n4\n5\n~~~\n\n~~~rust:src/lib.rs hl=1,3-5\nlet y = 1;\n~~~\n\n~~~rust {{1, 3-5}}\nlet z = 1;\n~~~\n\n~~~{{.rust #main title='a b.rs'}}\nlet a = 1;\n~~~\n\n~~~\n#!/usr/bin/env python3\nprint(1)\n~~~\n\n~~~text\n#!/usr/bin/env python3\n~~~\n"
    );
    let doc = Document::parse(source.clone());
    assert_eq!(doc.anchors["main"], 17);
    let spec = |index| match &doc.blocks[index] {
        Block {
            kind:
                Kind::Code {
                    language,
                    file,
                    hl_lines,
                    ..
                },
            ..
        } => (language.as_str(), file.as_str(), hl_lines.as_slice()),
        other => panic!("{other:?}"),
    };
    assert_eq!(spec(0), ("rust", "src/main.rs", &[1..=1, 3..=5][..]));
    assert_eq!(spec(1), ("rust", "src/lib.rs", &[1..=1, 3..=5][..]));
    assert_eq!(spec(2), ("rust", "", &[1..=1, 3..=5][..]));
    assert_eq!(spec(3), ("rust", "a b.rs", &[][..]));
    assert_eq!(spec(4).0, "");
    assert_eq!(spec(5).0, "text");
    let config = Config::default();
    let lines = build(&doc, &config, 42, None);
    let wraps: Vec<_> = lines
        .iter()
        .filter(|line| line.block == Some(0) && line.source == 2)
        .collect();
    assert!(
        wraps.len() > 1
            && wraps
                .iter()
                .all(|line| line.surface == Some(Surface::LineHighlight))
    );
    assert_eq!(
        wraps
            .iter()
            .flat_map(|line| &line.content)
            .map(|g| g.text.as_str())
            .collect::<String>(),
        long
    );
    let output = headless(source, 42, &config);
    assert!(output.contains("󰘍 ") && output.contains("python") && output.contains("text"));
    let narrow = headless("~~~\nabcdefgh\n~~~\n".into(), 2, &config);
    assert_eq!(narrow.lines().skip(1).collect::<String>(), "abcdefgh");
    let folded = doc.blocks[4].fold.unwrap();
    let mut folds = FoldState::default();
    folds.set(&doc.folds[folded], true);
    let lines = layout::build(
        &doc,
        &folds,
        LayoutOptions {
            breakout_right: None,
            config: &config,
            icons: None,
            width: 80,
            osc66: false,
            syntax: theme::SyntaxTheme::GruvboxLight,
            source_blocks: &HashSet::new(),
            zoom: None,
            raw: None,
            headless: true,
            revealed_spoilers: None,
        },
        &mut HighlightCache::default(),
    );
    assert!(
        lines
            .iter()
            .any(|line| line.block == Some(4) && plain(line).contains("󰅂 󰅴 python"))
    );
}

#[test]
fn diff_aliases_and_ansi_copy_follow_visible_code() {
    let source = "~~~DIFF\ndiff --git a/file b/file\n--- a/file\n+++ b/file\n@@ -1 +1 @@\n--- i;\n+++ i;\ndiff --git a/next b/next\n--- a/next\n+++ b/next\n~~~\n\n~~~patch\n@@ -1 +1 @@\n--- i;\n+++ i;\n~~~\n\n~~~ANSI\n\x1b[31mred\x1b[0m\t尾\n~~~\n";
    let doc = Document::parse(source.into());
    let lines = build(&doc, &Config::default(), 80, None);
    for (source, expected) in [
        (3, Surface::Code),
        (4, Surface::Code),
        (6, Surface::Delete),
        (7, Surface::Insert),
        (9, Surface::Code),
        (10, Surface::Code),
        (15, Surface::Delete),
        (16, Surface::Insert),
    ] {
        assert!(
            lines
                .iter()
                .any(|line| line.source == source && line.surface == Some(expected)),
            "source {source}"
        );
    }
    let (row, ansi) = lines
        .iter()
        .enumerate()
        .find(|(_, line)| line.source == 20)
        .unwrap();
    assert!(
        matches!(&ansi.copy, CopyLine::Text { text, bytes, .. } if &text[bytes.clone()] == "red\t尾")
    );
    assert_eq!(
        layout::semantic_copy(
            &doc,
            &lines,
            Selection {
                anchor: Cursor { row, col: 1 },
                end: Cursor { row, col: 5 },
                linewise: false,
            },
            false
        ),
        "ed\t尾"
    );
    assert!(doc.blocks[2].kind.snippet().unwrap().contains('\x1b'));
}

#[test]
fn source_file_uses_real_line_numbers_highlights_and_original_source_positions() {
    let source = "fn main() {\r\n    let value = 42;\r\n    println!(\"{value}\");\r\n}\r\n";
    let doc = Document::from_source_file(source.into(), Path::new("src/main.rs"), Some(2..=3));
    assert!(doc.is_source && doc.folds.is_empty());
    assert_eq!(doc.blocks.len(), 1);
    assert_eq!(doc.line_count(), 4);
    assert_eq!(doc.source_range(2, 2), "    let value = 42;\r\n");
    assert_eq!(doc.resolve(&doc.anchor(3, None)), 3);
    assert!(
        matches!(&doc.blocks[0].kind, Kind::SourceFile { language, file, hl_lines, .. }
        if language == "rust" && file == "main.rs" && hl_lines == &[2..=3])
    );
    let lines = build(&doc, &Config::default(), 75, None);
    assert!(plain(&lines[0]).contains("main.rs") && plain(&lines[0]).contains("4 lines"));
    for (index, line) in lines.iter().skip(1).enumerate() {
        let source = index + 1;
        assert_eq!(line.source, source);
        assert!(plain(line).trim_start().starts_with(&format!("{source}  ")));
        assert_eq!(
            line.surface,
            Some(if (2..=3).contains(&source) {
                Surface::LineHighlight
            } else {
                Surface::Code
            })
        );
    }
    assert!(
        lines[2]
            .content
            .iter()
            .any(|g| matches!(g.style.role, Role::Syntax(_)))
    );
    let script = Document::from_source_file(
        "#!/usr/bin/env python3\nprint(1)\n".into(),
        Path::new("script.unknown"),
        None,
    );
    assert!(
        matches!(&script.blocks[0].kind, Kind::SourceFile { language, .. } if language == "python")
    );
}

#[test]
fn new_surfaces_and_math_fallback_remain_readable() {
    for mode in theme::THEMES {
        for light in [true, false] {
            let palette = Palette::new(mode, light);
            for surface in [Surface::Highlight, Surface::Spoiler, Surface::LineHighlight] {
                for role in [
                    Role::Text,
                    Role::Muted,
                    Role::Code,
                    Role::Link,
                    Role::Syntax([127, 128, 128]),
                ] {
                    for focused in [true, false] {
                        assert!(
                            theme::contrast(
                                palette.foreground(role, Some(surface), focused),
                                palette.surface(surface)
                            )
                            .unwrap()
                                >= 4.5,
                            "{mode:?} {light} {role:?} {surface:?}"
                        );
                    }
                }
            }
        }
    }
    assert_eq!(
        Palette::new(Theme::Terminal, false).bg,
        crossterm::style::Color::Reset
    );
    let source = "$$\\foo{1}\\label{eq:fallback}$$\n";
    let doc = Document::parse(source.into());
    assert_eq!(doc.anchors["eq:fallback"], 1);
    let output = headless(source.into(), 85, &Config::default());
    assert!(
        output.contains(r"unsupported command \foo · s retry"),
        "{output}"
    );

    let source = "$$abcdefghijk\\tag{long}$$\n";
    let output = headless(source.into(), 18, &Config::default());
    let equation = output
        .lines()
        .position(|line| line.contains("abcdefghijk"))
        .unwrap();
    let tag = output
        .lines()
        .position(|line| line.contains("(long)"))
        .unwrap();
    assert_eq!(tag, equation + 1);
}
