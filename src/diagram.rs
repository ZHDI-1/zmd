use std::collections::{HashMap, VecDeque};

use crate::{
    text::{self, Span},
    theme::Role,
};
use unicode_segmentation::UnicodeSegmentation;

type Point = (usize, usize);

#[derive(Clone, Default)]
struct Cell {
    text: String,
    role: Role,
    edges: u8,
    continuation: bool,
}

struct Canvas {
    cols: usize,
    rows: usize,
    cells: Vec<Cell>,
}

impl Canvas {
    fn new(cols: usize, rows: usize, limit: usize) -> Option<Self> {
        let len = cols.checked_mul(rows)?;
        (cols <= limit && rows <= 600 && len <= 500_000).then(|| Self {
            cols,
            rows,
            cells: vec![Cell::default(); len],
        })
    }

    fn cell(&mut self, (x, y): Point) -> Option<&mut Cell> {
        if x < self.cols && y < self.rows {
            self.cells.get_mut(y * self.cols + x)
        } else {
            None
        }
    }

    fn label(&mut self, (mut x, y): Point, label: &str, role: Role) {
        let label = text::safe(label);
        for grapheme in label.graphemes(true) {
            let width = text::grapheme_width(grapheme);
            if width == 0 || x + width > self.cols {
                continue;
            }
            if let Some(cell) = self.cell((x, y)) {
                cell.text = grapheme.into();
                cell.role = role;
                cell.continuation = false;
                for next in 1..width {
                    if let Some(cell) = self.cell((x + next, y)) {
                        cell.continuation = true;
                    }
                }
            }
            x += width;
        }
    }

    fn wire(&mut self, points: &[Point]) {
        for pair in points.windows(2) {
            let [mut start, end] = [pair[0], pair[1]];
            while start != end {
                let (next, from, to) = if start.0 < end.0 {
                    ((start.0 + 1, start.1), 2, 8)
                } else if start.0 > end.0 {
                    ((start.0 - 1, start.1), 8, 2)
                } else if start.1 < end.1 {
                    ((start.0, start.1 + 1), 4, 1)
                } else {
                    ((start.0, start.1 - 1), 1, 4)
                };
                if let Some(cell) = self.cell(start) {
                    cell.edges |= from;
                }
                if let Some(cell) = self.cell(next) {
                    cell.edges |= to;
                }
                start = next;
            }
        }
    }

    fn rectangle(&mut self, (x, y): Point, width: usize, labels: &[String], shape: Shape) {
        let (tl, tr, bl, br) = match shape {
            Shape::Round => ('╭', '╮', '╰', '╯'),
            Shape::Diamond => ('╒', '╕', '╘', '╛'),
            Shape::Square => ('┌', '┐', '└', '┘'),
        };
        let bar = "─".repeat(width - 2);
        self.label((x, y), &format!("{tl}{bar}{tr}"), Role::Node);
        for (i, line) in labels.iter().enumerate() {
            let inner = y + i + 1;
            if line == "──" {
                self.label((x, inner), &format!("├{bar}┤"), Role::Node);
                continue;
            }
            self.label((x, inner), "│", Role::Node);
            self.label(
                (
                    x + 1 + (width - 2).saturating_sub(text::width(line)) / 2,
                    inner,
                ),
                line,
                Role::Text,
            );
            self.label((x + width - 1, inner), "│", Role::Node);
        }
        self.label(
            (x, y + labels.len() + 1),
            &format!("{bl}{bar}{br}"),
            Role::Node,
        );
    }

