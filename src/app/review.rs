use std::ops::RangeInclusive;

use crate::{
    layout::{self, Selection},
    review::{
        CommentAnchor, CommentKind, CommentStatus, ReviewComment, build_anchor,
        format_export_markdown, new_comment_id, now_ms, relocate_comments,
    },
    text::{self, Glyph},
};

use super::{
    Action, App, Overlay, OverlayKind, View,
    editor::{CommentEditor, EditorOutcome},
};

pub(super) struct CommentModal {
    pub editing_id: Option<String>,
    pub anchor: CommentAnchor,
    pub editor: CommentEditor,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum ReviewFilter {
    #[default]
    Active,
    All,
    Resolved,
}

impl ReviewFilter {
    pub fn cycle(self) -> Self {
        match self {
            Self::Active => Self::All,
            Self::All => Self::Resolved,
            Self::Resolved => Self::Active,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::All => "all",
            Self::Resolved => "resolved",
        }
    }

    pub fn matches(self, status: CommentStatus) -> bool {
        match self {
            Self::Active => status != CommentStatus::Resolved,
            Self::All => true,
            Self::Resolved => status == CommentStatus::Resolved,
        }
    }
}

pub(super) struct ReviewPicker {
    pub filter: ReviewFilter,
    pub choice: usize,
}

/// The same five-row preview is used for sizing and painting the card.
pub(super) fn readonly_card_rows(
    comment: &ReviewComment,
    inner_width: usize,
    ellipsis: &str,
) -> Vec<String> {
    text::wrap_plain(
        comment.body.strip_suffix('\n').unwrap_or(&comment.body),
        inner_width,
        text::WrapMode::Cells,
        Some((5, ellipsis)),
    )
}

/// A rail in natural whitespace leaves the page width alone, but still
/// constrains breakout blocks. Compare both when deciding to relayout.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct ReviewLayout {
    pub pane_width: usize,
    pub breakout_right: Option<usize>,
    /// Screen-space rail origin and width, including the sidebar offset.
    pub rail: Option<(usize, usize)>,
}

impl App {
    pub(super) fn review_layout(&self) -> ReviewLayout {
        self.review_layout_with_comment(matches!(self.overlay, Some(Overlay::Comment(_))))
    }

    fn review_layout_with_comment(&self, comment_open: bool) -> ReviewLayout {
        const GAP: usize = 4;
        const OUTER: usize = 2;
        const MIN_RAIL: usize = 32;
        const MAX_RAIL: usize = 40;
        const MIN_PANE: usize = 70;

        let side = self.sidebar_width();
        let total = self.width.saturating_sub(side + usize::from(self.width >= 8));
        let inline = ReviewLayout {
            pane_width: total,
            breakout_right: None,
            rail: None,
        };
        if self.view != View::Document
            || !(comment_open || self.reviews_expanded && self.has_active_reviews())
        {
            return inline;
        }

        let natural = layout::PageGeometry::new(&self.config, total, None);
        let page = if total.saturating_sub(natural.prose_right()) >= GAP + MIN_RAIL + OUTER {
            natural
        } else {
            let desired = (total * 28 / 100).clamp(MIN_RAIL, MAX_RAIL);
            let pane = total.saturating_sub(desired + GAP + OUTER);
            if pane < MIN_PANE {
                return inline;
            }
            layout::PageGeometry::new(&self.config, pane, None)
        };
        let rail_x = page.prose_right() + GAP;
        let rail_w = total.saturating_sub(rail_x + OUTER).min(MAX_RAIL);
        debug_assert!(rail_w >= MIN_RAIL);
        ReviewLayout {
            pane_width: page.width,
            breakout_right: Some(page.prose_right()),
            rail: Some((side + rail_x, rail_w)),
        }
    }

    pub(super) fn has_active_reviews(&self) -> bool {
        self.reviews
            .iter()
            .any(|c| c.status != CommentStatus::Resolved)
    }

    pub(super) fn load_reviews(&mut self) {
        self.reviews = self
            .path
            .as_deref()
            .map(|path| self.positions.reviews(path))
            .unwrap_or_default();
        self.relocate_reviews();
    }

