use std::borrow::Cow;
use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::{
    text::{self, Span},
    theme::Role,
};

use super::{
    canvas::{Canvas, SEP_SOLID, Shape},
    clean_label,
    glyphs::DiagramGlyphs,
    prepend_title, valid_id, wrap_row, wrap_str,
};

type Rows = Vec<Vec<Span>>;
type Chart = Result<Rows, String>;

pub(super) fn render(
    name: &str,
    header: &str,
    raw_lines: &[&str],
    config: &HashMap<String, String>,
    limit: usize,
    glyphs: &DiagramGlyphs,
) -> Option<Result<Vec<Vec<Span>>, String>> {
    let args = header
        .split_once(char::is_whitespace)
        .map_or("", |(_, args)| args.trim());
    let limit = limit.min(144);
    let rows = match name.to_ascii_lowercase().as_str() {
        "pie" => pie(args, raw_lines, config, limit, glyphs)
            .ok_or_else(|| "unsupported pie syntax".into()),
        "gantt" => gantt(raw_lines, config, limit, glyphs),
        "timeline" => timeline(args, raw_lines, limit, glyphs)
            .ok_or_else(|| "unsupported timeline syntax".into()),
        "journey" => journey(raw_lines, limit, glyphs)
            .ok_or_else(|| "unsupported journey syntax".into()),
        "quadrantchart" => quadrant(raw_lines, limit, glyphs)
            .ok_or_else(|| "unsupported quadrantChart syntax".into()),
        "xychart" | "xychart-beta" => xy_chart(args, raw_lines, limit, glyphs)
            .ok_or_else(|| "unsupported xychart syntax".into()),
        "sankey" | "sankey-beta" => sankey(raw_lines, limit, glyphs)
            .ok_or_else(|| "unsupported sankey syntax".into()),
        "radar" | "radar-beta" => radar(raw_lines, config, limit, glyphs)
            .ok_or_else(|| "unsupported radar syntax".into()),
        _ => return None,
    };
    Some(rows)
}

struct Output {
    rows: Rows,
    limit: usize,
}

#[derive(Clone, Copy)]
struct BarLayout {
    width: usize,
    label_width: usize,
    stats_width: usize,
    stack: bool,
}

impl Output {
    fn new(limit: usize) -> Self {
        Self {
            rows: Vec::new(),
            limit,
        }
    }

    fn line(&mut self, label: &str, role: Role) {
        self.rows.extend(
            wrap_row(label, role, self.limit)
                .into_iter()
                .map(|mut row| {
                    if let Some(span) = row.last_mut() {
                        span.text.truncate(span.text.trim_end().len());
                    }
                    row.retain(|span| !span.text.is_empty());
                    row
                }),
        );
    }

    fn indented(&mut self, prefix: &str, continuation: &str, label: &str, role: Role) {
        let available = self
            .limit
            .saturating_sub(text::width(prefix).max(text::width(continuation)));
        for (index, line) in wrap_str(label, Some(available)).into_iter().enumerate() {
            let indent = if index == 0 { prefix } else { continuation };
            self.line(&format!("{indent}{line}"), role);
        }
    }

    fn section(&mut self, title: &str) {
        if !title.is_empty() {
            self.space();
            self.line(title, Role::Heading(2));
        }
    }

    fn packed<'a>(&mut self, prefix: &str, items: impl IntoIterator<Item = &'a str>, role: Role) {
        let mut line = String::new();
        let width = self.limit.saturating_sub(text::width(prefix));
        for item in items {
            if !line.is_empty() && text::width(&line) + 2 + text::width(item) > width {
                self.indented(prefix, prefix, &line, role);
                line.clear();
            }
            if !line.is_empty() {
                line.push_str("  ");
            }
            line.push_str(item);
        }
        if !line.is_empty() {
            self.indented(prefix, prefix, &line, role);
        }
    }

    fn space(&mut self) {
        if self.rows.last().is_some_and(|row| !row.is_empty()) {
            self.rows.push(Vec::new());
        }
    }

    fn finish(mut self, title: &str) -> Rows {
        while self.rows.last().is_some_and(Vec::is_empty) {
            self.rows.pop();
        }
        let mut rows = prepend_title(self.rows, Some(title), self.limit);
        for row in &mut rows {
            while let Some(span) = row.last_mut() {
                span.text.truncate(span.text.trim_end().len());
                if !span.text.is_empty() {
                    break;
                }
                row.pop();
            }
        }
        rows
    }

    fn measured_bar(&mut self, label: &str, value: &str, bar: &str, layout: BarLayout, role: Role) {
        let stats_width = layout.stats_width.max(text::width(value));
        let label_width = text::width(label);
        let label_room = self.limit.saturating_sub(layout.width + stats_width + 4);
        let multiline_value = value.contains('\n');
        if layout.stack
            || label.contains('\n')
            || multiline_value
            || layout.width + stats_width + label_width + 4 > self.limit
        {
            let label_rows = wrap_str(label, Some(self.limit));
            let mut label_rows = label_rows.iter().peekable();
            while let Some(line) = label_rows.next() {
                let line = line.trim_end();
                let width = text::width(line);
                if label_rows.peek().is_none()
                    && !multiline_value
                    && width + stats_width + 2 <= self.limit
                {
                    let gap = self.limit - width - text::width(value);
                    self.rows.push(vec![
                        Span::styled(line, Role::Text),
                        Span::styled(format!("{}{value}", " ".repeat(gap)), Role::Muted),
                    ]);
                } else {
                    self.line(line, Role::Text);
                    if label_rows.peek().is_none() {
                        self.line(value, Role::Muted);
                    }
                }
            }
            self.line(bar, role);
        } else {
            let padding = layout
                .label_width
                .min(label_room)
                .saturating_sub(label_width);
            self.rows.push(vec![
                Span::styled(label, Role::Text),
                Span::styled(format!("{}{bar}", " ".repeat(padding + 2)), role),
                Span::styled(
                    format!(
                        "{}{value}",
                        " ".repeat(
                            2 + layout.width - text::width(bar) + stats_width - text::width(value)
                        )
                    ),
                    Role::Muted,
                ),
            ]);
        }
    }
}

fn label(raw: &str) -> String {
    text::safe(&clean_label(raw)).replace('\t', " ")
}

fn inline_label(raw: &str) -> String {
    label(raw).replace('\n', " ")
}

fn directive<'a>(line: &'a str, keyword: &str) -> Option<&'a str> {
    let rest = line.strip_prefix(keyword)?;
    if rest.is_empty() || rest.starts_with(char::is_whitespace) {
        Some(rest.trim())
    } else {
        None
    }
}

fn chart_lines<'a>(raw_lines: &'a [&'a str]) -> impl Iterator<Item = &'a str> {
    raw_lines
        .iter()
        .flat_map(|line| split_outside(line, ";"))
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("%%"))
}

// Structural separators inside quotes or lists belong to the label/value.
fn split_outside<'a>(line: &'a str, separator: &str) -> Vec<&'a str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut quoted = false;
    let mut escaped = false;
    let mut depth = 0usize;
    for (at, ch) in line.char_indices() {
        if quoted {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                quoted = false;
            }
        } else if at >= start {
            if depth == 0 && line[at..].starts_with(separator)
                // The semicolon in a Mermaid entity terminates the entity.
                && !(separator == ";" && line[start..at]
                    .rsplit_once(['#', '&'])
                    .is_some_and(|(_, token)| {
                        !token.is_empty() && token.len() <= 12
                            && token.chars().all(|c| c.is_ascii_alphanumeric())
                    }))
            {
                parts.push(&line[start..at]);
                start = at + separator.len();
            } else {
                match ch {
                    '"' => quoted = true,
                    '[' | '{' | '(' => depth += 1,
                    ']' | '}' | ')' => depth = depth.saturating_sub(1),
                    _ => (),
                }
            }
        }
    }
    parts.push(&line[start..]);
    parts
}

fn quoted_prefix(raw: &str) -> Option<(&str, &str)> {
    let inside = raw.strip_prefix('"')?;
    let mut escaped = false;
    for (at, ch) in inside.char_indices() {
        if escaped {
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == '"' {
            return Some((&raw[..at + 2], inside[at + 1..].trim_start()));
        }
    }
    None
}

fn group(raw: &str, open: char, close: char) -> Option<(&str, &str, &str)> {
    let mut rest = raw;
    let start = loop {
        let at = rest.find(['"', open])?;
        if rest[at..].starts_with(open) {
            break raw.len() - rest.len() + at;
        }
        let (quoted, _) = quoted_prefix(&rest[at..])?;
        rest = &rest[at + quoted.len()..];
    };
    rest = &raw[start + open.len_utf8()..];
    loop {
        let at = rest.find(['"', close])?;
        if rest[at..].starts_with(close) {
            let end = raw.len() - rest.len() + at;
            return Some((
                &raw[..start],
                &raw[start + open.len_utf8()..end],
                &rest[at + close.len_utf8()..],
            ));
        }
        let (quoted, _) = quoted_prefix(&rest[at..])?;
        rest = &rest[at + quoted.len()..];
    }
}

fn split_field<'a>(raw: &'a str, separator: &str) -> Option<(&'a str, &'a str)> {
    let first = *split_outside(raw, separator).first()?;
    let rest = raw.get(first.len() + separator.len()..)?;
    Some((first.trim(), rest.trim()))
}

#[derive(Clone, Copy)]
struct Number<'a> {
    value: f64,
    raw: &'a str,
}

impl<'a> Number<'a> {
    fn parse(raw: &'a str) -> Option<Self> {
        let raw = raw.trim();
        let value = raw.parse::<f64>().ok()?;
        value.is_finite().then_some(Self { value, raw })
    }

    fn positive(raw: &'a str) -> Option<Self> {
        Self::parse(raw).filter(|number| number.value > 0.0)
    }
}

fn short_number(value: f64) -> String {
    let scientific = format!("{value:.11e}");
    let Some((mantissa, exponent)) = scientific.split_once('e') else {
        return scientific;
    };
    let power = exponent.parse::<i32>().unwrap_or(0);
    if value == 0.0 {
        "0".into()
    } else if (-4..=9).contains(&power) {
        format!("{value:.prec$}", prec = (11 - power) as usize)
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned()
    } else {
        format!(
            "{}e{power}",
            mantissa.trim_end_matches('0').trim_end_matches('.')
        )
    }
}

fn scaled_total(scale: f64, sum: f64) -> String {
    let value = scale * sum;
    if value.is_finite() {
        return short_number(value);
    }
    // Individual weights can be finite while their sum exceeds f64::MAX.
    let log = scale.log10() + sum.log10();
    let exponent = log.floor();
    format!(
        "{}e{exponent:.0}",
        short_number(10.0_f64.powf(log - exponent))
    )
}

fn fraction(value: f64, min: f64, max: f64) -> f64 {
    if max == min {
        return 0.0;
    }
    if (max - min).is_finite() {
        ((value.clamp(min, max) - min) / (max - min)).clamp(0.0, 1.0)
    } else {
        fraction(value / 2.0, min / 2.0, max / 2.0)
    }
}

fn interpolate(min: f64, max: f64, position: f64) -> f64 {
    min * (1.0 - position) + max * position
}

