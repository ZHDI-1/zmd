mod editor;
mod links;
mod math_preview;
mod motion;
mod position;
use position::{SourceLine, TextByte};
mod review;
mod search;
mod trace;
mod ui;
mod viewport;

use std::{
    cell::OnceCell,
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    io,
    ops::RangeInclusive,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use crossterm::event::{
    self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind,
};
use unicode_segmentation::UnicodeSegmentation;

use crate::{
    config::{
        Alignment, CardStyle, CheckUpdates, Config, Frontmatter, ListSpacing, Separators,
        TableBorder, TableStyle, Theme,
    },
    document::{Anchor, Document, FoldId, FoldKind, FoldState, HeadingKey, Kind},
    icons::{ChromeKind, IconSet, LinkKind},
    layout::{self, Cursor, HighlightCache, LayoutOptions, Line, Selection},
    locale::Lang,
    navigation::{self, LiveReload, MAX_DOCUMENT_BYTES, Position, Positions, read_regular_file},
    review::ReviewComment,
    terminal::{self, Capabilities, ClipMode, Clipboard, ClipboardResult, Terminal},
    text::Target,
    theme::{Palette, THEMES},
    update::{self, UpdateManager},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum View {
    Document,
    Zoom(usize),
    Raw(usize),
    Footnote,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PromptKind {
    Search(bool),
    Toc,
    Files,
    Links,
    Backlinks,
    Disambiguate,
}

struct Prompt {
    scan_note: Option<String>,
    kind: PromptKind,
    input: String,
    choice: usize,
    /// The outline cycles through all headings (0) and exact levels H1–H6.
    toc_level: u8,
    origin: Place,
    previous_query: search::Query,
    temp_unfolded: Vec<(HeadingKey, Option<bool>)>,
    entries: Vec<links::PickerEntry>,
    expanded_search_lines: Option<Vec<Line>>,
}

pub(super) struct UpdateOverlay {
    pub(super) offset: usize,
    pub(super) whats_new: bool,
    pub(super) manual_status: update::ManualStatus,
    pub(super) manual_feedback: Option<(bool, String)>,
}

enum Overlay {
    Prompt(Prompt),
    Comment(review::CommentModal),
    Reviews(review::ReviewPicker),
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
    Update(UpdateOverlay),
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum OverlayKind {
    Prompt(PromptKind),
    Comment,
    Reviews,
    Hint,
    Preview,
    Help,
    Update,
}

impl Overlay {
    fn kind(&self) -> OverlayKind {
        match self {
            Self::Prompt(prompt) => OverlayKind::Prompt(prompt.kind),
            Self::Comment(_) => OverlayKind::Comment,
            Self::Reviews(_) => OverlayKind::Reviews,
            Self::Hint { .. } => OverlayKind::Hint,
            Self::Preview { .. } => OverlayKind::Preview,
            Self::Help(_) => OverlayKind::Help,
            Self::Update(_) => OverlayKind::Update,
        }
    }
}

#[derive(Clone)]
struct Location {
    path: Option<PathBuf>,
    requested_path: Option<PathBuf>,
    anchor: Anchor,
    text_byte: Option<TextByte>,
    table_field: Option<layout::table::TableField>,
    highlight_lines: Option<RangeInclusive<usize>>,
    is_source: bool,
}

#[derive(Clone)]
struct Place {
    canvas: Option<trace::CanvasAnchor>,
    curswant: Option<usize>,
    source_blocks: HashSet<usize>,
    revealed_spoilers: HashSet<usize>,
    pan: HashMap<usize, usize>,
    location: Location,
    cursor: Cursor,
    top: usize,
    wrapped_byte: Option<usize>,
    view: View,
    footnote: Option<String>,
    document_place: Option<Arc<Place>>,
}

struct FootnoteContext {
    name: String,
    parent: Document,
    folds: FoldState,
}

struct TableYank {
    deadline: Instant,
    markdown: String,
    tsv: String,
    csv: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PendingOperator {
    Yank,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PrefixKey {
    Go,
    Fold,
    Next,
    Previous,
    Mark,
    Recall,
    FindChar { forward: bool, till: bool },
    TextObject { around: bool },
}

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    None,
    Quit,
    Copy(String),
    Editor(PathBuf, usize, bool),
    EditorRange(PathBuf, RangeInclusive<usize>),
    ExternalComment(String),
    Open(String),
    OpenFile(PathBuf),
}

/// Document-local rendering inputs, caches, saved anchors and live reload.
#[derive(Default)]
struct DocumentState {
    recorded_position: Option<Position>,
    marks: BTreeMap<char, Anchor>,
    watch: Option<LiveReload>,
    syntax: HighlightCache,
    layout_cache: layout::LayoutCache,
    source_blocks: HashSet<usize>,
    revealed_spoilers: HashSet<usize>,
    pending_reload: Option<String>,
}

/// Mutable view preferences and offsets. The per-frame projection lives in viewport.
struct ViewportState {
    curswant: Option<usize>,
    pan: HashMap<usize, usize>,
    block_overflow: HashMap<usize, usize>,
    sidebar: bool,
    focus: bool,
    trace_enabled: bool,
}

/// Transient command state, independent of document loading and painting.
#[derive(Default)]
struct UiState {
    operator: Option<PendingOperator>,
    motion_count: Option<usize>,
    last_char_search: Option<motion::CharSearch>,
    prefix: Option<PrefixKey>,
    pending_y: Option<TableYank>,
    key_pending: Vec<String>,
}

pub struct App {
    input: UiState,
    viewport_state: ViewportState,
    document: DocumentState,
    pub config: Config,
    pub icons: IconSet,
    pub doc: Document,
    pub folds: FoldState,
    pub lines: Vec<Line>,
    pub cursor: Cursor,
    pub top: usize,
    pub path: Option<PathBuf>,
    requested_path: Option<PathBuf>,
    stdin: Option<(String, Position)>,
    root: Option<PathBuf>,
    files: OnceCell<Vec<PathBuf>>,
    pub session_files: Vec<PathBuf>,
    pub recent_files: Vec<PathBuf>,
    positions: Positions,
    previous: Vec<Place>,
    next: Vec<Place>,
    view: View,
    document_place: Option<Arc<Place>>,
    footnote: Option<FootnoteContext>,
    capabilities: Capabilities,
    theme: Theme,
    theme_overridden: bool,
    palette: Palette,
    width: usize,
    height: usize,
    status: String,
    query: search::Query,
    visual: Option<(Cursor, bool)>,
    overlay: Option<Overlay>,
    clipboard: Option<Clipboard>,
    next_clipboard: Option<String>,
    pub last_yank: Option<String>,
    pub reviews: Vec<ReviewComment>,
    pub reviews_expanded: bool,
    pub comment_hint_dismissed: bool,
    pub update: UpdateManager,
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
        let doc = Self::parse_input(source, path.as_deref(), None, &config);
        Self::from_document(doc, path, root, config, capabilities, dimensions, positions)
    }

    pub fn from_document(
        doc: Document,
        path: Option<PathBuf>,
        root: Option<PathBuf>,
        config: Config,
        capabilities: Capabilities,
        dimensions: (usize, usize),
        positions: Positions,
    ) -> Self {
        let theme = config.theme;
        let requested_path = path.map(|path| std::path::absolute(&path).unwrap_or(path));
        let path = requested_path.as_deref().map(navigation::canonical_path);
        let root = root
            .map(|path| navigation::canonical_path(&path))
            .or_else(|| {
                path.as_deref()
                    .and_then(Path::parent)
                    .map(Path::to_path_buf)
            })
            .or_else(|| std::env::current_dir().ok());
        let stdin = path
            .is_none()
            .then(|| (doc.source.clone(), Position::default()));
        let session_files = requested_path.iter().cloned().collect();
        let icons = IconSet::from_config(&config);
        let comment_hint_dismissed = positions.comment_hint_dismissed();
        let mut app = Self {
            input: UiState::default(),
            viewport_state: ViewportState {
                curswant: None,
                pan: HashMap::new(),
                block_overflow: HashMap::new(),
                sidebar: false,
                focus: false,
                trace_enabled: true,
            },
            document: DocumentState::default(),
            doc,
            config,
            icons,
            folds: FoldState::default(),
            lines: Vec::new(),
            cursor: Cursor::default(),
            top: 0,
            path,
            requested_path,
            stdin,
            root,
            files: OnceCell::new(),
            session_files,
            recent_files: Vec::new(),
            positions,
            previous: Vec::new(),
            next: Vec::new(),
            view: View::Document,
            document_place: None,
            footnote: None,
            capabilities,
            theme,
            theme_overridden: false,
            palette: Palette::new(theme, capabilities.light),
            width: dimensions.0.max(1),
            height: dimensions.1.max(1),
            status: String::new(),
            query: search::Query::default(),
            visual: None,
            overlay: None,
            clipboard: None,
            next_clipboard: None,
            last_yank: None,
            reviews: Vec::new(),
            reviews_expanded: false,
            comment_hint_dismissed,
            update: UpdateManager::disabled(Lang::detect()),
        };
        app.load_position();
        app.watch();
        app
    }

    pub fn init_updates(&mut self, cli_disabled: bool) {
        let lang = Lang::detect();
        let (manager, open_whats_new) = UpdateManager::new(
            update::default_state_dir(),
            self.config.check_updates == CheckUpdates::Auto,
            cli_disabled,
            lang,
        );
        self.update = manager;
        if open_whats_new && self.overlay.is_none() {
            self.open_update_overlay(true);
        }
    }

    fn open_update_overlay(&mut self, whats_new: bool) {
        if !self.can_open_overlay(OverlayKind::Update) {
            return;
        }
        self.overlay = Some(Overlay::Update(UpdateOverlay {
            offset: 0,
            whats_new,
            manual_status: update::manual_status(None),
            manual_feedback: None,
        }));
    }

    fn load_position(&mut self) {
        self.document.recorded_position = None;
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
        self.document.marks = position.marks;
        // The incoming document's reviews, not the previous file's, determine
        // whether to constrain wide blocks when review mode is expanded.
        self.load_reviews();
        self.rebuild();
        let source = self.doc.resolve(&position.anchor);
        if let Some(cursor) =
            position::resolve(&self.lines, SourceLine(source), position.text_byte.map(TextByte), position.table_field)
        {
            self.cursor = cursor;
            self.viewport_state.curswant = Some(cursor.col);
            self.ensure_horizontal_visible();
        } else {
            self.cursor.row = layout::closest(&self.lines, source);
            self.normal_column();
        }
        self.follow();
    }

    pub fn override_theme(&mut self, theme: Theme) {
        self.theme_overridden = true;
        self.config.theme = theme;
        if self.theme != theme {
            self.set_theme(theme);
            self.status.clear();
        }
    }

    fn watch(&mut self) {
        self.document.watch = None;
        if self.config.live_reload
            && let Some(path) = &self.requested_path
        {
            match LiveReload::new(path, &self.doc.source) {
                Ok(watch) => self.document.watch = Some(watch),
                Err(error) => self.status = format!("Live reload: {error}"),
            }
        }
    }

    pub fn save(&mut self) -> io::Result<()> {
        self.record();
        if !self.update.suppressed {
            self.update.mark_seen();
        }
        self.positions.save()
    }

    fn record(&mut self) {
        let mut origin = self.document_place.as_deref();
        while let Some(outer) = origin.and_then(|place| place.document_place.as_deref()) {
            origin = Some(outer);
        }
        let place = origin.map_or_else(|| self.location(), |place| place.location.clone());
        let position = Position {
            anchor: place.anchor,
            text_byte: place.text_byte.map(|b| b.0),
            table_field: place.table_field,
            folds: Vec::new(),
            marks: self.document.marks.clone(),
            theme: Some(self.theme),
            updated_at: 0,
        }
        .with_folds(
            self.footnote
                .as_ref()
                .map_or(&self.folds, |note| &note.folds),
        );
        if self.document.recorded_position.as_ref() == Some(&position) {
            return;
        }
        self.document.recorded_position = Some(position.clone());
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

    pub fn pan_offset(&self) -> usize {
        self.current_block()
            .and_then(|id| self.viewport_state.pan.get(&id).copied())
            .unwrap_or(0)
    }

    fn location(&self) -> Location {
        let line = self.active_line();
        let (SourceLine(source), text_byte, table_field) = position::capture(line, self.cursor.col);
        Location {
            path: self.path.clone(),
            requested_path: self.requested_path.clone(),
            anchor: self.doc.anchor(source, line.section),
            text_byte,
            table_field,
            highlight_lines: self.doc.highlight_lines(),
            is_source: self.doc.is_source,
        }
    }

    fn place(&self) -> Place {
        let wrapped_byte = match &self.active_line().copy {
            layout::CopyLine::Text { bytes, .. } => Some(bytes.start),
            _ => None,
        };
        Place {
            canvas: trace::CanvasAnchor::capture(self.active_line(), self.cursor.col),
            location: self.location(),
            cursor: self.cursor,
            curswant: self.viewport_state.curswant,
            top: self.top,
            wrapped_byte,
            pan: self.viewport_state.pan.clone(),
            source_blocks: self.document.source_blocks.clone(),
            revealed_spoilers: self.document.revealed_spoilers.clone(),
            view: self.view,
            footnote: self.footnote.as_ref().map(|note| note.name.clone()),
            document_place: self.document_place.clone(),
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
        self.review_layout().pane_width
    }

    pub(super) fn review_rail_rect(&self) -> Option<(usize, usize)> {
        self.review_layout().rail
    }

    pub(super) fn review_rail_width(&self) -> usize {
        self.review_rail_rect().map_or(0, |(_, w)| w)
    }

    fn sidebar_width(&self) -> usize {
        if self.viewport_state.sidebar && self.width >= 85 && self.view == View::Document {
            (self.width * 23 / 100).clamp(19, 34)
        } else {
            0
        }
    }

    /// Counters for the latest visible or expanded-search layout pass.
    pub fn layout_stats(&self) -> layout::LayoutStats {
        self.document.layout_cache.stats()
    }

    /// Disable reuse for diagnostics or an uncached benchmark. No relayout is forced.
    pub fn set_layout_cache_enabled(&mut self, enabled: bool) {
        self.document.layout_cache.set_enabled(enabled);
    }

    fn build_lines(&mut self, all_open: bool) -> Vec<Line> {
        let open;
        let mut config;
        let (folds, config) = if all_open {
            open = FoldState(
                self.doc
                    .folds
                    .iter()
                    .map(|fold| (fold.key.clone(), false))
                    .collect(),
            );
            config = self.config.clone();
            if config.frontmatter == Frontmatter::Closed {
                config.frontmatter = Frontmatter::Open;
            }
            (&open, &config)
        } else {
            (&self.folds, &self.config)
        };
        let review = self.review_layout();
        let mut lines = layout::build_cached(
            &self.doc,
            folds,
            LayoutOptions {
                config,
                icons: Some(&self.icons),
                width: if matches!(self.view, View::Raw(_)) {
                    self.width
                } else {
                    review.pane_width
                },
                breakout_right: review.breakout_right,
                osc66: self.capabilities.osc66,
                syntax: self.palette.syntax,
                source_blocks: &self.document.source_blocks,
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
                headless: false,
                revealed_spoilers: Some(&self.document.revealed_spoilers),
            },
            &mut self.document.syntax,
            &mut self.document.layout_cache,
        );
        // The interactive panel replaces only the static Edges appendix.
        // Keep identical ordinals for expanded search and normal reading.
        if self.viewport_state.trace_enabled {
            lines.retain(|line| line.diagram.as_ref().is_none_or(|d| d.row < d.height));
        }
        lines
    }

    fn rebuild(&mut self) {
        if let Some(Overlay::Prompt(prompt)) = &mut self.overlay {
            prompt.expanded_search_lines = None;
        }
        self.lines = self.build_lines(false);
        self.viewport_state.block_overflow.clear();
        for line in &self.lines {
            if let Some(id) = line.block {
                let overflow = line.horizontal_overflow();
                if overflow > 0 {
                    let entry = self.viewport_state.block_overflow.entry(id).or_default();
                    *entry = (*entry).max(overflow);
                }
            }
        }
        self.clamp_pan();
        self.cursor.row = self.cursor.row.min(self.lines.len() - 1);
        self.top = self.top.min(self.max_top());
        self.index_visual_search();
    }

    fn relayout(&mut self) {
        let place = self.place();
        self.visual = None;
        self.rebuild();
        self.reposition_place(place.location.anchor.source, &place);
        self.refresh_search();
    }

    fn reposition(&mut self, source: usize, offset: usize) {
        self.cursor.row = layout::closest(&self.lines, source);
        self.position_row(offset);
    }

    fn wrapped_row(&self, source: usize, byte: usize) -> Option<usize> {
        self.lines.iter().position(|line| {
            line.source == source && matches!(&line.copy,
                layout::CopyLine::Text { bytes, .. } if bytes.contains(&byte) || bytes.start == byte)
        })
    }

    fn reposition_place(&mut self, source: usize, place: &Place) {
        let resolved = position::resolve(
            &self.lines,
            SourceLine(source),
            place.location.text_byte,
            place.location.table_field,
        ).or_else(|| place.canvas.as_ref()?.resolve(&self.lines, source));
        self.cursor.row = resolved
            .map(|cursor| cursor.row)
            .or_else(|| place.wrapped_byte.and_then(|byte| self.wrapped_row(source, byte)))
            .unwrap_or_else(|| layout::closest(&self.lines, source));
        let offset = place.cursor.row.saturating_sub(place.top);
        self.top = self.cursor.row.saturating_sub(offset).min(self.max_top());
        self.ensure_visible();
        self.viewport_state.curswant = place.curswant;
        if let Some(cursor) = resolved {
            self.cursor.col = cursor.col;
            if place.canvas.is_some() { self.fix_column(); }
            if self.viewport_state.curswant == Some(place.cursor.col) {
                self.viewport_state.curswant = Some(cursor.col);
            }
            self.ensure_horizontal_visible();
        } else if place.curswant.is_none() && self.visual.is_none() {
            self.normal_column();
        } else {
            self.cursor.col = place
                .cursor
                .col
                .min(self.active_line().content_width().saturating_sub(1));
            self.fix_column();
            self.ensure_horizontal_visible();
        }
    }

    fn position_row(&mut self, offset: usize) {
        self.top = self.cursor.row.saturating_sub(offset).min(self.max_top());
        self.normal_column();
        self.ensure_visible();
    }

    pub fn resize(&mut self, width: usize, height: usize) {
        let previous = (self.width, self.review_layout(), self.sidebar_width());
        let dimensions_changed = self.width != width.max(1) || self.height != height.max(1);
        self.width = width.max(1);
        self.height = height.max(1);
        let width_changed = if matches!(self.view, View::Raw(_)) {
            self.width != previous.0
        } else {
            self.review_layout() != previous.1 || self.sidebar_width() != previous.2
        };
        if width_changed {
            self.relayout();
        } else {
            self.top = self.top.min(self.max_top());
            self.ensure_visible();
            self.update_search_scrollbar();
        }
        if let Some(overlay) = &self.overlay {
            let kind = overlay.kind();
            if (kind == OverlayKind::Hint && dimensions_changed)
                || (kind != OverlayKind::Comment && !ui::overlay_fits(self.width, self.height, kind))
            {
                let overlay = self.overlay.take().unwrap();
                self.overlay_key(overlay, "Esc");
            }
        }
        if matches!(self.overlay, Some(Overlay::Comment(_))) {
            self.ensure_visible();
        }
        self.apply_pending_reload();
    }

    pub fn reload(&mut self, source: String) -> bool {
        if self.gesture_active() {
            self.document.pending_reload = (self.doc.source != source).then_some(source);
            if self.document.pending_reload.is_some() {
                self.status = "Reload pending".into();
            } else if self.status == "Reload pending" {
                self.status.clear();
            }
            return true;
        }
        if self.doc.source == source {
            return false;
        }
        let place = self.place();
        let doc = if self.doc.is_source
            && let Some(path) = &self.path
        {
            Document::from_source_file(source, path, self.doc.highlight_lines())
        } else {
            Document::parse_with_icons(source, &self.config, &self.icons)
        };
        let old = std::mem::replace(&mut self.doc, doc);
        let old_source_modes: HashSet<_> = self.document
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
        self.document.source_blocks = self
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
        self.viewport_state.pan.clear();
        self.document.revealed_spoilers.clear();
        self.view = View::Document;
        self.visual = None;
        self.overlay = None;
        if let Some(watch) = &mut self.document.watch {
            watch.accept(self.doc.source.clone());
        }
        self.rebuild();
        self.reposition_place(self.doc.resolve(&place.location.anchor), &place);
        self.refresh_search();
        self.relocate_reviews();
        self.status = "Reloaded".into();
        true
    }

    fn background(&mut self) -> (bool, Action) {
        let mut changed = self.update.poll();
        if let Some(watch) = &mut self.document.watch {
            let result = watch.changed(Instant::now());
            if result.is_ok()
                && let Some(path) = watch.canonical()
                && self.path.as_deref() != Some(path)
            {
                self.path = Some(path.to_path_buf());
                self.document.recorded_position = None;
                changed = true;
            }
            match result {
                Ok(Some(source)) => changed |= self.reload(source),
                Err(error) => {
                    self.document.pending_reload = None;
                    self.status = format!("Reload: {error}");
                    changed = true;
                }
                _ => (),
            }
        }
        if let Some(result) =
            self.clipboard
                .as_ref()
                .and_then(|clipboard| match clipboard.result.try_recv() {
                    Ok(result) => Some(result),
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        Some(ClipboardResult::Unavailable)
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => None,
                })
        {
            self.clipboard = None;
            if let Some(text) = self.next_clipboard.take() {
                self.copy_locally(text);
            } else {
                match result {
                    ClipboardResult::Copied(native) => self.status = format!("Copied ({native})"),
                    ClipboardResult::TimedOut if self.status == "Sent via OSC 52" => {
                        self.status = format!(
                            "Sent via OSC 52 {} local clipboard timed out",
                            self.icons.typo.mid_dot
                        );
                    }
                    ClipboardResult::TimedOut => self.status = "Local clipboard timed out".into(),
                    ClipboardResult::Unavailable => (),
                }
            }
            changed = true;
        }
        let now = Instant::now();
        if self.input
            .pending_y
            .as_ref()
            .is_some_and(|yank| now >= yank.deadline)
        {
            return (true, Action::Copy(self.input.pending_y.take().unwrap().markdown));
        }
        (changed, Action::None)
    }

    fn copy_locally(&mut self, text: String) {
        if let Some(clipboard) = &self.clipboard {
            clipboard.cancel();
            self.next_clipboard = Some(text);
        } else {
            self.clipboard = Clipboard::start(text).ok();
        }
    }

    fn gesture_active(&self) -> bool {
        self.visual.is_some() || self.overlay.is_some() || self.view != View::Document
    }

    fn apply_pending_reload(&mut self) {
        if !self.gesture_active()
            && let Some(source) = self.document.pending_reload.take()
        {
            self.reload(source);
        }
    }

    fn pane_width(&self) -> usize {
        if matches!(self.view, View::Raw(_)) {
            self.width
        } else {
            self.width_for_document()
        }
    }

    fn visible_content_width(&self, line: &Line) -> usize {
        let available = self.pane_width().saturating_sub(line.x);
        let width = line.width.min(available);
        let effective = if width == 0 { available } else { width };
        let prefix_width: usize = line.prefix.iter().map(|g| g.width()).sum();
        effective.saturating_sub(prefix_width)
    }

    fn block_max_overflow(&self, id: usize) -> usize {
        self.viewport_state.block_overflow.get(&id).copied().unwrap_or(0)
    }

    fn last_glyph_col(&self) -> usize {
        let mut col = 0;
        let mut last = 0;
        for glyph in &self.active_line().content {
            if glyph.width() > 0 {
                last = col;
                col += glyph.width();
            }
        }
        last
    }

    fn first_col_at_or_after(&self, min_col: usize) -> usize {
        let mut col = 0;
        let mut last = 0;
        for glyph in &self.active_line().content {
            if glyph.width() > 0 {
                if col >= min_col {
                    return col;
                }
                last = col;
                col += glyph.width();
            }
        }
        last
    }

    fn ensure_horizontal_visible(&mut self) {
        let Some(id) = self.current_block() else {
            return;
        };
        let max_overflow = self.block_max_overflow(id);
        if max_overflow == 0 {
            self.viewport_state.pan.remove(&id);
            return;
        }
        let line = self.active_line();
        if line.content.is_empty() {
            if matches!(self.viewport_state.curswant, None | Some(0)) {
                self.viewport_state.pan.remove(&id);
            }
            return;
        }
        let visible_w = self.visible_content_width(line);
        let glyph_w = self
            .glyph_at_cursor()
            .map_or(1, |glyph| glyph.width().max(1));
        let end_col = self.cursor.col + glyph_w;
        let mut pan = self.viewport_state.pan.get(&id).copied().unwrap_or(0);
        if self.cursor.col < pan {
            pan = self.cursor.col;
        } else if visible_w > 0 && end_col > pan + visible_w {
            pan = end_col.saturating_sub(visible_w).min(self.cursor.col);
        }
        pan = pan.min(max_overflow);
        if pan == 0 {
            self.viewport_state.pan.remove(&id);
        } else {
            self.viewport_state.pan.insert(id, pan);
        }
    }

    fn normal_column(&mut self) {
        let line = self.active_line();
        self.cursor.col = line
            .content_start()
            .saturating_sub(line.x + line.prefix.iter().map(|g| g.width()).sum::<usize>())
            .min(line.content_width().saturating_sub(1));
        self.viewport_state.curswant = None;
        self.ensure_horizontal_visible();
    }

    fn apply_vertical_column(&mut self) {
        let line = self.active_line();
        if line.content.is_empty() {
            self.cursor.col = 0;
            return;
        }
        match self.viewport_state.curswant {
            None if self.visual.is_none() => self.normal_column(),
            want => {
                let want = want.unwrap_or(0);
                self.cursor.col = want.min(line.content_width().saturating_sub(1));
                self.fix_column();
                self.ensure_horizontal_visible();
            }
        }
    }

    fn fix_column(&mut self) {
        let mut at = 0;
        let mut best = 0;
        for glyph in &self.active_line().content {
            if at <= self.cursor.col && glyph.width() > 0 {
                best = at;
            }
            if at > self.cursor.col {
                break;
            }
            at += glyph.width();
        }
        self.cursor.col = best;
    }

    fn move_to(&mut self, row: usize) {
        self.cursor.row = row.min(self.lines.len() - 1);
        self.apply_vertical_column();
        self.query.index = None;
        self.follow();
    }

    fn move_by(&mut self, delta: isize) {
        self.move_to(self.cursor.row.saturating_add_signed(delta));
    }

    fn scroll(&mut self, delta: isize) {
        self.top = self.top.saturating_add_signed(delta).min(self.max_top());
        let end = self.viewport().project(self.top).bottom().saturating_sub(1);
        if self.cursor.row < self.top || self.cursor.row > end {
            self.cursor.row = self
                .cursor
                .row
                .clamp(self.top, end)
                .min(self.lines.len() - 1);
            self.apply_vertical_column();
            self.query.index = None;
            self.ensure_visible();
        }
    }

    fn screen_position(&mut self, fraction: usize) {
        let offset = self.body_height().saturating_sub(1) * fraction / 2;
        self.top = self.top_for_offset(self.cursor.row, offset);
    }

    /// Center the contiguous rendered block, including attachments between its rows.
    /// If the block is too tall, show its header and keep the cursor visible.
    fn center_block(&mut self) {
        let Some(id) = self.current_block().filter(|&id| {
            matches!(
                self.doc.blocks[id].kind,
                Kind::Table(_) | Kind::Code { .. } | Kind::Diagram { .. }
            )
        }) else {
            self.screen_position(1);
            return;
        };

        let row = self.cursor.row;
        let start = self.lines[..row]
            .iter()
            .rposition(|line| line.block != Some(id))
            .map_or(0, |i| i + 1);
        let height = self.body_height();
        // At most one viewport of rows is needed to decide whether the block fits.
        let last = row
            + self.lines[row + 1..]
                .iter()
                .take(height)
                .take_while(|line| line.block == Some(id))
                .count();
        let block_height = if last - start >= height {
            height
        } else {
            self.display_height(start, last) + 1
        };
        self.top = self.top_for_offset(start, height.saturating_sub(block_height) / 2);
        if row - start >= height || self.display_height(start, row) >= height {
            self.cursor.row = start;
            self.normal_column();
            self.query.index = None;
        }
    }


    fn move_column(&mut self, right: bool) {
        let mut edges = self.active_line().content.iter().filter(|g| g.width() > 0)
            .scan(0, |col, glyph| {
                let edge = *col;
                *col += glyph.width();
                Some(edge)
            });
        if let Some(next) = if right {
            edges.find(|&col| col > self.cursor.col)
        } else {
            edges.take_while(|&col| col < self.cursor.col).last()
        } {
            self.cursor.col = next;
            self.viewport_state.curswant = Some(next);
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
                self.viewport_state.curswant = Some(self.cursor.col);
            }
        } else if !self.active_line().content.is_empty() {
            self.viewport_state.curswant = Some(self.cursor.col);
        }
        self.ensure_horizontal_visible();
        self.query.index = None;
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
        let max_overflow = self.block_max_overflow(id);
        if max_overflow == 0 {
            self.viewport_state.pan.remove(&id);
            return;
        }
        let step = if matches!(self.view, View::Zoom(_)) {
            1
        } else {
            4
        };
        let line = self.active_line();
        let active_limit = if line.content.is_empty() {
            max_overflow
        } else {
            max_overflow.min(self.last_glyph_col())
        };
        let current = self.viewport_state.pan.get(&id).copied().unwrap_or(0);
        let next = if right {
            current.saturating_add(step).min(active_limit)
        } else {
            current.saturating_sub(step)
        };
        if next == 0 {
            self.viewport_state.pan.remove(&id);
        } else {
            self.viewport_state.pan.insert(id, next);
        }
        let line = self.active_line();
        if line.content.is_empty() {
            return;
        }
        let visible_w = self.visible_content_width(line);
        let content_w = line.content_width();
        if visible_w > 0 && content_w > 0 {
            let max_col = content_w.saturating_sub(1);
            let min_visible = next.min(max_col);
            let max_visible = next
                .saturating_add(visible_w)
                .saturating_sub(1)
                .min(max_col);
            if self.cursor.col < min_visible {
                self.cursor.col = self.first_col_at_or_after(min_visible);
                self.viewport_state.curswant = Some(self.cursor.col);
            } else {
                let glyph_w = self
                    .glyph_at_cursor()
                    .map_or(1, |glyph| glyph.width().max(1));
                if self.cursor.col + glyph_w > next + visible_w {
                    self.cursor.col = max_visible;
                    self.fix_column();
                    let gw = self
                        .glyph_at_cursor()
                        .map_or(1, |glyph| glyph.width().max(1));
                    if self.cursor.col + gw > next + visible_w
                        && self.cursor.col > min_visible
                        && let Some(prev) = motion::prev_cell_col(self.active_line(), self.cursor.col)
                        && prev >= min_visible
                    {
                        self.cursor.col = prev;
                    }
                    self.viewport_state.curswant = Some(self.cursor.col);
                }
            }
        }
    }

    fn clamp_pan(&mut self) {
        if self.viewport_state.pan.is_empty() {
            return;
        }
        self.viewport_state.pan.retain(|id, offset| {
            *offset = (*offset).min(self.viewport_state.block_overflow.get(id).copied().unwrap_or(0));
            *offset > 0
        });
    }

    fn can_pan(&self) -> bool {
        self.current_block()
            .is_some_and(|id| self.block_max_overflow(id) > 0)
    }

    fn open_view(&mut self, raw: bool) {
        let Some(id) = self.current_block() else {
            return;
        };
        let source = self.source_line();
        if self.view != View::Document {
            return;
        }
        self.document_place = Some(Arc::new(self.place()));
        self.view = if raw { View::Raw(id) } else { View::Zoom(id) };
        self.visual = None;
        self.rebuild();
        self.reposition(source, 0);
        self.refresh_search();
    }

    fn close_view(&mut self) {
        if self.view == View::Footnote {
            self.exit_footnote();
            return;
        }
        if let Some(place) = self.document_place.take() {
            self.view = View::Document;
            self.visual = None;
            self.rebuild();
            self.restore_place(&place);
            self.refresh_search();
        }
    }

    fn restore_place(&mut self, place: &Place) {
        self.viewport_state.pan.clone_from(&place.pan);
        self.clamp_pan();
        let source = self.doc.resolve(&place.location.anchor);
        let same_row = place.canvas.is_none() && self.lines.get(place.cursor.row).is_some_and(|line| {
            if let Some(byte) = place.location.text_byte {
                return position::capture(line, place.cursor.col)
                    == (SourceLine(source), Some(byte), place.location.table_field);
            }
            line.source == source && place.wrapped_byte.is_none_or(|byte| {
                matches!(&line.copy, layout::CopyLine::Text { bytes, .. } if bytes.start == byte)
            })
        });
        if same_row {
            self.cursor = place.cursor;
            self.viewport_state.curswant = place.curswant;
            self.top = place.top.min(self.max_top());
            self.fix_column();
            self.ensure_visible();
            self.ensure_horizontal_visible();
        } else {
            self.reposition_place(source, place);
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

    fn fold_depth(&self, mut id: FoldId) -> usize {
        let mut depth = 0;
        while let Some(parent) = self.doc.folds[id].parent {
            depth += 1;
            id = parent;
        }
        depth
    }

    fn fold_change(&mut self, action: &str) {
        let owner = self.active_line().fold;
        let active = self.source_line();
        let offset = self.cursor.row.saturating_sub(self.top);
        let step_depth = match action {
            "zm" => (0..self.doc.folds.len())
                .filter(|&id| !self.fold_closed(id))
                .map(|id| self.fold_depth(id))
                .max(),
            "zr" => (0..self.doc.folds.len())
                .filter(|&id| self.fold_closed(id))
                .map(|id| self.fold_depth(id))
                .min(),
            _ => None,
        };
        let mut chosen = None;
        let mut changed = false;
        for (id, fold) in self.doc.folds.iter().enumerate() {
            let closed = match action {
                "zM" => Some(true),
                "zR" => Some(false),
                "zm" if step_depth == Some(self.fold_depth(id)) && !self.fold_closed(id) => {
                    Some(true)
                }
                "zr" if step_depth == Some(self.fold_depth(id)) && self.fold_closed(id) => {
                    Some(false)
                }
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
        self.viewport_state.curswant = None;
        self.unfold_to(source);
        self.move_to(layout::closest(&self.lines, source));
    }

    fn section_target(
        &self,
        source: usize,
        forward: bool,
        same: bool,
        count: usize,
    ) -> Option<usize> {
        let level = self
            .active_line()
            .section
            .map(|id| self.doc.sections[id].level);
        let candidates = self.doc.sections.iter().filter_map(|section| {
            let line = *self.doc.folds[section.fold].lines.start();
            let right_side = if forward {
                line > source
            } else {
                line < source
            };
            (right_side && (!same || level.is_none_or(|level| section.level == level)))
                .then_some(line)
        });
        if forward {
            candidates.take(count).last()
        } else {
            candidates.rev().take(count).last()
        }
    }

    fn section_jump(&mut self, forward: bool, same: bool) {
        if self.view == View::Document
            && let Some(target) = self.section_target(self.source_line(), forward, same, 1)
        {
            self.jump_to_source(target, true);
        }
    }

    fn open_prompt(&mut self, kind: PromptKind) {
        if !self.can_open_overlay(OverlayKind::Prompt(kind)) {
            return;
        }
        let (entries, scan_note) = match kind {
            PromptKind::Files => (self.session_entries(), None),
            PromptKind::Links => (self.link_entries(), None),
            PromptKind::Backlinks => self.backlink_entries(),
            _ => (Vec::new(), None),
        };
        self.open_picker(kind, entries, scan_note);
    }

    fn open_picker(
        &mut self,
        kind: PromptKind,
        entries: Vec<links::PickerEntry>,
        scan_note: Option<String>,
    ) {
        if !self.can_open_overlay(OverlayKind::Prompt(kind)) {
            return;
        }
        self.overlay = Some(Overlay::Prompt(Prompt {
            scan_note,
            kind,
            input: String::new(),
            toc_level: 0,
            choice: if kind == PromptKind::Toc {
                self.active_line().section.unwrap_or(0)
            } else {
                0
            },
            origin: self.place(),
            previous_query: if matches!(kind, PromptKind::Search(_)) {
                self.query.clone()
            } else {
                search::Query::default()
            },
            temp_unfolded: Vec::new(),
            entries,
            expanded_search_lines: None,
        }));
    }

    fn can_open_overlay(&mut self, kind: OverlayKind) -> bool {
        if ui::overlay_fits(self.width, self.height, kind) {
            return true;
        }
        let name = match kind {
            OverlayKind::Prompt(PromptKind::Search(_)) => "search",
            OverlayKind::Prompt(PromptKind::Toc) => "outline",
            OverlayKind::Prompt(_) => "picker",
            OverlayKind::Comment => "comment",
            OverlayKind::Reviews => "reviews",
            OverlayKind::Hint => "hints",
            OverlayKind::Preview => "preview",
            OverlayKind::Help => "help",
            OverlayKind::Update => "updates",
        };
        self.status = format!("Too small for {name}");
        false
    }

    fn toc_items(&self, prompt: &Prompt) -> Vec<usize> {
        let mut matches: Vec<_> = self
            .doc
            .sections
            .iter()
            .enumerate()
            .filter_map(|(i, section)| {
                if prompt.toc_level != 0 && section.level != prompt.toc_level {
                    return None;
                }
                navigation::fuzzy(&prompt.input, &self.doc.folds[section.fold].title)
                    .map(|score| (score, i))
            })
            .collect();
        matches.sort_unstable();
        matches.into_iter().map(|(_, id)| id).collect()
    }

    fn prompt_key(&mut self, mut prompt: Prompt, key: &str) -> Action {
        match key {
            "Esc" | "Ctrl-c" => {
                if matches!(prompt.kind, PromptKind::Search(_)) {
                    self.restore_search_folds(&mut prompt);
                    self.query = prompt.previous_query;
                    self.update_search_scrollbar();
                    self.index_visual_search();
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
                        self.clamp_pan();
                        if self.cursor != prompt.origin.cursor {
                            self.previous.push(prompt.origin);
                            self.next.clear();
                        }
                    }
                    PromptKind::Toc => {
                        if let Some(id) = self.toc_items(&prompt).get(prompt.choice) {
                            let fold = &self.doc.folds[self.doc.sections[*id].fold];
                            self.jump_to_source(*fold.lines.start(), true);
                        }
                    }
                    _ => {
                        if let Some(entry) = prompt.filtered().get(prompt.choice) {
                            self.pick(&entry.target);
                        }
                    }
                }
                return Action::None;
            }
            "Left" | "Right" if prompt.kind == PromptKind::Toc => {
                prompt.toc_level = (prompt.toc_level + if key == "Right" { 1 } else { 6 }) % 7;
                prompt.choice = 0;
            }
            "Up" | "Ctrl-p" => {
                prompt.choice = prompt.choice.saturating_sub(1);
            }
            "Down" | "Ctrl-n" | "Tab" => {
                let count = if prompt.kind == PromptKind::Toc {
                    self.toc_items(&prompt).len()
                } else {
                    prompt.filtered().len()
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
            self.update_search(&mut prompt, back);
            self.clamp_pan();
        }
        self.overlay = Some(Overlay::Prompt(prompt));
        Action::None
    }

    fn hints(&mut self, link: bool) {
        if !self.can_open_overlay(OverlayKind::Hint) {
            return;
        }
        let mut links = Vec::new();
        let mut copies = Vec::new();
        let mut blocks = HashSet::new();
        let bottom = self.viewport().project(self.top).bottom();
        for row in self.top..bottom {
            let line = &self.lines[row];
            if link {
                let pan = line
                    .block
                    .and_then(|id| self.viewport_state.pan.get(&id).copied())
                    .unwrap_or(0);
                let width = line
                    .width
                    .saturating_sub(line.prefix.iter().map(|g| g.width()).sum::<usize>());
                let mut col = 0;
                let mut prior = None;
                for glyph in &line.content {
                    if col >= pan
                        && col < pan + width
                        && let Some(target) = glyph.target()
                        && prior != Some(target)
                        && links.len() < 26
                    {
                        links.push((row, col, target.clone()));
                    }
                    prior = glyph.target();
                    col += glyph.width();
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

    fn toggle_table_cards(&mut self) {
        self.config.table_style = if self.active_line().table_cards {
            TableStyle::Grid
        } else {
            TableStyle::Cards
        };
        self.relayout();
    }

    fn set_theme(&mut self, theme: Theme) {
        let previous_syntax = self.palette.syntax;
        self.theme = theme;
        self.palette = Palette::new(theme, self.capabilities.light);
        if self.palette.syntax != previous_syntax {
            self.relayout();
        }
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
            Overlay::Comment(modal) => self.comment_modal_key(modal, key),
            Overlay::Reviews(picker) => self.review_picker_key(picker, key),
            Overlay::Hint { links, copies } => {
                if let Some(ch) = alphabet_key(key) {
                    let index = (ch as u8 - b'a') as usize;
                    if let Some((row, col, target)) = links.get(index) {
                        self.move_to(*row);
                        self.cursor.col = *col;
                        self.viewport_state.curswant = Some(*col);
                        self.ensure_horizontal_visible();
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
                    let last_page = ui::preview_rows(self, &body)
                        .len()
                        .saturating_sub(self.height.saturating_sub(4).max(1));
                    let offset = offset.min(last_page);
                    let offset = if matches!(key, "j" | "Down") {
                        (offset + 1).min(last_page)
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
                        (offset + 1).min(ui::help_max_offset(self))
                    } else {
                        offset.saturating_sub(1)
                    }));
                }
                Action::None
            }
            Overlay::Update(mut state) => {
                let lang = self.update.lang;
                match key {
                    "Esc" | "q" | "Ctrl-c" => {
                        if state.whats_new {
                            self.update.mark_seen();
                        }
                        Action::None
                    }
                    "j" | "Down" | "Ctrl-n" => {
                        let max = ui::update_max_offset(self, &state);
                        state.offset = (state.offset + 1).min(max);
                        self.overlay = Some(Overlay::Update(state));
                        Action::None
                    }
                    "k" | "Up" | "Ctrl-p" => {
                        state.offset = state.offset.saturating_sub(1);
                        self.overlay = Some(Overlay::Update(state));
                        Action::None
                    }
                    "PageDown" | "Space" | "Ctrl-d" | "Ctrl-f" => {
                        let max = ui::update_max_offset(self, &state);
                        state.offset = (state.offset + 8).min(max);
                        self.overlay = Some(Overlay::Update(state));
                        Action::None
                    }
                    "PageUp" | "Ctrl-u" | "Ctrl-b" => {
                        state.offset = state.offset.saturating_sub(8);
                        self.overlay = Some(Overlay::Update(state));
                        Action::None
                    }
                    "g" | "Home" => {
                        state.offset = 0;
                        self.overlay = Some(Overlay::Update(state));
                        Action::None
                    }
                    "G" | "End" => {
                        state.offset = ui::update_max_offset(self, &state);
                        self.overlay = Some(Overlay::Update(state));
                        Action::None
                    }
                    "m" => {
                        match update::install_manuals(None) {
                            Ok(res) => {
                                state.manual_status = update::manual_status(None);
                                let short = update::abbreviate_home(&res.base_dir);
                                state.manual_feedback = Some((
                                    true,
                                    match lang {
                                        Lang::En => {
                                            format!("Installed EN & ZH manuals to {short}")
                                        }
                                        Lang::Zh => {
                                            format!("已安装中英文手册至 {short}")
                                        }
                                    },
                                ));
                            }
                            Err(err) => {
                                state.manual_feedback = Some((
                                    false,
                                    match lang {
                                        Lang::En => format!("Manual install failed: {err}"),
                                        Lang::Zh => format!("手册安装失败: {err}"),
                                    },
                                ));
                            }
                        }
                        self.overlay = Some(Overlay::Update(state));
                        Action::None
                    }
                    "y" => {
                        let cmd = self.update.install.upgrade_command();
                        self.overlay = Some(Overlay::Update(state));
                        match cmd {
                            Some(cmd) => Action::Copy(cmd),
                            None => {
                                self.status = self.update.install.upgrade_hint(lang);
                                Action::None
                            }
                        }
                    }
                    "r" => {
                        self.update.trigger_refresh();
                        self.overlay = Some(Overlay::Update(state));
                        Action::None
                    }
                    "d" => {
                        if let Some(ver) =
                            self.update.remote_update_version().map(str::to_owned)
                        {
                            self.update.dismiss_remote();
                            if state.whats_new {
                                self.update.mark_seen();
                            }
                            self.status = match lang {
                                Lang::En => format!("Dismissed update notice for v{ver}"),
                                Lang::Zh => format!("已忽略 v{ver} 更新提醒"),
                            };
                        } else {
                            self.overlay = Some(Overlay::Update(state));
                        }
                        Action::None
                    }
                    _ => {
                        self.overlay = Some(Overlay::Update(state));
                        Action::None
                    }
                }
            }
        }
    }

    fn take_count(&mut self) -> usize {
        self.input.motion_count.take().unwrap_or(1).max(1)
    }

    fn yank_selection(&mut self, selection: Selection) -> Action {
        let (start, end) = (
            selection.anchor.row.min(selection.end.row),
            selection.anchor.row.max(selection.end.row),
        );
        if self.lines[start..=end]
            .iter()
            .any(|line| matches!(line.copy, layout::CopyLine::Table { .. }))
        {
            self.input.pending_y = Some(TableYank {
                deadline: Instant::now() + Duration::from_millis(380),
                markdown: layout::semantic_copy(&self.doc, &self.lines, selection, false),
                tsv: layout::semantic_copy(&self.doc, &self.lines, selection, true),
                csv: layout::semantic_copy_as(
                    &self.doc,
                    &self.lines,
                    selection,
                    layout::table::CopyFormat::Csv,
                ),
            });
            let dot = self.icons.typo.mid_dot.as_ref();
            self.status = format!("y {dot} Markdown   yt {dot} TSV   yc {dot} CSV");
            return Action::None;
        }
        Action::Copy(layout::semantic_copy(&self.doc, &self.lines, selection, false))
    }

    fn apply_motion(&mut self, key: &str, count: usize, for_operator: bool) -> Option<motion::MotionKind> {
        use motion::MotionKind;
        match key {
            "j" | "Down" => {
                self.move_by(count as isize);
                Some(MotionKind::Linewise)
            }
            "k" | "Up" => {
                self.move_by(-(count as isize));
                Some(MotionKind::Linewise)
            }
            "h" | "Left" => {
                for _ in 0..count {
                    self.move_column(false);
                }
                Some(MotionKind::Exclusive)
            }
            "l" | "Right" => {
                for _ in 0..count {
                    self.move_column(true);
                }
                Some(MotionKind::Exclusive)
            }
            "0" => {
                self.cursor.col = 0;
                self.viewport_state.curswant = Some(0);
                self.ensure_horizontal_visible();
                self.query.index = None;
                Some(MotionKind::Exclusive)
            }
            "^" => {
                self.cursor.col = motion::first_non_blank(self.active_line());
                self.viewport_state.curswant = Some(self.cursor.col);
                self.ensure_horizontal_visible();
                self.query.index = None;
                Some(MotionKind::Exclusive)
            }
            "$" => {
                if count > 1 {
                    self.move_by((count - 1) as isize);
                }
                self.cursor.col = motion::line_end(self.active_line());
                self.fix_column();
                self.viewport_state.curswant = Some(usize::MAX);
                self.ensure_horizontal_visible();
                self.query.index = None;
                Some(MotionKind::Inclusive)
            }
            "w" | "W" => {
                let big = key == "W";
                for step in 0..count {
                    let op_last = for_operator && step + 1 == count;
                    self.cursor = motion::step_word_forward(&self.lines, self.cursor, big, op_last);
                }
                self.viewport_state.curswant = Some(self.cursor.col);
                self.query.index = None;
                self.follow();
                self.ensure_horizontal_visible();
                Some(MotionKind::Exclusive)
            }
            "b" | "B" => {
                let big = key == "B";
                for _ in 0..count {
                    self.cursor = motion::step_word_backward(&self.lines, self.cursor, big);
                }
                self.viewport_state.curswant = Some(self.cursor.col);
                self.query.index = None;
                self.follow();
                self.ensure_horizontal_visible();
                Some(MotionKind::Exclusive)
            }
            "e" | "E" => {
                let big = key == "E";
                for _ in 0..count {
                    self.cursor = motion::step_word_end_forward(&self.lines, self.cursor, big);
                }
                self.viewport_state.curswant = Some(self.cursor.col);
                self.query.index = None;
                self.follow();
                self.ensure_horizontal_visible();
                Some(MotionKind::Inclusive)
            }
            "{" => {
                for _ in 0..count {
                    self.paragraph(false);
                }
                Some(MotionKind::Linewise)
            }
            "}" => {
                for _ in 0..count {
                    self.paragraph(true);
                }
                Some(MotionKind::Linewise)
            }
            "G" => {
                self.move_to(self.lines.len() - 1);
                Some(MotionKind::Linewise)
            }
            "H" => {
                self.screen_row(0);
                Some(MotionKind::Linewise)
            }
            "M" => {
                self.screen_row(1);
                Some(MotionKind::Linewise)
            }
            "L" => {
                self.screen_row(2);
                Some(MotionKind::Linewise)
            }
            "%" => {
                if let Some(target) = motion::matching_bracket(&self.lines, self.cursor) {
                    self.cursor = target;
                    self.viewport_state.curswant = Some(self.cursor.col);
                    self.query.index = None;
                    self.follow();
                    self.ensure_horizontal_visible();
                    Some(MotionKind::Inclusive)
                } else {
                    None
                }
            }
            ";" | "," => {
                let mut search = self.input.last_char_search?;
                if key == "," {
                    search.forward = !search.forward;
                }
                let col =
                    motion::find_char(self.active_line(), self.cursor.col, search, count, true)?;
                self.cursor.col = col;
                self.viewport_state.curswant = Some(col);
                self.ensure_horizontal_visible();
                self.query.index = None;
                Some(if search.forward {
                    MotionKind::Inclusive
                } else {
                    MotionKind::Exclusive
                })
            }
            _ => None,
        }
    }

    fn apply_prefixed_motion(
        &mut self,
        prefix: PrefixKey,
        key: &str,
        count: usize,
        operator: bool,
    ) -> Option<motion::MotionKind> {
        use motion::MotionKind;
        match (prefix, key) {
            (PrefixKey::Go, "g") => {
                self.move_to(0);
                Some(MotionKind::Linewise)
            }
            (PrefixKey::Go, "e" | "E") => {
                let big = key == "E";
                for _ in 0..count {
                    self.cursor = motion::step_word_end_backward(&self.lines, self.cursor, big);
                }
                self.viewport_state.curswant = Some(self.cursor.col);
                self.query.index = None;
                self.follow();
                self.ensure_horizontal_visible();
                Some(MotionKind::Inclusive)
            }
            (PrefixKey::Go, "_") => {
                if count > 1 {
                    self.move_by((count - 1) as isize);
                }
                self.cursor.col = motion::last_non_blank(self.active_line());
                self.viewport_state.curswant = Some(self.cursor.col);
                self.ensure_horizontal_visible();
                self.query.index = None;
                Some(MotionKind::Inclusive)
            }
            (PrefixKey::Next, "]" | "h") | (PrefixKey::Previous, "[" | "h") => {
                let forward = prefix == PrefixKey::Next;
                if operator {
                    let line =
                        self.section_target(self.source_line(), forward, key != "h", count)?;
                    let visible = self
                        .doc
                        .folds
                        .iter()
                        .enumerate()
                        .filter(|(id, fold)| {
                            *fold.lines.start() < line
                                && fold.lines.contains(&line)
                                && self.fold_closed(*id)
                        })
                        .map(|(_, fold)| *fold.lines.start())
                        .min()
                        .unwrap_or(line);
                    self.cursor.row = layout::closest(&self.lines, visible);
                } else {
                    for _ in 0..count {
                        self.section_jump(forward, key != "h");
                    }
                }
                Some(MotionKind::Linewise)
            }
            (PrefixKey::FindChar { forward, till }, key) => {
                let ch = if key == "Space" {
                    ' '
                } else if key.chars().count() == 1 {
                    key.chars().next()?
                } else {
                    return None;
                };
                let search = motion::CharSearch { ch, forward, till };
                self.input.last_char_search = Some(search);
                let col =
                    motion::find_char(self.active_line(), self.cursor.col, search, count, false)?;
                self.cursor.col = col;
                self.viewport_state.curswant = Some(col);
                self.ensure_horizontal_visible();
                self.query.index = None;
                Some(if forward {
                    MotionKind::Inclusive
                } else {
                    MotionKind::Exclusive
                })
            }
            _ => None,
        }
    }

    fn prefixed(&mut self, prefix: PrefixKey, key: &str) -> bool {
        let count = self.take_count();
        if self
            .apply_prefixed_motion(prefix, key, count, false)
            .is_some()
        {
            return true;
        }
        match (prefix, key) {
            (PrefixKey::Fold, "a" | "c" | "o" | "C" | "O" | "M" | "R" | "m" | "r") => {
                if self.view != View::Document {
                    self.close_view();
                }
                self.fold_change(&format!("z{key}"));
            }
            (PrefixKey::Fold, "z") => self.screen_position(1),
            (PrefixKey::Fold, "Z") => self.center_block(),
            (PrefixKey::Fold, "t") => self.screen_position(0),
            (PrefixKey::Fold, "b") => self.screen_position(2),
            (PrefixKey::Fold, "h") => {
                if self.can_pan() {
                    for _ in 0..count {
                        self.pan(false);
                    }
                }
            }
            (PrefixKey::Fold, "l") => {
                if self.can_pan() {
                    for _ in 0..count {
                        self.pan(true);
                    }
                }
            }
            (PrefixKey::Fold, "f") => self.viewport_state.focus = !self.viewport_state.focus,
            (PrefixKey::Fold, "i") => {
                self.config.org_indent = !self.config.org_indent;
                self.relayout();
                self.status = format!(
                    "Org guides: {}",
                    if self.config.org_indent { "on" } else { "off" }
                );
            }
            (PrefixKey::Fold, "I") => {
                self.config.section_indent = !self.config.section_indent;
                self.relayout();
                self.status = format!(
                    "Section indent: {}",
                    if self.config.section_indent { "on" } else { "off" }
                );
            }
            (PrefixKey::Fold, "-") => {
                self.config.section_rule = !self.config.section_rule;
                self.relayout();
                self.status = format!(
                    "Section micro-rules: {}",
                    if self.config.section_rule { "on" } else { "off" }
                );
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
            (PrefixKey::Fold, "B") => {
                self.config.table_border = match self.config.table_border {
                    TableBorder::Booktabs => TableBorder::Minimal,
                    TableBorder::Minimal => TableBorder::Box,
                    TableBorder::Box => TableBorder::Booktabs,
                };
                self.relayout();
                self.status = format!("Table border: {:?}", self.config.table_border);
            }
            (PrefixKey::Fold, "v") => {
                self.toggle_table_cards();
            }
            (PrefixKey::Fold, "K") => {
                self.config.card_style = match self.config.card_style {
                    CardStyle::Rule => CardStyle::Bands,
                    CardStyle::Bands => CardStyle::Rule,
                };
                self.relayout();
                self.status = format!("Card style: {:?}", self.config.card_style);
            }
            (PrefixKey::Fold, "L") => {
                self.config.list_spacing = match self.config.list_spacing {
                    ListSpacing::Structural => ListSpacing::Source,
                    ListSpacing::Source => ListSpacing::Wrapped,
                    ListSpacing::Wrapped => ListSpacing::Structural,
                };
                self.relayout();
                self.status = format!("List spacing: {:?}", self.config.list_spacing);
            }
            (PrefixKey::Mark, key) if alphabet_key(key).is_some() => {
                self.document.marks
                    .insert(alphabet_key(key).unwrap(), self.location().anchor);
                self.status = format!("Mark {key} set");
            }
            (PrefixKey::Recall, key) if alphabet_key(key).is_some() => {
                if let Some(anchor) = self.document.marks.get(&alphabet_key(key).unwrap()) {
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
        self.input.operator = None;
        self.input.motion_count = None;
        if let Some((_, current)) = self.visual
            && current == linewise
        {
            self.visual = None;
        } else {
            if !linewise && self.viewport_state.curswant.is_none() && self.cursor.col > 0 {
                self.viewport_state.curswant = Some(self.cursor.col);
            }
            self.visual = Some((
                self.visual.map_or(self.cursor, |(anchor, _)| anchor),
                linewise,
            ));
        }
    }

    fn operator_key(&mut self, key: &str) -> Action {
        if matches!(key, "Esc" | "Ctrl-c") {
            self.input.operator = None;
            self.input.motion_count = None;
            self.input.prefix = None;
            return Action::None;
        }
        if let Some(prefix) = self.input.prefix.take() {
            let count = self.take_count();
            self.input.operator = None;
            if let PrefixKey::TextObject { around } = prefix {
                if let Some(selection) =
                    motion::text_object(&self.lines, self.cursor, around, key, count)
                {
                    return self.yank_selection(selection);
                }
                return Action::None;
            }
            let origin = self.cursor;
            let origin_top = self.top;
            let origin_curswant = self.viewport_state.curswant;
            let origin_pan = self.viewport_state.pan.clone();
            if let Some(kind) = self.apply_prefixed_motion(prefix, key, count, true) {
                let end = self.cursor;
                self.cursor = origin;
                self.top = origin_top;
                self.viewport_state.curswant = origin_curswant;
                self.viewport_state.pan = origin_pan;
                if let Some(selection) =
                    motion::selection_for_motion(&self.lines, origin, end, kind)
                {
                    return self.yank_selection(selection);
                }
            } else {
                self.cursor = origin;
                self.top = origin_top;
                self.viewport_state.curswant = origin_curswant;
                self.viewport_state.pan = origin_pan;
            }
            return Action::None;
        }
        if let Some(digit) = digit_key(key)
            && (digit > 0 || self.input.motion_count.is_some())
        {
            let next = self.input
                .motion_count
                .unwrap_or(0)
                .saturating_mul(10)
                .saturating_add(digit)
                .min(9999);
            self.input.motion_count = Some(next);
            return Action::None;
        }
        match key {
            "y" => {
                let count = self.take_count();
                self.input.operator = None;
                let end_row = (self.cursor.row + count - 1).min(self.lines.len() - 1);
                let selection = Selection {
                    anchor: Cursor {
                        row: self.cursor.row,
                        col: 0,
                    },
                    end: Cursor {
                        row: end_row,
                        col: 0,
                    },
                    linewise: true,
                };
                return self.yank_selection(selection);
            }
            "i" => {
                self.input.prefix = Some(PrefixKey::TextObject { around: false });
                return Action::None;
            }
            "a" => {
                self.input.prefix = Some(PrefixKey::TextObject { around: true });
                return Action::None;
            }
            "f" | "F" | "t" | "T" => {
                self.input.prefix = Some(PrefixKey::FindChar {
                    forward: matches!(key, "f" | "t"),
                    till: matches!(key, "t" | "T"),
                });
                return Action::None;
            }
            "g" => {
                self.input.prefix = Some(PrefixKey::Go);
                return Action::None;
            }
            "]" => {
                self.input.prefix = Some(PrefixKey::Next);
                return Action::None;
            }
            "[" => {
                self.input.prefix = Some(PrefixKey::Previous);
                return Action::None;
            }
            _ => (),
        }
        let count = self.take_count();
        self.input.operator = None;
        let origin = self.cursor;
        let origin_top = self.top;
        let origin_curswant = self.viewport_state.curswant;
        let origin_pan = self.viewport_state.pan.clone();
        if let Some(kind) = self.apply_motion(key, count, true) {
            let end = self.cursor;
            self.cursor = origin;
            self.top = origin_top;
            self.viewport_state.curswant = origin_curswant;
            self.viewport_state.pan = origin_pan;
            if let Some(selection) = motion::selection_for_motion(&self.lines, origin, end, kind) {
                return self.yank_selection(selection);
            }
        } else {
            self.cursor = origin;
            self.top = origin_top;
            self.viewport_state.curswant = origin_curswant;
            self.viewport_state.pan = origin_pan;
        }
        Action::None
    }

    fn draft_hidden(&self) -> bool {
        matches!(self.overlay, Some(Overlay::Comment(_)))
            && !ui::overlay_fits(self.width, self.height, OverlayKind::Comment)
    }

    pub fn key(&mut self, key: &str) -> Action {
        if self.draft_hidden() {
            return Action::None;
        }
        if self.overlay.is_none() && self.input.pending_y.is_none() && self.document.pending_reload.is_none() {
            self.status.clear();
        }
        let review = matches!(self.overlay, Some(Overlay::Comment(_) | Overlay::Reviews(_)));
        let action = self.handle_key(key);
        if review && self.overlay.is_none() && self.trace_dock_height() > 0 {
            self.ensure_visible();
        }
        if let Action::Copy(text) = &action
            && !text.is_empty()
        {
            self.last_yank = Some(text.clone());
        }
        self.apply_pending_reload();
        action
    }

    fn handle_key(&mut self, key: &str) -> Action {
        if self.input.pending_y.is_some() && matches!(key, "t" | "c") {
            let yank = self.input.pending_y.take().unwrap();
            return Action::Copy(if key == "t" { yank.tsv } else { yank.csv });
        }
        if let Some(yank) = &mut self.input.pending_y {
            yank.deadline = Instant::now();
        }
        if let Some(overlay) = self.overlay.take() {
            return self.overlay_key(overlay, key);
        }
        if self.input.operator.is_some() {
            return self.operator_key(key);
        }
        if let Some(prefix) = self.input.prefix.take() {
            if let PrefixKey::TextObject { around } = prefix {
                let count = self.take_count();
                if let Some(sel) =
                    motion::text_object(&self.lines, self.cursor, around, key, count)
                {
                    self.visual = Some((sel.anchor, sel.linewise));
                    self.cursor = sel.end;
                    self.viewport_state.curswant = Some(self.cursor.col);
                    self.follow();
                    self.ensure_horizontal_visible();
                }
                return Action::None;
            }
            match (prefix, key) {
                (PrefixKey::Go, "D") => {
                    self.toggle_trace();
                    return Action::None;
                }
                (PrefixKey::Go, "f") => return self.follow_at_cursor(),
                (PrefixKey::Go, "x") => return self.open_at_cursor(),
                (PrefixKey::Go, "y") => return self.yank_target(),
                (PrefixKey::Go, "c") => {
                    self.hints(false);
                    return Action::None;
                }
                (PrefixKey::Go, "r") => {
                    self.open_review_picker();
                    return Action::None;
                }
                (PrefixKey::Go, "R") => {
                    let before = self.review_layout();
                    self.reviews_expanded = !self.reviews_expanded;
                    if self.review_layout() != before {
                        self.relayout();
                    }
                    self.ensure_visible();
                    self.status = if self.reviews_expanded {
                        "Reviews expanded".into()
                    } else {
                        "Reviews collapsed".into()
                    };
                    return Action::None;
                }
                (PrefixKey::Go, "Y") => return self.export_reviews_copy(),
                (PrefixKey::Go, "l") => {
                    self.open_prompt(PromptKind::Links);
                    return Action::None;
                }
                (PrefixKey::Go, "b") => {
                    self.open_prompt(PromptKind::Backlinks);
                    return Action::None;
                }
                (PrefixKey::Go, "s") => {
                    self.toggle_spoiler(false);
                    return Action::None;
                }
                (PrefixKey::Go, "U") => {
                    self.open_update_overlay(false);
                    return Action::None;
                }
                (PrefixKey::Next | PrefixKey::Previous, "l") => {
                    self.link_jump(prefix == PrefixKey::Next);
                    return Action::None;
                }
                (PrefixKey::Next | PrefixKey::Previous, "c") => {
                    self.jump_review(prefix == PrefixKey::Next);
                    return Action::None;
                }
                _ => (),
            }
            if self.prefixed(prefix, key) {
                return Action::None;
            }
        }
        if self.view != View::Document
            && (matches!(key, "Esc" | "q")
                || (matches!(self.view, View::Raw(_)) && matches!(key, "R" | "Enter")))
        {
            self.close_view();
            return Action::None;
        }
        if let Some(selection) = self.selection() {
            if let Some(digit) = digit_key(key)
                && (digit > 0 || self.input.motion_count.is_some())
            {
                let next = self.input
                    .motion_count
                    .unwrap_or(0)
                    .saturating_mul(10)
                    .saturating_add(digit)
                    .min(9999);
                self.input.motion_count = Some(next);
                return Action::None;
            }
            match key {
                "y" => {
                    self.visual = None;
                    self.input.motion_count = None;
                    return self.yank_selection(selection);
                }
                "c" => {
                    self.visual = None;
                    self.input.motion_count = None;
                    self.open_comment_from_selection(selection);
                    return Action::None;
                }
                "o" | "O" => {
                    if let Some((anchor, linewise)) = self.visual {
                        let current = self.cursor;
                        self.visual = Some((current, linewise));
                        self.cursor = anchor;
                        self.viewport_state.curswant = Some(self.cursor.col);
                        self.follow();
                        self.ensure_horizontal_visible();
                    }
                    self.input.motion_count = None;
                    return Action::None;
                }
                "i" => {
                    self.input.prefix = Some(PrefixKey::TextObject { around: false });
                    return Action::None;
                }
                "a" => {
                    self.input.prefix = Some(PrefixKey::TextObject { around: true });
                    return Action::None;
                }
                "f" | "F" | "t" | "T" => {
                    self.input.prefix = Some(PrefixKey::FindChar {
                        forward: matches!(key, "f" | "t"),
                        till: matches!(key, "t" | "T"),
                    });
                    return Action::None;
                }
                "e" | "E" | "w" | "W" | "b" | "B" | "^" | "$" | "0" | "j" | "k" | "Down" | "Up"
                | "h" | "l" | "Left" | "Right" | "{" | "}" | "%" | ";" | "," => {
                    let count = self.take_count();
                    let _ = self.apply_motion(key, count, false);
                    return Action::None;
                }
                _ => (),
            }
        }
        match key {
            "q" | "Ctrl-c" => return Action::Quit,
            "Esc" => {
                self.visual = None;
                self.input.operator = None;
                self.input.motion_count = None;
                self.status.clear();
                self.input.key_pending.clear();
            }
            "y" => {
                self.input.operator = Some(PendingOperator::Yank);
                self.input.motion_count = None;
            }
            "j" | "Down" => self.move_by(1),
            "k" | "Up" => self.move_by(-1),
            "h" | "Left" => self.move_column(false),
            "l" | "Right" => self.move_column(true),
            "W" if matches!(self.current_kind(), Some(Kind::Code { .. } | Kind::SourceFile { .. })) => {
                self.config.code_wrap = !self.config.code_wrap;
                self.viewport_state.pan.clear();
                self.relayout();
            }
            "w" | "W" | "b" | "B" | "E" | "0" | "^" | "$" | "{" | "}" | "%" | ";" | "," => {
                let _ = self.apply_motion(key, 1, false);
            }
            "F" => {
                self.input.prefix = Some(PrefixKey::FindChar {
                    forward: false,
                    till: false,
                });
            }
            "Ctrl-d" => self.move_by((self.body_height() / 2).max(1) as isize),
            "Ctrl-u" => self.move_by(-((self.body_height() / 2).max(1) as isize)),
            "Ctrl-f" | "Space" | "PageDown" => self.move_by(self.body_height() as isize),
            "Ctrl-b" | "PageUp" => self.move_by(-(self.body_height() as isize)),
            "Ctrl-e" => self.scroll(1),
            "Ctrl-y" => self.scroll(-1),
            "H" => self.screen_row(0),
            "M" => self.screen_row(1),
            "L" => self.screen_row(2),
            "g" => self.input.prefix = Some(PrefixKey::Go),
            "Home" => self.move_to(0),
            "G" | "End" => self.move_to(self.lines.len() - 1),
            "z" => self.input.prefix = Some(PrefixKey::Fold),
            "Tab" => self.fold_change("za"),
            "1" | "2" | "3" | "4" | "5" | "6" => self.fold_change(key),
            "v" => self.enter_visual(false),
            "V" => self.enter_visual(true),
            "c" => self.open_comment_at_cursor(),
            "Y" => return Action::Copy(self.raw_section()),
            "R" if matches!(self.current_kind(), Some(Kind::Code { .. } | Kind::SourceFile { .. })) => self.open_view(true),
            "t" => self.open_prompt(PromptKind::Toc),
            "T" if matches!(self.current_kind(), Some(Kind::Table(_))) => {
                self.toggle_table_cards();
            }
            "T" => {
                self.viewport_state.sidebar = !self.viewport_state.sidebar;
                self.relayout();
            }
            "r" => self.open_prompt(PromptKind::Files),
            "/" => self.open_prompt(PromptKind::Search(false)),
            "?" => self.open_prompt(PromptKind::Search(true)),
            "F1" => {
                if self.can_open_overlay(OverlayKind::Help) {
                    self.overlay = Some(Overlay::Help(0));
                }
            }
            "n" => {
                self.search_next(false);
                self.clamp_pan();
            }
            "N" => {
                self.search_next(true);
                self.clamp_pan();
            }
            "*" => {
                self.word_search(false);
                self.clamp_pan();
            }
            "#" if self
                .current_kind()
                .is_some_and(|kind| kind.snippet().is_some()) =>
            {
                self.config.line_numbers = !self.config.line_numbers;
                self.relayout();
            }
            "#" => {
                self.word_search(true);
                self.clamp_pan();
            }
            "]" => self.input.prefix = Some(PrefixKey::Next),
            "[" => self.input.prefix = Some(PrefixKey::Previous),
            "m" => self.input.prefix = Some(PrefixKey::Mark),
            "'" => self.input.prefix = Some(PrefixKey::Recall),
            "Ctrl-o" => self.history(true),
            "Ctrl-i" | "Alt-i" => self.history(false),
            "f" => self.hints(true),
            "K" if self.preview_edges() => (),
            "K" => self.preview(),
            "Enter" => {
                if self.toggle_spoiler(true) {
                    return Action::None;
                }
                if let Some(target) = self.current_target() {
                    return self.activate(target);
                }
                if matches!(self.current_kind(), Some(Kind::Table(_) | Kind::Diagram { .. }))
                    || (self.config.kitty_math && matches!(self.current_kind(), Some(Kind::Math { .. })))
                {
                    self.open_view(false);
                }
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
                    if !self.document.source_blocks.remove(&id) {
                        self.document.source_blocks.insert(id);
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
            Some(
                Overlay::Prompt(_)
                    | Overlay::Comment(_)
                    | Overlay::Reviews(_)
                    | Overlay::Hint { .. }
                    | Overlay::Update(_),
            )
        ) || self.config.keys.is_empty()
        {
            return self.key(key);
        }
        self.input.key_pending.push(key.into());
        let sequence = self.input.key_pending.join(" ");
        if let Some(mapping) = self.config.keys.get(&sequence).cloned() {
            self.input.key_pending.clear();
            return self.run_mapping(&mapping);
        }
        if self.config.keys.keys().any(|binding| {
            binding
                .strip_prefix(&sequence)
                .is_some_and(|rest| rest.starts_with(' '))
        }) {
            return Action::None;
        }
        let pending = std::mem::take(&mut self.input.key_pending);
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
                    if let Some(id) = ui::sidebar_section(self, y) {
                        let section = &self.doc.sections[id];
                        self.jump_to_source(*self.doc.folds[section.fold].lines.start(), true);
                    }
                } else if let Some(row) = self.hit_row(y) {
                    let line = &self.lines[row];
                    let pan = line
                        .block
                        .and_then(|id| self.viewport_state.pan.get(&id).copied())
                        .unwrap_or(0);
                    let origin = viewport::ContentOrigin::new(line, self.sidebar_width(), pan);
                    self.move_to(row);
                    self.cursor.col = origin.document(viewport::ScreenCol(x)).0;
                    self.fix_column();
                    self.viewport_state.curswant = Some(self.cursor.col);
                    self.ensure_horizontal_visible();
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

fn digit_key(key: &str) -> Option<usize> {
    (key.len() == 1 && key.as_bytes()[0].is_ascii_digit())
        .then(|| usize::from(key.as_bytes()[0] - b'0'))
}

fn event_key(event: KeyEvent) -> Option<String> {
    if event.kind == KeyEventKind::Release {
        return None;
    }
    let is_ctrl = event.modifiers.contains(KeyModifiers::CONTROL);
    let is_alt = event.modifiers.contains(KeyModifiers::ALT);
    let is_shift = event.modifiers.contains(KeyModifiers::SHIFT);
    let key = match event.code {
        KeyCode::Char(c) if is_ctrl => return Some(format!("Ctrl-{}", c.to_ascii_lowercase())),
        KeyCode::Char(c) if is_alt => {
            return Some(format!("Alt-{c}"));
        }
        KeyCode::Char(' ') => "Space",
        KeyCode::Char(c) => return Some(c.to_string()),
        KeyCode::Tab if is_ctrl => "Ctrl-i",
        KeyCode::Tab => "Tab",
        KeyCode::BackTab => "BackTab",
        KeyCode::Enter if is_alt => "Alt-Enter",
        KeyCode::Enter if is_shift => "Shift-Enter",
        KeyCode::Enter => "Enter",
        KeyCode::Esc => "Esc",
        KeyCode::Backspace if is_alt => "Alt-Backspace",
        KeyCode::Backspace => "Backspace",
        KeyCode::Delete if is_alt => "Alt-Delete",
        KeyCode::Delete => "Delete",
        KeyCode::Up => "Up",
        KeyCode::Down => "Down",
        KeyCode::Left if is_ctrl => "Ctrl-Left",
        KeyCode::Left if is_alt => "Alt-Left",
        KeyCode::Left => "Left",
        KeyCode::Right if is_ctrl => "Ctrl-Right",
        KeyCode::Right if is_alt => "Alt-Right",
        KeyCode::Right => "Right",
        KeyCode::PageUp => "PageUp",
        KeyCode::PageDown => "PageDown",
        KeyCode::Home => "Home",
        KeyCode::End => "End",
        KeyCode::F(1) => "F1",
        _ => return None,
    };
    Some(key.into())
}

const INPUT_POLL: Duration = Duration::from_millis(20);
const ESCAPE_WINDOW: Duration = Duration::from_millis(120);

fn poll_event(timeout: Duration) -> io::Result<Option<Event>> {
    match event::poll(timeout).and_then(|ready| ready.then(event::read).transpose()) {
        Err(error) if error.kind() == io::ErrorKind::Interrupted => Ok(None),
        result => result,
    }
}

fn poll_until(deadline: Instant) -> io::Result<Option<Event>> {
    while terminal::pending_signal().is_none()
        && let Some(remaining) = deadline.checked_duration_since(Instant::now())
    {
        if let Some(input) = poll_event(remaining.min(INPUT_POLL))? {
            return Ok(Some(input));
        }
    }
    Ok(None)
}

fn escape_byte(event: &Event) -> Option<u8> {
    if let Event::Key(key) = event
        && key.kind == KeyEventKind::Press
        && (key.modifiers - KeyModifiers::SHIFT).is_empty()
        && let KeyCode::Char(ch) = key.code
        && ch.is_ascii()
    {
        Some(ch as u8)
    } else {
        None
    }
}

fn escape_navigation(prefix: u8, params: &[u8], end: u8) -> Option<KeyCode> {
    if prefix == b'O' && !params.is_empty() {
        return None;
    }
    let (param, modifier) = params
        .iter()
        .position(|&byte| byte == b';')
        .map_or((params, None), |split| {
            (&params[..split], Some(&params[split + 1..]))
        });
    if modifier
        .is_some_and(|modifier| modifier.is_empty() || !modifier.iter().all(u8::is_ascii_digit))
    {
        return None;
    }
    Some(match (param, end) {
        (b"" | b"1", b'A') => KeyCode::Up,
        (b"" | b"1", b'B') => KeyCode::Down,
        (b"" | b"1", b'C') => KeyCode::Right,
        (b"" | b"1", b'D') => KeyCode::Left,
        (b"" | b"1", b'H') | (b"1", b'~') => KeyCode::Home,
        (b"" | b"1", b'F') | (b"4", b'~') => KeyCode::End,
        (b"5", b'~') => KeyCode::PageUp,
        (b"6", b'~') => KeyCode::PageDown,
        (b"", b'P') if prefix == b'O' => KeyCode::F(1),
        _ => return None,
    })
}

fn reassemble_escape(queued: &mut VecDeque<Event>) -> io::Result<Option<KeyCode>> {
    let Some(next) = poll_until(Instant::now() + ESCAPE_WINDOW)? else {
        return Ok(None);
    };
    let prefix = escape_byte(&next);
    queued.push_back(next);
    let Some(prefix @ (b'[' | b'O')) = prefix else {
        return Ok(None);
    };
    let deadline = Instant::now() + ESCAPE_WINDOW;
    let mut params = Vec::new();
    while params.len() < 32 {
        let Some(next) = poll_until(deadline)? else {
            break;
        };
        let byte = escape_byte(&next);
        queued.push_back(next);
        match byte {
            Some(end @ 0x40..=0x7e) => {
                let code = escape_navigation(prefix, &params, end);
                if code.is_some() {
                    queued.clear();
                }
                return Ok(code);
            }
            Some(byte @ 0x20..=0x3f) if prefix == b'[' => params.push(byte),
            _ => break,
        }
    }
    Ok(None)
}

pub fn run(mut app: App, mut terminal: Terminal, input: &[u8]) -> io::Result<()> {
    let result = event_loop(&mut app, &mut terminal, input);
    let suspended = terminal.suspend();
    if let Some(signal) = terminal::pending_signal() {
        drop(app.clipboard.take());
        terminal::reraise(signal);
    }
    result.and(suspended)?;
    let saved = app.save();
    if let Some(signal) = terminal::pending_signal() {
        terminal::reraise(signal);
    }
    saved
}

fn event_loop(app: &mut App, terminal: &mut Terminal, input: &[u8]) -> io::Result<()> {
    app.record();
    // Probe replies share the keyboard stream. Preserve printable input queued during startup.
    if let Ok(input) = std::str::from_utf8(input) {
        for ch in input.chars().filter(|c| !c.is_control()) {
            let action = app.mapped_key(&ch.to_string());
            if terminal::pending_signal().is_some() || dispatch(app, terminal, action)? {
                return Ok(());
            }
        }
    }
    let mut math_preview = math_preview::Preview::default();
    let mut dirty = true;
    let mut queued = VecDeque::new();
    while terminal::pending_signal().is_none() {
        let (changed, background) = app.background();
        if dispatch(app, terminal, background)? {
            break;
        }
        if math_preview.poll() || dirty || changed {
            let (rows, cursor) = ui::frame(app);
            terminal.draw_with_preview(rows, cursor, math_preview.frame(app))?;
            dirty = false;
        }
        let input = if let Some(input) = queued.pop_front() {
            input
        } else if let Some(mut input) = poll_event(INPUT_POLL)? {
            // Crossterm exposes a bare Esc and an unmodified CSI-u Esc as the same event.
            if input == Event::Key(KeyCode::Esc.into())
                && let Some(code) = reassemble_escape(&mut queued)?
            {
                input = Event::Key(code.into());
            }
            input
        } else {
            continue;
        };
        if terminal::pending_signal().is_some() {
            break;
        }
        dirty = true;
        let action = match input {
            Event::Key(event) => event_key(event).map_or(Action::None, |key| app.mapped_key(&key)),
            Event::Paste(text) => {
                app.paste_into_overlay(&text);
                Action::None
            }
            Event::Resize(mut w, mut h) => {
                while let Some(next) = queued
                    .pop_front()
                    .map_or_else(|| poll_event(Duration::ZERO), |input| Ok(Some(input)))?
                {
                    match next {
                        Event::Resize(width, height) => (w, h) = (width, height),
                        next => {
                            queued.push_front(next);
                            break;
                        }
                    }
                }
                app.resize(usize::from(w), usize::from(h));
                terminal.invalidate();
                Action::None
            }
            Event::Mouse(event) if app.overlay.is_none() => app.mouse(event.column.into(), event.row.into(), event.kind),
            _ => Action::None,
        };
        if dispatch(app, terminal, action)? {
            break;
        }
        app.record();
    }
    Ok(())
}

fn dispatch(app: &mut App, terminal: &mut Terminal, action: Action) -> io::Result<bool> {
    match action {
        Action::Quit => {
            if let Some(yank) = app.input.pending_y.take() {
                dispatch(app, terminal, Action::Copy(yank.markdown))?;
            }
            return Ok(true);
        }
        Action::Copy(text) => {
            if text.is_empty() {
                app.status = "Nothing to copy".into();
            } else {
                let mode = ClipMode::detect();
                app.last_yank = Some(text.clone());
                let sent = if let Some(output) = terminal::osc52(&text, mode) {
                    terminal.write(&output)?;
                    true
                } else {
                    false
                };
                app.status = if sent {
                    "Sent via OSC 52".into()
                } else {
                    format!("{} bytes exceed the OSC 52 limit", text.len())
                };
                if !terminal::over_ssh() {
                    app.copy_locally(text);
                }
            }
        }
        Action::Editor(path, line, hook) => edit(app, terminal, &path, line, line, hook)?,
        Action::EditorRange(path, lines) => {
            edit(app, terminal, &path, *lines.start(), *lines.end(), true)?;
        }
        Action::ExternalComment(draft) => {
            edit_comment_external(app, terminal, &draft)?;
        }
        Action::Open(url) => {
            if !navigation::external_url(&url) {
                app.status = "Unsupported link target".into();
                return Ok(false);
            }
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

fn edit(
    app: &mut App,
    terminal: &mut Terminal,
    path: &Path,
    line: usize,
    end: usize,
    hook: bool,
) -> io::Result<()> {
    if hook {
        match navigation::tmux_hook_range(&app.config.tmux_hook, path, line, end) {
            Ok(true) => {
                app.status = format!("Opened {}:{line} in tmux", path.display());
                return Ok(());
            }
            Err(error) => {
                app.status = error.to_string();
                return Ok(());
            }
            Ok(false) => (),
        }
    }
    terminal.suspend()?;
    let result = navigation::edit_with_config(path, line, &app.config);
    if terminal::pending_signal().is_some() {
        return Ok(());
    }
    terminal.resume()?;
    if let Err(error) = result {
        app.status = format!("Editor: {error}");
    }
    if let Some(current) = &app.requested_path {
        match read_regular_file(current, MAX_DOCUMENT_BYTES) {
            Ok(source) => {
                let path = navigation::canonical_path(current);
                if app.path.as_ref() != Some(&path) {
                    app.path = Some(path);
                    app.document.recorded_position = None;
                }
                app.reload(source);
            }
            Err(error) => app.status = format!("Reload: {error}"),
        }
    }
    Ok(())
}

fn edit_comment_external(app: &mut App, terminal: &mut Terminal, draft: &str) -> io::Result<()> {
    let temp_path = std::env::temp_dir().join(format!(
        "zmd-comment-{}-{}.md",
        std::process::id(),
        crate::review::now_ms()
    ));
    std::fs::write(&temp_path, draft)?;
    terminal.suspend()?;
    let result = navigation::edit_with_config(&temp_path, 1, &app.config);
    if terminal::pending_signal().is_some() {
        let _ = std::fs::remove_file(&temp_path);
        return Ok(());
    }
    terminal.resume()?;
    match result {
        Ok(()) => {
            if let Ok(updated) = std::fs::read_to_string(&temp_path) {
                app.apply_external_comment(updated);
            }
        }
        Err(error) => app.status = format!("Editor: {error}"),
    }
    let _ = std::fs::remove_file(&temp_path);
    Ok(())
}

pub fn headless(source: String, width: usize, config: &Config) -> String {
    let mut output = Vec::new();
    write_headless(source, width, config, &mut output).expect("writing to a vector cannot fail");
    String::from_utf8(output).expect("headless layout emits UTF-8")
}

pub fn write_headless(
    source: String,
    width: usize,
    config: &Config,
    writer: &mut impl io::Write,
) -> io::Result<()> {
    write_headless_document(
        &Document::parse_headless(source, config),
        width,
        config,
        writer,
    )
}

pub fn render_headless(doc: &Document, width: usize, config: &Config) -> String {
    let mut output = Vec::new();
    write_headless_document(doc, width, config, &mut output)
        .expect("writing to a vector cannot fail");
    String::from_utf8(output).expect("headless layout emits UTF-8")
}

pub fn write_headless_document(
    doc: &Document,
    width: usize,
    config: &Config,
    writer: &mut impl io::Write,
) -> io::Result<()> {
    let width = width.max(1);
    let mut syntax = HighlightCache::default();
    layout::stream(
        doc,
        &FoldState::default(),
        LayoutOptions {
            config,
            icons: None,
            width,
            breakout_right: None,
            osc66: false,
            syntax: crate::theme::SyntaxTheme::GruvboxLight,
            source_blocks: &HashSet::new(),
            zoom: None,
            raw: None,
            headless: true,
            revealed_spoilers: None,
        },
        &mut syntax,
        &mut |line| {
            writer.write_all(line.plain(0, width).trim_end().as_bytes())?;
            writer.write_all(b"\n")
        },
    )
}