    pub(super) fn relocate_reviews(&mut self) {
        if self.reviews.is_empty() {
            return;
        }
        let before = self.reviews.clone();
        relocate_comments(&self.doc, &mut self.reviews);
        if self.reviews != before {
            self.persist_reviews();
        }
    }

    pub(super) fn persist_reviews(&mut self) {
        if let Some(path) = self.path.as_deref()
            && let Err(error) = self.positions.save_reviews(path, &self.reviews)
        {
            self.status = format!("Reviews: {error}");
        }
    }

    /// Resolve the exact visual row in `self.lines` corresponding to a comment anchor.
    ///
    /// Priority:
    /// 1. Exact `byte_range` inside wrapped `CopyLine::Text` of `source_start`
    /// 2. First visual row in `source_start..=source_end` containing the start of `quote`
    /// 3. Fallback to `layout::closest(&self.lines, source_start)`
    pub(super) fn anchor_visual_row(&self, anchor: &CommentAnchor) -> Option<usize> {
        if self.lines.is_empty() {
            return None;
        }
        if let Some((byte, _)) = anchor.byte_range {
            if let Some(row) = self.wrapped_row(anchor.source_start, byte) {
                return Some(row);
            }
            // A displayed row may combine glyphs from several Markdown lines.
            if anchor.selection && let Some(row) = self.lines.iter().position(|line| {
                matches!(&line.copy, layout::CopyLine::Text { bytes, .. } if bytes.contains(&byte))
                    && line.content.iter().any(|glyph| {
                        glyph.source() == anchor.source_start
                            && glyph.copy_range().is_some_and(|r| r.contains(&byte))
                    })
            }) {
                return Some(row);
            }
        }
        if !anchor.quote.is_empty() {
            let needle: String = anchor
                .quote
                .lines()
                .next()
                .unwrap_or("")
                .trim()
                .chars()
                .take(24)
                .collect();
            if !needle.is_empty()
                && let Some(row) = self.lines.iter().position(|line| {
                    line.source >= anchor.source_start
                        && line.source <= anchor.source_end
                        && line.plain(0, usize::MAX).contains(&needle)
                })
            {
                return Some(row);
            }
        }
        Some(layout::closest(&self.lines, anchor.source_start))
    }

    /// Shared block frame for a narrow inline comment card, delegating to `layout::section_body_frame`
    /// so indent, width, and vertical blank spacing match code blocks, cards, and diagrams.
    pub(super) fn narrow_inline_frame(&self, visual_row: usize) -> layout::BlockFrame {
        let section = self.lines.get(visual_row).and_then(|line| line.section);
        let next_blank = self
            .lines
            .get(visual_row + 1)
            .is_some_and(|l| l.content.is_empty() && l.prefix.is_empty());
        layout::section_body_frame(
            &self.doc,
            section,
            self.width_for_document(),
            &self.config,
            next_blank,
        )
    }

    pub(super) fn comment_editor_dims_for(
        &self,
        anchor: &CommentAnchor,
        comment_open: bool,
    ) -> (usize, usize) {
        if let Some((_, rail_w)) = self.review_layout_with_comment(comment_open).rail {
            let inner_w = rail_w.saturating_sub(4).max(12);
            let max_h = self.body_height().saturating_sub(5).clamp(2, 10);
            (inner_w, max_h)
        } else {
            let row = self.anchor_visual_row(anchor).unwrap_or(self.cursor.row);
            let frame = self.narrow_inline_frame(row);
            let inner_w = frame.width.saturating_sub(4).max(12);
            let max_h = self.body_height().saturating_sub(6).clamp(2, 8);
            (inner_w, max_h)
        }
    }

    pub(super) fn comment_editor_dims(&self) -> (usize, usize) {
        if let Some(Overlay::Comment(modal)) = &self.overlay {
            self.comment_editor_dims_for(&modal.anchor, true)
        } else if let Some((_, rail_w)) = self.review_rail_rect() {
            let inner_w = rail_w.saturating_sub(4).max(12);
            let max_h = self.body_height().saturating_sub(5).clamp(2, 10);
            (inner_w, max_h)
        } else {
            let frame = self.narrow_inline_frame(self.cursor.row);
            let inner_w = frame.width.saturating_sub(4).max(12);
            let max_h = self.body_height().saturating_sub(6).clamp(2, 8);
            (inner_w, max_h)
        }
    }

