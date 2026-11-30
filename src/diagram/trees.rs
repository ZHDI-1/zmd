use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
};

use comrak::{Arena, Options, nodes::NodeValue, parse_document};

use crate::{
    text::{self, Span, Style},
    theme::Role,
};

use super::{
    canvas::Canvas,
    clean_label,
    glyphs::{
        DiagramGlyphs, TREE_INPUT_BRANCH_CHARS, TREE_INPUT_STRIP_LEADING, TREE_INPUT_TRIM_BRANCH,
    },
    prepend_title, valid_id,
};

type Rows = Vec<Vec<Span>>;
type Diagram = Result<Rows, String>;

pub(super) fn render(
    name: &str,
    header: &str,
    raw_lines: &[&str],
    config: &HashMap<String, String>,
    limit: usize,
    glyphs: &DiagramGlyphs,
) -> Option<Diagram> {
    let rows = match name.to_ascii_lowercase().as_str() {
        "mindmap" => hierarchy(raw_lines, TreeKind::Mindmap, limit, glyphs),
        "treeview-beta" | "treeview" => hierarchy(raw_lines, TreeKind::Files, limit, glyphs),
        "gitgraph" | "gitgraph:" => git_graph(header, raw_lines, config, limit, glyphs),
        "kanban" => kanban(raw_lines, limit, glyphs),
        "packet" | "packet-beta" => packet(raw_lines, config, limit, glyphs),
        "treemap-beta" | "treemap" => hierarchy(raw_lines, TreeKind::Treemap, limit, glyphs),
        "ishikawa-beta" | "ishikawa" => hierarchy(raw_lines, TreeKind::Fishbone, limit, glyphs),
        "venn-beta" | "venn" => venn(raw_lines, limit, glyphs),
        "cynefin-beta" | "cynefin" => cynefin(raw_lines, limit, glyphs),
        "railroad-beta" => railroad(raw_lines, Dialect::Ir, limit, glyphs),
        "railroad-ebnf-beta" => railroad(raw_lines, Dialect::Ebnf, limit, glyphs),
        "railroad-abnf-beta" => railroad(raw_lines, Dialect::Abnf, limit, glyphs),
        "railroad-peg-beta" => railroad(raw_lines, Dialect::Peg, limit, glyphs),
        "info" => Ok(panel(
            "zmd Mermaid Renderer",
            wrap_spans(
                &[Span::styled(
                    format!(
                        "Target v11.17.2 {} Pure-Text Unicode",
                        glyphs.punct.mid_dot
                    ),
                    Role::Text,
                )],
                limit.saturating_sub(4),
                glyphs,
            ),
            limit.clamp(8, 40),
            glyphs,
        )),
        _ => return None,
    };
    Some(rows.map(|rows| {
        rows.into_iter()
            .flat_map(|mut row| {
                trim_row(&mut row);
                if row.iter().any(|span| span.text.contains(['\n', '\t']))
                    || row_width(&row) > limit
                {
                    wrap_spans(&row, limit, glyphs)
                } else {
                    vec![row]
                }
            })
            .collect()
    }))
}

fn row_width(row: &[Span]) -> usize {
    text::width(
        &row.iter()
            .map(|span| span.text.as_str())
            .collect::<String>(),
    )
}

fn trim_row(row: &mut Vec<Span>) {
    while let Some(last) = row.last_mut() {
        last.text.truncate(last.text.trim_end().len());
        if !last.text.is_empty() {
            break;
        }
        row.pop();
    }
}

fn wrap_spans(spans: &[Span], width: usize, glyphs: &DiagramGlyphs) -> Rows {
    let width = width.max(1);
    let fallback = glyphs.punct.fallback_char.as_ref();
    let mut cells = text::glyphs(spans, false);
    for glyph in &mut cells {
        if glyph.width() > width {
            glyph.text = fallback.into();
            glyph.set_width(1);
        }
    }
    text::wrap(&cells, width)
        .into_iter()
        .map(|range| {
            let mut row: Vec<Span> = Vec::new();
            for glyph in &cells[range] {
                if let Some(last) = row.last_mut().filter(|span| span.style == glyph.style) {
                    last.text.push_str(&glyph.text);
                } else {
                    row.push(Span {
                        text: glyph.text.to_string(),
                        style: glyph.style,
                        ..Span::default()
                    });
                }
            }
            trim_row(&mut row);
            row
        })
        .collect()
}

fn hanging(
    rows: &mut Rows,
    first: Vec<Span>,
    next: Vec<Span>,
    body: &[Span],
    limit: usize,
    glyphs: &DiagramGlyphs,
) {
    let available = limit.saturating_sub(row_width(&first).max(row_width(&next)));
    for (index, line) in wrap_spans(body, available, glyphs).into_iter().enumerate() {
        let mut row = if index == 0 {
            first.clone()
        } else {
            next.clone()
        };
        row.extend(line);
        trim_row(&mut row);
        rows.push(row);
    }
}

fn plain(value: &str) -> String {
    text::safe(&clean_label(&normalize_breaks(value))).replace('\t', " ")
}

fn normalize_breaks(input: &str) -> Cow<'_, str> {
    if !input.contains('<') {
        return Cow::Borrowed(input);
    }
    let mut rest = input;
    let mut label = String::with_capacity(input.len());
    while let Some(start) = rest.find('<') {
        label.push_str(&rest[..start]);
        rest = &rest[start + 1..];
        if let Some(end) = rest.as_bytes().iter().take(12).position(|&b| b == b'>')
            && rest[..end]
                .trim()
                .trim_end_matches('/')
                .trim_end()
                .eq_ignore_ascii_case("br")
        {
            label.push('\n');
            rest = &rest[end + 1..];
        } else {
            label.push('<');
        }
    }
    label.push_str(rest);
    Cow::Owned(label)
}

fn single_line(value: &str) -> String {
    value.replace(['\n', '\t'], " ")
}

fn quoted_end(input: &str) -> Option<usize> {
    let mut chars = input.char_indices();
    let (_, quote @ ('"' | '\'')) = chars.next()? else {
        return None;
    };
    if input.starts_with("\"`") {
        return input[2..].find("`\"").map(|end| end + 4);
    }
    let mut escaped = false;
    for (index, ch) in chars {
        if escaped {
            escaped = false;
        } else if ch == quote {
            return Some(index + 1);
        } else if ch == '\\' {
            escaped = true;
        }
    }
    None
}

fn value(input: &str) -> String {
    plain(
        input
            .trim()
            .strip_prefix('\'')
            .and_then(|s| s.strip_suffix('\''))
            .unwrap_or(input),
    )
}

fn outside(input: &str, pattern: &str) -> Option<usize> {
    let mut offset = 0;
    while offset < input.len() {
        let rest = &input[offset..];
        if rest.starts_with(pattern) {
            return Some(offset);
        }
        if let Some(end) = quoted_end(rest) {
            offset += end;
        } else if let Some(ch) = rest.chars().next() {
            offset += ch.len_utf8();
        }
    }
    None
}

fn keyword<'a>(line: &'a str, word: &str) -> Option<&'a str> {
    let rest = line.strip_prefix(word)?;
    (rest.is_empty() || rest.starts_with(char::is_whitespace) || rest.starts_with(':'))
        .then(|| rest.trim_start())
}

fn title(line: &str) -> Option<String> {
    let rest = keyword(line, "title")?;
    if rest.is_empty() || rest.starts_with('=') || rest.starts_with("<-") || rest.starts_with("::=")
    {
        return None;
    }
    Some(value(rest.strip_prefix(':').unwrap_or(rest).trim()))
}

fn invalid(line: usize, message: &str) -> String {
    format!("line {}: {message}", line + 2)
}

fn panel(heading: &str, body: Rows, width: usize, glyphs: &DiagramGlyphs) -> Rows {
    let bx = &glyphs.box_draw;
    let inside = width - 4;
    let bar = bx.h.repeat(width - 2);
    let mut rows = vec![vec![Span::styled(
        format!("{}{bar}{}", bx.round_tl, bx.round_tr),
        Role::Guide,
    )]];
    let mut heading_span = Span::styled(heading, Role::Node);
    heading_span.style.bold = true;
    let frame = |row: Vec<Span>| {
        let pad = inside.saturating_sub(row_width(&row));
        let mut framed = vec![Span::styled(format!("{} ", bx.v), Role::Guide)];
        framed.extend(row);
        framed.push(Span::styled(
            format!("{} {}", " ".repeat(pad), bx.v),
            Role::Guide,
        ));
        framed
    };
    rows.extend(
        wrap_spans(&[heading_span], inside, glyphs)
            .into_iter()
            .map(frame),
    );
    if !body.is_empty() {
        rows.push(vec![Span::styled(
            format!("{}{bar}{}", bx.tee_left, bx.tee_right),
            Role::Guide,
        )]);
        rows.extend(body.into_iter().map(frame));
    }
    rows.push(vec![Span::styled(
        format!("{}{bar}{}", bx.round_bl, bx.round_br),
        Role::Guide,
    )]);
    rows
}

fn join_panels(panels: &[(usize, Rows)]) -> Rows {
    let height = panels.iter().map(|(_, rows)| rows.len()).max().unwrap_or(0);
    (0..height)
        .map(|y| {
            let mut row = Vec::new();
            for (index, (width, panel)) in panels.iter().enumerate() {
                if index > 0 {
                    row.push(Span::new("  "));
                }
                if let Some(part) = panel.get(y) {
                    row.extend(part.iter().cloned());
                } else {
                    row.push(Span::new(" ".repeat(*width)));
                }
            }
            trim_row(&mut row);
            row
        })
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TreeKind {
    Mindmap,
    Files,
    Treemap,
    Fishbone,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum TreeMarker {
    #[default]
    None,
    MindmapRoot,
    MindmapBang,
    MindmapHex,
    MindmapCircle,
    MindmapSquare,
    MindmapCloud,
    MindmapDefault,
    Folder,
    File,
}

impl TreeMarker {
    fn render(self, glyphs: &DiagramGlyphs) -> &str {
        match self {
            Self::None => "",
            Self::MindmapRoot => &glyphs.markers.mindmap_root,
            Self::MindmapBang => &glyphs.markers.mindmap_bang,
            Self::MindmapHex => &glyphs.markers.mindmap_hex,
            Self::MindmapCircle => &glyphs.markers.mindmap_circle,
            Self::MindmapSquare => &glyphs.markers.mindmap_square,
            Self::MindmapCloud => &glyphs.markers.mindmap_cloud,
            Self::MindmapDefault => &glyphs.punct.bullet,
            Self::Folder => &glyphs.badges.folder,
            Self::File => &glyphs.badges.file,
        }
    }
}

#[derive(Default)]
struct TreeNode {
    indent: usize,
    parent: Option<usize>,
    depth: usize,
    last: bool,
    label: Vec<Span>,
    description: String,
    marker: TreeMarker,
    icon: Option<String>,
    class: Option<String>,
    weight: Option<String>,
    total: f64,
    exact_total: Option<Decimal>,
}

#[derive(Clone, Copy)]
struct Decimal {
    units: u128,
    places: u32,
}

impl Decimal {
    const ZERO: Self = Self {
        units: 0,
        places: 0,
    };

    fn parse(value: &str) -> Option<Self> {
        let (mantissa, exponent) = match value.split_once(['e', 'E']) {
            Some((mantissa, exponent)) => (mantissa, exponent.parse::<i32>().ok()?),
            None => (value, 0),
        };
        let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
        let fraction = fraction.trim_end_matches('0');
        let units = format!("{whole}{fraction}").parse::<u128>().ok()?;
        if units == 0 {
            return Some(Self::ZERO);
        }
        let places = i32::try_from(fraction.len()).ok()?.checked_sub(exponent)?;
        if places < 0 {
            let factor = 10_u128.checked_pow(places.unsigned_abs())?;
            Some(Self {
                units: units.checked_mul(factor)?,
                places: 0,
            })
        } else {
            let places = places as u32;
            (places <= 400).then_some(Self { units, places })
        }
    }

    fn add(self, other: Self) -> Option<Self> {
        if self.units == 0 {
            return Some(other);
        }
        if other.units == 0 {
            return Some(self);
        }
        let places = self.places.max(other.places);
        let a = self
            .units
            .checked_mul(10_u128.checked_pow(places - self.places)?)?;
        let b = other
            .units
            .checked_mul(10_u128.checked_pow(places - other.places)?)?;
        Some(Self {
            places,
            units: a.checked_add(b)?,
        })
    }
}

impl std::fmt::Display for Decimal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.places == 0 {
            return write!(f, "{}", self.units);
        }
        let places = self.places as usize;
        let digits = format!("{:0>width$}", self.units, width = places + 1);
        let (whole, fraction) = digits.split_at(digits.len() - places);
        let fraction = fraction.trim_end_matches('0');
        if fraction.is_empty() {
            f.write_str(whole)
        } else {
            write!(f, "{whole}.{fraction}")
        }
    }
}

