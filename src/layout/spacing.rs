//! Spacing is resolved at visible block boundaries, never inside cached blocks.
//! A list group is the only unit that needs a post-pass: its row count isn't
//! known until after wrapping, even when the rest of the output is streamed.

use super::{Layout, Line, LineContext};
use crate::{
    config::ListSpacing,
    document::{Block, BlockId, Document, FoldKind, Kind},
    theme::Role,
};
use std::collections::HashMap;

pub(super) struct SpacingRule<'a> {
    pub doc: &'a Document,
    pub unavailable: &'a [bool],
    pub section_rule: bool,
}

struct GapSpec {
    blank_rows: usize,
    shared_containers: usize,
    hairline: Option<usize>,
}

fn shared_containers(previous: &Block, current: &Block) -> usize {
    previous
        .container_path
        .iter()
        .zip(&current.container_path)
        .take_while(|(a, b)| a == b)
        .count()
}

fn card(kind: &Kind) -> bool {
    matches!(
        kind,
        Kind::Table(_) | Kind::Code { .. } | Kind::Diagram { .. } | Kind::Math { .. }
    )
}

impl SpacingRule<'_> {
    fn resolve(
        &self,
        previous: Option<&Block>,
        current: &Block,
        first: bool,
        last_cards: bool,
        limit: usize,
    ) -> GapSpec {
        let frontmatter = |id: usize| self.doc.folds[id].kind == FoldKind::Frontmatter;
        let folded = previous.is_some_and(|p| p.fold.is_some_and(|id| self.unavailable[id]));
        let shared_containers = previous.map_or(0, |p| shared_containers(p, current));
        let rows = if first {
            usize::from(
                matches!(current.kind, Kind::Heading { level: 1, .. })
                    || current.fold.is_some_and(frontmatter),
            )
        } else if let Some(prev) = previous {
            let after_properties = (matches!(prev.kind, Kind::Properties(_))
                && prev.owner.is_some_and(frontmatter))
                || (prev.fold.is_some_and(frontmatter)
                    && !matches!(current.kind, Kind::Properties(_)));
            match (&prev.kind, &current.kind) {
                (_, Kind::Heading { level: 1 | 2, .. })
                    if folded && !matches!(prev.kind, Kind::Heading { .. }) =>
                {
                    2
                }
                _ if folded => 1,
                (Kind::Heading { level: a, .. }, Kind::Heading { level: b, .. }) if b <= a => {
                    1 + usize::from(*b <= 2)
                }
                (Kind::Heading { level, .. }, _) => usize::from(*level <= 4),
                (Kind::Rule, _) => 1,
                _ if after_properties => 1,
                (Kind::Table(_), next)
                    if last_cards && !matches!(next, Kind::Rule | Kind::Heading { .. }) =>
                {
                    2
                }
                (_, Kind::Heading { level: 1 | 2, .. }) => 2,
                (_, Kind::Heading { .. } | Kind::Rule) => 1,
                _ => {
                    let exited_list = !prev.list_path.is_empty()
                        && prev.list_path.first().map(|p| p.0)
                            != current.list_path.first().map(|p| p.0);
                    usize::from(
                        card(&prev.kind) || card(&current.kind) || exited_list || current.separated,
                    )
                }
            }
        } else {
            0
        };
        let hairline = (self.section_rule
            && rows >= 2
            && limit >= 12
            && current.container_path.is_empty()
            && current.prefixes.is_empty()
            && matches!(current.kind, Kind::Heading { level: 2, .. })
            && !folded
            && previous
                .is_some_and(|p| !matches!(p.kind, Kind::Rule | Kind::Heading { level: 1, .. })))
        .then_some(limit);
        GapSpec {
            blank_rows: rows - usize::from(hairline.is_some()),
            shared_containers,
            hairline,
        }
    }
}

impl Layout<'_> {
    pub(super) fn append_spacing(
        &mut self,
        rule: &SpacingRule<'_>,
        previous: Option<BlockId>,
        block: &Block,
        context: &LineContext,
    ) {
        let stream = self.stream.as_ref();
        let first = self.lines.is_empty() && stream.is_none_or(|s| !s.has_lines);
        let last_cards = self.lines.last().map_or_else(
            || stream.is_some_and(|s| s.last_cards),
            |line| line.table_cards,
        );
        let gap = rule.resolve(
            previous.map(|id| &rule.doc.blocks[id]),
            block,
            first,
            last_cards,
            context.limit(),
        );
        if gap.blank_rows > 0 {
            let mut existing = self
                .lines
                .iter()
                .rev()
                .take_while(|line| line.block.is_none())
                .count();
            if existing == self.lines.len() {
                existing += stream.map_or(0, |s| s.trailing_blanks);
            }
            for _ in existing..gap.blank_rows {
                let mut blank = context.line(false);
                blank.block = None;
                trim_blank_to_containers(&mut blank, gap.shared_containers);
                self.lines.push(blank);
            }
        }
        if let Some(width) = gap.hairline {
            let mut hairline = context.line(false);
            hairline.block = None;
            hairline.width = 0;
            hairline.surface = None;
            hairline.decorate(self.icons.rails.h2_hairline.repeat(width), Role::Guide);
            self.lines.push(hairline);
        }
    }
}