    /// Compact auto-growing visible body rows for the editing card (starts at 2 rows, grows with text).
    pub(super) fn comment_editor_visible_rows(
        &self,
        modal: &CommentModal,
        inner_w: usize,
    ) -> usize {
        let (_, max_h) = self.comment_editor_dims_for(&modal.anchor, true);
        let (wrapped, _, _) = modal.editor.visual_lines(inner_w);
        wrapped.len().max(2).min(max_h)
    }

    pub(super) fn open_comment_at_cursor(&mut self) {
        if !self.can_open_overlay(OverlayKind::Comment) {
            return;
        }
        let cur_row = self.cursor.row;
        let source = self.source_line();
        if let Some(existing) = self
            .reviews
            .iter()
            .filter(|c| c.status != CommentStatus::Resolved)
            .filter(|c| {
                self.anchor_visual_row(&c.anchor) == Some(cur_row)
                    || c.anchor.source_start == source
            })
            .min_by_key(|c| {
                let distance = c
                    .anchor
                    .byte_range
                    .zip(self.glyph_at_cursor().and_then(Glyph::copy_range))
                    .map_or(usize::MAX, |((start, _), byte)| start.abs_diff(byte.start));
                (self.anchor_visual_row(&c.anchor) != Some(cur_row), distance)
            })
            .cloned()
        {
            self.open_comment_modal(
                Some(existing.id),
                existing.anchor,
                existing.body,
                existing.kind,
            );
            return;
        }
        let byte_range = self
            .glyph_at_cursor()
            .and_then(Glyph::copy_range)
            .map(|r| (r.start, r.end));
        let quote = self.doc.source_range(source, source).trim().to_owned();
        let anchor = build_anchor(&self.doc, source, source, quote, byte_range);
        self.open_comment_modal(None, anchor, String::new(), CommentKind::Comment);
    }

    pub(super) fn open_comment_from_selection(&mut self, selection: Selection) {
        if !self.can_open_overlay(OverlayKind::Comment) {
            return;
        }
        let quote = layout::semantic_copy(&self.doc, &self.lines, selection, false);
        let (start, end) = selection_source_range(&self.lines, selection);
        let lo_row = selection
            .anchor
            .row
            .min(selection.end.row)
            .min(self.lines.len().saturating_sub(1));
        let lo_col = if selection.anchor.row < selection.end.row {
            selection.anchor.col
        } else if selection.end.row < selection.anchor.row {
            selection.end.col
        } else {
            selection.anchor.col.min(selection.end.col)
        };
        let line = &self.lines[lo_row];
        let byte_range = glyph_byte_at(line, if selection.linewise { 0 } else { lo_col });
        let mut anchor = build_anchor(&self.doc, *start.start(), *end.end(), quote, byte_range);
        if let layout::CopyLine::Text { text, .. } = &line.copy
            && let Some((start, _)) = byte_range
        {
            anchor.bind_selection(text, start);
            if let Some(glyph) = line.content.iter().find(|glyph| {
                glyph.source() > 0 && glyph.copy_range().is_some_and(|r| r.contains(&start))
            }) {
                anchor.source_start = glyph.source();
                anchor.source_end = anchor.source_end.max(anchor.source_start);
            }
        }
        self.open_comment_modal(None, anchor, String::new(), CommentKind::Comment);
    }

    fn open_comment_modal(
        &mut self,
        editing_id: Option<String>,
        anchor: CommentAnchor,
        body: String,
        kind: CommentKind,
    ) {
        let before_layout = self.review_layout();
        let editor = CommentEditor::new(body, kind, self.config.comment_editor_mode);
        self.overlay = Some(Overlay::Comment(CommentModal {
            editing_id,
            anchor,
            editor,
        }));
        if self.review_layout() != before_layout {
            self.relayout();
        }
        self.ensure_visible();
    }

