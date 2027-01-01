use std::collections::HashSet;
use zmd::{
    config::{Config, Frontmatter},
    document::{Document, FoldState, Kind},
    layout::{self, HighlightCache, LayoutCache, LayoutOptions, Line},
    theme::SyntaxTheme,
};

fn options<'a>(config: &'a Config, sources: &'a HashSet<usize>) -> LayoutOptions<'a> {
    LayoutOptions {
        config,
        icons: None,
        width: 72,
        breakout_right: None,
        osc66: false,
        syntax: SyntaxTheme::GruvboxLight,
        source_blocks: sources,
        zoom: None,
        raw: None,
        headless: false,
        revealed_spoilers: None,
    }
}

fn compare(
    cache: &mut LayoutCache,
    doc: &Document,
    folds: &FoldState,
    opts: LayoutOptions<'_>,
) -> Vec<Line> {
    let mut syntax = HighlightCache::default();
    let reference = layout::build(doc, folds, opts, &mut syntax);
    let actual = layout::build_cached(doc, folds, opts, &mut syntax, cache);
    // Include styles, prefix cells, byte ranges, copy logical IDs and links in
    // the comparison, all of which are invisible in plain output.
    assert_eq!(format!("{actual:?}"), format!("{reference:?}"));
    actual
}

#[test]
fn folded_neighbours_rebase_copy_ids_and_reuse_expanded_search() {
    let doc = Document::parse("# A\n\n- first\n- next\n\n> A long line 字 with a [link](other.md) and more wrapped text.\n\n# B\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\ntext after the table\n".into());
    let mut folds = FoldState::default();
    let config = Config::default();
    let sources = HashSet::new();
    let opts = options(&config, &sources);
    let mut cache = LayoutCache::default();
    compare(&mut cache, &doc, &folds, opts);
    assert_eq!(cache.stats().misses, doc.blocks.len());
    folds.set(&doc.folds[doc.sections[0].fold], true);
    compare(&mut cache, &doc, &folds, opts);
    assert_eq!(cache.stats().misses, 1);
    assert!(cache.stats().hits >= 2);
    compare(&mut cache, &doc, &FoldState::default(), opts);
    assert_eq!(cache.stats().hits, doc.blocks.len());
    compare(&mut cache, &doc, &folds, opts);
    assert_eq!(cache.stats().misses, 0);
}

#[test]
fn input_changes_invalidate_one_block_and_profile_changes_reset_all() {
    let config = Config::default();
    let sources = HashSet::new();
    let mut opts = options(&config, &sources);
    let mut cache = LayoutCache::default();
    let folds = FoldState::default();
    for target in ["old", "new"] {
        let doc = Document::parse(format!("before\n\n[link]({target})\n\nafter"));
        compare(&mut cache, &doc, &folds, opts);
    }
    assert_eq!((cache.stats().hits, cache.stats().misses), (2, 1));
    let doc = Document::parse("before\n\n[link](new)\n\nafter".into());
    opts.width = 48;
    compare(&mut cache, &doc, &folds, opts);
    assert_eq!(cache.stats().hits, 0);
    assert_eq!(cache.stats().bypassed, doc.blocks.len());
    opts.width = 72;
    compare(&mut cache, &doc, &folds, opts);
    assert_eq!(cache.stats().hits, doc.blocks.len());
    opts.width = 48;
    compare(&mut cache, &doc, &folds, opts);
    compare(&mut cache, &doc, &folds, opts);
    assert_eq!(cache.stats().misses, doc.blocks.len());
    opts.breakout_right = Some(38);
    compare(&mut cache, &doc, &folds, opts);
    assert_eq!(cache.stats().hits, 0);
    opts.syntax = SyntaxTheme::Github;
    compare(&mut cache, &doc, &folds, opts);
    assert_eq!(cache.stats().hits, 0);
    let changed = Config {
        pangu: false,
        ..config.clone()
    };
    opts.config = &changed;
    compare(&mut cache, &doc, &folds, opts);
    assert_eq!(cache.stats().hits, 0);
    cache.set_enabled(false);
    compare(&mut cache, &doc, &folds, opts);
    assert_eq!(cache.stats().bypassed, doc.blocks.len());
    assert_eq!(cache.stats().bytes, 0);
    cache.set_enabled(true);
    compare(&mut cache, &doc, &folds, opts);
    assert_eq!(cache.stats().misses, doc.blocks.len());
}

#[test]
fn masking_and_figure_modes_are_not_baked_into_neighbours() {
    let doc = Document::parse("---\ntitle: Cache\n---\n\n||secret||\n\n```mermaid\nsequenceDiagram\nA->>B: ping\n```\n\nend".into());
    let folds = FoldState::default();
    let mut cache = LayoutCache::default();
    let config = Config {
        frontmatter: Frontmatter::Closed,
        ..Config::default()
    };
    let sources = HashSet::new();
    let opts = options(&config, &sources);
    let plain = |lines: &[Line]| lines.iter().map(|l| l.plain(0, 72)).collect::<String>();
    let masked = compare(&mut cache, &doc, &folds, opts);
    let spoiler = masked
        .iter()
        .flat_map(|l| &l.content)
        .find_map(|g| g.spoiler())
        .unwrap();
    assert!(!plain(&masked).contains("secret"));
    let revealed = HashSet::from([spoiler]);
    let visible = compare(
        &mut cache,
        &doc,
        &folds,
        LayoutOptions {
            revealed_spoilers: Some(&revealed),
            ..opts
        },
    );
    assert!(plain(&visible).contains("secret"));
    assert_eq!(cache.stats().misses, 0);
    let open = Config {
        frontmatter: Frontmatter::Open,
        ..config.clone()
    };
    compare(
        &mut cache,
        &doc,
        &folds,
        LayoutOptions {
            config: &open,
            ..opts
        },
    );
    assert!(cache.stats().hits >= 3);
    let id = doc
        .blocks
        .iter()
        .position(|b| matches!(b.kind, Kind::Diagram { .. }))
        .unwrap();
    let source = HashSet::from([id]);
    compare(
        &mut cache,
        &doc,
        &folds,
        LayoutOptions {
            source_blocks: &source,
            ..opts
        },
    );
    assert_eq!(cache.stats().misses, 1);
    for (zoom, raw) in [(Some(id), None), (None, Some(id))] {
        compare(
            &mut cache,
            &doc,
            &folds,
            LayoutOptions { zoom, raw, ..opts },
        );
        assert_eq!(cache.stats().bypassed, 1);
    }
    let restored = compare(&mut cache, &doc, &folds, opts);
    assert_eq!(cache.stats().misses, 0);
    assert_eq!(plain(&restored), plain(&masked));
}