    fn finish(self) -> Vec<Vec<Span>> {
        let wires = [
            " ", "│", "─", "└", "│", "│", "┌", "├", "─", "┘", "─", "┴", "┐", "┤", "┬", "┼",
        ];
        self.cells
            .chunks(self.cols)
            .map(|row| {
                let mut spans: Vec<Span> = Vec::new();
                let end = row.iter().rposition(|cell| {
                    (!cell.text.trim().is_empty() || cell.edges > 0) && !cell.continuation
                });
                for cell in row.iter().take(end.map_or(0, |end| end + 1)) {
                    if cell.continuation {
                        continue;
                    }
                    let (text, role) = if cell.text.is_empty() {
                        (wires[cell.edges as usize], Role::Edge)
                    } else {
                        (&*cell.text, cell.role)
                    };
                    if let Some(last) = spans.last_mut().filter(|span| span.style.role == role) {
                        last.text.push_str(text);
                    } else {
                        spans.push(Span::styled(text, role));
                    }
                }
                spans
            })
            .collect()
    }
}

#[derive(Clone, Copy, Default)]
enum Shape {
    #[default]
    Square,
    Round,
    Diamond,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Family {
    Flow,
    State,
    Class,
    Er,
}

#[derive(Clone, Copy, Default)]
enum Direction {
    #[default]
    Down,
    Up,
    Right,
    Left,
}

impl Direction {
    fn parse(text: &str) -> Option<Self> {
        match text {
            "TD" | "TB" => Some(Self::Down),
            "BT" => Some(Self::Up),
            "LR" => Some(Self::Right),
            "RL" => Some(Self::Left),
            _ => None,
        }
    }
    fn horizontal(self) -> bool {
        matches!(self, Self::Right | Self::Left)
    }
    fn reverse(self) -> bool {
        matches!(self, Self::Up | Self::Left)
    }
}

struct Node {
    title: String,
    members: Vec<String>,
    shape: Shape,
}

impl Node {
    fn labels(&self) -> Vec<String> {
        let mut result: Vec<_> = self.title.split('\n').map(str::to_owned).collect();
        if !self.members.is_empty() {
            result.push("──".into());
            result.extend(self.members.iter().cloned());
        }
        result
    }
}

struct Edge {
    from: usize,
    to: usize,
    label: String,
    start: Option<&'static str>,
    end: Option<&'static str>,
}

#[derive(Default)]
struct Graph {
    indices: HashMap<String, usize>,
    nodes: Vec<Node>,
    edges: Vec<Edge>,
    direction: Direction,
}

impl Graph {
    fn node(&mut self, id: &str, title: Option<String>, shape: Shape) -> usize {
        let index = *self.indices.entry(id.into()).or_insert_with(|| {
            let index = self.nodes.len();
            self.nodes.push(Node {
                title: id.into(),
                members: Vec::new(),
                shape,
            });
            index
        });
        if let Some(title) = title {
            self.nodes[index].title = title;
            self.nodes[index].shape = shape;
        }
        index
    }

    fn operand(&mut self, input: &str, start: bool, family: Family) -> Option<(usize, usize)> {
        let tail = input.trim_start();
        let offset = input.len() - tail.len();
        if tail.starts_with("[*]") && family == Family::State {
            return Some((
                self.node(
                    if start { "[start]" } else { "[end]" },
                    Some(if start { "●" } else { "◎" }.into()),
                    Shape::Round,
                ),
                offset + 3,
            ));
        }
        let id_end = tail
            .char_indices()
            .take_while(|&(i, ch)| {
                ch.is_alphanumeric()
                    || ch == '_'
                    || (ch == '-'
                        && !tail[i..].starts_with("--")
                        && !tail[i..].starts_with("->")
                        && !tail[i..].starts_with("-."))
            })
            .map(|(i, c)| i + c.len_utf8())
            .last()?;
        let id = &tail[..id_end];
        let rest = &tail[id_end..];
        for (open, close, shape) in [
            ("((", "))", Shape::Round),
            ("([", "])", Shape::Round),
            ("[[", "]]", Shape::Square),
            ("{{", "}}", Shape::Diamond),
            ("[/", "/]", Shape::Square),
            ("[\\", "\\]", Shape::Square),
            ("[", "]", Shape::Square),
            ("(", ")", Shape::Round),
            ("{", "}", Shape::Diamond),
        ] {
            if let Some(label) = rest.strip_prefix(open) {
                let end = if let Some(quoted) = label.strip_prefix('"') {
                    let quote = quoted.find('"')? + 2;
                    if !label[quote..].starts_with(close) {
                        return None;
                    }
                    quote
                } else {
                    label.find(close)?
                };
                return Some((
                    self.node(id, Some(clean_label(&label[..end])), shape),
                    offset + id_end + open.len() + end + close.len(),
                ));
            }
        }
        Some((self.node(id, None, Shape::Square), offset + id_end))
    }

