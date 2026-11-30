use std::collections::{HashMap, HashSet};

use crate::{
    text::{self, Span},
    theme::Role,
};

use super::{
    canvas::{Canvas, Shape, Stroke},
    clean_label,
    glyphs::DiagramGlyphs,
    valid_id,
};

type Row = Vec<Span>;
type Rows = Vec<Row>;
type Diagram = Result<Rows, String>;

const MAX_CARD_WIDTH: usize = 104;
const MAX_BLOCK_DEPTH: usize = 48;

pub(super) fn render(
    name: &str,
    header: &str,
    raw_lines: &[&str],
    _config: &HashMap<String, String>,
    limit: usize,
    glyphs: &DiagramGlyphs,
) -> Option<Diagram> {
    let name = name.to_ascii_lowercase();
    let width = limit.max(12);
    let res = match name.as_str() {
        "c4context" | "c4container" | "c4component" | "c4dynamic" | "c4deployment" => {
            c4(&name, raw_lines, width, glyphs)
        }
        "architecture-beta" | "architecture" => architecture(raw_lines, width, glyphs),
        "block" | "block-beta" => blocks(raw_lines, width, glyphs),
        "requirementdiagram" => requirements(header, raw_lines, width, glyphs),
        "eventmodeling" => events(raw_lines, width, glyphs),
        "wardley-beta" | "wardley" => wardley(raw_lines, width, glyphs),
        _ => return None,
    };
    Some(res.and_then(|rows| {
        if rows.is_empty() {
            Err(format!("empty {name} diagram"))
        } else {
            Ok(rows)
        }
    }))
}

/// Yield syntax positions outside quotes and nested (), [] and {}. The opening
/// delimiter itself is visible, so callers can find the start of an argument.
fn outside(input: &str) -> impl Iterator<Item = (usize, char)> + '_ {
    let mut quote = None;
    let mut escape = false;
    let mut depth = 0_usize;
    let mut previous = None::<char>;
    input.char_indices().filter(move |&(_, ch)| {
        let visible = quote.is_none() && depth == 0;
        if let Some(delimiter) = quote {
            if escape {
                escape = false;
            } else if ch == '\\' {
                escape = true;
            } else if ch == delimiter {
                quote = None;
            }
        } else {
            match ch {
                '"' | '`' => quote = Some(ch),
                '\'' if !previous.is_some_and(char::is_alphanumeric) => quote = Some(ch),
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
        previous = Some(ch);
        visible
    })
}

fn find(input: &str, needle: &str) -> Option<usize> {
    outside(input).find_map(|(at, _)| input[at..].starts_with(needle).then_some(at))
}

fn parts<'a, 'b>(input: &'a str, separators: &'b [char]) -> impl Iterator<Item = &'a str> {
    let mut start = 0;
    outside(input)
        .filter(move |(_, ch)| separators.contains(ch))
        .chain(std::iter::once((input.len(), '\0')))
        .map(move |(at, ch)| {
            let part = input[start..at].trim();
            start = at + ch.len_utf8();
            part
        })
}

fn comment(line: &str) -> &str {
    find(line, "%%").map_or(line, |at| &line[..at]).trim()
}

fn word(input: &str) -> (&str, &str) {
    let at = input.find(char::is_whitespace).unwrap_or(input.len());
    (&input[..at], input[at..].trim_start())
}

fn quoted_end(input: &str, quote: char) -> Option<usize> {
    let mut escaped = false;
    for (at, ch) in input.char_indices().skip(1) {
        if escaped {
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == quote {
            return Some(at + ch.len_utf8());
        }
    }
    None
}

fn enclosed(input: &str, open: char, close: char) -> Option<(&str, &str)> {
    let tail = input.strip_prefix(open)?;
    let end = outside(tail).find_map(|(at, ch)| (ch == close).then_some(at))?;
    Some((&tail[..end], &tail[end + close.len_utf8()..]))
}

fn label(source: &str) -> String {
    let source = source.trim();
    let source = source
        .strip_prefix('\'')
        .and_then(|inner| inner.strip_suffix('\''))
        .unwrap_or(source);
    clean_label(source)
        .replace("\\\"", "\"")
        .replace("\\'", "'")
}

fn single_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn keyword<'a>(input: &'a str, name: &str) -> Option<&'a str> {
    let (head, tail) = word(input);
    head.eq_ignore_ascii_case(name).then_some(tail)
}

fn title_line(input: &str) -> Option<String> {
    keyword(input, "title")
        .or_else(|| input.strip_prefix("title:"))
        .map(label)
}

fn styles(line: &str) -> bool {
    matches!(word(line).0, "style" | "classDef" | "class" | "linkStyle")
}

fn classless(source: &str) -> &str {
    find(source, ":::")
        .map_or(source, |at| &source[..at])
        .trim()
}

fn syntax(family: &str, input: &str) -> String {
    let single = input.split_whitespace().collect::<Vec<_>>().join(" ");
    format!(
        "{family}: invalid syntax near {}",
        text::clip(&single, 64)
    )
}

fn line_width(row: &Row) -> usize {
    row.iter().map(|span| text::width(&span.text)).sum()
}

fn emit(rows: &mut Rows, value: &str, role: Role, bold: bool, width: usize, glyphs: &DiagramGlyphs) {
    let safe = text::safe(value).replace('\t', " ");
    for line in safe.split('\n') {
        let line = line.trim_end();
        if text::width(line) <= width {
            push_text(rows, line.to_owned(), role, bold);
            continue;
        }
        let fallback = glyphs.punct.fallback_char.as_ref();
        let mut cells = text::glyphs(&[Span::new(line)], false);
        for glyph in &mut cells {
            if glyph.width() > width {
                glyph.text = fallback.into();
                glyph.set_width(1);
            }
        }
        for chunk in text::wrap(&cells, width) {
            let line = cells[chunk]
                .iter()
                .map(|g| g.text.as_str())
                .collect::<String>();
            push_text(rows, line.trim_end().to_owned(), role, bold);
        }
    }
}

fn push_text(rows: &mut Rows, value: String, role: Role, bold: bool) {
    if value.is_empty() {
        rows.push(Vec::new());
    } else {
        let mut span = Span::styled(value, role);
        span.style.bold = bold;
        rows.push(vec![span]);
    }
}

fn section(rows: &mut Rows, title: &str, width: usize, glyphs: &DiagramGlyphs) {
    if rows.last().is_some_and(|row| !row.is_empty()) {
        rows.push(Vec::new());
    }
    emit(rows, title, Role::Node, true, width, glyphs);
}

fn titled(mut rows: Rows, title: Option<&str>, width: usize, glyphs: &DiagramGlyphs) -> Rows {
    if let Some(title) = title.filter(|s| !s.is_empty()) {
        let mut result = Vec::new();
        section(&mut result, title, width, glyphs);
        if !rows.is_empty() {
            result.push(Vec::new());
        }
        result.append(&mut rows);
        return result;
    }
    rows
}

fn frame(content: Rows, width: usize, shape: Shape, glyphs: &DiagramGlyphs) -> Rows {
    let (tl, tr, bl, br, horizontal, vertical, _, _, _) = glyphs.box_draw.shape_borders(shape);
    let bar = horizontal.repeat(width - 2);
    let mut rows = vec![vec![Span::styled(format!("{tl}{bar}{tr}"), Role::Guide)]];
    for mut line in content {
        let pad = (width - 2).saturating_sub(line_width(&line).saturating_add(1));
        let mut row = vec![Span::styled(format!("{vertical} "), Role::Guide)];
        row.append(&mut line);
        row.push(Span::styled(
            format!("{}{vertical}", " ".repeat(pad)),
            Role::Guide,
        ));
        rows.push(row);
    }
    rows.push(vec![Span::styled(format!("{bl}{bar}{br}"), Role::Guide)]);
    rows
}

/// Compose independently wrapped cards at their assigned column offsets.
fn side_by_side(cards: Vec<(usize, Rows)>) -> Rows {
    let height = cards.iter().map(|(_, rows)| rows.len()).max().unwrap_or(0);
    let mut result = vec![Row::new(); height];
    let mut ends = vec![0; height];
    for (offset, rows) in cards {
        for (y, mut row) in rows.into_iter().enumerate() {
            if row.is_empty() {
                continue;
            }
            let result_row = &mut result[y];
            let pad = offset.saturating_sub(ends[y]);
            if pad > 0 {
                result_row.push(Span::new(" ".repeat(pad)));
            }
            ends[y] = offset + line_width(&row);
            result_row.append(&mut row);
        }
    }
    result
}

#[derive(Clone, Default)]
struct Card {
    title: String,
    details: Vec<(String, Role)>,
    shape: Shape,
}

impl Card {
    fn detail(&mut self, value: impl Into<String>, role: Role) {
        let value = value.into();
        if !value.trim().is_empty() {
            self.details.push((value, role));
        }
    }

    fn preferred_width(&self) -> usize {
        std::iter::once(self.title.as_str())
            .chain(self.details.iter().map(|(s, _)| s.as_str()))
            .flat_map(str::lines)
            .map(text::width)
            .max()
            .unwrap_or(0)
            .saturating_add(4)
            .clamp(12, 44)
    }

    fn body(&self, width: usize, glyphs: &DiagramGlyphs) -> Rows {
        let mut rows = Vec::new();
        emit(&mut rows, &self.title, Role::Node, true, width, glyphs);
        for (text, role) in &self.details {
            emit(&mut rows, text, *role, false, width, glyphs);
        }
        rows
    }

    fn draw(&self, width: usize, glyphs: &DiagramGlyphs) -> Rows {
        frame(self.body(width - 4, glyphs), width, self.shape, glyphs)
    }
}

struct Contained {
    id: String,
    parent: Option<String>,
    group: bool,
    card: Card,
}

struct Hierarchy {
    by_id: HashMap<String, usize>,
    children: Vec<Vec<usize>>,
}

impl Hierarchy {
    fn new(nodes: &[Contained]) -> Result<Self, String> {
        let mut by_id = HashMap::new();
        let root = nodes.len();
        let mut children = vec![Vec::new(); root + 1];
        for (index, node) in nodes.iter().enumerate() {
            if by_id.insert(node.id.clone(), index).is_some() {
                return Err(format!("duplicate diagram ID {}", node.id));
            }
        }
        for (index, node) in nodes.iter().enumerate() {
            let parent = if let Some(parent) = &node.parent {
                by_id
                    .get(parent)
                    .copied()
                    .filter(|&i| nodes[i].group)
                    .ok_or_else(|| format!("unknown group {parent}"))?
            } else {
                root
            };
            children[parent].push(index);
        }
        let mut pending = children[root].clone();
        let mut visited = 0;
        while let Some(index) = pending.pop() {
            visited += 1;
            pending.extend(&children[index]);
        }
        if visited != nodes.len() {
            return Err("cyclic diagram containment".into());
        }
        Ok(Self { by_id, children })
    }

