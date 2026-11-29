use std::{
    fmt::Write,
    hash::{DefaultHasher, Hash, Hasher},
    ops::Range,
};

use crossterm::style::Color;

use super::{App, Overlay, PromptKind, View};
use crate::{
    config::ReadingStyle,
    layout::{LargeHeading, Line},
    navigation::{self, Destination},
    terminal::{self, ColorMode, Row, position},
    text::{self, Span, Style, Target},
    theme::{Role, Surface},
};

pub const HELP: &[(&str, &str)] = &[
    ("j / k  ↑ / ↓", "Move one visual line"),
    ("h / l", "Pan or move by character"),
    ("Ctrl-d / Ctrl-u", "Move half a page"),
    ("Ctrl-f / Ctrl-b / Space", "Move a full page"),
    ("gg / G", "Go to start or end"),
    ("H / M / L", "Go to a viewport row"),
    ("Ctrl-e / Ctrl-y", "Scroll the viewport"),
    ("zt / zz / zb", "Place cursor at top/mid/bottom"),
    ("Tab / za", "Toggle the current fold"),
    ("zc / zo  zC / zO", "Close or open a fold"),
    (
        "zM / zR  zm / zr  1–6",
        "Fold all, more or less, or by level",
    ),
    ("t / T  r", "Outline, sidebar, files"),
    ("]] / [[  ]h / [h", "Jump between headings"),
    ("ma / 'a", "Set or jump to a mark"),
    ("Ctrl-o / Ctrl-i", "History (Alt-i also forward)"),
    ("/ / ?", "Find forward or backward"),
    ("n / N", "Next or previous match"),
    ("re: / \\v  * / #", "Regex or find the word"),
    ("f / Enter / K", "Hint, open or preview links"),
    ("v / V  o", "Visual select and swap anchor"),
    ("w W b B e E ge", "Word / WORD motions (in v / y)"),
    ("iw aw iW ip i\" i(", "Text objects (in v / y)"),
    ("f F t T ; , %", "Character find in v / y, or match bracket"),
    ("yy y{motion} / yt / yc", "Yank line, motion, TSV or CSV"),
    ("c / Y", "Copy code/figure or section"),
    ("Enter / T", "Zoom table or show cards"),
    ("R / W  #", "Raw code, wrap, line numbers"),
    ("A / zi / zp", "Width, Org guides, spacing"),
    ("zS / zB / zf", "Table separators, border, focus"),
    ("C / s / e", "Theme, source, editor"),
    ("F1 / Esc / q", "Keys, close, quit"),
    ("0 / ^ / $ / g_", "Line start, non-blank, or end"),
    ("{ / }", "Previous or next block"),
    ("]l / [l", "Focus next or previous link"),
    (
        "gf / gx / gl / gy",
        "Follow path, open outside, pick, or yank link",
    ),
    ("gb / gs", "Find backlinks or toggle spoiler"),
    ("raw:", "Search source text"),
];

fn sgr_color(out: &mut String, color: Color, background: bool, mode: ColorMode) {
    if mode == ColorMode::None {
        return;
    }
    let code = match color {
        Color::Reset => {
            if background {
                49
            } else {
                39
            }
        }
        Color::Black => 30,
        Color::DarkGrey => 90,
        Color::Red => 91,
        Color::DarkRed => 31,
        Color::Green => 92,
        Color::DarkGreen => 32,
        Color::Yellow => 93,
        Color::DarkYellow => 33,
        Color::Blue => 94,
        Color::DarkBlue => 34,
        Color::Magenta => 95,
        Color::DarkMagenta => 35,
        Color::Cyan => 96,
        Color::DarkCyan => 36,
        Color::White => 97,
        Color::Grey => 37,
        Color::Rgb { r, g, b } => {
            let channel = if background { 48 } else { 38 };
            if mode == ColorMode::Ansi256 {
                let index = crate::theme::xterm_index(r, g, b);
                let _ = write!(out, ";{channel};5;{index}");
            } else {
                let _ = write!(out, ";{channel};2;{r};{g};{b}");
            }
            return;
        }
        Color::AnsiValue(code) => {
            let _ = write!(out, ";{};5;{code}", if background { 48 } else { 38 });
            return;
        }
    };
    let _ = write!(
        out,
        ";{}",
        if background && color != Color::Reset {
            code + 10
        } else {
            code
        }
    );
}

#[derive(Clone, Copy, Eq, PartialEq)]
struct Ink {
    colors: (Color, Color),
    style: Style,
    mode: ColorMode,
    reverse: bool,
}

impl Ink {
    fn new(
        app: &App,
        style: Style,
        surface: Option<Surface>,
        focused: bool,
        cap: Option<u8>,
    ) -> Self {
        let mode = app.capabilities.color;
        if mode == ColorMode::None {
            return Self {
                colors: (Color::Reset, Color::Reset),
                style,
                mode,
                reverse: matches!(surface, Some(Surface::Selected | Surface::Found)),
            };
        }
        let bg = surface.map_or(app.palette.bg, |surface| app.palette.surface(surface));
        let fg = cap.map_or_else(
            || app.palette.foreground(style.role, surface, focused),
            |level| {
                let band = app.palette.surface(Surface::Heading(level));
                if band == Color::Reset {
                    app.palette.foreground(style.role, None, focused)
                } else {
                    band
                }
            },
        );
        Self {
            colors: (fg, bg),
            style,
            mode,
            reverse: false,
        }
    }

    fn write(self, out: &mut String) {
        out.push_str(if self.reverse {
            "\x1b[0m\x1b[7"
        } else {
            "\x1b[0"
        });
        for (on, code) in [
            (self.style.bold, '1'),
            (self.style.italic, '3'),
            (self.style.underline, '4'),
            (self.style.strike, '9'),
        ] {
            if on {
                out.push(';');
                out.push(code);
            }
        }
        sgr_color(out, self.colors.0, false, self.mode);
        sgr_color(out, self.colors.1, true, self.mode);
        out.push('m');
    }
}

fn label(
    out: &mut String,
    app: &App,
    start: (usize, usize),
    width: usize,
    value: &str,
    role: Role,
    surface: Option<Surface>,
) {
    if width == 0 {
        return;
    }
    out.push_str(&position(start.0, start.1));
    let value = text::safe(value).replace(['\n', '\t'], " ");
    let clipped = text::clip(&value, width);
    let ink = Ink::new(app, Style::role(role), surface, true, None);
    ink.write(out);
    let fill = ink.colors.1 != Color::Reset || ink.reverse;
    if surface.is_some() && !fill {
        let _ = write!(out, "\x1b[{width}X");
    }
    out.push_str(clipped);
    if surface.is_some() && fill {
        out.push_str(&" ".repeat(width - text::width(clipped)));
    }
}