fn block_bar_cells<'a>(
    ratio: f64,
    width: usize,
    track: &'a str,
    glyphs: &'a DiagramGlyphs,
) -> Vec<&'a str> {
    let units = (ratio.clamp(0.0, 1.0) * width as f64 * 8.0).round() as usize;
    let units = if ratio > 0.0 && width > 0 {
        units.max(1)
    } else {
        units
    };
    let mut cells = Vec::with_capacity(width);
    let full = (units / 8).min(width);
    cells.extend(std::iter::repeat_n(glyphs.charts.block_full.as_ref(), full));
    if units % 8 != 0 && cells.len() < width {
        cells.push(glyphs.charts.block_bar[units % 8].as_ref());
    }
    while cells.len() < width {
        cells.push(track);
    }
    cells
}

fn block_bar(ratio: f64, width: usize, track: &str, glyphs: &DiagramGlyphs) -> String {
    block_bar_cells(ratio, width, track, glyphs).concat()
}

fn pie(
    args: &str,
    raw_lines: &[&str],
    config: &HashMap<String, String>,
    limit: usize,
    glyphs: &DiagramGlyphs,
) -> Option<Rows> {
    let mut show_data = false;
    let mut title = String::new();
    let mut rest = args.trim();
    if let Some(after) = rest.strip_prefix("showData")
        && (after.is_empty() || after.starts_with(char::is_whitespace))
    {
        show_data = true;
        rest = after.trim_start();
    }
    if let Some(after) = directive(rest, "title") {
        title = label(after);
        rest = "";
    }
    if !rest.is_empty() {
        return None;
    }
    let mut slices = Vec::new();
    for line in chart_lines(raw_lines) {
        if let Some(rest) = directive(line, "title") {
            title = label(rest);
        } else if line == "showData" {
            show_data = true;
        } else {
            let (name, rest) = quoted_prefix(line)?;
            let value = Number::positive(rest.strip_prefix(':')?)?;
            slices.push((label(name), value));
        }
    }
    let scale = slices.iter().map(|(_, n)| n.value).reduce(f64::max)?;
    let total: f64 = slices.iter().map(|(_, n)| n.value / scale).sum();
    let stats: Vec<_> = slices
        .iter()
        .map(|(_, n)| {
            let percent = (n.value / scale) / total * 100.0;
            if show_data {
                format!("{}  {percent:.1}%", n.raw)
            } else {
                format!("{percent:.1}%")
            }
        })
        .collect();
    let stats_width = stats
        .iter()
        .map(|value| text::width(value))
        .max()
        .unwrap_or(0);
    let label_width = slices
        .iter()
        .map(|(name, _)| text::width(name))
        .max()
        .unwrap_or(0);
    let stacked_legend = config
        .get("pie.legendPosition")
        .or_else(|| config.get("legendPosition"))
        .is_some_and(|position| matches!(position.as_str(), "top" | "bottom"));
    let stack = limit <= 44
        || stacked_legend
        || slices.iter().any(|(name, _)| name.contains('\n'))
        || label_width + stats_width + 16 > limit;
    let bar_width = if stack {
        limit.min(66)
    } else {
        (limit - label_width - stats_width - 4).min(66)
    };
    let layout = BarLayout {
        width: bar_width,
        label_width,
        stats_width,
        stack,
    };
    let highlight = config
        .get("pie.highlightSlice")
        .or_else(|| config.get("highlightSlice"));
    let has_hole = config
        .get("pie.donutHole")
        .or_else(|| config.get("donutHole"))
        .and_then(|value| value.parse::<f64>().ok())
        .is_some_and(|value| value > 0.0);
    let track = if has_hole {
        glyphs.charts.track_dot.as_ref()
    } else {
        glyphs.charts.track_shade.as_ref()
    };
    let mut out = Output::new(limit);
    for (index, ((name, value), stats)) in slices.iter().zip(&stats).enumerate() {
        let role = if highlight.is_some_and(|key| key == name || key.parse() == Ok(index)) {
            Role::Callout(0)
        } else {
            Role::Node
        };
        let share = (value.value / scale) / total;
        let bar = block_bar(share.max(f64::MIN_POSITIVE), bar_width, track, glyphs);
        out.measured_bar(name, stats, &bar, layout, role);
    }
    out.space();
    out.line(
        &format!("Total  {}", scaled_total(scale, total)),
        Role::Muted,
    );
    Some(out.finish(&title))
}

#[derive(Default)]
struct Section<T> {
    title: String,
    entries: Vec<T>,
}

struct Period {
    title: String,
    events: Vec<String>,
}

fn timeline(args: &str, raw_lines: &[&str], limit: usize, glyphs: &DiagramGlyphs) -> Option<Rows> {
    if !matches!(args, "" | "LR" | "TD") {
        return None;
    }
    let mut title = String::new();
    let mut sections = vec![Section::<Period> {
        title: String::new(),
        entries: Vec::new(),
    }];
    for line in chart_lines(raw_lines) {
        if let Some(rest) = directive(line, "title") {
            title = label(rest);
        } else if let Some(rest) = directive(line, "section") {
            sections.push(Section {
                title: label(rest),
                entries: Vec::new(),
            });
        } else {
            let section = sections.last_mut()?;
            let parts = split_outside(line, ": ");
            if let Some(rest) = line.strip_prefix(':') {
                section.entries.last_mut()?.events.extend(
                    split_outside(rest.trim_start(), ": ")
                        .into_iter()
                        .filter(|part| !part.trim().is_empty())
                        .map(label),
                );
                if rest.trim().is_empty() {
                    return None;
                }
            } else {
                let (period, events) = parts.split_first()?;
                section.entries.push(Period {
                    title: label(period),
                    events: events.iter().map(|event| label(event)).collect(),
                });
            }
        }
    }
    if sections.iter().all(|section| section.entries.is_empty()) {
        return None;
    }
    let bx = &glyphs.box_draw;
    let period_lead = format!("{} ", glyphs.markers.score_filled);
    let period_cont = format!("{} ", bx.v);
    let last_prefix = format!("{}  {}{} ", bx.v, bx.bl, bx.h);
    let mid_prefix = format!("{}  {}{} ", bx.v, bx.tee_left, bx.h);
    let last_cont = format!("{}     ", bx.v);
    let mid_cont = format!("{}  {}  ", bx.v, bx.v);
    let mut out = Output::new(limit);
    for section in sections {
        out.section(&section.title);
        if args != "TD"
            && let Some(rows) = timeline_cards(&section.entries, limit, glyphs)
        {
            out.rows.extend(rows);
            continue;
        }
        for period in section.entries {
            out.indented(&period_lead, &period_cont, &period.title, Role::Node);
            let events_len = period.events.len();
            for (index, event) in period.events.into_iter().enumerate() {
                let last = index + 1 == events_len;
                let prefix = if last { &last_prefix } else { &mid_prefix };
                let continuation = if last { &last_cont } else { &mid_cont };
                out.indented(prefix, continuation, &event, Role::Text);
            }
        }
    }
    Some(out.finish(&title))
}

fn timeline_cards(periods: &[Period], limit: usize, glyphs: &DiagramGlyphs) -> Option<Rows> {
    if periods.is_empty() || limit < 36 {
        return None;
    }
    let count = periods.len();
    let slot = (limit + 1) / count;
    if slot < 13 {
        return None;
    }
    let slot = slot.min(35);
    let inner = slot - 5;
    let bullet = format!("{} ", glyphs.punct.bullet);
    let cards: Vec<_> = periods
        .iter()
        .map(|period| {
            let mut lines = wrap_str(&period.title, Some(inner));
            if !period.events.is_empty() {
                lines.push(SEP_SOLID.to_owned());
            }
            for event in &period.events {
                for (i, line) in wrap_str(event, Some(inner - 2)).into_iter().enumerate() {
                    let prefix = if i == 0 { bullet.as_str() } else { "  " };
                    lines.push(format!("{prefix}{line}").trim_end().to_owned());
                }
            }
            lines
        })
        .collect();
    let height = cards.iter().map(Vec::len).max()?;
    let mut canvas = Canvas::new(count * slot - 1, height + 2, limit).ok()?;
    for (index, mut lines) in cards.into_iter().enumerate() {
        lines.resize(height, String::new());
        canvas.rectangle((index * slot, 0), slot - 1, &lines, Shape::Round, glyphs);
    }
    Some(canvas.finish(glyphs))
}

struct JourneyTask {
    title: String,
    score: usize,
    actors: Vec<String>,
}

fn journey(raw_lines: &[&str], limit: usize, glyphs: &DiagramGlyphs) -> Option<Rows> {
    let mut title = String::new();
    let mut sections = vec![Section::<JourneyTask> {
        title: String::new(),
        entries: Vec::new(),
    }];
    for line in chart_lines(raw_lines) {
        if let Some(rest) = directive(line, "title") {
            title = label(rest);
        } else if let Some(rest) = directive(line, "section") {
            sections.push(Section {
                title: label(rest),
                entries: Vec::new(),
            });
        } else {
            let (name, rest) = split_field(line, ":")?;
            let (score, actors) = split_field(rest, ":").unwrap_or((rest, ""));
            let score = score.parse().ok().filter(|score| (1..=5).contains(score))?;
            sections.last_mut()?.entries.push(JourneyTask {
                title: label(name),
                score,
                actors: split_outside(actors, ",")
                    .into_iter()
                    .map(inline_label)
                    .filter(|actor| !actor.is_empty())
                    .collect(),
            });
        }
    }
    if sections.iter().all(|section| section.entries.is_empty()) {
        return None;
    }
    let mut out = Output::new(limit);
    for section in sections {
        out.section(&section.title);
        let name_width = section
            .entries
            .iter()
            .map(|task| text::width(&task.title))
            .max()
            .unwrap_or(0);
        for task in section.entries {
            let meter = format!(
                "{}{} {}/5",
                glyphs.markers.score_filled.repeat(task.score),
                glyphs.markers.score_empty.repeat(5 - task.score),
                task.score
            );
            let pills: Vec<_> = task
                .actors
                .iter()
                .map(|actor| format!("[{actor}]"))
                .collect();
            let aligned =
                !task.title.contains('\n') && name_width + text::width(&meter) + 2 <= limit;
            let mut row = if aligned {
                vec![
                    Span::styled(task.title.as_str(), Role::Text),
                    Span::styled(
                        format!(
                            "{}{meter}",
                            " ".repeat(2 + name_width - text::width(&task.title))
                        ),
                        Role::Node,
                    ),
                ]
            } else {
                out.line(&task.title, Role::Text);
                vec![Span::styled(meter, Role::Node)]
            };
            let width: usize = row.iter().map(|span| text::width(&span.text)).sum();
            let inline_pills = pills.join(" ");
            if !pills.is_empty() && aligned && width + 2 + text::width(&inline_pills) <= limit {
                row.push(Span::styled(format!("  {inline_pills}"), Role::Muted));
                out.rows.push(row);
            } else {
                out.rows.push(row);
                out.packed("  ", pills.iter().map(String::as_str), Role::Muted);
            }
        }
    }
    Some(out.finish(&title))
}

struct AxisEnds {
    low: String,
    high: Option<String>,
}

impl AxisEnds {
    fn parse(raw: &str) -> Self {
        let (low, high) =
            split_field(raw, "-->").map_or((raw, None), |(low, high)| (low, Some(high)));
        Self {
            low: label(low),
            high: high.map(label),
        }
    }

    fn draw(&self, out: &mut Output, axis: &str, glyphs: &DiagramGlyphs) {
        let ends = self.high.as_ref().map_or_else(
            || self.low.clone(),
            |high| format!("{} {} {high}", self.low, glyphs.arrows.thin_right),
        );
        out.indented(axis, "   ", &ends, Role::Muted);
    }
}

