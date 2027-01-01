use super::*;

use crate::{
    navigation::Destination,
    text::{self, Glyph},
};

#[derive(Clone)]
pub(super) enum Pick {
    Path(PathBuf, Option<String>),
    Link {
        id: usize,
        source: usize,
        footnote: Option<String>,
    },
    Backlink(navigation::Backlink),
}

pub(super) struct PickerEntry {
    pub(super) label: String,
    pub(super) target: Pick,
}

impl Prompt {
    pub(super) fn filtered(&self) -> Vec<&PickerEntry> {
        let mut entries: Vec<_> = self
            .entries
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| {
                navigation::fuzzy(&self.input, &entry.label).map(|score| (score, index, entry))
            })
            .collect();
        entries.sort_by_key(|&(score, index, _)| (score, index));
        entries.into_iter().map(|(_, _, entry)| entry).collect()
    }
}

impl App {
    pub fn parse_input(
        source: String,
        path: Option<&Path>,
        range: Option<RangeInclusive<usize>>,
        config: &Config,
    ) -> Document {
        let icons = crate::icons::IconSet::from_config(config);
        Self::parse_input_with_icons(source, path, range, config, &icons)
    }

    pub fn parse_input_with_icons(
        source: String,
        path: Option<&Path>,
        range: Option<RangeInclusive<usize>>,
        config: &Config,
        icons: &crate::icons::IconSet,
    ) -> Document {
        if let Some(path) = path.filter(|path| !navigation::markdown_path(path)) {
            Document::from_source_file(source, path, range)
        } else {
            Document::parse_with_icons(source, config, icons)
        }
    }

    pub fn set_session_files(&mut self, paths: Vec<PathBuf>) {
        let mut seen = HashSet::new();
        self.session_files = paths
            .into_iter()
            .map(|path| std::path::absolute(&path).unwrap_or(path))
            .filter(|path| seen.insert(navigation::canonical_path(path)))
            .collect();
    }

    pub fn start_at_anchor(&mut self, fragment: &str) {
        if let Some(line) = navigation::anchor_line(&self.doc, fragment) {
            self.jump_to_source(line, false);
        } else {
            self.status = format!("Anchor not found: {fragment}");
        }
    }

    pub fn start_at(&mut self, line: usize, range: Option<RangeInclusive<usize>>) {
        if let Some(range) = range
            && self.doc.is_source
            && let Some(block) = self.doc.blocks.first_mut()
            && let Kind::SourceFile { hl_lines, .. } = &mut block.kind
        {
            *hl_lines = vec![range];
            self.rebuild();
        }
        self.jump_to_source(line.clamp(1, self.doc.line_count()), false);
    }

    fn inventory(&self) -> &[PathBuf] {
        self.files.get_or_init(|| {
            self.root
                .as_deref()
                .map(navigation::files)
                .unwrap_or_default()
        })
    }

    pub(super) fn resolve_target(&self, target: &Target) -> Destination {
        let files = if matches!(target, Target::Wiki(_) | Target::Embed(_)) {
            self.inventory()
        } else {
            &[]
        };
        navigation::destination_with_mode(
            target,
            self.path.as_deref(),
            self.root.as_deref(),
            files,
            self.config.code_links,
        )
    }

    pub(super) fn push_history(&mut self) {
        self.previous.push(self.place());
        self.next.clear();
    }

    pub(super) fn history(&mut self, back: bool) {
        let current = self.place();
        let stack = if back {
            &mut self.previous
        } else {
            &mut self.next
        };
        let Some(target) = stack.pop() else {
            if back && matches!(self.view, View::Zoom(_) | View::Raw(_)) {
                self.close_view();
            }
            return;
        };

        if let Err(error) = self.load_history(&target) {
            self.status = format!("History: {error}");
            if back {
                self.previous.push(target);
            } else {
                self.next.push(target);
            }
            return;
        }
        if back {
            self.next.push(current);
        } else {
            self.previous.push(current);
        }
    }