fn url(app: &App, target: &Target) -> Option<String> {
    const MAX_OSC8_URI: usize = 2083;
    if !app.config.osc8 || matches!(target, Target::Footnote(_)) {
        return None;
    }
    let dest = app.resolve_target(target);
    if let Destination::External(url) = dest {
        if url.len() > MAX_OSC8_URI {
            return None;
        }
        let uri = terminal::uri_escape(&url);
        return (uri.len() <= MAX_OSC8_URI).then_some(uri);
    }
    if terminal::over_ssh() {
        return None;
    }
    let (path, fragment) = match &dest {
        Destination::File(path) | Destination::Directory(path) => (path.as_path(), None),
        Destination::Source(path, range) => (
            path.as_path(),
            range.as_ref().map(super::links::line_fragment),
        ),
        Destination::Editor(path, _) => (
            path.as_path(),
            navigation::editor_target_range(target.label(), path)
                .as_ref()
                .map(super::links::line_fragment),
        ),
        Destination::Document(path, fragment) => (path.as_path(), fragment.clone()),
        Destination::Anchor(fragment) => (app.path.as_deref()?, Some(fragment.clone())),
        _ => return None,
    };
    if !path.exists() {
        return None;
    }
    let mut uri = terminal::file_uri(path);
    if let Some(fragment) = fragment {
        uri.push('#');
        uri.push_str(&terminal::uri_escape(
            &fragment.replace('%', "%25").replace('#', "%23"),
        ));
    }
    (uri.len() <= MAX_OSC8_URI).then_some(uri)
}

struct Paint<'a> {
    app: &'a App,
    output: &'a mut String,
    ink: Option<Ink>,
    semantic: Option<(Style, Option<Surface>)>,
    target: Option<(&'a Target, Option<usize>)>,
    block: Option<usize>,
    hyperlink: bool,
    focused: bool,
    cap: Option<u8>,
}

impl<'a> Paint<'a> {
    fn new(app: &'a App, output: &'a mut String, focused: bool, line: &Line) -> Self {
        Self {
            app,
            output,
            ink: None,
            semantic: None,
            target: None,
            block: line.block,
            hyperlink: false,
            focused,
            cap: line.cap,
        }
    }

    fn style(&mut self, style: Style, surface: Option<Surface>) {
        if self.semantic == Some((style, surface)) {
            return;
        }
        self.semantic = Some((style, surface));
        let ink = Ink::new(self.app, style, surface, self.focused, self.cap);
        if self.ink != Some(ink) {
            ink.write(self.output);
            self.ink = Some(ink);
        }
    }