    fn graph_line(&mut self, line: &str, family: Family) -> Option<()> {
        let (mut left, used) = self.operand(line, true, family)?;
        let mut rest = line[used..].trim_start();
        while !rest.is_empty() {
            if let Some(label) = rest.strip_prefix(':') {
                if family == Family::Class {
                    self.nodes[left].members.push(clean_label(label));
                } else if family == Family::State {
                    self.nodes[left].title = clean_label(label);
                } else {
                    return None;
                }
                break;
            }
            let (connector, mut next, infix) = connection(rest, family)?;
            let mut label = infix.unwrap_or_default();
            if let Some(after) = next.trim_start().strip_prefix('|') {
                let (edge_label, remaining) = after.split_once('|')?;
                label = clean_label(edge_label);
                next = remaining;
            }
            let (right, used) = self.operand(next, false, family)?;
            rest = next[used..].trim_start();
            if let Some(edge_label) = rest.strip_prefix(':') {
                label = clean_label(edge_label);
                rest = "";
            }
            let start = if family == Family::Er {
                cardinality(&connector[..2])
            } else if connector.starts_with("<|") {
                Some("△")
            } else if connector.starts_with('<') {
                Some("‹")
            } else if connector.starts_with('*') {
                Some("◆")
            } else if connector.starts_with('o') {
                Some("◇")
            } else {
                None
            };
            let end = if family == Family::Er {
                cardinality(&connector[connector.len() - 2..])
            } else if connector.ends_with("|>") {
                Some("△")
            } else if connector.ends_with('>') {
                Some(">")
            } else if connector.ends_with('o') {
                Some("◇")
            } else if connector.ends_with('x') {
                Some("×")
            } else if connector.ends_with('*') {
                Some("◆")
            } else {
                None
            };
            self.edges.push(Edge {
                from: left,
                to: right,
                label,
                start,
                end,
            });
            left = right;
        }
        Some(())
    }

    fn parse(lines: &[&str], family: Family, direction: Direction) -> Option<Self> {
        let mut graph = Self {
            direction,
            ..Self::default()
        };
        let mut members = None;
        let mut state_group = 0_usize;
        let mut subgraphs = 0_usize;
        for &line in lines {
            if let Some(node) = members {
                if line == "}" {
                    members = None;
                } else {
                    graph
                        .nodes
                        .get_mut(node)
                        .map(|n: &mut Node| n.members.push(clean_label(line)))?;
                }
                continue;
            }
            if let Some(code) = line.strip_prefix("direction ") {
                graph.direction = Direction::parse(code.trim())?;
                continue;
            }
            if family == Family::Flow && line.starts_with("subgraph ") {
                subgraphs += 1;
                continue;
            }
            if family == Family::Flow && line == "end" && subgraphs > 0 {
                subgraphs -= 1;
                continue;
            }
            if family == Family::Class
                && let Some(line) = line.strip_prefix("class ")
            {
                let (idx, used) = graph.operand(line, true, family)?;
                match line[used..].trim() {
                    "" => (),
                    "{" => members = Some(idx),
                    _ => return None,
                }
            } else if family == Family::Er
                && let Some(name) = line.strip_suffix('{')
            {
                let (idx, used) = graph.operand(name, true, family)?;
                if !name[used..].trim().is_empty() {
                    return None;
                }
                members = Some(idx);
            } else if family == Family::State
                && let Some(line) = line.strip_prefix("state ")
            {
                let line = line.trim();
                let (line, group) = line
                    .strip_suffix('{')
                    .map_or((line, false), |l| (l.trim(), true));
                if let Some((title, id)) = line.rsplit_once(" as ") {
                    let id = id.trim();
                    if !valid_id(id) {
                        return None;
                    }
                    graph.node(id, Some(clean_label(title)), Shape::Round);
                } else if valid_id(line) {
                    graph.node(line, None, Shape::Round);
                } else {
                    return None;
                }
                state_group += usize::from(group);
            } else if line == "}" && state_group > 0 {
                state_group -= 1;
            } else {
                graph.graph_line(line, family)?;
            }
            if graph.nodes.len() > 96 || graph.edges.len() > 200 {
                return None;
            }
        }
        if members.is_some() || state_group > 0 || subgraphs > 0 || graph.nodes.is_empty() {
            return None;
        }
        Some(graph)
    }