fn markdown_spans(input: &str) -> Vec<Span> {
    let arena = Arena::new();
    let mut options = Options::default();
    options.extension.strikethrough = true;
    let document = parse_document(&arena, input, &options);
    let mut spans = Vec::new();
    let mut style = Style::role(Role::Text);
    let mut stack = Vec::new();
    for edge in document.traverse() {
        use comrak::arena_tree::NodeEdge;
        match edge {
            NodeEdge::Start(node) => {
                stack.push(style);
                let ast = node.data.borrow();
                match &ast.value {
                    NodeValue::Text(text) => spans.push(Span {
                        text: text.to_string(),
                        style,
                        ..Span::default()
                    }),
                    NodeValue::Code(code) => spans.push(Span {
                        text: code.literal.clone(),
                        style: Style {
                            role: Role::Code,
                            ..style
                        },
                        ..Span::default()
                    }),
                    NodeValue::SoftBreak | NodeValue::LineBreak => spans.push(Span::new("\n")),
                    NodeValue::Emph => style.italic = true,
                    NodeValue::Strong => style.bold = true,
                    NodeValue::Strikethrough => style.strike = true,
                    NodeValue::Link(_) => style.role = Role::Link,
                    NodeValue::HtmlInline(html) => spans.push(Span {
                        text: html.clone(),
                        style,
                        ..Span::default()
                    }),
                    _ => {}
                }
            }
            NodeEdge::End(node) => {
                if matches!(node.data.borrow().value, NodeValue::Paragraph)
                    && node.next_sibling().is_some()
                {
                    spans.push(Span::new("\n"));
                }
                if let Some(previous) = stack.pop() {
                    style = previous;
                }
            }
        }
    }
    spans
}

fn mind_label(input: &str) -> Vec<Span> {
    if input.trim().starts_with("\"`") && input.trim().ends_with("`\"") {
        // Comrak already decodes entities. Keep Mermaid-specific entities and breaks in its input.
        let inner = input
            .trim()
            .strip_prefix("\"`")
            .and_then(|s| s.strip_suffix("`\""))
            .unwrap_or(input);
        let inner = normalize_breaks(inner);
        let mut label = String::new();
        let mut rest = inner.as_ref();
        while let Some(ch) = rest.chars().next() {
            if let Some(after) = rest.strip_prefix("\\n") {
                label.push('\n');
                rest = after;
                continue;
            }
            if ch == '#'
                && let Some(end) = rest.as_bytes().iter().take(14).position(|&b| b == b';')
            {
                let token = &rest[..=end];
                let decoded = clean_label(token);
                if decoded != token {
                    label.push_str(
                        &decoded
                            .replace('&', "&amp;")
                            .replace('<', "&lt;")
                            .replace('>', "&gt;"),
                    );
                    rest = &rest[end + 1..];
                    continue;
                }
            }
            label.push(ch);
            rest = &rest[ch.len_utf8()..];
        }
        markdown_spans(&label)
    } else {
        vec![Span::new(plain(input))]
    }
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start_matches([' ', '\t']).len()
}

fn tree_input(line: &str, kind: TreeKind) -> Option<(usize, &str)> {
    if kind == TreeKind::Files {
        let prefix = line.trim_start_matches(TREE_INPUT_STRIP_LEADING);
        if let Some(branch) = prefix.strip_prefix(TREE_INPUT_BRANCH_CHARS) {
            return Some((
                text::width(&line[..line.len() - prefix.len()]),
                branch.trim_start_matches(TREE_INPUT_TRIM_BRANCH),
            ));
        }
        if prefix.is_empty() {
            return None;
        }
    }
    Some((indent(line), line.trim()))
}

fn attributes(mut input: &str, files: bool) -> (Option<String>, Option<String>) {
    let mut icon = None;
    let mut class = None;
    loop {
        input = input.trim_start();
        if let Some(rest) = input.strip_prefix(":::") {
            let rest = rest.trim_start();
            let end = rest
                .find(|c: char| c.is_whitespace() || c == ':')
                .unwrap_or(rest.len());
            class = Some(rest[..end].to_owned());
            input = &rest[end..];
        } else if let Some(rest) = input
            .strip_prefix("::icon(")
            .or_else(|| files.then(|| input.strip_prefix("icon(")).flatten())
        {
            let Some((name, after)) = rest.split_once(')') else {
                break;
            };
            icon = Some(plain(name));
            input = after;
        } else {
            break;
        }
    }
    (icon, class)
}

fn inline_attributes(input: &str, files: bool) -> (&str, &str) {
    let attr = [Some(":::"), Some("::icon("), files.then_some(" icon(")]
        .into_iter()
        .flatten()
        .filter_map(|mark| outside(input, mark))
        .min();
    attr.map_or((input, ""), |pos| {
        (input[..pos].trim_end(), input[pos..].trim_start())
    })
}

fn mind_shape(input: &str) -> (&str, TreeMarker, &str) {
    let (body, attrs) = inline_attributes(input, false);
    for (open, close, marker) in [
        ("((", "))", TreeMarker::MindmapRoot),
        ("))", "((", TreeMarker::MindmapBang),
        ("{{", "}}", TreeMarker::MindmapHex),
        ("(", ")", TreeMarker::MindmapCircle),
        ("[", "]", TreeMarker::MindmapSquare),
        (")", "(", TreeMarker::MindmapCloud),
    ] {
        if let Some((id, rest)) = body.split_once(open)
            && valid_id(id.trim())
            && let Some(label) = rest.strip_suffix(close)
        {
            return (label, marker, attrs);
        }
    }
    (body, TreeMarker::MindmapDefault, attrs)
}

fn class_definition(line: &str) -> Option<(&str, Role)> {
    let body = keyword(line, "classDef")?;
    let (name, styles) = body.split_once(char::is_whitespace).unwrap_or((body, ""));
    let code = ["color", "fill", "stroke"].iter().find_map(|key| {
        styles.split(',').find_map(|style| {
            let (property, color) = style.split_once(':')?;
            if property.trim() != *key {
                return None;
            }
            let rgb = color.trim().trim_end_matches(';').strip_prefix('#')?;
            match rgb.len() {
                3 => u32::from_str_radix(rgb, 16).ok().map(|n| {
                    [
                        ((n >> 8) as u8) * 17,
                        (((n >> 4) & 15) as u8) * 17,
                        ((n & 15) as u8) * 17,
                    ]
                }),
                6 => u32::from_str_radix(rgb, 16)
                    .ok()
                    .map(|n| [(n >> 16) as u8, (n >> 8) as u8, n as u8]),
                _ => None,
            }
        })
    });
    Some((name, code.map_or(Role::Node, Role::Syntax)))
}

fn hierarchy(lines: &[&str], kind: TreeKind, limit: usize, glyphs: &DiagramGlyphs) -> Diagram {
    let mut nodes: Vec<TreeNode> = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    let mut previous_siblings: Vec<usize> = Vec::new();
    let mut classes = HashMap::new();

    let mut lines = lines.iter().enumerate();
    while let Some((line_no, &raw)) = lines.next() {
        let mut input = Cow::Borrowed(raw);
        if kind == TreeKind::Mindmap
            && let Some(markdown) = outside(raw, "\x22\x60")
            && quoted_end(&raw[markdown..]).is_none()
        {
            for (_, &continuation) in lines.by_ref() {
                let accumulated = input.to_mut();
                accumulated.push('\n');
                accumulated.push_str(continuation.trim_start());
                if continuation.contains("\x60\x22") {
                    break;
                }
            }
            if quoted_end(&input[markdown..]).is_none() {
                return Err(invalid(line_no, "unclosed mindmap Markdown string"));
            }
        }
        let raw = input.as_ref();
        let Some((indent, line)) = tree_input(raw, kind) else {
            continue;
        };
        if line.is_empty() {
            continue;
        }
        if kind == TreeKind::Treemap
            && let Some((class, role)) = class_definition(line)
        {
            classes.insert(class.to_owned(), role);
            continue;
        }
        if kind == TreeKind::Mindmap && line.starts_with("::") {
            let node = nodes
                .last_mut()
                .ok_or_else(|| invalid(line_no, "annotation before mindmap node"))?;
            let (icon, class) = attributes(line, false);
            if icon.is_some() {
                node.icon = icon;
            }
            if class.is_some() {
                node.class = class;
            }
            continue;
        }

        while stack
            .last()
            .is_some_and(|&index| nodes[index].indent >= indent)
        {
            stack.pop();
        }
        if kind == TreeKind::Fishbone && stack.is_empty() && !nodes.is_empty() {
            stack.push(0);
        }
        let parent = stack.last().copied();
        if kind == TreeKind::Mindmap && parent.is_none() && !nodes.is_empty() {
            return Err(invalid(line_no, "mindmap requires one root"));
        }
        if parent.is_some_and(|i| nodes[i].weight.is_some()) {
            return Err(invalid(line_no, "weighted leaf cannot have children"));
        }
        let depth = stack.len();
        let mut node = TreeNode {
            indent,
            parent,
            depth,
            last: true,
            exact_total: Some(Decimal::ZERO),
            ..TreeNode::default()
        };
        match kind {
            TreeKind::Mindmap => {
                let (label, marker, attrs) = mind_shape(line);
                node.label = mind_label(label);
                node.marker = if parent.is_none() && marker == TreeMarker::MindmapDefault {
                    TreeMarker::MindmapRoot
                } else {
                    marker
                };
                (node.icon, node.class) = attributes(attrs, false);
            }
            TreeKind::Files => {
                let (body, description) = outside(line, "##")
                    .map_or((line, ""), |at| (line[..at].trim_end(), &line[at + 2..]));
                let (label, attrs) = inline_attributes(body, true);
                let label = if let Some(path) = label.strip_suffix('/') {
                    format!("{}/", value(path))
                } else {
                    value(label)
                };
                node.marker = if label.ends_with('/') {
                    TreeMarker::Folder
                } else {
                    TreeMarker::File
                };
                node.description = plain(description);
                node.label = vec![Span::new(label)];
                (node.icon, node.class) = attributes(attrs, true);
                match node.icon.as_deref() {
                    Some("folder") => {
                        node.marker = TreeMarker::Folder;
                        node.icon = None;
                    }
                    Some("file") => {
                        node.marker = TreeMarker::File;
                        node.icon = None;
                    }
                    Some(icon) if icon.is_empty() || icon.eq_ignore_ascii_case("none") => {
                        node.marker = TreeMarker::None;
                        node.icon = None;
                    }
                    _ => {}
                }
            }
            TreeKind::Treemap => {
                let (body, attrs) = inline_attributes(line, false);
                let end = quoted_end(body)
                    .ok_or_else(|| invalid(line_no, "expected a quoted treemap label"))?;
                node.label = vec![Span::new(value(&body[..end]))];
                if let Some(raw) = body[end..].trim().strip_prefix(':') {
                    let weight = raw.trim();
                    node.total = weight
                        .parse::<f64>()
                        .ok()
                        .filter(|n| n.is_finite() && *n >= 0.0)
                        .ok_or_else(|| invalid(line_no, "invalid treemap weight"))?;
                    node.exact_total = Decimal::parse(weight);
                    node.weight = Some(weight.to_owned());
                } else if !body[end..].trim().is_empty() {
                    return Err(invalid(line_no, "unexpected treemap label suffix"));
                }
                node.marker = if node.weight.is_some() {
                    TreeMarker::File
                } else {
                    TreeMarker::Folder
                };
                (_, node.class) = attributes(attrs, false);
            }
            TreeKind::Fishbone => {
                node.label = vec![Span::new(value(line))];
                node.marker = TreeMarker::None;
            }
        }
        if let Some(&previous) = previous_siblings.get(depth)
            && nodes[previous].parent == parent
        {
            nodes[previous].last = false;
        }
        previous_siblings.truncate(depth);
        previous_siblings.push(nodes.len());
        stack.push(nodes.len());
        nodes.push(node);
    }

    if nodes.is_empty() {
        return Err("empty hierarchy".into());
    }
    let mut grand_total = 0.0;
    for index in (0..nodes.len()).rev() {
        let total = nodes[index].total;
        let exact_total = nodes[index].exact_total;
        if let Some(parent) = nodes[index].parent {
            nodes[parent].total += total;
            nodes[parent].exact_total = nodes[parent]
                .exact_total
                .zip(exact_total)
                .and_then(|(a, b)| a.add(b));
        } else {
            grand_total += total;
        }
    }
    if !grand_total.is_finite() {
        return Err("treemap total exceeds the supported numeric range".into());
    }
    if kind == TreeKind::Fishbone
        && limit >= 64
        && let Some(rows) = fishbone(&nodes, limit, glyphs)
    {
        return Ok(rows);
    }
    Ok(tree_rows(&nodes, 0, kind, grand_total, &classes, limit, glyphs))
}

