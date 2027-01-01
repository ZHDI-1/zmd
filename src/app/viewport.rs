//! Project document rows onto the terminal. Attachments consume screen cells but never
//! enter the document's copy, search, fold or motion indices. No terminal I/O here.
use std::{cell::OnceCell, collections::BTreeMap, ops::Range};

use super::{
    App, Overlay, PromptKind, View,
    review::{self, CommentModal},
};
use crate::{
    layout::{BlockFrame, LargeHeading, Line},
    review::{CommentStatus, ReviewComment},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub(super) struct VisualRow(pub usize);
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct ScreenRow(pub usize);
#[derive(Clone, Copy)]
pub(super) struct DocCol(pub usize);
#[derive(Clone, Copy)]
pub(super) struct ScreenCol(pub usize);

/// Shared by the hardware cursor, hint labels and mouse hit testing.
pub(super) struct ContentOrigin {
    x: ScreenCol,
    pan: DocCol,
}

impl ContentOrigin {
    pub fn new(line: &Line, left: usize, pan: usize) -> Self {
        let prefix = line.prefix.iter().map(|g| g.width()).sum::<usize>();
        Self {
            x: ScreenCol(left + line.x + prefix),
            pan: DocCol(pan),
        }
    }

    pub fn screen(&self, col: DocCol) -> ScreenCol {
        ScreenCol(self.x.0 + col.0.saturating_sub(self.pan.0))
    }

    pub fn document(&self, col: ScreenCol) -> DocCol {
        DocCol(col.0.saturating_sub(self.x.0) + self.pan.0)
    }
}

pub(super) struct PaneLayout {
    pub body: Range<usize>,
    pub footer: Option<usize>,
    pub left: usize,
    pub width: usize,
}

impl PaneLayout {
    fn new(
        height: usize,
        raw: bool,
        raw_footer: bool,
        dock: usize,
        left: usize,
        width: usize,
    ) -> Self {
        let start = usize::from(!raw && height > 1);
        let footer = (height > 2 && (!raw || raw_footer)).then(|| height - 1);
        let end = footer.unwrap_or(height).saturating_sub(dock).max(start + 1);
        Self {
            body: start..end,
            footer,
            left,
            width,
        }
    }
}

pub(super) enum InlineAttachment<'a> {
    Editor {
        modal: &'a CommentModal,
        height: usize,
    },
    Review {
        comment: &'a ReviewComment,
        lines: OnceCell<Vec<String>>,
        ellipsis: &'a str,
    },
}

impl InlineAttachment<'_> {
    pub fn body(&self, width: usize) -> &[String] {
        match self {
            Self::Review {
                comment,
                lines,
                ellipsis,
            } => lines.get_or_init(|| {
                review::readonly_card_rows(comment, width.saturating_sub(4).max(1), ellipsis)
            }),
            Self::Editor { .. } => &[],
        }
    }

    fn height(&self, width: usize) -> usize {
        match self {
            Self::Editor { height, .. } => *height,
            Self::Review { .. } => 2 + self.body(width).len(),
        }
    }
}

pub(super) struct AttachmentGroup<'a> {
    pub frame: BlockFrame,
    pub cards: Vec<InlineAttachment<'a>>,
}

impl AttachmentGroup<'_> {
    fn height(&self) -> usize {
        self.frame.space_below
            + self
                .cards
                .iter()
                .map(|item| self.frame.space_above + item.height(self.frame.width))
                .sum::<usize>()
    }
}

pub(super) struct Viewport<'a> {
    pub pane: PaneLayout,
    len: usize,
    // Only affected anchors occupy memory. Wrapping is lazy, even for long review lists.
    groups: BTreeMap<VisualRow, AttachmentGroup<'a>>,
    editor: Option<VisualRow>,
    markers: BTreeMap<VisualRow, (CommentStatus, usize)>,
    highlights: BTreeMap<usize, Vec<Range<usize>>>,
}

