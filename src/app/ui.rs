use std::{
    borrow::Cow,
    fmt::Write,
    hash::{DefaultHasher, Hash, Hasher},
    ops::Range,
};

use crossterm::style::Color;

use super::{App, Overlay, PromptKind, View};
use crate::{
    icons::{ChromeKind, IconSet},
    layout::{LargeHeading, Line},
    navigation::{self, Destination},
    terminal::{self, ColorMode, Row, position},
    text::{self, Span, Style, Target},
    theme::{Role, Surface},
};

pub(super) const HELP_LEN: usize = 39;

fn help_items(icons: &IconSet) -> [(Cow<'static, str>, &'static str); HELP_LEN] {
    [
        (
            Cow::Owned(format!(
                "j / k  {} / {}",
                icons.typo.arrow_up, icons.typo.arrow_down
            )),
            "Move one visual line",
        ),
        (Cow::Borrowed("h / l"), "Move by character (auto-pan)"),
        (Cow::Borrowed("zh / zl"), "Pan wide block left / right"),
        (Cow::Borrowed("Ctrl-d / Ctrl-u"), "Move half a page"),
        (
            Cow::Borrowed("Ctrl-f / Ctrl-b / Space"),
            "Move a full page",
        ),
        (Cow::Borrowed("gg / G"), "Go to start or end"),
        (Cow::Borrowed("H / M / L"), "Go to a viewport row"),
        (Cow::Borrowed("Ctrl-e / Ctrl-y"), "Scroll the viewport"),
        (
            Cow::Borrowed("zt / zz / zb"),
            "Place cursor at top/mid/bottom",
        ),
        (Cow::Borrowed("Tab / za"), "Toggle the current fold"),
        (Cow::Borrowed("zc / zo  zC / zO"), "Close or open a fold"),
        (
            Cow::Owned(format!("zM / zR  zm / zr  1{}6", icons.typo.en_dash)),
            "Fold all, more or less, or by level",
        ),
        (Cow::Borrowed("t / T  r"), "Outline, sidebar, files"),
        (Cow::Borrowed("]] / [[  ]h / [h"), "Jump between headings"),
        (Cow::Borrowed("ma / 'a"), "Set or jump to a mark"),
        (
            Cow::Borrowed("Ctrl-o / Ctrl-i"),
            "History (Alt-i also forward)",
        ),
        (Cow::Borrowed("/ / ?"), "Find forward or backward"),
        (Cow::Borrowed("n / N"), "Next or previous match"),
        (Cow::Borrowed("re: / \\v  * / #"), "Regex or find the word"),
        (
            Cow::Borrowed("f / Enter / K"),
            "Hint, open or preview links",
        ),
        (
            Cow::Borrowed("v / V  o"),
            "Visual select and swap anchor",
        ),
        (
            Cow::Borrowed("w W b B e E ge"),
            "Word / WORD motions (in v / y)",
        ),
        (
            Cow::Borrowed("iw aw iW ip i\" i("),
            "Text objects (in v / y)",
        ),
        (
            Cow::Borrowed("f F t T ; , %"),
            "Character find in v / y, or match bracket",
        ),
        (
            Cow::Borrowed("yy y{motion} / yt / yc"),
            "Yank line, motion, TSV or CSV",
        ),
        (Cow::Borrowed("gc / Y"), "Copy code/figure or section"),
        (Cow::Borrowed("Enter / T"), "Zoom table or show cards"),
        (Cow::Borrowed("R / W  #"), "Raw code, wrap, line numbers"),
        (Cow::Borrowed("A / zi / zp"), "Width, Org guides, spacing"),
        (
            Cow::Borrowed("zS / zB / zf"),
            "Table separators, border, focus",
        ),
        (Cow::Borrowed("C / s / e"), "Theme, source, editor"),
        (Cow::Borrowed("F1 / Esc / q"), "Keys, close, quit"),
        (
            Cow::Borrowed("0 / ^ / $ / g_"),
            "Line start, non-blank, or end",
        ),
        (Cow::Borrowed("{ / }"), "Previous or next block"),
        (Cow::Borrowed("]l / [l"), "Focus next or previous link"),
        (
            Cow::Borrowed("gf / gx / gl / gy"),
            "Follow path, open outside, pick, or yank link",
        ),
        (
            Cow::Borrowed("gb / gs"),
            "Find backlinks or toggle spoiler",
        ),
        (Cow::Borrowed("raw:"), "Search source text"),
        (
            Cow::Borrowed("c / gr / gY / ]c"),
            "Comment, review list, copy open, jump",
        ),
    ]
}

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
    fn new(app: &App, style: Style, surface: Option<Surface>, focused: bool) -> Self {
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
        let fg = app.palette.foreground(style.role, surface, focused);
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
    let ink = Ink::new(app, Style::role(role), surface, true);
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
        }
    }

    fn style(&mut self, style: Style, surface: Option<Surface>) {
        if self.semantic == Some((style, surface)) {
            return;
        }
        self.semantic = Some((style, surface));
        let ink = Ink::new(self.app, style, surface, self.focused);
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
        let ink = Ink::new(app, style, surface, true);
        last_bg = ink.colors.1;
        ink.write(out);
        out.push_str(clipped);
        used += text::width(clipped);
    }
    if used < width && surface.is_some() && last_bg != Color::Reset {
        let ink = Ink::new(app, Style::default(), surface, true);
        ink.write(out);
        out.push_str(&" ".repeat(width - used));
    }
}