    fn layers(&self) -> Vec<Vec<usize>> {
        let mut outgoing = vec![Vec::new(); self.nodes.len()];
        let mut indegree = vec![0_usize; self.nodes.len()];
        for edge in &self.edges {
            if edge.from == edge.to {
                continue;
            }
            outgoing[edge.from].push(edge.to);
            indegree[edge.to] += 1;
        }
        let mut queue: VecDeque<_> = indegree
            .iter()
            .enumerate()
            .filter_map(|(i, &degree)| (degree == 0).then_some(i))
            .collect();
        let mut ranks = vec![0; self.nodes.len()];
        let mut visited = vec![false; self.nodes.len()];
        for first in 0..self.nodes.len() {
            if queue.is_empty() && !visited[first] {
                queue.push_back(first);
            }
            while let Some(index) = queue.pop_front() {
                if visited[index] {
                    continue;
                }
                visited[index] = true;
                for &next in &outgoing[index] {
                    if visited[next] {
                        continue;
                    }
                    ranks[next] = ranks[next].max(ranks[index] + 1);
                    indegree[next] = indegree[next].saturating_sub(1);
                    if indegree[next] == 0 {
                        queue.push_back(next);
                    }
                }
            }
        }
        let count = ranks.iter().max().copied().unwrap_or(0) + 1;
        let mut layers = vec![Vec::new(); count];
        for (node, rank) in ranks.into_iter().enumerate() {
            layers[rank].push(node);
        }
        if self.direction.reverse() {
            layers.reverse();
        }
        layers
    }

