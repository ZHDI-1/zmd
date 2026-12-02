use std::ops::RangeInclusive;

use unicode_segmentation::UnicodeSegmentation;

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

pub(super) fn wrap_plain(input: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut rows = Vec::new();
    for raw in input.lines() {
        if raw.is_empty() {
            rows.push(String::new());
            continue;
        }
        let mut cur = String::new();
        let mut w = 0;
        for g in raw.graphemes(true) {
            let gw = text::grapheme_width(g);
            if w > 0 && w + gw > width {
                rows.push(std::mem::take(&mut cur));
                w = 0;
            }
            cur.push_str(g);
            w += gw;
        }
        if !cur.is_empty() {
            rows.push(cur);
        }
    }
    if rows.is_empty() {
        rows.push(String::new());
    }
    rows
}

/// Height (in terminal rows) of a read-only Editorial Rail comment card.
/// Layout: 1 header row (`icon [kind]`) + up to 5 wrapped body rows.
pub(super) fn readonly_card_rows(comment: &ReviewComment, inner_width: usize) -> Vec<String> {
    let mut wrapped = wrap_plain(&comment.body, inner_width);
    if wrapped.len() > 5 {
        wrapped.truncate(5);
    }
    wrapped
}

impl App {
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
        if let Some((byte, _)) = anchor.byte_range
            && let Some(row) = self.wrapped_row(anchor.source_start, byte)
        {
            return Some(row);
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

    pub(super) fn active_reviews_on_visual_row(&self, visual_row: usize) -> Vec<&ReviewComment> {
        self.reviews
            .iter()
            .filter(|c| {
                c.status != CommentStatus::Resolved
                    && self.anchor_visual_row(&c.anchor) == Some(visual_row)
            })
            .collect()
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
        if let Some((_, rail_w)) = self.review_rail_rect_with_comment(comment_open) {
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
    pub(super) fn comment_editor_visible_rows(&self, modal: &CommentModal, inner_w: usize) -> usize {
        let (_, max_h) = self.comment_editor_dims_for(&modal.anchor, true);
        let (wrapped, _, _) = modal.editor.visual_lines(inner_w);
        wrapped.len().max(2).min(max_h)
    }

    pub(super) fn inline_extra_rows_after(&self, visual_row: usize) -> usize {
        if self.review_rail_rect().is_some() || self.view != View::Document {
            return 0;
        }
        let mut extra = 0usize;
        let frame = self.narrow_inline_frame(visual_row);
        let inner_w = frame.width.saturating_sub(4).max(12);
        let mut cards = 0usize;
        let editing_id = if let Some(Overlay::Comment(modal)) = &self.overlay {
            if self.anchor_visual_row(&modal.anchor) == Some(visual_row) {
                let body_h = self.comment_editor_visible_rows(modal, inner_w);
                let hint_h = usize::from(!self.comment_hint_dismissed);
                extra += frame.space_above + 1 + body_h + hint_h + 1;
                cards += 1;
            }
            modal.editing_id.as_deref()
        } else {
            None
        };
        if self.reviews_expanded {
            for comment in self.active_reviews_on_visual_row(visual_row) {
                if editing_id == Some(comment.id.as_str()) {
                    continue;
                }
                let body_rows = readonly_card_rows(comment, inner_w).len();
                extra += frame.space_above + 1 + body_rows + 1;
                cards += 1;
            }
        }
        if cards > 0 {
            extra += frame.space_below;
        }
        extra
    }

    pub(super) fn inline_extra_rows_in(&self, start: usize, end_exclusive: usize) -> usize {
        let mut total = 0;
        for row in start..end_exclusive.min(self.lines.len()) {
            total += self.inline_extra_rows_after(row);
        }
        total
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
            .find(|c| {
                c.status != CommentStatus::Resolved
                    && (self.anchor_visual_row(&c.anchor) == Some(cur_row)
                        || c.anchor.source_start == source)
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
        let byte_range = glyph_byte_at(&self.lines[lo_row], lo_col);
        let anchor = build_anchor(&self.doc, *start.start(), *end.end(), quote, byte_range);
        self.open_comment_modal(None, anchor, String::new(), CommentKind::Comment);
    }

    fn open_comment_modal(
        &mut self,
        editing_id: Option<String>,
        anchor: CommentAnchor,
        body: String,
        kind: CommentKind,
    ) {
        let before_reserve = self.review_rail_reserve();
        let editor = CommentEditor::new(body, kind, self.config.comment_editor_mode);
        self.overlay = Some(Overlay::Comment(CommentModal {
            editing_id,
            anchor: anchor.clone(),
            editor,
        }));
        if self.review_rail_reserve() != before_reserve {
            self.relayout();
        }
        // In narrow pane, ensure there is vertical room right below the annotated row for the inline editor.
        if self.review_rail_rect().is_none()
            && let Some(row) = self.anchor_visual_row(&anchor)
        {
            let needed = 7;
            let body_h = self.body_height();
            if row < self.top {
                self.top = row;
            } else if row.saturating_sub(self.top) + needed > body_h {
                self.top = (row + needed)
                    .saturating_sub(body_h)
                    .min(row)
                    .min(self.max_top());
            }
        }
    }

    fn finish_comment_modal(&mut self, before_reserve: usize) {
        if self.review_rail_reserve() != before_reserve {
            self.relayout();
        }
    }

    pub(super) fn comment_modal_key(&mut self, mut modal: CommentModal, key: &str) -> Action {
        // `handle_key` has already taken `self.overlay` before dispatching here, so query
        // the pre-key reserve and editor dimensions with `comment_open = true`.
        let before_reserve = self.review_rail_reserve_with_comment(true);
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
                Action::None
            }
            EditorOutcome::DismissHint => {
                self.comment_hint_dismissed = true;
                self.positions.dismiss_comment_hint();
                self.overlay = Some(Overlay::Comment(modal));
                Action::None
            }
            EditorOutcome::Cancel => {
                self.status.clear();
                self.finish_comment_modal(before_reserve);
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
                        self.persist_reviews();
                        self.status = "Comment deleted".into();
                    }
                    self.finish_comment_modal(before_reserve);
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
                self.persist_reviews();
                self.finish_comment_modal(before_reserve);
                Action::None
            }
        }
    }

    pub(super) fn paste_into_overlay(&mut self, pasted: &str) {
        let (inner_w, inner_h) = self.comment_editor_dims();
        if let Some(Overlay::Comment(modal)) = &mut self.overlay {
            modal.editor.paste(pasted);
            let (_, crow, _) = modal.editor.visual_lines(inner_w);
            modal.editor.ensure_scroll(crow, inner_h);
            if modal.editor.limit_hit {
                self.status = "5000 char limit reached".into();
            }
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
            (c.anchor.source_start, c.anchor.source_end, c.created_at)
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
                    let line = self.reviews[idx].anchor.source_start;
                    self.jump_to_source(line, true);
                    return Action::None;
                }
            }
            "e" => {
                if let Some(&idx) = indices.get(picker.choice) {
                    let c = self.reviews[idx].clone();
                    self.jump_to_source(c.anchor.source_start, true);
                    self.open_comment_modal(Some(c.id), c.anchor, c.body, c.kind);
                    return Action::None;
                }
            }
            "x" => {
                if let Some(&idx) = indices.get(picker.choice) {
                    let before_reserve = self.review_rail_reserve();
                    let c = &mut self.reviews[idx];
                    c.status = if c.status == CommentStatus::Resolved {
                        CommentStatus::Open
                    } else {
                        CommentStatus::Resolved
                    };
                    c.updated_at = now_ms();
                    self.persist_reviews();
                    if self.review_rail_reserve() != before_reserve {
                        self.relayout();
                    }
                }
            }
            "X" => {
                let before_reserve = self.review_rail_reserve();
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
                    self.persist_reviews();
                    self.status = format!("Resolved {changed} outdated");
                    if self.review_rail_reserve() != before_reserve {
                        self.relayout();
                    }
                }
            }
            "d" => {
                if let Some(&idx) = indices.get(picker.choice) {
                    let before_reserve = self.review_rail_reserve();
                    self.reviews.remove(idx);
                    self.persist_reviews();
                    self.status = "Comment deleted".into();
                    if self.review_rail_reserve() != before_reserve {
                        self.relayout();
                    }
                }
            }
            "y" => {
                return self.export_reviews_copy();
            }
            _ => {}
        }
        let next_len = self.review_picker_indices(picker.filter).len();
        picker.choice = picker.choice.min(next_len.saturating_sub(1));
        self.overlay = Some(Overlay::Reviews(picker));
        Action::None
    }

    pub(super) fn jump_review(&mut self, forward: bool) {
        let mut lines: Vec<usize> = self
            .reviews
            .iter()
            .filter(|c| c.status != CommentStatus::Resolved)
            .map(|c| c.anchor.source_start)
            .collect();
        lines.sort_unstable();
        lines.dedup();
        if lines.is_empty() {
            self.status = "No open comments".into();
            return;
        }
        let current = self.source_line();
        let target = if forward {
            lines
                .iter()
                .copied()
                .find(|&l| l > current)
                .unwrap_or(lines[0])
        } else {
            lines
                .iter()
                .copied()
                .rfind(|&l| l < current)
                .unwrap_or(*lines.last().unwrap())
        };
        self.jump_to_source(target, true);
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