pub(super) struct DisplayRow {
    pub row: VisualRow,
    pub y: ScreenRow,
}

/// One entry per visible document line, with gaps where the attachment cards are.
pub(super) struct DisplayList {
    pub rows: Vec<DisplayRow>,
}

impl DisplayList {
    pub fn bottom(&self) -> usize {
        self.rows.last().map_or(0, |line| line.row.0 + 1)
    }

    pub fn screen_y(&self, index: usize) -> Option<usize> {
        let offset = index.checked_sub(self.rows.first()?.row.0)?;
        self.rows.get(offset).map(|line| line.y.0)
    }

    fn hit(&self, y: ScreenRow) -> Option<VisualRow> {
        self.rows
            .binary_search_by_key(&y.0, |line| line.y.0)
            .ok()
            .map(|idx| self.rows[idx].row)
    }

    fn fraction(&self, fraction: usize) -> Option<VisualRow> {
        let first = self.rows.first()?.y.0;
        let last = self.rows.last()?.y.0;
        let target = first + (last - first) * fraction / 2;
        self.rows
            .iter()
            .min_by_key(|line| line.y.0.abs_diff(target))
            .map(|line| line.row)
    }
}

impl<'a> Viewport<'a> {
    fn new(pane: PaneLayout, len: usize) -> Self {
        Self {
            pane,
            len,
            groups: BTreeMap::new(),
            editor: None,
            markers: BTreeMap::new(),
            highlights: BTreeMap::new(),
        }
    }

    pub fn marker(&self, row: VisualRow) -> Option<(CommentStatus, usize)> {
        self.markers.get(&row).copied()
    }

    pub fn highlights(&self, line: &Line) -> &[Range<usize>] {
        if let crate::layout::CopyLine::Text { logical, .. } = &line.copy
            && let Some(ranges) = self.highlights.get(logical)
        {
            return ranges;
        }
        &[]
    }

    fn attach(&mut self, row: VisualRow, frame: BlockFrame, item: InlineAttachment<'a>) {
        if matches!(&item, InlineAttachment::Editor { .. }) {
            self.editor = Some(row);
        }
        self.groups
            .entry(row)
            .or_insert_with(|| AttachmentGroup {
                frame,
                cards: Vec::new(),
            })
            .cards
            .push(item);
    }

    fn height(&self, row: VisualRow) -> usize {
        1 + self.groups.get(&row).map_or(0, AttachmentGroup::height)
    }

    fn span(&self, start: usize, end: usize) -> usize {
        let end = end.min(self.len);
        let start = start.min(end);
        end - start
            + self
                .groups
                .range(VisualRow(start)..VisualRow(end))
                .map(|(_, group)| group.height())
                .sum::<usize>()
    }

    /// Walk backwards by screen cells, never leaving the top inside a card.
    fn retreat(&self, row: usize, mut budget: usize) -> usize {
        let mut next = row;
        for (anchor, group) in self.groups.range(..VisualRow(row)).rev() {
            let gap = next - anchor.0 - 1;
            if gap >= budget {
                break;
            }
            let cost = gap + 1 + group.height();
            if cost > budget {
                return anchor.0 + 1;
            }
            next = anchor.0;
            budget -= cost;
        }
        next.saturating_sub(budget)
    }

    fn max_top(&self) -> usize {
        self.retreat(self.len, self.pane.body.len())
            .min(self.len.saturating_sub(1))
    }

    fn top(&self, previous: usize, cursor: usize, scrolloff: usize) -> usize {
        let height = self.pane.body.len();
        let margin = scrolloff.min((height - 1) / 2);
        let (row, space_after, space_before) = if let Some(anchor) = self.editor {
            let group = &self.groups[&anchor];
            let needed = group.frame.space_above + group.cards[0].height(group.frame.width);
            (anchor.0, needed, 0)
        } else {
            (cursor, margin, margin)
        };
        let earliest = self.retreat(row, (height - 1).saturating_sub(space_after));
        let latest = self.retreat(row, space_before);
        previous.clamp(earliest, latest).min(self.max_top())
    }

