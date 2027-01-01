//! One App's block-local, pre-spacing layout results. Everything that depends
//! on visible neighbours (gaps, list spacing, blank cursors) and the spoiler
//! mask runs after assembly, including on hits.
use super::*;
use crate::{document::Fold, text::MediaKind};
use std::collections::HashMap;
use std::mem::{size_of, size_of_val};

const MAX_BYTES: usize = 32 * 1024 * 1024;
const MAX_BLOCKS: usize = 16_384;

/// Per-pass counters and total retained payload, excluding allocator overhead.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LayoutStats {
    pub hits: usize,
    pub misses: usize,
    pub bypassed: usize,
    pub entries: usize,
    pub bytes: usize,
}

#[derive(PartialEq)]
struct Profile {
    config: Config,
    icons: IconSet,
    width: usize,
    breakout_right: Option<usize>,
    osc66: bool,
    syntax: SyntaxTheme,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct Key {
    id: BlockId,
    source: bool,
    // Keep the expanded-search and collapsed variants simultaneously.
    closed: bool,
}

#[derive(Eq, PartialEq)]
struct Context {
    level: Option<u8>,
    fold: Option<(FoldKind, usize, usize)>,
}

struct BlockLayout {
    // IDs and source positions alone are unstable across reload and history.
    // Compare the actual IR, including link targets and source byte mappings.
    input: Block,
    context: Context,
    lines: Box<[Line]>,
    logical_base: usize,
    logical_count: usize,
    bytes: usize,
    last_used: u64,
}

impl BlockLayout {
    fn append_to(&self, layout: &mut Layout<'_>) {
        // The flattened copy IDs must remain consecutive even when a folded
        // neighbour has disappeared or acquired additional logical lines.
        let base = layout.logical;
        let start = layout.lines.len();
        layout.lines.extend_from_slice(&self.lines);
        if self.logical_base != base {
            for line in &mut layout.lines[start..] {
                if let CopyLine::Text { logical, .. } = &mut line.copy {
                    *logical = base + (*logical - self.logical_base);
                }
            }
        }
        layout.logical += self.logical_count;
    }
}

/// Private to a reader, shared by visible and expanded-search layouts.
/// Headless streaming and isolated raw/zoom views never populate this cache.
#[derive(Default)]
pub struct LayoutCache {
    disabled: bool,
    profile: Option<Box<Profile>>,
    blocks: HashMap<Key, BlockLayout>,
    stats: LayoutStats,
    pass: u64,
    full: bool,
    // A single resize may be one of dozens during a drag. Keep the old
    // profile until another layout actually needs the new dimensions.
    pending_size: Option<(usize, Option<usize>)>,
    transient: bool,
}

impl LayoutCache {
    pub fn stats(&self) -> LayoutStats {
        self.stats
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if self.disabled == enabled {
            *self = Self {
                disabled: !enabled,
                ..Self::default()
            };
        }
    }

    pub(super) fn begin(&mut self, options: LayoutOptions<'_>, icons: &IconSet) {
        self.stats.hits = 0;
        self.stats.misses = 0;
        self.stats.bypassed = 0;
        if self.disabled || options.headless || options.zoom.is_some() || options.raw.is_some() {
            return;
        }
        // Frontmatter visibility is decided before block rendering. Its badge
        // is keyed independently below, so expanded search can share all other
        // blocks even when it temporarily forces this option open.
        let mut config = options.config.clone();
        config.frontmatter = Frontmatter::Open;
        let profile = Profile {
            config,
            icons: icons.clone(),
            width: options.width,
            breakout_right: options.breakout_right,
            osc66: options.osc66,
            syntax: options.syntax,
        };
        self.transient = false;
        let size = (profile.width, profile.breakout_right);
        if let Some(current) = self.profile.as_deref()
            && (current.width, current.breakout_right) != size
            && self.pending_size != Some(size)
        {
            self.pending_size = Some(size);
            self.transient = true;
            return;
        }
        self.pending_size = None;
        self.pass += 1;
        if self.profile.as_deref() != Some(&profile) {
            self.blocks.clear();
            self.stats = LayoutStats::default();
            self.profile = Some(Box::new(profile));
        } else if self.full {
            // Reclaim stale entries at most once per pass. Avoid cycling the
            // entire cache for a document that exceeds the budget.
            self.blocks.retain(|_, entry| {
                if self.pass - entry.last_used <= 2 {
                    true
                } else {
                    self.stats.bytes -= entry.bytes;
                    false
                }
            });
            self.stats.entries = self.blocks.len();
        }
        self.full = false;
    }

    pub(super) fn bypass(&mut self) {
        self.stats.bypassed += 1;
    }