    fn draw(&self, limit: usize) -> Option<Vec<Vec<Span>>> {
        let layers = self.layers();
        let labels: Vec<_> = self.nodes.iter().map(Node::labels).collect();
        let sizes: Vec<_> = labels
            .iter()
            .map(|lines| {
                let width = lines
                    .iter()
                    .map(|line| text::width(line))
                    .max()
                    .unwrap_or(0);
                (width.max(1) + 4, lines.len() + 2)
            })
            .collect();
        let horizontal = self.direction.horizontal();
        let label_width = self
            .edges
            .iter()
            .map(|edge| text::width(&edge.label))
            .max()
            .unwrap_or(0);
        let run_gap = if horizontal {
            (label_width + 4).max(6)
        } else {
            4
        };
        let cross_gap = if horizontal { 3 } else { 7 };
        let run_sizes: Vec<_> = layers
            .iter()
            .map(|layer| {
                layer
                    .iter()
                    .map(|&i| if horizontal { sizes[i].0 } else { sizes[i].1 })
                    .max()
                    .unwrap_or(1)
            })
            .collect();
        let cross_sizes: Vec<_> = layers
            .iter()
            .map(|layer| {
                layer
                    .iter()
                    .map(|&i| if horizontal { sizes[i].1 } else { sizes[i].0 })
                    .sum::<usize>()
                    + cross_gap * layer.len().saturating_sub(1)
            })
            .collect();
        let run_total = run_sizes.iter().sum::<usize>() + run_gap * layers.len().saturating_sub(1);
        let cross_total = cross_sizes.iter().copied().max().unwrap_or(1);
        let (cols, rows) = if horizontal {
            (run_total + 5, cross_total + 4)
        } else {
            (cross_total + label_width + 5, run_total + 4)
        };
        let mut canvas = Canvas::new(cols, rows, limit)?;
        let mut positions = vec![(0, 0); self.nodes.len()];
        let mut run = 2;
        for (rank, layer) in layers.iter().enumerate() {
            let mut cross = (cross_total - cross_sizes[rank]) / 2 + 2;
            for &i in layer {
                let (w, h) = sizes[i];
                positions[i] = if horizontal {
                    (run + (run_sizes[rank] - w) / 2, cross)
                } else {
                    (cross, run + (run_sizes[rank] - h) / 2)
                };
                cross += if horizontal { h } else { w } + cross_gap;
            }
            run += run_sizes[rank] + run_gap;
        }
        for edge in &self.edges {
            let (x, y) = positions[edge.from];
            let (w, h) = sizes[edge.from];
            let (a, b) = positions[edge.to];
            let (s, t) = sizes[edge.to];
            let horizontal_route = if horizontal {
                x + w <= a || a + s <= x
            } else {
                y + h > b && b + t > y
            };
            let (points, label_at, arrow) = if edge.from == edge.to {
                let begin = (x + w, y + 1);
                let end = (x + w, y + h - 2);
                let outer = x + w + 2;
                (
                    vec![
                        begin,
                        (outer, begin.1),
                        (outer, end.1 + 1),
                        (x + w - 2, end.1 + 1),
                    ],
                    (outer + 1, y),
                    "◂",
                )
            } else if horizontal_route {
                let right = x < a;
                let from = (if right { x + w } else { x - 1 }, y + h / 2);
                let to = (if right { a - 1 } else { a + s }, b + t / 2);
                let mid = (from.0 + to.0) / 2;
                (
                    vec![from, (mid, from.1), (mid, to.1), to],
                    (from.0.min(to.0), from.1.min(to.1).saturating_sub(1)),
                    if right { "▸" } else { "◂" },
                )
            } else {
                let down = y < b;
                let from = (x + w / 2, if down { y + h } else { y - 1 });
                let to = (a + s / 2, if down { b - 1 } else { b + t });
                let mid = (from.1 + to.1) / 2;
                (
                    vec![from, (from.0, mid), (to.0, mid), to],
                    (from.0.max(to.0) + 1, mid),
                    if down { "▾" } else { "▴" },
                )
            };
            canvas.wire(&points);
            if !edge.label.is_empty() {
                if label_at.0 + text::width(&edge.label) > cols {
                    return None;
                }
                canvas.label(label_at, &edge.label, Role::Edge);
            }
            if let Some(start) = edge.start {
                canvas.label(points[0], start, Role::Edge);
            }
            if let Some(end) = edge.end {
                canvas.label(
                    *points.last()?,
                    if end == ">" { arrow } else { end },
                    Role::Edge,
                );
            }
        }
        for (i, &point) in positions.iter().enumerate() {
            canvas.rectangle(point, sizes[i].0, &labels[i], self.nodes[i].shape);
        }
        Some(canvas.finish())
    }
}

fn cardinality(mark: &str) -> Option<&'static str> {
    match mark {
        "||" => Some("║"),
        "o|" | "|o" => Some("◯│"),
        "o{" | "}o" | "o}" | "{o" => Some("◯⋔"),
        "|{" | " }|" | "}|" | "{|" => Some("│⋔"),
        _ => None,
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-'))
}

fn clean_label(label: &str) -> String {
    label
        .trim()
        .trim_matches('"')
        .replace("<br/>", "\n")
        .replace("<br>", "\n")
        .replace("<br />", "\n")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
}

fn connection(rest: &str, family: Family) -> Option<(String, &str, Option<String>)> {
    if family == Family::Er {
        let code = rest.get(..6)?.is_ascii().then(|| &rest[..6])?;
        let (start, middle, end) = (&code[..2], &code[2..4], &code[4..]);
        return (cardinality(start).is_some()
            && matches!(middle, "--" | "..")
            && cardinality(end).is_some())
        .then(|| (code.into(), &rest[6..], None));
    }
    if family == Family::Flow {
        for (before, after) in [("-- ", " -->"), ("-. ", " .->"), ("== ", " ==>")] {
            if let Some((label, tail)) = rest.strip_prefix(before).and_then(|r| r.split_once(after))
                && !label.trim().is_empty()
                && !label.contains('|')
            {
                return Some((after.trim().into(), tail, Some(clean_label(label))));
            }
        }
    }
    const CONNECTORS: &[&str] = &[
        "<-.->", "<-->", "<==>", "<|--", "<|..", "--|>", "..|>", "---o", "---x", "-.->", "==>",
        "-->", "~~~", "*--", "o--", "--*", "--o", "..>", "<..", "---", "--", "..",
    ];
    CONNECTORS.iter().find_map(|&code| {
        rest.strip_prefix(code)
            .map(|tail| (code.into(), tail, None))
    })
}

#[derive(Default)]
struct Sequence {
    ids: Vec<String>,
    labels: Vec<String>,
    events: Vec<SequenceEvent>,
}

enum SequenceEvent {
    Message {
        from: usize,
        to: usize,
        text: String,
        dashed: bool,
        arrow: bool,
    },
    Note {
        from: usize,
        to: usize,
        text: String,
    },
    Group(String),
}

impl Sequence {
    fn participant(&mut self, id: &str, label: Option<String>) -> Option<usize> {
        let id = id.trim();
        if !valid_id(id) {
            return None;
        }
        if let Some(index) = self.ids.iter().position(|name| name == id) {
            if let Some(label) = label {
                self.labels[index] = label;
            }
            return Some(index);
        }
        self.ids.push(id.into());
        self.labels.push(label.unwrap_or_else(|| id.into()));
        Some(self.ids.len() - 1)
    }

