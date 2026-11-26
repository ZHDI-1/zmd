use std::{fmt::Write, ops::Range};

use crossterm::style::Color;

use super::{App, Overlay, PromptKind, View};
use crate::{
    layout::{LargeHeading, Line},
    navigation::{self, Destination},
    terminal::{self, Row, position},
    text::{self, Span, Style, Target},
    theme::{Role, Surface},
};

pub const HELP: &[&str] = &[
    "j/k ↑/↓    Move a visual line        h/l    Pan or move a character",
    "Ctrl-d/u   Half page                  Ctrl-f/b, Space    Full page",
    "gg/G       Top/bottom                 H/M/L    Viewport top/middle/bottom",
    "Ctrl-e/y   Scroll viewport            zt/zz/zb    Align cursor line",
    "Tab/za     Toggle fold                zc/zo, zC/zO    Close/open, recursive",
    "zM/zR      Close/open all             1–6    Expand heading levels",
    "t/T        TOC popup/sidebar          r    Files in directory mode",
    "]]/[[      Same-level headings        ]h/[h    Any heading",
    "ma/'a      Set/jump mark a–z           Ctrl-o/i    History (Alt-i forward)",
    "/ and ?    Forward/backward search    n/N    Next/previous search match",
    "re: or \\v Use a regex in search      */#    Search word at cursor",
    "f/Enter    Link hints/activate        K    Preview target or footnote",
    "v/V        Select characters/lines    w/b, 0/$, {/}    Selection motions",
    "y/yt       Copy Markdown/TSV          c    Snippet copy hints",
    "Y          Copy raw section           R    Raw code view",
    "Enter/z    Table zoom                 T or vt on table    Toggle cards",
    "# on code  Toggle line numbers        W    Wrap code",
    "A          Cycle text width mode      zi/zp    Toggle Org guides/Pangu",
    "zS         Cycle table separators     zf    Focus current section",
    "C          Cycle themes               s    Toggle math/diagram source",
    "e          Edit at current line       Esc    Close overlay/view",
    "F1         Help                       q    Quit",
];

fn sgr_color(out: &mut String, color: Color, background: bool) {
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
            let _ = write!(out, ";{};2;{r};{g};{b}", if background { 48 } else { 38 });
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
}

impl Ink {
    fn new(
        app: &App,
        style: Style,
        surface: Option<Surface>,
        focused: bool,
        cap: Option<u8>,
    ) -> Self {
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
        }
    }

    fn write(self, out: &mut String) {
        out.push_str("\x1b[0");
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
        sgr_color(out, self.colors.0, false);
        sgr_color(out, self.colors.1, true);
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
    if surface.is_some() && ink.colors.1 == Color::Reset {
        let _ = write!(out, "\x1b[{width}X");
    }
    out.push_str(clipped);
    if surface.is_some() && ink.colors.1 != Color::Reset {
        out.push_str(&" ".repeat(width - text::width(clipped)));
    }
}

fn url(app: &App, target: &Target) -> Option<String> {
    if !app.config.osc8 || matches!(target, Target::Footnote(_)) {
        return None;
    }
    match navigation::destination(target, app.path.as_deref(), &app.files) {
        Destination::External(url) => Some(terminal::uri_escape(&url)),
        Destination::File(path) | Destination::Editor(path, _) => Some(terminal::file_uri(&path)),
        Destination::Document(path, anchor) => {
            let mut uri = terminal::file_uri(&path);
            if let Some(anchor) = anchor {
                uri.push('#');
                uri.push_str(&terminal::uri_escape(&anchor));
            }
            Some(uri)
        }
        Destination::Anchor(anchor) => app.path.as_deref().map(|path| {
            format!(
                "{}#{}",
                terminal::file_uri(path),
                terminal::uri_escape(&anchor)
            )
        }),
        _ => None,
    }
}

struct Paint<'a> {
    app: &'a App,
    output: &'a mut String,
    ink: Option<Ink>,
    semantic: Option<(Style, Option<Surface>)>,
    target: Option<&'a Target>,
    hyperlink: bool,
    focused: bool,
    cap: Option<u8>,
}