    fn draw(
        &self,
        nodes: &[Contained],
        layout: &SiblingLayout,
        width: usize,
        glyphs: &DiagramGlyphs,
    ) -> Rows {
        self.draw_children(nodes, nodes.len(), layout, width.min(MAX_CARD_WIDTH), glyphs)
    }

    fn draw_children(
        &self,
        nodes: &[Contained],
        parent: usize,
        layout: &SiblingLayout,
        width: usize,
        glyphs: &DiagramGlyphs,
    ) -> Rows {
        let children = layout.order(&self.children[parent]);
        let mut rows = Vec::new();
        let mut pending = Vec::new();
        let mut packed_width = 0;
        let mut alignment = None;
        for index in children {
            let node = &nodes[index];
            let align = layout.row_group.get(&index).copied();
            if node.group {
                rows.extend(side_by_side(std::mem::take(&mut pending)));
                packed_width = 0;
                let mut content = node.card.body(width - 4, glyphs);
                if width >= 24 {
                    content.extend(self.draw_children(nodes, index, layout, width - 4, glyphs));
                } else {
                    content.extend(self.flat_children(nodes, index, width - 4, glyphs));
                }
                rows.extend(frame(content, width, node.card.shape, glyphs));
            } else {
                let width_for_card = layout
                    .column_width
                    .get(&index)
                    .copied()
                    .unwrap_or_else(|| node.card.preferred_width())
                    .min(width);
                let gap = usize::from(!pending.is_empty());
                let row_full = layout
                    .max_per_row
                    .is_some_and(|cap| cap > 0 && pending.len() >= cap);
                if row_full
                    || packed_width + gap + width_for_card > width
                    || (!layout.pack && (alignment != align || align.is_none()))
                {
                    rows.extend(side_by_side(std::mem::take(&mut pending)));
                    packed_width = 0;
                }
                let offset = packed_width + usize::from(!pending.is_empty());
                pending.push((offset, node.card.draw(width_for_card, glyphs)));
                packed_width = offset + width_for_card;
            }
            alignment = align;
        }
        rows.extend(side_by_side(pending));
        rows
    }

    fn flat_children(
        &self,
        nodes: &[Contained],
        parent: usize,
        width: usize,
        glyphs: &DiagramGlyphs,
    ) -> Rows {
        let mut pending: Vec<usize> = self.children[parent].iter().rev().copied().collect();
        let mut rows = Vec::new();
        while let Some(index) = pending.pop() {
            let node = &nodes[index];
            if let Some(parent) = &node.parent {
                emit(
                    &mut rows,
                    &format!("{} {parent}", glyphs.arrows.sub_right),
                    Role::Guide,
                    false,
                    width,
                    glyphs,
                );
            }
            rows.extend(node.card.body(width, glyphs));
            pending.extend(self.children[index].iter().rev().copied());
        }
        rows
    }
}

#[derive(Default)]
struct SiblingLayout {
    pack: bool,
    max_per_row: Option<usize>,
    row_group: HashMap<usize, usize>,
    column_width: HashMap<usize, usize>,
}

impl SiblingLayout {
    fn order(&self, children: &[usize]) -> Vec<usize> {
        if self.row_group.is_empty() {
            return children.to_vec();
        }
        let mut groups = HashMap::<_, Vec<_>>::new();
        for &index in children {
            let group = self.row_group.get(&index).copied().unwrap_or(index);
            groups.entry(group).or_default().push(index);
        }
        let mut ordered = Vec::with_capacity(children.len());
        for &index in children {
            let group = self.row_group.get(&index).copied().unwrap_or(index);
            if let Some(members) = groups.remove(&group) {
                ordered.extend(members);
            }
        }
        ordered
    }
}

#[derive(Clone, Copy, Default, Eq, PartialEq)]
enum RelArrow {
    #[default]
    Right,
    Left,
    Up,
    Down,
    Back,
    BiDir,
    SolidRight,
    SolidLeft,
    SolidLine,
    DashedRight,
    DashedLine,
    DoubleRight,
    DoubleLine,
    Dots,
    CircleBoth,
    CrossBoth,
    CircleLeft,
    CrossLeft,
    CircleRight,
    CrossRight,
    FlowRight,
    FlowLeft,
}

impl RelArrow {
    fn render(self, glyphs: &DiagramGlyphs) -> String {
        let bx = &glyphs.box_draw;
        let a = &glyphs.arrows;
        let u = &glyphs.uml;
        let d = &glyphs.punct.mid_dot;
        match self {
            Self::Right => a.right.to_string(),
            Self::Left => a.thin_left.to_string(),
            Self::Up => a.thin_up.to_string(),
            Self::Down => a.thin_down.to_string(),
            Self::Back => a.left.to_string(),
            Self::BiDir => a.bi_lr.to_string(),
            Self::SolidRight => format!("{}{}", bx.h, a.right),
            Self::SolidLeft => format!("{}{}", a.left, bx.h),
            Self::SolidLine => format!("{}{}", bx.h, bx.h),
            Self::DashedRight => format!("{}{}", bx.dash_h, a.right),
            Self::DashedLine => format!("{}{}", bx.dash_h, bx.dash_h),
            Self::DoubleRight => format!("{}{}", bx.dbl_h, a.right),
            Self::DoubleLine => format!("{}{}", bx.dbl_h, bx.dbl_h),
            Self::Dots => format!("{d}{d}{d}"),
            Self::CircleBoth => format!("{}{}{}", u.lollipop, bx.h, u.lollipop),
            Self::CrossBoth => format!("{}{}{}", u.cross, bx.h, u.cross),
            Self::CircleLeft => format!("{}{}", u.lollipop, bx.h),
            Self::CrossLeft => format!("{}{}", u.cross, bx.h),
            Self::CircleRight => format!("{}{}", bx.h, u.lollipop),
            Self::CrossRight => format!("{}{}", bx.h, u.cross),
            Self::FlowRight => a.double_right.to_string(),
            Self::FlowLeft => a.double_left.to_string(),
        }
    }
}

#[derive(Default)]
struct Relation {
    from: String,
    to: String,
    label: String,
    detail: String,
    arrow: RelArrow,
}

fn link_line(from: &str, arrow: &str, to: &str, label: &str) -> String {
    let (from, to, label) = (single_line(from), single_line(to), single_line(label));
    if label.is_empty() {
        format!("{from} {arrow} {to}")
    } else {
        format!("{from} {arrow} {to}: {label}")
    }
}

fn c4_args<'a>(input: &'a str, fields: &[&str]) -> Vec<&'a str> {
    let mut args = vec![""; fields.len()];
    let mut positional = 0;
    for arg in parts(input, &[',']) {
        if let Some(at) = find(arg, "=") {
            let name = arg[..at].trim().trim_start_matches('$');
            if let Some(slot) = fields.iter().position(|field| *field == name) {
                args[slot] = arg[at + 1..].trim();
            }
            continue;
        }
        while args.get(positional).is_some_and(|value| !value.is_empty()) {
            positional += 1;
        }
        if let Some(slot) = args.get_mut(positional) {
            *slot = arg;
            positional += 1;
        }
    }
    args
}