    pub(super) fn append(
        &mut self,
        layout: &mut Layout<'_>,
        doc: &Document,
        ctx: &LineContext,
        folds: &FoldState,
        syntax: &mut HighlightCache,
    ) -> io::Result<()> {
        let id = ctx.block;
        let block = &doc.blocks[id];
        if self.disabled || self.transient || layout.options.headless {
            self.bypass();
            return layout.block(doc, block, ctx, folds, syntax);
        }
        let fold = block.fold.map(|id| &doc.folds[id]);
        let key = Key {
            id,
            source: layout.options.source_blocks.contains(&id),
            closed: fold.is_some_and(|f| badge_closed(f, folds, layout.options.config)),
        };
        let context = Context {
            level: block.section.map(|id| doc.sections[id].level),
            fold: fold.map(|f| {
                (
                    f.kind,
                    f.lines.end().saturating_sub(*f.lines.start()),
                    f.sections,
                )
            }),
        };
        if let Some(entry) = self.blocks.get_mut(&key)
            && entry.input == *block
            && context == entry.context
        {
            entry.append_to(layout);
            entry.last_used = self.pass;
            self.stats.hits += 1;
            return Ok(());
        }

        self.stats.misses += 1;
        if let Some(stale) = self.blocks.remove(&key) {
            self.stats.bytes -= stale.bytes;
            self.stats.entries -= 1;
        }
        let start = layout.lines.len();
        let logical_base = layout.logical;
        layout.block(doc, block, ctx, folds, syntax)?;
        let lines = &layout.lines[start..];
        let bytes = payload_bytes(block, lines);
        if self.blocks.len() >= MAX_BLOCKS || bytes > MAX_BYTES - self.stats.bytes {
            self.full = true;
            return Ok(());
        }
        self.blocks.insert(
            key,
            BlockLayout {
                input: block.clone(),
                context,
                lines: lines.into(),
                logical_base,
                logical_count: layout.logical - logical_base,
                bytes,
                last_used: self.pass,
            },
        );
        self.stats.entries += 1;
        self.stats.bytes += bytes;
        Ok(())
    }
}

pub(super) fn badge_closed(fold: &Fold, folds: &FoldState, config: &Config) -> bool {
    folds.0.get(&fold.key).copied().unwrap_or_else(|| {
        if fold.kind == FoldKind::Frontmatter {
            config.frontmatter == Frontmatter::Closed
        } else {
            fold.closed
        }
    })
}

fn spans_bytes(spans: &[Span]) -> usize {
    size_of_val(spans)
        + spans
            .iter()
            .map(|s| {
                s.text.len()
                    + s.target.as_ref().map_or(0, |t| t.label().len())
                    + s.title.as_ref().map_or(0, String::len)
                    + match &s.media {
                        None => 0,
                        Some(MediaKind::Image { alt, url }) => alt.len() + url.len(),
                        Some(MediaKind::EmbedImage { label } | MediaKind::EmbedDoc { label }) => {
                            label.len()
                        }
                    }
            })
            .sum::<usize>()
}

// Account for input even when a very large block folds down to a single row.
// Glyph metadata and shared strings are estimates, not an RSS measurement.
fn payload_bytes(block: &Block, lines: &[Line]) -> usize {
    let input = match &block.kind {
        Kind::Prose(s) | Kind::Heading { title: s, .. } | Kind::Summary { title: s, .. } => {
            spans_bytes(s)
        }
        Kind::Rule => 0,
        Kind::Properties(items) => {
            size_of_val(items.as_slice())
                + items
                    .iter()
                    .map(|(k, v, _)| k.len() + v.len())
                    .sum::<usize>()
        }
        Kind::Code {
            language,
            file,
            text,
            hl_lines,
            ..
        }
        | Kind::SourceFile {
            language,
            file,
            text,
            hl_lines,
        } => language.len() + file.len() + text.len() + size_of_val(hl_lines.as_slice()),
        Kind::Diagram { text, .. } | Kind::Math { text, .. } => text.len(),
        Kind::Table(t) => {
            size_of_val(t.aligns.as_slice())
                + size_of_val(t.sources.as_slice())
                + size_of_val(t.markdown.as_slice())
                + size_of_val(t.rows.as_slice())
                + t.markdown
                    .iter()
                    .map(|row| {
                        size_of_val(row.as_slice()) + row.iter().map(String::len).sum::<usize>()
                    })
                    .sum::<usize>()
                + t.rows
                    .iter()
                    .map(|row| {
                        size_of_val(row.as_slice())
                            + row.iter().map(|cell| spans_bytes(cell)).sum::<usize>()
                    })
                    .sum::<usize>()
        }
    };
    let mut bytes = size_of::<BlockLayout>()
        + input
        + size_of_val(lines)
        + size_of_val(block.list_path.as_slice())
        + size_of_val(block.container_path.as_slice())
        + size_of_val(block.prefixes.as_slice());
    for prefix in &block.prefixes {
        if let Prefix::List(s) = prefix {
            bytes += s.len();
        }
    }
    let mut previous = None;
    for line in lines {
        if let CopyLine::Table { cells, .. } = &line.copy {
            bytes += size_of_val(cells.as_slice());
        }
        if let Some(grid) = &line.diagram {
            bytes += size_of::<DiagramRow>();
            if grid.row == 0 {
                bytes += grid.trace.payload_bytes();
            }
        }
        bytes += size_of_val(line.prefix.as_slice())
            + size_of_val(line.content.as_slice())
            + size_of_val(line.prefix_surfaces.as_slice())
            + size_of_val(line.container_ends.as_slice());
        if let CopyLine::Text { logical, text, .. } = &line.copy
            && previous != Some(*logical)
        {
            bytes += text.len();
            previous = Some(*logical);
        }
    }
    bytes
}