    fn load_history(&mut self, place: &Place) -> io::Result<()> {
        let location = &place.location;
        let different_file = self.requested_path != location.requested_path
            || self.path != location.path
            || self.doc.is_source != location.is_source
            || self.doc.highlight_lines() != location.highlight_lines;
        if different_file {
            let doc = if let Some(path) = &location.requested_path {
                let source = read_regular_file(path, MAX_DOCUMENT_BYTES)?;
                if location.is_source {
                    Document::from_source_file(source, path, location.highlight_lines.clone())
                } else {
                    Document::parse_with_icons(source, &self.config, &self.icons)
                }
            } else if let Some((source, _)) = &self.stdin {
                Document::parse_with_icons(source.clone(), &self.config, &self.icons)
            } else {
                return Err(io::Error::other("standard input is no longer available"));
            };
            if let Some(note) = &place.footnote
                && !doc.footnotes.contains_key(note)
            {
                return Err(io::Error::other(format!("Footnote not found: {note}")));
            }
            self.install_document(doc, location.requested_path.clone());
        } else if place.footnote != self.footnote.as_ref().map(|note| note.name.clone()) {
            if let Some(note) = &place.footnote
                && !self.notes().contains_key(note)
            {
                return Err(io::Error::other(format!("Footnote not found: {note}")));
            }
            self.leave_footnote();
        }
        if self.footnote.is_none()
            && let Some(note) = &place.footnote
        {
            let origin = place
                .document_place
                .as_deref()
                .cloned()
                .unwrap_or_else(|| self.place());
            self.enter_footnote(note, origin);
        }
        self.document.source_blocks.clone_from(&place.source_blocks);
        self.document.revealed_spoilers.clone_from(&place.revealed_spoilers);
        self.view = match place.view {
            View::Zoom(id) | View::Raw(id) if self.doc.blocks.get(id).is_none() => View::Document,
            view => view,
        };
        self.document_place = place.document_place.clone();
        self.visual = None;
        self.rebuild();
        if !matches!(self.view, View::Zoom(_) | View::Raw(_)) {
            self.unfold_to(self.doc.resolve(&location.anchor));
        }
        self.restore_place(place);
        self.refresh_search();
        Ok(())
    }

    fn install_document(&mut self, doc: Document, path: Option<PathBuf>) {
        self.record();
        self.requested_path = path.map(|path| std::path::absolute(&path).unwrap_or(path));
        self.path = self
            .requested_path
            .as_deref()
            .map(navigation::canonical_path);
        if let Some(path) = &self.requested_path {
            self.recent_files.retain(|recent| recent != path);
            self.recent_files.insert(0, path.clone());
            self.recent_files.truncate(64);
        }
        self.doc = doc;
        self.view = View::Document;
        self.document_place = None;
        self.footnote = None;
        self.document.source_blocks.clear();
        self.document.revealed_spoilers.clear();
        self.viewport_state.pan.clear();
        self.visual = None;
        self.overlay = None;
        self.document.pending_reload = None;
        self.cursor = Cursor::default();
        self.viewport_state.curswant = None;
        self.top = 0;
        self.load_position();
        self.watch();
        self.refresh_search();
    }

    fn follow_path(
        &mut self,
        path: PathBuf,
        fragment: Option<String>,
        range: Option<RangeInclusive<usize>>,
    ) {
        let source = match read_regular_file(&path, MAX_DOCUMENT_BYTES) {
            Ok(source) => source,
            Err(error) => {
                self.status = format!("{}: {error}", self.display_path(&path));
                return;
            }
        };
        let doc = Self::parse_input_with_icons(
            source,
            Some(&path),
            range.clone(),
            &self.config,
            &self.icons,
        );
        let line = if let Some(fragment) = fragment {
            let Some(line) = navigation::anchor_line(&doc, &fragment) else {
                self.status = format!("Anchor not found: {fragment}");
                return;
            };
            Some(line)
        } else if let Some(range) = &range {
            let start = *range.start();
            if start > doc.line_count() {
                self.status = format!("Line out of range: {start}");
                return;
            }
            Some(start)
        } else {
            None
        };
        self.push_history();
        self.install_document(doc, Some(path));
        if let Some(line) = line {
            self.jump_to_source(line, false);
        }
    }

    fn follow_anchor(&mut self, anchor: &str) {
        let doc = self
            .footnote
            .as_ref()
            .map_or(&self.doc, |note| &note.parent);
        let Some(line) = navigation::anchor_line(doc, anchor) else {
            self.status = format!("Anchor not found: {anchor}");
            return;
        };
        self.push_history();
        if self.view == View::Footnote {
            self.leave_footnote();
            self.rebuild();
            self.refresh_search();
        } else if self.view != View::Document {
            self.close_view();
        }
        self.jump_to_source(line, false);
    }