fn c4(name: &str, lines: &[&str], width: usize, glyphs: &DiagramGlyphs) -> Diagram {
    let source = lines
        .iter()
        .map(|line| comment(line))
        .collect::<Vec<_>>()
        .join("\n");
    let mut input = source.as_str();
    let mut title = None;
    let mut parents = Vec::<String>::new();
    let mut nodes = Vec::new();
    let mut relations = Vec::new();
    let mut shape_in_row: Option<usize> = None;
    let mid_sep = format!(" {} ", glyphs.punct.mid_dot);
    loop {
        input = input.trim_start_matches(|c: char| c.is_whitespace() || c == ';');
        if input.is_empty() {
            break;
        }
        if let Some(tail) = input.strip_prefix('}') {
            parents.pop().ok_or_else(|| "C4: unexpected }".to_owned())?;
            input = tail;
            continue;
        }
        let (line, next) = input.split_once('\n').unwrap_or((input, ""));
        if let Some(value) = title_line(line) {
            title = Some(value);
            input = next;
            continue;
        }
        let open = input.find('(').ok_or_else(|| syntax("C4", input))?;
        let macro_name = input[..open].trim();
        let (args, rest) = enclosed(&input[open..], '(', ')').ok_or_else(|| syntax("C4", input))?;
        input = rest.trim_start();
        if macro_name == "UpdateLayoutConfig" {
            let parsed = c4_args(args, &["c4ShapeInRow", "c4BoundaryInRow"]);
            if let Ok(n) = label(parsed[0]).trim().parse::<usize>()
                && n > 0
            {
                shape_in_row = Some(n);
            }
            continue;
        }
        if matches!(macro_name, "UpdateElementStyle" | "UpdateRelStyle") {
            continue;
        }
        let arrow = match macro_name {
            "BiRel" => Some(RelArrow::BiDir),
            "Rel_Back" => Some(RelArrow::Back),
            "Rel_U" | "Rel_Up" => Some(RelArrow::Up),
            "Rel_D" | "Rel_Down" => Some(RelArrow::Down),
            "Rel_L" | "Rel_Left" => Some(RelArrow::Left),
            "Rel" | "Rel_R" | "Rel_Right" | "RelIndex" => Some(RelArrow::Right),
            _ => None,
        };
        if let Some(arrow) = arrow {
            let indexed = macro_name == "RelIndex";
            let fields: &[&str] = if indexed {
                &[
                    "index", "from", "to", "label", "techn", "descr", "sprite", "tags", "link",
                ]
            } else {
                &[
                    "from", "to", "label", "techn", "descr", "sprite", "tags", "link",
                ]
            };
            let args = c4_args(args, fields);
            let get = |key: &str| {
                label(
                    fields
                        .iter()
                        .position(|&name| name == key)
                        .map_or("", |i| args[i]),
                )
            };
            let (mut from, mut to) = (get("from"), get("to"));
            if from.is_empty() || to.is_empty() {
                return Err(syntax("C4 relation", macro_name));
            }
            if arrow == RelArrow::Left {
                std::mem::swap(&mut from, &mut to);
            }
            let description = [
                get("label"),
                get("descr"),
                c4_metadata(
                    [
                        ("sprite", get("sprite")),
                        ("tags", get("tags")),
                        ("link", get("link")),
                    ],
                    &mid_sep,
                ),
            ]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(&mid_sep);
            relations.push((
                indexed,
                Relation {
                    from,
                    to,
                    label: description,
                    detail: get("techn"),
                    arrow,
                },
            ));
            continue;
        }
        let deployment = matches!(macro_name, "Deployment_Node" | "Node" | "Node_L" | "Node_R");
        let group = deployment
            || matches!(
                macro_name,
                "Boundary" | "Enterprise_Boundary" | "System_Boundary" | "Container_Boundary"
            );
        let base = macro_name.strip_suffix("_Ext").unwrap_or(macro_name);
        let technical = matches!(
            base,
            "Container"
                | "ContainerDb"
                | "ContainerQueue"
                | "Component"
                | "ComponentDb"
                | "ComponentQueue"
        );
        if !group && !technical && !matches!(base, "Person" | "System" | "SystemDb" | "SystemQueue")
        {
            return Err(syntax("C4 macro", macro_name));
        }
        let fields: &[&str] = match (macro_name, deployment, group, technical) {
            ("Boundary", _, _, _) => &["alias", "label", "type", "tags", "link", "descr"],
            (_, true, _, _) => &["alias", "label", "type", "descr", "sprite", "tags", "link"],
            (_, _, true, _) => &["alias", "label", "tags", "link", "descr", "type"],
            (_, _, _, true) => &["alias", "label", "techn", "descr", "sprite", "tags", "link"],
            _ => &["alias", "label", "descr", "sprite", "tags", "link"],
        };
        let args = c4_args(args, fields);
        let get = |key: &str| {
            label(
                fields
                    .iter()
                    .position(|&name| name == key)
                    .map_or("", |i| args[i]),
            )
        };
        let id = get("alias");
        if !valid_id(&id) {
            return Err(syntax("C4 alias", &id));
        }
        let mut card = Card {
            title: get("label"),
            shape: if group {
                Shape::DoubleSquare
            } else if base.ends_with("Db") {
                Shape::Cylinder
            } else {
                Shape::Round
            },
            ..Card::default()
        };
        if card.title.is_empty() {
            card.title.clone_from(&id);
        }
        card.detail(format!("<<{macro_name}>>"), Role::Muted);
        let technology = if group { get("type") } else { get("techn") };
        if !technology.is_empty() {
            card.detail(format!("[{technology}]"), Role::Code);
        }
        card.detail(get("descr"), Role::Text);
        card.detail(
            c4_metadata(
                [
                    ("sprite", get("sprite")),
                    ("tags", get("tags")),
                    ("link", get("link")),
                ],
                &mid_sep,
            ),
            Role::Muted,
        );
        nodes.push(Contained {
            id: id.clone(),
            parent: parents.last().cloned(),
            group,
            card,
        });
        if let Some(tail) = input.strip_prefix('{') {
            if !group {
                return Err(syntax("C4 boundary", macro_name));
            }
            parents.push(id);
            input = tail;
        }
    }
    if !parents.is_empty() {
        return Err("C4: unclosed boundary".into());
    }
    let compact_labels: Vec<_> = nodes
        .iter_mut()
        .map(|node| {
            let title = &node.card.title;
            let compact = title.len() > 256 || text::width(title) > 44;
            if compact && title != &node.id {
                node.card.detail(format!("Alias: {}", node.id), Role::Muted);
            }
            compact
        })
        .collect();
    let hierarchy = Hierarchy::new(&nodes)?;
    let layout = SiblingLayout {
        pack: true,
        max_per_row: shape_in_row,
        ..SiblingLayout::default()
    };
    let mut rows = hierarchy.draw(&nodes, &layout, width, glyphs);
    if !relations.is_empty() {
        section(&mut rows, "Relations", width, glyphs);
    }
    let h2 = format!("{}{}", glyphs.box_draw.h, glyphs.box_draw.h);
    for (index, (indexed, rel)) in relations.into_iter().enumerate() {
        let from = hierarchy
            .by_id
            .get(&rel.from)
            .filter(|&&i| !compact_labels[i])
            .map_or(rel.from.as_str(), |&i| &nodes[i].card.title);
        let to = hierarchy
            .by_id
            .get(&rel.to)
            .filter(|&&i| !compact_labels[i])
            .map_or(rel.to.as_str(), |&i| &nodes[i].card.title);
        let from = if indexed || name == "c4dynamic" {
            format!("{}. {from}", index + 1)
        } else {
            from.to_owned()
        };
        let rule = if rel.detail.is_empty() {
            h2.clone()
        } else {
            format!("{h2}[{}]{h2}", single_line(&rel.detail))
        };
        let head = rel.arrow.render(glyphs);
        let arrow = if matches!(rel.arrow, RelArrow::Back | RelArrow::Left) {
            format!("{head}{rule}")
        } else {
            format!("{rule}{head}")
        };
        emit(
            &mut rows,
            &link_line(&from, &arrow, to, &rel.label),
            Role::Edge,
            false,
            width,
            glyphs,
        );
    }
    Ok(titled(rows, title.as_deref(), width, glyphs))
}

fn c4_metadata(fields: [(&str, String); 3], sep: &str) -> String {
    fields
        .into_iter()
        .filter(|(_, value)| !value.is_empty())
        .map(|(key, value)| format!("{key}: {value}"))
        .collect::<Vec<_>>()
        .join(sep)
}

fn arch_badge(icon: &str, glyphs: &DiagramGlyphs) -> String {
    let b = &glyphs.badges;
    match icon.trim() {
        "" => String::new(),
        "cloud" => b.cloud.to_string(),
        "database" => b.database.to_string(),
        "disk" => b.disk.to_string(),
        "internet" => b.internet.to_string(),
        "server" => b.server.to_string(),
        other => format!("[{other}]"),
    }
}

fn arch_node(kind: &str, input: &str, glyphs: &DiagramGlyphs) -> Option<Contained> {
    let id_end = input
        .find(|ch: char| ch.is_whitespace() || matches!(ch, '(' | '['))
        .unwrap_or(input.len());
    let id = &input[..id_end];
    if !valid_id(id) {
        return None;
    }
    let mut tail = input[id_end..].trim_start();
    let mut icon = "";
    let mut title = label(id);
    if let Some((value, rest)) = enclosed(tail, '(', ')') {
        icon = value;
        tail = rest.trim_start();
    }
    if let Some((value, rest)) = enclosed(tail, '[', ']') {
        // Accept both bracket forms used in architecture examples and notation.
        title = label(
            value
                .strip_prefix('[')
                .and_then(|s| s.strip_suffix(']'))
                .unwrap_or(value),
        );
        tail = rest.trim_start();
    }
    let parent = if tail.is_empty() {
        None
    } else {
        let parent = keyword(tail, "in")?;
        if !valid_id(parent) {
            return None;
        }
        Some(parent.to_owned())
    };
    let group = kind == "group";
    let distinct_title = title != id;
    let badge = if kind == "junction" {
        glyphs.markers.anchor.to_string()
    } else {
        arch_badge(icon, glyphs)
    };
    if !badge.is_empty() {
        title = format!("{badge} {title}");
    }
    let shape = if group {
        Shape::DoubleSquare
    } else {
        Shape::Round
    };
    let mut card = Card {
        title,
        shape,
        ..Card::default()
    };
    if distinct_title {
        card.detail(id, Role::Muted);
    }
    Some(Contained {
        id: id.to_owned(),
        parent,
        group,
        card,
    })
}

fn arch_endpoint(input: &str) -> Option<(&str, bool)> {
    let input = input.trim();
    let id = input.strip_suffix("{group}").map(str::trim_end);
    let raw = id.unwrap_or(input);
    valid_id(raw).then_some((raw, id.is_some()))
}

#[derive(Clone, Copy)]
struct Port<'a> {
    id: &'a str,
    port: &'a str,
    boundary: bool,
}

fn arch_link(line: &str) -> Option<(Port<'_>, RelArrow, Port<'_>)> {
    let (at, op, arrow) = outside(line).find_map(|(at, _)| {
        [
            ("<-->", RelArrow::BiDir),
            ("-->", RelArrow::SolidRight),
            ("<--", RelArrow::SolidLeft),
            ("--", RelArrow::SolidLine),
        ]
        .into_iter()
        .find(|(op, _)| line[at..].starts_with(op))
        .map(|(op, arrow)| (at, op, arrow))
    })?;
    let (left, left_port) = line[..at].rsplit_once(':')?;
    let (right_port, right) = line[at + op.len()..].split_once(':')?;
    let (left_port, right_port) = (left_port.trim(), right_port.trim());
    let valid_port = |port| matches!(port, "T" | "B" | "L" | "R");
    if !valid_port(left_port) || !valid_port(right_port) {
        return None;
    }
    let (left, left_boundary) = arch_endpoint(left)?;
    let (right, right_boundary) = arch_endpoint(right)?;
    Some((
        Port {
            id: left,
            port: left_port,
            boundary: left_boundary,
        },
        arrow,
        Port {
            id: right,
            port: right_port,
            boundary: right_boundary,
        },
    ))
}

fn alignment_root(groups: &mut [usize], mut index: usize) -> usize {
    while groups[index] != index {
        groups[index] = groups[groups[index]];
        index = groups[index];
    }
    index
}

fn architecture(lines: &[&str], width: usize, glyphs: &DiagramGlyphs) -> Diagram {
    let mut nodes = Vec::new();
    let mut links = Vec::new();
    let mut alignments = Vec::new();
    let mut title = None;
    for line in lines.iter().flat_map(|line| parts(comment(line), &[';'])) {
        let (kind, rest) = word(line);
        match kind {
            "" => (),
            "group" | "service" | "junction" => {
                nodes.push(
                    arch_node(kind, rest, glyphs).ok_or_else(|| syntax("architecture", line))?,
                );
            }
            "align" => {
                let (axis, entries) = word(rest);
                let ids: Vec<_> = entries.split_whitespace().collect();
                if !matches!(axis, "row" | "column") || ids.len() < 2 {
                    return Err(syntax("architecture alignment", line));
                }
                alignments.push((axis, ids));
            }
            _ if title_line(line).is_some() => title = title_line(line),
            _ => links.push(arch_link(line).ok_or_else(|| syntax("architecture", line))?),
        }
    }
    let hierarchy = Hierarchy::new(&nodes)?;
    let mut layout = SiblingLayout::default();
    if !alignments.is_empty() {
        let mut row_groups: Vec<_> = (0..nodes.len()).collect();
        let mut column_groups = row_groups.clone();
        for (axis, ids) in &alignments {
            let groups = if *axis == "row" {
                &mut row_groups
            } else {
                &mut column_groups
            };
            let mut members = ids.iter().map(|id| {
                hierarchy
                    .by_id
                    .get(*id)
                    .copied()
                    .ok_or_else(|| format!("architecture: unknown alignment ID {id}"))
            });
            if let Some(first) = members.next() {
                let first = alignment_root(groups, first?);
                for index in members {
                    let root = alignment_root(groups, index?);
                    groups[root] = first;
                }
            }
        }
        let mut column_widths = vec![0; nodes.len()];
        for (index, node) in nodes.iter().enumerate() {
            layout
                .row_group
                .insert(index, alignment_root(&mut row_groups, index));
            let root = alignment_root(&mut column_groups, index);
            column_widths[root] = column_widths[root].max(node.card.preferred_width());
        }
        for index in 0..nodes.len() {
            let root = alignment_root(&mut column_groups, index);
            layout.column_width.insert(index, column_widths[root]);
        }
    }

    let mut rows = hierarchy.draw(&nodes, &layout, width, glyphs);
    if !links.is_empty() {
        section(&mut rows, "Connections", width, glyphs);
    }
    for (left, arrow, right) in links {
        let endpoint = |port: Port<'_>| -> Result<String, String> {
            let index = hierarchy
                .by_id
                .get(port.id)
                .copied()
                .filter(|&i| !nodes[i].group)
                .ok_or_else(|| format!("architecture: unknown service or junction {}", port.id))?;
            if port.boundary && nodes[index].parent.is_none() {
                return Err(format!("architecture: {} has no owning group", port.id));
            }
            Ok(if port.boundary {
                format!("{}{{group}}:{}", port.id, port.port)
            } else {
                format!("{}:{}", port.id, port.port)
            })
        };
        let arrow = arrow.render(glyphs);
        emit(
            &mut rows,
            &link_line(&endpoint(left)?, &arrow, &endpoint(right)?, ""),
            Role::Edge,
            false,
            width,
            glyphs,
        );
    }
    if !alignments.is_empty() {
        section(&mut rows, "Alignments", width, glyphs);
        for (axis, ids) in alignments {
            emit(
                &mut rows,
                &format!("{axis}: {}", ids.join(", ")),
                Role::Muted,
                false,
                width,
                glyphs,
            );
        }
    }
    Ok(titled(rows, title.as_deref(), width, glyphs))
}

