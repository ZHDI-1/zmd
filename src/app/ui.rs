use std::{
    fmt::Write,
    ops::Range,
};

mod paint;
use paint::{Ink, Paint, sgr_color};
#[cfg(test)]
use {crossterm::style::Color, crate::terminal::ColorMode, paint::url};
use unicode_segmentation::UnicodeSegmentation;

use super::viewport::{ContentOrigin, DisplayList, DocCol, InlineAttachment};
use super::{App, Overlay, PromptKind, View};
use crate::{
    icons::{ChromeKind, IconSet},
    layout::{LargeHeading, Line},
    navigation,
    terminal::{self, Row, position},
    text::{self, Style, Target},
    theme::{Role, Surface},
};

// Each group title occupies one display row even when shortcuts stack.
const HELP: &[(&str, &str)] = &[
    ("", "Navigation"),
    ("j / k", "Move one visual line"),
    ("h / l", "Move by character (auto-pan)"),
    ("0 / ^ / $ / g_", "Line start, non-blank, or end"),
    ("{ / }", "Previous or next block"),
    ("zh / zl", "Pan wide block left / right"),
    ("Ctrl-d / Ctrl-u", "Move half a page"),
    ("Ctrl-f / Ctrl-b / Space", "Move a full page"),
    ("gg / G", "Go to start or end"),
    ("H / M / L", "Go to a viewport row"),
    ("Ctrl-e / Ctrl-y", "Scroll the viewport"),
    ("zt / zz / zb", "Place cursor at top/mid/bottom"),
    ("zZ", "Center block, top-align tall ones"),
    ("t / T  r", "Outline, sidebar, files"),
    ("Left / Right in t", "Cycle outline heading levels"),
    ("]] / [[  ]h / [h", "Jump between headings"),
    ("ma / 'a", "Set or jump to a mark"),
    ("Ctrl-o / Ctrl-i", "History (Alt-i also forward)"),
    ("", "Folding"),
    ("Tab / za", "Toggle the current fold"),
    ("zc / zo  zC / zO", "Close or open a fold"),
    ("zM / zR  zm / zr  1-6", "Fold all, more or less, or by level"),
    ("", "Search & Links"),
    ("/ / ?", "Find forward or backward"),
    ("n / N", "Next or previous match"),
    (r"re: / \v  * / #", "Regex or find the word"),
    ("raw:", "Search source text"),
    ("f / Enter / K", "Hint, open or preview links"),
    ("]l / [l", "Focus next or previous link"),
    ("gf / gx / gl / gy", "Follow, open outside, pick, yank"),
    ("gb / gs", "Find backlinks or toggle spoiler"),
    ("", "Copy & View"),
    ("v / V  o", "Visual select and swap anchor"),
    ("w W b B e E ge", "Word / WORD motions (in v / y)"),
    ("iw aw iW ip i\" i(", "Text objects (in v / y)"),
    ("f F t T ; , %", "Find in v / y or match bracket"),
    ("yy y{motion} / yt / yc", "Yank line, motion, TSV or CSV"),
    ("gc / Y", "Copy code/figure or section"),
    ("Enter / T", "Zoom table, diagram, math / cards"),
    ("R / W  #", "Raw code, wrap, line numbers"),
    ("A / zi / zp", "Width, Org guides, spacing"),
    ("zS / zB / zf", "Table separators, border, focus"),
    ("gD / K in diagram", "Edge details / read full label"),
    ("C / s / e", "Theme, source, editor"),
    ("c / gr / gR", "Comment, review list, expand"),
    ("gY / [c / ]c", "Copy open, previous/next comment"),
    ("gU", "Updates, changelog & install manual"),
    ("F1 / Esc / q", "Keys, close, quit"),
];