    fn notes(&self) -> &HashMap<String, crate::document::Footnote> {
        &self
            .footnote
            .as_ref()
            .map_or(&self.doc, |note| &note.parent)
            .footnotes
    }

    fn enter_footnote(&mut self, name: &str, origin: Place) {
        self.leave_footnote();
        let Some(doc) = self.doc.footnote_view(name) else {
            return;
        };
        self.document_place = Some(Arc::new(origin));
        self.footnote = Some(FootnoteContext {
            name: name.into(),
            parent: std::mem::replace(&mut self.doc, doc),
            folds: std::mem::take(&mut self.folds),
        });
        self.view = View::Footnote;
        self.document.source_blocks.clear();
        self.cursor = Cursor::default();
        self.viewport_state.curswant = None;
        self.top = 0;
        self.viewport_state.pan.clear();
        self.rebuild();
        self.normal_column();
        self.refresh_search();
    }

    pub(super) fn exit_footnote(&mut self) {
        let Some(origin) = self.document_place.as_deref().cloned() else {
            return;
        };
        let current = self.place();
        // Discard jumps made inside this note when explicitly closing it.
        if let Some(index) = self.previous.iter().rposition(|place| {
            place.location.path == origin.location.path
                && place.footnote == origin.footnote
                && place.view == origin.view
                && place.cursor == origin.cursor
                && place.top == origin.top
        }) {
            self.previous.truncate(index);
        }
        if self.load_history(&origin).is_ok() {
            self.next.push(current);
        }
    }

    fn leave_footnote(&mut self) {
        if let Some(note) = self.footnote.take() {
            self.doc = note.parent;
            self.folds = note.folds;
            self.document_place = None;
            self.view = View::Document;
        }
    }

    pub(super) fn activate(&mut self, target: Target) -> Action {
        match self.resolve_target(&target) {
            Destination::Footnote(name) => {
                if self.notes().contains_key(&name) {
                    let origin = self.place();
                    self.push_history();
                    self.enter_footnote(&name, origin);
                } else {
                    self.status = format!("Footnote not found: {name}");
                }
            }
            Destination::Anchor(anchor) => self.follow_anchor(&anchor),
            Destination::Document(path, fragment) => self.follow_path(path, fragment, None),
            Destination::Source(path, range) => {
                if range.is_none()
                    && let Some(fragment) = source_fragment(&target)
                {
                    self.status = format!("Anchor not found: {fragment}");
                } else {
                    self.follow_path(path, None, range);
                }
            }
            Destination::Directory(path) => self.follow_directory(&path),
            Destination::Ambiguous(paths, fragment) => {
                let entries = paths
                    .into_iter()
                    .map(|path| PickerEntry {
                        label: self.describe_path(&path, fragment.as_deref()),
                        target: Pick::Path(path, fragment.clone()),
                    })
                    .collect();
                self.open_picker(PromptKind::Disambiguate, entries, None);
            }
            Destination::Editor(path, line) => {
                let range = navigation::editor_target_range(target.label(), &path);
                if !path.is_file() {
                    self.status = format!("Missing: {}", self.display_path(&path));
                } else if range.is_none()
                    && let Some(fragment) = source_fragment(&target)
                {
                    self.status = format!("Anchor not found: {fragment}");
                } else if let Some(range) = range.filter(|range| range.start() != range.end()) {
                    return Action::EditorRange(path, range);
                } else {
                    return Action::Editor(path, line, true);
                }
            }
            Destination::External(url) => return Action::Open(url),
            Destination::File(path) => return self.open_local(path),
            Destination::Unsupported => self.status = "Unsupported link target".into(),
        }
        Action::None
    }

    fn follow_directory(&mut self, path: &Path) {
        if let Some(readme) = navigation::directory_readme(path) {
            self.follow_path(readme, None, None);
        } else {
            let entries = navigation::files(path)
                .into_iter()
                .map(|file| PickerEntry {
                    label: file
                        .strip_prefix(path)
                        .unwrap_or(&file)
                        .display()
                        .to_string(),
                    target: Pick::Path(file, None),
                })
                .collect();
            self.open_picker(PromptKind::Files, entries, None);
        }
    }

    pub(super) fn current_target(&self) -> Option<Target> {
        self.active_line().target(self.cursor.col).cloned()
    }