fn marker(app: &App, y: usize, x: usize, selected: bool, row: &mut Row) {
    if selected && x > app.sidebar_width() {
        let col = if x >= app.sidebar_width() + 2 {
            x - 2
        } else {
            x - 1
        };
        label(
            &mut row.base,
            app,
            (col, y),
            1,
            &app.icons.rails.clean_cursor,
            Role::Link,
            None,
        );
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
        let col = if line.surface == Some(Surface::Code) && line.block.is_some() {
            col.max(line.x + prefix_width)
        } else {
            col
        };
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
            Ink::new(app, style, surface, focus).write(&mut sequence);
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
    if !app.reviews.is_empty() {
        let on_row = app.active_reviews_on_visual_row(index);
        if !on_row.is_empty() {
            let has_outdated = on_row
                .iter()
                .any(|c| c.status == crate::review::CommentStatus::Outdated);
            let col = if marker_x >= horizontal + 3 {
                Some(marker_x - 3)
            } else if marker_x >= horizontal + 2 {
                Some(marker_x - 2)
            } else {
                None
            };
            if let Some(cx) = col {
                let icon = if has_outdated {
                    app.icons.review.outdated.as_ref()
                } else {
                    app.icons.review.comment.as_ref()
                };
                let role = if has_outdated {
                    Role::Callout(3)
                } else {
                    Role::Link
                };
                label(&mut row.base, app, (cx, y), 1, icon, role, None);
            }
        }
    }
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

fn ellipsis(value: &str, width: usize, mark: &str) -> String {
    if width == 0 {
        return String::new();
    }
    if text::width(value) <= width {
        return value.to_owned();
    }
    let mark_w = text::width(mark);
    if width <= mark_w {
        return text::clip(mark, width).to_owned();
    }
    format!("{}{mark}", text::clip(value, width - mark_w))
}

fn last_cells(value: &str, width: usize, mark: &str) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    if text::width(value) <= width {
        return value.to_owned();
    }
    if width == 0 {
        return String::new();
    }
    let mark_w = text::width(mark);
    if width <= mark_w {
        return text::clip(mark, width).to_owned();
    }
    let mut used = mark_w;
    let mut start = value.len();
    for (index, glyph) in value.grapheme_indices(true).rev() {
        used += text::grapheme_width(glyph);
        if used > width {
            break;
        }
        start = index;
    }
    format!("{mark}{}", &value[start..])
}

fn breadcrumb(chain: &[&str], width: usize, icons: &IconSet) -> String {
    let divider = format!(" {} ", icons.typo.breadcrumb_sep);
    let divider_w = text::width(&divider);
    let ell = icons.typo.ellipsis.as_ref();
    let ell_w = text::width(ell);
    let Some((current, parents)) = chain.split_last() else {
        return String::new();
    };
    let mut title = ellipsis(current, width, ell);
    for parent in parents.iter().rev() {
        let remaining = width.saturating_sub(text::width(&title) + divider_w);
        if text::width(parent) > remaining {
            if remaining >= ell_w {
                title = format!("{ell}{divider}{title}");
            }
            break;
        }
        title = format!("{parent}{divider}{title}");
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
    let dot = app.icons.typo.mid_dot.as_ref();
    let right = if app.width >= 58 {
        format!("{percent}% {dot} L{source} {dot} {time} ")
    } else if app.width >= 24 {
        format!("{percent}% {dot} L{source} ")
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
        let base = app
            .footnote
            .as_ref()
            .map_or_else(|| "Footnote".to_owned(), |ctx| format!("Footnote {}", ctx.name));
        app.icons.format_title(ChromeKind::Footnote, &base)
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
            .map(|section| &app.doc.folds[app.doc.sections[section].fold].title[..])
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
    let name = ellipsis(&name, name_room, &app.icons.typo.ellipsis);
    let surface = Some(Surface::Chrome);
    if chain_visible {
        let sep = format!(" {} ", app.icons.typo.breadcrumb_sep);
        let trail = breadcrumb(
            &chain,
            available.saturating_sub(text::width(&name) + text::width(&sep)),
            &app.icons,
        );
        let (parents, current) = match trail.rsplit_once(sep.as_str()) {
            Some((head, tail)) => (Some(head), tail),
            None => (None, trail.as_str()),
        };
        let mut current_style = Style::role(Role::Text);
        current_style.bold = true;
        let lead = format!(" {name}");
        let mut parts: Vec<(&str, Style)> = vec![
            (&lead, Style::role(Role::Muted)),
            (&sep, Style::role(Role::Rule)),
        ];
        if let Some(head) = parents {
            parts.push((head, Style::role(Role::Muted)));
            parts.push((&sep, Style::role(Role::Rule)));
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
    let ell = app.icons.typo.ellipsis.as_ref();
    let info = if app.pending_reload.is_some() && app.width >= 26 {
        "Reload pending ".into()
    } else if !app.status.is_empty() && app.width >= 26 {
        format!("{} ", ellipsis(&app.status, app.width / 2 - 2, ell))
    } else if app.width >= 35 {
        "Enter Find  Esc Cancel ".into()
    } else {
        String::new()
    };
    let shown = last_cells(
        input,
        app.width.saturating_sub(text::width(&info) + 4),
        ell,
    );
    let field = format!(" {}{shown}", if back { '?' } else { '/' });
    let cursor = text::width(&field);
    (field, info, cursor)
}

fn context_hint(app: &App) -> String {
    use crate::document::Kind;
    let dot = app.icons.typo.mid_dot.as_ref();
    match app.current_kind() {
        Some(Kind::Table(_)) => "Enter Zoom".into(),
        Some(Kind::Code { .. }) => format!("R Raw {dot} za Fold"),
        Some(Kind::Diagram { .. }) => format!("Enter Zoom {dot} s Source {dot} za Fold"),
        Some(Kind::Math { .. }) => format!("s Source {dot} za Fold"),
        _ => String::new(),
    }
}

fn footer(app: &App, row: &mut Row, y: usize) {
    let detail_text = || {
        if app.status.is_empty() {
            app.automatic_preview().unwrap_or_else(|| context_hint(app))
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
                format!(" {} ", picker_name(kind).to_uppercase()),
                "".into(),
                popup_escape.into(),
                true,
            ),
        },
        (Some(Overlay::Hint { links, .. }), _, _) => {
            let dash = app.icons.typo.en_dash.as_ref();
            let (title, help) = if links.is_empty() {
                (" COPY HINTS ", format!("a{dash}z Copy  Esc Close "))
            } else {
                (" LINK HINTS ", format!("a{dash}z Open  Esc Close "))
            };
            (title.into(), "".into(), help, true)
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
            format!(
                "motion or text object (yy, ye, yw, yiw{})",
                app.icons.typo.ellipsis
            ),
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
                "h/l Move  zh/zl Pan  Esc Return ".into(),
                true,
            )
        }
        (_, _, View::Footnote) => (
            " FOOTNOTE ".into(),
            detail_text(),
            "Esc Return ".into(),
            true,
        ),
        _ => {
            let mode = if app.focus { " FOCUS " } else { "" };
            let dot = app.icons.typo.mid_dot.as_ref();
            let right = if app.width >= 54 {
                format!("/ Find {dot} t Outline {dot} F1 Keys ")
            } else if app.width >= 28 {
                format!("/ Find {dot} F1 Keys ")
            } else {
                "F1 Keys ".into()
            };
            let detail = detail_text();
            (mode.into(), detail, right, app.focus)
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
        format!(
            " {} ",
            ellipsis(detail.trim(), detail_room - 2, &app.icons.typo.ellipsis)
        )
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
    if right_width > 0 && right.contains("Keys") {
        let mut key_style = Style::role(Role::Text);
        key_style.bold = true;
        let muted = Style::role(Role::Muted);
        let sep = Style::role(Role::Rule);
        let mid_sep = format!(" {} ", app.icons.typo.mid_dot);
        let spans: Vec<(&str, Style)> = if right.contains("Outline") {
            vec![
                ("/", key_style),
                (" Find", muted),
                (&mid_sep, sep),
                ("t", key_style),
                (" Outline", muted),
                (&mid_sep, sep),
                ("F1", key_style),
                (" Keys ", muted),
            ]
        } else if right.contains("Find") {
            vec![
                ("/", key_style),
                (" Find", muted),
                (&mid_sep, sep),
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
    let ell = app.icons.typo.ellipsis.as_ref();
    for (i, y) in body.enumerate() {
        if i == 0 {
            let title = format!(" {}", app.icons.format_title(ChromeKind::Outline, "Outline"));
            label(
                &mut rows[y].base,
                app,
                (0, y),
                width - 1,
                &ellipsis(&title, width - 2, ell),
                Role::Muted,
                Some(Surface::Chrome),
            );
        } else if let Some(id) = sidebar_section(app, y) {
            let section = &app.doc.sections[id];
            let fold = &app.doc.folds[section.fold];
            let active = app.active_line().section == Some(id);
            let folded = app.fold_closed(section.fold);
            let surface = if active {
                Surface::Selected
            } else {
                Surface::Chrome
            };
            let rail = if active {
                app.icons.selected_rail.as_ref()
            } else {
                " "
            };
            let indent = " ".repeat(usize::from(section.level.saturating_sub(1)).min(5));
            let lead = format!("{rail}{indent}");
            let fold_mark = if folded {
                format!("{} ", app.icons.fold.sidebar_folded)
            } else {
                "  ".into()
            };
            let title_budget = (width - 1).saturating_sub(text::width(&lead) + text::width(&fold_mark));
            let title = ellipsis(&fold.title, title_budget, ell);
            let mut rail_style = Style::role(Role::Link);
            rail_style.bold = active;
            let mut title_style = Style::role(if active { Role::Link } else { Role::Text });
            title_style.bold = active;
            let fold_style = Style::role(if active { Role::Link } else { Role::Muted });
            label_styled(
                &mut rows[y].base,
                app,
                (0, y),
                width - 1,
                &[
                    (&lead, rail_style),
                    (&fold_mark, fold_style),
                    (&title, title_style),
                ],
                Some(surface),
            );
        } else {
            label(
                &mut rows[y].base,
                app,
                (0, y),
                width - 1,
                "",
                Role::Muted,
                Some(Surface::Chrome),
            );
        }
        label(
            &mut rows[y].base,
            app,
            (width - 1, y),
            1,
            &app.icons.box_chars.vertical,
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
    let max_grip = visible.min(3);
    let grip = (visible * visible / extent).clamp(1, max_grip);
    let start = if extent <= visible {
        0
    } else {
        app.top * (visible - grip) / (extent - visible)
    };
    for (i, y) in body.enumerate() {
        let (glyph, role) = if app.query.scrollbar_marks.get(i) == Some(&true) {
            (app.icons.scrollbar_hit.as_ref(), Role::Heading(1))
        } else if extent > visible && (start..start + grip).contains(&i) {
            (app.icons.rails.scrollbar_track.as_ref(), Role::Guide)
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
    let ell = app.icons.typo.ellipsis.as_ref();
    let padded = |value: &str, cells: usize| ellipsis(value, cells, ell);
    let bx = &app.icons.box_chars;
    let mut title_style = Style::role(Role::Link);
    title_style.bold = true;
    let border_style = Style::role(Role::Rule);
    let muted_style = Style::role(Role::Muted);
    for (screen, row) in rows.iter_mut().enumerate().skip(y).take(height) {
        let bar = screen == y || screen == y + height - 1;
        let is_divider = divider == 1 && screen == y + 2;
        let corner = if screen == y {
            (bx.top_left.as_ref(), bx.top_right.as_ref())
        } else if is_divider {
            (bx.tee_left.as_ref(), bx.tee_right.as_ref())
        } else if bar {
            (bx.bottom_left.as_ref(), bx.bottom_right.as_ref())
        } else {
            (bx.vertical.as_ref(), bx.vertical.as_ref())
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
                format!(" {} {}", menu.detail, bx.horizontal)
            } else {
                String::new()
            };
            let detail_w = text::width(&detail_text);
            let title_budget = margin.saturating_sub(detail_w + 4);
            let title_text = format!(" {} ", padded(menu.title, title_budget));
            let title_w = text::width(&title_text);
            let fill_w = margin.saturating_sub(1 + title_w + detail_w);
            let fill = bx.horizontal.repeat(fill_w);
            let mut spans = vec![
                (bx.horizontal.as_ref(), border_style),
                (&title_text, title_style),
                (&fill, border_style),
            ];
            if !detail_text.is_empty() {
                spans.push((&detail_text, muted_style));
            }
            label_styled(&mut row.base, app, inner, margin, &spans, Some(surface));
        } else if is_divider {
            let line = bx.horizontal.repeat(margin);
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
            let fill = bx.horizontal.repeat(fill_w);
            label_styled(
                &mut row.base,
                app,
                inner,
                margin,
                &[
                    (bx.horizontal.as_ref(), border_style),
                    (&key_text, muted_style),
                    (&fill, border_style),
                ],
                Some(surface),
            );
        } else if screen < body
            && let Some(filter) = menu.filter
        {
            let value = last_cells(filter, margin.saturating_sub(5), ell);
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
            let surface = if selected { Surface::Selected } else { surface };
            let rail = if selected {
                format!("{} ", app.icons.selected_rail)
            } else {
                "  ".into()
            };
            let rail_w = text::width(&rail);
            let value = padded(value, margin.saturating_sub(rail_w + 1));
            let mut rail_style = Style::role(Role::Link);
            rail_style.bold = selected;
            let mut item_style = Style::role(role);
            item_style.bold = selected;
            label_styled(
                &mut row.base,
                app,
                inner,
                margin,
                &[(&rail, rail_style), (&value, item_style)],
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
        OverlayKind::Comment => width >= 24 && height >= 8,
        OverlayKind::Reviews | OverlayKind::Preview | OverlayKind::Help => {
            popup_geometry(width.saturating_sub(4), height, false).is_some()
        }
    }
}

fn help(app: &App, rows: &mut [Row], offset: usize, compact: bool) {
    let quick = [16, 17, 9, 12, 21, 25, 31];
    let all = help_items(&app.icons);
    let source: Vec<(&str, &str)> = if compact {
        quick
            .into_iter()
            .map(|i| (all[i].0.as_ref(), all[i].1))
            .collect()
    } else {
        all.iter().map(|(keys, action)| (keys.as_ref(), *action)).collect()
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
    let quick_title = format!(
        "Quick keys {} type for backward search",
        app.icons.typo.mid_dot
    );
    let title = app.icons.format_title(
        ChromeKind::Help,
        if compact {
            &quick_title
        } else {
            "Keyboard shortcuts"
        },
    );
    popup(
        app,
        rows,
        Popup {
            title: &title,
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

fn picker_name(kind: PromptKind) -> &'static str {
    match kind {
        PromptKind::Toc => "Table of contents",
        PromptKind::Files => "Files",
        PromptKind::Links => "Links",
        PromptKind::Backlinks => "Backlinks",
        PromptKind::Disambiguate => "Choose a destination",
        PromptKind::Search(_) => "Search",
    }
}

fn picker_title(app: &App, kind: PromptKind) -> String {
    let chrome = match kind {
        PromptKind::Toc => ChromeKind::Outline,
        PromptKind::Files => ChromeKind::Files,
        PromptKind::Links => ChromeKind::Links,
        PromptKind::Backlinks => ChromeKind::Backlinks,
        PromptKind::Disambiguate => ChromeKind::Disambiguate,
        PromptKind::Search(_) => ChromeKind::Search,
    };
    app.icons.format_title(chrome, picker_name(kind))
}

fn picker(
    app: &App,
    rows: &mut [Row],
    prompt: &super::Prompt,
    mut items: Vec<(String, Role, bool)>,
) -> (usize, usize) {
    let count = items.len();
    let title = picker_title(app, prompt.kind);
    if items.is_empty() {
        let empty = if prompt.scan_note.is_some() {
            "No matches in scanned files"
        } else {
            "No matches"
        };
        items.push((empty.into(), Role::Muted, false));
    }
    let mut detail = format!("{count} {}", if count == 1 { "match" } else { "matches" });
    if let Some(note) = &prompt.scan_note {
        detail.push(' ');
        detail.push_str(app.icons.typo.mid_dot.as_ref());
        detail.push(' ');
        detail.push_str(note);
    }
    let height = app.height.saturating_sub(5).max(1);
    let offset = prompt
        .choice
        .saturating_sub(height / 2)
        .min(items.len().saturating_sub(height));
    let keys = format!(
        "{}/{} Move  Enter Open  Esc Close",
        app.icons.typo.arrow_up, app.icons.typo.arrow_down
    );
    popup(
        app,
        rows,
        Popup {
            title: &title,
            detail,
            filter: Some(&prompt.input),
            keys: &keys,
            bottom: false,
            width: 74,
        },
        &items,
        offset,
    )
    .unwrap_or((1.min(app.width - 1), app.height - 1))
}

/// Paint an Editorial Rail read-only comment card:
/// pure surface block + thin left rail (`▎`) + `icon  Lxx` header + wrapped body + 1-row bottom padding.
fn paint_readonly_review_card(
    app: &App,
    rows: &mut [Row],
    x: usize,
    y: usize,
    width: usize,
    max_y: usize,
    comment: &crate::review::ReviewComment,
) -> usize {
    if y >= max_y || width < 8 {
        return 0;
    }
    let surface = Surface::Popup;
    let rail = app.icons.rails.review.as_ref();
    let ell = app.icons.typo.ellipsis.as_ref();
    let inner_w = width.saturating_sub(4).max(1);
    let body_rows = super::review::readonly_card_rows(comment, inner_w);
    // 1 header + body_rows + 1 bottom padding row
    let total_h = (1 + body_rows.len() + 1).min(max_y - y);

    let is_warn = comment.status == crate::review::CommentStatus::Outdated
        || comment.kind == crate::review::CommentKind::Issue;
    let accent_role = if is_warn { Role::Callout(3) } else { Role::Link };
    let rail_style = Style::role(accent_role);
    let mut head_style = Style::role(accent_role);
    head_style.bold = true;
    let body_style = Style::role(Role::Text);

    let icon = if comment.status == crate::review::CommentStatus::Outdated {
        app.icons.review.outdated.as_ref()
    } else {
        app.icons.review.comment.as_ref()
    };
    let loc = if comment.anchor.source_start == comment.anchor.source_end {
        format!("L{}", comment.anchor.source_start)
    } else {
        format!("L{}-L{}", comment.anchor.source_start, comment.anchor.source_end)
    };
    let header = format!("  {}", ellipsis(&format!("{icon}  {loc}"), inner_w, ell));

    // Header row
    label_styled(
        &mut rows[y].base,
        app,
        (x, y),
        width,
        &[(rail, rail_style), (&header, head_style)],
        Some(surface),
    );
    // Body rows
    let body_count = body_rows.len().min(total_h.saturating_sub(1));
    for (idx, line) in body_rows.iter().take(body_count).enumerate() {
        let sy = y + 1 + idx;
        let text = format!("  {}", ellipsis(line, inner_w, ell));
        label_styled(
            &mut rows[sy].base,
            app,
            (x, sy),
            width,
            &[(rail, rail_style), (&text, body_style)],
            Some(surface),
        );
    }
    // Bottom-only padding row (extends surface + left rail by 1 cell)
    let pad_y = y + 1 + body_count;
    if pad_y < y + total_h {
        label_styled(
            &mut rows[pad_y].base,
            app,
            (x, pad_y),
            width,
            &[(rail, rail_style), (" ", body_style)],
            Some(surface),
        );
    }
    total_h
}

/// Paint an E2 Editorial Rail active editing comment card:
/// pure surface block + bold focus rail (`┃`) + `icon  Lxx` header + compact auto-growing body
/// + optional first-time hint row (`Ctrl-x` dismisses permanently) + 1-row bottom padding.
fn paint_editing_review_card(
    app: &App,
    rows: &mut [Row],
    x: usize,
    y: usize,
    width: usize,
    max_y: usize,
    modal: &super::review::CommentModal,
) -> (usize, (usize, usize)) {
    let avail_h = max_y.saturating_sub(y);
    if avail_h < 3 || width < 14 {
        return (0, (x.min(app.width - 1), y.min(app.height - 1)));
    }
    let surface = Surface::Popup;
    let rail = app.icons.rails.review_edit.as_ref();
    let ell = app.icons.typo.ellipsis.as_ref();
    let dot = app.icons.typo.mid_dot.as_ref();

    let inner_w = width.saturating_sub(4).max(1);
    let show_hint = !app.comment_hint_dismissed;
    let hint_rows = usize::from(show_hint);
    let chrome_rows = 1 + hint_rows + 1; // header + optional hint + 1 bottom pad
    let want_body = app.comment_editor_visible_rows(modal, inner_w);
    let editor_rows = want_body.min(avail_h.saturating_sub(chrome_rows)).max(1);
    let has_bottom_pad = (1 + editor_rows + hint_rows) < avail_h;
    let total_h = (1 + editor_rows + hint_rows + usize::from(has_bottom_pad)).min(avail_h);

    let accent_role = if modal.editor.kind == crate::review::CommentKind::Issue {
        Role::Callout(3)
    } else {
        Role::Link
    };
    let mut rail_style = Style::role(accent_role);
    rail_style.bold = true;
    let mut head_style = Style::role(accent_role);
    head_style.bold = true;
    let muted_style = Style::role(Role::Muted);
    let text_style = Style::role(Role::Text);

    // Header row: `┃  󱋄  L57` (no kind word; right side only Vim badge / char warn)
    let icon = app.icons.review.edit.as_ref();
    let loc = if modal.anchor.source_start == modal.anchor.source_end {
        format!("L{}", modal.anchor.source_start)
    } else {
        format!("L{}-L{}", modal.anchor.source_start, modal.anchor.source_end)
    };
    let left_head = format!("  {icon}  {loc}");

    let mut right_parts = Vec::new();
    if let Some(badge) = modal.editor.mode_badge() {
        right_parts.push(badge.to_owned());
    }
    let chars = modal.editor.char_count();
    if chars >= crate::review::WARN_COMMENT_CHARS {
        right_parts.push(format!("{chars}/{}", crate::review::MAX_COMMENT_CHARS));
    }
    let right_head = right_parts.join(&format!(" {dot} "));
    let right_w = text::width(&right_head);
    let left_budget = width.saturating_sub(3 + right_w + usize::from(right_w > 0));
    let left_clipped = ellipsis(&left_head, left_budget, ell);
    let pad_w = width
        .saturating_sub(1 + text::width(&left_clipped) + right_w + usize::from(right_w > 0));
    let pad = " ".repeat(pad_w);
    let mut head_spans = vec![(rail, rail_style), (left_clipped.as_str(), head_style)];
    if !right_head.is_empty() {
        let rstyle = if chars >= crate::review::WARN_COMMENT_CHARS {
            Style::role(Role::Callout(3))
        } else {
            muted_style
        };
        head_spans.push((pad.as_str(), muted_style));
        head_spans.push((right_head.as_str(), rstyle));
    }
    label_styled(
        &mut rows[y].base,
        app,
        (x, y),
        width,
        &head_spans,
        Some(surface),
    );

    // Compact auto-growing editor body rows
    let (wrapped, cursor_row, cursor_col) = modal.editor.visual_lines(inner_w);
    let scroll = modal
        .editor
        .scroll_top
        .min(wrapped.len().saturating_sub(editor_rows));
    let visual = modal.editor.visual_range();
    let body_y = y + 1;
    for i in 0..editor_rows {
        let sy = body_y + i;
        let idx = scroll + i;
        if let Some(wrow) = wrapped.get(idx) {
            let selected =
                visual.is_some_and(|(vs, ve)| wrow.byte_end > vs && wrow.byte_start < ve);
            let row_surface = if selected { Surface::Selected } else { surface };
            let content = format!("  {}", ellipsis(&wrow.text, inner_w, ell));
            label_styled(
                &mut rows[sy].base,
                app,
                (x, sy),
                width,
                &[(rail, rail_style), (&content, text_style)],
                Some(row_surface),
            );
        } else {
            label_styled(
                &mut rows[sy].base,
                app,
                (x, sy),
                width,
                &[(rail, rail_style), (" ", text_style)],
                Some(surface),
            );
        }
    }

    // Optional first-time hint row (permanently dismissed with Ctrl-x)
    let mut next_y = body_y + editor_rows;
    if show_hint && next_y < y + total_h {
        let hint = format!(
            "  {}",
            ellipsis("Ctrl-s Save  Esc Close  Ctrl-x Hide", inner_w, ell)
        );
        label_styled(
            &mut rows[next_y].base,
            app,
            (x, next_y),
            width,
            &[(rail, rail_style), (&hint, muted_style)],
            Some(surface),
        );
        next_y += 1;
    }

    // Bottom-only padding row
    if has_bottom_pad && next_y < y + total_h {
        label_styled(
            &mut rows[next_y].base,
            app,
            (x, next_y),
            width,
            &[(rail, rail_style), (" ", text_style)],
            Some(surface),
        );
    }

    let cy = body_y + cursor_row.saturating_sub(scroll).min(editor_rows - 1);
    let cx = (x + 3 + cursor_col).min(x + width.saturating_sub(1));
    (total_h, (cx.min(app.width - 1), cy.min(app.height - 1)))
}

/// Paint the wide-pane right margin review rail, positioned right next to the prose edge
/// with a 4-column breathing gap and vertical collision push-down.
fn paint_wide_review_rail(
    app: &App,
    rows: &mut [Row],
    start: usize,
    end: usize,
) -> Option<(usize, usize)> {
    let (rail_x, rail_w) = app.review_rail_rect()?;
    if start >= end {
        return None;
    }
    let visible_end = app.top + end.saturating_sub(start);

    enum RailItem<'a> {
        Edit(&'a super::review::CommentModal),
        Read(&'a crate::review::ReviewComment),
    }

    let mut items: Vec<(usize, RailItem<'_>)> = Vec::new();
    let mut editing_id: Option<&str> = None;
    if let Some(Overlay::Comment(modal)) = &app.overlay {
        editing_id = modal.editing_id.as_deref();
        let vrow = app
            .anchor_visual_row(&modal.anchor)
            .unwrap_or(app.cursor.row);
        let desired_y = if vrow >= app.top && vrow < visible_end {
            start + (vrow - app.top)
        } else {
            start
        };
        items.push((desired_y, RailItem::Edit(modal)));
    }
    if app.reviews_expanded {
        for comment in &app.reviews {
            if comment.status == crate::review::CommentStatus::Resolved {
                continue;
            }
            if editing_id == Some(comment.id.as_str()) {
                continue;
            }
            if let Some(vrow) = app.anchor_visual_row(&comment.anchor)
                && vrow >= app.top
                && vrow < visible_end
            {
                items.push((start + (vrow - app.top), RailItem::Read(comment)));
            }
        }
    }
    items.sort_by_key(|(y, item)| (*y, matches!(item, RailItem::Read(_))));

    let mut next_free_y = start;
    let mut edit_cursor = None;
    for (desired_y, item) in items {
        let y = desired_y.max(next_free_y);
        if y >= end {
            break;
        }
        match item {
            RailItem::Edit(modal) => {
                let inner_w = rail_w.saturating_sub(4).max(1);
                let vis_h = app.comment_editor_visible_rows(modal, inner_w);
                let hint_h = usize::from(!app.comment_hint_dismissed);
                let need = (1 + vis_h + hint_h + 1).min(end - start);
                let ey = if y + need > end {
                    end.saturating_sub(need).max(next_free_y)
                } else {
                    y
                };
                let (used, cur) = paint_editing_review_card(app, rows, rail_x, ey, rail_w, end, modal);
                edit_cursor = Some(cur);
                next_free_y = (ey + used + 1).min(end);
            }
            RailItem::Read(comment) => {
                let used = paint_readonly_review_card(app, rows, rail_x, y, rail_w, end, comment);
                next_free_y = (y + used + 1).min(end);
            }
        }
    }
    edit_cursor
}

fn review_picker(
    app: &App,
    rows: &mut [Row],
    picker: &super::review::ReviewPicker,
) -> (usize, usize) {
    let indices = app.review_picker_indices(picker.filter);
    let dot = app.icons.typo.mid_dot.as_ref();
    let mut items: Vec<(String, Role, bool)> = indices
        .iter()
        .enumerate()
        .map(|(i, &idx)| {
            let c = &app.reviews[idx];
            let (status_mark, role) = match c.status {
                crate::review::CommentStatus::Open => (app.icons.review.comment.as_ref(), Role::Text),
                crate::review::CommentStatus::Outdated => {
                    (app.icons.review.outdated.as_ref(), Role::Callout(3))
                }
                crate::review::CommentStatus::Resolved => {
                    (app.icons.review.resolved.as_ref(), Role::Muted)
                }
            };
            let loc = if c.anchor.source_start == c.anchor.source_end {
                format!("L{}", c.anchor.source_start)
            } else {
                format!("L{}-{}", c.anchor.source_start, c.anchor.source_end)
            };
            let kind_part = c
                .kind
                .label()
                .map(|l| format!(" [{l}]"))
                .unwrap_or_default();
            let preview = c.body.lines().next().unwrap_or("");
            (
                format!("{status_mark} {loc}{kind_part} {dot} {preview}"),
                role,
                i == picker.choice,
            )
        })
        .collect();
    if items.is_empty() {
        items.push(("No comments".into(), Role::Muted, false));
    }
    let title = format!("{} Reviews", app.icons.review.comment);
    let detail = format!("{} {}", indices.len(), picker.filter.label());
    let height = app.height.saturating_sub(5).max(1);
    let offset = picker
        .choice
        .saturating_sub(height / 2)
        .min(items.len().saturating_sub(height));
    let keys = "Enter Jump  e Edit  x Resolve  d Del  y Copy  Tab Filter";
    popup(
        app,
        rows,
        Popup {
            title: &title,
            detail,
            filter: None,
            keys,
            bottom: false,
            width: 76,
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
                        let title = &app.doc.folds[section.fold].title;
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
        Some(Overlay::Comment(_)) => cursor,
        Some(Overlay::Reviews(picker)) => review_picker(app, rows, picker),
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
    let mut edit_cursor = None;
    let narrow_inline = !raw
        && app.review_rail_width() == 0
        && (app.reviews_expanded || matches!(app.overlay, Some(Overlay::Comment(_))));

    if narrow_inline {
        let editing_anchor = match &app.overlay {
            Some(Overlay::Comment(modal)) => Some((
                app.anchor_visual_row(&modal.anchor).unwrap_or(app.cursor.row),
                modal,
            )),
            _ => None,
        };
        let mut y = start;
        let mut index = app.top;
        while y < end && index < app.lines.len() {
            let x = line(
                app,
                &app.lines[index],
                BodyRow {
                    index,
                    y,
                    bottom,
                    pane,
                    horizontal,
                },
                &mut rows[y],
            );
            if app.cursor.row == index {
                cursor = (x, y);
            }
            y += 1;

            let frame = app.narrow_inline_frame(index);
            let card_x = horizontal + frame.x;
            let card_w = frame.width;
            let mut painted_any = false;

            // Push subsequent prose down for active narrow editing card
            if let Some((arow, modal)) = editing_anchor
                && arow == index
                && y + frame.space_above < end
            {
                y += frame.space_above;
                let (used, cur) =
                    paint_editing_review_card(app, &mut rows, card_x, y, card_w, end, modal);
                edit_cursor = Some(cur);
                y = (y + used).min(end);
                painted_any = true;
            }

            // Push subsequent prose down for narrow expanded read-only cards
            if app.reviews_expanded {
                let edit_id = editing_anchor.and_then(|(_, m)| m.editing_id.as_deref());
                for comment in app.active_reviews_on_visual_row(index) {
                    if y + frame.space_above >= end {
                        break;
                    }
                    if edit_id == Some(comment.id.as_str()) {
                        continue;
                    }
                    y += frame.space_above;
                    let used =
                        paint_readonly_review_card(app, &mut rows, card_x, y, card_w, end, comment);
                    y = (y + used).min(end);
                    painted_any = true;
                }
            }

            if painted_any {
                y = (y + frame.space_below).min(end);
            }
            index += 1;
        }
        // Fallback if editing anchor scrolled above viewport
        if edit_cursor.is_none()
            && let Some((_, modal)) = editing_anchor
        {
            let frame = app.narrow_inline_frame(app.cursor.row);
            let (_, cur) = paint_editing_review_card(
                app,
                &mut rows,
                horizontal + frame.x,
                start,
                frame.width,
                end,
                modal,
            );
            edit_cursor = Some(cur);
        }
    } else {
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
        if !raw && app.review_rail_rect().is_some() {
            edit_cursor = paint_wide_review_rail(app, &mut rows, start, end);
        }
    }
    if let Some(cur) = edit_cursor {
        cursor = cur;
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
        let icons = IconSet::default();
        let chain = ["Reference manual", "CJK 阅读", "Controls"];
        assert_eq!(breadcrumb(&chain, 14, &icons), "… › Controls");
        assert_eq!(breadcrumb(&chain, 8, &icons), "Controls");
        assert_eq!(breadcrumb(&["阅读索引"], 6, &icons), "阅读…");
        let ascii = IconSet::ascii();
        assert_eq!(breadcrumb(&chain, 14, &ascii), "~ > Controls");
        assert_eq!(breadcrumb(&["阅读索引"], 6, &ascii), "阅读~");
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

    #[test]
    fn backlink_picker_discloses_skipped_files() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target.md");
        let journal = dir.path().join("journal.md");
        std::fs::write(&target, "# Destination").unwrap();
        let mut app = App::new(
            "# Destination".into(),
            Some(target),
            Some(dir.path().into()),
            Default::default(),
            Default::default(),
            (80, 24),
            navigation::Positions::new(None),
        );
        for (contents, expected) in [
            ("x".repeat(256 * 1024 + 1), "1 file skipped"),
            ("nothing here".into(), "No matches"),
            ("[destination](target.md)".into(), "journal.md:1"),
        ] {
            std::fs::write(&journal, contents).unwrap();
            app.key("g");
            app.key("b");
            let screen: String = frame(&app).0.into_iter().map(|row| row.base).collect();
            assert!(screen.contains(expected), "{expected}");
            assert_eq!(screen.contains("file skipped"), expected == "1 file skipped");
            app.key("Esc");
        }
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
            Ink::new(&app, Style::default(), Some(surface), true).write(&mut paint);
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

    #[test]
    fn ascii_mode_chrome_and_popups_emit_pure_ascii() {
        use crate::{
            config::{Config, Icons},
            navigation::Positions,
            terminal::Capabilities,
        };

        let cfg = Config {
            icons: Icons::Ascii,
            ..Config::default()
        };
        let mut app = App::new(
            "# Guide\n\n## Section\n\nParagraph with [link](https://example.org) and ||secret||.\n\n```rust\nfn main() {}\n```\n"
                .into(),
            Some("guide.md".into()),
            None,
            cfg,
            Capabilities::default(),
            (80, 20),
            Positions::new(None),
        );
        let assert_ascii_frame = |app: &App, label: &str| {
            let (rows, _) = frame(app);
            for (i, row) in rows.iter().enumerate() {
                assert!(
                    row.base.is_ascii(),
                    "{label} row {i} contained non-ASCII: {:?}",
                    row.base.chars().filter(|c| !c.is_ascii()).collect::<Vec<_>>()
                );
            }
        };
        assert_ascii_frame(&app, "base");
        app.key("T"); // sidebar toggle
        assert_ascii_frame(&app, "sidebar");
        app.key("F1"); // help popup
        assert_ascii_frame(&app, "help");
        app.key("Esc");
        app.key("t"); // outline picker popup
        assert_ascii_frame(&app, "outline");
        app.key("Esc");
        app.key("f"); // link hints
        assert_ascii_frame(&app, "hints");
        app.key("Esc");
        app.key("y"); // yank operator footer
        assert_ascii_frame(&app, "yank");
    }

    #[test]
    fn scheme_a_hardware_cursor_tracks_mermaid_canvas_empty_figure_rows_and_auto_pan() {
        // 1. Mermaid diagram: hardware cursor moves right cell-by-cell with `l`,
        //    and empty figure rows align with column 0 of canvas rows (never card border).
        let mut app = reader(
            "```mermaid\n---\ntitle: Demo\n---\nflowchart TD\n    A[AlphaNode] --> B[BetaNode]\n```\n".into(),
            Default::default(),
            (90, 22),
        );
        let top_row = app
            .lines
            .iter()
            .position(|l| l.plain(0, 200).contains("AlphaNode"))
            .unwrap();
        while app.cursor.row < top_row {
            app.key("j");
        }
        let (_, (x0, y0)) = frame(&app);
        app.key("l");
        let (_, (x1, y1)) = frame(&app);
        assert_eq!(y1, y0);
        assert_eq!(x1, x0 + 1, "hardware cursor must move right 1 cell on Mermaid canvas");
        app.key("h");
        let (_, (x_back, _)) = frame(&app);
        assert_eq!(x_back, x0);

        // Verify empty rows inside the figure align their hardware cursor with `x0` (canvas left).
        let block = app.active_line().block;
        let mut saw_empty = false;
        for row_idx in 0..app.lines.len() {
            if app.lines[row_idx].block == block && app.lines[row_idx].content.is_empty() {
                saw_empty = true;
                app.cursor.row = row_idx;
                app.cursor.col = 0;
                let (_, (empty_x, _)) = frame(&app);
                assert_eq!(
                    empty_x, x0,
                    "empty figure row {row_idx} hardware cursor ({empty_x}) must align with canvas left ({x0})"
                );
            }
        }
        assert!(saw_empty, "expected an empty row inside titled Mermaid figure");

        // 2. Wide code line: hardware cursor pins at right edge while auto-panning, and help lists zh/zl.
        let mut wide = reader(
            "```text\n0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ\n```\n".into(),
            Default::default(),
            (32, 12),
        );
        let code_row = wide
            .lines
            .iter()
            .position(|l| l.plain(0, 200).contains("0123456789"))
            .unwrap();
        while wide.cursor.row < code_row {
            wide.key("j");
        }
        let (_, (start_x, _)) = frame(&wide);
        wide.key("$");
        assert!(wide.pan_offset() > 0);
        let (_, (end_x, _)) = frame(&wide);
        assert!(end_x > start_x && end_x < 32);
        wide.key("0");
        assert_eq!(wide.pan_offset(), 0);
        let (_, (reset_x, _)) = frame(&wide);
        assert_eq!(reset_x, start_x);

        wide.resize(80, 24);
        wide.key("F1");
        let (rows, _) = frame(&wide);
        let help_text: String = rows.iter().map(|r| r.base.as_str()).collect();
        assert!(help_text.contains("auto-pan"), "help must describe h/l auto-pan");
        assert!(help_text.contains("zh / zl"), "help must list zh / zl");
    }
}