struct QuadrantPoint<'a> {
    name: String,
    class: Option<&'a str>,
    x: Number<'a>,
    y: Number<'a>,
}

fn quadrant(raw_lines: &[&str], limit: usize, glyphs: &DiagramGlyphs) -> Option<Rows> {
    let mut title = String::new();
    let mut x_axis = None;
    let mut y_axis = None;
    let mut quadrants = ["Quadrant 1", "Quadrant 2", "Quadrant 3", "Quadrant 4"].map(str::to_owned);
    let mut classes = HashMap::new();
    let mut points = Vec::new();
    for line in chart_lines(raw_lines) {
        if let Some(rest) = directive(line, "title") {
            title = label(rest);
        } else if let Some(rest) = directive(line, "x-axis") {
            x_axis = Some(AxisEnds::parse(rest));
        } else if let Some(rest) = directive(line, "y-axis") {
            y_axis = Some(AxisEnds::parse(rest));
        } else if let Some((index, rest)) = ["quadrant-1", "quadrant-2", "quadrant-3", "quadrant-4"]
            .iter()
            .enumerate()
            .find_map(|(index, key)| directive(line, key).map(|rest| (index, rest)))
        {
            quadrants[index] = label(rest);
        } else if let Some(rest) = directive(line, "classDef") {
            let name = rest
                .split_whitespace()
                .next()
                .filter(|name| valid_id(name))?;
            let index = classes.len();
            classes.entry(name).or_insert(index);
        } else {
            let (head, coordinates, _) = group(line, '[', ']')?;
            let head = head.trim_end().strip_suffix(':')?.trim_end();
            let (name, class) =
                split_field(head, ":::").map_or((head, None), |(name, class)| (name, Some(class)));
            if name.is_empty() || class.is_some_and(|class| !valid_id(class)) {
                return None;
            }
            let (x, y) = coordinates.split_once(',')?;
            let x = Number::parse(x).filter(|x| (0.0..=1.0).contains(&x.value))?;
            let y = Number::parse(y).filter(|y| (0.0..=1.0).contains(&y.value))?;
            points.push(QuadrantPoint {
                name: label(name),
                class,
                x,
                y,
            });
        }
    }

    let mut out = Output::new(limit);
    if let Some(axis) = &y_axis {
        axis.draw(&mut out, "Y  ", glyphs);
    }
    if limit >= 48 {
        let (rows, overlaps, keyed_quadrants) =
            quadrant_plot(&quadrants, &points, &classes, limit, glyphs)?;
        out.rows.extend(rows);
        if let Some(axis) = &x_axis {
            axis.draw(&mut out, "X  ", glyphs);
        }
        if keyed_quadrants {
            out.space();
            for (index, name) in quadrants.iter().enumerate() {
                out.indented(&format!("Q{}  ", index + 1), "    ", name, Role::Muted);
            }
        }
        if !points.is_empty() {
            out.space();
            let coll = &glyphs.markers.quadrant_collision;
            if overlaps.iter().any(|&overlap| overlap) {
                out.line(&format!("{coll}  Points share a cell"), Role::Muted);
            }
            for (index, point) in points.iter().enumerate() {
                let suffix = if overlaps[index] {
                    format!("  {coll}")
                } else {
                    String::new()
                };
                let prefix = format!("{}  ", quadrant_marker(index, glyphs));
                out.indented(
                    &prefix,
                    "    ",
                    &format!("{}  [{}, {}]{suffix}", point.name, point.x.raw, point.y.raw),
                    Role::Text,
                );
            }
        }
    } else {
        if let Some(axis) = &x_axis {
            axis.draw(&mut out, "X  ", glyphs);
        }
        let bullet = format!("{} ", glyphs.punct.bullet);
        for (index, name) in quadrants.iter().enumerate() {
            out.section(&format!("{}  {name}", index + 1));
            for point in points
                .iter()
                .filter(|point| quadrant_index(point.x.value, point.y.value) == index)
            {
                out.indented(
                    &bullet,
                    "  ",
                    &format!("{}  [{}, {}]", point.name, point.x.raw, point.y.raw),
                    Role::Text,
                );
            }
        }
    }
    Some(out.finish(&title))
}

fn quadrant_index(x: f64, y: f64) -> usize {
    match (x >= 0.5, y >= 0.5) {
        (true, true) => 0,
        (false, true) => 1,
        (false, false) => 2,
        (true, false) => 3,
    }
}

fn quadrant_marker(index: usize, glyphs: &DiagramGlyphs) -> String {
    glyphs
        .markers
        .quadrant_point(index)
        .map_or_else(
            || format!("{}[{}]", glyphs.markers.quadrant_fallback, index + 1),
            Cow::into_owned,
        )
}

fn quadrant_plot(
    names: &[String; 4],
    points: &[QuadrantPoint<'_>],
    classes: &HashMap<&str, usize>,
    limit: usize,
    glyphs: &DiagramGlyphs,
) -> Option<(Rows, Vec<bool>, bool)> {
    let width = limit.min(101) | 1;
    let width = width.min(if limit % 2 == 0 { limit - 1 } else { limit });
    let height = 13;
    let (middle_x, middle_y) = (width / 2, height / 2);
    let mut canvas = Canvas::new(width, height, limit).ok()?;
    canvas.wire(&[
        (0, 0),
        (width - 1, 0),
        (width - 1, height - 1),
        (0, height - 1),
        (0, 0),
    ]);
    canvas.wire(&[(0, middle_y), (width - 1, middle_y)]);
    canvas.wire(&[(middle_x, 0), (middle_x, height - 1)]);

    let mut keyed_quadrants = false;
    for (index, name) in names.iter().enumerate() {
        let x = if matches!(index, 0 | 3) {
            middle_x + 2
        } else {
            2
        };
        let y = if index < 2 { 1 } else { middle_y + 1 };
        if !name.contains('\n') && text::width(name) <= middle_x - 3 {
            canvas.label((x, y), name, Role::Muted);
        } else {
            canvas.label((x, y), &format!("Q{}", index + 1), Role::Muted);
            keyed_quadrants = true;
        }
    }

    let mut occupied = HashMap::new();
    let mut overlaps = vec![false; points.len()];
    // Reserve 1-column right margin inside each half (max x = middle_x - 2 / width - 3)
    // so scatter markers (especially non-Mono Nerd Font circles) never touch vertical borders.
    let half_span = middle_x.saturating_sub(3);
    for (index, point) in points.iter().enumerate() {
        let right = point.x.value >= 0.5;
        let upper = point.y.value >= 0.5;
        let x = if right {
            let local_x = ((point.x.value - 0.5) * 2.0).clamp(0.0, 1.0);
            middle_x + 1 + (local_x * half_span as f64).round() as usize
        } else {
            let local_x = (point.x.value * 2.0).clamp(0.0, 1.0);
            1 + (local_x * half_span as f64).round() as usize
        };
        let local_y = if upper {
            (point.y.value - 0.5) * 2.0
        } else {
            point.y.value * 2.0
        };
        let y = 2
            + ((1.0 - local_y) * (middle_y - 3) as f64).round() as usize
            + if upper { 0 } else { middle_y };
        let position = (x, y);
        if let Some(&first) = occupied.get(&position) {
            overlaps[first] = true;
            overlaps[index] = true;
            canvas.label(position, &glyphs.markers.quadrant_collision, Role::Node);
        } else {
            occupied.insert(position, index);
            let mark = glyphs
                .markers
                .quadrant_point(index)
                .unwrap_or_else(|| Cow::Borrowed(glyphs.markers.quadrant_fallback.as_ref()));
            let role = point
                .class
                .and_then(|class| classes.get(class))
                .map_or(Role::Node, |&key| Role::Callout((key % 6) as u8));
            canvas.label(position, &mark, role);
        }
    }
    Some((canvas.finish(glyphs), overlaps, keyed_quadrants))
}

enum CsvEnd {
    Field,
    Record,
    Input,
}

fn csv_field(input: &str) -> Option<(String, CsvEnd, &str)> {
    let (value, rest) = if let Some(mut rest) = input.strip_prefix('"') {
        let mut value = String::new();
        loop {
            let at = rest.find('"')?;
            value.push_str(&rest[..at]);
            rest = &rest[at + 1..];
            if let Some(tail) = rest.strip_prefix('"') {
                value.push('"');
                rest = tail;
            } else {
                break (value, rest);
            }
        }
    } else {
        let at = input.find([',', '\n']).unwrap_or(input.len());
        let value = &input[..at];
        if value.contains('"') {
            return None;
        }
        (value.to_owned(), &input[at..])
    };
    let (kind, rest) = match rest.as_bytes().first() {
        Some(b',') => (CsvEnd::Field, &rest[1..]),
        Some(b'\n') => (CsvEnd::Record, &rest[1..]),
        None => (CsvEnd::Input, rest),
        _ => return None,
    };
    Some((value, kind, rest))
}

struct Flow {
    target: String,
    value: f64,
    raw: String,
}

fn sankey(raw_lines: &[&str], limit: usize, glyphs: &DiagramGlyphs) -> Option<Rows> {
    // Scan the joined input so a quoted CSV field can contain a line break.
    let input = raw_lines.join("\n").replace("\r\n", "\n");
    let mut rest = input.as_str();
    let mut groups = Vec::<(String, Vec<Flow>)>::new();
    let mut sources = HashMap::new();
    let mut scale = 0.0_f64;
    while !rest.is_empty() {
        let leading_line = rest.split_once('\n').map_or(rest, |(first, _)| first);
        if leading_line.trim().is_empty() {
            rest = rest.get(leading_line.len() + 1..).unwrap_or("");
            continue;
        }
        let (source, CsvEnd::Field, next) = csv_field(rest.trim_start())? else {
            return None;
        };
        let (target, CsvEnd::Field, next) = csv_field(next)? else {
            return None;
        };
        let (value, end, next) = csv_field(next)?;
        if matches!(end, CsvEnd::Field) || source.trim().is_empty() || target.trim().is_empty() {
            return None;
        }
        let value = Number::positive(&value)?;
        scale = scale.max(value.value);
        let group_index = *sources.entry(source.clone()).or_insert_with(|| {
            groups.push((source, Vec::new()));
            groups.len() - 1
        });
        groups.get_mut(group_index)?.1.push(Flow {
            target: text::safe(&target).replace('\t', " "),
            value: value.value,
            raw: value.raw.to_owned(),
        });
        rest = next;
    }
    if groups.is_empty() {
        return None;
    }
    let sub_totals: Vec<f64> = groups
        .iter()
        .map(|(_, group)| group.iter().map(|flow| flow.value / scale).sum())
        .collect();
    let total: f64 = sub_totals.iter().sum();
    let flow_arrow = format!("{h}{h}{r}", h = glyphs.box_draw.h, r = glyphs.arrows.right);
    let mut out = Output::new(limit);
    for ((source, flows), subtotal) in groups.into_iter().zip(sub_totals) {
        let source = text::safe(&source).replace('\t', " ");
        out.section(&source);
        let bar_width = (limit / 3).clamp(4, 36);
        let entries: Vec<_> = flows
            .into_iter()
            .map(|flow| {
                let share = ((flow.value / scale) / total).max(f64::MIN_POSITIVE);
                let arrow = format!("{source} {flow_arrow} {}", flow.target);
                let value = format!("{} ({:.1}%)", flow.raw, share * 100.0);
                (arrow, value, share)
            })
            .collect();
        let layout = BarLayout {
            width: bar_width,
            label_width: entries
                .iter()
                .filter(|(arrow, _, _)| !arrow.contains('\n'))
                .map(|(arrow, _, _)| text::width(arrow))
                .max()
                .unwrap_or(0),
            stats_width: entries
                .iter()
                .map(|(_, value, _)| text::width(value))
                .max()
                .unwrap_or(0),
            stack: limit < 44,
        };
        for (arrow, value, share) in entries {
            let bar = block_bar(share, bar_width, &glyphs.charts.track_shade, glyphs);
            out.measured_bar(&arrow, &value, &bar, layout, Role::Edge);
        }
        out.line(
            &format!("Subtotal  {}", scaled_total(scale, subtotal)),
            Role::Muted,
        );
    }
    out.space();
    out.line(
        &format!("Grand total  {}", scaled_total(scale, total)),
        Role::Muted,
    );
    Some(out.finish(""))
}

struct NamedId<'a> {
    id: &'a str,
    name: String,
}