const REQ_FIELDS: &[&str] = &["id", "text", "risk", "verifymethod", "type", "docref"];

fn requirement_fields(input: &str) -> Vec<(&'static str, String)> {
    let offsets: Vec<_> = outside(input)
        .filter(|&(at, _)| {
            input[..at]
                .chars()
                .next_back()
                .is_none_or(|c| c.is_whitespace() || matches!(c, ',' | ';'))
        })
        .filter_map(|(at, _)| {
            let tail = &input[at..];
            REQ_FIELDS.iter().find_map(|&field| {
                let head = tail.get(..field.len())?;
                if !head.eq_ignore_ascii_case(field) {
                    return None;
                }
                let value = tail[field.len()..].trim_start().strip_prefix(':')?;
                Some((field, at, input.len() - value.len()))
            })
        })
        .collect();
    offsets
        .iter()
        .enumerate()
        .map(|(i, &(key, _, from))| {
            let end = offsets.get(i + 1).map_or(input.len(), |&(_, at, _)| at);
            (
                key,
                label(
                    input[from..end]
                        .trim_end_matches(|c: char| c.is_whitespace() || matches!(c, ',' | ';')),
                ),
            )
        })
        .collect()
}

fn requirement_type(name: &str) -> Option<&'static str> {
    match name.to_ascii_lowercase().as_str() {
        "requirement" => Some("requirement"),
        "functionalrequirement" => Some("functionalRequirement"),
        "interfacerequirement" => Some("interfaceRequirement"),
        "performancerequirement" => Some("performanceRequirement"),
        "physicalrequirement" => Some("physicalRequirement"),
        "designconstraint" => Some("designConstraint"),
        "element" => Some("element"),
        _ => None,
    }
}

fn requirement_relation(input: &str) -> Option<Relation> {
    const TYPES: &[&str] = &[
        "contains",
        "copies",
        "derives",
        "satisfies",
        "verifies",
        "refines",
        "traces",
    ];
    for (at, ch) in outside(input) {
        let (op, end, reversed) = match ch {
            '<' if input[at..].starts_with("<-") => ("<-", "-", true),
            '-' => ("-", "->", false),
            _ => continue,
        };
        let tail = input[at + op.len()..].trim_start();
        let Some((kind, right)) = TYPES.iter().find_map(|&kind| {
            let rest = tail.strip_prefix(kind)?.trim_start().strip_prefix(end)?;
            Some((kind, rest))
        }) else {
            continue;
        };
        let left = label(classless(&input[..at]));
        let right = label(classless(right));
        if !left.is_empty() && !right.is_empty() {
            let (from, to) = if reversed {
                (right, left)
            } else {
                (left, right)
            };
            return Some(Relation {
                from,
                to,
                label: kind.into(),
                ..Relation::default()
            });
        }
    }
    None
}

fn requirements(header: &str, lines: &[&str], width: usize, glyphs: &DiagramGlyphs) -> Diagram {
    let source = lines
        .iter()
        .map(|line| comment(line))
        .collect::<Vec<_>>()
        .join("\n");
    let mut input = source.as_str();
    let mut cards = Vec::new();
    let mut relations = Vec::new();
    let mut title = None;
    let mut direction = word(header).1;
    loop {
        input = input.trim_start_matches(|c: char| c.is_whitespace() || c == ';');
        if input.is_empty() {
            break;
        }
        let line = parts(input, &['\n', ';']).next().unwrap_or("");
        let (kind, rest) = word(line);
        let after_line = input[line.len()..].trim_start();
        if let Some(kind) = requirement_type(kind)
            && (find(line, "{").is_some() || after_line.starts_with('{'))
        {
            let at = find(input, "{").ok_or_else(|| syntax("requirementDiagram", input))?;
            let name = label(classless(word(&input[..at]).1));
            if name.is_empty() {
                return Err(syntax("requirementDiagram", input));
            }
            let (fields, tail) = enclosed(&input[at..], '{', '}')
                .ok_or_else(|| syntax("requirementDiagram", input))?;
            let mut card = Card {
                title: name,
                shape: Shape::Square,
                ..Card::default()
            };
            card.detail(format!("<<{kind}>>"), Role::Muted);
            for (key, value) in requirement_fields(fields) {
                match key {
                    "risk" => card.detail(
                        format!("[{} risk]", value.to_uppercase()),
                        Role::Callout(u8::from(value.eq_ignore_ascii_case("high"))),
                    ),
                    "text" => card.detail(value, Role::Text),
                    "verifymethod" => card.detail(format!("Verify: {value}"), Role::Code),
                    _ => card.detail(format!("{key}: {value}"), Role::Code),
                }
            }
            cards.push(card);
            let next = tail.trim_start_matches([' ', '\t']);
            input = if let Some(class) = next.strip_prefix(":::") {
                let class = class.trim_start_matches([' ', '\t']);
                let end = class
                    .find(|c: char| c.is_whitespace() || c == ';')
                    .unwrap_or(class.len());
                &class[end..]
            } else {
                tail
            };
        } else {
            // The statement may start after spaces that `parts` trims.
            let end = outside(input)
                .find_map(|(at, c)| matches!(c, '\n' | ';').then_some(at))
                .unwrap_or(input.len());
            input = &input[end..];
            if kind == "direction" {
                direction = rest;
            } else if let Some(value) = title_line(line) {
                title = Some(value);
            } else if !styles(line) {
                relations.push(
                    requirement_relation(line).ok_or_else(|| syntax("requirementDiagram", line))?,
                );
            }
        }
    }

    let mut rows = Vec::new();
    if matches!(direction, "BT" | "RL") {
        cards.reverse();
    }
    let mut pending = Vec::new();
    let mut offset = 0;
    for card in cards {
        let card_width = card.preferred_width().min(width);
        if !matches!(direction, "LR" | "RL") || offset + card_width > width {
            rows.extend(side_by_side(std::mem::take(&mut pending)));
            offset = 0;
        }
        pending.push((offset, card.draw(card_width, glyphs)));
        offset += card_width + 1;
    }
    rows.extend(side_by_side(pending));
    if !relations.is_empty() {
        section(&mut rows, "Traceability Matrix", width, glyphs);
    }
    let h = &glyphs.box_draw.h;
    let r = &glyphs.arrows.right;
    for rel in relations {
        let arrow = format!("{h}[{}]{h}{r}", rel.label);
        emit(
            &mut rows,
            &link_line(&rel.from, &arrow, &rel.to, ""),
            Role::Edge,
            false,
            width,
            glyphs,
        );
    }
    Ok(titled(rows, title.as_deref(), width, glyphs))
}

#[derive(Default)]
struct BlockGrid {
    columns: Option<usize>,
    items: Vec<Block>,
}

struct Block {
    id: String,
    span: usize,
    card: Card,
    content: Option<BlockGrid>,
    gap: bool,
    explicit_label: bool,
}

fn positive_size(raw: &str) -> Option<usize> {
    raw.trim().parse::<usize>().ok().filter(|&n| n > 0)
}

fn block_spec(input: &str, glyphs: &DiagramGlyphs) -> Option<Block> {
    let (input, class_span) = if let Some(at) = find(input, ":::") {
        let span = input[at + 3..]
            .rsplit_once(':')
            .and_then(|(_, n)| positive_size(n));
        (input[..at].trim_end(), span)
    } else {
        (input, None)
    };
    let at = input
        .find(|c: char| matches!(c, '[' | '(' | '{' | '>' | '<' | ':'))
        .unwrap_or(input.len());
    let id = &input[..at];
    if !valid_id(id) {
        return None;
    }
    let mut tail = &input[at..];
    let mut shape = Shape::Square;
    let mut title = label(id);
    let mut directions = String::new();
    let explicit_label = !tail.is_empty() && !tail.starts_with(':');

    if let Some(arrow) = tail.strip_prefix('<') {
        let (value, rest) = enclosed(arrow, '[', ']')?;
        let (dirs, rest) = enclosed(rest.trim_start().strip_prefix('>')?.trim_start(), '(', ')')?;
        title = label(value);
        let a = &glyphs.arrows;
        for dir in dirs.split(',').map(str::trim) {
            let glyph: &str = match dir {
                "right" => &a.thin_right,
                "left" => &a.thin_left,
                "up" => &a.thin_up,
                "down" => &a.thin_down,
                "x" => &a.bi_lr,
                "y" => &a.bi_ud,
                _ => return None,
            };
            if !directions.is_empty() {
                directions.push(' ');
            }
            directions.push_str(glyph);
        }
        if title.trim().is_empty() {
            title = std::mem::take(&mut directions);
        }
        shape = Shape::Asymmetric;
        tail = rest.trim_start();
    } else if explicit_label {
        let legacy = [
            ("(((", ")))", Shape::Round),
            ("((", "))", Shape::Round),
            ("([", "])", Shape::Round),
            ("[[", "]]", Shape::DoubleSquare),
            ("[(", ")]", Shape::Cylinder),
            ("{{", "}}", Shape::Hexagon),
            ("[/", "/]", Shape::Asymmetric),
            ("[/", "\\]", Shape::Asymmetric),
            ("[\\", "/]", Shape::Asymmetric),
            ("[\\", "\\]", Shape::Asymmetric),
            ("[", "]", Shape::Square),
            ("(", ")", Shape::Round),
            ("{", "}", Shape::Diamond),
            (">", "]", Shape::Asymmetric),
        ];
        let (value, rest, found_shape) = legacy.into_iter().find_map(|(open, close, shape)| {
            let inner = tail.strip_prefix(open)?;
            let close_at = find(inner, close)?;
            let after = inner[close_at + close.len()..].trim_start();
            if !after.is_empty() && !after.starts_with(':') {
                return None;
            }
            Some((&inner[..close_at], after, shape))
        })?;
        title = label(value);
        tail = rest;
        shape = found_shape;
    }
    let span = if tail.is_empty() {
        class_span.unwrap_or(1)
    } else {
        positive_size(tail.strip_prefix(':')?)?
    };
    let mut card = Card {
        title,
        shape,
        ..Card::default()
    };
    card.detail(directions, Role::Edge);
    Some(Block {
        id: id.into(),
        span,
        card,
        content: None,
        gap: id == "space" && !explicit_label,
        explicit_label,
    })
}