fn proportion(ratio: f64, width: usize, glyphs: &DiagramGlyphs) -> String {
    let filled = (ratio.clamp(0.0, 1.0) * width as f64).round() as usize;
    format!(
        "{}{}",
        glyphs.box_draw.thick_h.repeat(filled),
        glyphs.box_draw.h.repeat(width - filled)
    )
}

fn percent(part: f64, total: f64) -> f64 {
    if total > 0.0 { part / total } else { 0.0 }
}

fn tree_rows(
    nodes: &[TreeNode],
    base_depth: usize,
    kind: TreeKind,
    total: f64,
    classes: &HashMap<String, Role>,
    limit: usize,
    glyphs: &DiagramGlyphs,
) -> Rows {
    let bx = &glyphs.box_draw;
    let guide_v = format!("{}  ", bx.v);
    let branch_last = format!("{}{} ", bx.bl, bx.h);
    let branch_mid = format!("{}{} ", bx.tee_left, bx.h);
    let fish_root_arrow = format!(" {}{}", glyphs.arrows.left, bx.h);
    let mut rows = Vec::new();
    let mut ancestors = Vec::new();
    let shown_levels = limit.saturating_sub(13) / 3;
    let forest = matches!(kind, TreeKind::Files | TreeKind::Treemap)
        && nodes
            .iter()
            .filter(|node| node.depth == base_depth)
            .take(2)
            .count()
            == 2;
    for node in nodes {
        let depth = node.depth.saturating_sub(base_depth);
        let indent_depth = depth + usize::from(forest);
        ancestors.truncate(depth);
        let mut first = String::new();
        let mut next = String::new();
        for &ancestor_is_last in ancestors
            .iter()
            .skip(usize::from(!forest))
            .take(shown_levels)
        {
            let guide = if ancestor_is_last { "   " } else { guide_v.as_str() };
            first.push_str(guide);
            next.push_str(guide);
        }
        if indent_depth > shown_levels + 1 {
            let elbow: &str = if node.last { &bx.bl } else { &bx.tee_left };
            let mark = format!("{elbow}{depth} ");
            next.push_str(if node.last { " " } else { bx.v.as_ref() });
            next.push_str(&" ".repeat(text::width(&mark) - 1));
            first.push_str(&mark);
        } else if indent_depth > 0 {
            first.push_str(if node.last { &branch_last } else { &branch_mid });
            next.push_str(if node.last { "   " } else { guide_v.as_str() });
        }
        let role = node.class.as_deref().map_or(Role::Node, |class| {
            classes.get(class).copied().unwrap_or(Role::Callout(1))
        });
        let mut label = node.label.clone();
        for span in &mut label {
            if span.style.role == Role::Text {
                span.style.role = role;
            }
        }
        if let Some(icon) = &node.icon
            && !icon.is_empty()
        {
            label.push(Span::styled(
                format!(
                    " {}{icon}{}",
                    glyphs.punct.chevron_open, glyphs.punct.chevron_close
                ),
                Role::Muted,
            ));
        }
        if kind == TreeKind::Fishbone && base_depth == 0 && depth == 0 {
            label.push(Span::styled(fish_root_arrow.clone(), Role::Edge));
        } else if kind != TreeKind::Fishbone {
            let marker = node.marker.render(glyphs);
            if !marker.is_empty() {
                first.push_str(marker);
                first.push(' ');
                next.push_str(&" ".repeat(text::width(marker) + 1));
            }
        }
        let first = vec![Span::styled(first, Role::Guide)];
        let next = vec![Span::styled(next, Role::Guide)];
        if !node.description.is_empty() {
            let mut description = Span::styled(format!("  {}", node.description), Role::Muted);
            description.style.italic = true;
            if !description.text.contains('\n')
                && !label.iter().any(|s| s.text.contains('\n'))
                && row_width(&first) + row_width(&label) + text::width(&description.text) <= limit
            {
                label.push(description);
                hanging(&mut rows, first, next.clone(), &label, limit, glyphs);
            } else {
                hanging(&mut rows, first, next.clone(), &label, limit, glyphs);
                description.text = description.text.trim_start().to_owned();
                hanging(&mut rows, next.clone(), next.clone(), &[description], limit, glyphs);
            }
        } else {
            hanging(&mut rows, first, next.clone(), &label, limit, glyphs);
        }
        if kind == TreeKind::Treemap {
            let ratio = percent(node.total, total);
            let width = limit.saturating_sub(row_width(&next));
            let bar = Span::styled(proportion(ratio, (width / 3).clamp(2, 16), glyphs), role);
            let amount = node.weight.clone().unwrap_or_else(|| {
                node.exact_total
                    .map_or_else(|| node.total.to_string(), |sum| sum.to_string())
            });
            let qualifier = if node.weight.is_some() {
                String::new()
            } else {
                format!("{} ", glyphs.markers.treemap_sum)
            };
            let share = if ratio > 0.0 && ratio < 0.0005 {
                "<0.1%".into()
            } else {
                format!("{:.1}%", ratio * 100.0)
            };
            let size = Span::styled(format!(" {qualifier}{amount} ({share})"), Role::Muted);
            hanging(&mut rows, next.clone(), next, &[bar, size], limit, glyphs);
        }
        ancestors.push(node.last);
    }
    rows
}

fn fishbone(nodes: &[TreeNode], limit: usize, glyphs: &DiagramGlyphs) -> Option<Rows> {
    let bx = &glyphs.box_draw;
    let mut starts: Vec<usize> = nodes
        .iter()
        .enumerate()
        .filter_map(|(i, node)| (node.depth == 1).then_some(i))
        .collect();
    if starts.is_empty() {
        return None;
    }
    starts.push(nodes.len());
    let effect: String = nodes
        .first()?
        .label
        .iter()
        .map(|s| s.text.as_str())
        .collect();
    if effect.contains('\n') {
        return None;
    }
    let effect = format!("{} [{effect}]", glyphs.arrows.right);
    let mut groups = Vec::new();
    for pair in starts.windows(2) {
        let group = &nodes[pair[0]..pair[1]];
        if group
            .iter()
            .any(|node| node.label.iter().any(|span| span.text.contains('\n')))
        {
            return None;
        }
        let needed = group
            .iter()
            .map(|n| (n.depth - 1) * 3 + row_width(&n.label))
            .max()?;
        if needed > limit {
            return None;
        }
        let detail = tree_rows(
            group,
            1,
            TreeKind::Fishbone,
            0.0,
            &HashMap::new(),
            limit,
            glyphs,
        );
        let detail: Vec<String> = detail
            .into_iter()
            .map(|row| row.into_iter().map(|s| s.text).collect::<String>())
            .collect();
        let width = detail.iter().map(|s| text::width(s)).max()?;
        groups.push((width + 4, detail));
    }
    let offset = groups.iter().map(|(w, _)| w).sum::<usize>();
    let cols = offset + text::width(&effect);
    let above = groups
        .iter()
        .step_by(2)
        .map(|(_, rows)| rows.len() + 1)
        .max()?;
    let below = groups
        .iter()
        .skip(1)
        .step_by(2)
        .map(|(_, rows)| rows.len() + 1)
        .max()
        .unwrap_or(0);
    let mut canvas = Canvas::new(cols, above + below + 1, limit).ok()?;
    canvas.wire(&[(0, above), (offset, above)]);
    canvas.label((offset, above), &effect, Role::Node);
    let mut x = 1;
    for (i, (width, rows)) in groups.iter().enumerate() {
        let upper = i % 2 == 0;
        let start = if upper {
            above - rows.len() - 1
        } else {
            above + 2
        };
        for (y, label) in rows.iter().enumerate() {
            if y == 0 {
                let elbow: &str = if upper {
                    &bx.tl
                } else if rows.len() == 1 {
                    &bx.bl
                } else {
                    &bx.tee_left
                };
                canvas.label((x, start), elbow, Role::Edge);
                canvas.label((x + 1, start), &bx.h, Role::Edge);
            } else {
                canvas.label((x, start + y), &bx.v, Role::Edge);
            }
            canvas.label((x + 2, start + y), label, Role::Text);
        }
        canvas.label(
            (x + 1, if upper { above - 1 } else { above + 1 }),
            if upper {
                bx.diag_down.as_ref()
            } else {
                bx.diag_up.as_ref()
            },
            Role::Edge,
        );
        canvas.label(
            (x + 2, above),
            if upper {
                bx.tee_bottom.as_ref()
            } else {
                bx.tee_top.as_ref()
            },
            Role::Edge,
        );
        x += width;
    }
    Some(canvas.finish(glyphs))
}

#[derive(Clone, Copy)]
enum CommitType {
    Normal,
    Reverse,
    Highlight,
}

struct Commit {
    id: String,
    branch: usize,
    parents: Vec<usize>,
    tag: Option<String>,
    kind: CommitType,
    picked: Option<(usize, Option<usize>)>,
}

struct Branch {
    name: String,
    head: Option<usize>,
    order: i64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GitDirection {
    Log,
    Horizontal,
    BottomUp,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CommitMarker {
    Normal,
    Merge,
    CherryPick,
    Reverse,
    Highlight,
}

impl CommitMarker {
    fn render(self, glyphs: &DiagramGlyphs) -> &str {
        let m = &glyphs.markers;
        match self {
            Self::Normal => &m.git_normal,
            Self::Merge => &m.git_merge,
            Self::CherryPick => &m.git_cherry_pick,
            Self::Reverse => &m.git_reverse,
            Self::Highlight => &m.git_highlight,
        }
    }
}

impl Commit {
    fn marker_kind(&self) -> CommitMarker {
        match self.kind {
            CommitType::Normal if self.parents.len() == 2 => CommitMarker::Merge,
            CommitType::Normal if self.picked.is_some() => CommitMarker::CherryPick,
            CommitType::Normal => CommitMarker::Normal,
            CommitType::Reverse => CommitMarker::Reverse,
            CommitType::Highlight => CommitMarker::Highlight,
        }
    }

    fn marker<'a>(&self, glyphs: &'a DiagramGlyphs) -> &'a str {
        self.marker_kind().render(glyphs)
    }
}

fn word(input: &str) -> Option<(&str, &str)> {
    let input = input.trim_start();
    if input.is_empty() {
        return None;
    }
    let end = if input.starts_with(['"', '\'']) {
        quoted_end(input)?
    } else {
        input.find(char::is_whitespace).unwrap_or(input.len())
    };
    Some((&input[..end], input[end..].trim_start()))
}

fn git_attrs(mut input: &str) -> Option<HashMap<&str, String>> {
    let mut fields = HashMap::new();
    while !input.is_empty() {
        let (key, after) = input.split_once(':')?;
        let (field, rest) = word(after)?;
        let key = key.trim();
        if !matches!(key, "id" | "tag" | "type" | "parent" | "order") {
            return None;
        }
        fields.insert(key, single_line(&value(field)));
        input = rest;
    }
    Some(fields)
}