impl<'a> NamedId<'a> {
    fn parse(raw: &'a str) -> Option<Self> {
        let raw = raw.trim();
        let (id, name) = if let Some((id, name, rest)) = group(raw, '[', ']') {
            if !rest.trim().is_empty() {
                return None;
            }
            (id.trim(), label(name))
        } else {
            (raw, raw.to_owned())
        };
        valid_id(id).then_some(Self { id, name })
    }
}

fn radar(
    raw_lines: &[&str],
    config: &HashMap<String, String>,
    limit: usize,
    glyphs: &DiagramGlyphs,
) -> Option<Rows> {
    let mut title = String::new();
    let mut axes = Vec::new();
    let mut curves = Vec::new();
    let mut min = None;
    let mut max = None;
    let mut ticks = 5usize;
    let mut graticule = config.get("graticule").map_or("circle", String::as_str);
    let mut show_legend = config
        .get("showLegend")
        .is_none_or(|value| value != "false");
    for line in chart_lines(raw_lines) {
        if let Some(rest) = directive(line, "title") {
            title = label(rest);
        } else if let Some(rest) = directive(line, "axis") {
            for axis in split_outside(rest, ",") {
                axes.push(NamedId::parse(axis)?);
            }
        } else if let Some(rest) = directive(line, "curve") {
            for curve in split_outside(rest, ",") {
                let (head, points, tail) = group(curve, '{', '}')?;
                if !tail.trim().is_empty() {
                    return None;
                }
                curves.push((NamedId::parse(head)?, points));
            }
        } else if let Some(rest) = directive(line, "min") {
            min = Some(Number::parse(rest)?.value);
        } else if let Some(rest) = directive(line, "max") {
            max = Some(Number::parse(rest)?.value);
        } else if let Some(rest) = directive(line, "ticks") {
            ticks = rest.parse().ok().filter(|&ticks| ticks > 0)?;
        } else if let Some(rest) = directive(line, "graticule") {
            if !matches!(rest, "circle" | "polygon") {
                return None;
            }
            graticule = rest;
        } else if let Some(rest) = directive(line, "showLegend") {
            show_legend = rest.parse().ok()?;
        } else {
            return None;
        }
    }

    let axis_index: HashMap<_, _> = axes
        .iter()
        .enumerate()
        .map(|(i, axis)| (axis.id, i))
        .collect();
    if axis_index.is_empty() || axis_index.len() != axes.len() || curves.is_empty() {
        return None;
    }
    let mut seen_curves = HashSet::new();
    let mut values_by_axis = vec![Vec::new(); axes.len()];
    let mut data_max = None::<f64>;
    for (series, (curve, points)) in curves.iter().enumerate() {
        if !seen_curves.insert(curve.id) {
            return None;
        }
        let mut seen_axes = HashSet::new();
        let keyed = points.contains(':');
        for (index, point) in split_outside(points, ",").into_iter().enumerate() {
            if point.trim().is_empty() {
                continue;
            }
            let (axis, value) = if keyed {
                let (axis, value) = split_field(point, ":")?;
                (*axis_index.get(axis)?, value)
            } else {
                (index, point)
            };
            if !seen_axes.insert(axis) {
                return None;
            }
            let value = Number::parse(value)?;
            data_max = Some(data_max.map_or(value.value, |prev| prev.max(value.value)));
            values_by_axis.get_mut(axis)?.push((series, value));
        }
    }
    let min = min.unwrap_or(0.0);
    let max = max.unwrap_or_else(|| data_max.unwrap_or(min).max(min));
    if min > max {
        return None;
    }
    let mut out = Output::new(limit);
    let bar_width = (limit / 3).clamp(4, 40);
    let layout = BarLayout {
        width: bar_width,
        label_width: curves
            .iter()
            .map(|(curve, _)| &curve.name)
            .filter(|name| !name.contains('\n'))
            .map(|name| text::width(name))
            .max()
            .unwrap_or(0),
        stats_width: values_by_axis
            .iter()
            .flatten()
            .map(|(_, value)| text::width(value.raw))
            .max()
            .unwrap_or(0),
        stack: limit < 36,
    };
    let tick = if graticule == "polygon" {
        glyphs.box_draw.dash_v.as_ref()
    } else {
        glyphs.charts.track_dot.as_ref()
    };
    let shade = glyphs.charts.track_shade.as_ref();
    out.line(
        &format!(
            "Scale  {} {} {}",
            short_number(min),
            glyphs.arrows.thin_right,
            short_number(max)
        ),
        Role::Muted,
    );
    for (axis, data) in axes.iter().zip(values_by_axis) {
        out.section(&axis.name);
        if data.is_empty() {
            out.line(&format!("{} No values", glyphs.punct.em_dash), Role::Muted);
        }
        for (index, value) in data {
            let series = &curves[index].0.name;
            let ratio = if min == max && value.value > 0.0 {
                1.0
            } else {
                fraction(value.value, min, max)
            };
            let mut cells = block_bar_cells(ratio, bar_width, shade, glyphs);
            let visible_ticks = ticks.min(bar_width);
            for (position, cell) in cells.iter_mut().enumerate() {
                let position = position + 1;
                if *cell == shade
                    && position * visible_ticks / bar_width
                        != (position - 1) * visible_ticks / bar_width
                {
                    *cell = tick;
                }
            }
            let bar = cells.concat();
            out.measured_bar(series, value.raw, &bar, layout, series_role(index));
        }
    }
    if show_legend {
        out.section("Series");
        for (index, (curve, _)) in curves.iter().enumerate() {
            out.indented(
                &format!("[{}] ", index + 1),
                "    ",
                &curve.name,
                series_role(index),
            );
        }
    }
    Some(out.finish(&title))
}

fn series_role(index: usize) -> Role {
    [
        Role::Node,
        Role::Link,
        Role::Callout(1),
        Role::Callout(3),
        Role::Callout(4),
        Role::Callout(5),
    ][index % 6]
}

#[derive(Default)]
struct XyAxis {
    title: String,
    range: Option<(f64, f64)>,
    categories: Vec<String>,
}

impl XyAxis {
    fn parse(raw: &str, categorical: bool) -> Option<Self> {
        let mut axis = Self::default();
        if let Some((title, contents, rest)) = group(raw, '[', ']') {
            if !rest.trim().is_empty() {
                return None;
            }
            axis.title = label(title);
            if split_field(contents, "-->").is_some() {
                axis.range = Some(Self::range(contents)?.1);
            } else if categorical {
                axis.categories = split_outside(contents, ",")
                    .into_iter()
                    .map(label)
                    .collect();
            } else {
                return None;
            }
        } else if split_field(raw, "-->").is_some() {
            let (title, range) = Self::range(raw)?;
            axis.title = label(title);
            axis.range = Some(range);
        } else {
            axis.title = label(raw);
        }
        Some(axis)
    }

    fn range(raw: &str) -> Option<(&str, (f64, f64))> {
        let (head, end) = split_field(raw, "-->")?;
        let (title, start) = head.rsplit_once(char::is_whitespace).unwrap_or(("", head));
        let min = Number::parse(start)?.value;
        let max = Number::parse(end)?.value;
        (min < max).then_some((title.trim(), (min, max)))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SeriesKind {
    Bar,
    Line,
}

struct XyValue<'a> {
    number: Number<'a>,
    annotation: String,
}

impl<'a> XyValue<'a> {
    fn parse(raw: &'a str) -> Option<Self> {
        let raw = raw.trim();
        let (number, annotation) = if let Some(at) = raw.find('"') {
            let (annotation, rest) = quoted_prefix(&raw[at..])?;
            if !rest.is_empty() {
                return None;
            }
            (Number::parse(&raw[..at])?, label(annotation))
        } else {
            (Number::parse(raw)?, String::new())
        };
        Some(Self { number, annotation })
    }
}

struct XySeries<'a> {
    kind: SeriesKind,
    name: String,
    values: Vec<XyValue<'a>>,
}

struct XyChart<'a> {
    x: XyAxis,
    y: XyAxis,
    series: Vec<XySeries<'a>>,
    categories: Vec<String>,
    min: f64,
    max: f64,
}

fn xy_chart(args: &str, raw_lines: &[&str], limit: usize, glyphs: &DiagramGlyphs) -> Option<Rows> {
    if !matches!(args, "" | "horizontal" | "vertical") {
        return None;
    }
    let mut title = String::new();
    let mut chart = XyChart {
        x: XyAxis::default(),
        y: XyAxis::default(),
        series: Vec::new(),
        categories: Vec::new(),
        min: 0.0,
        max: 0.0,
    };
    let mut count = 0;
    let mut count_by_kind = [0; 2];
    for line in chart_lines(raw_lines) {
        if let Some(rest) = directive(line, "title") {
            title = label(rest);
        } else if let Some(rest) = directive(line, "x-axis") {
            chart.x = XyAxis::parse(rest, true)?;
        } else if let Some(rest) = directive(line, "y-axis") {
            chart.y = XyAxis::parse(rest, false)?;
        } else if let Some((kind, rest)) = directive(line, "bar")
            .map(|rest| (SeriesKind::Bar, rest))
            .or_else(|| directive(line, "line").map(|rest| (SeriesKind::Line, rest)))
        {
            let (name, raw_values, tail) = group(rest, '[', ']')?;
            if !tail.trim().is_empty() {
                return None;
            }
            let index = usize::from(kind == SeriesKind::Line);
            count_by_kind[index] += 1;
            let name = match name.trim() {
                "" => format!("{} {}", ["Bar", "Line"][index], count_by_kind[index]),
                name => {
                    let (quoted, rest) = quoted_prefix(name)?;
                    if !rest.is_empty() {
                        return None;
                    }
                    label(quoted)
                }
            };
            let values = split_outside(raw_values, ",")
                .into_iter()
                .map(XyValue::parse)
                .collect::<Option<Vec<_>>>()?;
            count = count.max(values.len());
            for value in &values {
                chart.min = chart.min.min(value.number.value);
                chart.max = chart.max.max(value.number.value);
            }
            chart.series.push(XySeries { kind, name, values });
        } else {
            return None;
        }
    }
    if count == 0 {
        return None;
    }
    if let Some((min, max)) = chart.y.range {
        chart.min = min;
        chart.max = max;
    } else if chart.min == chart.max {
        chart.max = 1.0;
    }

    count = count.max(chart.x.categories.len());
    chart.categories = (0..count)
        .map(|index| {
            if let Some(category) = chart.x.categories.get(index) {
                category.clone()
            } else if let Some((min, max)) = chart.x.range {
                short_number(interpolate(
                    min,
                    max,
                    index as f64 / count.saturating_sub(1).max(1) as f64,
                ))
            } else {
                (index + 1).to_string()
            }
        })
        .collect();

    let mut out = Output::new(limit);
    if args == "horizontal" {
        chart.horizontal(&mut out, glyphs);
    } else if let Some((rows, collisions)) = chart.vertical(limit, glyphs) {
        if !chart.y.title.is_empty() {
            out.indented("Y  ", "   ", &chart.y.title, Role::Muted);
        }
        out.rows.extend(rows);
        if !chart.x.title.is_empty() {
            out.indented("X  ", "   ", &chart.x.title, Role::Muted);
        }
        let coll = &glyphs.markers.xy_collision;
        if !collisions.is_empty() {
            out.line(&format!("{coll}  Line points share a cell"), Role::Muted);
        }
        let coll_prefix = format!("{coll} ");
        for (series_index, series) in chart.series.iter().enumerate() {
            for (index, value) in series.values.iter().enumerate() {
                let collision = collisions.contains(&(series_index, index));
                let outside = !(chart.min..=chart.max).contains(&value.number.value);
                if collision || outside || !value.annotation.is_empty() {
                    let marker = if collision { coll_prefix.as_str() } else { "" };
                    let description = chart.describe_value(index, value);
                    out.indented(
                        marker,
                        "  ",
                        &format!("{} {} {description}", series.name, glyphs.punct.mid_dot),
                        series_role(series_index),
                    );
                }
            }
        }
    } else {
        chart.axes(&mut out, glyphs);
        for (index, series) in chart.series.iter().enumerate() {
            out.section(&series.name);
            for (category, value) in series.values.iter().enumerate() {
                out.indented(
                    "  ",
                    "  ",
                    &chart.describe_value(category, value),
                    series_role(index),
                );
            }
        }
    }
    out.section("Series");
    for (index, series) in chart.series.iter().enumerate() {
        let kind = if series.kind == SeriesKind::Bar {
            "bar"
        } else {
            "line"
        };
        let mark = xy_marker(series.kind, index, glyphs);
        out.indented(
            &format!("{mark}  "),
            "   ",
            &format!("{} ({kind})", series.name),
            series_role(index),
        );
    }
    Some(out.finish(&title))
}