fn block_group(token: &str, ordinal: usize, glyphs: &DiagramGlyphs) -> Option<Block> {
    let group = if classless(token) == "block" {
        None
    } else {
        Some(token.strip_prefix("block:")?)
    };
    let mut block = match group {
        Some(value) if !value.starts_with(':') => block_spec(value, glyphs)?,
        value => {
            let span = value.map_or(Some(1), |value| positive_size(value.strip_prefix(':')?))?;
            Block {
                id: format!("#block{ordinal}"),
                span,
                card: Card {
                    title: format!("Block {ordinal}"),
                    ..Card::default()
                },
                content: None,
                gap: false,
                explicit_label: true,
            }
        }
    };
    block.gap = false;
    block.card.shape = Shape::DoubleSquare;
    block.content = Some(BlockGrid::default());
    Some(block)
}

fn block_operator(input: &str, leading_marker: bool) -> Option<(usize, RelArrow)> {
    if input.starts_with("~~~") {
        return Some((
            input.bytes().take_while(|&ch| ch == b'~').count(),
            RelArrow::Dots,
        ));
    }
    let bytes = input.as_bytes();
    let left = *bytes.first()?;
    let has_left = left == b'<' || (leading_marker && matches!(left, b'o' | b'x'));
    let start = usize::from(has_left);
    let body = &bytes[start..];
    let (length, pattern) = match body {
        [b'-', b'.', ..] | [b'.', ..] => {
            let dash = usize::from(body[0] == b'-');
            let dots = body[dash..].iter().take_while(|&&ch| ch == b'.').count();
            let end = dash + dots;
            if body.get(end) != Some(&b'-') {
                return None;
            }
            (end + 1, b'.')
        }
        [line @ (b'-' | b'='), ..] => {
            let run = body.iter().take_while(|&ch| ch == line).count();
            if run < 2 {
                return None;
            }
            (run, *line)
        }
        _ => return None,
    };
    let right = body
        .get(length)
        .copied()
        .filter(|ch| matches!(ch, b'>' | b'o' | b'x'));
    if pattern != b'.' && length < 3 && !has_left && right.is_none() {
        return None;
    }
    let end = start + length + usize::from(right.is_some());
    let arrow = match (has_left.then_some(left), right) {
        (Some(b'<'), Some(b'>')) => RelArrow::BiDir,
        (Some(b'<'), _) => RelArrow::SolidLeft,
        (Some(b'o'), Some(b'o')) => RelArrow::CircleBoth,
        (Some(b'x'), Some(b'x')) => RelArrow::CrossBoth,
        (Some(b'o'), None) => RelArrow::CircleLeft,
        (Some(b'x'), None) => RelArrow::CrossLeft,
        (_, Some(b'o')) => RelArrow::CircleRight,
        (_, Some(b'x')) => RelArrow::CrossRight,
        (_, Some(b'>')) => match pattern {
            b'.' => RelArrow::DashedRight,
            b'=' => RelArrow::DoubleRight,
            _ => RelArrow::SolidRight,
        },
        _ => match pattern {
            b'.' => RelArrow::DashedLine,
            b'=' => RelArrow::DoubleLine,
            _ => RelArrow::SolidLine,
        },
    };
    Some((end, arrow))
}

fn block_connector(line: &str) -> Option<(usize, usize, RelArrow, String)> {
    for (at, _) in outside(line) {
        let input = &line[at..];
        let leading_marker = line[..at].ends_with(char::is_whitespace);
        if let Some((length, arrow)) = block_operator(input, leading_marker) {
            let end = at + length;
            let tail = line[end..].trim_start();
            if let Some(rest) = tail.strip_prefix('|') {
                let close = find(rest, "|")?;
                return Some((
                    at,
                    line.len() - rest.len() + close + 1,
                    arrow,
                    label(&rest[..close]),
                ));
            }
            return Some((at, end, arrow, String::new()));
        }
        if let Some(tail) = input
            .strip_prefix("--")
            .or_else(|| input.strip_prefix("-."))
            .or_else(|| input.strip_prefix("=="))
        {
            let (close, length, arrow) = outside(tail).find_map(|(at, _)| {
                let (length, arrow) =
                    block_operator(&tail[at..], tail[..at].ends_with(char::is_whitespace))?;
                Some((at, length, arrow))
            })?;
            let value = tail[..close].trim();
            if !value.is_empty() {
                return Some((at, at + 2 + close + length, arrow, label(value)));
            }
        }
    }
    None
}

fn block_link(
    line: &str,
    links: &mut Vec<Relation>,
    grid: &mut BlockGrid,
    glyphs: &DiagramGlyphs,
) -> Result<bool, String> {
    let Some((at, end, arrow, value)) = block_connector(line) else {
        return Ok(false);
    };
    let mut read = |source: &str| -> Result<String, String> {
        let node = block_spec(source.trim(), glyphs).ok_or_else(|| syntax("block link", line))?;
        let id = node.id.clone();
        grid.items.push(node);
        Ok(id)
    };
    let mut from = read(&line[..at])?;
    let mut rest = &line[end..];
    let mut connector = (arrow, value);
    loop {
        let next = block_connector(rest);
        let end = next.as_ref().map_or(rest.len(), |&(at, _, _, _)| at);
        let to = read(&rest[..end])?;
        let (arrow, label) = connector;
        links.push(Relation {
            from,
            to: to.clone(),
            label,
            arrow,
            ..Relation::default()
        });
        let Some((_, end, arrow, label)) = next else {
            break;
        };
        from = to;
        rest = &rest[end..];
        connector = (arrow, label);
    }
    Ok(true)
}

fn block_token_positions(input: &str) -> Vec<&str> {
    outside(input)
        .filter(|&(_, c)| c.is_whitespace())
        .chain(std::iter::once((input.len(), '\0')))
        .scan(0, |start, (at, c)| {
            let token = &input[*start..at];
            *start = at + c.len_utf8();
            Some(token)
        })
        .filter(|token| !token.is_empty())
        .collect()
}

fn blocks(lines: &[&str], width: usize, glyphs: &DiagramGlyphs) -> Diagram {
    let mut root = BlockGrid::default();
    let mut groups = Vec::<Block>::new();
    let mut group_count = 0;
    let mut links = Vec::new();
    let mut group_ids = HashSet::new();
    let mut title = None;
    for line in lines.iter().flat_map(|line| parts(comment(line), &[';'])) {
        if line.is_empty() || styles(line) {
            continue;
        }
        if let Some(value) = title_line(line) {
            title = Some(value);
            continue;
        }
        if block_link(line, &mut links, active_grid(&mut root, &mut groups), glyphs)? {
            continue;
        }
        let mut tokens = block_token_positions(line).into_iter();
        while let Some(token) = tokens.next() {
            match token {
                "columns" => {
                    let count = tokens.next().ok_or_else(|| syntax("block columns", line))?;
                    active_grid(&mut root, &mut groups).columns = if count == "auto" {
                        None
                    } else {
                        Some(positive_size(count).ok_or_else(|| syntax("block columns", count))?)
                    };
                }
                "end" => {
                    let group = groups.pop().ok_or_else(|| syntax("block", "end"))?;
                    active_grid(&mut root, &mut groups).items.push(group);
                }
                _ if classless(token) == "block" || token.starts_with("block:") => {
                    if groups.len() >= MAX_BLOCK_DEPTH {
                        return Err("block: too many nested groups".into());
                    }
                    group_count += 1;
                    let group = block_group(token, group_count, glyphs)
                        .ok_or_else(|| syntax("block group", token))?;
                    if !group_ids.insert(group.id.clone()) {
                        return Err(format!("block: duplicate group {}", group.id));
                    }
                    groups.push(group);
                }
                _ if token.starts_with(":::") => (),
                _ => {
                    let block = block_spec(token, glyphs).ok_or_else(|| syntax("block", token))?;
                    active_grid(&mut root, &mut groups).items.push(block);
                }
            }
        }
    }
    if !groups.is_empty() {
        return Err("block: unclosed group".into());
    }
    let mut labels = HashMap::new();
    collect_block_labels(&root, &mut labels);
    normalize_blocks(&mut root, &group_ids, &mut HashSet::new(), &labels);
    let mut rows = draw_block_grid(&root, width.min(MAX_CARD_WIDTH), glyphs)
        .unwrap_or_else(|| stacked_blocks(&root, width.min(MAX_CARD_WIDTH), glyphs));
    if !links.is_empty() {
        section(&mut rows, "Links", width, glyphs);
    }
    for link in links {
        let arrow = link.arrow.render(glyphs);
        emit(
            &mut rows,
            &link_line(&link.from, &arrow, &link.to, &link.label),
            Role::Edge,
            false,
            width,
            glyphs,
        );
    }
    Ok(titled(rows, title.as_deref(), width, glyphs))
}

fn active_grid<'a>(root: &'a mut BlockGrid, groups: &'a mut [Block]) -> &'a mut BlockGrid {
    groups
        .last_mut()
        .and_then(|block| block.content.as_mut())
        .unwrap_or(root)
}

fn collect_block_labels(grid: &BlockGrid, labels: &mut HashMap<String, Card>) {
    for item in &grid.items {
        if let Some(child) = &item.content {
            collect_block_labels(child, labels);
        } else if item.explicit_label {
            labels.insert(item.id.clone(), item.card.clone());
        }
    }
}

fn normalize_blocks(
    grid: &mut BlockGrid,
    groups: &HashSet<String>,
    declared: &mut HashSet<String>,
    labels: &HashMap<String, Card>,
) {
    grid.items.retain_mut(|item| {
        if item.gap {
            return true;
        }
        if let Some(child) = &mut item.content {
            normalize_blocks(child, groups, declared, labels);
        } else {
            if groups.contains(&item.id) || !declared.insert(item.id.clone()) {
                return false;
            }
            if let Some(card) = labels.get(&item.id) {
                item.card.clone_from(card);
            }
        }
        true
    });
}

impl BlockGrid {
    fn columns(&self) -> usize {
        let largest = self
            .items
            .iter()
            .filter(|b| !b.gap)
            .map(|b| b.span)
            .max()
            .unwrap_or(1);
        self.columns
            .unwrap_or_else(|| {
                self.items
                    .iter()
                    .fold(0_usize, |sum, b| sum.saturating_add(b.span))
            })
            .max(largest)
    }

    fn positions(&self) -> impl Iterator<Item = (usize, usize, &Block)> {
        let columns = self.columns();
        let (mut row, mut col) = (0_usize, 0_usize);
        self.items.iter().map(move |block| {
            if col == columns || (!block.gap && block.span > columns - col) {
                row = row.saturating_add(1);
                col = 0;
            }
            let position = (row, col, block);
            let remaining = columns - col;
            if block.span > remaining {
                // Spaces occupy consecutive slots, including across row boundaries.
                let following = block.span - remaining - 1;
                row = row.saturating_add(1 + following / columns);
                col = 1 + following % columns;
            } else {
                col += block.span;
            }
            position
        })
    }
}