    fn target(&mut self, target: Option<(&'a Target, Option<usize>)>) {
        if self.target == target {
            return;
        }
        if self.hyperlink {
            self.output.push_str("\x1b]8;;\x1b\\");
        }
        self.target = target;
        let uri = target.and_then(|(target, id)| {
            let uri = url(self.app, target)?;
            let mut hash = DefaultHasher::new();
            (self.block, id, target.label()).hash(&mut hash);
            Some((hash.finish() as u32, uri))
        });
        self.hyperlink = uri.is_some();
        if let Some((id, uri)) = uri {
            let _ = write!(self.output, "\x1b]8;id=z{id:08x};{uri}\x1b\\");
        }
    }

    fn finish(mut self, surface: Option<Surface>, remaining: usize) {
        self.target(None);
        if self.app.capabilities.color != ColorMode::None
            && surface.is_some_and(|surface| self.app.palette.surface(surface) != Color::Reset)
        {
            self.style(Style::default(), surface);
            self.output.push_str(&" ".repeat(remaining));
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HeadingPaint {
    Normal,
    Large(u8),
    Occupied,
    Hidden,
}

pub fn heading_paint(
    heading: Option<LargeHeading>,
    index: usize,
    top: usize,
    bottom: usize,
    allow_large: bool,
) -> HeadingPaint {
    match heading {
        None => HeadingPaint::Normal,
        Some(LargeHeading::First(level)) if index + 1 < bottom && allow_large => {
            HeadingPaint::Large(level)
        }
        Some(LargeHeading::Second(_)) if index == top => HeadingPaint::Normal,
        Some(LargeHeading::Second(_)) if allow_large => HeadingPaint::Occupied,
        Some(LargeHeading::Second(_)) => HeadingPaint::Hidden,
        Some(LargeHeading::First(_)) => HeadingPaint::Normal,
    }
}

fn label_styled(
    out: &mut String,
    app: &App,
    start: (usize, usize),
    width: usize,
    spans: &[(&str, Style)],
    surface: Option<Surface>,
) {
    if width == 0 {
        return;
    }
    out.push_str(&position(start.0, start.1));
    let mut used = 0;
    let mut last_bg = app.palette.bg;
    for &(raw, style) in spans {
        if used >= width {
            break;
        }
        let cleaned = text::safe(raw).replace(['\n', '\t'], " ");
        let clipped = text::clip(&cleaned, width - used);
        let ink = Ink::new(app, style, surface, true, None);
        last_bg = ink.colors.1;
        ink.write(out);
        out.push_str(clipped);
        used += text::width(clipped);
    }
    if used < width && surface.is_some() && last_bg != Color::Reset {
        let ink = Ink::new(app, Style::default(), surface, true, None);
        ink.write(out);
        out.push_str(&" ".repeat(width - used));
    }
}

fn marker(app: &App, y: usize, x: usize, selected: bool, row: &mut Row) {
    if selected && x > app.sidebar_width() {
        let clean = app.config.reading_style == ReadingStyle::Clean;
        let marker = if clean { "▏" } else { "▸" };
        let col = if clean && x >= app.sidebar_width() + 2 {
            x - 2
        } else {
            x - 1
        };
        label(&mut row.base, app, (col, y), 1, marker, Role::Link, None);
    }
}

struct BodyRow {
    index: usize,
    y: usize,
    bottom: usize,
    pane: usize,
    horizontal: usize,
}

fn line(app: &App, line: &Line, place: BodyRow, row: &mut Row) -> usize {
    let BodyRow {
        index,
        y,
        bottom,
        pane,
        horizontal,
    } = place;
    let x = horizontal + line.x;
    let surface = line.surface;
    let focus = !app.focus || line.section == app.active_line().section;
    let pan = line
        .block
        .and_then(|id| app.pan.get(&id).copied())
        .unwrap_or(0);
    let selected_range = app
        .selection()
        .and_then(|selection| selection.columns(index));
    let marks = app.match_columns(index);
    let mut available = pane.saturating_sub(line.x);
    let width = line.width.min(available);
    available = if width == 0 { available } else { width };
    let prefix_width: usize = line.prefix.iter().map(|g| g.width()).sum();
    let doc_x = crate::layout::document_x(
        &app.config,
        pane,
        matches!(app.view, View::Raw(_) | View::Zoom(_)),
    );
    let marker_x = if line.block.is_none() && line.content.is_empty() && line.prefix.is_empty() {
        horizontal + doc_x
    } else if line.x >= doc_x {
        horizontal + doc_x
    } else {
        horizontal + line.x
    };
    let cursor = if let Some(col) = line.cursor_x {
        (horizontal + col).min(horizontal + pane.saturating_sub(1))
    } else {
        (x + prefix_width + app.cursor.col.saturating_sub(pan))
            .min(horizontal + pane.saturating_sub(1))
    };
    let footnote_hover = matches!(
        app.active_line().target(app.cursor.col),
        Some(Target::Footnote(_))
    );
    let allow_large =
        app.overlay.is_none() && app.visual.is_none() && marks.is_empty() && !footnote_hover;
    let mut heading = heading_paint(line.large, index, app.top, bottom, allow_large);
    if let HeadingPaint::Large(level) = heading {
        let mut plain = String::new();
        for glyph in &line.content {
            text::push_row_text(&mut plain, &glyph.text);
        }
        if let Some(runs) = terminal::scaled_runs(&plain, level)
            && !runs.is_empty()
            && available > prefix_width + 1
            && runs.iter().map(|(width, _)| width).sum::<usize>() <= available - prefix_width
        {
            let mut sequence = position(x + prefix_width, y);
            let style = line
                .content
                .iter()
                .find(|glyph| glyph.copy.is_some())
                .map_or_else(|| Style::role(Role::Heading(level)), |glyph| glyph.style);
            Ink::new(app, style, surface, focus, None).write(&mut sequence);
            for (_, code) in runs {
                sequence.push_str(&code);
            }
            row.scaled = Some(sequence);
            row.pair = Some(y + 1);
        } else {
            heading = HeadingPaint::Normal;
        }
    }
    if heading == HeadingPaint::Occupied {
        row.pair = Some(y - 1);
    }
    marker(app, y, marker_x, app.cursor.row == index, row);
    if available == 0 {
        return cursor;
    }
    row.base.push_str(&position(x, y));
    let mut paint = Paint::new(app, &mut row.base, focus, line);
    let mut used = 0;
    for (idx, g) in line.prefix.iter().enumerate() {
        if used + g.width() > available {
            break;
        }
        let prefix_surface = line.prefix_surfaces.get(idx).copied().unwrap_or(surface);
        paint.style(g.style, prefix_surface);
        text::push_row_text(paint.output, &g.text);
        used += g.width();
    }
    if heading != HeadingPaint::Normal {
        paint.finish(surface, available - used);
        return cursor;
    }
    let content_start = used;
    let mut col = 0;
    for g in &line.content {
        let start = col;
        col += g.width();
        if start < pan {
            if col <= pan {
                continue;
            }
            let amount = (col - pan).min(available.saturating_sub(used));
            paint.style(Style::default(), surface);
            paint.output.push_str(&" ".repeat(amount));
            used += amount;
            continue;
        }
        if used + g.width() > available {
            break;
        }
        let overlaps = |range: &Range<usize>| start < range.end && col > range.start;
        let masked = g
            .spoiler()
            .is_some_and(|id| !app.revealed_spoilers.contains(&id));
        let cell_surface = if selected_range.as_ref().is_some_and(overlaps) {
            Some(Surface::Selected)
        } else if marks.iter().any(overlaps) {
            Some(Surface::Found)
        } else if masked {
            Some(Surface::Spoiler)
        } else if g.style.highlight {
            Some(Surface::Highlight)
        } else if surface.is_none() && g.style.role == Role::Code {
            Some(Surface::InlineCode)
        } else {
            surface
        };
        paint.target(if masked {
            None
        } else {
            g.target().map(|target| (target, g.link_id()))
        });
        let style = if masked {
            Style::role(Role::Muted)
        } else {
            g.style
        };
        paint.style(style, cell_surface);
        text::push_row_text(paint.output, &g.text);
        used += g.width();
    }
    paint.finish(surface, if width > 0 { available - used } else { 0 });
    if line.cursor_x.is_some() {
        cursor
    } else {
        cursor
            .max(x + content_start)
            .min(horizontal + pane.saturating_sub(1))
    }
}

fn ellipsis(value: &str, width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    if text::width(value) <= width {
        return value.to_owned();
    }
    format!("{}…", text::clip(value, width - 1))
}

fn last_cells(value: &str, width: usize) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    if text::width(value) <= width {
        return value.to_owned();
    }
    if width == 0 {
        return String::new();
    }
    let mut used = 1;
    let mut start = value.len();
    for (index, glyph) in value.grapheme_indices(true).rev() {
        used += text::grapheme_width(glyph);
        if used > width {
            break;
        }
        start = index;
    }
    format!("…{}", &value[start..])
}

fn breadcrumb(chain: &[&str], width: usize) -> String {
    const DIVIDER: &str = " › ";
    let Some((current, parents)) = chain.split_last() else {
        return String::new();
    };
    let mut title = ellipsis(current, width);
    for parent in parents.iter().rev() {
        let remaining = width.saturating_sub(text::width(&title) + 3);
        if text::width(parent) > remaining {
            if remaining > 0 {
                title = format!("…{DIVIDER}{title}");
            }
            break;
        }
        title = format!("{parent}{DIVIDER}{title}");
    }
    title
}

fn header(app: &App, row: &mut Row) {
    let count = app.doc.line_count().max(1);
    let source = app.source_line().min(count);
    let percent = source.saturating_mul(100) / count;
    let seconds = count.saturating_sub(source).saturating_mul(2);
    let time = if seconds < 60 {
        format!("{seconds}s left")
    } else {
        format!("{}m left", seconds.div_ceil(60))
    };
    let right = if app.width >= 58 {
        format!("{percent}% · L{source} · {time} ")
    } else if app.width >= 24 {
        format!("{percent}% · L{source} ")
    } else if app.width >= 12 {
        format!("L{source} ")
    } else {
        String::new()
    };
    let name = app
        .path
        .as_deref()
        .and_then(std::path::Path::file_name)
        .map_or_else(|| "stdin".into(), |file| file.to_string_lossy());
    let footnote_crumb = (app.view == View::Footnote).then(|| {
        app.footnote
            .as_ref()
            .map_or_else(|| "Footnote".to_owned(), |ctx| format!("Footnote {}", ctx.name))
    });
    let chain: Vec<&str> = match app.view {
        View::Zoom(id) => match app.doc.blocks.get(id).map(|b| &b.kind) {
            Some(crate::document::Kind::Diagram { .. }) => vec!["Diagram zoom"],
            _ => vec!["Table zoom"],
        },
        View::Footnote => footnote_crumb.as_deref().into_iter().collect(),
        _ => app
            .doc
            .section_chain(app.active_line().section)
            .into_iter()
            .map(|section| &app.doc.folds[app.doc.sections[section].fold].key.title[..])
            .collect(),
    };
    let right_width = text::width(&right).min(app.width);
    let left = app.width - right_width;
    let gap = if right_width > 0 { 2 } else { 0 };
    let available = left.saturating_sub(gap + 1);
    let chain_visible = !chain.is_empty() && available >= 15;
    let name_room = if chain_visible {
        available / 2
    } else {
        available
    };
    let name = ellipsis(&name, name_room);
    let surface = Some(Surface::Chrome);
    if chain_visible {
        let trail = breadcrumb(&chain, available.saturating_sub(text::width(&name) + 3));
        let (parents, current) = match trail.rsplit_once(" › ") {
            Some((head, tail)) => (Some(head), tail),
            None => (None, trail.as_str()),
        };
        let mut current_style = Style::role(Role::Text);
        current_style.bold = true;
        let lead = format!(" {name}");
        let mut parts: Vec<(&str, Style)> = vec![
            (&lead, Style::role(Role::Muted)),
            (" › ", Style::role(Role::Rule)),
        ];
        if let Some(head) = parents {
            parts.push((head, Style::role(Role::Muted)));
            parts.push((" › ", Style::role(Role::Rule)));
        }
        parts.push((current, current_style));
        label_styled(&mut row.base, app, (0, 0), left, &parts, surface);
    } else {
        let title = format!(" {name}");
        label_styled(
            &mut row.base,
            app,
            (0, 0),
            left,
            &[(&title, Style::role(Role::Text))],
            surface,
        );
    }
    label(
        &mut row.base,
        app,
        (left, 0),
        right_width,
        &right,
        Role::Muted,
        surface,
    );
}

fn search_footer(app: &App, input: &str, back: bool) -> (String, String, usize) {
    let info = if app.pending_reload.is_some() && app.width >= 26 {
        "Reload pending ".into()
    } else if !app.status.is_empty() && app.width >= 26 {
        format!("{} ", ellipsis(&app.status, app.width / 2 - 2))
    } else if app.width >= 35 {
        "Enter Find  Esc Cancel ".into()
    } else {
        String::new()
    };
    let shown = last_cells(input, app.width.saturating_sub(text::width(&info) + 4));
    let field = format!(" {}{shown}", if back { '?' } else { '/' });
    let cursor = text::width(&field);
    (field, info, cursor)
}

fn context_hint(app: &App) -> &'static str {
    use crate::document::Kind;
    match app.current_kind() {
        Some(Kind::Table(_)) => "Enter Zoom",
        Some(Kind::Code { .. }) => "R Raw · za Fold",
        Some(Kind::Diagram { .. }) => "Enter Zoom · s Source · za Fold",
        Some(Kind::Math { .. }) => "s Source · za Fold",
        _ if app.config.reading_style == ReadingStyle::Classic
            && app.active_line().fold.is_some() =>
        {
            "Tab Fold"
        }
        _ => "",
    }
}

fn footer(app: &App, row: &mut Row, y: usize) {
    let clean = app.config.reading_style == ReadingStyle::Clean;
    let detail_text = || {
        if app.status.is_empty() {
            app.automatic_preview()
                .unwrap_or_else(|| context_hint(app).to_owned())
        } else {
            app.status.clone()
        }
    };
    let popup_escape = if app.height < 8 { "Esc Close " } else { "" };
    let (mode, mut detail, right, active) = match (&app.overlay, app.visual, app.view) {
        (Some(Overlay::Prompt(prompt)), _, _) => match prompt.kind {
            PromptKind::Search(back) => {
                let (field, info, _) = search_footer(app, &prompt.input, back);
                (field, String::new(), info, true)
            }
            PromptKind::Toc => (" OUTLINE ".into(), "".into(), popup_escape.into(), true),
            kind => (
                format!(" {} ", picker_title(kind).to_uppercase()),
                "".into(),
                popup_escape.into(),
                true,
            ),
        },
        (Some(Overlay::Hint { links, .. }), _, _) => {
            let (title, help) = if links.is_empty() {
                (" COPY HINTS ", "a–z Copy  Esc Close ")
            } else {
                (" LINK HINTS ", "a–z Open  Esc Close ")
            };
            (title.into(), "".into(), help.into(), true)
        }
        (Some(Overlay::Help(_)), _, _) => (" KEYS ".into(), "".into(), popup_escape.into(), true),
        (Some(Overlay::Preview { .. }), _, _) => {
            (" PREVIEW ".into(), "".into(), popup_escape.into(), true)
        }
        (_, Some((_, linewise)), _) => {
            let name = if linewise {
                " VISUAL LINE "
            } else {
                " VISUAL "
            };
            (name.into(), "".into(), "y Copy  Esc Cancel ".into(), true)
        }
        _ if app.operator.is_some() => (
            " YANK ".into(),
            "motion or text object (yy, ye, yw, yiw…)".into(),
            "Esc Cancel ".into(),
            true,
        ),
        (_, _, View::Zoom(id)) => {
            let position = app.pan.get(&id).copied().unwrap_or(0) + 1;
            let label = match app.doc.blocks.get(id).map(|b| &b.kind) {
                Some(crate::document::Kind::Diagram { .. }) => " DIAGRAM ",
                _ => " TABLE ",
            };
            (
                label.into(),
                if let Some(preview) = app.automatic_preview().filter(|_| app.status.is_empty()) {
                    preview
                } else if !app.status.is_empty() {
                    app.status.clone()
                } else {
                    format!(" column {position}")
                },
                "h/l Pan  Esc Return ".into(),
                true,
            )
        }
        (_, _, View::Footnote) => (
            " FOOTNOTE ".into(),
            detail_text(),
            "Esc Return ".into(),
            true,
        ),
        _ if clean => {
            let mode = if app.focus { " FOCUS " } else { "" };
            let right = if app.width >= 54 {
                "/ Find · t Outline · F1 Keys ".into()
            } else if app.width >= 28 {
                "/ Find · F1 Keys ".into()
            } else {
                "F1 Keys ".into()
            };
            let detail = detail_text();
            (mode.into(), detail, right, app.focus)
        }
        _ => {
            let active = app.focus;
            let mode = if active { " FOCUS " } else { " NORMAL " };
            let detail = detail_text();
            let right = if app.width >= 76 {
                format!("{}  │  t Outline  / Find  F1 Keys ", app.palette.name)
            } else if app.width >= 62 {
                "t Outline  / Find  F1 Keys ".into()
            } else if app.width >= 38 {
                "/ Find  F1 Keys ".into()
            } else {
                "F1 Keys ".into()
            };
            (mode.into(), detail, right, active)
        }
    };
    if app.pending_reload.is_some()
        && !matches!(&app.overlay, Some(Overlay::Prompt(prompt)) if matches!(prompt.kind, PromptKind::Search(_)))
    {
        detail = "Reload pending".into();
    }
    let mode_width = text::width(&mode).min(app.width);
    let right_width = text::width(&right);
    let right_width = if !app.status.starts_with("Too small for ")
        && mode_width + right_width + 2 <= app.width
    {
        right_width
    } else {
        0
    };
    let right_x = app.width - right_width;
    let detail_room = right_x.saturating_sub(mode_width);
    let detail_line = if detail.is_empty() || detail_room < 3 {
        String::new()
    } else {
        format!(" {} ", ellipsis(detail.trim(), detail_room - 2))
    };
    let surface = Some(Surface::Chrome);
    label(
        &mut row.base,
        app,
        (0, y),
        mode_width,
        &mode,
        if active { Role::Link } else { Role::Muted },
        surface,
    );
    label(
        &mut row.base,
        app,
        (mode_width, y),
        detail_room,
        &detail_line,
        Role::Text,
        surface,
    );
    if clean && right_width > 0 && right.contains("Keys") {
        let mut key_style = Style::role(Role::Text);
        key_style.bold = true;
        let muted = Style::role(Role::Muted);
        let sep = Style::role(Role::Rule);
        let spans: Vec<(&str, Style)> = if right.contains("Outline") {
            vec![
                ("/", key_style),
                (" Find", muted),
                (" · ", sep),
                ("t", key_style),
                (" Outline", muted),
                (" · ", sep),
                ("F1", key_style),
                (" Keys ", muted),
            ]
        } else if right.contains("Find") {
            vec![
                ("/", key_style),
                (" Find", muted),
                (" · ", sep),
                ("F1", key_style),
                (" Keys ", muted),
            ]
        } else {
            vec![("F1", key_style), (" Keys ", muted)]
        };
        label_styled(
            &mut row.base,
            app,
            (right_x, y),
            right_width,
            &spans,
            surface,
        );
    } else {
        label(
            &mut row.base,
            app,
            (right_x, y),
            right_width,
            &right,
            Role::Muted,
            surface,
        );
    }
}

pub(super) fn sidebar_start(app: &App) -> usize {
    let active = app.active_line().section.unwrap_or(0);
    let visible = app.body_height().saturating_sub(1);
    active
        .saturating_sub(visible.saturating_sub(1) / 2)
        .min(app.doc.sections.len().saturating_sub(visible))
}

pub(super) fn sidebar_section(app: &App, y: usize) -> Option<usize> {
    let index = sidebar_start(app) + y.checked_sub(2)?;
    (y < app.height.saturating_sub(1) && index < app.doc.sections.len()).then_some(index)
}

fn sidebar(app: &App, rows: &mut [Row], body: Range<usize>) {
    let width = app.sidebar_width();
    if width == 0 {
        return;
    }
    for (i, y) in body.enumerate() {
        let (content, role, surface) = if i == 0 {
            (" Outline".into(), Role::Muted, Surface::Chrome)
        } else if let Some(id) = sidebar_section(app, y) {
            let section = &app.doc.sections[id];
            let fold = &app.doc.folds[section.fold];
            let active = app.active_line().section == Some(id);
            let mark = if active {
                "▸"
            } else if app.fold_closed(section.fold) {
                "▹"
            } else {
                " "
            };
            let indent = " ".repeat(usize::from(section.level.saturating_sub(1)).min(5));
            (
                ellipsis(&format!(" {indent}{mark} {}", fold.key.title), width - 2),
                if active { Role::Link } else { Role::Text },
                if active {
                    Surface::Selected
                } else {
                    Surface::Chrome
                },
            )
        } else {
            (String::new(), Role::Muted, Surface::Chrome)
        };
        label(
            &mut rows[y].base,
            app,
            (0, y),
            width - 1,
            &content,
            role,
            Some(surface),
        );
        label(
            &mut rows[y].base,
            app,
            (width - 1, y),
            1,
            "│",
            Role::Guide,
            None,
        );
    }
}

fn scrollbar(app: &App, rows: &mut [Row], body: Range<usize>) {
    if app.width < 8 || body.is_empty() {
        return;
    }
    let extent = app.lines.len().max(1);
    let visible = body.len();
    if extent <= visible && app.query.hits.is_empty() {
        return;
    }
    let clean = app.config.reading_style == ReadingStyle::Clean;
    let max_grip = if clean { visible.min(3) } else { visible };
    let grip = (visible * visible / extent).clamp(1, max_grip);
    let start = if extent <= visible {
        0
    } else {
        app.top * (visible - grip) / (extent - visible)
    };
    for (i, y) in body.enumerate() {
        let (glyph, role) = if app.query.scrollbar_marks.get(i) == Some(&true) {
            ("▪", Role::Heading(1))
        } else if extent > visible && (start..start + grip).contains(&i) {
            ("▏", if clean { Role::Guide } else { Role::Muted })
        } else {
            continue;
        };
        label(
            &mut rows[y].base,
            app,
            (app.width - 1, y),
            1,
            glyph,
            role,
            None,
        );
    }
}

pub(super) fn preview_rows(app: &App, body: &str) -> Vec<String> {
    let limit = app.width.saturating_sub(4).min(74).saturating_sub(6).max(1);
    body.split('\n')
        .flat_map(|line| {
            let glyphs = text::glyphs(&[Span::new(line)], false);
            if glyphs.is_empty() {
                return vec![String::new()];
            }
            text::wrap(&glyphs, limit)
                .into_iter()
                .map(|part| glyphs[part].iter().map(|g| g.text.as_str()).collect())
                .collect()
        })
        .collect()
}

struct Popup<'a> {
    title: &'a str,
    detail: String,
    filter: Option<&'a str>,
    keys: &'a str,
    bottom: bool,
    width: usize,
}

fn popup(
    app: &App,
    rows: &mut [Row],
    menu: Popup<'_>,
    items: &[(String, Role, bool)],
    offset: usize,
) -> Option<(usize, usize)> {
    let width = app.width.saturating_sub(4).min(menu.width);
    let margin = width.saturating_sub(2);
    let has_filter = menu.filter.is_some();
    let (divider, frame, capacity) = popup_geometry(width, app.height, has_filter)?;
    let visible = items.len().min(capacity).max(1);
    let height = visible + frame;
    let x = (app.width - width) / 2;
    let y = if menu.bottom {
        app.height - height - 1
    } else {
        (app.height - height) / 2
    };
    let mut filter_cursor = None;
    let body = y + 1 + usize::from(has_filter) + divider;
    let padded = |value: &str, cells: usize| ellipsis(value, cells);
    let mut title_style = Style::role(Role::Link);
    title_style.bold = true;
    let border_style = Style::role(Role::Rule);
    let muted_style = Style::role(Role::Muted);
    for (screen, row) in rows.iter_mut().enumerate().skip(y).take(height) {
        let bar = screen == y || screen == y + height - 1;
        let is_divider = divider == 1 && screen == y + 2;
        let corner = if screen == y {
            ("╭", "╮")
        } else if is_divider {
            ("├", "┤")
        } else if bar {
            ("╰", "╯")
        } else {
            ("│", "│")
        };
        let surface = Surface::Popup;
        label(
            &mut row.base,
            app,
            (x, screen),
            1,
            corner.0,
            Role::Rule,
            Some(surface),
        );
        label(
            &mut row.base,
            app,
            (x + width - 1, screen),
            1,
            corner.1,
            Role::Rule,
            Some(surface),
        );
        let inner = (x + 1, screen);
        if screen == y {
            let detail_text = if !menu.detail.is_empty() && margin >= text::width(&menu.detail) + 20
            {
                format!(" {} ─", menu.detail)
            } else {
                String::new()
            };
            let detail_w = text::width(&detail_text);
            let title_budget = margin.saturating_sub(detail_w + 4);
            let title_text = format!(" {} ", padded(menu.title, title_budget));
            let title_w = text::width(&title_text);
            let fill_w = margin.saturating_sub(1 + title_w + detail_w);
            let fill = "─".repeat(fill_w);
            let mut spans = vec![
                ("─", border_style),
                (&title_text, title_style),
                (&fill, border_style),
            ];
            if !detail_text.is_empty() {
                spans.push((&detail_text, muted_style));
            }
            label_styled(&mut row.base, app, inner, margin, &spans, Some(surface));
        } else if is_divider {
            let line = "─".repeat(margin);
            label(
                &mut row.base,
                app,
                inner,
                margin,
                &line,
                Role::Rule,
                Some(surface),
            );
        } else if bar {
            let key_budget = margin.saturating_sub(4);
            let key_text = format!(" {} ", padded(menu.keys, key_budget));
            let fill_w = margin.saturating_sub(1 + text::width(&key_text));
            let fill = "─".repeat(fill_w);
            label_styled(
                &mut row.base,
                app,
                inner,
                margin,
                &[
                    ("─", border_style),
                    (&key_text, muted_style),
                    (&fill, border_style),
                ],
                Some(surface),
            );
        } else if screen < body
            && let Some(filter) = menu.filter
        {
            let value = last_cells(filter, margin.saturating_sub(5));
            let field = format!(" / {value}");
            let role = if filter.is_empty() {
                Role::Muted
            } else {
                Role::Link
            };
            let text = if filter.is_empty() {
                padded(" / Type to filter", margin)
            } else {
                field.clone()
            };
            label(
                &mut row.base,
                app,
                inner,
                margin,
                &text,
                role,
                Some(surface),
            );
            filter_cursor = Some((inner.0 + text::width(&field), screen));
        } else {
            let (value, role, selected) = items
                .get(screen - body + offset)
                .map_or(("", Role::Muted, false), |(label, role, selected)| {
                    (label.as_str(), *role, *selected)
                });
            let value = padded(
                &format!(" {}{value}", if selected { "▸ " } else { "  " }),
                margin.saturating_sub(1),
            );
            let surface = if selected { Surface::Selected } else { surface };
            label(
                &mut row.base,
                app,
                inner,
                margin,
                &value,
                role,
                Some(surface),
            );
        }
    }
    filter_cursor
}

fn popup_geometry(width: usize, height: usize, has_filter: bool) -> Option<(usize, usize, usize)> {
    let room = height.saturating_sub(2);
    let divider = usize::from(has_filter && room > 5);
    let frame = 2 + usize::from(has_filter) + divider;
    (width >= 12 && room > frame).then(|| (divider, frame, room - frame))
}

pub(super) fn overlay_fits(width: usize, height: usize, kind: super::OverlayKind) -> bool {
    use super::OverlayKind;
    match kind {
        OverlayKind::Prompt(PromptKind::Search(_)) | OverlayKind::Hint => width >= 2 && height > 2,
        OverlayKind::Prompt(_) => popup_geometry(width.saturating_sub(4), height, true).is_some(),
        OverlayKind::Preview | OverlayKind::Help => {
            popup_geometry(width.saturating_sub(4), height, false).is_some()
        }
    }
}

fn help(app: &App, rows: &mut [Row], offset: usize, compact: bool) {
    let quick = [15, 16, 8, 11, 20, 24, 30];
    let source: Vec<_> = if compact {
        quick.into_iter().map(|i| HELP[i]).collect()
    } else {
        HELP.to_vec()
    };
    let usable = app.width.saturating_sub(10).min(72);
    let stack = usable < 35;
    let keys_width = source
        .iter()
        .map(|(keys, _)| text::width(keys))
        .max()
        .unwrap_or(0)
        + 2;
    let items: Vec<_> = source
        .into_iter()
        .flat_map(|(keys, action)| {
            if stack {
                vec![
                    (keys.to_owned(), Role::Link, false),
                    (format!("  {action}"), Role::Text, false),
                ]
            } else {
                let row = format!(
                    "{keys}{}{action}",
                    " ".repeat(keys_width.saturating_sub(text::width(keys)))
                );
                vec![(row, Role::Text, false)]
            }
        })
        .collect();
    popup(
        app,
        rows,
        Popup {
            title: if compact {
                "Quick keys · type for backward search"
            } else {
                "Keyboard shortcuts"
            },
            detail: String::new(),
            filter: None,
            keys: if compact {
                "Esc Close"
            } else {
                "j/k Scroll   Esc Close"
            },
            bottom: false,
            width: 78,
        },
        &items,
        offset * (1 + usize::from(stack)),
    );
}

fn picker_title(kind: PromptKind) -> &'static str {
    match kind {
        PromptKind::Toc => "Table of contents",
        PromptKind::Files => "Files",
        PromptKind::Links => "Links",
        PromptKind::Backlinks => "Backlinks",
        PromptKind::Disambiguate => "Choose a destination",
        PromptKind::Search(_) => "Search",
    }
}