fn xy_marker(kind: SeriesKind, index: usize, glyphs: &DiagramGlyphs) -> &str {
    match kind {
        SeriesKind::Bar => glyphs.charts.bar_fills[index % 9].as_ref(),
        SeriesKind::Line => glyphs.markers.xy_series[index % 9].as_ref(),
    }
}

impl XyChart<'_> {
    fn axes(&self, out: &mut Output, glyphs: &DiagramGlyphs) {
        if !self.x.title.is_empty() {
            out.indented("X  ", "   ", &self.x.title, Role::Muted);
        }
        let axis = format!(
            "{}  {} {} {}",
            self.y.title,
            short_number(self.min),
            glyphs.arrows.thin_right,
            short_number(self.max)
        );
        out.indented("Y  ", "   ", axis.trim_start(), Role::Muted);
    }

    fn describe_value(&self, category: usize, value: &XyValue<'_>) -> String {
        let name = &self.categories[category];
        if value.annotation.is_empty() {
            format!("{name}  {}", value.number.raw)
        } else {
            format!("{name}  {}  ({})", value.number.raw, value.annotation)
        }
    }

    fn horizontal(&self, out: &mut Output, glyphs: &DiagramGlyphs) {
        self.axes(out, glyphs);
        let bar_width = (out.limit / 3).clamp(7, 53);
        let layout = BarLayout {
            width: bar_width,
            label_width: self
                .categories
                .iter()
                .filter(|category| !category.contains('\n'))
                .map(|category| text::width(category))
                .max()
                .unwrap_or(0),
            stats_width: self
                .series
                .iter()
                .flat_map(|series| &series.values)
                .map(|value| text::width(value.number.raw))
                .max()
                .unwrap_or(0),
            stack: out.limit < 38,
        };
        let cells = bar_width - 1;
        let column = |value| (fraction(value, self.min, self.max) * cells as f64).round() as usize;
        let baseline = column(0.0);
        for (index, series) in self.series.iter().enumerate() {
            out.section(&series.name);
            let mark = xy_marker(series.kind, index, glyphs);
            let role = series_role(index);
            for (category, value) in series.values.iter().enumerate() {
                let position = column(value.number.value);
                let mut bar = vec![glyphs.charts.track_shade.as_ref(); bar_width];
                bar[baseline] = glyphs.box_draw.v.as_ref();
                if series.kind == SeriesKind::Bar {
                    let range = if position < baseline {
                        position..baseline
                    } else {
                        baseline + 1..position + 1
                    };
                    bar[range].fill(mark);
                    if position == baseline && value.number.value != 0.0 {
                        bar[baseline] = if value.number.value < 0.0 {
                            glyphs.charts.xy_neg_tick.as_ref()
                        } else {
                            glyphs.charts.xy_pos_tick.as_ref()
                        };
                    }
                } else {
                    bar[position] = mark;
                }
                let bar = bar.concat();
                let exact = if value.annotation.is_empty() {
                    value.number.raw.to_owned()
                } else {
                    format!("{}  ({})", value.number.raw, value.annotation)
                };
                out.measured_bar(&self.categories[category], &exact, &bar, layout, role);
            }
        }
    }

    fn vertical(
        &self,
        limit: usize,
        glyphs: &DiagramGlyphs,
    ) -> Option<(Rows, HashSet<(usize, usize)>)> {
        if limit < 46 || self.series.len() > 9 {
            return None;
        }
        let bar_count = self
            .series
            .iter()
            .filter(|series| series.kind == SeriesKind::Bar)
            .count();
        let height = 13;
        let position = |value| {
            ((1.0 - fraction(value, self.min, self.max)) * (height - 1) as f64).round() as usize
        };
        let baseline = position(0.0);
        let mut ticks = Vec::new();
        for row in 0..height {
            if row % 3 == 0
                && (row == baseline
                    || row.abs_diff(baseline) > 1
                    || !(self.min..=self.max).contains(&0.0))
            {
                let value = interpolate(self.max, self.min, row as f64 / (height - 1) as f64);
                ticks.push((row, short_number(value)));
            }
        }
        if (self.min..=self.max).contains(&0.0) {
            ticks.retain(|(row, _)| row != &baseline);
            ticks.push((baseline, "0".into()));
        }
        let gutter = ticks.iter().map(|(_, tick)| text::width(tick)).max()? + 2;
        let slot = ((limit - gutter) / self.categories.len()).min(16);
        if slot < (bar_count + 3).max(6) {
            return None;
        }
        let mut labels = Vec::with_capacity(self.categories.len());
        for category in &self.categories {
            let wrapped = wrap_str(category, Some(slot - 1));
            if wrapped.len() > 2 {
                return None;
            }
            labels.push(wrapped);
        }
        let width = slot * labels.len();
        let mut canvas = Canvas::new(gutter + width, height + 3, limit).ok()?;
        canvas.wire(&[(gutter - 1, 0), (gutter - 1, height)]);
        canvas.wire(&[(gutter - 1, height), (gutter + width - 1, height)]);
        if (self.min..=self.max).contains(&0.0) {
            canvas.wire(&[(gutter - 1, baseline), (gutter + width - 1, baseline)]);
        }
        for (row, tick) in ticks {
            canvas.label((gutter - 2 - text::width(&tick), row), &tick, Role::Muted);
        }
        let center = |category| gutter + slot * category + slot / 2;
        let mut bar_index = 0;
        for (index, series) in self.series.iter().enumerate() {
            if series.kind == SeriesKind::Bar {
                let mark = xy_marker(SeriesKind::Bar, index, glyphs);
                let role = series_role(index);
                for (category, value) in series.values.iter().enumerate() {
                    let row = position(value.number.value);
                    let x = center(category) - bar_count / 2 + bar_index;
                    for y in row.min(baseline)..=row.max(baseline) {
                        if y != baseline || value.number.value != 0.0 && row == baseline {
                            canvas.label((x, y), mark, role);
                        }
                    }
                }
                bar_index += 1;
            }
        }
        let mut occupied = HashMap::new();
        let mut collisions = HashSet::new();
        for (index, series) in self.series.iter().enumerate() {
            if series.kind != SeriesKind::Line {
                continue;
            }
            let mark = xy_marker(SeriesKind::Line, index, glyphs);
            let role = series_role(index);
            let mut previous = None;
            for (category, value) in series.values.iter().enumerate() {
                let point = (center(category), position(value.number.value));
                if let Some((previous_x, previous_y)) = previous {
                    let (x, y) = point;
                    let ch: &str = match y.cmp(&previous_y) {
                        std::cmp::Ordering::Less => &glyphs.box_draw.diag_up,
                        std::cmp::Ordering::Equal => &glyphs.box_draw.h,
                        std::cmp::Ordering::Greater => &glyphs.box_draw.diag_down,
                    };
                    for column in previous_x + 1..x {
                        let ratio = (column - previous_x) as f64 / (x - previous_x) as f64;
                        let row = interpolate(previous_y as f64, y as f64, ratio).round() as usize;
                        if let Some(cell) = canvas.cell((column, row)) {
                            if cell.text.is_empty()
                                || glyphs
                                    .charts
                                    .bar_fills
                                    .iter()
                                    .any(|fill| cell.text == fill.as_ref())
                            {
                                canvas.label((column, row), ch, role);
                            }
                        }
                    }
                }
                if let Some(&first) = occupied.get(&point) {
                    collisions.insert(first);
                    collisions.insert((index, category));
                    canvas.label(point, &glyphs.markers.xy_collision, Role::Node);
                } else {
                    occupied.insert(point, (index, category));
                    canvas.label(point, mark, role);
                }
                previous = Some(point);
            }
        }
        for (index, category) in labels.into_iter().enumerate() {
            for (line, label) in category.iter().enumerate() {
                let x = gutter + index * slot + (slot - text::width(label)) / 2;
                canvas.label((x, height + line + 1), label, Role::Text);
            }
        }
        Some((canvas.finish(glyphs), collisions))
    }
}

const DAY_MS: i64 = 86_400_000;
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const WEEKDAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

#[derive(Clone, Copy)]
struct Date {
    year: i64,
    month: i64,
    day: i64,
}

impl Date {
    fn days(self) -> i64 {
        // March-based eras contain an exact number of leap days every 400 years.
        let year = self.year - i64::from(self.month <= 2);
        let era = year.div_euclid(400);
        let year = year.rem_euclid(400);
        let month = if self.month > 2 {
            self.month - 3
        } else {
            self.month + 9
        };
        era * 146_097 + year * 365 + year / 4 - year / 100 + (153 * month + 2) / 5 + self.day
            - 1
            - 719_468
    }

    fn from_days(days: i64) -> Self {
        let days = days + 719_468;
        let era = days.div_euclid(146_097);
        let days = days.rem_euclid(146_097);
        let year = (days - days / 1460 + days / 36_524 - days / 146_096) / 365;
        let day_of_year = days - (365 * year + year / 4 - year / 100);
        let month = (5 * day_of_year + 2) / 153;
        let day = day_of_year - (153 * month + 2) / 5 + 1;
        let month = if month < 10 { month + 3 } else { month - 9 };
        Self {
            year: era * 400 + year + i64::from(month <= 2),
            month,
            day,
        }
    }

    fn month_length(self) -> i64 {
        match self.month {
            2 => {
                28 + i64::from(self.year % 4 == 0 && (self.year % 100 != 0 || self.year % 400 == 0))
            }
            4 | 6 | 9 | 11 => 30,
            _ => 31,
        }
    }

