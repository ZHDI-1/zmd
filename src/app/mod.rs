mod ui;

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use crossterm::event::{
    self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind,
};
use unicode_segmentation::UnicodeSegmentation;

use crate::{
    config::{Alignment, Config, Frontmatter, Separators, TableStyle, Theme},
    document::{Anchor, Document, FoldId, FoldKind, FoldState, Kind},
    layout::{self, Cursor, HighlightCache, LayoutOptions, Line, Selection},
    navigation::{self, Destination, Hit, LiveReload, Position, Positions, Search},
    terminal::{self, Capabilities, ClipMode, Terminal},
    text::Target,
    theme::{Palette, THEMES},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum View {
    Document,
    Zoom(usize),
    Raw(usize),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PromptKind {
    Search(bool),
    Toc,
    Files,
}

struct Prompt {
    kind: PromptKind,
    input: String,
    choice: usize,
    origin: Place,
    previous_query: String,
    previous_back: bool,
}

enum Overlay {
    Prompt(Prompt),
    Hint {
        links: Vec<(usize, usize, Target)>,
        copies: Vec<(usize, usize, usize)>,
    },
    Preview {
        title: String,
        body: String,
        offset: usize,
    },
    Help(usize),
}

#[derive(Clone, Default)]
struct Query {
    input: String,
    pattern: Option<std::sync::Arc<Search>>,
    hits: Vec<Hit>,
    backward: bool,
    index: Option<usize>,
    visual_ranges: HashMap<usize, Vec<std::ops::Range<usize>>>,
}

#[derive(Clone)]
struct Location {
    path: Option<PathBuf>,
    anchor: Anchor,
}

#[derive(Clone)]
struct Place {
    location: Location,
    cursor: Cursor,
    top: usize,
    wrapped_byte: Option<usize>,
}

struct TableYank {
    deadline: Instant,
    markdown: String,
    tsv: String,
}

#[derive(Clone, Copy)]
enum PrefixKey {
    Go,
    Fold,
    Next,
    Previous,
    Mark,
    Recall,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    None,
    Quit,
    Copy(String),
    Editor(PathBuf, usize, bool),
    Open(String),
    OpenFile(PathBuf),
}

pub struct App {
    pub config: Config,
    pub doc: Document,
    pub folds: FoldState,
    pub lines: Vec<Line>,
    pub cursor: Cursor,
    pub top: usize,
    pub path: Option<PathBuf>,
    stdin: Option<(String, Position)>,
    root: Option<PathBuf>,
    files: Vec<PathBuf>,
    positions: Positions,
    marks: BTreeMap<char, Anchor>,
    watch: Option<LiveReload>,
    previous: Vec<Location>,
    next: Vec<Location>,
    view: View,
    document_place: Option<Place>,
    syntax: HighlightCache,
    source_blocks: HashSet<usize>,
    pan: HashMap<usize, usize>,
    capabilities: Capabilities,
    theme: Theme,
    theme_overridden: bool,
    palette: Palette,
    width: usize,
    height: usize,
    sidebar: bool,
    focus: bool,
    status: String,
    query: Query,
    visual: Option<(Cursor, bool)>,
    overlay: Option<Overlay>,
    prefix: Option<PrefixKey>,
    pending_y: Option<TableYank>,
    table_zoom_at: Option<Instant>,
    key_pending: Vec<String>,
}

impl App {
    pub fn new(
        source: String,
        path: Option<PathBuf>,
        root: Option<PathBuf>,
        config: Config,
        capabilities: Capabilities,
        dimensions: (usize, usize),
        positions: Positions,
    ) -> Self {
        let theme = config.theme;
        let path = path.map(|path| navigation::canonical_path(&path));
        let stdin = path
            .is_none()
            .then(|| (source.clone(), Position::default()));
        let files = root.as_deref().map(navigation::files).unwrap_or_default();
        let mut app = Self {
            doc: Document::parse(source),
            config,
            folds: FoldState::default(),
            lines: Vec::new(),
            cursor: Cursor::default(),
            top: 0,
            path,
            stdin,
            root,
            files,
            positions,
            marks: BTreeMap::new(),
            watch: None,
            previous: Vec::new(),
            next: Vec::new(),
            view: View::Document,
            document_place: None,
            syntax: HighlightCache::default(),
            source_blocks: HashSet::new(),
            pan: HashMap::new(),
            capabilities,
            theme,
            theme_overridden: false,
            palette: Palette::new(theme, capabilities.light),
            width: dimensions.0.max(1),
            height: dimensions.1.max(1),
            sidebar: false,
            focus: false,
            status: String::new(),
            query: Query::default(),
            visual: None,
            overlay: None,
            prefix: None,
            pending_y: None,
            table_zoom_at: None,
            key_pending: Vec::new(),
        };
        app.load_position();
        app.watch();
        app
    }

    fn load_position(&mut self) {
        let position = if let Some(path) = self.path.as_deref() {
            self.positions.get(path)
        } else {
            self.stdin
                .as_ref()
                .map(|(_, position)| position.clone())
                .unwrap_or_default()
        };
        self.theme = position.theme.unwrap_or(self.config.theme);
        if self.theme_overridden {
            self.theme = self.config.theme;
        }
        self.palette = Palette::new(self.theme, self.capabilities.light);
        self.folds = FoldState(position.folds.into_iter().collect());
        self.marks = position.marks;
        self.rebuild();
        let source = self.doc.resolve(&position.anchor);
        self.cursor.row = layout::closest(&self.lines, source);
        self.normal_column();
        self.follow();
    }

    pub fn override_theme(&mut self, theme: Theme) {
        self.theme_overridden = true;
        self.config.theme = theme;
        self.set_theme(theme);
    }

    fn watch(&mut self) {
        self.watch = None;
        if self.config.live_reload
            && let Some(path) = &self.path
        {
            match LiveReload::new(path, &self.doc.source) {
                Ok(watch) => self.watch = Some(watch),
                Err(error) => self.status = format!("Live reload: {error}"),
            }
        }
    }

    pub fn save(&mut self) -> io::Result<()> {
        self.record();
        self.positions.save()
    }

    fn record(&mut self) {
        let place = self
            .document_place
            .as_ref()
            .map_or_else(|| self.location(), |place| place.location.clone());
        let position = Position {
            anchor: place.anchor,
            folds: Vec::new(),
            marks: self.marks.clone(),
            theme: Some(self.theme),
        }
        .with_folds(&self.folds);
        if let Some(path) = &self.path {
            self.positions.record(path, position);
        } else if let Some((_, saved)) = &mut self.stdin {
            *saved = position;
        }
    }

    pub fn active_line(&self) -> &Line {
        &self.lines[self.cursor.row]
    }

    fn current_block(&self) -> Option<usize> {
        self.active_line().block
    }

    fn current_kind(&self) -> Option<&Kind> {
        self.current_block().map(|id| &self.doc.blocks[id].kind)
    }

    pub fn source_line(&self) -> usize {
        self.active_line().source
    }

    fn location(&self) -> Location {
        let line = self.active_line();
        Location {
            path: self.path.clone(),
            anchor: self.doc.anchor(line.source, line.section),
        }
    }

    fn place(&self) -> Place {
        let wrapped_byte = match &self.active_line().copy {
            layout::CopyLine::Text { bytes, .. } => Some(bytes.start),
            _ => None,
        };
        Place {
            location: self.location(),
            cursor: self.cursor,
            top: self.top,
            wrapped_byte,
        }
    }

    fn selection(&self) -> Option<Selection> {
        let (anchor, linewise) = self.visual?;
        Some(Selection {
            anchor,
            end: self.cursor,
            linewise,
        })
    }

    fn width_for_document(&self) -> usize {
        self.width
            .saturating_sub(self.sidebar_width() + usize::from(self.width >= 8))
    }

    fn sidebar_width(&self) -> usize {
        if self.sidebar && self.width >= 85 && self.view == View::Document {
            (self.width * 23 / 100).clamp(19, 34)
        } else {
            0
        }
    }

    fn body_height(&self) -> usize {
        if matches!(self.view, View::Raw(_)) {
            self.height
        } else {
            self.height.saturating_sub(2).max(1)
        }
    }

    fn rebuild(&mut self) {
        self.lines = layout::build(
            &self.doc,
            &self.folds,
            LayoutOptions {
                config: &self.config,
                width: if matches!(self.view, View::Raw(_)) {
                    self.width
                } else {
                    self.width_for_document()
                },
                osc66: self.capabilities.osc66,
                light: self.palette.light,
                source_blocks: &self.source_blocks,
                zoom: if let View::Zoom(id) = self.view {
                    Some(id)
                } else {
                    None
                },
                raw: if let View::Raw(id) = self.view {
                    Some(id)
                } else {
                    None
                },
            },
            &mut self.syntax,
        );
        self.cursor.row = self.cursor.row.min(self.lines.len() - 1);
        self.top = self.top.min(self.max_top());
        self.index_visual_search();
    }

    fn relayout(&mut self) {
        let place = self.place();
        self.visual = None;
        self.rebuild();
        self.reposition_place(place.location.anchor.source, &place);
    }

    fn reposition(&mut self, source: usize, offset: usize) {
        self.cursor.row = layout::closest(&self.lines, source);
        self.position_row(offset);
    }

    fn reposition_place(&mut self, source: usize, place: &Place) {
        self.cursor.row = place.wrapped_byte.and_then(|byte| self.lines.iter().position(|line| {
            line.source == source && matches!(&line.copy,
                layout::CopyLine::Text { bytes, .. } if bytes.contains(&byte) || bytes.start == byte)
        })).unwrap_or_else(|| layout::closest(&self.lines, source));
        self.position_row(place.cursor.row.saturating_sub(place.top));
    }

    fn position_row(&mut self, offset: usize) {
        self.top = self.cursor.row.saturating_sub(offset).min(self.max_top());
        self.normal_column();
        self.ensure_visible();
    }

    pub fn resize(&mut self, width: usize, height: usize) {
        self.width = width.max(1);
        self.height = height.max(1);
        self.relayout();
    }

    pub fn reload(&mut self, source: String) -> bool {
        if self.doc.source == source {
            return false;
        }
        let place = self.document_place.take().unwrap_or_else(|| self.place());
        let old = std::mem::replace(&mut self.doc, Document::parse(source));
        let old_source_modes: HashSet<_> = self
            .source_blocks
            .iter()
            .filter_map(|&block| {
                let block = old.blocks.get(block)?;
                Some((
                    old.anchor(block.source, block.section),
                    block.kind.snippet()?,
                ))
            })
            .map(|(anchor, code)| (self.doc.resolve(&anchor), code))
            .collect();
        self.source_blocks = self
            .doc
            .blocks
            .iter()
            .enumerate()
            .filter_map(|(id, b)| {
                (b.kind
                    .snippet()
                    .is_some_and(|code| old_source_modes.contains(&(b.source, code))))
                .then_some(id)
            })
            .collect();
        self.pan.clear();
        self.view = View::Document;
        self.visual = None;
        self.table_zoom_at = None;
        self.overlay = None;
        if let Some(watch) = &mut self.watch {
            watch.accept(self.doc.source.clone());
        }
        self.rebuild();
        self.reposition_place(self.doc.resolve(&place.location.anchor), &place);
        self.refresh_search();
        self.status = "Reloaded".into();
        true
    }

    fn background(&mut self) -> (bool, Action) {
        let mut changed = false;
        if let Some(watch) = &mut self.watch {
            match watch.changed(Instant::now()) {
                Ok(Some(source)) => changed = self.reload(source),
                Err(error) => {
                    self.status = format!("Reload: {error}");
                    changed = true;
                }
                _ => (),
            }
        }
        let now = Instant::now();
        if self.table_zoom_at.is_some_and(|time| now >= time) {
            self.table_zoom_at = None;
            self.prefix = None;
            self.open_view(false);
            changed = true;
        }
        if self
            .pending_y
            .as_ref()
            .is_some_and(|yank| now >= yank.deadline)
        {
            return (true, Action::Copy(self.pending_y.take().unwrap().markdown));
        }
        (changed, Action::None)
    }

    fn max_top(&self) -> usize {
        self.lines.len().saturating_sub(self.body_height())
    }

    fn ensure_visible(&mut self) {
        let height = self.body_height();
        if self.cursor.row < self.top {
            self.top = self.cursor.row;
        }
        if self.cursor.row >= self.top + height {
            self.top = self.cursor.row.saturating_sub(height - 1);
        }
        self.top = self.top.min(self.max_top());
    }

    fn follow(&mut self) {
        let height = self.body_height();
        let scrolloff = self.config.scrolloff.min(height.saturating_sub(1) / 2);
        if self.cursor.row < self.top + scrolloff {
            self.top = self.cursor.row.saturating_sub(scrolloff);
        } else if self.cursor.row >= self.top + height - scrolloff {
            self.top = self.cursor.row + scrolloff + 1 - height;
        }
        self.top = self.top.min(self.max_top());
    }

    fn normal_column(&mut self) {
        let line = self.active_line();
        self.cursor.col = line
            .content_start()
            .saturating_sub(line.x + line.prefix.iter().map(|g| g.width).sum::<usize>())
            .min(line.content_width().saturating_sub(1));
    }

    fn fix_column(&mut self) {
        let mut at = 0;
        let mut best = 0;
        for glyph in &self.active_line().content {
            if at <= self.cursor.col && glyph.width > 0 {
                best = at;
            }
            if at > self.cursor.col {
                break;
            }
            at += glyph.width;
        }
        self.cursor.col = best;
    }

    fn move_to(&mut self, row: usize) {
        self.cursor.row = row.min(self.lines.len() - 1);
        if self.visual.is_none() {
            self.normal_column();
        } else {
            self.fix_column();
        }
        self.query.index = None;
        self.follow();
    }

    fn move_by(&mut self, delta: isize) {
        self.move_to(self.cursor.row.saturating_add_signed(delta));
    }

    fn scroll(&mut self, delta: isize) {
        self.top = self.top.saturating_add_signed(delta).min(self.max_top());
        let end = self.top + self.body_height() - 1;
        if self.cursor.row < self.top || self.cursor.row > end {
            self.cursor.row = self
                .cursor
                .row
                .clamp(self.top, end)
                .min(self.lines.len() - 1);
            if self.visual.is_none() {
                self.normal_column();
            } else {
                self.fix_column();
            }
            self.query.index = None;
        }
    }

    fn screen_position(&mut self, fraction: usize) {
        let offset = self.body_height().saturating_sub(1) * fraction / 2;
        self.top = self.cursor.row.saturating_sub(offset).min(self.max_top());
    }

    fn screen_row(&mut self, fraction: usize) {
        let visible = self
            .body_height()
            .min(self.lines.len().saturating_sub(self.top));
        self.cursor.row = self.top + visible.saturating_sub(1) * fraction / 2;
        if self.visual.is_none() {
            self.normal_column();
        } else {
            self.fix_column();
        }
        self.query.index = None;
    }

    fn move_column(&mut self, right: bool) {
        let mut edges = Vec::new();
        let mut col = 0;
        for glyph in &self.active_line().content {
            if glyph.width > 0 {
                edges.push(col);
            }
            col += glyph.width;
        }
        if let Some(next) = if right {
            edges.into_iter().find(|&col| col > self.cursor.col)
        } else {
            edges.into_iter().rfind(|&col| col < self.cursor.col)
        } {
            self.cursor.col = next;
        } else if self.visual.is_some() {
            let next = if right {
                (self.cursor.row + 1).min(self.lines.len() - 1)
            } else {
                self.cursor.row.saturating_sub(1)
            };
            if next != self.cursor.row {
                self.move_to(next);
                self.cursor.col = if right {
                    0
                } else {
                    self.active_line().content_width().saturating_sub(1)
                };
                self.fix_column();
            }
        }
        self.query.index = None;
    }

    fn word_step(&mut self, forward: bool) {
        let row = self.cursor.row;
        let count = self.lines.len();
        for step in 0..count {
            let Some(i) = (if forward {
                row.checked_add(step).filter(|&i| i < count)
            } else {
                row.checked_sub(step)
            }) else {
                break;
            };
            let words = layout::word_starts(&self.lines[i]);
            let col = self.cursor.col;
            let found = if forward {
                words.into_iter().find(|&start| step > 0 || start > col)
            } else {
                words.into_iter().rfind(|&start| step > 0 || start < col)
            };
            if let Some(column) = found {
                self.move_to(i);
                self.cursor.col = column;
                return;
            }
        }
    }

    fn paragraph(&mut self, forward: bool) {
        let row = self.cursor.row;
        let block = self.active_line().block;
        let next = if forward {
            (row + 1..self.lines.len())
                .find(|&i| self.lines[i].block.is_some() && self.lines[i].block != block)
                .unwrap_or(self.lines.len() - 1)
        } else {
            let at = (0..row)
                .rfind(|&i| self.lines[i].block.is_some() && self.lines[i].block != block)
                .unwrap_or(0);
            let prior = self.lines[at].block;
            (0..at)
                .rev()
                .take_while(|&i| self.lines[i].block == prior)
                .last()
                .unwrap_or(at)
        };
        self.move_to(next);
    }

    fn pan(&mut self, right: bool) {
        let Some(id) = self.current_block() else {
            return;
        };
        let width = self
            .lines
            .iter()
            .filter(|line| line.block == Some(id))
            .map(|line| {
                line.content_width().saturating_sub(
                    line.width
                        .saturating_sub(line.prefix.iter().map(|g| g.width).sum::<usize>()),
                )
            })
            .max()
            .unwrap_or(0);
        let pan = self.pan.entry(id).or_default();
        let step = if matches!(self.view, View::Zoom(_)) {
            1
        } else {
            4
        };
        *pan = if right {
            pan.saturating_add(step).min(width)
        } else {
            pan.saturating_sub(step)
        };
        if self.visual.is_none() {
            self.normal_column();
        }
    }

    fn can_pan(&self) -> bool {
        match self.current_kind() {
            Some(Kind::Code { .. } | Kind::Diagram { .. } | Kind::Math { .. }) => {
                !self.config.code_wrap || matches!(self.view, View::Raw(_))
            }
            Some(Kind::Table(_)) => true,
            _ => false,
        }
    }

    fn open_view(&mut self, raw: bool) {
        let Some(id) = self.current_block() else {
            return;
        };
        let source = self.source_line();
        if self.view != View::Document {
            return;
        }
        self.document_place = Some(self.place());
        self.view = if raw { View::Raw(id) } else { View::Zoom(id) };
        self.visual = None;
        self.rebuild();
        self.reposition(source, 0);
    }

    fn close_view(&mut self) {
        if let Some(place) = self.document_place.take() {
            self.view = View::Document;
            self.visual = None;
            self.rebuild();
            self.restore_place(&place);
        }
    }

    fn restore_place(&mut self, place: &Place) {
        if self
            .lines
            .get(place.cursor.row)
            .is_some_and(|line| line.source == place.location.anchor.source)
        {
            self.cursor = place.cursor;
            self.top = place.top.min(self.max_top());
            self.fix_column();
            self.ensure_visible();
        } else {
            self.reposition_place(self.doc.resolve(&place.location.anchor), place);
        }
    }

    fn fold_closed(&self, id: FoldId) -> bool {
        let fold = &self.doc.folds[id];
        self.folds.0.get(&fold.key).copied().unwrap_or_else(|| {
            if fold.kind == FoldKind::Frontmatter {
                self.config.frontmatter == Frontmatter::Closed
            } else {
                fold.closed
            }
        })
    }

    fn fold_change(&mut self, action: &str) {
        let owner = self.active_line().fold;
        let active = self.source_line();
        let offset = self.cursor.row.saturating_sub(self.top);
        let mut chosen = None;
        let mut changed = false;
        for (id, fold) in self.doc.folds.iter().enumerate() {
            let closed = match action {
                "zM" => Some(true),
                "zR" => Some(false),
                "1" | "2" | "3" | "4" | "5" | "6" => {
                    let depth = action.as_bytes()[0] - b'0';
                    match fold.kind {
                        FoldKind::Heading(level) => Some(level > depth),
                        _ => None,
                    }
                }
                _ if Some(id) == owner => match action {
                    "za" => Some(!self.fold_closed(id)),
                    "zc" | "zC" => Some(true),
                    "zo" | "zO" => Some(false),
                    _ => None,
                },
                "zC" | "zO" if owner.is_some_and(|ancestor| self.doc.is_under(id, ancestor)) => {
                    Some(action == "zC")
                }
                _ => None,
            };
            if let Some(closed) = closed {
                if closed && fold.lines.contains(&active) && chosen.is_none() {
                    chosen = Some(*fold.lines.start());
                }
                self.folds.set(fold, closed);
                changed = true;
            }
        }
        if changed {
            self.visual = None;
            self.rebuild();
            self.reposition(chosen.unwrap_or(active), offset);
        }
    }

    fn unfold_to(&mut self, source: usize) {
        let ids: Vec<_> = self
            .doc
            .folds
            .iter()
            .enumerate()
            .filter(|(id, fold)| {
                *fold.lines.start() < source
                    && fold.lines.contains(&source)
                    && self.fold_closed(*id)
            })
            .map(|(id, _)| id)
            .collect();
        if ids.is_empty() {
            return;
        }
        for id in ids {
            self.folds.set(&self.doc.folds[id], false);
        }
        self.rebuild();
    }

    fn jump_to_source(&mut self, source: usize, record: bool) {
        if record && self.source_line() != source {
            self.push_history();
        }
        self.visual = None;
        self.unfold_to(source);
        self.move_to(layout::closest(&self.lines, source));
    }

    fn push_history(&mut self) {
        self.previous.push(self.location());
        self.next.clear();
    }

    fn history(&mut self, back: bool) {
        let current = self.location();
        let target = if back {
            self.previous.pop()
        } else {
            self.next.pop()
        };
        if let Some(target) = target {
            if self.path != target.path {
                let result = if let Some(path) = target.path.as_deref() {
                    self.open_document(path)
                } else if let Some((source, _)) = &self.stdin {
                    self.install_document(source.clone(), None);
                    Ok(())
                } else {
                    Err(io::Error::other("standard input is no longer available"))
                };
                if let Err(error) = result {
                    self.status = format!("History: {error}");
                    if back {
                        self.previous.push(target);
                    } else {
                        self.next.push(target);
                    }
                    return;
                }
            }
            if back {
                self.next.push(current);
            } else {
                self.previous.push(current);
            }
            self.jump_to_source(self.doc.resolve(&target.anchor), false);
        }
    }

    fn open_document(&mut self, path: &Path) -> io::Result<()> {
        let source = fs::read_to_string(path)?;
        self.install_document(source, Some(navigation::canonical_path(path)));
        Ok(())
    }

    fn install_document(&mut self, source: String, path: Option<PathBuf>) {
        self.record();
        self.path = path;
        self.doc = Document::parse(source);
        self.view = View::Document;
        self.document_place = None;
        self.source_blocks.clear();
        self.pan.clear();
        self.visual = None;
        self.overlay = None;
        self.cursor = Cursor::default();
        self.top = 0;
        self.load_position();
        self.watch();
        self.refresh_search();
    }

    fn section_jump(&mut self, forward: bool, same: bool) {
        let active = self.active_line().section;
        let source = self.source_line();
        let mut sections: Vec<_> = self.doc.sections.iter().enumerate().collect();
        if !forward {
            sections.reverse();
        }
        let target = sections.into_iter().find_map(|(id, section)| {
            let line = *self.doc.folds[section.fold].lines.start();
            let right_side = if forward {
                line > source
            } else {
                line < source
            };
            let peer = active.is_none_or(|current| {
                let current = &self.doc.sections[current];
                section.level == current.level
                    && id != self.active_line().section.unwrap_or(usize::MAX)
            });
            (right_side && (!same || peer)).then_some(line)
        });
        if let Some(target) = target {
            self.jump_to_source(target, true);
        }
    }

    fn refresh_search(&mut self) {
        self.query.index = None;
        match Search::new(&self.query.input) {
            Ok(pattern) => {
                self.query.hits = pattern
                    .as_ref()
                    .map(|pattern| pattern.hits(&self.doc.source))
                    .unwrap_or_default();
                self.query.pattern = pattern.map(std::sync::Arc::new);
            }
            Err(error) => {
                self.query.hits.clear();
                self.query.pattern = None;
                self.status = error
                    .to_string()
                    .lines()
                    .last()
                    .unwrap_or("Invalid regex")
                    .into();
            }
        }
        self.index_visual_search();
    }

    fn index_visual_search(&mut self) {
        self.query.visual_ranges.clear();
        let Some(pattern) = self.query.pattern.as_ref() else {
            return;
        };
        for line in &self.lines {
            if let layout::CopyLine::Text { logical, text, .. } = &line.copy {
                self.query
                    .visual_ranges
                    .entry(*logical)
                    .or_insert_with(|| pattern.ranges(text));
            }
        }
    }

    fn update_search(&mut self, input: String, backward: bool, origin: &Place) {
        self.query.input = input;
        self.query.backward = backward;
        self.status.clear();
        self.refresh_search();
        if !self.query.hits.is_empty() {
            let source = origin.location.anchor.source;
            let split = self.query.hits.partition_point(|hit| hit.source < source);
            let target = if backward {
                (split + self.query.hits.len() - 1) % self.query.hits.len()
            } else {
                split % self.query.hits.len()
            };
            self.go_match(target);
        } else {
            self.restore_place(origin);
        }
    }

    fn go_match(&mut self, index: usize) {
        let source = self.query.hits[index].source;
        let ordinal = index - self.query.hits.partition_point(|hit| hit.source < source);
        self.jump_to_source(source, false);
        let cursor = self.visual_match_positions(source).nth(ordinal);
        if let Some(cursor) = cursor {
            self.cursor = cursor;
            self.follow();
        }
        self.query.index = Some(index);
        self.status = format!("Match {} / {}", index + 1, self.query.hits.len());
    }

    fn visual_match_positions(&self, source: usize) -> impl Iterator<Item = Cursor> + '_ {
        self.lines
            .iter()
            .enumerate()
            .filter(move |(_, line)| line.source == source)
            .flat_map(|(row, line)| {
                self.search_columns(line, true)
                    .into_iter()
                    .map(move |match_| Cursor {
                        row,
                        col: match_.start,
                    })
            })
    }

    fn search_next(&mut self, reverse: bool) {
        let count = self.query.hits.len();
        if count == 0 {
            self.status = "No search matches".into();
            return;
        }
        let backward = self.query.backward ^ reverse;
        let next = if let Some(index) = self.query.index {
            if backward {
                (index + count - 1) % count
            } else {
                (index + 1) % count
            }
        } else {
            let source = self.source_line();
            let first = self.query.hits.partition_point(|hit| hit.source < source);
            let after = self.query.hits.partition_point(|hit| hit.source <= source);
            let positions = self.visual_match_positions(source).take(after - first);
            if backward {
                positions
                    .enumerate()
                    .filter_map(|(i, pos)| (pos < self.cursor).then_some(first + i))
                    .last()
                    .unwrap_or((first + count - 1) % count)
            } else {
                positions
                    .enumerate()
                    .find_map(|(i, pos)| (pos > self.cursor).then_some(first + i))
                    .unwrap_or(after % count)
            }
        };
        self.go_match(next);
    }

    fn word_search(&mut self, backward: bool) {
        let word = layout::word_at(self.active_line(), self.cursor.col);
        if !word.is_empty() {
            self.query.input = word;
            self.query.backward = backward;
            self.refresh_search();
            self.search_next(false);
        }
    }

    fn match_columns(&self, line: &Line) -> Vec<std::ops::Range<usize>> {
        self.search_columns(line, false)
    }

    fn search_columns(&self, line: &Line, starts_only: bool) -> Vec<std::ops::Range<usize>> {
        let Some(pattern) = &self.query.pattern else {
            return Vec::new();
        };
        if let layout::CopyLine::Text { logical, bytes, .. } = &line.copy {
            let Some(matches) = self.query.visual_ranges.get(logical) else {
                return Vec::new();
            };
            let mut search = matches.partition_point(|range| range.end <= bytes.start);
            let mut columns: Vec<std::ops::Range<usize>> = Vec::new();
            let mut x = 0;
            let mut last = None;
            for glyph in &line.content {
                let start = x;
                x += glyph.width;
                let Some(copy) = &glyph.copy else { continue };
                while matches
                    .get(search)
                    .is_some_and(|range| range.end <= copy.start)
                {
                    search += 1;
                }
                let Some(range) = matches.get(search) else {
                    break;
                };
                if range.start < copy.end && (!starts_only || copy.contains(&range.start)) {
                    if last == Some(search) {
                        columns.last_mut().unwrap().end = x;
                    } else {
                        columns.push(start..x);
                        last = Some(search);
                    }
                }
            }
            return columns;
        }
        let mut visible = String::new();
        let mut map = Vec::new();
        let mut x = 0;
        for g in &line.content {
            if g.copy.is_some() {
                visible.push_str(&g.text);
                map.extend(std::iter::repeat_n(x..x + g.width, g.text.len()));
            }
            x += g.width;
        }
        pattern
            .ranges(&visible)
            .into_iter()
            .filter_map(|r| {
                if r.is_empty() {
                    return None;
                }
                Some(map.get(r.start)?.start..map.get(r.end - 1)?.end)
            })
            .collect()
    }

    fn open_prompt(&mut self, kind: PromptKind) {
        if kind == PromptKind::Files
            && let Some(root) = &self.root
        {
            self.files = navigation::files(root);
        }
        if kind == PromptKind::Files && self.root.is_none() {
            return;
        }
        let choice = if kind == PromptKind::Toc {
            self.active_line().section.unwrap_or(0)
        } else {
            0
        };
        let origin = self.place();
        self.overlay = Some(Overlay::Prompt(Prompt {
            kind,
            input: String::new(),
            choice,
            origin,
            previous_query: self.query.input.clone(),
            previous_back: self.query.backward,
        }));
    }

    fn toc_items(&self, query: &str) -> Vec<usize> {
        let mut matches: Vec<_> = self
            .doc
            .sections
            .iter()
            .enumerate()
            .filter_map(|(i, section)| {
                navigation::fuzzy(query, &self.doc.folds[section.fold].key.title)
                    .map(|score| (score, i))
            })
            .collect();
        matches.sort_unstable();
        matches.into_iter().map(|(_, id)| id).collect()
    }

    fn file_items(&self, query: &str) -> Vec<usize> {
        let mut matches: Vec<_> = self
            .files
            .iter()
            .enumerate()
            .filter_map(|(i, path)| {
                let relative = self
                    .root
                    .as_ref()
                    .and_then(|root| path.strip_prefix(root).ok())
                    .unwrap_or(path);
                navigation::fuzzy(query, &relative.to_string_lossy()).map(|score| (score, i))
            })
            .collect();
        matches.sort_unstable();
        matches.into_iter().map(|(_, id)| id).collect()
    }

    fn prompt_key(&mut self, mut prompt: Prompt, key: &str) -> Action {
        match key {
            "Esc" | "Ctrl-c" => {
                if matches!(prompt.kind, PromptKind::Search(_)) {
                    self.query.input = prompt.previous_query;
                    self.query.backward = prompt.previous_back;
                    self.refresh_search();
                    self.restore_place(&prompt.origin);
                    self.status.clear();
                }
                return Action::None;
            }
            "Enter" => {
                match prompt.kind {
                    PromptKind::Search(back) => {
                        if prompt.input.is_empty() {
                            self.query.backward = back;
                            self.search_next(false);
                        }
                        if self.source_line() != prompt.origin.location.anchor.source {
                            self.previous.push(prompt.origin.location);
                            self.next.clear();
                        }
                    }
                    PromptKind::Toc => {
                        if let Some(id) = self.toc_items(&prompt.input).get(prompt.choice) {
                            let fold = &self.doc.folds[self.doc.sections[*id].fold];
                            self.jump_to_source(*fold.lines.start(), true);
                        }
                    }
                    PromptKind::Files => {
                        if let Some(id) = self.file_items(&prompt.input).get(prompt.choice) {
                            let path = self.files[*id].clone();
                            self.follow_document(path, None);
                        }
                    }
                }
                return Action::None;
            }
            "Up" | "Ctrl-p" => {
                prompt.choice = prompt.choice.saturating_sub(1);
            }
            "Down" | "Ctrl-n" | "Tab" => {
                let count = if prompt.kind == PromptKind::Toc {
                    self.toc_items(&prompt.input).len()
                } else {
                    self.file_items(&prompt.input).len()
                };
                prompt.choice = (prompt.choice + 1).min(count.saturating_sub(1));
            }
            "Backspace" => {
                let end = prompt
                    .input
                    .grapheme_indices(true)
                    .next_back()
                    .map_or(0, |(i, _)| i);
                prompt.input.truncate(end);
                prompt.choice = 0;
            }
            "Ctrl-u" => {
                prompt.input.clear();
                prompt.choice = 0;
            }
            "/" if !matches!(prompt.kind, PromptKind::Search(_)) && prompt.input.is_empty() => (),
            key if key.chars().count() == 1 || key == "Space" => {
                prompt
                    .input
                    .push_str(if key == "Space" { " " } else { key });
                prompt.choice = 0;
            }
            _ => (),
        }
        if let PromptKind::Search(back) = prompt.kind
            && (self.query.input != prompt.input || self.query.backward != back)
        {
            self.update_search(prompt.input.clone(), back, &prompt.origin);
        }
        self.overlay = Some(Overlay::Prompt(prompt));
        Action::None
    }

    fn hints(&mut self, link: bool) {
        let mut links = Vec::new();
        let mut copies = Vec::new();
        let mut blocks = HashSet::new();
        let bottom = (self.top + self.body_height()).min(self.lines.len());
        for row in self.top..bottom {
            let line = &self.lines[row];
            if link {
                let pan = line
                    .block
                    .and_then(|id| self.pan.get(&id).copied())
                    .unwrap_or(0);
                let width = line
                    .width
                    .saturating_sub(line.prefix.iter().map(|g| g.width).sum::<usize>());
                let mut col = 0;
                let mut prior = None;
                for glyph in &line.content {
                    if col >= pan
                        && col < pan + width
                        && let Some(target) = &glyph.target
                        && prior != Some(target)
                        && links.len() < 26
                    {
                        links.push((row, col, target.clone()));
                    }
                    prior = glyph.target.as_ref();
                    col += glyph.width;
                }
            } else if let Some(id) = line.block
                && self.doc.blocks[id].kind.snippet().is_some()
                && blocks.insert(id)
                && copies.len() < 26
            {
                copies.push((row, 0, id));
            }
        }
        if links.is_empty() && copies.is_empty() {
            self.status = if link {
                "No links in view"
            } else {
                "No code, math or diagrams in view"
            }
            .into();
        } else {
            self.overlay = Some(Overlay::Hint { links, copies });
        }
    }

    fn current_target(&self) -> Option<Target> {
        self.active_line().target(self.cursor.col).cloned()
    }

    fn preview(&mut self, target: Target) {
        let (title, body) = match target {
            Target::Footnote(label) => {
                let title = format!("Footnote {label}");
                let text = self
                    .doc
                    .footnotes
                    .get(&label)
                    .map(|note| note.text.clone())
                    .unwrap_or_else(|| "Definition is missing".into());
                (title, text)
            }
            other => ("Link".into(), other.label().into()),
        };
        self.overlay = Some(Overlay::Preview {
            title,
            body,
            offset: 0,
        });
    }

    fn follow_document(&mut self, path: PathBuf, fragment: Option<String>) {
        let place = self.location();
        match self.open_document(&path) {
            Ok(()) => {
                self.previous.push(place);
                self.next.clear();
                if let Some(anchor) = fragment {
                    self.follow_anchor(&anchor, false);
                }
            }
            Err(error) => self.status = format!("{}: {error}", path.display()),
        }
    }

    fn follow_anchor(&mut self, anchor: &str, record: bool) {
        if let Some(line) = navigation::anchor_line(&self.doc, anchor) {
            self.jump_to_source(line, record);
        } else {
            self.status = format!("Anchor not found: {anchor}");
        }
    }

    fn activate(&mut self, target: Target) -> Action {
        let mut wiki_files = Vec::new();
        if matches!(target, Target::Wiki(_))
            && self.files.is_empty()
            && let Some(dir) = self.path.as_deref().and_then(Path::parent)
        {
            wiki_files = navigation::files(dir);
        }
        let files = if self.files.is_empty() {
            &wiki_files
        } else {
            &self.files
        };
        match navigation::destination(&target, self.path.as_deref(), files) {
            Destination::Footnote(_) => self.preview(target),
            Destination::Anchor(anchor) => self.follow_anchor(&anchor, true),
            Destination::Document(path, anchor) => self.follow_document(path, anchor),
            Destination::Editor(path, line) => return Action::Editor(path, line, true),
            Destination::External(url) => return Action::Open(url),
            Destination::File(path) => return Action::OpenFile(path),
            Destination::Unsupported => self.status = "Unsupported link target".into(),
        }
        Action::None
    }

    fn toggle_table_cards(&mut self) {
        self.config.table_style = if self.active_line().table_cards {
            TableStyle::Grid
        } else {
            TableStyle::Cards
        };
        self.relayout();
    }

    fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
        self.palette = Palette::new(theme, self.capabilities.light);
        self.relayout();
        self.status = self.palette.name.into();
    }

    fn cycle_theme(&mut self) {
        let theme = THEMES
            .iter()
            .position(|theme| *theme == self.theme)
            .map_or(if self.capabilities.light { 1 } else { 2 }, |i| {
                (i + 1) % THEMES.len()
            });
        self.set_theme(THEMES[theme]);
    }

    fn raw_section(&self) -> String {
        self.active_line().section.map_or_else(
            || self.doc.source.clone(),
            |section| {
                let section = &self.doc.sections[section];
                let fold = &self.doc.folds[section.fold];
                self.doc
                    .source_range(*fold.lines.start(), *fold.lines.end())
                    .to_owned()
            },
        )
    }

    fn overlay_key(&mut self, overlay: Overlay, key: &str) -> Action {
        match overlay {
            Overlay::Prompt(prompt) => self.prompt_key(prompt, key),
            Overlay::Hint { links, copies } => {
                if let Some(ch) = alphabet_key(key) {
                    let index = (ch as u8 - b'a') as usize;
                    if let Some((row, col, target)) = links.get(index) {
                        self.move_to(*row);
                        self.cursor.col = *col;
                        return self.activate(target.clone());
                    }
                    if let Some((_, _, block)) = copies.get(index)
                        && let Some(source) = self.doc.blocks[*block].kind.snippet()
                    {
                        return Action::Copy(source.to_owned());
                    }
                }
                if !matches!(key, "Esc" | "q" | "Ctrl-c") {
                    self.overlay = Some(Overlay::Hint { links, copies });
                }
                Action::None
            }
            Overlay::Preview {
                title,
                body,
                offset,
            } => {
                if matches!(key, "j" | "k" | "Down" | "Up") {
                    let down = matches!(key, "j" | "Down");
                    let offset = if down {
                        (offset + 1).min(body.len())
                    } else {
                        offset.saturating_sub(1)
                    };
                    self.overlay = Some(Overlay::Preview {
                        title,
                        body,
                        offset,
                    });
                }
                Action::None
            }
            Overlay::Help(offset) => {
                if matches!(key, "j" | "k" | "Down" | "Up") {
                    self.overlay = Some(Overlay::Help(if matches!(key, "j" | "Down") {
                        (offset + 1).min(ui::HELP.len() - 1)
                    } else {
                        offset.saturating_sub(1)
                    }));
                }
                Action::None
            }
        }
    }

    fn prefixed(&mut self, prefix: PrefixKey, key: &str) -> bool {
        match (prefix, key) {
            (PrefixKey::Go, "g") => self.move_to(0),
            (PrefixKey::Fold, "a" | "c" | "o" | "C" | "O" | "M" | "R") => {
                if self.view != View::Document {
                    self.close_view();
                }
                self.fold_change(&format!("z{key}"));
            }
            (PrefixKey::Fold, "z") => self.screen_position(1),
            (PrefixKey::Fold, "t") => self.screen_position(0),
            (PrefixKey::Fold, "b") => self.screen_position(2),
            (PrefixKey::Fold, "f") => self.focus = !self.focus,
            (PrefixKey::Fold, "i") => {
                self.config.org_indent = !self.config.org_indent;
                self.relayout();
            }
            (PrefixKey::Fold, "p") => {
                self.config.pangu = !self.config.pangu;
                self.relayout();
            }
            (PrefixKey::Fold, "S") => {
                self.config.table_row_sep = match self.config.table_row_sep {
                    Separators::Always => Separators::Adaptive,
                    Separators::Adaptive => Separators::HeaderOnly,
                    Separators::HeaderOnly => Separators::Always,
                };
                self.relayout();
                self.status = format!("Table separators: {:?}", self.config.table_row_sep);
            }
            (PrefixKey::Fold, "v") => {
                self.toggle_table_cards();
            }
            (PrefixKey::Next, "]") => self.section_jump(true, true),
            (PrefixKey::Previous, "[") => self.section_jump(false, true),
            (PrefixKey::Next, "h") => self.section_jump(true, false),
            (PrefixKey::Previous, "h") => self.section_jump(false, false),
            (PrefixKey::Mark, key) if alphabet_key(key).is_some() => {
                self.marks
                    .insert(alphabet_key(key).unwrap(), self.location().anchor);
                self.status = format!("Mark {key} set");
            }
            (PrefixKey::Recall, key) if alphabet_key(key).is_some() => {
                if let Some(anchor) = self.marks.get(&alphabet_key(key).unwrap()) {
                    self.jump_to_source(self.doc.resolve(anchor), true);
                } else {
                    self.status = format!("Mark {key} is unset");
                }
            }
            _ => return false,
        }
        true
    }

    fn enter_visual(&mut self, linewise: bool) {
        if let Some((_, current)) = self.visual
            && current == linewise
        {
            self.visual = None;
        } else {
            self.visual = Some((
                self.visual.map_or(self.cursor, |(anchor, _)| anchor),
                linewise,
            ));
        }
    }

    pub fn key(&mut self, key: &str) -> Action {
        if let Some(yank) = &mut self.pending_y {
            if key == "t" {
                return Action::Copy(self.pending_y.take().unwrap().tsv);
            }
            yank.deadline = Instant::now();
        }
        if let Some(overlay) = self.overlay.take() {
            return self.overlay_key(overlay, key);
        }
        if let Some(prefix) = self.prefix.take() {
            let table_zoom = self.table_zoom_at.take().is_some();
            if self.prefixed(prefix, key) {
                return Action::None;
            }
            if table_zoom && !matches!(key, "Esc" | "q" | "Ctrl-c") {
                self.open_view(false);
                if key == "Enter" {
                    return Action::None;
                }
            }
        }
        if self.view != View::Document && matches!(key, "Esc" | "q" | "R" | "Enter") {
            self.close_view();
            return Action::None;
        }
        if let Some(selection) = self.selection() {
            match key {
                "y" => {
                    self.visual = None;
                    let (start, end) = (
                        selection.anchor.row.min(selection.end.row),
                        selection.anchor.row.max(selection.end.row),
                    );
                    if self.lines[start..=end]
                        .iter()
                        .any(|line| matches!(line.copy, layout::CopyLine::Table { .. }))
                    {
                        self.pending_y = Some(TableYank {
                            deadline: Instant::now() + Duration::from_millis(380),
                            markdown: layout::semantic_copy(
                                &self.doc,
                                &self.lines,
                                selection,
                                false,
                            ),
                            tsv: layout::semantic_copy(&self.doc, &self.lines, selection, true),
                        });
                        self.status = "y · Markdown    yt · TSV".into();
                        return Action::None;
                    }
                    return Action::Copy(layout::semantic_copy(
                        &self.doc,
                        &self.lines,
                        selection,
                        false,
                    ));
                }
                "t" if matches!(self.current_kind(), Some(Kind::Table(_))) => {
                    self.toggle_table_cards();
                    return Action::None;
                }
                _ => (),
            }
        }
        match key {
            "q" | "Ctrl-c" => return Action::Quit,
            "Esc" => {
                self.visual = None;
                self.status.clear();
                self.key_pending.clear();
            }
            "j" | "Down" => self.move_by(1),
            "k" | "Up" => self.move_by(-1),
            "h" | "Left" if self.visual.is_none() && self.can_pan() => self.pan(false),
            "l" | "Right" if self.visual.is_none() && self.can_pan() => self.pan(true),
            "h" | "Left" => self.move_column(false),
            "l" | "Right" => self.move_column(true),
            "w" => self.word_step(true),
            "b" => self.word_step(false),
            "0" => {
                self.cursor.col = 0;
                self.query.index = None;
            }
            "$" => {
                self.cursor.col = self.active_line().content_width().saturating_sub(1);
                self.fix_column();
                self.query.index = None;
            }
            "{" => self.paragraph(false),
            "}" => self.paragraph(true),
            "Ctrl-d" => self.move_by((self.body_height() / 2).max(1) as isize),
            "Ctrl-u" => self.move_by(-((self.body_height() / 2).max(1) as isize)),
            "Ctrl-f" | "Space" | "PageDown" => self.move_by(self.body_height() as isize),
            "Ctrl-b" | "PageUp" => self.move_by(-(self.body_height() as isize)),
            "Ctrl-e" => self.scroll(1),
            "Ctrl-y" => self.scroll(-1),
            "H" => self.screen_row(0),
            "M" => self.screen_row(1),
            "L" => self.screen_row(2),
            "g" => self.prefix = Some(PrefixKey::Go),
            "Home" => self.move_to(0),
            "G" => self.move_to(self.lines.len() - 1),
            "z" => {
                if self.view == View::Document
                    && matches!(self.current_kind(), Some(Kind::Table(_)))
                {
                    self.table_zoom_at = Some(Instant::now() + Duration::from_millis(300));
                }
                self.prefix = Some(PrefixKey::Fold);
            }
            "Tab" => self.fold_change("za"),
            "1" | "2" | "3" | "4" | "5" | "6" => self.fold_change(key),
            "v" => self.enter_visual(false),
            "V" => self.enter_visual(true),
            "c" => self.hints(false),
            "Y" => return Action::Copy(self.raw_section()),
            "R" if matches!(self.current_kind(), Some(Kind::Code { .. })) => self.open_view(true),
            "t" => self.open_prompt(PromptKind::Toc),
            "T" if matches!(self.current_kind(), Some(Kind::Table(_))) => {
                self.toggle_table_cards();
            }
            "T" => {
                self.sidebar = !self.sidebar;
                self.relayout();
            }
            "r" => self.open_prompt(PromptKind::Files),
            "/" => self.open_prompt(PromptKind::Search(false)),
            "?" => self.open_prompt(PromptKind::Search(true)),
            "F1" => self.overlay = Some(Overlay::Help(0)),
            "n" => self.search_next(false),
            "N" => self.search_next(true),
            "*" => self.word_search(false),
            "#" if self
                .current_kind()
                .is_some_and(|kind| kind.snippet().is_some()) =>
            {
                self.config.line_numbers = !self.config.line_numbers;
                self.relayout();
            }
            "#" => self.word_search(true),
            "]" => self.prefix = Some(PrefixKey::Next),
            "[" => self.prefix = Some(PrefixKey::Previous),
            "m" => self.prefix = Some(PrefixKey::Mark),
            "'" => self.prefix = Some(PrefixKey::Recall),
            "Ctrl-o" if self.view == View::Document => self.history(true),
            "Ctrl-i" | "Alt-i" if self.view == View::Document => self.history(false),
            "f" => self.hints(true),
            "K" => {
                if let Some(target) = self.current_target() {
                    self.preview(target);
                } else {
                    self.status = "No link or footnote on this line".into();
                }
            }
            "Enter" => {
                if let Some(target) = self.current_target() {
                    return self.activate(target);
                }
                if matches!(self.current_kind(), Some(Kind::Table(_))) {
                    self.open_view(false);
                }
            }
            "W" => {
                self.config.code_wrap = !self.config.code_wrap;
                self.pan.clear();
                self.relayout();
            }
            "A" => {
                self.config.alignment = match self.config.alignment {
                    Alignment::Center => Alignment::Left,
                    Alignment::Left => Alignment::Full,
                    Alignment::Full => Alignment::Center,
                };
                self.relayout();
                self.status = format!("Alignment: {:?}", self.config.alignment);
            }
            "C" => self.cycle_theme(),
            "s" => {
                if let Some(id) = self.current_block()
                    && matches!(
                        self.doc.blocks[id].kind,
                        Kind::Diagram { .. } | Kind::Math { .. }
                    )
                {
                    if !self.source_blocks.remove(&id) {
                        self.source_blocks.insert(id);
                    }
                    self.relayout();
                }
            }
            "e" => {
                if let Some(path) = &self.path {
                    return Action::Editor(path.clone(), self.source_line(), false);
                }
                self.status = "Standard input has no file to edit".into();
            }
            _ => (),
        }
        Action::None
    }

    fn mapped_key(&mut self, key: &str) -> Action {
        if matches!(
            self.overlay,
            Some(Overlay::Prompt(_) | Overlay::Hint { .. })
        ) || self.config.keys.is_empty()
        {
            return self.key(key);
        }
        self.key_pending.push(key.into());
        let sequence = self.key_pending.join(" ");
        if let Some(mapping) = self.config.keys.get(&sequence).cloned() {
            self.key_pending.clear();
            return self.run_mapping(&mapping);
        }
        if self.config.keys.keys().any(|binding| {
            binding
                .strip_prefix(&sequence)
                .is_some_and(|rest| rest.starts_with(' '))
        }) {
            return Action::None;
        }
        let pending = std::mem::take(&mut self.key_pending);
        for key in pending {
            let action = self.key(&key);
            if action != Action::None {
                return action;
            }
        }
        Action::None
    }

    fn run_mapping(&mut self, mapping: &str) -> Action {
        let keys = if mapping.contains(' ')
            || mapping.starts_with("Ctrl-")
            || mapping.starts_with("Alt-")
            || matches!(
                mapping,
                "Tab"
                    | "Enter"
                    | "Esc"
                    | "Space"
                    | "Up"
                    | "Down"
                    | "Left"
                    | "Right"
                    | "PageUp"
                    | "PageDown"
                    | "Backspace"
                    | "F1"
            ) {
            mapping
                .split_whitespace()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        } else {
            mapping.chars().map(|ch| ch.to_string()).collect()
        };
        for key in keys {
            let action = self.key(&key);
            if action != Action::None {
                return action;
            }
        }
        Action::None
    }

    fn mouse(&mut self, x: usize, y: usize, event: MouseEventKind) -> Action {
        match event {
            MouseEventKind::ScrollDown => self.scroll(3),
            MouseEventKind::ScrollUp => self.scroll(-3),
            MouseEventKind::ScrollLeft if self.can_pan() => self.pan(false),
            MouseEventKind::ScrollRight if self.can_pan() => self.pan(true),
            MouseEventKind::Down(MouseButton::Left) => {
                if self.sidebar_width() > 0 && x < self.sidebar_width() {
                    if let Some(id) = ui::sidebar_start(self).checked_add(y.saturating_sub(1))
                        && let Some(section) = self.doc.sections.get(id)
                    {
                        self.jump_to_source(*self.doc.folds[section.fold].lines.start(), true);
                    }
                } else {
                    let row = self.top
                        + y.saturating_sub(usize::from(!matches!(self.view, View::Raw(_))));
                    self.move_to(row);
                    let line = self.active_line();
                    let prefix = line.prefix.iter().map(|g| g.width).sum::<usize>();
                    let pan = line
                        .block
                        .and_then(|id| self.pan.get(&id).copied())
                        .unwrap_or(0);
                    self.cursor.col = x
                        .saturating_sub(self.sidebar_width() + line.x + prefix)
                        .saturating_add(pan);
                    self.fix_column();
                }
            }
            _ => (),
        }
        Action::None
    }
}