fn minimum_block_tracks(grid: &BlockGrid, width: usize) -> Option<Vec<usize>> {
    const MIN_TRACK: usize = 6;
    let columns = grid.columns();
    if columns > (width + 1) / (MIN_TRACK + 1) {
        return None;
    }
    // Each composite constrains the distance between the start and end of its
    // span. Solve the lower bounds from left to right before assigning extra space.
    let mut spans = vec![Vec::new(); columns];
    for (_, col, block) in grid.positions() {
        if let Some(child) = &block.content
            && !child.items.is_empty()
        {
            let tracks = minimum_block_tracks(child, width.saturating_sub(4))?;
            let inner = tracks.iter().sum::<usize>() + tracks.len() - 1;
            spans[col].push((col + block.span, inner + 5));
        }
    }
    let mut offsets = vec![0; columns + 1];
    for (col, spans) in spans.into_iter().enumerate() {
        offsets[col + 1] = offsets[col + 1].max(offsets[col] + MIN_TRACK + 1);
        for (end, minimum) in spans {
            offsets[end] = offsets[end].max(offsets[col] + minimum);
        }
    }
    if offsets[columns] > width + 1 {
        return None;
    }
    Some(
        offsets
            .windows(2)
            .map(|pair| pair[1] - pair[0] - 1)
            .collect(),
    )
}

fn block_preferred_width(block: &Block, max_w: usize) -> usize {
    let base = block.card.preferred_width().min(28);
    let Some(child) = &block.content else {
        return base;
    };
    if child.items.is_empty() {
        return base;
    }
    let child_cols = child.columns();
    let mut col_prefs = vec![6_usize; child_cols];
    for (_, c, item) in child.positions() {
        if item.gap {
            continue;
        }
        let w = block_preferred_width(item, max_w.saturating_sub(4));
        let assigned = col_prefs[c..c + item.span].iter().sum::<usize>() + item.span - 1;
        let deficit = w.saturating_sub(assigned);
        for i in 0..deficit {
            col_prefs[c + i % item.span] += 1;
        }
    }
    let inner = col_prefs.iter().sum::<usize>() + child_cols.saturating_sub(1);
    base.max(inner + 4).min(max_w)
}

fn draw_block_grid(grid: &BlockGrid, width: usize, glyphs: &DiagramGlyphs) -> Option<Rows> {
    let mut tracks = minimum_block_tracks(grid, width)?;
    let columns = tracks.len();
    let mut available = width - (tracks.iter().sum::<usize>() + columns - 1);
    let mut preferred = tracks.clone();
    let positions: Vec<_> = grid.positions().collect();
    if positions.last().is_some_and(|&(row, _, _)| row >= 600) {
        return None;
    }
    for &(_, col, block) in &positions {
        if block.gap {
            continue;
        }
        let desired = block_preferred_width(block, width);
        let assigned = preferred[col..col + block.span].iter().sum::<usize>() + block.span - 1;
        let deficit = desired.saturating_sub(assigned);
        for i in 0..deficit {
            preferred[col + i % block.span] += 1;
        }
    }
    while available > 0 {
        let before = available;
        for (track, desired) in tracks.iter_mut().zip(&preferred) {
            if *track < *desired {
                *track += 1;
                available -= 1;
                if available == 0 {
                    break;
                }
            }
        }
        if available == before {
            break;
        }
    }
    let mut offsets = Vec::with_capacity(columns + 1);
    offsets.push(0);
    for track in tracks {
        offsets.push(offsets.last().copied().unwrap_or(0) + track + 1);
    }

    let mut rows = Vec::new();
    let mut band = Vec::new();
    let mut current_row = 0;
    for (row, col, block) in positions {
        if row != current_row {
            finish_block_row(&mut rows, std::mem::take(&mut band));
            rows.extend((current_row + 1..row).map(|_| Vec::new()));
            current_row = row;
        }
        if block.gap {
            continue;
        }
        let block_width = offsets[col + block.span] - offsets[col] - 1;
        let content = if let Some(child) = &block.content {
            let mut inner = block.card.body(block_width - 4, glyphs);
            if !child.items.is_empty() {
                inner.extend(draw_block_grid(child, block_width - 4, glyphs)?);
            }
            frame(inner, block_width, block.card.shape, glyphs)
        } else {
            block.card.draw(block_width, glyphs)
        };
        band.push((offsets[col], content));
    }
    if !grid.items.is_empty() {
        finish_block_row(&mut rows, band);
    }
    Some(rows)
}

fn finish_block_row(rows: &mut Rows, band: Vec<(usize, Rows)>) {
    if band.is_empty() {
        rows.push(Vec::new());
    } else {
        rows.extend(side_by_side(band));
    }
}

fn stacked_blocks(grid: &BlockGrid, width: usize, glyphs: &DiagramGlyphs) -> Rows {
    let mut rows = Vec::new();
    for (row, col, block) in grid.positions() {
        let position = format!("[{},{}]", row.saturating_add(1), col + 1);
        if block.gap {
            emit(
                &mut rows,
                &format!("{position} space {}{}", glyphs.punct.times, block.span),
                Role::Guide,
                false,
                width,
                glyphs,
            );
            continue;
        }
        let card_width = block.card.preferred_width().max(20).min(width);
        let body_width = card_width - 4;
        let mut body = block.card.body(body_width, glyphs);
        let location = if block.span > 1 {
            format!("{position} span {}", block.span)
        } else {
            position
        };
        emit(&mut body, &location, Role::Guide, false, body_width, glyphs);
        if let Some(child) = &block.content {
            if width >= 20 {
                let mut outer = block.card.body(width - 4, glyphs);
                emit(&mut outer, &location, Role::Guide, false, width - 4, glyphs);
                outer.extend(stacked_blocks(child, width - 4, glyphs));
                rows.extend(frame(outer, width, block.card.shape, glyphs));
                continue;
            }
            rows.extend(frame(body, card_width, block.card.shape, glyphs));
            emit(
                &mut rows,
                &format!("Inside {}", block.card.title),
                Role::Guide,
                false,
                width,
                glyphs,
            );
            rows.extend(stacked_blocks(child, width, glyphs));
            emit(
                &mut rows,
                &format!("End {}", block.card.title),
                Role::Guide,
                false,
                width,
                glyphs,
            );
        } else {
            rows.extend(frame(body, card_width, block.card.shape, glyphs));
        }
    }
    rows
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Lane {
    Ui,
    Processor,
    Command,
    ReadModel,
    Event,
}

impl Lane {
    fn parse(raw: &str) -> Option<Self> {
        match raw {
            "ui" => Some(Self::Ui),
            "pcr" | "processor" => Some(Self::Processor),
            "cmd" | "command" => Some(Self::Command),
            "rmo" | "readmodel" => Some(Self::ReadModel),
            "evt" | "event" => Some(Self::Event),
            _ => None,
        }
    }

    fn tag(self) -> &'static str {
        match self {
            Self::Ui => "UI",
            Self::Processor => "PCR",
            Self::Command => "CMD",
            Self::ReadModel => "RMO",
            Self::Event => "EVT",
        }
    }

    fn swimlane(self, entity: &str) -> (u8, &str) {
        if let Some((namespace, _)) = entity.split_once('.') {
            return (3, namespace);
        }
        let default_lane = match self {
            Self::Ui | Self::Processor => 0,
            Self::Command | Self::ReadModel => 1,
            Self::Event => 2,
        };
        (default_lane, "")
    }
}

struct Payload<'a> {
    kind: &'a str,
    body: &'a str,
}

fn payload(input: &str) -> Option<(Payload<'_>, &str)> {
    let (kind, input) = if input.starts_with('`') {
        let end = quoted_end(input, '`')?;
        (&input[1..end - 1], input[end..].trim_start())
    } else {
        ("", input)
    };
    let (body, rest) = enclosed(input, '{', '}')?;
    Some((Payload { kind, body }, rest.trim_start()))
}

impl Payload<'_> {
    fn append_to(&self, card: &mut Card) {
        if !self.kind.is_empty() {
            card.detail(format!("Payload [{}]", self.kind), Role::Muted);
        }
        let separators = if matches!(self.kind, "" | "json" | "jsobj") {
            &['\n', ',', ';'][..]
        } else {
            &['\n'][..]
        };
        for field in parts(self.body, separators).filter(|field| !field.is_empty()) {
            card.detail(field, Role::Code);
        }
    }
}

struct TimeFrame<'a> {
    id: &'a str,
    lane: Lane,
    entity: &'a str,
    reset: bool,
    inline: Option<Payload<'a>>,
    data: Option<&'a str>,
    references: Vec<&'a str>,
}

fn frame_number(input: &str) -> Option<(&str, &str)> {
    let end = input
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(input.len());
    (end > 0).then(|| (&input[..end], input[end..].trim_start()))
}

fn parse_timeframe(input: &str, reset: bool) -> Option<TimeFrame<'_>> {
    let (id, rest) = frame_number(input)?;
    let (kind, rest) = word(rest);
    let lane = Lane::parse(kind)?;
    let end = outside(rest)
        .find_map(|(at, c)| {
            (c.is_whitespace() || matches!(c, '[' | '{' | '`') || rest[at..].starts_with("->>"))
                .then_some(at)
        })
        .unwrap_or(rest.len());
    let entity = &rest[..end];
    if !valid_id(entity) {
        return None;
    }
    let mut frame = TimeFrame {
        id,
        lane,
        entity,
        reset,
        inline: None,
        data: None,
        references: Vec::new(),
    };
    let mut tail = rest[end..].trim_start();
    while !tail.is_empty() {
        if let Some(after) = tail.strip_prefix("->>") {
            let (id, rest) = frame_number(after.trim_start())?;
            frame.references.push(id);
            tail = rest;
        } else if let Some(after) = tail.strip_prefix("[[") {
            let (data, rest) = after.split_once("]]")?;
            let data = data.trim();
            if !valid_id(data) || frame.data.replace(data).is_some() {
                return None;
            }
            tail = rest.trim_start();
        } else {
            let (inline, rest) = payload(tail)?;
            if frame.inline.replace(inline).is_some() {
                return None;
            }
            tail = rest;
        }
    }
    Some(frame)
}