    fn add_months(self, months: i64) -> Self {
        let month = self.year * 12 + self.month - 1 + months;
        let mut result = Self {
            year: month.div_euclid(12),
            month: month.rem_euclid(12) + 1,
            day: self.day,
        };
        result.day = result.day.min(result.month_length());
        result
    }
}

fn weekday(day: i64) -> usize {
    (day + 4).rem_euclid(7) as usize
}

fn weekday_name(name: &str) -> Option<usize> {
    WEEKDAYS
        .iter()
        .position(|day| day.eq_ignore_ascii_case(name) || day[..3].eq_ignore_ascii_case(name))
}

fn decimal_prefix(input: &mut &str, min: usize, max: usize) -> Option<i64> {
    let len = input
        .bytes()
        .take(max)
        .take_while(u8::is_ascii_digit)
        .count();
    if len < min {
        return None;
    }
    let value = input[..len].parse().ok()?;
    *input = &input[len..];
    Some(value)
}

fn parse_date(raw: &str, format: &str) -> Option<i64> {
    let mut input = raw.trim();
    if matches!(format, "x" | "X") {
        let value = input.parse::<i64>().ok()?;
        let millis = value.checked_mul(if format == "X" { 1000 } else { 1 })?;
        return valid_time(millis).then_some(millis);
    }
    let mut date = Date {
        year: 1970,
        month: 1,
        day: 1,
    };
    let (mut hour, mut minute, mut second, mut millis) = (0, 0, 0, 0);
    let mut offset = 0;
    let mut is_pm = None;
    let mut twelve_hour = false;
    let mut format = format;
    while !format.is_empty() {
        if let Some(inner) = format.strip_prefix('[') {
            let (literal, rest) = inner.split_once(']')?;
            input = input.strip_prefix(literal)?;
            format = rest;
            continue;
        }
        let token = [
            "YYYY", "MMMM", "MMM", "SSS", "YY", "MM", "DD", "HH", "hh", "mm", "ss", "ZZ", "M", "D",
            "H", "h", "m", "s", "A", "a", "Z",
        ]
        .into_iter()
        .find(|token| format.starts_with(token));
        match token {
            Some("MMM" | "MMMM") => {
                let token = token?;
                let month = MONTHS.iter().enumerate().find_map(|(index, month)| {
                    let name = if token == "MMM" { &month[..3] } else { month };
                    input
                        .get(..name.len())
                        .filter(|part| part.eq_ignore_ascii_case(name))
                        .map(|_| (index, name.len()))
                })?;
                date.month = month.0 as i64 + 1;
                input = &input[month.1..];
            }
            Some("A" | "a") => {
                let half = input.get(..2)?;
                if !half.eq_ignore_ascii_case("am") && !half.eq_ignore_ascii_case("pm") {
                    return None;
                }
                is_pm = Some(half.eq_ignore_ascii_case("pm"));
                input = &input[2..];
            }
            Some("Z" | "ZZ") => {
                if let Some(rest) = input.strip_prefix('Z') {
                    input = rest;
                } else {
                    let sign = if input.starts_with('+') {
                        1
                    } else if input.starts_with('-') {
                        -1
                    } else {
                        return None;
                    };
                    input = &input[1..];
                    let hours = decimal_prefix(&mut input, 2, 2)?;
                    if let Some(rest) = input.strip_prefix(':') {
                        input = rest;
                    }
                    let minutes = decimal_prefix(&mut input, 2, 2)?;
                    if hours > 23 || minutes > 59 {
                        return None;
                    }
                    offset = sign * (hours * 60 + minutes) * 60_000;
                }
            }
            Some(token) => {
                let value = decimal_prefix(&mut input, token.len(), token.len().max(2))?;
                match token {
                    "YYYY" => date.year = value,
                    "YY" => {
                        date.year = if value > 68 {
                            1900 + value
                        } else {
                            2000 + value
                        }
                    }
                    "M" | "MM" => date.month = value,
                    "D" | "DD" => date.day = value,
                    "H" | "HH" | "h" | "hh" => {
                        hour = value;
                        twelve_hour = token.starts_with('h');
                    }
                    "m" | "mm" => minute = value,
                    "s" | "ss" => second = value,
                    "SSS" => millis = value,
                    _ => return None,
                }
            }
            None => {
                let literal = format.chars().next()?;
                input = input.strip_prefix(literal)?;
                format = &format[literal.len_utf8()..];
                continue;
            }
        }
        format = &format[token?.len()..];
    }
    if twelve_hour {
        if !(1..=12).contains(&hour) {
            return None;
        }
        hour = hour % 12 + 12 * i64::from(is_pm.unwrap_or(false));
    }
    if !input.is_empty()
        || !(1..=9999).contains(&date.year)
        || !(1..=12).contains(&date.month)
        || !(1..=date.month_length()).contains(&date.day)
        || hour > 23
        || minute > 59
        || second > 59
    {
        return None;
    }
    let time = date.days() * DAY_MS + (hour * 3600 + minute * 60 + second) * 1000 + millis - offset;
    valid_time(time).then_some(time)
}

fn valid_time(time: i64) -> bool {
    let day = time.div_euclid(DAY_MS);
    (Date {
        year: 1,
        month: 1,
        day: 1,
    }
    .days()..=Date {
        year: 9999,
        month: 12,
        day: 31,
    }
    .days())
        .contains(&day)
}

fn format_date(time: i64, format: &str) -> String {
    let day = time.div_euclid(DAY_MS);
    let Date {
        year,
        month,
        day: date,
    } = Date::from_days(day);
    let month_name = MONTHS[(month - 1) as usize];
    let week_day = weekday(day);
    let day_name = WEEKDAYS[week_day];
    let clock = time.rem_euclid(DAY_MS);
    let (hour, min, sec, millis) = (
        clock / 3_600_000,
        clock / 60_000 % 60,
        clock / 1000 % 60,
        clock % 1000,
    );
    let day_of_year = day
        - Date {
            year,
            month: 1,
            day: 1,
        }
        .days();
    let mut result = String::new();
    let mut chars = format.chars();
    while let Some(ch) = chars.next() {
        if ch != '%' {
            result.push(ch);
            continue;
        }
        let Some(token) = chars.next() else {
            result.push('%');
            break;
        };
        let part = match token {
            '%' => "%".into(),
            'Y' => format!("{year:04}"),
            'y' => format!("{:02}", year % 100),
            'm' => format!("{month:02}"),
            'd' => format!("{date:02}"),
            'e' => format!("{date:2}"),
            'H' => format!("{hour:02}"),
            'I' => format!("{:02}", (hour + 11) % 12 + 1),
            'M' => format!("{min:02}"),
            'S' => format!("{sec:02}"),
            'L' => format!("{millis:03}"),
            'a' => day_name[..3].into(),
            'A' => day_name.into(),
            'b' => month_name[..3].into(),
            'B' => month_name.into(),
            'j' => format!("{:03}", day_of_year + 1),
            'U' => format!("{:02}", (day_of_year + 7 - week_day as i64) / 7),
            'W' => format!("{:02}", (day_of_year + 7 - ((week_day + 6) % 7) as i64) / 7),
            'w' => week_day.to_string(),
            'p' => if hour < 12 { "AM" } else { "PM" }.into(),
            'X' => format!("{hour:02}:{min:02}:{sec:02}"),
            'x' => format!("{month:02}/{date:02}/{year:04}"),
            'c' => format!(
                "{} {} {date:2} {hour:02}:{min:02}:{sec:02} {year:04}",
                &day_name[..3],
                &month_name[..3]
            ),
            'Z' => "+0000".into(),
            _ => format!("%{token}"),
        };
        result.push_str(&part);
    }
    result
}

fn schedule_date(time: i64) -> String {
    let clock = time.rem_euclid(DAY_MS);
    let format = if clock == 0 {
        "%Y-%m-%d"
    } else if clock % 60_000 == 0 {
        "%Y-%m-%d %H:%M"
    } else if clock % 1000 == 0 {
        "%Y-%m-%d %H:%M:%S"
    } else {
        "%Y-%m-%d %H:%M:%S.%L"
    };
    format_date(time, format)
}

#[derive(Clone, Copy)]
enum TimeUnit {
    Fixed(i64),
    Months(i64),
}

#[derive(Clone, Copy)]
struct Duration {
    amount: f64,
    unit: TimeUnit,
}

impl Duration {
    fn parse(raw: &str, tick: bool) -> Option<Self> {
        let split = raw.find(|ch: char| !ch.is_ascii_digit() && ch != '.')?;
        let amount = Number::parse(&raw[..split])?.value;
        let unit = match raw[split..].trim() {
            "ms" => TimeUnit::Fixed(1),
            "s" => TimeUnit::Fixed(1000),
            "m" => TimeUnit::Fixed(60_000),
            "h" => TimeUnit::Fixed(3_600_000),
            "d" => TimeUnit::Fixed(DAY_MS),
            "w" => TimeUnit::Fixed(7 * DAY_MS),
            "M" => TimeUnit::Months(1),
            "y" => TimeUnit::Months(12),
            "millisecond" if tick => TimeUnit::Fixed(1),
            "second" if tick => TimeUnit::Fixed(1000),
            "minute" if tick => TimeUnit::Fixed(60_000),
            "hour" if tick => TimeUnit::Fixed(3_600_000),
            "day" if tick => TimeUnit::Fixed(DAY_MS),
            "week" if tick => TimeUnit::Fixed(7 * DAY_MS),
            "month" if tick => TimeUnit::Months(1),
            "year" if tick => TimeUnit::Months(12),
            _ => return None,
        };
        (amount >= 0.0 && (!tick || amount >= 1.0 && amount.fract() == 0.0))
            .then_some(Self { amount, unit })
    }

    fn add(self, start: i64) -> Option<i64> {
        let time = match self.unit {
            TimeUnit::Fixed(milliseconds) => {
                let offset = (self.amount * milliseconds as f64).round();
                start.checked_add(offset as i64)?
            }
            TimeUnit::Months(unit) => {
                let whole = self.amount.floor();
                if whole * unit as f64 > 120_000.0 {
                    return None;
                }
                let date =
                    Date::from_days(start.div_euclid(DAY_MS)).add_months(whole as i64 * unit);
                let clock = start.rem_euclid(DAY_MS);
                let fraction = date.add_months(unit).days() - date.days();
                date.days() * DAY_MS
                    + clock
                    + (self.amount.fract() * (fraction * DAY_MS) as f64).round() as i64
            }
        };
        valid_time(time).then_some(time)
    }
}

#[derive(Default)]
struct CalendarRules {
    weekdays: [bool; 7],
    dates: HashSet<i64>,
}

impl CalendarRules {
    fn parse(lines: &[&str], format: &str, weekend: usize) -> Result<Self, String> {
        let mut rules = Self::default();
        for line in lines {
            for field in line.split(',') {
                if let Some(time) = calendar_date(field, format) {
                    rules.dates.insert(time.div_euclid(DAY_MS));
                    continue;
                }
                for token in field.split_whitespace() {
                    if token.eq_ignore_ascii_case("weekends") {
                        rules.weekdays[weekend] = true;
                        rules.weekdays[(weekend + 1) % 7] = true;
                    } else if token.eq_ignore_ascii_case("weekdays") {
                        for day in 0..7 {
                            rules.weekdays[day] |= day != weekend && day != (weekend + 1) % 7;
                        }
                    } else if let Some(day) = weekday_name(token) {
                        rules.weekdays[day] = true;
                    } else if let Some(time) = calendar_date(token, format) {
                        rules.dates.insert(time.div_euclid(DAY_MS));
                    } else {
                        return Err(format!("invalid gantt calendar entry: {token}"));
                    }
                }
            }
        }
        Ok(rules)
    }
}