    pub(super) fn glyph_at_cursor(&self) -> Option<&Glyph> {
        let mut col = 0;
        self.active_line().content.iter().find(|glyph| {
            col += glyph.width();
            self.cursor.col < col
        })
    }

    fn bare_target(&self) -> Option<Target> {
        let line = self.active_line();
        let current = self.glyph_at_cursor()?;
        let (content, byte) = if let layout::CopyLine::Text { text, .. } = &line.copy {
            (text.as_ref().to_owned(), current.copy_range()?.start)
        } else {
            let mut content = String::new();
            let mut byte = 0;
            for glyph in &line.content {
                if std::ptr::eq(glyph, current) {
                    byte = content.len();
                }
                content.push_str(&glyph.text);
            }
            (content, byte)
        };
        let delimiter = |ch: char| {
            ch.is_whitespace() || matches!(ch, '`' | '"' | '\'' | '<' | '>' | '(' | ')' | '[' | ']')
        };
        let start = content[..byte].rfind(delimiter).map_or(0, |index| {
            index + content[index..].chars().next().unwrap().len_utf8()
        });
        let end = content[byte..]
            .find(delimiter)
            .map_or(content.len(), |index| byte + index);
        let word = &content[start..end];
        if word.is_empty() {
            return None;
        }
        let base = self
            .path
            .as_deref()
            .and_then(Path::parent)
            .or(self.root.as_deref());
        if base.is_some_and(|base| base.join(word).exists()) {
            return Some(Target::Link(word.into()));
        }
        let word = word.trim_end_matches([',', ';', '.', '!', '?']);
        (word.contains(['/', '.', ':']) || base.is_some_and(|base| base.join(word).exists()))
            .then(|| Target::Link(word.into()))
    }

    pub(super) fn follow_at_cursor(&mut self) -> Action {
        let target = self
            .glyph_at_cursor()
            .and_then(|glyph| glyph.target().cloned())
            .or_else(|| self.bare_target())
            .or_else(|| self.current_target());
        if let Some(target) = target {
            self.activate(target)
        } else {
            self.status = "No path under cursor".into();
            Action::None
        }
    }

    fn open_local(&mut self, path: PathBuf) -> Action {
        if path.exists() {
            Action::OpenFile(navigation::canonical_path(&path))
        } else {
            self.status = format!("Missing: {}", self.display_path(&path));
            Action::None
        }
    }

    pub(super) fn open_at_cursor(&mut self) -> Action {
        let Some(target) = self.current_target().or_else(|| self.bare_target()) else {
            self.status = "No link under cursor".into();
            return Action::None;
        };
        match self.resolve_target(&target) {
            Destination::External(url) => Action::Open(url),
            Destination::Document(path, _)
            | Destination::Source(path, _)
            | Destination::Editor(path, _)
            | Destination::Directory(path)
            | Destination::File(path) => self.open_local(path),
            Destination::Anchor(_) if self.path.is_some() => {
                self.open_local(self.path.clone().unwrap())
            }
            _ => {
                self.status = "No external destination".into();
                Action::None
            }
        }
    }

    pub(super) fn yank_target(&mut self) -> Action {
        if let Some(target) = self.current_target().or_else(|| self.bare_target())
            && let Some(value) =
                self.destination_text(&target, &self.resolve_target(&target), false)
        {
            return Action::Copy(value);
        }
        self.status = "No resolved link under cursor".into();
        Action::None
    }

    pub(super) fn toggle_spoiler(&mut self, at_cursor: bool) -> bool {
        let glyph = self.glyph_at_cursor();
        let id = glyph.and_then(|glyph| glyph.spoiler());
        let id = if at_cursor {
            id.filter(|id| {
                !self.document.revealed_spoilers.contains(id)
                    || glyph.is_some_and(|glyph| glyph.target().is_none())
            })
        } else {
            id.or_else(|| {
                self.active_line()
                    .content
                    .iter()
                    .find_map(|glyph| glyph.spoiler())
            })
        };
        if let Some(id) = id {
            if !self.document.revealed_spoilers.remove(&id) {
                self.document.revealed_spoilers.insert(id);
            }
            self.relayout();
            true
        } else {
            false
        }
    }