impl<'a> Paint<'a> {
    fn new(app: &'a App, output: &'a mut String, focused: bool, cap: Option<u8>) -> Self {
        Self {
            app,
            output,
            ink: None,
            semantic: None,
            target: None,
            hyperlink: false,
            focused,
            cap,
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

    fn target(&mut self, target: Option<&'a Target>) {
        if self.target == target {
            return;
        }
        if self.hyperlink {
            self.output.push_str("\x1b]8;;\x1b\\");
        }
        self.target = target;
        let uri = target.and_then(|target| url(self.app, target));
        self.hyperlink = uri.is_some();
        if let Some(uri) = uri {
            let _ = write!(self.output, "\x1b]8;;{uri}\x1b\\");
        }
    }

    fn finish(mut self, surface: Option<Surface>, remaining: usize) {
        self.target(None);
        if surface.is_some_and(|surface| self.app.palette.surface(surface) != Color::Reset) {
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

fn marker(app: &App, y: usize, x: usize, selected: bool, row: &mut Row) {
    if selected && x > app.sidebar_width() {
        label(&mut row.base, app, (x - 1, y), 1, "▸", Role::Link, None);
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
    let marks = app.match_columns(line);
    let mut available = pane.saturating_sub(line.x);
    let width = line.width.min(available);
    available = if width == 0 { available } else { width };
    let prefix_width: usize = line.prefix.iter().map(|g| g.width).sum();
    let cursor = (x + prefix_width + app.cursor.col.saturating_sub(pan))
        .min(horizontal + pane.saturating_sub(1));
    let footnote_hover = matches!(
        app.active_line().target(app.cursor.col),
        Some(Target::Footnote(_))
    );
    let allow_large =
        app.overlay.is_none() && app.visual.is_none() && marks.is_empty() && !footnote_hover;
    let mut heading = heading_paint(line.large, index, app.top, bottom, allow_large);
    if let HeadingPaint::Large(level) = heading {
        let plain: String = line.content.iter().map(|g| g.text.as_str()).collect();
        let runs = terminal::scaled_runs(&plain, level);
        let necessary: usize = runs.iter().map(|(width, _)| width).sum();
        if necessary > available.saturating_sub(prefix_width)
            || available <= prefix_width + 1
            || runs.is_empty()
        {
            heading = HeadingPaint::Normal;
        } else {
            let mut sequence = position(x + prefix_width, y);
            let style = Style {
                bold: true,
                role: Role::Heading(level),
                ..Style::default()
            };
            Ink::new(app, style, surface, focus, None).write(&mut sequence);
            for (_, code) in runs {
                sequence.push_str(&code);
            }
            row.scaled = Some(sequence);
            row.pair = Some(y + 1);
        }
    }
    if heading == HeadingPaint::Occupied {
        row.pair = Some(y - 1);
    }
    marker(app, y, x, app.cursor.row == index, row);
    if available == 0 {
        return cursor;
    }
    row.base.push_str(&position(x, y));
    let mut paint = Paint::new(app, &mut row.base, focus, line.cap);
    let mut used = 0;
    for g in &line.prefix {
        if used + g.width > available {
            break;
        }
        paint.style(g.style, surface);
        paint.output.push_str(&g.text);
        used += g.width;
    }
    if heading != HeadingPaint::Normal {
        paint.finish(surface, available - used);
        return cursor;
    }
    let content_start = used;
    let mut col = 0;
    for g in &line.content {
        let start = col;
        col += g.width;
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
        if used + g.width > available {
            break;
        }
        let overlaps = |range: &Range<usize>| start < range.end && col > range.start;
        let surface = if selected_range.as_ref().is_some_and(overlaps) {
            Some(Surface::Selected)
        } else if marks.iter().any(overlaps) {
            Some(Surface::Found)
        } else {
            surface
        };
        paint.target(g.target.as_ref());
        paint.style(g.style, surface);
        paint.output.push_str(&g.text);
        used += g.width;
    }
    paint.finish(surface, if width > 0 { available - used } else { 0 });
    cursor
        .max(x + content_start)
        .min(horizontal + pane.saturating_sub(1))
}

fn title(app: &App) -> String {
    let name = app
        .path
        .as_deref()
        .and_then(std::path::Path::file_name)
        .map_or_else(|| "stdin".into(), |file| file.to_string_lossy());
    let chain = app
        .doc
        .section_chain(app.active_line().section)
        .into_iter()
        .map(|section| &app.doc.folds[app.doc.sections[section].fold].key.title[..])
        .collect::<Vec<_>>()
        .join(" › ");
    match app.view {
        View::Zoom(_) => format!("{name}  │  Table zoom"),
        _ if chain.is_empty() => name.into_owned(),
        _ => format!("{name}  │  {chain}"),
    }
}

fn header(app: &App, row: &mut Row) {
    let count = app.doc.line_count().max(1);
    let source = app.source_line().min(count);
    let percent = (source * 100) / count;
    let remaining = count.saturating_sub(source);
    let seconds = remaining.saturating_mul(2);
    let time = if seconds < 60 {
        format!("{seconds}s left")
    } else {
        format!("{}m left", seconds.div_ceil(60))
    };
    let right = format!("{percent}%  L{source}  {time} ");
    let title = format!(" {}", title(app));
    let width = text::width(&right).min(app.width);
    let (width, right) = if app.width < 20 {
        (0, "")
    } else {
        (width, right.as_str())
    };
    label(
        &mut row.base,
        app,
        (0, 0),
        app.width - width,
        &title,
        Role::Text,
        Some(Surface::Chrome),
    );
    label(
        &mut row.base,
        app,
        (app.width - width, 0),
        width,
        right,
        Role::Muted,
        Some(Surface::Chrome),
    );
}

fn footer(app: &App, row: &mut Row, y: usize) {
    let view = match (&app.overlay, app.visual, app.view) {
        (Some(Overlay::Prompt(prompt)), _, _) => match prompt.kind {
            PromptKind::Search(false) => format!("/{}", prompt.input),
            PromptKind::Search(true) => format!("?{}", prompt.input),
            PromptKind::Toc => format!("TOC  {}", prompt.input),
            PromptKind::Files => format!("Files  {}", prompt.input),
        },
        (Some(Overlay::Hint { links, .. }), _, _) if links.is_empty() => {
            "COPY HINTS  ·  a–z to copy".into()
        }
        (Some(Overlay::Hint { .. }), _, _) => "LINK HINTS  ·  a–z to open".into(),
        (_, Some((_, true)), _) => "VISUAL LINE".into(),
        (_, Some(_), _) => "VISUAL".into(),
        (_, _, View::Zoom(_)) => "TABLE  ·  h/l pan  ·  Esc return".into(),
        _ => "NORMAL".into(),
    };
    let status = if app.status.is_empty() {
        String::new()
    } else {
        format!("  │  {}", app.status)
    };
    let focus = if app.focus { "  │  focus" } else { "" };
    let mut content = format!(" {view}{status}{focus}");
    if app.overlay.is_none()
        && app.visual.is_none()
        && app.status.is_empty()
        && let Some(Target::Footnote(note)) = app.active_line().target(app.cursor.col)
        && let Some(footnote) = app.doc.footnotes.get(note)
    {
        content.push_str(&format!("  │  ¹ {}", footnote.text));
    }
    let right = format!("{}  F1 Help  q Quit ", app.palette.name);
    let room = text::width(&right);
    let secondary = if app.width >= room + 28 { room } else { 0 };
    label(
        &mut row.base,
        app,
        (0, y),
        app.width - secondary,
        &content,
        Role::Text,
        Some(Surface::Chrome),
    );
    if secondary > 0 {
        label(
            &mut row.base,
            app,
            (app.width - secondary, y),
            secondary,
            &right,
            Role::Muted,
            Some(Surface::Chrome),
        );
    }
}

pub(super) fn sidebar_start(app: &App) -> usize {
    let active = app.active_line().section.unwrap_or(0);
    active
        .saturating_sub(app.body_height().saturating_sub(1) / 2)
        .min(app.doc.sections.len().saturating_sub(app.body_height()))
}

fn sidebar(app: &App, rows: &mut [Row], body: Range<usize>) {
    let width = app.sidebar_width();
    if width == 0 {
        return;
    }
    let start = sidebar_start(app);
    for (i, y) in body.enumerate() {
        let id = start + i;
        let active = app.active_line().section == Some(id);
        let (content, role) =
            app.doc
                .sections
                .get(id)
                .map_or((String::new(), Role::Muted), |section| {
                    let fold = &app.doc.folds[section.fold];
                    let mark = if active {
                        "▸"
                    } else if app.fold_closed(section.fold) {
                        "▹"
                    } else {
                        "·"
                    };
                    (
                        format!(
                            "{}{mark} {}",
                            " ".repeat((section.level.saturating_sub(1) as usize).min(5)),
                            fold.key.title
                        ),
                        Role::Heading(section.level),
                    )
                });
        label(
            &mut rows[y].base,
            app,
            (0, y),
            width - 1,
            &content,
            role,
            Some(if active {
                Surface::Selected
            } else {
                Surface::Chrome
            }),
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
    let grip = (visible * visible / extent).clamp(1, visible);
    let start = if extent <= visible {
        0
    } else {
        app.top * (visible - grip) / (extent - visible)
    };
    let mut marks = vec![false; visible];
    for hit in &app.query.hits {
        let index = hit.source.saturating_sub(1) * visible / app.doc.line_count().max(1);
        marks[index.min(visible - 1)] = true;
    }
    for (i, y) in body.enumerate() {
        let (glyph, role) = if marks[i] {
            ("▪", Role::Heading(1))
        } else if (start..start + grip).contains(&i) {
            ("┃", Role::Muted)
        } else {
            ("│", Role::Guide)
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

fn footnote_preview(app: &App, rows: &mut [Row]) {
    if app.overlay.is_some() || app.visual.is_some() || app.height < 6 {
        return;
    }
    let Some(Target::Footnote(note)) = app.active_line().target(app.cursor.col) else {
        return;
    };
    let Some(footnote) = app.doc.footnotes.get(note) else {
        return;
    };
    let content = format!(" ¹ {}", footnote.text.replace('\n', " "));
    let y = if app.cursor.row.saturating_sub(app.top) + 1 == app.height - 2 {
        app.height - 3
    } else {
        app.height - 2
    };
    label(
        &mut rows[y].base,
        app,
        (0, y),
        app.width,
        &content,
        Role::Text,
        Some(Surface::Popup),
    );
}

fn popup(
    app: &App,
    rows: &mut [Row],
    title: &str,
    contents: &[(String, Role, bool)],
    bottom: bool,
    offset: usize,
    max_width: usize,
) -> (usize, usize) {
    let width = app.width.saturating_sub(4).max(1).min(max_width);
    let height = app.height.saturating_sub(2).max(1).min(contents.len() + 2);
    let x = app.width.saturating_sub(width) / 2;
    let y = if bottom {
        app.height.saturating_sub(height + 1)
    } else {
        app.height.saturating_sub(height) / 2
    };
    if let Some(row) = rows.get_mut(y) {
        label(
            &mut row.base,
            app,
            (x, y),
            width,
            &format!(" {title}"),
            Role::Heading(1),
            Some(Surface::Header),
        );
    }
    for i in 0..height.saturating_sub(2) {
        let screen = y + 1 + i;
        let (text, role, selected) = contents
            .get(i + offset)
            .map_or(("", Role::Text, false), |(text, role, selected)| {
                (text.as_str(), *role, *selected)
            });
        let surface = if selected {
            Surface::Selected
        } else {
            Surface::Popup
        };
        label(
            &mut rows[screen].base,
            app,
            (x, screen),
            width,
            &format!(" {}{text}", if selected { "▸ " } else { "  " }),
            role,
            Some(surface),
        );
    }
    if height > 1
        && let Some(row) = rows.get_mut(y + height - 1)
    {
        label(
            &mut row.base,
            app,
            (x, y + height - 1),
            width,
            "",
            Role::Muted,
            Some(Surface::Popup),
        );
    }
    (x, y)
}

fn help(app: &App, rows: &mut [Row], offset: usize, compact: bool) {
    let mut help: Vec<_> = HELP
        .iter()
        .map(|text| ((*text).to_owned(), Role::Text, false))
        .collect();
    if compact {
        help = [9, 4, 13, 16, 21]
            .into_iter()
            .map(|i| help[i].clone())
            .collect();
    }
    popup(
        app,
        rows,
        if compact {
            "Quick keys · type for backward search"
        } else {
            "Keyboard shortcuts"
        },
        &help,
        false,
        offset,
        80,
    );
}

fn overlays(app: &App, rows: &mut [Row], cursor: (usize, usize)) -> (usize, usize) {
    match &app.overlay {
        Some(Overlay::Prompt(prompt)) => {
            let cursor_at = |prefix: usize| {
                (
                    text::width(&prompt.input)
                        .saturating_add(prefix)
                        .min(app.width - 1),
                    app.height - 1,
                )
            };
            match prompt.kind {
                PromptKind::Search(back) => {
                    if back && prompt.input.is_empty() {
                        help(app, rows, 0, true);
                    }
                    cursor_at(2)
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
                    let offset = prompt
                        .choice
                        .saturating_sub(app.height.saturating_sub(5) / 2)
                        .min(items.len().saturating_sub(app.height.saturating_sub(4)));
                    popup(app, rows, "Table of contents", &items, false, offset, 74);
                    cursor_at(6)
                }
                PromptKind::Files => {
                    let items: Vec<_> = app
                        .file_items(&prompt.input)
                        .into_iter()
                        .enumerate()
                        .map(|(i, id)| {
                            let path = &app.files[id];
                            let relative = app
                                .root
                                .as_deref()
                                .and_then(|root| path.strip_prefix(root).ok())
                                .unwrap_or(path);
                            (
                                relative.display().to_string(),
                                Role::Text,
                                i == prompt.choice,
                            )
                        })
                        .collect();
                    let offset = prompt
                        .choice
                        .saturating_sub(app.height.saturating_sub(5) / 2)
                        .min(items.len().saturating_sub(app.height.saturating_sub(4)));
                    popup(app, rows, "Markdown files", &items, false, offset, 74);
                    cursor_at(8)
                }
            }
        }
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
                        + line.prefix.iter().map(|g| g.width).sum::<usize>();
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
            let glyphs = text::glyphs(&[Span::new(body)], false);
            let limit = app.width.saturating_sub(9).clamp(1, 66);
            let contents: Vec<_> = text::wrap(&glyphs, limit)
                .into_iter()
                .map(|part| {
                    (
                        glyphs[part].iter().map(|g| g.text.as_str()).collect(),
                        Role::Text,
                        false,
                    )
                })
                .collect();
            popup(
                app,
                rows,
                title,
                &contents,
                true,
                (*offset).min(contents.len().saturating_sub(1)),
                74,
            );
            cursor
        }
        Some(Overlay::Help(offset)) => {
            help(app, rows, *offset, false);
            cursor
        }
        None => {
            footnote_preview(app, rows);
            cursor
        }
    }
}

pub(super) fn frame(app: &App) -> (Vec<Row>, (usize, usize)) {
    let mut clear = String::from("\x1b[0");
    sgr_color(&mut clear, app.palette.bg, true);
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
    let end = if raw || app.height <= 2 {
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
        sidebar(app, &mut rows, start..end);
        scrollbar(app, &mut rows, start..end);
        if app.height > 2 {
            footer(app, &mut rows[end], end);
        }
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
}