    fn finish_comment_modal(&mut self, before_layout: ReviewLayout) {
        if self.review_layout() != before_layout {
            self.relayout();
        }
        self.ensure_visible();
    }

    pub(super) fn comment_modal_key(&mut self, mut modal: CommentModal, key: &str) -> Action {
        // `handle_key` has already taken `self.overlay` before dispatching here, so query
        // the pre-key geometry and editor dimensions with `comment_open = true`.
        let before_layout = self.review_layout_with_comment(true);
        let (inner_w, max_h) = self.comment_editor_dims_for(&modal.anchor, true);
        match modal.editor.handle_key(key, inner_w, max_h) {
            EditorOutcome::Continue => {
                if modal.editor.limit_hit {
                    self.status = "5000 char limit reached".into();
                } else if modal.editor.confirm_discard {
                    self.status = "Discard changes? Press Esc again".into();
                } else if self.status.starts_with("Discard changes?")
                    || self.status == "5000 char limit reached"
                {
                    self.status.clear();
                }
                let vis_h = self.comment_editor_visible_rows(&modal, inner_w);
                let (_, crow, _) = modal.editor.visual_lines(inner_w);
                modal.editor.ensure_scroll(crow, vis_h);
                self.overlay = Some(Overlay::Comment(modal));
                self.ensure_visible();
                Action::None
            }
            EditorOutcome::DismissHint => {
                self.comment_hint_dismissed = true;
                self.positions.dismiss_comment_hint();
                self.overlay = Some(Overlay::Comment(modal));
                self.ensure_visible();
                Action::None
            }
            EditorOutcome::Cancel => {
                self.status.clear();
                self.finish_comment_modal(before_layout);
                Action::None
            }
            EditorOutcome::OpenExternalEditor => {
                let draft = modal.editor.text.clone();
                self.overlay = Some(Overlay::Comment(modal));
                Action::ExternalComment(draft)
            }
            EditorOutcome::Save => {
                let body = modal.editor.text.trim().to_owned();
                let kind = modal.editor.kind;
                let ts = now_ms();
                if body.is_empty() {
                    if let Some(id) = modal.editing_id {
                        self.reviews.retain(|c| c.id != id);
                        self.status = "Comment deleted".into();
                        self.persist_reviews();
                    }
                    self.finish_comment_modal(before_layout);
                    return Action::None;
                }
                if let Some(id) = modal.editing_id {
                    if let Some(existing) = self.reviews.iter_mut().find(|c| c.id == id) {
                        existing.body = body;
                        existing.kind = kind;
                        existing.updated_at = ts;
                        if existing.status == CommentStatus::Resolved {
                            existing.status = CommentStatus::Open;
                        }
                    }
                    self.status = "Comment updated".into();
                } else {
                    let id = new_comment_id(&self.reviews);
                    self.reviews.push(ReviewComment {
                        id,
                        kind,
                        status: CommentStatus::Open,
                        anchor: modal.anchor,
                        body,
                        created_at: ts,
                        updated_at: ts,
                    });
                    self.status = "Comment saved".into();
                }
                if self.path.is_none() {
                    self.status = "Session only: gY to export".into();
                } else {
                    self.persist_reviews();
                }
                self.finish_comment_modal(before_layout);
                Action::None
            }
        }
    }

    pub(super) fn paste_into_overlay(&mut self, pasted: &str) {
        if self.draft_hidden() {
            return;
        }
        let (inner_w, inner_h) = self.comment_editor_dims();
        if let Some(Overlay::Comment(modal)) = &mut self.overlay {
            modal.editor.paste(pasted);
            let (_, crow, _) = modal.editor.visual_lines(inner_w);
            modal.editor.ensure_scroll(crow, inner_h);
            if modal.editor.limit_hit {
                self.status = "5000 char limit reached".into();
            }
            self.ensure_visible();
        }
    }