    pub fn project(&self, top: usize) -> DisplayList {
        let mut y = self.pane.body.start;
        let mut rows = Vec::with_capacity(self.pane.body.len().min(self.len.saturating_sub(top)));
        for row in top..self.len {
            if y >= self.pane.body.end {
                break;
            }
            let row = VisualRow(row);
            rows.push(DisplayRow {
                row,
                y: ScreenRow(y),
            });
            y += self.height(row);
        }
        DisplayList { rows }
    }

    pub fn cards_after(
        &self,
        line: &DisplayRow,
    ) -> impl Iterator<Item = (ScreenRow, BlockFrame, &InlineAttachment<'a>)> {
        let mut y = line.y.0 + 1;
        self.groups
            .get(&line.row)
            .into_iter()
            .flat_map(|group| group.cards.iter().map(move |card| (group.frame, card)))
            .map(move |(frame, card)| {
                let start = y + frame.space_above;
                y = start + card.height(frame.width);
                (ScreenRow(start), frame, card)
            })
            .take_while(|(start, _, _)| start.0 < self.pane.body.end)
    }
}

impl App {
    fn pane_layout(&self) -> PaneLayout {
        let raw = matches!(self.view, View::Raw(_));
        let raw_footer = raw
            && (self.document.pending_reload.is_some()
                || matches!(&self.overlay, Some(Overlay::Prompt(prompt)) if matches!(prompt.kind, PromptKind::Search(_))));
        PaneLayout::new(
            self.height,
            raw,
            raw_footer,
            self.trace_dock_height(),
            self.sidebar_width(),
            self.pane_width(),
        )
    }

    pub(super) fn body_height(&self) -> usize {
        self.pane_layout().body.len()
    }