fn events(lines: &[&str], width: usize, glyphs: &DiagramGlyphs) -> Diagram {
    let source = lines
        .iter()
        .map(|line| comment(line))
        .collect::<Vec<_>>()
        .join("\n");
    let mut frames = Vec::new();
    let mut frame_ids = HashSet::new();
    let mut data = HashMap::new();
    let mut title = None;
    for line in parts(&source, &['\n', ';']).filter(|line| !line.is_empty()) {
        let (kind, rest) = word(line);
        match kind {
            "tf" | "timeframe" | "rf" | "resetframe" => {
                let frame = parse_timeframe(rest, matches!(kind, "rf" | "resetframe"))
                    .ok_or_else(|| syntax("eventmodeling", line))?;
                if !frame_ids.insert(frame.id) {
                    return Err(format!("eventmodeling: duplicate frame {}", frame.id));
                }
                frames.push(frame);
            }
            "data" => {
                let end = rest
                    .find(|c: char| c.is_whitespace() || matches!(c, '{' | '`'))
                    .unwrap_or(rest.len());
                let id = &rest[..end];
                let (value, tail) = payload(rest[end..].trim_start())
                    .ok_or_else(|| syntax("eventmodeling data", line))?;
                if !valid_id(id) || !tail.is_empty() {
                    return Err(syntax("eventmodeling data", line));
                }
                if data.insert(id, value).is_some() {
                    return Err(format!("eventmodeling: duplicate data {id}"));
                }
            }
            _ => {
                title = Some(title_line(line).ok_or_else(|| syntax("eventmodeling", line))?);
            }
        }
    }

    let mut rows = Vec::new();
    // For inference only the latest frames in the two most recent distinct
    // swimlanes matter. A reset or explicit sources suppress the incoming inference.
    let mut recent = [None, None];
    let mut links = Vec::new();
    let mut shown_data = HashSet::new();
    for frame in &frames {
        let mut card = Card {
            title: format!("{} [{}] {}", frame.id, frame.lane.tag(), frame.entity),
            shape: if frame.reset {
                Shape::DoubleSquare
            } else {
                Shape::Round
            },
            ..Card::default()
        };
        if frame.reset {
            card.detail("Reset frame", Role::Muted);
        }
        let lane = frame.lane.swimlane(frame.entity);
        let solid_right = RelArrow::SolidRight.render(glyphs);
        if !frame.reset
            && frame.references.is_empty()
            && let Some((_, id)) = recent.iter().flatten().find(|(key, _)| *key != lane)
        {
            links.push(format!("{id} {solid_right} {} (inferred)", frame.id));
        }
        if let Some(payload) = &frame.inline {
            payload.append_to(&mut card);
        }
        if let Some(id) = frame.data {
            card.detail(format!("Data: {id}"), Role::Muted);
            if shown_data.insert(id) {
                data.get(id)
                    .ok_or_else(|| format!("eventmodeling: unknown data {id}"))?
                    .append_to(&mut card);
            }
        }
        for reference in &frame.references {
            if !frame_ids.contains(reference) {
                return Err(format!("eventmodeling: unknown frame {reference}"));
            }
            links.push(format!("{reference} {solid_right} {} (reference)", frame.id));
        }
        rows.extend(card.draw(card.preferred_width().min(width), glyphs));
        if recent[0].is_some_and(|(key, _)| key != lane) {
            recent[1] = recent[0];
        }
        recent[0] = Some((lane, frame.id));
    }
    if !links.is_empty() {
        section(&mut rows, "Frame links", width, glyphs);
        for link in links {
            emit(&mut rows, &link, Role::Edge, false, width, glyphs);
        }
    }
    Ok(titled(rows, title.as_deref(), width, glyphs))
}

#[derive(Clone, Copy)]
struct MapPoint {
    x: f64,
    y: f64,
}

struct MapComponent {
    name: String,
    point: MapPoint,
    anchor: bool,
    pipeline: Option<String>,
    attributes: String,
}

struct MapMovement {
    name: String,
    x: f64,
    y: Option<f64>,
}

struct MapStage {
    name: String,
    end: f64,
}

struct MapNote {
    description: String,
    point: MapPoint,
}

struct WardleyMap {
    title: Option<String>,
    dimensions: (f64, f64),
    components: Vec<MapComponent>,
    links: Vec<Relation>,
    moves: Vec<MapMovement>,
    stages: Vec<MapStage>,
    notes: Vec<MapNote>,
}

fn finite(input: &str) -> Option<f64> {
    let n = input.trim().parse::<f64>().ok()?;
    n.is_finite().then_some(n)
}

fn normalized(input: &str) -> Option<f64> {
    finite(input).filter(|n| (0.0..=1.0).contains(n))
}

fn pair(input: &str, parse: fn(&str) -> Option<f64>) -> Option<(f64, f64)> {
    let (first, second) = input.split_once(',')?;
    Some((parse(first)?, parse(second)?))
}

fn map_component(input: &str, anchor: bool, pipeline: Option<&str>) -> Option<MapComponent> {
    let at = find(input, "[")?;
    let name = label(&input[..at]);
    if name.is_empty() {
        return None;
    }
    let (coords, attrs) = enclosed(&input[at..], '[', ']')?;
    let (y, x) = if pipeline.is_some() {
        (0.0, normalized(coords)?)
    } else {
        pair(coords, normalized)?
    };
    Some(MapComponent {
        name,
        point: MapPoint { x, y },
        anchor,
        pipeline: pipeline.map(str::to_owned),
        attributes: label(attrs),
    })
}

fn map_stages(input: &str) -> Option<Vec<MapStage>> {
    let mut raw = Vec::new();
    let mut tail = input;
    loop {
        let next = find(tail, "->");
        let item = &tail[..next.unwrap_or(tail.len())];
        let (name, end) = if let Some(at) = find(item, "@") {
            (&item[..at], Some(normalized(&item[at + 1..])?))
        } else {
            (item, None)
        };
        let name = label(name);
        if name.is_empty() {
            return None;
        }
        raw.push((name, end));
        let Some(at) = next else { break };
        tail = &tail[at + 2..];
    }
    let count = raw.len();
    if raw.last().is_some_and(|item| item.1.is_none()) {
        raw.last_mut()?.1 = Some(1.0);
    }
    let mut ends = vec![0.0; count];
    let (mut from, mut min) = (0, 0.0);
    for (i, (_, end)) in raw.iter().enumerate() {
        if let Some(end) = end {
            if *end <= min {
                return None;
            }
            for (step, value) in ends[from..=i].iter_mut().enumerate() {
                *value = min + (end - min) * (step + 1) as f64 / (i - from + 1) as f64;
            }
            ends[i] = *end;
            from = i + 1;
            min = *end;
        }
    }
    Some(
        raw.into_iter()
            .zip(ends)
            .map(|((name, _), end)| MapStage { name, end })
            .collect(),
    )
}

fn map_link(line: &str, glyphs: &DiagramGlyphs) -> Option<Relation> {
    let (at, op, arrow, flow_label) = outside(line).find_map(|(at, _)| {
        let tail = &line[at..];
        for (op, arrow) in [
            ("-.->", RelArrow::DashedRight),
            ("-->", RelArrow::SolidRight),
            ("->", RelArrow::SolidRight),
            ("+<>", RelArrow::BiDir),
            ("+>", RelArrow::FlowRight),
            ("+<", RelArrow::FlowLeft),
        ] {
            if tail.starts_with(op) {
                return Some((at, op.len(), arrow, String::new()));
            }
        }
        let value = tail.strip_prefix("+\'")?;
        let end = quoted_end(&tail[1..], '\'')?;
        let remainder = tail.get(end + 1..)?.trim_start();
        let after = remainder.strip_prefix('>')?;
        Some((
            at,
            tail.len() - after.len(),
            RelArrow::FlowRight,
            label(&value[..end - 2]),
        ))
    })?;
    let (to, inline_note) = parts(&line[at + op..], &[';']).next().map(|to| {
        (
            to,
            find(&line[at + op..], ";").map_or("", |n| &line[at + op + n + 1..]),
        )
    })?;
    let (from, to) = (label(&line[..at]), label(to));
    if from.is_empty() || to.is_empty() {
        return None;
    }
    let sep = format!(" {} ", glyphs.punct.mid_dot);
    let label = [flow_label, label(inline_note)]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(&sep);
    Some(Relation {
        from,
        to,
        label,
        arrow,
        ..Relation::default()
    })
}

fn map_note(kind: &str, input: &str) -> Option<MapNote> {
    let at = find(input, "[")?;
    let (coordinates, tail) = enclosed(&input[at..], '[', ']')?;
    let prefix = input[..at].trim().trim_end_matches(',').trim();
    let (first, second) = pair(coordinates, normalized)?;
    let (description, point) = if matches!(kind, "annotation" | "annotations") {
        let description = if kind == "annotation" {
            format!("Annotation {}: {}", label(prefix), label(tail))
        } else {
            "Annotation box".into()
        };
        (
            description,
            MapPoint {
                x: first,
                y: second,
            },
        )
    } else {
        let name = label(prefix);
        let heading = match kind {
            "note" => "Note",
            "accelerator" => "Accelerator",
            _ => "Deaccelerator",
        };
        (
            format!("{heading}: {name}"),
            MapPoint {
                x: second,
                y: first,
            },
        )
    };
    Some(MapNote { description, point })
}

fn parse_wardley(lines: &[&str], glyphs: &DiagramGlyphs) -> Result<WardleyMap, String> {
    let mut map = WardleyMap {
        title: None,
        dimensions: (1100.0, 600.0),
        components: Vec::new(),
        links: Vec::new(),
        moves: Vec::new(),
        stages: map_stages("Genesis -> Custom -> Product -> Commodity").unwrap_or_default(),
        notes: Vec::new(),
    };
    let source = lines
        .iter()
        .map(|line| comment(line))
        .collect::<Vec<_>>()
        .join("\n");
    for line in parts(&source, &['\n']).filter(|line| !line.is_empty()) {
        let (kind, rest) = word(line);
        let invalid = || syntax("Wardley map", line);
        match kind {
            "size" => {
                let (value, tail) = enclosed(rest, '[', ']').ok_or_else(invalid)?;
                let (w, h) = pair(value, finite).ok_or_else(invalid)?;
                if !tail.trim().is_empty() || w <= 0.0 || h <= 0.0 {
                    return Err(invalid());
                }
                map.dimensions = (w, h);
            }
            "component" | "anchor" => map
                .components
                .push(map_component(rest, kind == "anchor", None).ok_or_else(invalid)?),
            "pipeline" => {
                let at = find(rest, "{").ok_or_else(invalid)?;
                let parent = label(&rest[..at]);
                let (body, tail) = enclosed(&rest[at..], '{', '}').ok_or_else(invalid)?;
                if parent.is_empty() || !tail.trim().is_empty() {
                    return Err(invalid());
                }
                for item in parts(body, &['\n', ';']).filter(|line| !line.is_empty()) {
                    let value = keyword(item, "component").ok_or_else(invalid)?;
                    map.components
                        .push(map_component(value, false, Some(&parent)).ok_or_else(invalid)?);
                }
            }
            "evolution" => map.stages = map_stages(rest).ok_or_else(invalid)?,
            "evolve" => {
                let at = rest.rfind(char::is_whitespace).ok_or_else(invalid)?;
                let name = label(&rest[..at]);
                let x = normalized(&rest[at..]).ok_or_else(invalid)?;
                map.moves.push(MapMovement { name, x, y: None });
            }
            "note" | "annotation" | "annotations" | "accelerator" | "deaccelerator" => {
                map.notes.push(map_note(kind, rest).ok_or_else(invalid)?);
            }
            _ if title_line(line).is_some() => map.title = title_line(line),
            _ => {
                if let Some(at) = find(line, "-.-") {
                    let rest = line[at + 3..].trim_start();
                    if let Some((coords, tail)) = enclosed(rest, '(', ')')
                        && tail.trim().is_empty()
                    {
                        let (x, y) = pair(coords, normalized).ok_or_else(invalid)?;
                        map.moves.push(MapMovement {
                            name: label(&line[..at]),
                            x,
                            y: Some(y),
                        });
                        continue;
                    }
                }
                map.links.push(map_link(line, glyphs).ok_or_else(invalid)?);
            }
        }
    }
    let visibility: HashMap<_, _> = map
        .components
        .iter()
        .filter(|component| component.pipeline.is_none())
        .map(|component| (component.name.clone(), component.point.y))
        .collect();
    for component in &mut map.components {
        if let Some(parent) = &component.pipeline {
            component.point.y = *visibility
                .get(parent)
                .ok_or_else(|| format!("Wardley map: unknown pipeline {parent}"))?;
        }
    }
    Ok(map)
}