fn git_graph(
    header: &str,
    lines: &[&str],
    config: &HashMap<String, String>,
    limit: usize,
    glyphs: &DiagramGlyphs,
) -> Diagram {
    let direction = header
        .split_once(char::is_whitespace)
        .map_or("", |(_, rest)| rest.trim());
    let direction = match direction.to_ascii_uppercase().trim_end_matches(':').trim() {
        "" | "TB" => GitDirection::Log,
        "LR" => GitDirection::Horizontal,
        "BT" => GitDirection::BottomUp,
        _ => return Err(format!("unknown gitGraph direction: {direction}")),
    };
    let main = config
        .get("mainBranchName")
        .filter(|name| !name.is_empty())
        .map_or("main", String::as_str);
    let show_branches = !config
        .get("showBranches")
        .is_some_and(|v| v.eq_ignore_ascii_case("false"));
    let show_commit_label = !config
        .get("showCommitLabel")
        .is_some_and(|v| v.eq_ignore_ascii_case("false"));
    let mut branches = vec![Branch {
        name: single_line(&plain(main)),
        head: None,
        order: 0,
    }];
    let mut branch_ids = HashMap::from([(branches[0].name.clone(), 0)]);
    let mut current = 0;
    let mut commits = Vec::new();
    let mut commit_ids = HashMap::new();

    for (line_no, raw) in lines.iter().enumerate() {
        let mut line = raw.trim();
        if let Some(comment) = outside(line, "%%") {
            line = line[..comment].trim_end();
        }
        while !line.is_empty() {
            let (statement, rest) =
                outside(line, ";").map_or((line, ""), |i| (&line[..i], line[i + 1..].trim_start()));
            line = rest;
            let Some((command, mut args)) = word(statement) else {
                continue;
            };
            let command = command.to_ascii_lowercase();
            if matches!(command.as_str(), "branch" | "checkout" | "switch") {
                let (name, attrs) =
                    word(args).ok_or_else(|| invalid(line_no, "expected a branch name"))?;
                let name = single_line(&value(name));
                if command == "branch" {
                    if name.is_empty() || branch_ids.contains_key(&name) {
                        return Err(invalid(line_no, "empty or duplicate git branch"));
                    }
                    let attrs = git_attrs(attrs)
                        .ok_or_else(|| invalid(line_no, "invalid branch attributes"))?;
                    let order = attrs
                        .get("order")
                        .map(|order| order.parse::<i64>())
                        .transpose()
                        .map_err(|_| invalid(line_no, "invalid git branch order"))?
                        .unwrap_or(branches.len() as i64);
                    let head = branches[current].head;
                    current = branches.len();
                    branch_ids.insert(name.clone(), current);
                    branches.push(Branch { name, head, order });
                } else {
                    if !attrs.is_empty() {
                        return Err(invalid(line_no, "unexpected checkout attributes"));
                    }
                    current = *branch_ids
                        .get(&name)
                        .ok_or_else(|| invalid(line_no, "unknown git branch"))?;
                }
                continue;
            }
            let mut parents: Vec<usize> = branches[current].head.into_iter().collect();
            if command == "merge" {
                let (name, rest) =
                    word(args).ok_or_else(|| invalid(line_no, "expected a merge branch"))?;
                let target = *branch_ids
                    .get(&single_line(&value(name)))
                    .ok_or_else(|| invalid(line_no, "unknown merge branch"))?;
                let target_head = branches[target]
                    .head
                    .ok_or_else(|| invalid(line_no, "empty merge branch"))?;
                if target == current || parents.is_empty() || parents.contains(&target_head) {
                    return Err(invalid(
                        line_no,
                        "merge requires two different branch heads",
                    ));
                }
                parents.push(target_head);
                args = rest;
            } else if !matches!(command.as_str(), "commit" | "cherry-pick") {
                return Err(invalid(line_no, "unknown gitGraph command"));
            }
            let mut attrs =
                git_attrs(args).ok_or_else(|| invalid(line_no, "invalid commit attributes"))?;
            let picked = if command == "cherry-pick" {
                let id = attrs
                    .remove("id")
                    .ok_or_else(|| invalid(line_no, "cherry-pick requires a commit ID"))?;
                let &source = commit_ids
                    .get(&id)
                    .ok_or_else(|| invalid(line_no, "unknown cherry-pick commit"))?;
                let original: &Commit = &commits[source];
                if original.branch == current || parents.is_empty() {
                    return Err(invalid(
                        line_no,
                        "cherry-pick requires a different source branch and a destination head",
                    ));
                }
                let source_parent = attrs
                    .remove("parent")
                    .map(|parent| {
                        commit_ids
                            .get(&parent)
                            .copied()
                            .filter(|i| original.parents.contains(i))
                            .ok_or_else(|| {
                                invalid(
                                    line_no,
                                    "cherry-pick parent is not a parent of the original commit",
                                )
                            })
                    })
                    .transpose()?;
                if original.parents.len() == 2 && source_parent.is_none() {
                    return Err(invalid(line_no, "cherry-pick of a merge requires parent"));
                }
                Some((source, source_parent))
            } else {
                None
            };
            let id = attrs.remove("id").unwrap_or_else(|| {
                let mut ordinal = commits.len() + 1;
                loop {
                    let id = format!("c{ordinal}");
                    if !commit_ids.contains_key(&id) {
                        break id;
                    }
                    ordinal += 1;
                }
            });
            let kind = match attrs
                .get("type")
                .map(|kind| kind.to_ascii_uppercase())
                .as_deref()
            {
                None | Some("NORMAL") => CommitType::Normal,
                Some("REVERSE") => CommitType::Reverse,
                Some("HIGHLIGHT") => CommitType::Highlight,
                _ => return Err(invalid(line_no, "unknown git commit type")),
            };
            if id.is_empty() || commit_ids.insert(id.clone(), commits.len()).is_some() {
                return Err(invalid(line_no, "empty or duplicate commit ID"));
            }
            branches[current].head = Some(commits.len());
            commits.push(Commit {
                id,
                branch: current,
                parents,
                tag: attrs.remove("tag"),
                kind,
                picked,
            });
        }
    }

    if commits.is_empty() {
        return Ok(wrap_spans(
            &[Span::styled(
                format!(
                    "[{}] {} no commits",
                    branches[current].name, glyphs.punct.mid_dot
                ),
                Role::Muted,
            )],
            limit,
            glyphs,
        ));
    }
    let mut order: Vec<usize> = (0..branches.len()).collect();
    order.sort_by_key(|&i| (branches[i].order, i));
    let mut lane_by_branch = vec![0; branches.len()];
    for (lane, &branch) in order.iter().enumerate() {
        lane_by_branch[branch] = lane;
    }
    if let Some(rows) = git_lanes(
        &commits,
        &branches,
        &lane_by_branch,
        direction,
        show_branches,
        show_commit_label,
        limit,
        glyphs,
    ) {
        return Ok(rows);
    }
    let mut rows = Vec::new();
    for commit in &commits {
        let label = commit_label(
            commit,
            &commits,
            &branches,
            &lane_by_branch,
            true,
            show_branches,
            show_commit_label,
            glyphs,
        );
        hanging(
            &mut rows,
            vec![Span::styled(
                format!("{} ", commit.marker(glyphs)),
                Role::Edge,
            )],
            vec![Span::new("  ")],
            &label,
            limit,
            glyphs,
        );
    }
    Ok(rows)
}