    fn parse(lines: &[&str]) -> Option<Self> {
        let mut sequence = Self::default();
        let mut groups: usize = 0;
        for &line in lines {
            if let Some(tail) = line
                .strip_prefix("participant ")
                .or_else(|| line.strip_prefix("actor "))
            {
                let (id, label) = tail
                    .split_once(" as ")
                    .map_or((tail, None), |(id, label)| (id, Some(clean_label(label))));
                sequence.participant(id, label)?;
            } else if line.starts_with("activate ") || line.starts_with("deactivate ") {
                let (verb, who) = line.split_once(' ')?;
                let index = sequence.participant(who, None)?;
                sequence.events.push(SequenceEvent::Note {
                    from: index,
                    to: index,
                    text: format!("{verb} {who}"),
                });
            } else if let Some(rest) = line
                .strip_prefix("Note ")
                .or_else(|| line.strip_prefix("note "))
            {
                let (where_, label) = rest.split_once(':')?;
                let ids = where_
                    .strip_prefix("over ")
                    .or_else(|| where_.strip_prefix("right of "))
                    .or_else(|| where_.strip_prefix("left of "))?;
                let (a, b) = ids.split_once(',').unwrap_or((ids, ids));
                let from = sequence.participant(a, None)?;
                let to = sequence.participant(b, None)?;
                sequence.events.push(SequenceEvent::Note {
                    from,
                    to,
                    text: clean_label(label),
                });
            } else if line == "autonumber" {
                // Numbering changes the displayed labels while preserving message order.
                continue;
            } else if line == "end" {
                groups = groups.checked_sub(1)?;
                sequence.events.push(SequenceEvent::Group("end".into()));
            } else if [
                "loop ",
                "alt ",
                "opt ",
                "par ",
                "critical ",
                "break ",
                "rect ",
            ]
            .iter()
            .any(|p| line.starts_with(p))
            {
                groups += 1;
                sequence.events.push(SequenceEvent::Group(line.into()));
            } else if line == "else"
                || ["else ", "and ", "option "]
                    .iter()
                    .any(|p| line.starts_with(p))
            {
                if groups == 0 {
                    return None;
                }
                sequence.events.push(SequenceEvent::Group(line.into()));
            } else {
                let (link, label) = line.split_once(':')?;
                let (a, code, b) = [
                    "-->>", "->>", "-->", "->", "--x", "-x", "--)", "-)", "-->", "<<->>",
                ]
                .iter()
                .filter_map(|&code| link.split_once(code).map(|(a, b)| (a, code, b)))
                .find(|(a, _, b)| {
                    valid_id(a.trim()) && valid_id(b.trim().trim_start_matches(['+', '-']))
                })?;
                let from = sequence.participant(a, None)?;
                let to = sequence.participant(b.trim().trim_start_matches(['+', '-']), None)?;
                let numbered = lines.contains(&"autonumber");
                let number = sequence
                    .events
                    .iter()
                    .filter(|x| matches!(x, SequenceEvent::Message { .. }))
                    .count()
                    + 1;
                let label = clean_label(label);
                let text = if numbered {
                    format!("{number}. {label}")
                } else {
                    label
                };
                sequence.events.push(SequenceEvent::Message {
                    from,
                    to,
                    text,
                    dashed: code.starts_with("--"),
                    arrow: code != "->" && code != "-->",
                });
            }
        }
        (groups == 0 && !sequence.ids.is_empty()).then_some(sequence)
    }