    pub(super) fn link_jump(&mut self, forward: bool) {
        let current = self.glyph_at_cursor().and_then(|glyph| glyph.link_id());
        let links = rendered_links(&self.lines);
        let next = if forward {
            links
                .into_iter()
                .find(|link| link.cursor > self.cursor && Some(link.id) != current)
        } else {
            links
                .into_iter()
                .rfind(|link| link.cursor < self.cursor && Some(link.id) != current)
        };
        if let Some(link) = next {
            self.focus_link(link.cursor);
        } else {
            self.status = if forward {
                "No next link"
            } else {
                "No previous link"
            }
            .into();
        }
    }

    fn focus_link(&mut self, cursor: Cursor) {
        self.move_to(cursor.row);
        self.cursor.col = cursor.col;
        self.viewport_state.curswant = Some(cursor.col);
        self.reveal_column();
        self.clamp_pan();
    }

    pub(super) fn preview(&mut self) {
        let glyph = self.glyph_at_cursor();
        let title = glyph.and_then(|glyph| glyph.title().map(str::to_owned));
        let target = if title.is_some() && glyph.is_some_and(|glyph| glyph.target().is_none()) {
            None
        } else {
            self.current_target()
        };
        let title = title.or_else(|| {
            let target = target.as_ref()?;
            self.active_line()
                .content
                .iter()
                .find(|glyph| glyph.target() == Some(target) && glyph.title().is_some())
                .and_then(|glyph| glyph.title().map(str::to_owned))
        });
        let (title, body) = match target {
            Some(Target::Footnote(label)) => (
                self.icons
                    .format_title(ChromeKind::Footnote, &format!("Footnote {label}")),
                self.notes()
                    .get(&label)
                    .map(|note| note.text.clone())
                    .unwrap_or_else(|| "Definition is missing".into()),
            ),
            Some(target) => {
                let (kind, resolved) = self.resolve_summary(&target);
                let body =
                    title.map_or_else(|| resolved.clone(), |title| format!("{title}\n{resolved}"));
                let link_title = if self.icons.has_typed_links() {
                    format!("{} Link", self.icons.link(kind))
                } else {
                    "Link".into()
                };
                (link_title, body)
            }
            None if title.is_some() => ("Abbreviation".into(), title.unwrap()),
            None => {
                self.status = "No link, abbreviation or footnote on this line".into();
                return;
            }
        };
        if self.can_open_overlay(OverlayKind::Preview) {
            self.overlay = Some(Overlay::Preview {
                title,
                body,
                offset: 0,
            });
        }
    }

    pub(super) fn automatic_preview(&self) -> Option<String> {
        if self.width < 6 {
            return None;
        }
        if let Some(target) = self
            .glyph_at_cursor()
            .and_then(|glyph| glyph.target().cloned())
            .or_else(|| {
                self.current_target()
                    .filter(|target| matches!(target, Target::Footnote(_)))
            })
        {
            return Some(match target {
                Target::Footnote(name) => self.notes().get(&name).map_or_else(
                    || format!("Footnote not found: {name}"),
                    |note| {
                        format!(
                            "{}  {}",
                            self.icons.format_title(ChromeKind::Footnote, &note.mark),
                            note.text.replace('\n', " ")
                        )
                    },
                ),
                target => {
                    let (kind, desc) = self.resolve_summary(&target);
                    format!("{} {desc}", self.icons.link(kind))
                }
            });
        }
        if let Some(title) = self.glyph_at_cursor().and_then(|glyph| glyph.title()) {
            return Some(format!("abbr: {title}"));
        }
        self.glyph_at_cursor()
            .and_then(|glyph| glyph.spoiler())
            .map(|id| {
                let action = if self.document.revealed_spoilers.contains(&id) {
                    "hide"
                } else {
                    "reveal"
                };
                let dot = self.icons.typo.mid_dot.as_ref();
                format!(
                    "{} {dot} Enter {action} {dot} gs toggle spoiler",
                    self.icons.format_title(ChromeKind::Spoiler, "Spoiler")
                )
            })
    }

    fn destination_kind(dest: &Destination) -> LinkKind {
        match dest {
            Destination::External(_) => LinkKind::External,
            Destination::Source(..) | Destination::Editor(..) => LinkKind::Source,
            Destination::Anchor(_) => LinkKind::Anchor,
            Destination::Document(..) | Destination::File(_) | Destination::Directory(_) => {
                LinkKind::Document
            }
            Destination::Footnote(_) => LinkKind::Footnote,
            Destination::Ambiguous(..) | Destination::Unsupported => LinkKind::Other,
        }
    }