    pub(super) fn apply_external_comment(&mut self, content: String) {
        let (inner_w, inner_h) = self.comment_editor_dims();
        if let Some(Overlay::Comment(modal)) = &mut self.overlay {
            modal.editor.replace_from_external(content);
            let (_, crow, _) = modal.editor.visual_lines(inner_w);
            modal.editor.ensure_scroll(crow, inner_h);
            if modal.editor.limit_hit {
                self.status = "Truncated to 5000 char limit".into();
            }
            self.ensure_visible();
        }
    }

    pub(super) fn open_review_picker(&mut self) {
        if !self.can_open_overlay(OverlayKind::Reviews) {
            return;
        }
        self.overlay = Some(Overlay::Reviews(ReviewPicker {
            filter: ReviewFilter::Active,
            choice: 0,
        }));
    }

    pub(super) fn review_picker_indices(&self, filter: ReviewFilter) -> Vec<usize> {
        let mut indices: Vec<usize> = self
            .reviews
            .iter()
            .enumerate()
            .filter_map(|(i, c)| filter.matches(c.status).then_some(i))
            .collect();
        indices.sort_by_key(|&i| {
            let c = &self.reviews[i];
            (
                c.anchor.source_start,
                c.anchor.byte_range.map_or(0, |r| r.0),
                c.anchor.source_end,
                c.created_at,
            )
        });
        indices
    }

    pub(super) fn review_picker_key(&mut self, mut picker: ReviewPicker, key: &str) -> Action {
        let indices = self.review_picker_indices(picker.filter);
        if !indices.is_empty() {
            picker.choice = picker.choice.min(indices.len() - 1);
        } else {
            picker.choice = 0;
        }
        match key {
            "Esc" | "q" | "Ctrl-c" => return Action::None,
            "j" | "Down" | "Ctrl-n" => {
                if !indices.is_empty() {
                    picker.choice = (picker.choice + 1).min(indices.len() - 1);
                }
            }
            "k" | "Up" | "Ctrl-p" => {
                picker.choice = picker.choice.saturating_sub(1);
            }
            "Tab" => {
                picker.filter = picker.filter.cycle();
                picker.choice = 0;
            }
            "Enter" => {
                if let Some(&idx) = indices.get(picker.choice) {
                    if !self.reviews_expanded && self.reviews[idx].status != CommentStatus::Resolved
                    {
                        self.reviews_expanded = true;
                        if self.review_rail_rect().is_some() {
                            self.relayout();
                        }
                    }
                    self.focus_review(idx);
                    return Action::None;
                }
            }
            "e" => {
                if let Some(&idx) = indices.get(picker.choice) {
                    let c = self.reviews[idx].clone();
                    self.focus_review(idx);
                    self.open_comment_modal(Some(c.id), c.anchor, c.body, c.kind);
                    return Action::None;
                }
            }
            "x" => {
                if let Some(&idx) = indices.get(picker.choice) {
                    let before_layout = self.review_layout();
                    let c = &mut self.reviews[idx];
                    c.status = if c.status == CommentStatus::Resolved {
                        CommentStatus::Open
                    } else {
                        CommentStatus::Resolved
                    };
                    c.updated_at = now_ms();
                    self.persist_reviews();
                    if self.review_layout() != before_layout {
                        self.relayout();
                    }
                }
            }
            "X" => {
                let before_layout = self.review_layout();
                let mut changed = 0usize;
                let ts = now_ms();
                for c in &mut self.reviews {
                    if c.status == CommentStatus::Outdated {
                        c.status = CommentStatus::Resolved;
                        c.updated_at = ts;
                        changed += 1;
                    }
                }
                if changed > 0 {
                    self.status = format!("Resolved {changed} outdated");
                    self.persist_reviews();
                    if self.review_layout() != before_layout {
                        self.relayout();
                    }
                }
            }
            "d" => {
                if let Some(&idx) = indices.get(picker.choice) {
                    let before_layout = self.review_layout();
                    self.reviews.remove(idx);
                    self.status = "Comment deleted".into();
                    self.persist_reviews();
                    if self.review_layout() != before_layout {
                        self.relayout();
                    }
                }
            }
            "y" => {
                return self.export_reviews_copy();
            }
            _ => {}
        }
        if matches!(key, "x" | "X" | "d") {
            self.ensure_visible();
        }
        let next_len = self.review_picker_indices(picker.filter).len();
        picker.choice = picker.choice.min(next_len.saturating_sub(1));
        self.overlay = Some(Overlay::Reviews(picker));
        Action::None
    }