    fn draw(&self, limit: usize) -> Option<Vec<Vec<Span>>> {
        let label_width = |label: &str| label.lines().map(text::width).max().unwrap_or(0);
        let longest = self
            .events
            .iter()
            .map(|ev| match ev {
                SequenceEvent::Message { from, to, text, .. } => {
                    label_width(text).div_ceil(from.abs_diff(*to).max(1))
                }
                SequenceEvent::Note { text, .. } | SequenceEvent::Group(text) => label_width(text),
            })
            .max()
            .unwrap_or(0);
        let widths: Vec<_> = self
            .labels
            .iter()
            .map(|label| label_width(label) + 4)
            .collect();
        let slot = (widths.iter().copied().max().unwrap_or(5) + 4).max(longest + 4);
        let positions: Vec<_> = (0..widths.len()).map(|i| slot / 2 + i * slot).collect();
        let row_height = |ev: &SequenceEvent| {
            2 + match ev {
                SequenceEvent::Message { text, .. }
                | SequenceEvent::Note { text, .. }
                | SequenceEvent::Group(text) => text.lines().count().max(1),
            }
        };
        let top = self
            .labels
            .iter()
            .map(|label| label.lines().count())
            .max()
            .unwrap_or(1)
            + 2;
        let rows = self.events.iter().map(row_height).sum::<usize>() + top + 1;
        let cols = (slot * widths.len()).max(longest + 4).max(
            self.events
                .iter()
                .filter_map(|event| match event {
                    SequenceEvent::Message { from, to, text, .. } if from == to => {
                        Some(positions[*from] + label_width(text) + 3)
                    }
                    _ => None,
                })
                .max()
                .unwrap_or(0),
        );
        let mut canvas = Canvas::new(cols, rows, limit)?;
        for (i, label) in self.labels.iter().enumerate() {
            let x = positions[i];
            let mut labels: Vec<_> = label.lines().map(str::to_owned).collect();
            labels.resize(top - 2, String::new());
            canvas.rectangle((x - widths[i] / 2, 0), widths[i], &labels, Shape::Round);
            canvas.wire(&[(x, top), (x, rows - 1)]);
        }
        let mut row = top;
        for ev in &self.events {
            let height = row_height(ev);
            let y = row + height - 1;
            match ev {
                SequenceEvent::Message {
                    from,
                    to,
                    text,
                    dashed,
                    arrow,
                } => {
                    let (a, b) = (positions[*from], positions[*to]);
                    if from == to {
                        let right = (a + label_width(text).max(3) + 1).min(cols - 1);
                        canvas.wire(&[(a, y - 1), (right, y - 1), (right, y), (a, y)]);
                        canvas.label((a + 1, y), "◂", Role::Edge);
                    } else {
                        canvas.wire(&[(a, y), (b, y)]);
                        if *dashed {
                            for x in a.min(b) + 1..a.max(b) {
                                canvas.label((x, y), "╌", Role::Edge);
                            }
                        }
                        if *arrow {
                            canvas.label(
                                (if a < b { b - 1 } else { b + 1 }, y),
                                if a < b { "▸" } else { "◂" },
                                Role::Edge,
                            );
                        }
                    }
                    for (dy, label) in text.lines().enumerate() {
                        let indent = a.abs_diff(b).saturating_sub(text::width(label)) / 2;
                        canvas.label((a.min(b) + indent.max(1), row + dy), label, Role::Text);
                    }
                }
                SequenceEvent::Note { from, to, text } => {
                    let w = label_width(text) + 4;
                    let center = (positions[*from] + positions[*to]) / 2;
                    let x = center.saturating_sub(w / 2).min(cols - w);
                    canvas.rectangle(
                        (x, row),
                        w,
                        &text.lines().map(str::to_owned).collect::<Vec<_>>(),
                        Shape::Square,
                    );
                }
                SequenceEvent::Group(title) => {
                    canvas.label((0, row), &format!("╶─ {title} "), Role::Node);
                    let start = text::width(title) + 4;
                    if start < cols {
                        canvas.label((start, row), &"─".repeat(cols - start), Role::Node);
                    }
                }
            }
            row += height;
        }
        Some(canvas.finish())
    }
}

pub fn render(source: &str, limit: usize) -> Option<Vec<Vec<Span>>> {
    if source.len() > 48_000 {
        return None;
    }
    let mut lines = source
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with("%%"));
    let header = lines.next()?.trim_end_matches(';');
    if header == "sequenceDiagram" {
        return Sequence::parse(&lines.collect::<Vec<_>>())?.draw(limit);
    }
    let (name, args) = header
        .split_once(char::is_whitespace)
        .unwrap_or((header, ""));
    let (family, direction) = match name {
        "flowchart" | "graph" => (Family::Flow, Direction::parse(args.trim())?),
        "stateDiagram" | "stateDiagram-v2" => (Family::State, Direction::Down),
        "classDiagram" => (Family::Class, Direction::Down),
        "erDiagram" => (Family::Er, Direction::Down),
        _ => return None,
    };
    let lines: Vec<_> = lines.flat_map(statements).collect();
    Graph::parse(&lines, family, direction)?.draw(limit)
}

fn statements(line: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut quoted = false;
    let mut depth = 0_usize;
    for (i, ch) in line.char_indices() {
        match ch {
            '"' => quoted = !quoted,
            '(' | '[' | '{' if !quoted => depth += 1,
            ')' | ']' | '}' if !quoted => depth = depth.saturating_sub(1),
            ';' if !quoted && depth == 0 => {
                parts.push(line[start..i].trim());
                start = i + 1;
            }
            _ => (),
        }
    }
    parts.push(line[start..].trim().trim_end_matches(';').trim());
    parts.retain(|part| !part.is_empty());
    parts
}
