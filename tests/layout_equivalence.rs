//! Regression contracts shared by the streaming, collected and cached layouts.
use std::collections::HashSet;
use zmd::{
    app::{App, render_headless},
    config::{Config, ListSpacing},
    document::{Document, FoldState},
    layout::{self, Cursor, HighlightCache, LayoutOptions, Selection},
    navigation::Positions,
    terminal::Capabilities,
    theme::SyntaxTheme,
};

const MIXED: &str = include_str!("fixtures/layout.md");

#[test]
fn mixed_document_streaming_preserves_collected_rows() {
    for list_spacing in [
        ListSpacing::Structural,
        ListSpacing::Source,
        ListSpacing::Wrapped,
    ] {
        let config = Config {
            list_spacing,
            ..Config::default()
        };
        let doc = Document::parse_with_config(MIXED.into(), &config);
        for width in [32, 35, 36, 51, 52, 67, 68, 83, 84, 140] {
            let rows = layout::build(
                &doc,
                &FoldState::default(),
                LayoutOptions {
                    config: &config,
                    icons: None,
                    width,
                    breakout_right: None,
                    osc66: false,
                    syntax: SyntaxTheme::GruvboxLight,
                    source_blocks: &HashSet::new(),
                    zoom: None,
                    raw: None,
                    headless: true,
                    revealed_spoilers: None,
                },
                &mut HighlightCache::default(),
            );
            let text: String = rows
                .iter()
                .map(|row| format!("{}\n", row.plain(0, width).trim_end()))
                .collect();
            assert_eq!(
                render_headless(&doc, width, &config),
                text,
                "{list_spacing:?}, width {width}"
            );
            assert!(!text.contains('\x1b'));
        }
    }
}

fn reader() -> App {
    App::new(
        MIXED.into(),
        None,
        None,
        Config::default(),
        Capabilities::default(),
        (96, 14),
        Positions::new(None),
    )
}

fn verify(reference: &App, candidate: &App) {
    assert_eq!(reference.cursor, candidate.cursor);
    assert_eq!(reference.top, candidate.top);
    assert_eq!(reference.pan_offset(), candidate.pan_offset());
    assert_eq!(reference.source_line(), candidate.source_line());
    assert_eq!(reference.lines.len(), candidate.lines.len());
    for (a, b) in reference.lines.iter().zip(&candidate.lines) {
        assert_eq!(
            (a.block, a.source, a.fold, a.x, a.width, a.cursor_x),
            (b.block, b.source, b.fold, b.x, b.width, b.cursor_x)
        );
        assert_eq!(a.plain(0, 4096), b.plain(0, 4096));
    }
    for tsv in [true, false] {
        let copy = |app: &App| {
            layout::semantic_copy(
                &app.doc,
                &app.lines,
                Selection {
                    anchor: Cursor { row: 0, col: 0 },
                    end: Cursor {
                        row: app.lines.len() - 1,
                        col: 0,
                    },
                    linewise: true,
                },
                tsv,
            )
        };
        assert_eq!(copy(reference), copy(candidate));
    }
}

#[test]
fn interactive_rebuilds_match_uncached_layout() {
    let mut reference = reader();
    let mut candidate = reader();
    // Disable reuse on the oracle before the first resize.
    reference.set_layout_cache_enabled(false);
    candidate.set_layout_cache_enabled(true);
    for width in [46, 140, 60, 96] {
        for app in [&mut reference, &mut candidate] {
            app.resize(width, 14);
        }
        verify(&reference, &candidate);
        for key in [
            "g", "g", "z", "M", "/", "W", "A", "I", "T", "Enter", "z", "R", "j", "k", "T", "T",
            "G", "g", "g", "Tab", "Tab",
        ] {
            assert_eq!(reference.key(key), candidate.key(key), "key {key}");
            verify(&reference, &candidate);
        }
    }
    for app in [&mut reference, &mut candidate] {
        app.reload(MIXED.replace("WAIT", "READY"));
    }
    verify(&reference, &candidate);
}