    pub(super) fn display_path<'a>(&self, path: &'a Path) -> std::path::Display<'a> {
        self.root
            .as_ref()
            .and_then(|root| path.strip_prefix(root).ok())
            .unwrap_or(path)
            .display()
    }

    fn describe_path(&self, path: &Path, fragment: Option<&str>) -> String {
        let name = self.display_path(path);
        let missing = if path.exists() { "" } else { "missing: " };
        fragment.map_or_else(
            || format!("{missing}{name}"),
            |fragment| format!("{missing}{name}#{fragment}"),
        )
    }

    fn describe_destination(&self, target: &Target, dest: &Destination) -> String {
        self.destination_text(target, dest, true)
            .unwrap_or_else(|| match dest {
                Destination::Ambiguous(paths, _) => {
                    format!("ambiguous: {} ({} files)", target.label(), paths.len())
                }
                Destination::Footnote(name) => format!("footnote {name}"),
                _ => format!("unsupported: {}", target.label()),
            })
    }

    fn resolve_summary(&self, target: &Target) -> (LinkKind, String) {
        let dest = self.resolve_target(target);
        let kind = Self::destination_kind(&dest);
        let desc = self.describe_destination(target, &dest);
        (kind, desc)
    }

    fn destination_text(
        &self,
        target: &Target,
        dest: &Destination,
        relative: bool,
    ) -> Option<String> {
        let with_path = |path: &Path, fragment: Option<&str>| {
            if relative {
                self.describe_path(path, fragment)
            } else {
                let path = navigation::canonical_path(path);
                fragment.map_or_else(
                    || path.display().to_string(),
                    |fragment| format!("{}#{fragment}", path.display()),
                )
            }
        };
        Some(match dest {
            Destination::External(url) => url.clone(),
            Destination::Anchor(anchor) => {
                if relative {
                    let doc = self
                        .footnote
                        .as_ref()
                        .map_or(&self.doc, |note| &note.parent);
                    let missing = if navigation::anchor_line(doc, anchor).is_some() {
                        ""
                    } else {
                        "missing: "
                    };
                    format!("{missing}#{anchor}")
                } else {
                    self.path.as_deref().map_or_else(
                        || format!("#{anchor}"),
                        |path| with_path(path, Some(anchor)),
                    )
                }
            }
            Destination::Document(path, anchor) => with_path(path, anchor.as_deref()),
            Destination::Source(path, range) => {
                with_path(path, range.as_ref().map(line_fragment).as_deref())
            }
            Destination::Editor(path, _) => with_path(
                path,
                navigation::editor_target_range(target.label(), path)
                    .as_ref()
                    .map(line_fragment)
                    .as_deref(),
            ),
            Destination::Directory(path) | Destination::File(path) => with_path(path, None),
            _ => return None,
        })
    }

    pub(super) fn session_entries(&mut self) -> Vec<PickerEntry> {
        self.files.take();
        let mut seen = HashSet::new();
        self.session_files
            .iter()
            .chain(&self.recent_files)
            .chain(self.inventory())
            .filter(|&path| seen.insert(navigation::canonical_path(path)))
            .map(|path| PickerEntry {
                label: self.display_path(path).to_string(),
                target: Pick::Path(path.clone(), None),
            })
            .collect()
    }

    pub(super) fn backlink_entries(&mut self) -> (Vec<PickerEntry>, Option<String>) {
        self.files.take();
        let Some(path) = &self.path else {
            return (Vec::new(), None);
        };
        let scan = navigation::backlinks_with_config(
            path,
            self.inventory(),
            self.root.as_deref(),
            &self.config,
        );
        let note = match (scan.skipped_files, scan.limited) {
            (_, true) => Some("Scan limit reached".into()),
            (0, false) => None,
            (1, false) => Some("1 file skipped".into()),
            (count, false) => Some(format!("{count} files skipped")),
        };
        let entries = scan
            .links
            .into_iter()
            .map(|link| PickerEntry {
                label: format!(
                    "{}:{}  {}",
                    self.display_path(&link.source_path),
                    link.line_number,
                    link.snippet
                ),
                target: Pick::Backlink(link),
            })
            .collect();
        (entries, note)
    }

    pub(super) fn link_entries(&self) -> Vec<PickerEntry> {
        let mut occurrences: Vec<_> = Vec::new();
        let mut indices = HashMap::new();
        for (note, source, span) in self.doc.link_spans() {
            let (Some(id), Some(target)) = (span.link_id, &span.target) else {
                continue;
            };
            if matches!(target, Target::Footnote(_)) {
                continue;
            }
            let index = *indices.entry(id).or_insert_with(|| {
                occurrences.push((id, note, source, target, String::new()));
                occurrences.len() - 1
            });
            let label = &mut occurrences[index].4;
            if label.len() < 240 {
                if let Some(media) = &span.media {
                    label.push_str(&self.icons.format_media(media));
                } else {
                    label.push_str(&span.text);
                }
            }
        }
        occurrences.sort_by_key(|(id, _, source, _, _)| (*source, *id));
        occurrences
            .into_iter()
            .map(|(id, note, source, target, label)| {
                let clean = label.replace(['\n', '\t'], " ");
                let clipped = text::clip(&clean, 240);
                let (kind, dest) = self.resolve_summary(target);
                let icon = self.icons.link(kind);
                let has_media_icon = (!self.icons.media.image.is_empty()
                    && clipped.starts_with(self.icons.media.image.as_ref()))
                    || (!self.icons.media.embed.is_empty()
                        && clipped.starts_with(self.icons.media.embed.as_ref()));
                let arrow = self.icons.links.fallback.as_ref();
                let entry_label = if self.icons.has_typed_links() {
                    if has_media_icon {
                        format!("{clipped} {arrow} {dest}")
                    } else {
                        format!("{icon} {clipped} {arrow} {dest}")
                    }
                } else {
                    format!("{clipped} {icon} {dest}")
                };
                PickerEntry {
                    label: entry_label,
                    target: Pick::Link {
                        id,
                        source,
                        footnote: note.map(str::to_owned),
                    },
                }
            })
            .collect()
    }

    pub(super) fn pick(&mut self, target: &Pick) {
        match target {
            Pick::Path(path, _) if path.is_dir() => self.follow_directory(path),
            Pick::Path(path, fragment) => self.follow_path(path.clone(), fragment.clone(), None),
            Pick::Backlink(link) => {
                let before = self.previous.len();
                self.follow_path(link.source_path.clone(), None, None);
                if self.previous.len() != before {
                    self.jump_to_source(link.line_number, false);
                }
            }
            Pick::Link {
                id,
                source,
                footnote,
            } => {
                let origin = self.place();
                self.push_history();
                if let Some(note) = footnote {
                    self.enter_footnote(note, origin);
                } else if matches!(self.view, View::Zoom(_) | View::Raw(_))
                    && !self
                        .lines
                        .iter()
                        .flat_map(|line| &line.content)
                        .any(|glyph| glyph.link_id() == Some(*id))
                {
                    self.close_view();
                }
                self.unfold_to(*source);
                if let Some(link) = rendered_links(&self.lines)
                    .into_iter()
                    .find(|link| link.id == *id)
                {
                    self.focus_link(link.cursor);
                } else {
                    self.move_to(layout::closest(&self.lines, *source));
                }
            }
        }
    }
}

fn source_fragment(target: &Target) -> Option<&str> {
    let (_, fragment) = target.label().split_once('#')?;
    (!fragment.is_empty()).then_some(fragment)
}

pub(super) fn line_fragment(range: &RangeInclusive<usize>) -> String {
    if range.start() == range.end() {
        format!("L{}", range.start())
    } else {
        format!("L{}-L{}", range.start(), range.end())
    }
}

struct RenderedLink {
    id: usize,
    cursor: Cursor,
}

fn rendered_links(lines: &[Line]) -> Vec<RenderedLink> {
    let mut links = Vec::new();
    let mut seen = HashSet::new();
    for (row, line) in lines.iter().enumerate() {
        if matches!(line.large, Some(layout::LargeHeading::Second(_))) {
            continue;
        }
        let mut col = 0;
        for glyph in &line.content {
            if let Some(id) = glyph.link_id()
                && seen.insert(id)
            {
                links.push(RenderedLink {
                    id,
                    cursor: Cursor { row, col },
                });
            }
            col += glyph.width();
        }
    }
    links
}