#[allow(clippy::too_many_arguments)]
fn commit_label(
    commit: &Commit,
    commits: &[Commit],
    branches: &[Branch],
    lane_by_branch: &[usize],
    compact: bool,
    show_branches: bool,
    show_commit_label: bool,
    glyphs: &DiagramGlyphs,
) -> Vec<Span> {
    let mut label = Vec::new();
    if show_branches {
        label.push(Span::styled(
            format!("[{}] ", branches[commit.branch].name),
            lane_role(lane_by_branch[commit.branch]),
        ));
    }
    if show_commit_label {
        label.push(Span::styled(&commit.id, Role::Code));
    }
    if (compact || commit.parents.len() == 2) && show_commit_label {
        let parents = commit
            .parents
            .iter()
            .map(|&i| commits[i].id.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        if !parents.is_empty() {
            label.push(Span::styled(
                format!(" {} {parents}", glyphs.arrows.thin_left),
                Role::Muted,
            ));
        }
    }
    if let Some((origin, parent)) = commit.picked {
        label.push(Span::styled(
            format!(" {} pick {}", glyphs.punct.mid_dot, commits[origin].id),
            Role::Muted,
        ));
        if let Some(parent) = parent {
            label.push(Span::styled(
                format!(" {} parent {}", glyphs.punct.mid_dot, commits[parent].id),
                Role::Muted,
            ));
        }
    }
    if let Some(tag) = &commit.tag {
        let prefix = if label.is_empty() { "" } else { " " };
        label.push(Span::styled(format!("{prefix}({tag})"), Role::Callout(3)));
    }
    if label.is_empty() && commit.parents.len() == 2 {
        label.push(Span::styled("merge", Role::Muted));
    }
    label
}

fn lane_role(lane: usize) -> Role {
    Role::Callout((lane % 6) as u8)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LaneGlyph {
    Space,
    Vertical,
    Horizontal,
    DiagUp,
    DiagDown,
    TeeTop,
    TeeBottom,
    TeeLeft,
    TeeRight,
    Cross,
    Commit(CommitMarker),
}

impl LaneGlyph {
    fn flip_vertical(self) -> Self {
        match self {
            Self::DiagUp => Self::DiagDown,
            Self::DiagDown => Self::DiagUp,
            Self::TeeBottom => Self::TeeTop,
            other => other,
        }
    }

    fn transpose(self) -> Self {
        match self {
            Self::Vertical => Self::Horizontal,
            Self::Horizontal => Self::Vertical,
            Self::TeeTop => Self::TeeLeft,
            Self::TeeBottom => Self::TeeRight,
            Self::TeeLeft => Self::TeeTop,
            Self::TeeRight => Self::TeeBottom,
            other => other,
        }
    }

    fn render(self, glyphs: &DiagramGlyphs) -> &str {
        let bx = &glyphs.box_draw;
        match self {
            Self::Space => " ",
            Self::Vertical => &bx.v,
            Self::Horizontal => &bx.h,
            Self::DiagUp => &bx.diag_up,
            Self::DiagDown => &bx.diag_down,
            Self::TeeTop => &bx.tee_top,
            Self::TeeBottom => &bx.tee_bottom,
            Self::TeeLeft => &bx.tee_left,
            Self::TeeRight => &bx.tee_right,
            Self::Cross => &bx.cross,
            Self::Commit(marker) => marker.render(glyphs),
        }
    }
}

#[derive(Clone, Copy)]
struct LaneCell {
    glyph: LaneGlyph,
    role: Role,
}

impl LaneCell {
    fn space() -> Self {
        Self {
            glyph: LaneGlyph::Space,
            role: Role::Text,
        }
    }

    fn styled(glyph: LaneGlyph, role: Role) -> Self {
        Self { glyph, role }
    }

    fn into_span(self, glyphs: &DiagramGlyphs) -> Span {
        if self.glyph == LaneGlyph::Space {
            Span::new(" ")
        } else {
            Span::styled(self.glyph.render(glyphs), self.role)
        }
    }
}

struct LaneRow {
    rails: Vec<LaneCell>,
    commit: Option<usize>,
}

fn trim_lane_cells(cells: &mut Vec<LaneCell>) {
    while cells
        .last()
        .is_some_and(|cell| cell.glyph == LaneGlyph::Space)
    {
        cells.pop();
    }
}

// Pending lanes each refer to one specific older commit. A separate lane is needed
// when two descendants on the same branch refer to different commit IDs.
#[allow(clippy::too_many_arguments)]
fn git_lanes(
    commits: &[Commit],
    branches: &[Branch],
    lanes: &[usize],
    direction: GitDirection,
    show_branches: bool,
    show_commit_label: bool,
    limit: usize,
    glyphs: &DiagramGlyphs,
) -> Option<Rows> {
    let labels: Vec<_> = commits
        .iter()
        .map(|c| {
            commit_label(
                c,
                commits,
                branches,
                lanes,
                false,
                show_branches,
                show_commit_label,
                glyphs,
            )
        })
        .collect();
    let label_width = labels.iter().map(|label| row_width(label)).max()?;
    let budget = limit.checked_sub(label_width)?.saturating_sub(1) / 2;
    if branches.len() > budget {
        return None;
    }
    let mut pending = vec![None; branches.len()];
    for branch in branches {
        if let Some(head) = branch.head
            && pending.iter().all(|target| *target != Some(head))
        {
            let lane = lanes[commits[head].branch];
            if pending[lane].is_none() {
                pending[lane] = Some(head);
            }
        }
    }
    let mut graph = Vec::new();
    for (index, commit) in commits.iter().enumerate().rev() {
        let lane = git_lane(&mut pending, index, lanes[commit.branch], budget)?;
        let mut active_row = git_lane_row(&pending, commits, lanes);
        active_row[lane * 2] = LaneCell::styled(
            LaneGlyph::Commit(commit.marker_kind()),
            lane_role(lanes[commit.branch]),
        );

        pending[lane] = None;
        let mut links = Vec::new();
        for &parent in &commit.parents {
            let preferred = if commit.branch == commits[parent].branch {
                lane
            } else {
                lanes[commits[parent].branch]
            };
            let target = git_lane(&mut pending, parent, preferred, budget)?;
            if target != lane {
                links.push((target, lane_role(lanes[commits[parent].branch])));
            }
        }
        let mut connector = git_lane_row(&pending, commits, lanes);
        for (target, role) in links {
            let (left, right) = (lane.min(target) * 2, lane.max(target) * 2);
            for (x, cell) in connector.iter_mut().enumerate().take(right + 1).skip(left) {
                let mark = if x == target * 2 {
                    if target < lane {
                        LaneGlyph::DiagUp
                    } else {
                        LaneGlyph::DiagDown
                    }
                } else if x == lane * 2 {
                    if pending[lane].is_some() {
                        if target < lane {
                            LaneGlyph::TeeRight
                        } else {
                            LaneGlyph::TeeLeft
                        }
                    } else {
                        LaneGlyph::TeeBottom
                    }
                } else if matches!(cell.glyph, LaneGlyph::Vertical | LaneGlyph::Cross) {
                    LaneGlyph::Cross
                } else {
                    LaneGlyph::Horizontal
                };
                *cell = LaneCell::styled(mark, role);
            }
        }
        for row in [&mut active_row, &mut connector] {
            if direction != GitDirection::BottomUp {
                for cell in row.iter_mut() {
                    cell.glyph = cell.glyph.flip_vertical();
                }
            }
            trim_lane_cells(row);
        }
        graph.push(LaneRow {
            rails: active_row,
            commit: Some(index),
        });
        if !connector.is_empty() {
            graph.push(LaneRow {
                rails: connector,
                commit: None,
            });
        }
    }
    if direction != GitDirection::BottomUp {
        graph.reverse();
    }
    if direction == GitDirection::Horizontal
        && let Some(rows) = horizontal_git(&graph, &labels, limit, glyphs)
    {
        return Some(rows);
    }
    let label_column = pending.len() * 2 + 1;
    Some(
        graph
            .into_iter()
            .map(|LaneRow { rails, commit }| {
                let mut spans: Vec<Span> = rails
                    .into_iter()
                    .map(|cell| cell.into_span(glyphs))
                    .collect();
                if let Some(index) = commit {
                    spans.push(Span::new(
                        " ".repeat(label_column.saturating_sub(row_width(&spans))),
                    ));
                    spans.extend(labels[index].iter().cloned());
                }
                spans
            })
            .collect(),
    )
}

fn horizontal_git(
    graph: &[LaneRow],
    labels: &[Vec<Span>],
    limit: usize,
    glyphs: &DiagramGlyphs,
) -> Option<Rows> {
    if labels.len() > 35 || graph.len() > limit {
        return None;
    }
    let key = |index: usize| {
        char::from(if index < 9 {
            b'1' + index as u8
        } else {
            b'A' + (index - 9) as u8
        })
    };
    let height = graph.iter().map(|row| row.rails.len()).max()?;
    let mut rows = vec![
        graph
            .iter()
            .map(|row| Span::styled(row.commit.map_or(' ', key).to_string(), Role::Muted))
            .collect(),
    ];
    for y in 0..height {
        let mut row: Vec<_> = graph
            .iter()
            .map(|line| {
                let Some(origin) = line.rails.get(y).copied() else {
                    return Span::new(" ");
                };
                LaneCell {
                    glyph: origin.glyph.transpose(),
                    role: origin.role,
                }
                .into_span(glyphs)
            })
            .collect();
        trim_row(&mut row);
        rows.push(row);
    }
    rows.push(Vec::new());
    for (index, label) in labels.iter().enumerate() {
        hanging(
            &mut rows,
            vec![Span::styled(format!("{} ", key(index)), Role::Muted)],
            vec![Span::new("  ")],
            label,
            limit,
            glyphs,
        );
    }
    Some(rows)
}

fn git_lane(
    pending: &mut Vec<Option<usize>>,
    commit: usize,
    preferred: usize,
    budget: usize,
) -> Option<usize> {
    if let Some(lane) = pending.iter().position(|&target| target == Some(commit)) {
        return Some(lane);
    }
    let lane = if pending.get(preferred) == Some(&None) {
        preferred
    } else if let Some(free) = pending.iter().position(Option::is_none) {
        free
    } else {
        if pending.len() >= budget {
            return None;
        }
        pending.push(None);
        pending.len() - 1
    };
    pending[lane] = Some(commit);
    Some(lane)
}

fn git_lane_row(pending: &[Option<usize>], commits: &[Commit], lanes: &[usize]) -> Vec<LaneCell> {
    pending
        .iter()
        .flat_map(|target| {
            let mark = target.map_or_else(LaneCell::space, |i| {
                LaneCell::styled(LaneGlyph::Vertical, lane_role(lanes[commits[i].branch]))
            });
            [mark, LaneCell::space()]
        })
        .collect()
}

fn label_bracket(input: &str) -> Option<(&str, &str, &str)> {
    let start = outside(input, "[")?;
    let mut inner = &input[start + 1..];
    let mut depth = 1;
    let mut length = 0;
    while let Some(ch) = inner.chars().next() {
        if let Some(end) = quoted_end(inner) {
            inner = &inner[end..];
            length += end;
            continue;
        }
        match ch {
            '[' => depth += 1,
            ']' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return Some((
                input[..start].trim(),
                &input[start + 1..start + 1 + length],
                inner[1..].trim(),
            ));
        }
        length += ch.len_utf8();
        inner = &inner[ch.len_utf8()..];
    }
    None
}

struct Column {
    title: String,
    tasks: Vec<Card>,
}

struct Card {
    title: String,
    details: Vec<Span>,
}

fn kanban(lines: &[&str], limit: usize, glyphs: &DiagramGlyphs) -> Diagram {
    let mut columns: Vec<Column> = Vec::new();
    let mut column_indent = None;
    for (line_no, raw) in lines.iter().enumerate() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let (id, label, tail) =
            label_bracket(line).ok_or_else(|| invalid(line_no, "expected kanban id[label]"))?;
        if !valid_id(id) {
            return Err(invalid(line_no, "invalid kanban ID"));
        }
        let indent = indent(raw);
        let base = column_indent.get_or_insert(indent);
        if indent <= *base {
            *base = indent;
            columns.push(Column {
                title: value(label),
                tasks: Vec::new(),
            });
            continue;
        }
        let mut details = Vec::new();
        let tail = tail
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
            .unwrap_or(tail)
            .trim();
        if !tail.is_empty() {
            let mut metadata = tail
                .strip_prefix("@{")
                .and_then(|s| s.strip_suffix('}'))
                .ok_or_else(|| invalid(line_no, "invalid kanban metadata"))?
                .trim();
            while !metadata.is_empty() {
                let (entry, rest) = outside(metadata, ",").map_or((metadata, ""), |end| {
                    (&metadata[..end], &metadata[end + 1..])
                });
                metadata = rest.trim();
                let (key, data) = entry
                    .split_once(':')
                    .ok_or_else(|| invalid(line_no, "expected kanban metadata key and value"))?;
                let data = value(data);
                let detail = match key.trim() {
                    "priority" => {
                        let role = match data.to_ascii_lowercase().as_str() {
                            "very high" => Role::Callout(4),
                            "high" => Role::Callout(3),
                            "low" | "very low" => Role::Muted,
                            _ => Role::Node,
                        };
                        Span::styled(format!("[{data}]"), role)
                    }
                    "ticket" => Span::styled(format!("#{data}"), Role::Link),
                    "assigned" => Span::styled(format!("@{data}"), Role::Muted),
                    key => Span::styled(format!("{key}: {data}"), Role::Muted),
                };
                if !details.is_empty() {
                    details.push(Span::new("  "));
                }
                details.push(detail);
            }
        }
        let column = columns
            .last_mut()
            .ok_or_else(|| invalid(line_no, "task has no column"))?;
        column.tasks.push(Card {
            title: value(label),
            details,
        });
    }
    if columns.is_empty() {
        return Err("empty kanban board".into());
    }
    let preferred: Vec<_> = columns
        .iter()
        .map(|column| {
            let header = column.title.lines().map(text::width).max().unwrap_or(0) + 4;
            let card = column
                .tasks
                .iter()
                .map(|task| {
                    let title = task.title.lines().map(text::width).max().unwrap_or(0);
                    title.max(row_width(&task.details)) + 8
                })
                .max()
                .unwrap_or(0);
            header.max(card).clamp(20, 40)
        })
        .collect();
    let gaps = (columns.len() - 1) * 2;
    if columns.len() * 20 + gaps <= limit {
        let share = (limit - gaps) / columns.len();
        let preferred_total = preferred.iter().sum::<usize>();
        let panels = columns
            .iter()
            .zip(preferred)
            .map(|(column, preferred)| {
                let width = if preferred_total + gaps <= limit {
                    preferred
                } else {
                    preferred.min(share)
                };
                (width, kanban_column(column, width, glyphs))
            })
            .collect::<Vec<_>>();
        Ok(join_panels(&panels))
    } else {
        let mut rows = Vec::new();
        for column in &columns {
            if !rows.is_empty() {
                rows.push(Vec::new());
            }
            rows.extend(kanban_column(column, limit.min(72), glyphs));
        }
        Ok(rows)
    }
}

fn kanban_column(column: &Column, width: usize, glyphs: &DiagramGlyphs) -> Rows {
    let width = width.max(8);
    let inner = width - 4;
    let mut cards = Vec::new();
    for card in &column.tasks {
        let details = if card.details.is_empty() {
            Vec::new()
        } else {
            wrap_spans(&card.details, inner - 4, glyphs)
        };
        cards.extend(panel(&card.title, details, inner, glyphs));
    }
    panel(&column.title, cards, width, glyphs)
}

struct Field {
    start: u64,
    end: u64,
    label: String,
}

impl Field {
    fn range(&self, glyphs: &DiagramGlyphs) -> String {
        if self.start == self.end {
            self.start.to_string()
        } else {
            format!("{}{}{}", self.start, glyphs.punct.en_dash, self.end)
        }
    }

    fn width(&self) -> u128 {
        u128::from(self.end) - u128::from(self.start) + 1
    }
}

fn packet(
    lines: &[&str],
    config: &HashMap<String, String>,
    limit: usize,
    glyphs: &DiagramGlyphs,
) -> Diagram {
    let word_bits = config
        .get("bitsPerRow")
        .and_then(|s| s.parse::<u64>().ok())
        .filter(|&n| n > 0)
        .unwrap_or(32);
    let show_bits = !config
        .get("showBits")
        .is_some_and(|s| s.eq_ignore_ascii_case("false"));
    let mut caption = None;
    let mut fields: Vec<Field> = Vec::new();
    for (line_no, raw) in lines.iter().enumerate() {
        let mut line = raw.trim();
        if let Some(at) = outside(line, "%%") {
            line = line[..at].trim_end();
        }
        if line.is_empty() {
            continue;
        }
        if let Some(label) = title(line) {
            caption = Some(label);
            continue;
        }
        let (position, label) = line
            .split_once(':')
            .ok_or_else(|| invalid(line_no, "expected packet range and field label"))?;
        let position = position.trim();
        let parsed = if let Some(count) = position.strip_prefix('+') {
            let start = fields.last().map_or(Some(0), |f| f.end.checked_add(1));
            start
                .zip(
                    count
                        .trim()
                        .parse::<u64>()
                        .ok()
                        .and_then(|n| n.checked_sub(1)),
                )
                .and_then(|(start, last)| start.checked_add(last).map(|end| (start, end)))
        } else if let Some((start, end)) = position.split_once('-') {
            start
                .trim()
                .parse::<u64>()
                .ok()
                .zip(end.trim().parse::<u64>().ok())
        } else {
            position.parse::<u64>().ok().map(|n| (n, n))
        };
        let (start, end) = parsed
            .filter(|&(start, end)| start <= end)
            .ok_or_else(|| invalid(line_no, "invalid packet bit range"))?;
        if fields.last().is_some_and(|previous| previous.end >= start) {
            return Err(invalid(
                line_no,
                "packet ranges overlap or are out of order",
            ));
        }
        fields.push(Field {
            start,
            end,
            label: value(label),
        });
    }
    if fields.is_empty() {
        return Err("empty packet".into());
    }
    let rows = if limit >= 46 {
        packet_grid(&fields, word_bits, show_bits, limit, glyphs)
            .unwrap_or_else(|| packet_table(&fields, show_bits, limit, glyphs))
    } else {
        packet_table(&fields, show_bits, limit, glyphs)
    };
    Ok(prepend_title(rows, caption.as_deref(), limit))
}

fn packet_table(fields: &[Field], show_bits: bool, limit: usize, glyphs: &DiagramGlyphs) -> Rows {
    let v = &glyphs.box_draw.v;
    let dot = &glyphs.punct.mid_dot;
    let range_width = fields
        .iter()
        .map(|f| text::width(&f.range(glyphs)))
        .max()
        .unwrap_or(0)
        .max(4);
    let count_width = fields
        .iter()
        .map(|f| f.width().to_string().len())
        .max()
        .unwrap_or(0)
        .max(5);
    if show_bits && range_width + count_width + 10 <= limit {
        let first = format!("{:<range_width$} {v} {:>count_width$} {v} ", "bits", "width");
        let base = text::width(&first);
        let mut rows = vec![vec![Span::styled(format!("{first}field"), Role::Node)]];
        for field in fields {
            let first = vec![Span::styled(
                format!(
                    "{:<range_width$} {v} {:>count_width$} {v} ",
                    field.range(glyphs),
                    field.width()
                ),
                Role::Guide,
            )];
            let next = vec![Span::styled(
                format!("{}{v} ", " ".repeat(base - 2)),
                Role::Guide,
            )];
            hanging(
                &mut rows,
                first,
                next,
                &[Span::new(&field.label)],
                limit,
                glyphs,
            );
        }
        return rows;
    }
    let header = if show_bits {
        format!("bits {dot} width {dot} field")
    } else {
        format!("width {v} field")
    };
    let mut rows = wrap_spans(&[Span::styled(header, Role::Node)], limit, glyphs);
    for field in fields {
        let range = if show_bits {
            format!("{} {dot} ", field.range(glyphs))
        } else {
            String::new()
        };
        let size = vec![Span::styled(
            format!("{range}{}b {v} ", field.width()),
            Role::Guide,
        )];
        if row_width(&size) + 4 <= limit {
            hanging(
                &mut rows,
                size.clone(),
                vec![Span::new(" ".repeat(row_width(&size)))],
                &[Span::new(&field.label)],
                limit,
                glyphs,
            );
        } else {
            rows.extend(wrap_spans(&size, limit, glyphs));
            hanging(
                &mut rows,
                vec![Span::new("  ")],
                vec![Span::new("  ")],
                &[Span::new(&field.label)],
                limit,
                glyphs,
            );
        }
    }
    rows
}

struct PacketCell {
    first: usize,
    last: usize,
    field: Option<usize>,
    continued_before: bool,
    continued_after: bool,
}

fn packet_grid(
    fields: &[Field],
    word_bits: u64,
    show_bits: bool,
    limit: usize,
    glyphs: &DiagramGlyphs,
) -> Option<Rows> {
    let bx = &glyphs.box_draw;
    let bits = usize::try_from(word_bits).ok()?;
    if bits >= limit || bits > 128 {
        return None;
    }
    let mut words: Vec<(u64, Vec<PacketCell>)> = Vec::new();
    for (index, field) in fields.iter().enumerate() {
        let first = field.start / word_bits;
        let last = field.end / word_bits;
        if last - first >= 96 {
            return None;
        }
        for word in first..=last {
            if words.last().is_none_or(|(prev, _)| *prev != word) {
                words.push((word, Vec::new()));
            }
            if words.len() > 96 {
                return None;
            }
            let (_, cells) = words.last_mut()?;
            let start = if word == first {
                (field.start % word_bits) as usize
            } else {
                0
            };
            let end = if word == last {
                (field.end % word_bits) as usize + 1
            } else {
                bits
            };
            let gap_start = cells.last().map_or(0, |cell| cell.last);
            if start > gap_start {
                cells.push(PacketCell {
                    first: gap_start,
                    last: start,
                    field: None,
                    continued_before: false,
                    continued_after: false,
                });
            }
            cells.push(PacketCell {
                first: start,
                last: end,
                field: Some(index),
                continued_before: word != first,
                continued_after: word != last,
            });
        }
    }
    let scale = ((limit.min(129) - 1) / bits).min(3);
    let extra = (limit.min(129) - 1).saturating_sub(scale * bits).min(bits);
    let position = |bit: usize| bit * scale + bit * extra / bits;
    let mut rows = Vec::new();
    let mut keyed = HashSet::new();
    if show_bits {
        for place in [100, 10, 1]
            .into_iter()
            .filter(|&place| place < bits || place == 1)
        {
            let mut ruler = String::from(" ");
            for bit in 0..bits {
                let column_width = position(bit + 1) - position(bit);
                let digit = if bit % place == 0 {
                    char::from(b'0' + ((bit / place) % 10) as u8)
                } else {
                    ' '
                };
                ruler.push(digit);
                ruler.push_str(&" ".repeat(column_width - 1));
            }
            rows.push(vec![Span::styled(ruler, Role::Muted)]);
        }
    }
    for (word, mut cells) in words {
        if show_bits && word > 0 {
            rows.extend(wrap_spans(
                &[Span::styled(
                    format!("bit {}", word * word_bits),
                    Role::Muted,
                )],
                limit,
                glyphs,
            ));
        }
        let end = cells.last()?.last;
        if end < bits {
            cells.push(PacketCell {
                first: end,
                last: bits,
                field: None,
                continued_before: false,
                continued_after: false,
            });
        }
        let widths: Vec<_> = cells
            .iter()
            .map(|cell| position(cell.last) - position(cell.first) - 1)
            .collect();
        let mut content = Vec::new();
        for (cell, &width) in cells.iter().zip(&widths) {
            let Some(index) = cell.field else {
                content.push(vec![Vec::new()]);
                continue;
            };
            let field = &fields[index];
            let prefix = if cell.continued_before {
                glyphs.punct.chevron_open.as_ref()
            } else {
                ""
            };
            let suffix = if cell.continued_after {
                glyphs.punct.chevron_close.as_ref()
            } else {
                ""
            };
            if width >= 4 {
                let label = format!("{prefix}{}{suffix}", field.label);
                content.push(wrap_spans(
                    &[Span::styled(label, lane_role(index))],
                    width,
                    glyphs,
                ));
            } else {
                keyed.insert(index);
                let key = format!("{prefix}{}{suffix}", index + 1);
                let marker = if text::width(&key) <= width {
                    key
                } else if cell.continued_before {
                    glyphs.punct.chevron_open.to_string()
                } else if cell.continued_after {
                    glyphs.punct.chevron_close.to_string()
                } else {
                    glyphs.punct.bullet.to_string()
                };
                content.push(vec![vec![Span::styled(
                    text::clip(&marker, width),
                    lane_role(index),
                )]]);
            }
        }
        for (is_top, (left, join, right)) in [
            (true, (bx.tl.as_ref(), bx.tee_top.as_ref(), bx.tr.as_ref())),
            (
                false,
                (bx.bl.as_ref(), bx.tee_bottom.as_ref(), bx.br.as_ref()),
            ),
        ] {
            let border = format!(
                "{left}{}{right}",
                widths
                    .iter()
                    .map(|&w| bx.h.repeat(w))
                    .collect::<Vec<_>>()
                    .join(join)
            );
            rows.push(vec![Span::styled(border, Role::Guide)]);
            if !is_top {
                continue;
            }
            for y in 0..content.iter().map(Vec::len).max().unwrap_or(1) {
                let mut row = vec![Span::styled(bx.v.as_ref(), Role::Guide)];
                for (cell, &width) in content.iter().zip(&widths) {
                    if let Some(label) = cell.get(y) {
                        let pad = width.saturating_sub(row_width(label));
                        row.push(Span::new(" ".repeat(pad / 2)));
                        row.extend(label.iter().cloned());
                        row.push(Span::new(" ".repeat(pad - pad / 2)));
                    } else {
                        row.push(Span::new(" ".repeat(width)));
                    }
                    row.push(Span::styled(bx.v.as_ref(), Role::Guide));
                }
                rows.push(row);
            }
        }
    }
    if !keyed.is_empty() {
        rows.push(Vec::new());
    }
    let dot = &glyphs.punct.mid_dot;
    for (index, field) in fields.iter().enumerate().filter(|(i, _)| keyed.contains(i)) {
        let range = if show_bits {
            format!(" {dot} bits {}", field.range(glyphs))
        } else {
            String::new()
        };
        rows.extend(wrap_spans(
            &[
                Span::styled(format!("{}{}", index + 1, range), lane_role(index)),
                Span::new(format!(" {dot} {}", field.label)),
            ],
            limit,
            glyphs,
        ));
    }
    Some(rows)
}

struct Region {
    members: Vec<String>,
    label: Option<String>,
    size: Option<(String, f64)>,
    notes: Vec<String>,
}

fn venn(lines: &[&str], limit: usize, glyphs: &DiagramGlyphs) -> Diagram {
    let mut caption = None;
    let mut regions: Vec<Region> = Vec::new();
    let mut sets = HashSet::new();
    for (line_no, raw) in lines.iter().enumerate() {
        let line = raw.trim();
        if line.is_empty() || keyword(line, "style").is_some() {
            continue;
        }
        if let Some(label) = title(line) {
            caption = Some(label);
            continue;
        }
        let (kind, body) = ["set", "union", "text"]
            .into_iter()
            .find_map(|name| keyword(line, name).map(|rest| (name, rest)))
            .ok_or_else(|| invalid(line_no, "expected a set, overlap, or attached text"))?;
        let (id, label, suffix) = if let Some((id, label, rest)) = label_bracket(body) {
            (id, Some(value(label)), rest)
        } else if let Some(at) = outside(body, ":") {
            (body[..at].trim(), None, &body[at..])
        } else {
            (body, None, "")
        };
        if kind == "text" {
            let region = regions
                .last_mut()
                .ok_or_else(|| invalid(line_no, "text has no set or overlap"))?;
            region.notes.push(label.unwrap_or_else(|| value(id)));
            continue;
        }
        let mut members = Vec::new();
        let mut ids = id;
        loop {
            let (member, rest) =
                outside(ids, ",").map_or((ids, None), |at| (&ids[..at], Some(&ids[at + 1..])));
            let member = value(member);
            if member.is_empty() || members.contains(&member) {
                return Err(invalid(line_no, "empty or repeated set ID"));
            }
            members.push(member);
            let Some(rest) = rest else { break };
            ids = rest;
        }
        if kind == "set" {
            if members.len() != 1 || !sets.insert(members[0].clone()) {
                return Err(invalid(line_no, "expected a unique set ID"));
            }
        } else if members.len() < 2 || members.iter().any(|member| !sets.contains(member)) {
            return Err(invalid(
                line_no,
                "overlap requires at least two declared sets",
            ));
        }
        let size = if suffix.is_empty() {
            None
        } else {
            let size = suffix
                .strip_prefix(':')
                .map(str::trim)
                .ok_or_else(|| invalid(line_no, "expected a Venn size"))?;
            let number = size
                .parse::<f64>()
                .ok()
                .filter(|n| n.is_finite() && *n >= 0.0)
                .ok_or_else(|| invalid(line_no, "invalid Venn size"))?;
            Some((size.to_owned(), number))
        };
        regions.push(Region {
            members,
            label,
            size,
            notes: Vec::new(),
        });
    }
    if regions.is_empty() {
        return Err("empty Venn diagram".into());
    }
    let largest = regions
        .iter()
        .filter_map(|r| r.size.as_ref().map(|(_, n)| *n))
        .fold(0.0_f64, f64::max);
    let width = limit.min(68);
    let mut rows = Vec::new();
    let intersect_sep = format!(" {} ", glyphs.markers.venn_intersect);
    let bullet = format!("{} ", glyphs.punct.bullet);
    for (index, region) in regions.iter().enumerate() {
        if !rows.is_empty() {
            rows.push(Vec::new());
        }
        let membership = region.members.join(&intersect_sep);
        let mut body = Vec::new();
        if region.label.is_some() {
            body.extend(wrap_spans(
                &[Span::styled(membership.as_str(), Role::Muted)],
                width - 4,
                glyphs,
            ));
        }
        if let Some((original, number)) = &region.size {
            let bar = proportion(
                percent(*number, largest),
                ((width - 4) / 2).clamp(2, 24),
                glyphs,
            );
            body.extend(wrap_spans(
                &[
                    Span::styled(bar, lane_role(index)),
                    Span::styled(format!(" {original}"), Role::Muted),
                ],
                width - 4,
                glyphs,
            ));
        }
        for note in &region.notes {
            hanging(
                &mut body,
                vec![Span::styled(bullet.clone(), Role::Guide)],
                vec![Span::new("  ")],
                &[Span::new(note)],
                width - 4,
                glyphs,
            );
        }
        rows.extend(panel(
            region.label.as_deref().unwrap_or(&membership),
            body,
            width,
            glyphs,
        ));
    }
    Ok(prepend_title(rows, caption.as_deref(), limit))
}

const DOMAINS: [&str; 5] = ["Complex", "Complicated", "Chaotic", "Clear", "Confusion"];

fn domain(key: &str) -> Option<usize> {
    DOMAINS
        .iter()
        .position(|name| name.eq_ignore_ascii_case(key))
}

fn domain_panel(index: usize, items: &[String], width: usize, glyphs: &DiagramGlyphs) -> Rows {
    let mut body = Vec::new();
    let bullet = format!("{} ", glyphs.punct.bullet);
    for item in items {
        hanging(
            &mut body,
            vec![Span::styled(bullet.clone(), lane_role(index))],
            vec![Span::new("  ")],
            &[Span::new(item)],
            width - 4,
            glyphs,
        );
    }
    panel(DOMAINS[index], body, width, glyphs)
}

fn cynefin(lines: &[&str], limit: usize, glyphs: &DiagramGlyphs) -> Diagram {
    let mut items: [Vec<String>; 5] = Default::default();
    let mut transitions = Vec::new();
    let mut current = None;
    let mut caption = None;
    for (line_no, raw) in lines.iter().enumerate() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(label) = title(line) {
            caption = Some(label);
            continue;
        }
        if let Some(at) = outside(line, "-->") {
            let (from, rest) = (&line[..at], line[at + 3..].trim());
            let (to, label) =
                outside(rest, ":").map_or((rest, ""), |i| (&rest[..i], &rest[i + 1..]));
            let from =
                domain(from.trim()).ok_or_else(|| invalid(line_no, "unknown source domain"))?;
            let to =
                domain(to.trim()).ok_or_else(|| invalid(line_no, "unknown destination domain"))?;
            if from != to {
                transitions.push((from, to, value(label)));
            }
            current = None;
        } else if let Some(index) = domain(line.trim_end_matches([':', '{']).trim_end()) {
            current = Some(index);
        } else if line == "}" {
            current = None;
        } else if quoted_end(line) == Some(line.len()) {
            let index: usize =
                current.ok_or_else(|| invalid(line_no, "item outside a Cynefin domain"))?;
            items[index].push(value(line));
        } else {
            return Err(invalid(
                line_no,
                "expected a Cynefin domain, quoted item, or transition",
            ));
        }
    }
    let mut rows = Vec::new();
    let width = limit.min(96);
    if width >= 42 {
        let cell = (width - 2) / 2;
        for left in [0, 2] {
            rows.extend(join_panels(&[
                (cell, domain_panel(left, &items[left], cell, glyphs)),
                (cell, domain_panel(left + 1, &items[left + 1], cell, glyphs)),
            ]));
        }
        let padding = (cell + 2) / 2;
        for mut row in domain_panel(4, &items[4], cell, glyphs) {
            row.insert(0, Span::new(" ".repeat(padding)));
            rows.push(row);
        }
    } else {
        for (index, domain_items) in items.iter().enumerate() {
            if index > 0 {
                rows.push(Vec::new());
            }
            rows.extend(domain_panel(index, domain_items, width, glyphs));
        }
    }
    if !transitions.is_empty() {
        rows.push(Vec::new());
        rows.push(vec![Span::styled("Transitions", Role::Node)]);
        let arrow = format!(" {} ", glyphs.arrows.thin_right);
        for (from, to, label) in transitions {
            let mut transition = vec![
                Span::styled(DOMAINS[from], lane_role(from)),
                Span::styled(arrow.clone(), Role::Edge),
                Span::styled(DOMAINS[to], lane_role(to)),
            ];
            if !label.is_empty() {
                transition.push(Span::styled(
                    format!(" {} {label}", glyphs.punct.mid_dot),
                    Role::Muted,
                ));
            }
            hanging(
                &mut rows,
                vec![Span::new("  ")],
                vec![Span::new("  ")],
                &transition,
                limit,
                glyphs,
            );
        }
    }
    Ok(prepend_title(rows, caption.as_deref(), limit))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Dialect {
    Ir,
    Ebnf,
    Abnf,
    Peg,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Token<'a> {
    Word(&'a str),
    Literal(&'a str),
    Numeric(&'a str),
    Special(&'a str),
    Punct(char),
    Assign,
    End,
}

fn grammar_tokens(input: &str, dialect: Dialect) -> Result<Vec<Token<'_>>, String> {
    let mut tokens = Vec::new();
    let mut rest = input;
    let mut abnf_closed = true;
    let mut spaced = true;
    while let Some(ch) = rest.chars().next() {
        if ch.is_whitespace() {
            spaced = true;
            rest = &rest[ch.len_utf8()..];
            continue;
        }
        if dialect == Dialect::Ebnf
            && let Some((opener, closer)) = [("/*", "*/"), ("(*", "*)")]
                .into_iter()
                .find(|(open, _)| rest.starts_with(open))
        {
            let (_, after) = rest[opener.len()..]
                .split_once(closer)
                .ok_or("unclosed EBNF comment")?;
            rest = after;
            spaced = true;
            continue;
        }
        if dialect == Dialect::Peg && ch == '#' || dialect == Dialect::Abnf && ch == ';' {
            if dialect == Dialect::Abnf && !abnf_closed {
                tokens.push(Token::End);
                abnf_closed = true;
            }
            rest = rest.split_once('\n').map_or("", |(_, after)| after);
            spaced = true;
            continue;
        }
        let assignment = match dialect {
            Dialect::Peg => rest.starts_with("<-").then_some(2),
            Dialect::Ebnf if rest.starts_with("::=") => Some(3),
            Dialect::Abnf if rest.starts_with("=/") => Some(2),
            _ => rest.starts_with('=').then_some(1),
        };
        let mut end = ch.len_utf8();
        let token = if let Some(len) = assignment {
            end = len;
            abnf_closed = false;
            Token::Assign
        } else if matches!(ch, '"' | '\'') {
            end = quoted_end(rest).ok_or("unclosed grammar string")?;
            Token::Literal(&rest[1..end - 1])
        } else if dialect == Dialect::Abnf && ch == '%' {
            end = rest
                .find(|c: char| {
                    c.is_whitespace() || matches!(c, '"' | '/' | ')' | ']' | '(' | '[' | ';')
                })
                .unwrap_or(rest.len());
            Token::Numeric(&rest[..end])
        } else if dialect == Dialect::Ebnf
            && ch == '?'
            && (spaced
                || matches!(
                    tokens.last(),
                    Some(Token::Assign | Token::Punct('(' | '[' | '{' | '|' | ',' | '*'))
                ))
            && let Some(close) = rest[1..]
                .find('?')
                .filter(|&i| i > 0 && !rest[1..i + 1].contains([';', '\n', '|']))
        {
            end = close + 2;
            Token::Special(rest[1..end - 1].trim())
        } else if ch.is_alphabetic() || ch == '_' {
            let allow_hyphen = dialect == Dialect::Abnf;
            end = rest
                .find(|c: char| !(c.is_alphanumeric() || c == '_' || allow_hyphen && c == '-'))
                .unwrap_or(rest.len());
            Token::Word(&rest[..end])
        } else if ch.is_ascii_digit() {
            end = rest
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(rest.len());
            Token::Numeric(&rest[..end])
        } else if ch == ';' {
            Token::End
        } else if "()[]{},|/*+?&!-.".contains(ch) {
            Token::Punct(ch)
        } else {
            return Err(format!("unexpected grammar character {ch:?}"));
        };
        tokens.push(token);
        rest = &rest[end..];
        spaced = false;
    }
    Ok(tokens)
}

enum Expr {
    Atom(String),
    Terminal(String),
    Reference(String),
    Sequence(Vec<Expr>),
    Choice(Vec<Expr>, char),
    Repeat(Box<Expr>, String),
    Group(Box<Expr>),
    Prefix(char, Box<Expr>),
    Except(Box<Expr>, Box<Expr>),
}

struct Grammar<'a> {
    dialect: Dialect,
    tokens: std::iter::Peekable<std::iter::Copied<std::slice::Iter<'a, Token<'a>>>>,
}

impl<'a> Grammar<'a> {
    fn punct(&mut self, token: char) -> bool {
        self.tokens.next_if_eq(&Token::Punct(token)).is_some()
    }

    fn expr(&mut self, depth: usize) -> Result<Expr, &'static str> {
        let separator = if self.dialect == Dialect::Ebnf {
            '|'
        } else {
            '/'
        };
        let mut alternatives = vec![self.sequence(depth)?];
        while self.punct(separator) {
            alternatives.push(self.sequence(depth)?);
        }
        Ok(if alternatives.len() == 1 {
            alternatives.remove(0)
        } else {
            Expr::Choice(alternatives, separator)
        })
    }

    fn sequence(&mut self, depth: usize) -> Result<Expr, &'static str> {
        let mut parts = vec![self.item(depth)?];
        loop {
            let explicit = self.dialect == Dialect::Ebnf && self.punct(',');
            if explicit
                || matches!(
                    self.tokens.peek(),
                    Some(
                        Token::Word(_)
                            | Token::Literal(_)
                            | Token::Numeric(_)
                            | Token::Special(_)
                            | Token::Punct('(' | '[' | '{' | '&' | '!' | '.' | '*')
                    )
                )
            {
                // ABNF also allows a rule to end at a newline. An assignment
                // following a word distinguishes the next rule from a reference.
                if !explicit
                    && self.dialect == Dialect::Abnf
                    && matches!(self.tokens.peek(), Some(Token::Word(_)))
                    && self.tokens.clone().nth(1) == Some(Token::Assign)
                {
                    break;
                }
                parts.push(self.item(depth)?);
            } else {
                break;
            }
        }
        Ok(if parts.len() == 1 {
            parts.remove(0)
        } else {
            Expr::Sequence(parts)
        })
    }

    fn item(&mut self, depth: usize) -> Result<Expr, &'static str> {
        if depth > 64 {
            return Err("railroad grammar nesting exceeds 64 levels");
        }
        if self.dialect == Dialect::Ir {
            return self.ir(depth);
        }
        if self.dialect == Dialect::Peg
            && let Some(Token::Punct(op @ ('&' | '!'))) = self.tokens.peek().copied()
        {
            self.tokens.next();
            return Ok(Expr::Prefix(op, Box::new(self.item(depth + 1)?)));
        }

        let mut count = String::new();
        let numeric_prefix =
            |token: &Token<'_>| matches!(token, Token::Numeric(n) if !n.starts_with('%'));
        if self.dialect == Dialect::Abnf {
            if let Some(Token::Numeric(n)) = self.tokens.next_if(numeric_prefix) {
                count.push_str(n);
            }
            if self.punct('*') {
                count.push('*');
                if let Some(Token::Numeric(n)) = self.tokens.next_if(numeric_prefix) {
                    count.push_str(n);
                }
            }
        } else if self.dialect == Dialect::Ebnf
            && let Some(Token::Numeric(n)) = self.tokens.next_if(numeric_prefix)
        {
            if !self.punct('*') {
                return Err("EBNF repetition count requires '*'");
            }
            count.push_str(n);
        }
        let mut part = match self.tokens.next() {
            Some(Token::Word(name)) => reference(name),
            Some(Token::Literal(text)) => terminal(text),
            Some(Token::Numeric(num)) if self.dialect == Dialect::Abnf => {
                Expr::Atom(format!("[{num}]"))
            }
            Some(Token::Special(text)) => Expr::Atom(format!("[?{text}?]")),
            Some(Token::Punct('.')) if self.dialect == Dialect::Peg => Expr::Atom("[.]".into()),
            Some(Token::Punct(open @ ('(' | '[' | '{'))) => {
                let (close, repeat) = match open {
                    '[' => (']', Some("?")),
                    '{' => ('}', Some("*")),
                    _ => (')', None),
                };
                let inner = self.expr(depth + 1)?;
                if !self.punct(close) {
                    return Err("unclosed grammar group");
                }
                if let Some(repeat) = repeat {
                    Expr::Repeat(Box::new(inner), repeat.into())
                } else {
                    Expr::Group(Box::new(inner))
                }
            }
            _ => return Err("expected a grammar term or rule reference"),
        };
        if !count.is_empty() {
            part = Expr::Repeat(Box::new(part), count);
        }
        if self.dialect != Dialect::Abnf
            && let Some(Token::Punct(op @ ('?' | '*' | '+'))) = self.tokens.peek().copied()
        {
            self.tokens.next();
            part = Expr::Repeat(Box::new(part), op.to_string());
        }
        if self.dialect == Dialect::Ebnf && self.punct('-') {
            let except = self.item(depth + 1)?;
            part = Expr::Except(Box::new(part), Box::new(except));
        }
        Ok(part)
    }

    fn ir(&mut self, depth: usize) -> Result<Expr, &'static str> {
        let Some(Token::Word(name)) = self.tokens.next() else {
            return Err("expected a railroad constructor");
        };
        if !self.punct('(') {
            return Err("expected '(' after railroad constructor");
        }
        let result = match name {
            "terminal" | "nonterminal" | "special" => {
                let Some(Token::Literal(text)) = self.tokens.next() else {
                    return Err("railroad constructor needs a quoted argument");
                };
                match name {
                    "terminal" => terminal(text),
                    "nonterminal" => reference(text),
                    _ => Expr::Atom(format!("[?{text}?]")),
                }
            }
            "sequence" | "choice" => {
                let mut parts = vec![self.item(depth + 1)?];
                while self.punct(',') {
                    parts.push(self.item(depth + 1)?);
                }
                if name == "sequence" {
                    Expr::Sequence(parts)
                } else {
                    Expr::Choice(parts, '|')
                }
            }
            "optional" | "zeroOrMore" | "oneOrMore" => {
                let part = self.item(depth + 1)?;
                let repeat = match name {
                    "optional" => "?",
                    "zeroOrMore" => "*",
                    _ => "+",
                };
                Expr::Repeat(Box::new(part), repeat.into())
            }
            _ => return Err("unknown railroad constructor"),
        };
        if !self.punct(')') {
            return Err("expected ')' after railroad constructor arguments");
        }
        Ok(result)
    }
}