fn trim_blank_to_containers(line: &mut Line, shared_containers: usize) {
    let Some(&(keep_glyphs, container_surface)) = shared_containers.checked_sub(1).and_then(|i| {
        line.container_ends
            .get(i)
            .or_else(|| line.container_ends.last())
    }) else {
        line.prefix.clear();
        line.prefix_surfaces.clear();
        line.container_ends.clear();
        line.width = 0;
        line.surface = None;
        line.x = 0;
        return;
    };
    let keep = keep_glyphs.min(line.prefix.len());
    line.prefix.truncate(keep);
    line.container_ends.truncate(shared_containers);
    while line.prefix.last().is_some_and(|g| g.text.trim().is_empty()) {
        line.prefix.pop();
    }
    line.prefix_surfaces.truncate(line.prefix.len());
    line.surface = container_surface;
    if container_surface.is_none() {
        line.width = 0;
    }
}

/// List item spacing (configurable via `config.list_spacing`):
/// - `Structural` (default): plain single-block items stay compact uniformly at all depths;
///   compound items containing sub-blocks (nested lists, code blocks, multiple paragraphs)
///   separate from the following sibling with 1 blank line to cleanly close their subtree.
/// - `Source`: strictly follows explicit blank lines in the Markdown source (tight vs loose).
/// - `Wrapped`: inserts 1 blank line around any item that wraps to >= 2 visual rows at any depth.
pub(super) fn apply_list_spacing(doc: &Document, lines: &mut Vec<Line>, mode: ListSpacing) {
    if mode == ListSpacing::Source {
        return;
    }
    // Only distinguish one block/row from multiple. No per-item set or
    // full row count is needed; either condition is monotonic.
    let mut items = HashMap::new();
    for id in lines.iter().filter_map(|line| line.block) {
        for &key in &doc.blocks[id].list_path {
            items
                .entry(key)
                .and_modify(|(first, multiple): &mut (BlockId, bool)| {
                    *multiple |= mode == ListSpacing::Wrapped || id != *first;
                })
                .or_insert((id, false));
        }
    }
    if !items.values().any(|&(_, multiple)| multiple) {
        return;
    }
    let multiple = |key: &(usize, usize)| items.get(key).is_some_and(|&(_, more)| more);
    let mut out = Vec::with_capacity(lines.len() + 32);
    let mut prev_block_id: Option<BlockId> = None;
    let mut last_was_blank = true;
    for line in std::mem::take(lines) {
        if let Some(curr_id) = line.block {
            if !last_was_blank && let Some(prev_id) = prev_block_id {
                let diverging = doc.blocks[prev_id]
                    .list_path
                    .iter()
                    .zip(&doc.blocks[curr_id].list_path)
                    .find(|((pl, pi), (cl, ci))| pl == cl && pi != ci)
                    .map(|(&p, &c)| (p, c));
                let needs_gap = match (mode, diverging) {
                    (ListSpacing::Structural, Some((prev_item, _))) => multiple(&prev_item),
                    (ListSpacing::Wrapped, Some((prev_item, curr_item))) => {
                        multiple(&prev_item) || multiple(&curr_item)
                    }
                    _ => false,
                };
                if needs_gap {
                    let prev_block = &doc.blocks[prev_id];
                    let curr_block = &doc.blocks[curr_id];
                    let shared = shared_containers(prev_block, curr_block);
                    let mut blank = Line {
                        source: line.source,
                        section: line.section,
                        fold: line.fold,
                        ..Line::default()
                    };
                    if shared > 0 {
                        blank.x = line.x;
                        blank.width = line.width;
                        blank.prefix = line.prefix.clone();
                        blank.prefix_surfaces = line.prefix_surfaces.clone();
                        blank.container_ends = line.container_ends.clone();
                        trim_blank_to_containers(&mut blank, shared);
                    }
                    out.push(blank);
                }
            }
            prev_block_id = Some(curr_id);
            last_was_blank = false;
        } else {
            last_was_blank = true;
        }
        out.push(line);
    }
    *lines = out;
}