fn picker(
    app: &App,
    rows: &mut [Row],
    prompt: &super::Prompt,
    mut items: Vec<(String, Role, bool)>,
) -> (usize, usize) {
    let count = items.len();
    let title = picker_title(prompt.kind);
    if items.is_empty() {
        items.push(("No matches".into(), Role::Muted, false));
    }
    let height = app.height.saturating_sub(5).max(1);
    let offset = prompt
        .choice
        .saturating_sub(height / 2)
        .min(items.len().saturating_sub(height));
    popup(
        app,
        rows,
        Popup {
            title,
            detail: format!("{count} {}", if count == 1 { "match" } else { "matches" }),
            filter: Some(&prompt.input),
            keys: "↑/↓ Move  Enter Open  Esc Close",
            bottom: false,
            width: 74,
        },
        &items,
        offset,
    )
    .unwrap_or((1.min(app.width - 1), app.height - 1))
}

fn overlays(app: &App, rows: &mut [Row], cursor: (usize, usize)) -> (usize, usize) {
    match &app.overlay {
        Some(Overlay::Prompt(prompt)) => match prompt.kind {
            PromptKind::Search(back) => {
                if back && prompt.input.is_empty() {
                    help(app, rows, 0, true);
                }
                let (_, _, column) = search_footer(app, &prompt.input, back);
                (column.min(app.width - 1), app.height - 1)
            }
            PromptKind::Toc => {
                let items: Vec<_> = app
                    .toc_items(&prompt.input)
                    .into_iter()
                    .enumerate()
                    .map(|(i, id)| {
                        let section = &app.doc.sections[id];
                        let title = &app.doc.folds[section.fold].key.title;
                        (
                            format!(
                                "{}{title}",
                                "  ".repeat(usize::from(section.level.saturating_sub(1)))
                            ),
                            Role::Heading(section.level),
                            i == prompt.choice,
                        )
                    })
                    .collect();
                picker(app, rows, prompt, items)
            }
            _ => {
                let items = prompt
                    .filtered()
                    .into_iter()
                    .enumerate()
                    .map(|(i, entry)| (entry.label.clone(), Role::Text, i == prompt.choice))
                    .collect();
                picker(app, rows, prompt, items)
            }
        },
        Some(Overlay::Hint { links, copies }) => {
            for (i, (&row, &col)) in links
                .iter()
                .map(|(row, col, _)| (row, col))
                .chain(copies.iter().map(|(row, col, _)| (row, col)))
                .enumerate()
            {
                let y =
                    row.saturating_sub(app.top) + usize::from(!matches!(app.view, View::Raw(_)));
                if let Some(output) = rows.get_mut(y) {
                    let line = &app.lines[row];
                    let pan = line
                        .block
                        .and_then(|id| app.pan.get(&id).copied())
                        .unwrap_or(0);
                    let start = app.sidebar_width()
                        + line.x
                        + line.prefix.iter().map(|g| g.width()).sum::<usize>();
                    let x = (start + col.saturating_sub(pan)).min(app.width.saturating_sub(2));
                    let letter = char::from(b'a' + (i % 26) as u8);
                    label(
                        &mut output.base,
                        app,
                        (x, y),
                        app.width.saturating_sub(x).min(2),
                        &format!("{letter} "),
                        Role::Heading(1),
                        Some(Surface::Found),
                    );
                }
            }
            cursor
        }
        Some(Overlay::Preview {
            title,
            body,
            offset,
        }) => {
            let contents: Vec<_> = preview_rows(app, body)
                .into_iter()
                .map(|value| (value, Role::Text, false))
                .collect();
            let offset = (*offset).min(
                contents
                    .len()
                    .saturating_sub(app.height.saturating_sub(4).max(1)),
            );
            popup(
                app,
                rows,
                Popup {
                    title,
                    detail: String::new(),
                    filter: None,
                    keys: "j/k Scroll  Esc Close",
                    bottom: true,
                    width: 74,
                },
                &contents,
                offset,
            );
            cursor
        }
        Some(Overlay::Help(offset)) => {
            help(app, rows, *offset, false);
            cursor
        }
        None => cursor,
    }
}