    pub(super) fn viewport(&self) -> Viewport<'_> {
        self.project_reviews(false)
    }

    pub(super) fn frame_viewport(&self) -> Viewport<'_> {
        self.project_reviews(true)
    }

    fn project_reviews(&self, markers: bool) -> Viewport<'_> {
        let mut view = Viewport::new(self.pane_layout(), self.lines.len());
        let inline = self.view == View::Document && self.review_rail_width() == 0;
        if !inline && !markers {
            return view;
        }
        let anchor_row = |index: usize| {
            // An OSC 66 title occupies two physical rows. Keep the pair contiguous.
            let second = matches!(
                self.lines.get(index).and_then(|line| line.large),
                Some(LargeHeading::First(_))
            ) && matches!(
                self.lines.get(index + 1).and_then(|line| line.large),
                Some(LargeHeading::Second(_))
            );
            VisualRow(index + usize::from(second))
        };
        let editing_id = if inline && let Some(Overlay::Comment(modal)) = &self.overlay {
            let row = anchor_row(
                self.anchor_visual_row(&modal.anchor)
                    .unwrap_or(self.cursor.row),
            );
            let frame = self.narrow_inline_frame(row.0);
            let body =
                self.comment_editor_visible_rows(modal, frame.width.saturating_sub(4).max(1));
            let height = 2 + body + usize::from(!self.comment_hint_dismissed);
            view.attach(row, frame, InlineAttachment::Editor { modal, height });
            modal.editing_id.as_deref()
        } else {
            None
        };
        if markers || (inline && self.reviews_expanded) {
            for comment in &self.reviews {
                if comment.status == CommentStatus::Resolved {
                    continue;
                }
                if let Some(index) = self.anchor_visual_row(&comment.anchor) {
                    if markers {
                        view.markers
                            .entry(VisualRow(index))
                            .and_modify(|(status, count)| {
                                *count += 1;
                                if comment.status == CommentStatus::Outdated {
                                    *status = comment.status;
                                }
                            })
                            .or_insert((comment.status, 1));
                        if self.reviews_expanded
                            && comment.status == CommentStatus::Open
                            && comment.anchor.selection
                            && let Some((start, end)) = comment.anchor.byte_range
                            && let crate::layout::CopyLine::Text { logical, .. } =
                                &self.lines[index].copy
                        {
                            view.highlights
                                .entry(*logical)
                                .or_default()
                                .push(start..end);
                        }
                    }
                    if !inline || !self.reviews_expanded || editing_id == Some(comment.id.as_str())
                    {
                        continue;
                    }
                    let row = anchor_row(index);
                    let frame = self.narrow_inline_frame(row.0);
                    if frame.width >= 8 {
                        view.attach(
                            row,
                            frame,
                            InlineAttachment::Review {
                                comment,
                                lines: OnceCell::new(),
                                ellipsis: &self.icons.typo.ellipsis,
                            },
                        );
                    }
                }
            }
        }
        view
    }

    pub(super) fn display_height(&self, start: usize, end_exclusive: usize) -> usize {
        self.viewport().span(start, end_exclusive)
    }

    pub(super) fn top_for_offset(&self, row: usize, offset: usize) -> usize {
        let view = self.viewport();
        view.retreat(row, offset).min(view.max_top())
    }

    pub(super) fn max_top(&self) -> usize {
        self.viewport().max_top()
    }

    pub(super) fn ensure_visible(&mut self) {
        self.top = self.viewport().top(self.top, self.cursor.row, 0);
    }

    pub(super) fn follow(&mut self) {
        self.top = self
            .viewport()
            .top(self.top, self.cursor.row, self.config.scrolloff);
    }

    pub(super) fn screen_row(&mut self, fraction: usize) {
        let target = self.viewport().project(self.top).fraction(fraction);
        if let Some(row) = target {
            self.cursor.row = row.0;
            self.apply_vertical_column();
            self.query.index = None;
            // Moving onto a diagram can reserve a dock and shorten the body.
            self.ensure_visible();
        }
    }

    pub(super) fn hit_row(&self, y: usize) -> Option<usize> {
        self.viewport()
            .project(self.top)
            .hit(ScreenRow(y))
            .map(|row| row.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{app::ui, config::Config, navigation::Positions, terminal::Capabilities};

    fn reader(height: usize) -> App {
        App::new(
            "alpha\n\nbeta\n\ngamma\n\ndelta\n\nepsilon\n\nzeta\n\nlast".into(),
            None,
            None,
            Config::default(),
            Capabilities::default(),
            (48, height),
            Positions::new(None),
        )
    }

    fn with_comment(height: usize) -> App {
        let mut app = reader(height);
        for key in ["c", "a", "b", "c", "Ctrl-s", "g", "R"] {
            app.key(key);
        }
        assert_eq!(app.reviews.len(), 1);
        assert!(app.reviews_expanded);
        app
    }

    #[test]
    fn projected_rows_match_terminal_cursor_and_skip_cards_for_hits() {
        let mut app = with_comment(13);
        let before = app.lines.len();
        let display = app.viewport().project(0);
        let first = display.screen_y(0).unwrap();
        let next = display.screen_y(1).unwrap();
        assert!(next > first + 1);
        for y in (first + 1)..next {
            assert_eq!(app.hit_row(y), None);
        }
        assert_eq!(app.hit_row(next), Some(1));
        assert_eq!(app.hit_row(0), None);
        assert_eq!(app.hit_row(app.height - 1), None);
        app.key("L");
        assert_eq!(app.cursor.row + 1, display.bottom());
        for key in ["H", "M", "L", "Ctrl-e", "Ctrl-y", "G", "k", "j", "gg"] {
            if key == "gg" {
                app.key("g");
                app.key("g");
            } else {
                app.key(key);
            }
            let projected = app.viewport().project(app.top);
            let (_, (_, y)) = ui::frame(&app);
            assert_eq!(projected.screen_y(app.cursor.row), Some(y), "{key}");
            assert_eq!(app.hit_row(y), Some(app.cursor.row));
        }
        assert_eq!(app.lines.len(), before);
        app.resize(180, 13);
        assert!(app.review_rail_rect().is_some());
        assert_eq!(app.display_height(0, before), before);
        app.resize(48, 13);
        assert_eq!(app.display_height(0, 1), next - first);
    }

    #[test]
    fn expanding_a_card_cannot_hide_the_last_document_line() {
        let mut app = reader(10);
        app.start_search("epsilon");
        for key in [
            "c", "a", "Enter", "b", "Enter", "c", "Ctrl-s", "G", "g", "R",
        ] {
            app.key(key);
        }
        let last = app.lines.len() - 1;
        assert_eq!(app.cursor.row, last);
        assert!(app.top > app.lines.len().saturating_sub(app.body_height()));
        assert!(app.viewport().project(app.top).screen_y(last).is_some());
        for height in 1..=18 {
            app.resize(48, height);
            for row in (0..app.lines.len()).rev().chain(0..app.lines.len()) {
                app.move_to(row);
                let display = app.viewport().project(app.top);
                assert!(
                    display.screen_y(row).is_some(),
                    "row={row}, height={height}"
                );
                assert!(display.rows.iter().all(|line| line.y.0 < height));
            }
        }
    }

    #[test]
    fn editor_at_eof_grows_without_clipping_the_insertion_point() {
        let mut app = reader(13);
        app.key("G");
        app.key("c");
        for step in 0..12 {
            app.key("x");
            let viewport = app.frame_viewport();
            let display = viewport.project(app.top);
            let y = display.screen_y(app.cursor.row).unwrap();
            let (_, (_, cursor_y)) = ui::frame(&app);
            assert!(
                cursor_y > y && cursor_y < viewport.pane.body.end,
                "step {step}"
            );
            app.key("Enter");
        }
    }

    #[test]
    fn sparse_reverse_projection_agrees_with_forward_measurement() {
        let mut app = with_comment(20);
        let mut duplicate = app.reviews[0].clone();
        duplicate.id.push('2');
        app.reviews.push(duplicate);
        let view = app.viewport();
        assert!(view.span(0, 1) >= 9);
        for row in 0..=view.len {
            for budget in 0..=30 {
                let top = view.retreat(row, budget);
                assert!(view.span(top, row) <= budget);
                assert!(top == 0 || view.span(top - 1, row) > budget);
            }
        }
    }

    #[test]
    fn cell_offsets_round_trip_wide_prefixes_and_panning() {
        let mut line = Line {
            x: 4,
            ..Default::default()
        };
        line.decorate("中", crate::theme::Role::Text);
        line.prefix = std::mem::take(&mut line.content);
        let origin = ContentOrigin::new(&line, 17, 5);
        assert_eq!(origin.screen(DocCol(5)).0, 23);
        for col in 5..25 {
            assert_eq!(origin.document(origin.screen(DocCol(col))).0, col);
        }
        assert_eq!(origin.document(ScreenCol(0)).0, 5);
    }

    #[test]
    fn pane_reserves_footer_and_dock_without_losing_the_last_content_row() {
        for height in 1..=20 {
            for raw in [false, true] {
                for request_footer in [false, true] {
                    let pane = PaneLayout::new(height, raw, request_footer, 5, 0, 80);
                    assert!(!pane.body.is_empty());
                    assert!(pane.body.end <= pane.footer.unwrap_or(height));
                }
            }
        }
        assert_eq!(PaneLayout::new(24, true, true, 0, 0, 80).body, 0..23);
        assert_eq!(PaneLayout::new(24, false, false, 5, 0, 80).body, 1..18);
    }
}