fn alphabet_key(key: &str) -> Option<char> {
    (key.len() == 1 && key.as_bytes()[0].is_ascii_lowercase())
        .then(|| char::from(key.as_bytes()[0]))
}

fn event_key(event: KeyEvent) -> Option<String> {
    if event.kind == KeyEventKind::Release {
        return None;
    }
    let is_ctrl = event.modifiers.contains(KeyModifiers::CONTROL);
    let key = match event.code {
        KeyCode::Char(c) if is_ctrl => return Some(format!("Ctrl-{}", c.to_ascii_lowercase())),
        KeyCode::Char(c) if event.modifiers.contains(KeyModifiers::ALT) => {
            return Some(format!("Alt-{c}"));
        }
        KeyCode::Char(' ') => "Space",
        KeyCode::Char(c) => return Some(c.to_string()),
        KeyCode::Tab if is_ctrl => "Ctrl-i",
        KeyCode::Tab => "Tab",
        KeyCode::Enter => "Enter",
        KeyCode::Esc => "Esc",
        KeyCode::Backspace => "Backspace",
        KeyCode::Delete => "Backspace",
        KeyCode::Up => "Up",
        KeyCode::Down => "Down",
        KeyCode::Left => "Left",
        KeyCode::Right => "Right",
        KeyCode::PageUp => "PageUp",
        KeyCode::PageDown => "PageDown",
        KeyCode::Home => "Home",
        KeyCode::End => "G",
        KeyCode::F(1) => "F1",
        _ => return None,
    };
    Some(key.into())
}