struct MapPlot {
    rows: Rows,
    collisions: Vec<Vec<String>>,
    axis_names: bool,
}

fn draw_wardley_map(
    map: &WardleyMap,
    by_name: &HashMap<&str, usize>,
    limit: usize,
    glyphs: &DiagramGlyphs,
) -> Option<MapPlot> {
    const LEFT: usize = 4;
    const TOP: usize = 1;
    if limit < 48 {
        return None;
    }
    let width = ((map.dimensions.0 / 10.0) as usize)
        .clamp(48, 112)
        .min(limit);
    let height = ((map.dimensions.1 / 35.0) as usize).clamp(8, 24);
    let last = width - 1;
    let baseline = TOP + height + 1;
    let mut canvas = Canvas::new(width, baseline + 3, limit).ok()?;
    let digits = map
        .components
        .len()
        .max(map.notes.len())
        .max(1)
        .to_string()
        .len();
    let key_width = if map.notes.is_empty() {
        digits
    } else {
        digits + 1
    };
    let slots = (last - LEFT - key_width) / (key_width + 1);
    let plot_x = |x: f64| LEFT + 1 + (x * slots as f64).round() as usize * (key_width + 1);
    let plot_y = |y: f64| TOP + ((1.0 - y) * height as f64).round() as usize;
    let position = |p: MapPoint| (plot_x(p.x), plot_y(p.y));

    canvas.label((0, 0), "Visibility (Y)", Role::Node);
    canvas.label((0, TOP), "1.0", Role::Guide);
    canvas.label((0, TOP + height / 2), "0.5", Role::Guide);
    canvas.label((0, TOP + height), "0.0", Role::Guide);
    canvas.wire(&[(LEFT, TOP), (LEFT, baseline), (last, baseline)]);
    canvas.label((LEFT, TOP), &glyphs.arrows.thin_up, Role::Guide);
    canvas.label((last, baseline), &glyphs.arrows.right, Role::Guide);
    canvas.label((LEFT + 1, baseline + 2), "Evolution (X)", Role::Node);

    let single_right = if text::width(&glyphs.arrows.thin_right) == 1 {
        glyphs.arrows.thin_right.as_ref()
    } else {
        glyphs.arrows.right.as_ref()
    };
    let single_left = if text::width(&glyphs.arrows.thin_left) == 1 {
        glyphs.arrows.thin_left.as_ref()
    } else {
        glyphs.arrows.left.as_ref()
    };
    for movement in &map.moves {
        let Some(&index) = by_name.get(movement.name.as_str()) else {
            continue;
        };
        let source = map.components[index].point;
        let (start_x, start_y) = position(source);
        let (end_x, end_y) = position(MapPoint {
            x: movement.x,
            y: movement.y.unwrap_or(source.y),
        });
        if (start_x, start_y) == (end_x, end_y) {
            continue;
        }
        let arrow = if end_x > start_x {
            single_right
        } else if end_x < start_x {
            single_left
        } else if end_y < start_y {
            glyphs.arrows.thin_up.as_ref()
        } else {
            glyphs.arrows.thin_down.as_ref()
        };
        canvas.wire_stroke(
            &[(start_x, start_y), (start_x, end_y), (end_x, end_y)],
            Stroke::Dashed,
        );
        canvas.label((end_x, end_y), arrow, Role::Edge);
    }

    let mut edges = vec![LEFT + 1];
    for stage in map.stages.iter().take(map.stages.len().saturating_sub(1)) {
        let x = LEFT + 1 + (stage.end * (last - LEFT) as f64).round() as usize;
        if x < last {
            for y in TOP..baseline {
                canvas.frame_cell((x, y), &glyphs.box_draw.dash_v, Role::Guide);
            }
            canvas.label((x, baseline), &glyphs.box_draw.tee_top, Role::Guide);
        }
        edges.push(x.min(width));
    }
    edges.push(width);
    let axis_names = map
        .stages
        .iter()
        .zip(edges.windows(2))
        .all(|(stage, edge)| {
            !stage.name.contains('\n') && text::width(&stage.name) + 1 <= edge[1] - edge[0]
        });
    for (index, (stage, edge)) in map.stages.iter().zip(edges.windows(2)).enumerate() {
        let tag = if axis_names {
            stage.name.clone()
        } else {
            format!("{}", index + 1)
        };
        if text::width(&tag) < edge[1] - edge[0] {
            let x = edge[0] + (edge[1] - edge[0] - text::width(&tag)) / 2;
            canvas.label((x, baseline + 1), &tag, Role::Guide);
        }
    }

    let mut markers = std::collections::BTreeMap::<_, Vec<(String, Role)>>::new();
    for (i, component) in map.components.iter().enumerate() {
        let role = if component.anchor {
            Role::Node
        } else {
            Role::Code
        };
        markers
            .entry(position(component.point))
            .or_default()
            .push(((i + 1).to_string(), role));
    }
    for (i, note) in map.notes.iter().enumerate() {
        markers
            .entry(position(note.point))
            .or_default()
            .push((format!("n{}", i + 1), Role::Muted));
    }
    let mut collisions = Vec::new();
    for (point, entries) in markers {
        if let [(key, role)] = entries.as_slice() {
            canvas.label(point, key, *role);
        } else {
            canvas.label(point, "*", Role::Node);
            collisions.push(entries.into_iter().map(|(key, _)| key).collect());
        }
    }
    Some(MapPlot {
        rows: canvas.finish(glyphs),
        collisions,
        axis_names,
    })
}

fn emit_component(
    rows: &mut Rows,
    index: usize,
    component: &MapComponent,
    width: usize,
    glyphs: &DiagramGlyphs,
) {
    let kind = if component.anchor {
        format!("{} ", glyphs.markers.anchor)
    } else {
        String::new()
    };
    let MapPoint { x, y } = component.point;
    emit(
        rows,
        &format!(
            "[{}] {kind}{} [visibility {y}, evolution {x}]",
            index + 1,
            component.name
        ),
        Role::Text,
        false,
        width,
        glyphs,
    );
    if let Some(parent) = &component.pipeline {
        emit(
            rows,
            &format!("    Pipeline: {parent}"),
            Role::Muted,
            false,
            width,
            glyphs,
        );
    }
    if !component.attributes.is_empty() {
        emit(
            rows,
            &format!("    {}", component.attributes),
            Role::Muted,
            false,
            width,
            glyphs,
        );
    }
}

fn wardley(lines: &[&str], width: usize, glyphs: &DiagramGlyphs) -> Diagram {
    let map = parse_wardley(lines, glyphs)?;
    let by_name: HashMap<_, _> = map
        .components
        .iter()
        .enumerate()
        .map(|(index, component)| (component.name.as_str(), index))
        .collect();
    let mut rows = Vec::new();
    if !map.components.is_empty() || !map.notes.is_empty() {
        if let Some(plot) = draw_wardley_map(&map, &by_name, width, glyphs) {
            rows = plot.rows;
            if !plot.axis_names {
                section(&mut rows, "Evolution Stages", width, glyphs);
                for (i, stage) in map.stages.iter().enumerate() {
                    emit(
                        &mut rows,
                        &format!(
                            "[{}] {} {} {}",
                            i + 1,
                            stage.name,
                            glyphs.arrows.thin_right,
                            stage.end
                        ),
                        Role::Guide,
                        false,
                        width,
                        glyphs,
                    );
                }
            }
            for collision in plot.collisions {
                emit(
                    &mut rows,
                    &format!("* Shared plot cell: {}", collision.join(", ")),
                    Role::Guide,
                    false,
                    width,
                    glyphs,
                );
            }
            if !map.components.is_empty() {
                section(&mut rows, "Components", width, glyphs);
                for (i, component) in map.components.iter().enumerate() {
                    emit_component(&mut rows, i, component, width, glyphs);
                }
            }
        } else {
            section(
                &mut rows,
                &format!("Visibility {} Evolution", glyphs.punct.times),
                width,
                glyphs,
            );
            let mut by_stage = vec![Vec::new(); map.stages.len()];
            for (i, component) in map.components.iter().enumerate() {
                if let Some(stage) = by_stage.get_mut(
                    map.stages
                        .partition_point(|stage| stage.end < component.point.x)
                        .min(map.stages.len().saturating_sub(1)),
                ) {
                    stage.push((i, component));
                }
            }
            for (stage, components) in map.stages.iter().zip(by_stage) {
                if components.is_empty() {
                    continue;
                }
                section(&mut rows, &stage.name, width, glyphs);
                for (i, component) in components {
                    emit_component(&mut rows, i, component, width, glyphs);
                }
            }
        }
    }
    if !map.links.is_empty() {
        section(&mut rows, "Dependencies", width, glyphs);
        for link in &map.links {
            let arrow = link.arrow.render(glyphs);
            emit(
                &mut rows,
                &link_line(&link.from, &arrow, &link.to, &link.label),
                Role::Edge,
                false,
                width,
                glyphs,
            );
        }
    }
    if !map.moves.is_empty() {
        section(&mut rows, "Evolution", width, glyphs);
        let dashed_right = RelArrow::DashedRight.render(glyphs);
        let solid_right = RelArrow::SolidRight.render(glyphs);
        for movement in &map.moves {
            let from = &movement.name;
            let x = movement.x;
            let line = if let Some(y) = movement.y {
                format!("{from} {dashed_right} [visibility {y}, evolution {x}]")
            } else {
                format!("{from} {solid_right} evolution {x}")
            };
            emit(&mut rows, &line, Role::Edge, false, width, glyphs);
        }
    }
    if !map.notes.is_empty() {
        section(&mut rows, "Annotations", width, glyphs);
        for (i, note) in map.notes.iter().enumerate() {
            let MapPoint { x, y } = note.point;
            emit(
                &mut rows,
                &format!(
                    "[n{}] {} [visibility {y}, evolution {x}]",
                    i + 1,
                    note.description
                ),
                Role::Text,
                false,
                width,
                glyphs,
            );
        }
    }
    Ok(titled(rows, map.title.as_deref(), width, glyphs))
}