    fn focus_review(&mut self, idx: usize) {
        self.jump_to_source(self.reviews[idx].anchor.source_start, true);
        let anchor = &self.reviews[idx].anchor;
        let Some(row) = self.anchor_visual_row(anchor) else {
            return;
        };
        if let Some((byte, _)) = anchor.byte_range {
            let mut col = 0;
            for glyph in &self.lines[row].content {
                if glyph.copy_range().is_some_and(|r| r.contains(&byte)) {
                    self.viewport_state.curswant = Some(col);
                    break;
                }
                col += glyph.width();
            }
        }
        self.move_to(row);
    }

    pub(super) fn jump_review(&mut self, forward: bool) {
        let indices = self.review_picker_indices(ReviewFilter::Active);
        if indices.is_empty() {
            self.status = "No open comments".into();
            return;
        }
        let glyph = self.glyph_at_cursor();
        let current = (
            glyph
                .map(Glyph::source)
                .filter(|&source| source > 0)
                .unwrap_or_else(|| self.source_line()),
            glyph.and_then(Glyph::copy_range).map_or(0, |r| r.start),
        );
        let position = |idx: usize| {
            let anchor = &self.reviews[idx].anchor;
            (
                anchor.source_start,
                anchor.byte_range.map_or(0, |(start, _)| start),
            )
        };
        let ordered = indices;
        let target = if forward {
            ordered
                .iter()
                .copied()
                .find(|&i| position(i) > current)
                .unwrap_or(ordered[0])
        } else {
            ordered
                .iter()
                .copied()
                .rfind(|&i| position(i) < current)
                .unwrap_or(ordered[ordered.len() - 1])
        };
        self.focus_review(target);
    }

    pub(super) fn export_reviews_copy(&mut self) -> Action {
        let display = self
            .requested_path
            .as_deref()
            .or(self.path.as_deref())
            .map(|p| self.display_path(p).to_string())
            .unwrap_or_else(|| "document.md".into());
        if let Some(md) = format_export_markdown(&display, &self.reviews, false) {
            let count = self
                .reviews
                .iter()
                .filter(|c| c.status == CommentStatus::Open)
                .count();
            self.status = format!(
                "Copied {count} {}",
                if count == 1 { "comment" } else { "comments" }
            );
            Action::Copy(md)
        } else {
            let outdated = self
                .reviews
                .iter()
                .filter(|c| c.status == CommentStatus::Outdated)
                .count();
            self.status = if outdated > 0 {
                format!("0 open comments ({outdated} outdated in gr)")
            } else {
                "No open comments".into()
            };
            Action::None
        }
    }
}

fn glyph_byte_at(line: &layout::Line, col: usize) -> Option<(usize, usize)> {
    let mut x = 0;
    for g in &line.content {
        let w = g.width();
        if col < x + w || x + w == 0 {
            return g.copy_range().map(|r| (r.start, r.end));
        }
        x += w;
    }
    line.content
        .last()
        .and_then(Glyph::copy_range)
        .map(|r| (r.start, r.end))
}

fn selection_source_range(
    lines: &[layout::Line],
    selection: Selection,
) -> (RangeInclusive<usize>, RangeInclusive<usize>) {
    let lo = selection
        .anchor
        .row
        .min(selection.end.row)
        .min(lines.len().saturating_sub(1));
    let hi = selection
        .anchor
        .row
        .max(selection.end.row)
        .min(lines.len().saturating_sub(1));
    let mut min_src = lines[lo].source;
    let mut max_src = lines[lo].source;
    for line in &lines[lo..=hi] {
        if line.source > 0 {
            min_src = min_src.min(line.source);
            max_src = max_src.max(line.source);
        }
    }
    (min_src..=min_src, max_src..=max_src)
}

#[cfg(test)]
mod geometry_tests;