pub(super) fn frame(app: &App) -> (Vec<Row>, (usize, usize)) {
    let mut clear = String::from("\x1b[0");
    sgr_color(&mut clear, app.palette.bg, true, app.capabilities.color);
    clear.push('m');
    let mut rows = vec![
        Row {
            clear,
            ..Row::default()
        };
        app.height
    ];
    let raw = matches!(app.view, View::Raw(_));
    let start = usize::from(!raw && app.height > 1);
    let raw_footer = raw
        && (app.pending_reload.is_some()
            || matches!(app.overlay, Some(Overlay::Prompt(ref prompt)) if matches!(prompt.kind, PromptKind::Search(_))));
    let end = if (raw && !raw_footer) || app.height <= 2 {
        app.height
    } else {
        app.height - 1
    };
    let pane = if raw {
        app.width
    } else {
        app.width_for_document()
    };
    let horizontal = app.sidebar_width();
    let bottom = (app.top + end.saturating_sub(start)).min(app.lines.len());
    let mut cursor = (0, start.min(app.height - 1));
    if !raw && app.height > 1 {
        header(app, &mut rows[0]);
    }
    for (y, row) in rows.iter_mut().enumerate().take(end).skip(start) {
        let index = app.top + y - start;
        if let Some(active) = app.lines.get(index) {
            let x = line(
                app,
                active,
                BodyRow {
                    index,
                    y,
                    bottom,
                    pane,
                    horizontal,
                },
                row,
            );
            if app.cursor.row == index {
                cursor = (x, y);
            }
        }
    }
    if !raw {
        if app.lines.len() == 1 && app.lines[0].block.is_none() && end > start {
            let y = start + (end - start - 1) / 2;
            let message = "No content";
            let x = horizontal + pane.saturating_sub(text::width(message)) / 2;
            label(
                &mut rows[y].base,
                app,
                (x, y),
                pane.saturating_sub(x - horizontal)
                    .min(text::width(message)),
                message,
                Role::Muted,
                None,
            );
        }
        sidebar(app, &mut rows, start..end);
        scrollbar(app, &mut rows, start..end);
        if app.height > 2 {
            footer(app, &mut rows[end], end);
        }
    }
    if raw_footer && app.height > 2 {
        footer(app, &mut rows[end], end);
    }
    let cursor = overlays(app, &mut rows, cursor);
    (
        rows,
        (cursor.0.min(app.width - 1), cursor.1.min(app.height - 1)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_osc66_title_degrades_at_either_viewport_edge() {
        assert_eq!(
            heading_paint(Some(LargeHeading::First(2)), 5, 5, 7, true),
            HeadingPaint::Large(2)
        );
        assert_eq!(
            heading_paint(Some(LargeHeading::Second(2)), 6, 5, 7, true),
            HeadingPaint::Occupied
        );
        assert_eq!(
            heading_paint(Some(LargeHeading::First(2)), 5, 3, 6, true),
            HeadingPaint::Normal
        );
        assert_eq!(
            heading_paint(Some(LargeHeading::Second(2)), 6, 6, 10, true),
            HeadingPaint::Normal
        );
        assert_eq!(
            heading_paint(Some(LargeHeading::First(2)), 5, 3, 8, false),
            HeadingPaint::Normal
        );
    }

    #[test]
    fn breadcrumb_compacts_ancestors_before_cutting_the_current_heading() {
        let chain = ["Reference manual", "CJK 阅读", "Controls"];
        assert_eq!(breadcrumb(&chain, 14), "… › Controls");
        assert_eq!(breadcrumb(&chain, 8), "Controls");
        assert_eq!(breadcrumb(&["阅读索引"], 6), "阅读…");
    }

    #[test]
    fn picker_cursor_follows_the_filter_inside_the_panel() {
        use crate::{config::Config, navigation::Positions, terminal::Capabilities};

        let mut app = App::new(
            "# Guide\n\n## Source\n\ntext\n".into(),
            None,
            None,
            Config::default(),
            Capabilities::default(),
            (48, 17),
            Positions::new(None),
        );
        app.key("t");
        app.key("s");
        let (rows, (x, y)) = frame(&app);
        assert!(y > 0 && y < 16);
        assert!(rows[y].base.contains(" / s"));
        assert!(rows[y].base.contains(&position(x - 4, y)));
    }

    fn reader(
        source: String,
        capabilities: terminal::Capabilities,
        dimensions: (usize, usize),
    ) -> App {
        App::new(
            source,
            None,
            None,
            crate::config::Config::default(),
            capabilities,
            dimensions,
            navigation::Positions::new(None),
        )
    }

    #[test]
    fn wrapped_osc8_shares_an_id_and_caps_only_the_wire_uri() {
        let short = "https://example.org/wrapped";
        let label = "wrapping link text ".repeat(10);
        let app = reader(format!("[{label}]({short})"), Default::default(), (35, 20));
        let (rows, _) = frame(&app);
        let params: Vec<_> = rows
            .iter()
            .filter_map(|row| {
                let (_, osc8) = row.base.split_once("\x1b]8;")?;
                let (params, uri) = osc8.split_once(';')?;
                uri.starts_with(short).then_some(params)
            })
            .collect();
        assert!(params.len() >= 3, "{params:?}");
        assert!(params[0].starts_with("id=z"));
        assert!(
            params
                .iter()
                .all(|params_on_row| *params_on_row == params[0])
        );

        let at_limit = format!("{short}{}", "x".repeat(2083 - short.len()));
        let over_limit = format!("{at_limit}x");
        let mut app = reader(
            format!("[long]({over_limit})"),
            Default::default(),
            (35, 20),
        );
        assert_eq!(
            url(&app, &Target::Link(at_limit.clone())).as_deref(),
            Some(at_limit.as_str())
        );
        assert!(url(&app, &Target::Link(over_limit.clone())).is_none());
        assert_eq!(app.key("Enter"), super::super::Action::Open(over_limit));
    }

    #[test]
    fn monochrome_highlights_and_ansi256_quantization() {
        let app = reader(
            "text".into(),
            terminal::Capabilities {
                color: ColorMode::None,
                ..Default::default()
            },
            (32, 9),
        );
        for surface in [Surface::Selected, Surface::Found] {
            let mut paint = String::new();
            Ink::new(&app, Style::default(), Some(surface), true, None).write(&mut paint);
            assert_eq!(paint, "\x1b[0m\x1b[7m");
        }
        let (rows, _) = frame(&app);
        assert!(rows.iter().all(|row| row.clear == "\x1b[0m"));

        let mut colors = String::new();
        sgr_color(
            &mut colors,
            Color::Rgb { r: 255, g: 0, b: 0 },
            false,
            ColorMode::Ansi256,
        );
        sgr_color(
            &mut colors,
            Color::Rgb {
                r: 128,
                g: 128,
                b: 128,
            },
            true,
            ColorMode::Ansi256,
        );
        assert_eq!(colors, ";38;5;196;48;5;244");
    }

    #[test]
    fn oversized_heading_paints_plain_and_uses_no_scaled_rows() {
        let heading = format!("a{}Z", "\u{301}".repeat(2050));
        let app = reader(
            format!("# {heading}\n\nA normal paragraph"),
            terminal::Capabilities {
                osc66: true,
                ..Default::default()
            },
            (70, 12),
        );
        let (rows, _) = frame(&app);
        assert!(rows.iter().any(|row| row.base.contains(&heading)));
        assert!(
            rows.iter()
                .all(|row| row.scaled.is_none() && row.pair.is_none())
        );
    }

    #[test]
    fn unpaintable_overlays_decline_or_close_on_resize() {
        let mut app = reader(
            "# Title\n\nFirst\n\nSecond".into(),
            Default::default(),
            (20, 5),
        );
        app.key("t");
        assert!(app.overlay.is_none());
        assert_eq!(app.status, "Too small for outline");
        app.resize(50, 12);
        app.key("F1");
        assert!(app.overlay.is_some());
        app.resize(15, 8);
        assert!(app.overlay.is_none());
        let cursor = app.cursor;
        app.key("j");
        assert_ne!(app.cursor, cursor);
    }
}