fn terminal(text: &str) -> Expr {
    Expr::Terminal(text.to_owned())
}

fn reference(name: &str) -> Expr {
    Expr::Reference(name.to_owned())
}

fn railroad(lines: &[&str], dialect: Dialect, limit: usize, glyphs: &DiagramGlyphs) -> Diagram {
    let mut caption = None;
    let input = lines
        .iter()
        .skip_while(|line| {
            let line = line.trim().trim_end_matches(';').trim_end();
            if let Some(label) = title(line) {
                caption = Some(label.trim_end_matches(';').to_owned());
                true
            } else {
                line.is_empty()
            }
        })
        .copied()
        .collect::<Vec<_>>()
        .join("\n");
    let tokens = grammar_tokens(&input, dialect)?;
    let mut grammar = Grammar {
        dialect,
        tokens: tokens.iter().copied().peekable(),
    };
    let mut rows = Vec::new();
    let width = limit.min(126);
    let entry_lead = format!("{}{}{} ", glyphs.box_draw.h, glyphs.box_draw.h, glyphs.arrows.right);
    let entry_tail = format!(" {}{}{}", glyphs.box_draw.h, glyphs.box_draw.h, glyphs.arrows.right);
    while let Some(token) = grammar.tokens.next() {
        if token == Token::End {
            continue;
        }
        let Token::Word(name) = token else {
            return Err("expected a grammar rule name".into());
        };
        if grammar.tokens.next() != Some(Token::Assign) {
            return Err(format!("expected assignment after rule {name}"));
        }
        let expr = if dialect == Dialect::Ir {
            grammar.item(0)
        } else {
            grammar.expr(0)
        }
        .map_err(|error| format!("rule {name}: {error}"))?;
        if grammar.tokens.next_if_eq(&Token::End).is_none()
            && grammar.tokens.peek().is_some()
            && dialect != Dialect::Abnf
        {
            return Err(format!("expected ';' after rule {name}"));
        }
        if !rows.is_empty() {
            rows.push(Vec::new());
        }
        let inner = width - 4;
        let body = if let Some(track) = Track::render(&expr, inner.saturating_sub(8), glyphs) {
            track
                .rows
                .into_iter()
                .enumerate()
                .map(|(y, line)| {
                    if y == track.entry {
                        vec![
                            Span::styled(entry_lead.clone(), Role::Edge),
                            Span::styled(line, Role::Code),
                            Span::styled(entry_tail.clone(), Role::Edge),
                        ]
                    } else {
                        vec![Span::new("    "), Span::styled(line, Role::Edge)]
                    }
                })
                .collect()
        } else {
            grammar_outline(&expr, inner, glyphs)
        };
        rows.extend(panel(name, body, width, glyphs));
    }
    if rows.is_empty() {
        return Err("empty railroad grammar".into());
    }
    Ok(prepend_title(rows, caption.as_deref(), limit))
}