pub fn run(mut app: App, mut terminal: Terminal, input: &[u8]) -> io::Result<()> {
    // Probe replies share the keyboard stream. Preserve printable input queued during startup.
    if let Ok(input) = std::str::from_utf8(input) {
        for ch in input.chars().filter(|c| !c.is_control()) {
            let action = app.mapped_key(&ch.to_string());
            if dispatch(&mut app, &mut terminal, action)? {
                terminal.suspend()?;
                return app.save();
            }
        }
    }
    let mut dirty = true;
    loop {
        let (changed, background) = app.background();
        if dispatch(&mut app, &mut terminal, background)? {
            break;
        }
        if dirty || changed {
            let (rows, cursor) = ui::frame(&app);
            terminal.draw(rows, cursor)?;
            dirty = false;
        }
        let timeout =
            if app.watch.is_some() || app.pending_y.is_some() || app.table_zoom_at.is_some() {
                Duration::from_millis(45)
            } else {
                Duration::from_secs(60)
            };
        if !event::poll(timeout)? {
            continue;
        }
        dirty = true;
        let action = match event::read()? {
            Event::Key(event) => event_key(event).map_or(Action::None, |key| app.mapped_key(&key)),
            Event::Resize(w, h) => {
                app.resize(usize::from(w), usize::from(h));
                terminal.invalidate();
                Action::None
            }
            Event::Mouse(event) => app.mouse(event.column.into(), event.row.into(), event.kind),
            _ => Action::None,
        };
        if dispatch(&mut app, &mut terminal, action)? {
            break;
        }
    }
    terminal.suspend()?;
    app.save()
}