fn calendar_date(raw: &str, format: &str) -> Option<i64> {
    parse_date(raw, format).or_else(|| parse_date(raw, "YYYY-MM-DD"))
}

struct Calendar {
    working_weekdays: [bool; 7],
    dates: Vec<i64>,
    corrections: Vec<i64>,
}

impl Calendar {
    fn new(includes: CalendarRules, excludes: CalendarRules) -> Self {
        let working_weekdays =
            std::array::from_fn(|day| includes.weekdays[day] || !excludes.weekdays[day]);
        let mut dates: Vec<_> = includes.dates.union(&excludes.dates).copied().collect();
        dates.sort_unstable();
        let mut corrections = vec![0];
        for &date in &dates {
            let day = weekday(date);
            let working = includes.weekdays[day]
                || includes.dates.contains(&date)
                || working_weekdays[day] && !excludes.dates.contains(&date);
            let previous = corrections.last().copied().unwrap_or(0);
            corrections.push(previous + i64::from(working) - i64::from(working_weekdays[day]));
        }
        Self {
            working_weekdays,
            dates,
            corrections,
        }
    }

    fn workdays(&self, start: i64, end: i64) -> i64 {
        // The task start is a boundary. Count whole date steps in (start, end].
        let days = end - start;
        let mut count = days / 7
            * self
                .working_weekdays
                .iter()
                .filter(|&&working| working)
                .count() as i64;
        for day in start + 1..=start + days % 7 {
            count += i64::from(self.working_weekdays[weekday(day)]);
        }
        let left = self.dates.partition_point(|&date| date <= start);
        let right = self.dates.partition_point(|&date| date <= end);
        count + self.corrections[right] - self.corrections[left]
    }

    fn duration_end(&self, start: i64, duration: Duration) -> Option<i64> {
        let end = duration.add(start)?;
        let (start_day, end_day) = (start.div_euclid(DAY_MS), end.div_euclid(DAY_MS));
        let needed = end_day - start_day;
        if self.workdays(start_day, end_day) >= needed {
            return Some(end);
        }
        let mut low = end_day;
        let mut high = Date {
            year: 9999,
            month: 12,
            day: 31,
        }
        .days();
        if self.workdays(start_day, high) < needed {
            return None;
        }
        while low < high {
            let middle = low + (high - low) / 2;
            if self.workdays(start_day, middle) < needed {
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        Some(low * DAY_MS + end.rem_euclid(DAY_MS))
    }
}

#[derive(Default)]
struct TaskTags {
    done: bool,
    active: bool,
    critical: bool,
    milestone: bool,
    vertical: bool,
}

impl TaskTags {
    fn add(&mut self, name: &str) -> bool {
        let flag = match name {
            "done" => &mut self.done,
            "active" => &mut self.active,
            "crit" => &mut self.critical,
            "milestone" => &mut self.milestone,
            "vert" => &mut self.vertical,
            _ => return false,
        };
        *flag = true;
        true
    }

    fn is_plain(&self) -> bool {
        !self.critical && !self.done && !self.active && !self.milestone && !self.vertical
    }

    fn symbols(&self, glyphs: &DiagramGlyphs) -> String {
        let m = &glyphs.markers;
        let mut symbols = String::new();
        for (set, icon) in [
            (self.critical, m.gantt_crit.as_ref()),
            (self.done, m.gantt_done.as_ref()),
            (self.active, m.gantt_active.as_ref()),
            (self.milestone, m.gantt_milestone.as_ref()),
            (self.vertical, m.gantt_vert.as_ref()),
        ] {
            if set {
                symbols.push_str(icon);
            }
        }
        if symbols.is_empty() {
            symbols.push_str(&glyphs.punct.mid_dot);
        }
        symbols
    }

    fn bar<'a>(&self, glyphs: &'a DiagramGlyphs) -> &'a str {
        let c = &glyphs.charts;
        if self.critical {
            &c.gantt_bar_crit
        } else if self.done {
            &c.gantt_bar_done
        } else if self.active {
            &c.gantt_bar_active
        } else {
            &c.gantt_bar_normal
        }
    }

    fn role(&self) -> Role {
        if self.critical {
            Role::Callout(1)
        } else if self.done {
            Role::Muted
        } else if self.active {
            Role::Node
        } else {
            Role::Edge
        }
    }
}

struct GanttTask<'a> {
    section: usize,
    title: String,
    id: &'a str,
    tags: TaskTags,
    start: Option<&'a str>,
    end: &'a str,
}

impl<'a> GanttTask<'a> {
    fn parse(section: usize, title: &str, raw: &'a str) -> Option<Self> {
        let fields: Vec<_> = raw.split(',').map(str::trim).collect();
        let mut tags = TaskTags::default();
        let mut first = 0;
        while fields.get(first).is_some_and(|field| tags.add(field)) {
            first += 1;
        }
        let (id, start, end) = match &fields[first..] {
            [end] => ("", "", *end),
            [start, end] => ("", *start, *end),
            [id, start, end] if valid_id(id) => (*id, *start, *end),
            _ => return None,
        };
        (!title.is_empty() && !end.is_empty()).then(|| Self {
            section,
            title: label(title),
            id,
            tags,
            start: (!start.is_empty()).then_some(start),
            end,
        })
    }
}

enum Boundary {
    Fixed(i64),
    Latest(Vec<usize>),
    Earliest(Vec<usize>),
    Duration { start: usize, duration: Duration },
}

impl Boundary {
    fn dependencies(&self) -> &[usize] {
        match self {
            Self::Fixed(_) => &[],
            Self::Latest(dependencies) | Self::Earliest(dependencies) => dependencies,
            Self::Duration { start, .. } => std::slice::from_ref(start),
        }
    }

    fn evaluate(&self, times: &[i64], calendar: &Calendar) -> Option<i64> {
        match self {
            Self::Fixed(date) => Some(*date),
            Self::Latest(dependencies) => dependencies.iter().map(|&index| times[index]).max(),
            Self::Earliest(dependencies) => dependencies.iter().map(|&index| times[index]).min(),
            Self::Duration { start, duration } => calendar.duration_end(times[*start], *duration),
        }
    }
}

struct Gantt<'a> {
    title: String,
    sections: Vec<String>,
    tasks: Vec<GanttTask<'a>>,
    date_format: &'a str,
    axis_format: &'a str,
    tick_interval: Option<Duration>,
    weekday: usize,
    weekend: usize,
    today_marker: bool,
    inclusive_end: bool,
    excludes: Vec<&'a str>,
    includes: Vec<&'a str>,
}

fn gantt<'a>(
    raw_lines: &'a [&'a str],
    config: &'a HashMap<String, String>,
    limit: usize,
    glyphs: &DiagramGlyphs,
) -> Chart {
    let mut chart = Gantt {
        title: String::new(),
        sections: vec![String::new()],
        tasks: Vec::new(),
        date_format: "YYYY-MM-DD",
        axis_format: config.get("axisFormat").map_or("", String::as_str),
        tick_interval: None,
        weekday: 0,
        weekend: 6,
        today_marker: config
            .get("todayMarker")
            .is_none_or(|marker| marker != "off"),
        inclusive_end: false,
        excludes: Vec::new(),
        includes: Vec::new(),
    };
    for line in chart_lines(raw_lines) {
        if let Some(rest) = directive(line, "title") {
            chart.title = label(rest);
        } else if let Some(rest) = directive(line, "section") {
            chart.sections.push(label(rest));
        } else if let Some(rest) = directive(line, "dateFormat") {
            chart.date_format = rest;
        } else if let Some(rest) = directive(line, "axisFormat") {
            chart.axis_format = rest;
        } else if let Some(rest) = directive(line, "tickInterval") {
            chart.tick_interval = Duration::parse(rest, true);
        } else if let Some(rest) = directive(line, "weekday") {
            chart.weekday = weekday_name(rest).ok_or("invalid gantt weekday")?;
        } else if let Some(rest) = directive(line, "weekend") {
            chart.weekend = weekday_name(rest)
                .filter(|day| matches!(day, 5 | 6))
                .ok_or("invalid gantt weekend")?;
        } else if let Some(rest) = directive(line, "todayMarker") {
            chart.today_marker = rest != "off";
        } else if let Some(rest) = directive(line, "excludes") {
            chart.excludes.push(rest);
        } else if let Some(rest) = directive(line, "includes") {
            chart.includes.push(rest);
        } else if line == "inclusiveEndDates" {
            chart.inclusive_end = true;
        } else if line == "topAxis" || directive(line, "click").is_some() {
            // The terminal always places the ruler above the task rows. Click hooks are inert.
        } else {
            let line = split_outside(line, " %%")
                .into_iter()
                .next()
                .unwrap_or(line);
            let (title, task) = split_field(line, " :")
                .or_else(|| split_field(line, ":"))
                .ok_or("unsupported gantt syntax")?;
            chart.tasks.push(
                GanttTask::parse(chart.sections.len() - 1, title, task)
                    .ok_or("unsupported gantt syntax")?,
            );
        }
    }
    if chart.tasks.is_empty() || chart.date_format.is_empty() {
        return Err("unsupported gantt syntax".into());
    }
    let includes = CalendarRules::parse(&chart.includes, chart.date_format, chart.weekend)?;
    let excludes = CalendarRules::parse(&chart.excludes, chart.date_format, chart.weekend)?;
    let calendar = Calendar::new(includes, excludes);
    let times = chart.resolve(&calendar)?;
    Ok(chart.draw(&times, limit, glyphs))
}