fn grammar_outline(expr: &Expr, width: usize, glyphs: &DiagramGlyphs) -> Rows {
    let mut rows = Vec::new();
    let head = format!("{} ", glyphs.arrows.right);
    if let Expr::Choice(parts, separator) = expr {
        for (index, part) in parts.iter().enumerate() {
            let prefix = if index == 0 {
                head.clone()
            } else {
                format!("{separator} ")
            };
            hanging(
                &mut rows,
                vec![Span::styled(prefix, Role::Edge)],
                vec![Span::new("  ")],
                &[Span::styled(grammar_inline(part, glyphs), Role::Code)],
                width,
                glyphs,
            );
        }
    } else {
        hanging(
            &mut rows,
            vec![Span::styled(head, Role::Edge)],
            vec![Span::new("  ")],
            &[Span::styled(grammar_inline(expr, glyphs), Role::Code)],
            width,
            glyphs,
        );
    }
    rows
}

fn grammar_atom(expr: &Expr, glyphs: &DiagramGlyphs) -> Option<String> {
    match expr {
        Expr::Atom(text) => Some(text.clone()),
        Expr::Terminal(text) => Some(format!(
            "[{}{text}{}]",
            glyphs.punct.quote_open, glyphs.punct.quote_close
        )),
        Expr::Reference(name) => Some(format!(
            "{}{name}{}",
            glyphs.markers.railroad_open, glyphs.markers.railroad_close
        )),
        _ => None,
    }
}