pub(super) fn label(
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
    let fill = ink.needs_fill();
    if surface.is_some() && !fill {
        let _ = write!(out, "\x1b[{width}X");
    }
    out.push_str(clipped);
    if surface.is_some() && fill {
        out.push_str(&" ".repeat(width - text::width(clipped)));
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
    for &(raw, style) in spans {
        if used >= width {
            break;
        }
        let cleaned = text::safe(raw).replace(['\n', '\t'], " ");
        let clipped = text::clip(&cleaned, width - used);
        let ink = Ink::new(app, style, surface, true);
        ink.write(out);
        out.push_str(clipped);
        used += text::width(clipped);
    }
    if used < width && surface.is_some() {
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

struct BodyRow<'a> {
    highlights: &'a [Range<usize>],
    review: Option<(crate::review::CommentStatus, usize)>,
    index: usize,
    y: usize,
    bottom: usize,
    pane: usize,
    horizontal: usize,
}

fn line(
    app: &App,
    line: &Line,
    place: BodyRow,
    row: &mut Row,
    trace: &super::trace::Focus<'_>,
) -> usize {
    let BodyRow {
        highlights,
        review,
        index,
        y,
        bottom,
        pane,
        horizontal,
    } = place;
    let x = horizontal + line.x;
    let surface = line.surface;
    let focus = !app.viewport_state.focus || line.section == app.active_line().section;
    let pan = line
        .block
        .and_then(|id| app.viewport_state.pan.get(&id).copied())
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
        ContentOrigin::new(line, horizontal, pan)
            .screen(DocCol(app.cursor.col))
            .0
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
    if let Some((status, count)) = review {
        let has_outdated = status == crate::review::CommentStatus::Outdated;
        let col = if marker_x >= horizontal + 3 {
            Some(marker_x - 3)
        } else if marker_x >= horizontal + 2 {
            Some(marker_x - 2)
        } else {
            None
        };
        if let Some(cx) = col {
            let icon = match count {
                1 if has_outdated => app.icons.review.outdated.as_ref(),
                1 => app.icons.review.comment.as_ref(),
                2..=9 => &"0123456789"[count..=count],
                _ => "+",
            };
            let role = if has_outdated { Role::Callout(3) } else { Role::Link };
            label(&mut row.base, app, (cx, y), 1, icon, role, None);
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
    let trace_highlights = trace.highlights(line);
    // Reserve the last visible cell only for clipped code. Suppress the
    // decoration where it would obscure a selected or cursor-bearing glyph.
    let show_overflow = !app.config.code_wrap
        && !marks.iter().any(|m| m.contains(&(pan + available.saturating_sub(used + 1))))
        && matches!(
            surface,
            Some(Surface::Code | Surface::Insert | Surface::Delete | Surface::LineHighlight)
        )
        && matches!(line.copy, crate::layout::CopyLine::Text { .. })
        && available > used + 1
        && selected_range.is_none()
        && (app.cursor.row != index
            || cursor + app.glyph_at_cursor().map_or(1, |g| g.width()) < x + available)
        && line.content.iter().try_fold(0usize, |col, glyph| {
            let end = col + glyph.width();
            (end <= pan + available - used).then_some(end)
        }).is_none();
    let content_limit = available - usize::from(show_overflow);
    let mut col = 0;
    for g in &line.content {
        let start = col;
        col += g.width();
        if start < pan {
            if col <= pan {
                continue;
            }
            let amount = (col - pan).min(content_limit.saturating_sub(used));
            paint.style(Style::default(), surface);
            paint.output.push_str(&" ".repeat(amount));
            used += amount;
            continue;
        }
        if used + g.width() > content_limit {
            break;
        }
        let overlaps = |range: &Range<usize>| start < range.end && col > range.start;
        let masked = g
            .spoiler()
            .is_some_and(|id| !app.document.revealed_spoilers.contains(&id));
        let cell_surface = if selected_range.as_ref().is_some_and(overlaps) {
            Some(Surface::Selected)
        } else if marks.iter().any(overlaps) {
            Some(Surface::Found)
        } else if masked {
            Some(Surface::Spoiler)
        } else if g.style.highlight || (!highlights.is_empty() && g.copy_range().is_some_and(|r| {
            highlights.iter().any(|range| r.start < range.end && r.end > range.start)
        })) {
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
        } else if let Some(ink) = &trace_highlights
            && cell_surface == surface
        {
            ink.style(start, g.style)
        } else {
            g.style
        };
        paint.style(style, cell_surface);
        text::push_row_text(paint.output, &g.text);
        used += g.width();
    }
    if show_overflow {
        paint.target(None);
        paint.style(Style::role(Role::Link), surface);
        paint.output.push_str(&" ".repeat(content_limit - used));
        text::push_row_text(paint.output, &app.icons.code_overflow);
        used = available;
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
            Some(crate::document::Kind::Math { .. }) => vec!["Math zoom"],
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
    let info = if app.document.pending_reload.is_some() && app.width >= 26 {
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
        Some(Kind::Math { .. }) if app.config.kitty_math => {
            format!("Enter Zoom {dot} s Source {dot} za Fold")
        }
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
        (Some(Overlay::Update(state)), _, _) => {
            let lang = app.update.lang;
            let badge = if state.whats_new {
                lang.pick(" WHAT'S NEW ", " 更新日志 ")
            } else {
                lang.pick(" UPDATE ", " 检查更新 ")
            };
            let close = lang.pick("Esc Close ", "Esc 关闭 ");
            (badge.into(), "".into(), close.into(), true)
        }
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
        _ if app.input.operator.is_some() => (
            " YANK ".into(),
            format!(
                "motion or text object (yy, ye, yw, yiw{})",
                app.icons.typo.ellipsis
            ),
            "Esc Cancel ".into(),
            true,
        ),
        (_, _, View::Zoom(id)) => {
            let position = app.viewport_state.pan.get(&id).copied().unwrap_or(0) + 1;
            let label = match app.doc.blocks.get(id).map(|b| &b.kind) {
                Some(crate::document::Kind::Diagram { .. }) => " DIAGRAM ",
                Some(crate::document::Kind::Math { .. }) => " MATH ",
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
            let mode = if app.viewport_state.focus { " FOCUS " } else { "" };
            let dot = app.icons.typo.mid_dot.as_ref();
            let update_ver = app
                .update
                .has_visible_badge()
                .then(|| app.update.remote_update_version())
                .flatten();
            let right = match update_ver {
                Some(ver) if app.width >= 76 => {
                    let icon = app.icons.chrome(ChromeKind::Update);
                    let lbl = app.update.lang.pick("Update", "更新");
                    format!("{icon} v{ver} {dot} gU {lbl} {dot} / Find {dot} t Outline {dot} F1 Keys ")
                }
                Some(ver) if app.width >= 54 => {
                    let icon = app.icons.chrome(ChromeKind::Update);
                    format!("{icon} v{ver} gU {dot} / Find {dot} F1 Keys ")
                }
                _ if app.width >= 54 => format!("/ Find {dot} t Outline {dot} F1 Keys "),
                _ if app.width >= 28 => format!("/ Find {dot} F1 Keys "),
                _ => "F1 Keys ".into(),
            };
            let detail = detail_text();
            (mode.into(), detail, right, app.viewport_state.focus)
        }
    };
    if app.document.pending_reload.is_some()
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
        let mut update_style = Style::role(Role::Callout(2));
        update_style.bold = true;
        let mid_sep = format!(" {} ", app.icons.typo.mid_dot);
        let update_badge;
        let update_lbl;
        let mut spans: Vec<(&str, Style)> = Vec::new();
        if let Some(ver) = app
            .update
            .has_visible_badge()
            .then(|| app.update.remote_update_version())
            .flatten()
        {
            let icon = app.icons.chrome(ChromeKind::Update);
            if app.width >= 76 {
                update_badge = format!("{icon} v{ver}");
                update_lbl = format!(" {}", app.update.lang.pick("Update", "更新"));
                spans.extend([
                    (update_badge.as_str(), update_style),
                    (mid_sep.as_str(), sep),
                    ("gU", key_style),
                    (update_lbl.as_str(), muted),
                    (mid_sep.as_str(), sep),
                ]);
            } else if app.width >= 54 {
                update_badge = format!("{icon} v{ver} ");
                spans.extend([
                    (update_badge.as_str(), update_style),
                    ("gU", key_style),
                    (mid_sep.as_str(), sep),
                ]);
            }
        }
        if right.contains("Outline") {
            spans.extend([
                ("/", key_style),
                (" Find", muted),
                (&mid_sep, sep),
                ("t", key_style),
                (" Outline", muted),
                (&mid_sep, sep),
                ("F1", key_style),
                (" Keys ", muted),
            ]);
        } else if right.contains("Find") {
            spans.extend([
                ("/", key_style),
                (" Find", muted),
                (&mid_sep, sep),
                ("F1", key_style),
                (" Keys ", muted),
            ]);
        } else {
            spans.extend([("F1", key_style), (" Keys ", muted)]);
        }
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
                Role::Link,
                Some(Surface::Header),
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
        app.top.min(extent - visible) * (visible - grip) / (extent - visible)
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
    text::wrap_plain(body, limit, text::WrapMode::Words, None)
}

struct PopupItem {
    value: String,
    role: Role,
    selected: bool,
    meta: String,
}

impl PopupItem {
    fn new(value: impl Into<String>, role: Role) -> Self {
        Self { value: value.into(), role, selected: false, meta: String::new() }
    }
}

// The search algorithm scores Unicode scalars after punctuation and case
// folding. Paint entire grapheme clusters so combining marks stay attached.
fn filter_spans<'a>(
    original: &str,
    value: &'a str,
    query: &str,
    base: Style,
    spans: &mut Vec<(&'a str, Style)>,
) {
    let mut hits = Vec::new();
    if query.is_empty() || navigation::fuzzy_matches(query, original, |i| hits.push(i)).is_none()
        || hits.is_empty()
    {
        spans.push((value, base));
        return;
    }
    let mut accent = Style::role(Role::Link);
    accent.bold = true;
    accent.underline = true;
    let mut hits = hits.into_iter().peekable();
    let (mut scalar, mut start, mut active) = (0, 0, false);
    for (at, cluster) in value.grapheme_indices(true) {
        scalar += cluster.chars().flat_map(char::to_lowercase).count();
        let mut hit = false;
        while hits.next_if(|&i| i < scalar).is_some() {
            hit = true;
        }
        if hit != active {
            if at > start {
                spans.push((&value[start..at], if active { accent } else { base }));
            }
            start = at;
            active = hit;
        }
    }
    spans.push((&value[start..], if active { accent } else { base }));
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
    items: &[PopupItem],
    offset: usize,
) -> Option<(usize, usize)> {
    let width = app.width.saturating_sub(4).min(menu.width);
    let margin = width.saturating_sub(2);
    let has_filter = menu.filter.is_some();
    let (divider, frame, capacity) = popup_geometry(width, app.height, has_filter)?;
    let visible = items.len().min(capacity);
    let offset = offset.min(items.len() - visible);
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
            let detail_text = if !menu.detail.is_empty()
                && margin >= text::width(&menu.detail) + text::width(menu.title).max(12) + 8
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
            let item = &items[screen - body + offset];
            let selected = item.selected;
            let surface = if selected { Surface::Selected } else { surface };
            let rail = if selected {
                format!("{} ", app.icons.selected_rail)
            } else {
                "  ".into()
            };
            let budget = margin.saturating_sub(text::width(&rail) + 1);
            let meta_width = text::width(&item.meta);
            let show_meta = meta_width > 0 && budget >= meta_width + 16;
            let reserved = if show_meta { meta_width + 2 } else { 0 };
            let value = padded(&item.value, budget.saturating_sub(reserved));
            let mut rail_style = Style::role(Role::Link);
            rail_style.bold = selected;
            let mut item_style = Style::role(item.role);
            item_style.bold = selected || (menu.filter.is_none() && item.role == Role::Heading(2));
            let mut spans = vec![(rail.as_str(), rail_style)];
            let query = menu.filter.filter(|_| meta_width > 0).unwrap_or_default();
            // Match the full label so visible hits survive a clipped suffix.
            // The ellipsis is decoration and never a match.
            let shown = if value == item.value {
                value.as_str()
            } else {
                value.strip_suffix(ell).unwrap_or(&value)
            };
            filter_spans(&item.value, shown, query, item_style, &mut spans);
            if shown.len() < value.len() {
                spans.push((ell, item_style));
            }
            let tail;
            if show_meta {
                let gap = budget.saturating_sub(text::width(&value) + meta_width);
                tail = format!("{}{}", " ".repeat(gap), item.meta);
                spans.push((&tail, muted_style));
            }
            label_styled(&mut row.base, app, inner, margin, &spans, Some(surface));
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
        OverlayKind::Reviews | OverlayKind::Preview | OverlayKind::Help | OverlayKind::Update => {
            popup_geometry(width.saturating_sub(4), height, false).is_some()
        }
    }
}

fn help_rows(app: &App, compact: bool) -> Vec<PopupItem> {
    let shortcuts = HELP.iter().copied().filter(|&(keys, _)| {
        !compact || matches!(
            keys,
            "/ / ?" | "n / N" | "Tab / za" | "t / T  r" | "w W b B e E ge"
                | "gc / Y" | "F1 / Esc / q"
        )
    });
    let key_width = shortcuts.clone().map(|(keys, _)| text::width(keys)).max().unwrap_or(0) + 2;
    let stack = app.width.saturating_sub(9) < key_width + 24;
    let mut rows = Vec::new();
    for (keys, action) in shortcuts {
        let formatted;
        let keys: &str = match keys {
            "j / k" => {
                formatted = format!("j / k  {} / {}", app.icons.typo.arrow_down, app.icons.typo.arrow_up);
                &formatted
            }
            "zM / zR  zm / zr  1-6" => {
                formatted = format!("zM / zR  zm / zr  1{}6", app.icons.typo.en_dash);
                &formatted
            }
            _ => keys,
        };
        if keys.is_empty() {
            rows.push(PopupItem::new(action, Role::Heading(2)));
        } else if stack {
            rows.push(PopupItem::new(keys, Role::Link));
            rows.push(PopupItem::new(format!("  {action}"), Role::Text));
        } else {
            let gap = " ".repeat(key_width.saturating_sub(text::width(keys)));
            rows.push(PopupItem::new(format!("{keys}{gap}{action}"), Role::Text));
        }
    }
    rows
}

pub(super) fn help_max_offset(app: &App) -> usize {
    let capacity = popup_geometry(app.width.saturating_sub(4), app.height, false)
        .map_or(0, |(_, _, count)| count);
    help_rows(app, false).len().saturating_sub(capacity)
}

fn help(app: &App, rows: &mut [Row], offset: usize, compact: bool) {
    let items = help_rows(app, compact);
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
        offset,
    );
}

fn update_rows(app: &App, state: &super::UpdateOverlay) -> Vec<PopupItem> {
    use crate::{locale::Lang, update};

    let lang = app.update.lang;
    let width = app.width.saturating_sub(4).min(78);
    let budget = width.saturating_sub(5).max(12);
    let dot = app.icons.typo.mid_dot.as_ref();
    let arrow = app.icons.links.fallback.as_ref();
    let bullet = if app.icons.style == crate::config::Icons::Ascii {
        "-"
    } else {
        "•"
    };
    let check_mark = if app.icons.style == crate::config::Icons::Ascii {
        "OK"
    } else {
        "✓"
    };
    let mut rows = Vec::new();

    if let Some(latest) = app.update.remote_update_version() {
        let hint = app.update.install.upgrade_hint(lang);
        let label = lang.pick("Upgrade  ", "升级命令  ");
        rows.push(PopupItem::new(format!("{label}{hint}"), Role::Link));
        if app.update.state.dismissed_version.as_deref() == Some(latest) {
            rows.push(PopupItem::new(
                match lang {
                    Lang::En => format!("Notice   Dismissed for v{latest} (press r to recheck)"),
                    Lang::Zh => format!("提醒状态  已忽略 v{latest}（按 r 重新检查）"),
                },
                Role::Muted,
            ));
        }
    }

    if let Some((ok, msg)) = &state.manual_feedback {
        let role = if *ok { Role::Callout(2) } else { Role::Callout(0) };
        let prefix = if *ok { format!("{check_mark} ") } else { String::new() };
        for line in text::wrap_plain(&format!("{prefix}{msg}"), budget, text::WrapMode::Words, None)
        {
            rows.push(PopupItem::new(line, role));
        }
    } else {
        let (manual_line, manual_role) = match &state.manual_status {
            update::ManualStatus::UpToDate(dir) => {
                let short = update::abbreviate_home(dir);
                (
                    match lang {
                        Lang::En => format!("Manual   {check_mark} Installed ({short})"),
                        Lang::Zh => format!("本地手册  {check_mark} 已安装中英文手册（{short}）"),
                    },
                    Role::Callout(2),
                )
            }
            update::ManualStatus::Outdated(dir) => {
                let short = update::abbreviate_home(dir);
                (
                    match lang {
                        Lang::En => format!("Manual   Outdated {dot} press m {arrow} {short}"),
                        Lang::Zh => format!("本地手册  需要更新 {dot} 按 m 一键更新 {arrow} {short}"),
                    },
                    Role::Callout(4),
                )
            }
            update::ManualStatus::NotInstalled(dir) => {
                let short = update::abbreviate_home(dir);
                (
                    match lang {
                        Lang::En => format!("Manual   Not installed {dot} press m {arrow} {short}"),
                        Lang::Zh => format!("本地手册  未安装 {dot} 按 m 一键安装 {arrow} {short}"),
                    },
                    Role::Callout(4),
                )
            }
            update::ManualStatus::Unavailable => (
                match lang {
                    Lang::En => "Manual   Run zmd --install-man <DIR>".into(),
                    Lang::Zh => "本地手册  运行 zmd --install-man <目录> 安装".into(),
                },
                Role::Muted,
            ),
        };
        for line in text::wrap_plain(&manual_line, budget, text::WrapMode::Words, None) {
            rows.push(PopupItem::new(line, manual_role));
        }
    }

    if let Some(err) = &app.update.last_error {
        let msg = match lang {
            Lang::En => format!("Check failed: {err}"),
            Lang::Zh => format!("检查更新失败: {err}"),
        };
        for line in text::wrap_plain(&msg, budget, text::WrapMode::Words, None) {
            rows.push(PopupItem::new(line, Role::Callout(0)));
        }
    }

    let entries = app.update.changelog_entries();
    let bullet_budget = budget.saturating_sub(4).max(8);
    for entry in entries {
        rows.push(PopupItem::new("", Role::Muted));
        let tag = if update::is_newer(&entry.version, update::CURRENT_VERSION) {
            lang.pick(" (new)", "（新版本）")
        } else if entry.version == update::CURRENT_VERSION {
            lang.pick(" (installed)", "（当前版本）")
        } else {
            ""
        };
        let mut heading = PopupItem::new(format!("v{}{tag}", entry.version), Role::Heading(2));
        if let Some(date) = entry.date {
            heading.meta = date;
        }
        rows.push(heading);
        for item in entry.bullets {
            let wrapped = text::wrap_plain(&item, bullet_budget, text::WrapMode::Words, None);
            for (i, seg) in wrapped.into_iter().enumerate() {
                let prefix = if i == 0 {
                    format!("  {bullet} ")
                } else {
                    "    ".into()
                };
                rows.push(PopupItem::new(format!("{prefix}{seg}"), Role::Text));
            }
        }
    }
    rows
}

pub(super) fn update_max_offset(app: &App, state: &super::UpdateOverlay) -> usize {
    let capacity = popup_geometry(app.width.saturating_sub(4), app.height, false)
        .map_or(0, |(_, _, count)| count);
    update_rows(app, state).len().saturating_sub(capacity)
}

fn update_popup(app: &App, rows: &mut [Row], state: &super::UpdateOverlay) {
    use crate::{locale::Lang, update};

    let lang = app.update.lang;
    let dot = app.icons.typo.mid_dot.as_ref();
    let arrow = app.icons.links.fallback.as_ref();
    let items = update_rows(app, state);
    let remote = app.update.remote_update_version();
    let raw_title = if let Some(latest) = remote {
        match lang {
            Lang::En => format!("Update available {dot} v{} {arrow} v{latest}", update::CURRENT_VERSION),
            Lang::Zh => format!("发现新版本 {dot} v{} {arrow} v{latest}", update::CURRENT_VERSION),
        }
    } else if state.whats_new {
        match lang {
            Lang::En => format!("What's new in v{}", update::CURRENT_VERSION),
            Lang::Zh => format!("欢迎更新至 v{}", update::CURRENT_VERSION),
        }
    } else {
        match lang {
            Lang::En => format!("Changelog {dot} v{}", update::CURRENT_VERSION),
            Lang::Zh => format!("更新日志 {dot} v{}", update::CURRENT_VERSION),
        }
    };
    let title = app.icons.format_title(ChromeKind::Update, &raw_title);
    let detail = if app.update.checking {
        lang.pick("checking...", "正在检查...").to_string()
    } else {
        app.update.install.label(lang).to_string()
    };
    let popup_w = app.width.saturating_sub(4).min(78);
    let compact_footer = popup_w < 58;
    let keys = if remote.is_some() {
        match (lang, compact_footer) {
            (Lang::En, false) => format!(
                "j/k Scroll {dot} y Copy {dot} m Install man {dot} r Check {dot} d Dismiss {dot} Esc Close"
            ),
            (Lang::En, true) => {
                format!("j/k {dot} y Copy {dot} m Man {dot} d Dismiss {dot} Esc Close")
            }
            (Lang::Zh, false) => format!(
                "j/k 滚动 {dot} y 复制命令 {dot} m 装手册 {dot} r 检查 {dot} d 忽略 {dot} Esc 关闭"
            ),
            (Lang::Zh, true) => {
                format!("j/k {dot} y 复制 {dot} m 手册 {dot} d 忽略 {dot} Esc 关闭")
            }
        }
    } else {
        match (lang, compact_footer) {
            (Lang::En, false) => {
                format!("j/k Scroll {dot} m Install man {dot} r Check {dot} Esc Close")
            }
            (Lang::En, true) => format!("j/k Scroll {dot} m Man {dot} r Check {dot} Esc Close"),
            (Lang::Zh, false) => {
                format!("j/k 滚动 {dot} m 安装手册 {dot} r 检查更新 {dot} Esc 关闭")
            }
            (Lang::Zh, true) => format!("j/k 滚动 {dot} m 手册 {dot} r 检查 {dot} Esc 关闭"),
        }
    };
    popup(
        app,
        rows,
        Popup {
            title: &title,
            detail,
            filter: None,
            keys: &keys,
            bottom: false,
            width: 78,
        },
        &items,
        state.offset,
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
    mut items: Vec<PopupItem>,
) -> (usize, usize) {
    let count = items.len();
    let title = picker_title(app, prompt.kind);
    let title = if prompt.toc_level == 0 {
        title
    } else {
        format!("H{}  {title}", prompt.toc_level)
    };
    if items.is_empty() {
        let empty = if prompt.scan_note.is_some() {
            "No matches in scanned files"
        } else {
            "No matches"
        };
        items.push(PopupItem::new(empty, Role::Muted));
    }
    let mut detail = format!("{count} {}", if count == 1 { "match" } else { "matches" });
    if let Some(note) = &prompt.scan_note {
        detail.push(' ');
        detail.push_str(app.icons.typo.mid_dot.as_ref());
        detail.push(' ');
        detail.push_str(note);
    }
    let height = popup_geometry(app.width.saturating_sub(4), app.height, true)
        .map_or(1, |(_, _, capacity)| capacity);
    let offset = prompt
        .choice
        .saturating_sub(height / 2)
        .min(items.len().saturating_sub(height));
    let keys = if prompt.kind == PromptKind::Toc {
        "Left/Right Level  Enter Open  Esc Close".to_owned()
    } else {
        format!(
            "{}/{} Move  Enter Open  Esc Close",
            app.icons.typo.arrow_up, app.icons.typo.arrow_down
        )
    };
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
    body_rows: &[String],
) -> usize {
    if y >= max_y || width < 8 {
        return 0;
    }
    let surface = Surface::Popup;
    let rail = app.icons.rails.review.as_ref();
    let ell = app.icons.typo.ellipsis.as_ref();
    let inner_w = width.saturating_sub(4).max(1);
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

    // The editor owns its full height. Fit passive cards into the remaining
    // intervals, so an earlier long comment cannot obscure a live draft.
    let mut edit_cursor = None;
    let mut editing_id = None;
    let mut reserved = end..end;
    if let Some(Overlay::Comment(modal)) = &app.overlay {
        editing_id = modal.editing_id.as_deref();
        let anchor = app.anchor_visual_row(&modal.anchor).unwrap_or(app.cursor.row);
        let desired = start + anchor.saturating_sub(app.top);
        let body = app.comment_editor_visible_rows(modal, rail_w.saturating_sub(4).max(1));
        let need = (body + 2 + usize::from(!app.comment_hint_dismissed)).min(end - start);
        let y = desired.min(end - need);
        let (used, cur) = paint_editing_review_card(app, rows, rail_x, y, rail_w, end, modal);
        reserved = y..(y + used + 1).min(end);
        edit_cursor = Some(cur);
    }
    if app.reviews_expanded {
        let mut cards = app.reviews.iter().filter_map(|comment| {
            if comment.status == crate::review::CommentStatus::Resolved
                || editing_id == Some(comment.id.as_str()) {
                return None;
            }
            let anchor = app.anchor_visual_row(&comment.anchor)?;
            (app.top..visible_end).contains(&anchor).then(|| (start + (anchor - app.top), comment))
        }).collect::<Vec<_>>();
        cards.sort_by_key(|(y, _)| *y);
        let mut next = start;
        for (desired, comment) in cards {
            let mut y = desired.max(next);
            let mut limit = end;
            if !reserved.is_empty() {
                if y + 2 < reserved.start {
                    limit = reserved.start - 1;
                } else {
                    y = y.max(reserved.end);
                }
            }
            if y >= end { break; }
            let body = super::review::readonly_card_rows(
                comment, rail_w.saturating_sub(4).max(1), &app.icons.typo.ellipsis,
            );
            let used = paint_readonly_review_card(app, rows, rail_x, y, rail_w, limit, comment, &body);
            next = y + used + 1;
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
    let mut items: Vec<_> = indices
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
            PopupItem {
                selected: i == picker.choice,
                ..PopupItem::new(format!("{status_mark} {loc}{kind_part} {dot} {preview}"), role)
            }
        })
        .collect();
    if items.is_empty() {
        items.push(PopupItem::new("No comments", Role::Muted));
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

fn overlays(
    app: &App,
    rows: &mut [Row],
    cursor: (usize, usize),
    display: &DisplayList,
) -> (usize, usize) {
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
                    .toc_items(prompt)
                    .into_iter()
                    .enumerate()
                    .map(|(i, id)| {
                        let section = &app.doc.sections[id];
                        let fold = &app.doc.folds[section.fold];
                        let indent = "  ".repeat(usize::from(section.level.saturating_sub(1)));
                        PopupItem {
                            value: format!("{indent}{}", fold.title),
                            role: Role::Heading(section.level),
                            selected: i == prompt.choice,
                            meta: format!("H{}  L{}", section.level, fold.lines.start()),
                        }
                    })
                    .collect();
                picker(app, rows, prompt, items)
            }
            _ => {
                let items = prompt
                    .filtered()
                    .into_iter()
                    .enumerate()
                    .map(|(i, entry)| {
                        use super::links::Pick;
                        let meta = match &entry.target {
                            Pick::Link { source, .. } => format!("L{source}"),
                            Pick::Backlink(link) => format!("L{}", link.line_number),
                            Pick::Path(path, _) if navigation::markdown_path(path) => "Markdown".into(),
                            Pick::Path(_, _) => "File".into(),
                        };
                        PopupItem {
                            value: entry.label.clone(),
                            role: Role::Text,
                            selected: i == prompt.choice,
                            meta,
                        }
                    })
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
                if let Some(y) = display.screen_y(row)
                    && let Some(output) = rows.get_mut(y)
                {
                    let line = &app.lines[row];
                    let pan = line
                        .block
                        .and_then(|id| app.viewport_state.pan.get(&id).copied())
                        .unwrap_or(0);
                    let x = ContentOrigin::new(line, app.sidebar_width(), pan)
                        .screen(DocCol(col))
                        .0
                        .min(app.width.saturating_sub(2));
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
                .map(|value| PopupItem::new(value, Role::Text))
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
        Some(Overlay::Update(state)) => {
            update_popup(app, rows, state);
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
    if app.draft_hidden() {
        label(&mut rows[0].base, app, (0, 0), app.width, "Resize to edit draft", Role::Muted, None);
        return (rows, (0, 0));
    }
    let raw = matches!(app.view, View::Raw(_));
    let viewport = app.frame_viewport();
    let display = viewport.project(app.top);
    let start = viewport.pane.body.start;
    let end = viewport.pane.body.end;
    let pane = viewport.pane.width;
    let horizontal = viewport.pane.left;
    let mut cursor = (0, start);
    if !raw && app.height > 1 {
        header(app, &mut rows[0]);
    }
    let mut edit_cursor = None;
    let trace = super::trace::Focus::new(app);
    for visible in &display.rows {
        let index = visible.row.0;
        let y = visible.y.0;
        let x = line(
            app,
            &app.lines[index],
            BodyRow {
                review: viewport.marker(visible.row),
                highlights: viewport.highlights(&app.lines[index]),
                index,
                y,
                bottom: display.bottom(),
                pane,
                horizontal,
            },
            &mut rows[y],
            &trace,
        );
        if app.cursor.row == index {
            cursor = (x, y);
        }
        for (at, frame, card) in viewport.cards_after(visible) {
            let x = horizontal + frame.x;
            match card {
                InlineAttachment::Editor { modal, .. } => {
                    let (_, cur) = paint_editing_review_card(
                        app, &mut rows, x, at.0, frame.width, end, modal,
                    );
                    edit_cursor = Some(cur);
                }
                InlineAttachment::Review { comment, .. } => {
                    paint_readonly_review_card(
                        app, &mut rows, x, at.0, frame.width, end, comment, card.body(frame.width),
                    );
                }
            }
        }
    }
    if !raw && app.review_rail_rect().is_some() {
        edit_cursor = paint_wide_review_rail(app, &mut rows, start, end);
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
    }
    if let Some(y) = viewport.pane.footer {
        footer(app, &mut rows[y], y);
    }
    super::trace::paint(app, &mut rows, display.bottom(), cursor.1, &trace);
    let cursor = overlays(app, &mut rows, cursor, &display);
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
    fn picker_marks_whole_graphemes_and_keeps_metadata_out_of_matches() {
        let mut spans = Vec::new();
        filter_spans("İbＣe\u{301}xyz", "İbＣe\u{301}x", "i c e z", Style::default(), &mut spans);
        let hits: String = spans.iter().filter(|(_, style)| style.underline)
            .map(|(text, _)| *text).collect();
        assert_eq!(hits, "İＣe\u{301}");

        let mut app = reader("# Main\n\n## Runtime source\n".into(), Default::default(), (65, 15));
        for key in ["t", "r", "s"] {
            app.key(key);
        }
        let screen = |app: &App| frame(app).0.into_iter().map(|row| row.base).collect::<String>();
        assert!(screen(&app).contains("H2  L3"));
        app.resize(24, 12);
        assert!(!screen(&app).contains("H2  L3"));
        app.key("x");
        assert!(screen(&app).contains("No matches"));
    }

    #[test]
    fn help_reaches_last_action_at_both_widths_without_scrolling_past_it() {
        let quick = reader("# Title".into(), Default::default(), (55, 19));
        assert!(help_rows(&quick, true).iter().all(|row| text::width(&row.value) <= 46));
        for width in [40, 80] {
            let mut app = reader("# Title".into(), Default::default(), (width, 14));
            let rows = help_rows(&app, false);
            let groups: Vec<_> = rows.iter().filter(|item| item.role == Role::Heading(2))
                .map(|item| item.value.as_str()).collect();
            assert_eq!(groups, ["Navigation", "Folding", "Search & Links", "Copy & View"]);
            app.key("F1");
            for _ in 0..rows.len() {
                app.key("j");
            }
            assert!(matches!(app.overlay, Some(Overlay::Help(i)) if i == rows.len() - 10));
            assert!(frame(&app).0.iter().any(|row| row.base.contains("Keys, close, quit")));
        }
    }

    #[test]
    fn code_overflow_is_paint_only_and_disappears_at_the_end() {
        let mut app = reader(format!("~~~\n{}\n~~~\n", "abcd".repeat(32)), Default::default(), (42, 12));
        let row = app.lines.iter().position(|line| line.content_width() >= 128).unwrap();
        app.cursor.row = row;
        let mark = app.icons.code_overflow.to_string();
        let shown = |app: &App| frame(app).0.iter().any(|r| r.base.contains(mark.as_str()));
        assert!(shown(&app));
        assert!(!app.lines[row].plain(0, 160).contains(mark.as_str()));
        app.key("$");
        assert!(!shown(&app));
        app.key("0");
        assert!(shown(&app));
        app.key("W");
        assert!(!shown(&app));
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

    #[test]
    fn update_popup_and_badge_support_en_zh_ascii_and_actions() {
        use crate::{locale::Lang, update};

        let mut app = reader("# Demo\n\nBody text.\n".into(), Default::default(), (96, 22));
        app.update.suppressed = false;
        app.update.lang = Lang::En;
        app.update.install = update::InstallMethod::CargoRegistry;
        app.update.state.remote_latest = Some("9.9.9".into());

        // Bottom bar displays update notice on wide panes and omits gracefully on narrow panes.
        let (wide_rows, _) = frame(&app);
        let footer = &wide_rows.last().unwrap().base;
        assert!(footer.contains("v9.9.9") && footer.contains("gU"));
        app.resize(40, 18);
        let (narrow_rows, _) = frame(&app);
        assert!(!narrow_rows.last().unwrap().base.contains("v9.9.9"));

        // Open gU popup, verify upgrade command, copy action, scrolling, and Chinese locale.
        app.resize(96, 22);
        app.key("g");
        app.key("U");
        let (en_rows, _) = frame(&app);
        let en_text: String = en_rows.iter().map(|r| r.base.as_str()).collect();
        assert!(en_text.contains("Update available"));
        assert!(en_text.contains("cargo install zmd --locked"));
        assert!(en_text.contains("Manual"));
        let copy = app.key("y");
        assert_eq!(copy, crate::app::Action::Copy("cargo install zmd --locked".into()));
        app.key("j");
        app.key("k");

        app.update.lang = Lang::Zh;
        let (zh_rows, _) = frame(&app);
        let zh_text: String = zh_rows.iter().map(|r| r.base.as_str()).collect();
        assert!(zh_text.contains("发现新版本"));
        assert!(zh_text.contains("升级命令"));
        assert!(zh_text.contains("本地手册"));

        // Dismiss clears badge and closes popup.
        app.key("d");
        assert!(app.overlay.is_none());
        assert!(!app.update.has_visible_badge());

        // ASCII icon mode keeps the update popup strictly 7-bit ASCII (English locale).
        let mut ascii_cfg = crate::config::Config::default();
        ascii_cfg.icons = crate::config::Icons::Ascii;
        let mut ascii = App::new(
            "# Demo\n".into(),
            None,
            None,
            ascii_cfg,
            Default::default(),
            (80, 20),
            crate::navigation::Positions::new(None),
        );
        ascii.update.lang = Lang::En;
        ascii.key("g");
        ascii.key("U");
        let (ascii_rows, _) = frame(&ascii);
        for (i, row) in ascii_rows.iter().enumerate() {
            assert!(
                row.base.is_ascii(),
                "ASCII update popup row {i} had non-ASCII: {:?}",
                row.base.chars().filter(|c| !c.is_ascii()).collect::<Vec<_>>()
            );
        }
    }
}