impl Gantt<'_> {
    fn resolve(&self, calendar: &Calendar) -> Result<Vec<i64>, String> {
        let mut task_ids = HashMap::new();
        let mut auto_id = 0;
        for (index, task) in self.tasks.iter().enumerate() {
            let id = if task.id.is_empty() {
                auto_id += 1;
                format!("task{auto_id}")
            } else {
                task.id.to_owned()
            };
            if task_ids.insert(id.clone(), index).is_some() {
                return Err(format!("duplicate gantt task ID: {id}"));
            }
        }
        let resolve_ids = |ids: &str, end: bool| -> Result<Vec<usize>, String> {
            let ids = ids
                .split_whitespace()
                .map(|id| {
                    task_ids
                        .get(id)
                        .map(|&index| index * 2 + usize::from(end))
                        .ok_or_else(|| format!("unknown gantt task ID: {id}"))
                })
                .collect::<Result<Vec<_>, _>>()?;
            if ids.is_empty() {
                return Err("missing gantt dependency".into());
            }
            Ok(ids)
        };

        // Start and end are separate boundaries. An `until` reference can use a
        // task's fixed start even if that task's end still needs to be resolved.
        let mut boundaries = Vec::with_capacity(self.tasks.len() * 2);
        for (index, task) in self.tasks.iter().enumerate() {
            let start = if let Some(start) = task.start {
                if let Some(dependencies) = directive(start, "after") {
                    Boundary::Latest(resolve_ids(dependencies, true)?)
                } else {
                    Boundary::Fixed(
                        parse_date(start, self.date_format)
                            .ok_or_else(|| format!("invalid gantt start: {start}"))?,
                    )
                }
            } else if index > 0 {
                Boundary::Latest(vec![index * 2 - 1])
            } else {
                return Err("gantt first task needs a start date".into());
            };
            let end = if let Some(dependencies) = directive(task.end, "until") {
                Boundary::Earliest(resolve_ids(dependencies, false)?)
            } else if let Some(date) = parse_date(task.end, self.date_format) {
                let end = date + if self.inclusive_end { DAY_MS } else { 0 };
                if !valid_time(end) {
                    return Err("gantt end date is outside the calendar".into());
                }
                Boundary::Fixed(end)
            } else if let Some(duration) = Duration::parse(task.end, false) {
                Boundary::Duration {
                    start: index * 2,
                    duration,
                }
            } else {
                return Err(format!("invalid gantt end: {}", task.end));
            };
            boundaries.extend([start, end]);
        }

        let mut unresolved = Vec::with_capacity(boundaries.len());
        let mut dependents = vec![Vec::new(); boundaries.len()];
        let mut queue = VecDeque::new();
        for (index, boundary) in boundaries.iter().enumerate() {
            let dependencies = boundary.dependencies();
            unresolved.push(dependencies.len());
            if dependencies.is_empty() {
                queue.push_back(index);
            }
            for &dependency in dependencies {
                dependents[dependency].push(index);
            }
        }

        let mut times = vec![0; boundaries.len()];
        let mut resolved = 0;
        while let Some(index) = queue.pop_front() {
            times[index] = boundaries[index]
                .evaluate(&times, calendar)
                .ok_or_else(|| {
                    format!(
                        "gantt task duration cannot be scheduled: {}",
                        self.tasks[index / 2].title
                    )
                })?;
            resolved += 1;
            for &dependent in &dependents[index] {
                unresolved[dependent] -= 1;
                if unresolved[dependent] == 0 {
                    queue.push_back(dependent);
                }
            }
        }
        if resolved != boundaries.len() {
            return Err("cyclic gantt task dependencies".into());
        }
        for (task, range) in self.tasks.iter().zip(times.chunks_exact(2)) {
            if range[0] > range[1] {
                return Err(format!("gantt task ends before it starts: {}", task.title));
            }
        }
        Ok(times)
    }

    fn draw(&self, times: &[i64], limit: usize, glyphs: &DiagramGlyphs) -> Rows {
        let bx = &glyphs.box_draw;
        let m = &glyphs.markers;
        let min = times.iter().copied().min().unwrap_or(0);
        let max = times.iter().copied().max().unwrap_or(min);
        let today = self
            .today_marker
            .then(|| {
                let seconds = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
                let day = i64::try_from(seconds / 86_400).ok()?;
                day.checked_mul(DAY_MS)
            })
            .flatten()
            .filter(|time| (min..=max).contains(time));
        let mut out = Output::new(limit);
        let mut current_section = None;
        if limit < 54 {
            let arrow_prefix = format!("{} ", glyphs.arrows.thin_right);
            for (task, range) in self.tasks.iter().zip(times.chunks_exact(2)) {
                if current_section != Some(task.section) {
                    out.section(&self.sections[task.section]);
                    current_section = Some(task.section);
                }
                out.indented(
                    &format!("{} ", task.tags.symbols(glyphs)),
                    "  ",
                    &task.title,
                    task.tags.role(),
                );
                let start = schedule_date(range[0]);
                let end = schedule_date(range[1]);
                let dates = format!("{start} {} {end}", glyphs.arrows.thin_right);
                if text::width(&dates) + 2 <= limit {
                    out.indented("  ", "  ", &dates, Role::Muted);
                } else {
                    out.indented("  ", "  ", &start, Role::Muted);
                    out.indented(&arrow_prefix, "  ", &end, Role::Muted);
                }
                if let Some(start) = task
                    .start
                    .filter(|start| directive(start, "after").is_some())
                {
                    out.indented("  ", "  ", start, Role::Muted);
                }
                if directive(task.end, "until").is_some() {
                    out.indented("  ", "  ", task.end, Role::Muted);
                }
            }
            if let Some(today) = today {
                out.line(&format!("Today  {}", schedule_date(today)), Role::Muted);
            }
        } else {
            let label_width = self
                .tasks
                .iter()
                .map(|task| text::width(&task.title) + text::width(&task.tags.symbols(glyphs)) + 1)
                .max()
                .unwrap_or(0)
                .clamp(10, limit / 2 - 2);
            let width = (limit - label_width - 2).min(100);
            let column = |value| {
                (((value - min) as f64 / (max - min).max(1) as f64) * (width - 1) as f64).round()
                    as usize
            };
            let today_column = today.map(column);
            let (labels, mut ruler) = self.ruler(min, max, width, column, glyphs);
            let mut track = vec![" "; width];
            for (task, range) in self.tasks.iter().zip(times.chunks_exact(2)) {
                if task.tags.vertical {
                    let x = column(range[0]);
                    track[x] = bx.dash_v.as_ref();
                    ruler[x] = bx.cross.as_ref();
                }
            }
            if let Some(today) = today_column {
                track[today] = bx.dash_v.as_ref();
                ruler[today] = bx.cross.as_ref();
            }
            let prefix = " ".repeat(label_width + 2);
            out.line(&format!("{prefix}{labels}"), Role::Muted);
            out.line(&format!("{prefix}{}", ruler.concat()), Role::Guide);
            for (task, range) in self.tasks.iter().zip(times.chunks_exact(2)) {
                if current_section != Some(task.section) {
                    if !self.sections[task.section].is_empty() {
                        out.line(&self.sections[task.section], Role::Heading(2));
                    }
                    current_section = Some(task.section);
                }
                let start = column(range[0]);
                let end = column(range[1]);
                let mut bar = track.clone();
                if task.tags.milestone {
                    bar[column(range[0] + (range[1] - range[0]) / 2)] = m.gantt_milestone.as_ref();
                } else if task.tags.vertical {
                    bar[start] = m.gantt_vert.as_ref();
                } else {
                    let fill = task.tags.bar(glyphs);
                    bar[start..end.max(start + 1)].fill(fill);
                    if range[1] == max && end > start {
                        bar[end] = fill;
                    }
                }
                let bar = bar.concat();
                let tags = task.tags.symbols(glyphs);
                let left = label_width - text::width(&tags) - 1;
                for (index, line) in wrap_str(&task.title, Some(left)).into_iter().enumerate() {
                    if index == 0 {
                        let padding = " ".repeat(left.saturating_sub(text::width(&line)));
                        out.rows.push(vec![
                            Span::styled(format!("{tags} {line}{padding}  "), Role::Text),
                            Span::styled(bar.trim_end(), task.tags.role()),
                        ]);
                    } else {
                        out.indented("  ", "  ", &line, Role::Text);
                    }
                }
            }
            if today.is_some() {
                out.line(&format!("{} Today", bx.cross), Role::Muted);
            }
        }
        out.space();
        let mut legend = Vec::new();
        for (shown, item) in [
            (
                self.tasks.iter().any(|task| task.tags.done),
                format!("{} Done", m.gantt_done),
            ),
            (
                self.tasks.iter().any(|task| task.tags.active),
                format!("{} Active", m.gantt_active),
            ),
            (
                self.tasks.iter().any(|task| task.tags.critical),
                format!("{} Critical", m.gantt_crit),
            ),
            (
                self.tasks.iter().any(|task| task.tags.milestone),
                format!("{} Milestone", m.gantt_milestone),
            ),
            (
                self.tasks.iter().any(|task| task.tags.vertical),
                format!("{} Vertical", m.gantt_vert),
            ),
            (
                self.tasks.iter().any(|task| task.tags.is_plain()),
                format!("{} Task", glyphs.punct.mid_dot),
            ),
        ] {
            if shown {
                legend.push(item);
            }
        }
        let legend_refs: Vec<&str> = legend.iter().map(String::as_str).collect();
        out.packed("", legend_refs, Role::Muted);
        out.finish(&self.title)
    }

    fn ruler<'g>(
        &self,
        min: i64,
        max: i64,
        width: usize,
        column: impl Fn(i64) -> usize,
        glyphs: &'g DiagramGlyphs,
    ) -> (String, Vec<&'g str>) {
        let format = if self.axis_format.is_empty() {
            let span = max - min;
            if min == max && min.rem_euclid(DAY_MS) == 0 {
                "%Y-%m-%d"
            } else if span < DAY_MS && min.div_euclid(DAY_MS) != max.div_euclid(DAY_MS) {
                "%b %d %H:%M"
            } else if span < 1000 {
                "%H:%M:%S.%L"
            } else if span < 60_000 {
                "%H:%M:%S"
            } else if span < DAY_MS {
                "%H:%M"
            } else if span < 370 * DAY_MS {
                "%b %d"
            } else {
                "%Y-%m-%d"
            }
        } else {
            self.axis_format
        };
        let start = format_date(min, format);
        let end = format_date(max, format);
        let mut ticks = Vec::new();
        if let Some(interval) = self.tick_interval {
            match interval.unit {
                TimeUnit::Fixed(unit) => {
                    let step = (interval.amount * unit as f64) as i64;
                    let anchor = if unit == 7 * DAY_MS {
                        (self.weekday as i64 - 4) * DAY_MS
                    } else {
                        0
                    };
                    if let Some(first) = min
                        .checked_add((anchor - min).rem_euclid(step))
                        .filter(|&first| first <= max)
                    {
                        let count = (max - first) / step + 1;
                        let stride = (count / width as i64).max(1);
                        ticks.extend(
                            (0..count)
                                .step_by(stride as usize)
                                .map(|index| first + index * step),
                        );
                    }
                }
                TimeUnit::Months(unit) => {
                    let date = Date::from_days(min.div_euclid(DAY_MS));
                    let step = (interval.amount * unit as f64).min(120_000.0) as i64;
                    let first = Date { day: 1, ..date };
                    let last = Date::from_days(max.div_euclid(DAY_MS));
                    let months = (last.year - first.year) * 12 + last.month - first.month;
                    let stride = step * ((months / step + 1) / width as i64).max(1);
                    ticks.extend(
                        (0..=months)
                            .step_by(stride as usize)
                            .map(|offset| first.add_months(offset).days() * DAY_MS)
                            .filter(|&time| time >= min && time <= max),
                    );
                }
            }
        } else if max > min {
            let interior = (width / (text::width(&start).max(text::width(&end)) + 3)).clamp(2, 7);
            ticks.extend((1..interior).map(|index| {
                let time = min + (max - min) * index as i64 / interior as i64;
                if max - min >= 4 * DAY_MS {
                    time.div_euclid(DAY_MS) * DAY_MS
                } else {
                    time
                }
            }));
        }
        let mut ruler = vec![glyphs.box_draw.h.as_ref(); width];
        ruler[0] = glyphs.box_draw.tee_top.as_ref();
        ruler[width - 1] = glyphs.box_draw.tee_top.as_ref();
        let mut label = text::clip(&start, width).to_owned();
        let right = width.saturating_sub(text::width(&end));
        for time in ticks.into_iter().filter(|time| (min..=max).contains(time)) {
            let x = column(time);
            ruler[x] = glyphs.box_draw.tee_top.as_ref();
            let tick = format_date(time, format);
            let start = x.saturating_sub(text::width(&tick) / 2);
            if start > text::width(&label) && start + text::width(&tick) < right {
                label.push_str(&" ".repeat(start - text::width(&label)));
                label.push_str(&tick);
            }
        }
        if min != max && text::width(&label) < right {
            label.push_str(&" ".repeat(right - text::width(&label)));
            label.push_str(&end);
        }
        (label, ruler)
    }
}