fn grammar_inline(expr: &Expr, glyphs: &DiagramGlyphs) -> String {
    if let Some(atom) = grammar_atom(expr, glyphs) {
        return atom;
    }
    match expr {
        Expr::Atom(_) | Expr::Terminal(_) | Expr::Reference(_) => unreachable!(),
        Expr::Sequence(parts) => parts
            .iter()
            .map(|part| {
                let text = grammar_inline(part, glyphs);
                if matches!(part, Expr::Choice(_, _)) {
                    format!("({text})")
                } else {
                    text
                }
            })
            .collect::<Vec<_>>()
            .join(&format!(" {} ", glyphs.arrows.thin_right)),
        Expr::Choice(parts, op) => parts
            .iter()
            .map(|part| grammar_inline(part, glyphs))
            .collect::<Vec<_>>()
            .join(&format!(" {op} ")),
        Expr::Repeat(part, repeat) => {
            let part = grammar_inline(part, glyphs);
            if matches!(repeat.as_str(), "?" | "*" | "+") {
                format!("({part}){repeat}")
            } else {
                format!("{repeat}{}({part})", glyphs.punct.times)
            }
        }
        Expr::Group(part) => format!("({})", grammar_inline(part, glyphs)),
        Expr::Prefix(op, part) => format!("{op}({})", grammar_inline(part, glyphs)),
        Expr::Except(left, right) => {
            format!(
                "({} {} {})",
                grammar_inline(left, glyphs),
                glyphs.punct.minus,
                grammar_inline(right, glyphs)
            )
        }
    }
}

struct Track {
    width: usize,
    entry: usize,
    rows: Vec<String>,
}

impl Track {
    fn render(expr: &Expr, budget: usize, glyphs: &DiagramGlyphs) -> Option<Self> {
        if budget < 3 {
            return None;
        }
        let bx = &glyphs.box_draw;
        if let Some(label) = grammar_atom(expr, glyphs) {
            let width = text::width(&label);
            return (!label.contains(['\n', '\t']) && width <= budget).then(|| Self {
                width,
                entry: 0,
                rows: vec![label],
            });
        }
        match expr {
            Expr::Atom(_) | Expr::Terminal(_) | Expr::Reference(_) => unreachable!(),
            Expr::Group(part) => Self::render(part, budget, glyphs),
            Expr::Sequence(parts) => {
                let mut tracks = Vec::new();
                let mut width = 0;
                for part in parts {
                    let gap = if tracks.is_empty() { 0 } else { 3 };
                    let track = Self::render(part, budget.checked_sub(width + gap)?, glyphs)?;
                    width += gap + track.width;
                    tracks.push(track);
                }
                let entry = tracks.iter().map(|track| track.entry).max()?;
                let trailing = tracks
                    .iter()
                    .map(|track| track.rows.len() - track.entry - 1)
                    .max()?;
                let join = format!("{}{} ", bx.h, glyphs.arrows.right);
                let mut rows = Vec::new();
                for y in 0..=entry + trailing {
                    let mut row = String::new();
                    for (i, track) in tracks.iter().enumerate() {
                        if i > 0 {
                            row.push_str(if y == entry { join.as_str() } else { "   " });
                        }
                        let label = (y + track.entry)
                            .checked_sub(entry)
                            .and_then(|i| track.rows.get(i))
                            .map_or("", String::as_str);
                        row.push_str(label);
                        row.push_str(&" ".repeat(track.width.saturating_sub(text::width(label))));
                    }
                    rows.push(row);
                }
                Some(Self { width, entry, rows })
            }
            Expr::Choice(parts, separator) => {
                let mut tracks = Vec::new();
                let mut height = 0;
                for part in parts {
                    let track = Self::render(part, budget.checked_sub(4)?, glyphs)?;
                    height += track.rows.len();
                    if height > 96 {
                        return None;
                    }
                    tracks.push(track);
                }
                let width = tracks.iter().map(|track| track.width).max()?;
                let entry = tracks.first()?.entry;
                let mut rows = Vec::new();
                for (i, branch) in tracks.into_iter().enumerate() {
                    let last = i + 1 == parts.len();
                    for (y, label) in branch.rows.into_iter().enumerate() {
                        let pad = width.saturating_sub(text::width(&label));
                        let row = if y == branch.entry {
                            let (left, right) = match (i, last) {
                                (0, true) => {
                                    (format!("{}{}", bx.h, bx.h), format!("{}{}", bx.h, bx.h))
                                }
                                (0, false) => (
                                    format!("{}{}", bx.tee_top, bx.h),
                                    format!("{}{}", bx.h, bx.tee_top),
                                ),
                                (_, true) => (
                                    format!("{}{}", bx.round_bl, bx.h),
                                    format!("{}{}", bx.h, bx.round_br),
                                ),
                                _ => (
                                    format!("{}{}", bx.tee_left, bx.h),
                                    format!("{}{}", bx.h, bx.tee_right),
                                ),
                            };
                            let left = if *separator == '/' && i > 0 {
                                if last {
                                    format!("{}/", bx.round_bl)
                                } else {
                                    format!("{}/", bx.tee_left)
                                }
                            } else {
                                left
                            };
                            format!("{left}{label}{}{right}", bx.h.repeat(pad))
                        } else {
                            let edge: &str =
                                if (i == 0 && y < branch.entry) || (last && y > branch.entry) {
                                    " "
                                } else {
                                    &bx.v
                                };
                            format!("{edge} {label}{} {edge}", " ".repeat(pad))
                        };
                        rows.push(row);
                    }
                }
                Some(Self {
                    width: width + 4,
                    entry,
                    rows,
                })
            }
            Expr::Repeat(part, repeat) => {
                let mut track = Self::render(part, budget.checked_sub(4)?, glyphs)?;
                if track.rows.len() > 94 {
                    return None;
                }
                let bounds = repeat.split_once('*');
                let optional =
                    repeat == "?" || bounds.is_some_and(|(min, _)| min.is_empty() || min == "0");
                let loops = repeat != "?" && !bounds.is_some_and(|(_, max)| max == "1");
                let width = track.width.max(text::width(repeat) + 2);
                if width + 4 > budget {
                    return None;
                }
                for (y, line) in track.rows.iter_mut().enumerate() {
                    let edge: &str = if y < track.entry && optional || y > track.entry && loops {
                        &bx.v
                    } else {
                        " "
                    };
                    let pad = width.saturating_sub(text::width(line));
                    *line = if y == track.entry {
                        let (left, right) = match (optional, loops) {
                            (true, true) => (
                                format!("{}{}", bx.cross, bx.h),
                                format!("{}{}", bx.h, bx.cross),
                            ),
                            (true, false) => (
                                format!("{}{}", bx.tee_bottom, bx.h),
                                format!("{}{}", bx.h, bx.tee_bottom),
                            ),
                            _ => (
                                format!("{}{}", bx.tee_top, bx.h),
                                format!("{}{}", bx.h, bx.tee_top),
                            ),
                        };
                        format!("{left}{line}{}{right}", bx.h.repeat(pad))
                    } else {
                        format!("{edge} {line}{} {edge}", " ".repeat(pad))
                    };
                }
                if optional {
                    let annotation = if loops { "" } else { repeat.as_str() };
                    track.rows.insert(
                        0,
                        format!(
                            "{}{}{annotation}{}{}{}",
                            bx.round_tl,
                            bx.h,
                            bx.h.repeat(width - text::width(annotation)),
                            bx.h,
                            bx.round_tr,
                        ),
                    );
                    track.entry += 1;
                }
                if loops {
                    track.rows.push(format!(
                        "{}{}{}{repeat}{}{}{}",
                        bx.round_bl,
                        bx.h,
                        glyphs.arrows.left,
                        bx.h.repeat(width - 1 - text::width(repeat)),
                        bx.h,
                        bx.round_br,
                    ));
                }
                track.width = width + 4;
                Some(track)
            }
            Expr::Prefix(_, _) | Expr::Except(_, _) => {
                let text = grammar_inline(expr, glyphs);
                let width = text::width(&text);
                (width <= budget).then_some(Self {
                    width,
                    entry: 0,
                    rows: vec![text],
                })
            }
        }
    }
}