fn dispatch(app: &mut App, terminal: &mut Terminal, action: Action) -> io::Result<bool> {
    match action {
        Action::Quit => {
            if let Some(yank) = app.pending_y.take() {
                dispatch(app, terminal, Action::Copy(yank.markdown))?;
            }
            return Ok(true);
        }
        Action::Copy(text) => {
            if text.is_empty() {
                app.status = "Nothing to copy".into();
            } else {
                let mode = ClipMode::detect();
                let mut channels = Vec::new();
                if let Some(output) = terminal::osc52(&text, mode) {
                    terminal.write(&output)?;
                    channels.push(mode.label());
                }
                if let Some(native) = terminal::local_clipboard(&text) {
                    channels.push(native);
                }
                app.status = if channels.is_empty() {
                    format!("{} bytes exceed the OSC 52 limit", text.len())
                } else {
                    format!("Copied {} bytes via {}", text.len(), channels.join(" + "))
                };
            }
        }
        Action::Editor(path, line, hook) => {
            if hook {
                match navigation::tmux_hook(&app.config.tmux_hook, &path, line) {
                    Ok(true) => {
                        app.status = format!("Opened {}:{line} in tmux", path.display());
                        return Ok(false);
                    }
                    Err(error) => {
                        app.status = error.to_string();
                        return Ok(false);
                    }
                    Ok(false) => (),
                }
            }
            terminal.suspend()?;
            let result = navigation::edit(&path, line);
            terminal.resume()?;
            if let Err(error) = result {
                app.status = format!("Editor: {error}");
            }
            if let Some(ref current) = app.path
                && let Ok(source) = fs::read_to_string(current)
            {
                app.reload(source);
            }
        }
        Action::Open(url) => {
            app.status = terminal::open_url(url.as_ref())
                .map_or_else(|error| format!("Open: {error}"), |()| "Opened link".into());
        }
        Action::OpenFile(path) => {
            app.status = terminal::open_url(path.as_os_str())
                .map_or_else(|error| format!("Open: {error}"), |()| "Opened file".into());
        }
        Action::None => (),
    }
    Ok(false)
}

pub fn headless(source: String, width: usize, config: &Config) -> String {
    let doc = Document::parse(source);
    let width = width.max(1);
    let mut syntax = HighlightCache::default();
    let lines = layout::build(
        &doc,
        &FoldState::default(),
        LayoutOptions {
            config,
            width,
            osc66: false,
            light: true,
            source_blocks: &HashSet::new(),
            zoom: None,
            raw: None,
        },
        &mut syntax,
    );
    let mut output = String::new();
    for line in lines {
        output.push_str(line.plain(0, width).trim_end());
        output.push('\n');
    }
    output
}
