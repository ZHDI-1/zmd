use std::{
    borrow::Cow,
    collections::{HashMap, VecDeque},
};

use crate::{
    text::{self, Span},
    theme::Role,
};

use super::{
    canvas::{Canvas, Point, SEP_SOLID, Shape, Stroke},
    clean_label,
    glyphs::{ArrowDir, DiagramGlyphs},
    statements, wrap_lines, wrap_row, wrap_str,
};

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum Family {
    Flow,
    State,
    Class,
    Er,
}

#[derive(Clone, Copy, Default, Eq, PartialEq)]
pub(super) enum Direction {
    #[default]
    Down,
    Up,
    Right,
    Left,
}

impl Direction {
    pub(super) fn parse(text: &str) -> Option<Self> {
        match strip_comment(text).trim().to_ascii_uppercase().as_str() {
            "TD" | "TB" | "BR" | "V" => Some(Self::Down),
            "BT" | "^" => Some(Self::Up),
            "LR" | ">" => Some(Self::Right),
            "RL" | "<" => Some(Self::Left),
            "" if text.trim_start().starts_with("%%") => Some(Self::Down),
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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum StateEndpoint {
    Start,
    End,
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum NodeBadge {
    Custom(String),
    StateKind(String),
    Circle,
    StateStart,
    StateEnd,
    Junction,
    CrossCircle,
    TriangleUp,
    TriangleDown,
    LeanRight,
    LeanLeft,
    ForkJoin,
    Hourglass,
    Bolt,
}

impl NodeBadge {
    fn render<'a>(&'a self, glyphs: &'a DiagramGlyphs) -> Cow<'a, str> {
        match self {
            Self::Custom(text) => Cow::Borrowed(text.as_str()),
            Self::StateKind(kind) => Cow::Owned(format!(
                "{} {kind} {}",
                glyphs.box_draw.thick_h, glyphs.box_draw.thick_h
            )),
            Self::Circle => Cow::Borrowed(glyphs.uml.lollipop.as_ref()),
            Self::StateStart => Cow::Borrowed(glyphs.markers.state_start.as_ref()),
            Self::StateEnd => Cow::Borrowed(glyphs.markers.state_end.as_ref()),
            Self::Junction => Cow::Owned(format!("{} junction", glyphs.badges.junction)),
            Self::CrossCircle => Cow::Borrowed(glyphs.markers.cross_circle.as_ref()),
            Self::TriangleUp => Cow::Borrowed(glyphs.uml.hollow_up.as_ref()),
            Self::TriangleDown => Cow::Borrowed(glyphs.uml.hollow_down.as_ref()),
            Self::LeanRight => Cow::Owned(format!(
                "{} {}",
                glyphs.box_draw.diag_up, glyphs.arrows.thin_right
            )),
            Self::LeanLeft => Cow::Owned(format!(
                "{} {}",
                glyphs.arrows.thin_left, glyphs.box_draw.diag_down
            )),
            Self::ForkJoin => Cow::Borrowed(glyphs.box_draw.thick_h.as_ref()),
            Self::Hourglass => Cow::Borrowed(glyphs.badges.hourglass.as_ref()),
            Self::Bolt => Cow::Borrowed(glyphs.badges.bolt.as_ref()),
        }
    }
}

#[derive(Clone)]
enum MemberLine {
    Plain(String),
    Annotated(String, String),
}

impl MemberLine {
    fn render(&self, glyphs: &DiagramGlyphs) -> String {
        match self {
            Self::Plain(text) => text.clone(),
            Self::Annotated(field, comment) => {
                format!("{field} {} {comment}", glyphs.punct.em_dash)
            }
        }
    }
}

#[derive(Clone)]
struct Node {
    title: String,
    endpoint: Option<StateEndpoint>,
    explicit_title: bool,
    members: Vec<MemberLine>,
    methods: Vec<String>,
    annotations: Vec<String>,
    generic: String,
    badge: Option<NodeBadge>,
    badge_below: bool,
    shape: Shape,
}

impl Node {
    fn display_title<'a>(&'a self, glyphs: &'a DiagramGlyphs) -> Cow<'a, str> {
        match self.endpoint {
            Some(StateEndpoint::Start) => Cow::Borrowed(glyphs.markers.state_start.as_ref()),
            Some(StateEndpoint::End) => Cow::Borrowed(glyphs.markers.state_end.as_ref()),
            None => Cow::Borrowed(self.title.as_str()),
        }
    }

    fn labels(&self, glyphs: &DiagramGlyphs) -> Vec<String> {
        let mut result: Vec<String> = self
            .annotations
            .iter()
            .map(|name| {
                format!(
                    "{}{name}{}",
                    glyphs.punct.guillemet_open, glyphs.punct.guillemet_close
                )
            })
            .collect();
        if !self.badge_below
            && let Some(badge) = &self.badge
        {
            result.push(badge.render(glyphs).into_owned());
        }
        result.push(format!("{}{}", self.display_title(glyphs), self.generic));
        if self.badge_below
            && let Some(badge) = &self.badge
        {
            result.push(badge.render(glyphs).into_owned());
        }
        if !self.members.is_empty() {
            result.push(SEP_SOLID.into());
            result.extend(self.members.iter().map(|m| m.render(glyphs)));
        }
        if !self.methods.is_empty() {
            result.push(SEP_SOLID.into());
            result.extend(self.methods.iter().cloned());
        }
        result
            .iter()
            .flat_map(|line| line.split('\n').map(|text| text.trim_end().to_owned()))
            .collect()
    }

    fn member(&mut self, source: &str) {
        if let Some((annotation, tail)) = stereotype(source)
            && tail.trim().is_empty()
        {
            self.annotations.push(annotation);
            return;
        }
        let label = clean_label(source);
        let member = format_generics(&label);
        if member.contains('(') {
            self.methods.push(member);
        } else if !member.is_empty() {
            self.members.push(MemberLine::Plain(member));
        }
    }

    fn apply_metadata(&mut self, data: &Metadata) -> bool {
        if let Some(label) = metadata_text(data, "label") {
            self.title = clean_label(label);
            self.endpoint = None;
        }
        if let Some(shape) = metadata_text(data, "shape") {
            let Some((resolved, badge)) = metadata_shape(shape) else {
                return false;
            };
            self.shape = resolved;
            self.badge = badge;
        }
        if let Some(icon) = metadata_text(data, "icon") {
            self.shape = match metadata_text(data, "form") {
                Some("circle" | "rounded") => Shape::Round,
                _ => Shape::Square,
            };
            self.badge = Some(NodeBadge::Custom(format!("[icon: {}]", clean_label(icon))));
        } else if metadata_text(data, "img").is_some() {
            self.shape = Shape::Note;
            self.badge = Some(NodeBadge::Custom("[image]".into()));
        }
        if let Some(pos) = metadata_text(data, "pos") {
            self.badge_below = pos == "b";
        }
        true
    }
}

type Metadata = serde_yaml::Mapping;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum EdgeHead {
    Arrow,
    Cross,
    OpenDiamond,
    FilledDiamond,
    HollowTriangle,
    Lollipop,
    ErOnlyOne,
    ErZeroOrOne,
    ErOneOrMore,
    ErZeroOrMore,
    ErUnknown,
}

impl EdgeHead {
    fn canvas_glyph(self, dir: ArrowDir, is_start: bool, glyphs: &DiagramGlyphs) -> Cow<'_, str> {
        let u = &glyphs.uml;
        match self {
            Self::Arrow => Cow::Borrowed(glyphs.arrows.head(dir)),
            Self::HollowTriangle => Cow::Borrowed(u.hollow(dir)),
            Self::Cross => Cow::Borrowed(u.cross.as_ref()),
            Self::OpenDiamond => Cow::Borrowed(u.open_diamond.as_ref()),
            Self::FilledDiamond => Cow::Borrowed(u.filled_diamond.as_ref()),
            Self::Lollipop => Cow::Borrowed(u.lollipop.as_ref()),
            Self::ErOnlyOne => Cow::Borrowed(u.er_double_one.as_ref()),
            Self::ErZeroOrOne => Cow::Owned(if is_start {
                format!("{}{}", u.er_one, u.er_zero)
            } else {
                format!("{}{}", u.er_zero, u.er_one)
            }),
            Self::ErOneOrMore => Cow::Owned(if is_start {
                format!("{}{}", u.er_crow_left, u.er_one)
            } else {
                format!("{}{}", u.er_one, u.er_crow_right)
            }),
            Self::ErZeroOrMore => Cow::Owned(if is_start {
                format!("{}{}", u.er_crow_left, u.er_zero)
            } else {
                format!("{}{}", u.er_zero, u.er_crow_right)
            }),
            Self::ErUnknown => Cow::Borrowed("u"),
        }
    }

    fn outline_glyph(self, dir: ArrowDir, is_start: bool, glyphs: &DiagramGlyphs) -> String {
        let mark = self.canvas_glyph(dir, is_start, glyphs);
        match self {
            Self::ErOnlyOne => format!("{mark} 1 "),
            Self::ErZeroOrOne => format!("{mark} 0..1 "),
            Self::ErOneOrMore => format!("{mark} 1..* "),
            Self::ErZeroOrMore => format!("{mark} 0..* "),
            _ => mark.into_owned(),
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Connector {
    start: Option<EdgeHead>,
    end: Option<EdgeHead>,
    stroke: Stroke,
    span: usize,
}

#[derive(Clone)]
struct Edge {
    from: usize,
    to: usize,
    label: String,
    multiplicities: (Option<String>, Option<String>),
    start: Option<EdgeHead>,
    end: Option<EdgeHead>,
    stroke: Stroke,
    span: usize,
    id: Option<String>,
    metadata: Metadata,
    attachment: Option<NoteSide>,
}

#[derive(Clone, Copy)]
enum NoteSide {
    Left,
    Right,
}

impl Edge {
    fn new(
        from: usize,
        to: usize,
        connector: Connector,
        label: String,
        multiplicities: (Option<String>, Option<String>),
    ) -> Self {
        Self {
            from,
            to,
            label,
            multiplicities,
            start: connector.start,
            end: connector.end,
            stroke: connector.stroke,
            span: connector.span.max(1),
            id: None,
            metadata: Metadata::new(),
            attachment: None,
        }
    }

    fn has_label(&self) -> bool {
        !self.label.is_empty()
            || self.multiplicities.0.is_some()
            || self.multiplicities.1.is_some()
    }

    fn display_label(&self, glyphs: &DiagramGlyphs) -> String {
        if self.multiplicities.0.is_none() && self.multiplicities.1.is_none() {
            return self.label.clone();
        }
        let mut parts = Vec::new();
        if let Some(source) = &self.multiplicities.0 {
            parts.push(format!("[{source}]"));
        }
        if !self.label.is_empty() {
            parts.push(self.label.clone());
        } else if self.multiplicities.1.is_some() && !parts.is_empty() {
            parts.push(glyphs.punct.mid_dot.to_string());
        }
        if let Some(target) = &self.multiplicities.1 {
            parts.push(format!("[{target}]"));
        }
        parts.join(" ")
    }

    fn note_and_target(&self) -> Option<(usize, usize)> {
        match self.attachment? {
            NoteSide::Left => Some((self.from, self.to)),
            NoteSide::Right => Some((self.to, self.from)),
        }
    }

    fn wire(&self, canvas: &mut Canvas, points: &[Point]) {
        match self.stroke {
            Stroke::Solid => canvas.wire_styled(points, false),
            Stroke::Dashed => canvas.wire_styled(points, true),
            stroke => canvas.wire_stroke(points, stroke),
        }
    }

    fn outline(&self, target: &str, glyphs: &DiagramGlyphs) -> String {
        let bx = &glyphs.box_draw;
        let wire: &str = match self.stroke {
            Stroke::Solid => &bx.h,
            Stroke::Dashed => &bx.msg_dash_h,
            Stroke::Thick => &bx.thick_h,
            Stroke::Invisible => " ",
        };
        let start = self
            .start
            .map_or_else(String::new, |head| head.outline_glyph(ArrowDir::Left, true, glyphs));
        let end = self
            .end
            .map_or_else(String::new, |head| head.outline_glyph(ArrowDir::Right, false, glyphs));
        let display = self.display_label(glyphs);
        if display.is_empty() {
            format!("{start}{wire}{wire}{end} {target}")
        } else {
            let label = display.replace('\n', " ");
            format!("{start}{wire}({label}){wire}{end} {target}")
        }
    }
}

struct Subgraph {
    id: Option<String>,
    title: String,
    nodes: Vec<usize>,
    parent: Option<usize>,
    direction: Option<Direction>,
    boundary: Option<usize>,
    collapsed: bool,
    region: bool,
}

struct Scope {
    group: usize,
    region: Option<usize>,
    regions: usize,
}

enum Block {
    Class(usize),
    Entity(usize, String),
    Note {
        target: usize,
        left: bool,
        body: Vec<String>,
    },
}

#[derive(Default)]
pub(super) struct Graph {
    indices: HashMap<String, usize>,
    nodes: Vec<Node>,
    edges: Vec<Edge>,
    subgraphs: Vec<Subgraph>,
    node_group: Vec<Option<usize>>,
    direction: Direction,
}

impl Graph {
    fn node(
        &mut self,
        id: &str,
        title: Option<String>,
        shape: Shape,
        group: Option<usize>,
    ) -> usize {
        if let Some(&index) = self.indices.get(id) {
            if let Some(title) = title {
                self.nodes[index].title = title;
                self.nodes[index].explicit_title = true;
                self.nodes[index].shape = shape;
            }
            if self.node_group[index].is_none()
                && let Some(g) = group
            {
                self.node_group[index] = Some(g);
                self.subgraphs[g].nodes.push(index);
            }
            return index;
        }
        let index = self.nodes.len();
        self.indices.insert(id.into(), index);
        self.nodes.push(Node {
            explicit_title: title.is_some(),
            title: title.unwrap_or_else(|| id.into()),
            endpoint: None,
            members: Vec::new(),
            methods: Vec::new(),
            annotations: Vec::new(),
            generic: String::new(),
            badge: None,
            badge_below: false,
            shape,
        });
        self.node_group.push(group);
        if let Some(g) = group {
            self.subgraphs[g].nodes.push(index);
        }
        index
    }

    fn add_group(
        &mut self,
        id: Option<String>,
        title: String,
        parent: Option<usize>,
        region: bool,
    ) -> usize {
        let index = self.subgraphs.len();
        self.subgraphs.push(Subgraph {
            id,
            title,
            nodes: Vec::new(),
            parent,
            direction: None,
            boundary: None,
            collapsed: false,
            region,
        });
        index
    }

    fn next_region(&mut self, scope: &mut Scope) {
        let parent = Some(scope.group);
        if scope.region.is_none() {
            let first = self.add_group(None, "Region 1".into(), parent, true);
            let nodes = std::mem::take(&mut self.subgraphs[scope.group].nodes);
            for &node in &nodes {
                self.node_group[node] = Some(first);
            }
            self.subgraphs[first].nodes = nodes;
            for child in &mut self.subgraphs[..first] {
                if child.parent == parent {
                    child.parent = Some(first);
                }
            }
            scope.regions = 1;
        }
        scope.regions += 1;
        let region = self.add_group(None, format!("Region {}", scope.regions), parent, true);
        scope.region = Some(region);
    }

    fn operand<'a>(
        &mut self,
        input: &'a str,
        start: bool,
        family: Family,
        group: Option<usize>,
    ) -> Option<(usize, &'a str)> {
        let input = input.trim_start();
        if family == Family::State
            && let Some(tail) = input.strip_prefix("[*]")
        {
            let id = format!("\0state:{group:?}:{start}");
            let idx = self.node(&id, Some("[*]".into()), Shape::Round, group);
            self.nodes[idx].endpoint = Some(if start {
                StateEndpoint::Start
            } else {
                StateEndpoint::End
            });
            return Some((idx, tail));
        }
        let (id, mut rest) = operand_id(input, family)?;
        let mut generic = None;
        if family == Family::Class
            && let Some((name, tail)) = generic_suffix(rest)
        {
            generic = Some(name);
            rest = tail;
        }
        let default_shape = if family == Family::State {
            Shape::Round
        } else {
            Shape::Square
        };
        let (title, shape, legacy_badge, tail) = if family == Family::Flow {
            legacy_shape(rest)?.unwrap_or((None, default_shape, None, rest))
        } else if matches!(family, Family::Class | Family::Er)
            && let Some((label, tail)) = rest
                .trim_start()
                .strip_prefix('[')
                .and_then(|s| delimited_label(s, "]"))
        {
            (Some(clean_label(label)), default_shape, None, tail)
        } else {
            (None, default_shape, None, rest)
        };
        let node = self.node(id, title, shape, group);
        if let Some(badge) = legacy_badge {
            self.nodes[node].badge = Some(badge);
        }
        let mut tail = tail;
        if let Some(generic) = generic {
            self.nodes[node].generic = generic;
        } else if family == Family::Class
            && let Some((generic, rest)) = generic_suffix(tail)
        {
            self.nodes[node].generic = generic;
            tail = rest;
        }
        if family == Family::Flow && tail.trim_start().starts_with("@{") {
            let (data, rest) = parse_metadata(tail.trim_start())?;
            if !self.nodes[node].apply_metadata(&data) {
                return None;
            }
            tail = rest;
        }
        Some((node, skip_classes(tail)))
    }

    fn operand_group<'a>(
        &mut self,
        input: &'a str,
        start: bool,
        family: Family,
        group: Option<usize>,
    ) -> Option<(Vec<usize>, &'a str)> {
        let (first, mut tail) = self.operand(input, start, family, group)?;
        let mut nodes = vec![first];
        if family == Family::Flow {
            while let Some(next) = tail.trim_start().strip_prefix('&') {
                let (node, rest) = self.operand(next, start, family, group)?;
                nodes.push(node);
                if nodes.len() > 96 {
                    return None;
                }
                tail = rest;
            }
        }
        Some((nodes, tail.trim_start()))
    }

    fn graph_line(&mut self, line: &str, family: Family, group: Option<usize>) -> Option<()> {
        let first_implicit = self.nodes.len();
        let (mut lefts, mut rest) = self.operand_group(line, true, family, group)?;
        if let Some(description) = rest.strip_prefix(':').filter(|_| !rest.starts_with(":::")) {
            let &[node] = lefts.as_slice() else {
                return None;
            };
            match family {
                Family::Class => self.nodes[node].member(description.trim()),
                Family::State => {
                    let description = clean_label(description);
                    let node = &mut self.nodes[node];
                    if node.explicit_title {
                        node.title.push('\n');
                        node.title.push_str(&description);
                    } else {
                        node.title = description;
                        node.explicit_title = true;
                    }
                }
                _ => return None,
            }
            return Some(());
        }
        while !rest.is_empty() {
            let mut multiplicities = (None, None);
            let mut edge_id = None;
            if family == Family::Class
                && let Some((label, next)) = quoted(rest, '"')
            {
                multiplicities.0 = Some(clean_label(label));
                rest = next.trim_start();
            }
            if family == Family::Flow
                && let Some((id, next)) = operand_id(rest, family)
                && let Some(tail) = next.strip_prefix('@')
            {
                edge_id = Some(id);
                rest = tail.trim_start();
            }
            let (connector, mut next, mut label) = match family {
                Family::Flow => flow_connection(rest)?,
                Family::Class => {
                    let (connector, next) = class_connection(rest)?;
                    (connector, next, String::new())
                }
                Family::Er => {
                    let (connector, next) = er_connection(rest)?;
                    (connector, next, String::new())
                }
                Family::State => (
                    Connector {
                        end: Some(EdgeHead::Arrow),
                        ..Connector::default()
                    },
                    rest.strip_prefix("-->")?,
                    String::new(),
                ),
            };
            next = next.trim_start();
            if family == Family::Flow
                && let Some(after) = next.strip_prefix('|')
            {
                let (edge_label, remaining) = delimited_label(after, "|")?;
                label = clean_label(edge_label);
                next = remaining;
            }
            if family == Family::Class
                && let Some((label, tail)) = quoted(next, '"')
            {
                multiplicities.1 = Some(clean_label(label));
                next = tail;
            }
            let (rights, after) = self.operand_group(next, false, family, group)?;
            rest = after;
            if let Some(edge_label) = rest.strip_prefix(':').filter(|_| family != Family::Flow) {
                label = clean_label(edge_label);
                rest = "";
            } else if family == Family::Er {
                return None;
            }
            if self.edges.len() + lefts.len() * rights.len() > 200 {
                return None;
            }
            let lollipop_start = connector.start == Some(EdgeHead::Lollipop);
            let lollipop_end = connector.end == Some(EdgeHead::Lollipop);
            for (i, &left) in lefts.iter().enumerate() {
                for (j, &right) in rights.iter().enumerate() {
                    let from = if lollipop_start {
                        self.lollipop(left, first_implicit, group)
                    } else {
                        left
                    };
                    let to = if lollipop_end {
                        self.lollipop(right, first_implicit, group)
                    } else {
                        right
                    };
                    let mut edge = Edge::new(from, to, connector, label.clone(), multiplicities.clone());
                    if i + 1 == lefts.len() && j == 0 {
                        edge.id = edge_id.map(str::to_owned);
                    }
                    self.edges.push(edge);
                }
            }
            lefts = rights;
        }
        Some(())
    }

    fn lollipop(&mut self, node: usize, first_implicit: usize, group: Option<usize>) -> usize {
        // An implicit port may be adopted by the first occurrence. Later occurrences and
        // declared classes keep their own identity when the same name denotes a port.
        if node >= first_implicit && self.nodes[node].shape == Shape::Square {
            self.nodes[node].shape = Shape::Round;
            return node;
        }
        let id = format!("\0port:{}", self.nodes.len());
        self.node(
            &id,
            Some(self.nodes[node].title.clone()),
            Shape::Round,
            group,
        )
    }

    fn note(&mut self, text: String, target: Option<usize>, left: bool, group: Option<usize>) {
        let id = format!("\0note:{}", self.nodes.len());
        let note = self.node(&id, Some(text), Shape::Note, group);
        if let Some(target) = target {
            let (from, to) = if left { (note, target) } else { (target, note) };
            let connector = Connector {
                stroke: Stroke::Dashed,
                ..Connector::default()
            };
            let mut edge = Edge::new(from, to, connector, String::new(), (None, None));
            edge.attachment = Some(if left {
                NoteSide::Left
            } else {
                NoteSide::Right
            });
            self.edges.push(edge);
        }
    }

    fn finish_metadata(
        &mut self,
        pending: Vec<(String, Metadata, Option<usize>)>,
        family: Family,
    ) -> Option<()> {
        for (id, data, group) in pending {
            if let Some(edge) = self
                .edges
                .iter_mut()
                .find(|edge| edge.id.as_deref() == Some(&id))
            {
                edge.metadata.extend(data);
            } else if let Some(subgraph) = self
                .subgraphs
                .iter_mut()
                .find(|sg| sg.id.as_deref() == Some(&id))
            {
                if let Some(view) = metadata_text(&data, "view") {
                    subgraph.collapsed = view == "collapsed";
                }
                if let Some(title) = metadata_text(&data, "label") {
                    subgraph.title = clean_label(title);
                }
            } else {
                let node = self.node(&id, None, Shape::Square, group);
                if !self.nodes[node].apply_metadata(&data) {
                    return None;
                }
            }
        }
        if family == Family::Class {
            return Some(());
        }
        for index in 0..self.subgraphs.len() {
            let sg = &self.subgraphs[index];
            let boundary = sg.id.as_ref().and_then(|id| self.indices.get(id).copied());
            let boundary = if boundary.is_none() && sg.collapsed {
                let id = sg.id.clone().unwrap_or_default();
                Some(self.node(&id, None, Shape::DoubleSquare, None))
            } else {
                boundary
            };
            if let Some(node) = boundary {
                let sg = &self.subgraphs[index];
                if sg.id.as_deref() == Some(&sg.title) {
                    self.subgraphs[index].title = self.nodes[node].title.clone();
                } else if family == Family::State && self.nodes[node].explicit_title {
                    self.subgraphs[index].title.push('\n');
                    self.subgraphs[index]
                        .title
                        .push_str(&self.nodes[node].title);
                }
                if let Some(old_group) = self.node_group[node] {
                    self.subgraphs[old_group]
                        .nodes
                        .retain(|&member| member != node);
                }
                let sg = &mut self.subgraphs[index];
                sg.boundary = Some(node);
                self.node_group[node] = sg.parent;
                self.nodes[node].title.clone_from(&sg.title);
                self.nodes[node].shape = Shape::DoubleSquare;
            }
        }
        Some(())
    }

    pub(super) fn parse(lines: &[&str], family: Family, direction: Direction) -> Option<Self> {
        let mut graph = Self {
            direction,
            ..Self::default()
        };
        let mut scopes: Vec<Scope> = Vec::new();
        let mut block = None;
        let mut metadata = Vec::new();
        let mut lines: VecDeque<_> = lines.iter().copied().map(Cow::Borrowed).collect();
        while let Some(raw) = lines.pop_front() {
            let mut line = raw.trim();
            let group = scopes
                .last()
                .map(|scope| scope.region.unwrap_or(scope.group));
            let mut multiline;
            if family == Family::Flow
                && let Some(separator) = flow_continuation(line)
            {
                multiline = line.to_owned();
                multiline.push(separator);
                multiline.push_str(lines.pop_front()?.trim());
                for _ in 0..96 {
                    let Some(separator) = flow_continuation(&multiline) else {
                        break;
                    };
                    multiline.push(separator);
                    multiline.push_str(lines.pop_front()?.trim());
                }
                if flow_continuation(&multiline).is_some() {
                    return None;
                }
                line = &multiline;
            }
            line = strip_comment(line).trim();
            if line.is_empty() {
                continue;
            }
            if let Some(Block::Note { target, left, body }) = &mut block {
                if line.eq_ignore_ascii_case("end note") {
                    graph.note(
                        body.join(
                            "
",
                        ),
                        Some(*target),
                        *left,
                        group,
                    );
                    block = None;
                } else {
                    body.push(clean_label(line));
                }
            } else if let Some(active) = &mut block {
                if block_line(&mut graph, active, line)? {
                    block = None;
                }
            } else if let Some(value) = keyword(line, "direction") {
                let direction = Direction::parse(value)?;
                if let Some(g) = group {
                    graph.subgraphs[g].direction = Some(direction);
                } else {
                    graph.direction = direction;
                }
            } else if is_directive(line, family) {
                continue;
            } else if matches!(family, Family::Flow | Family::Er)
                && let Some(spec) = keyword(line, "subgraph")
            {
                let (id, title) = group_title(spec, family)?;
                let group = graph.add_group(id, title, group, false);
                scopes.push(Scope {
                    group,
                    region: None,
                    regions: 0,
                });
            } else if (family == Family::Flow && line == "end")
                || (family == Family::Er && line.eq_ignore_ascii_case("end"))
            {
                scopes.pop()?;
            } else if matches!(family, Family::Class | Family::State)
                && let Some(tail) = line.strip_prefix('}')
            {
                scopes.pop()?;
                if !tail.trim().is_empty() {
                    lines.push_front(Cow::Owned(tail.trim().to_owned()));
                }
            } else if family == Family::State && line == "--" {
                graph.next_region(scopes.last_mut()?);
            } else if family == Family::State
                && let Some(spec) = keyword(line, "state")
            {
                let (id, title, tail) = state_declaration(spec)?;
                if let Some(body) = tail.strip_prefix('{') {
                    let group = graph.add_group(
                        Some(id.to_owned()),
                        title.unwrap_or_else(|| id.into()),
                        group,
                        false,
                    );
                    scopes.push(Scope {
                        group,
                        region: None,
                        regions: 0,
                    });
                    enqueue_scope_body(body, &mut lines);
                } else {
                    let kind = state_kind(tail)?;
                    let node = graph.node(
                        id,
                        title,
                        if kind == Some("choice") {
                            Shape::Diamond
                        } else {
                            Shape::Round
                        },
                        group,
                    );
                    if let Some(kind) = kind {
                        graph.nodes[node].shape = if kind == "choice" {
                            Shape::Diamond
                        } else {
                            Shape::DoubleSquare
                        };
                        if kind != "choice" {
                            graph.nodes[node].badge = Some(NodeBadge::StateKind(kind.to_owned()));
                        }
                    }
                }
            } else if family == Family::State
                && let Some(spec) = keyword(line, "note")
            {
                let (left, target) = if let Some(tail) = phrase(spec, "left of") {
                    (true, tail)
                } else {
                    (false, phrase(spec, "right of")?)
                };
                let (target, rest) = graph.operand(target, true, family, group)?;
                let rest = rest.trim_start();
                if let Some(body) = rest.strip_prefix(':') {
                    graph.note(clean_label(body), Some(target), left, group);
                } else if rest.is_empty() {
                    block = Some(Block::Note {
                        target,
                        left,
                        body: Vec::new(),
                    });
                } else {
                    return None;
                }
            } else if family == Family::Class
                && let Some(spec) = keyword(line, "namespace")
            {
                let (name, tail) = split_unquoted(spec, '{')?;
                let (id, title) = group_title(name.trim(), family)?;
                let group = graph.add_group(id, title, group, false);
                scopes.push(Scope {
                    group,
                    region: None,
                    regions: 0,
                });
                enqueue_scope_body(tail, &mut lines);
            } else if family == Family::Class
                && let Some(spec) = keyword(line, "class")
            {
                let (node, rest) = graph.operand(spec, true, family, group)?;
                let mut rest = rest.trim_start();
                if let Some((annotation, tail)) = stereotype(rest) {
                    graph.nodes[node].annotations.push(annotation);
                    rest = tail.trim_start();
                }
                if let Some(body) = rest.strip_prefix('{') {
                    let mut active = Block::Class(node);
                    if !block_line(&mut graph, &mut active, body)? {
                        block = Some(active);
                    }
                } else if !skip_classes(rest).trim().is_empty() {
                    return None;
                }
            } else if family == Family::Class
                && let Some((annotation, rest)) = stereotype(line)
            {
                let (node, tail) = graph.operand(rest, true, family, group)?;
                if !tail.trim().is_empty() {
                    return None;
                }
                graph.nodes[node].annotations.push(annotation);
            } else if family == Family::Class
                && let Some(spec) = keyword(line, "note")
            {
                let (target, body) = if let Some(spec) = keyword(spec, "for") {
                    let (node, body) = graph.operand(spec, true, family, group)?;
                    (Some(node), body.trim_start())
                } else {
                    (None, spec)
                };
                let (body, tail) = quoted(body, '"')?;
                if !tail.trim().is_empty() {
                    return None;
                }
                graph.note(clean_label(body), target, false, group);
            } else if family == Family::Er
                && let Some((id, body)) = entity_block(line)
            {
                let (node, tail) = graph.operand(id, true, family, group)?;
                if !tail.trim().is_empty() {
                    return None;
                }
                let mut active = Block::Entity(node, String::new());
                if !block_line(&mut graph, &mut active, body)? {
                    block = Some(active);
                }
            } else if family == Family::Flow
                && let Some((id, rest)) = operand_id(line, family)
                && rest.trim_start().starts_with("@{")
                && let (data, tail) = parse_metadata(rest.trim_start())?
                && skip_classes(tail).trim().is_empty()
            {
                if data
                    .keys()
                    .any(|key| matches!(key.as_str(), Some("shape" | "label" | "icon" | "img")))
                    && !data.contains_key("view")
                {
                    let node = graph.node(id, None, Shape::Square, group);
                    if !graph.nodes[node].apply_metadata(&data) {
                        return None;
                    }
                } else {
                    metadata.push((id.to_owned(), data, group));
                }
            } else {
                graph.graph_line(line, family, group)?;
            }
            if graph.nodes.len() > 96
                || graph.edges.len() > 200
                || graph.subgraphs.len() > 96
                || scopes.len() > 24
                || metadata.len() > 400
            {
                return None;
            }
        }
        if block.is_some() || !scopes.is_empty() {
            return None;
        }
        graph.finish_metadata(metadata, family)?;
        (graph.nodes.len() <= 96 && (!graph.nodes.is_empty() || !graph.subgraphs.is_empty()))
            .then_some(graph)
    }

    fn layers_for(&self, direction: Direction) -> Vec<Vec<usize>> {
        let n = self.nodes.len();
        let mut outgoing = vec![Vec::new(); n];
        let mut indegree = vec![0_usize; n];
        for edge in &self.edges {
            if edge.from == edge.to || (!direction.horizontal() && edge.attachment.is_some()) {
                continue;
            }
            let (from, to) = if direction == Direction::Left && edge.attachment.is_some() {
                (edge.to, edge.from)
            } else {
                (edge.from, edge.to)
            };
            outgoing[from].push((to, edge.span));
            indegree[to] += 1;
        }
        let orig_indegree = indegree.clone();
        let mut queue: VecDeque<_> = indegree
            .iter()
            .enumerate()
            .filter_map(|(i, &degree)| (degree == 0).then_some(i))
            .collect();
        let mut ranks = vec![0_usize; n];
        let mut visited = vec![false; n];
        for first in 0..n {
            if queue.is_empty() && !visited[first] {
                queue.push_back(first);
            }
            while let Some(index) = queue.pop_front() {
                if visited[index] {
                    continue;
                }
                visited[index] = true;
                for &(next, span) in &outgoing[index] {
                    if visited[next] {
                        continue;
                    }
                    ranks[next] = ranks[next].max(ranks[index] + span);
                    indegree[next] = indegree[next].saturating_sub(1);
                    if indegree[next] == 0 {
                        queue.push_back(next);
                    }
                }
            }
        }
        // Source-node rank tightening: pull zero-indegree nodes (e.g. Watchdog sidecars)
        // down to just above their earliest consumer instead of pinning them at rank 0.
        for node in 0..n {
            if orig_indegree[node] == 0 && !outgoing[node].is_empty() {
                if let Some(latest) = outgoing[node]
                    .iter()
                    .map(|&(child, span)| ranks[child].saturating_sub(span))
                    .min()
                    && latest > ranks[node]
                {
                    ranks[node] = latest;
                }
            }
        }
        if !direction.horizontal() {
            for edge in &self.edges {
                if let Some((note, target)) = edge.note_and_target() {
                    ranks[note] = ranks[target];
                }
            }
        }
        let count = ranks.iter().max().copied().unwrap_or(0) + 1;
        let mut layers = vec![Vec::new(); count];
        for (node, rank) in ranks.into_iter().enumerate() {
            layers[rank].push(node);
        }
        layers.retain(|l| !l.is_empty());
        if direction.reverse() {
            layers.reverse();
        }
        layers
    }

    /// Compute contiguous vertical layer bands for subgraphs when the subgraph dependency graph
    /// is acyclic. Returns `(layers, bands)` where each band is `(subgraph_idx, start_rank, end_rank)`.
    fn layered_with_subgraphs(
        &self,
        direction: Direction,
    ) -> Option<(Vec<Vec<usize>>, Vec<(usize, usize, usize)>)> {
        let active_groups: Vec<usize> = self
            .subgraphs
            .iter()
            .enumerate()
            .filter_map(|(i, sg)| (!sg.nodes.is_empty()).then_some(i))
            .collect();
        if active_groups.is_empty() {
            return None;
        }
        // Build unit list: each non-empty subgraph is one unit; each ungrouped node is a unit.
        #[derive(Clone, Copy)]
        enum Unit {
            Group(usize),
            Node(usize),
        }
        let mut units: Vec<Unit> = Vec::new();
        let mut group_to_unit: HashMap<usize, usize> = HashMap::new();
        let mut node_to_unit: Vec<usize> = vec![0; self.nodes.len()];
        // Interleave units in first-appearance order.
        let mut seen_group = vec![false; self.subgraphs.len()];
        for n in 0..self.nodes.len() {
            if let Some(g) = self.node_group[n] {
                if !seen_group[g] {
                    seen_group[g] = true;
                    let u = units.len();
                    units.push(Unit::Group(g));
                    group_to_unit.insert(g, u);
                }
                node_to_unit[n] = group_to_unit[&g];
            } else {
                let u = units.len();
                units.push(Unit::Node(n));
                node_to_unit[n] = u;
            }
        }
        let ucount = units.len();
        let mut u_out: Vec<Vec<usize>> = vec![Vec::new(); ucount];
        let mut u_in: Vec<usize> = vec![0; ucount];
        for e in &self.edges {
            let uf = node_to_unit[e.from];
            let ut = node_to_unit[e.to];
            if uf != ut && !u_out[uf].contains(&ut) {
                u_out[uf].push(ut);
                u_in[ut] += 1;
            }
        }
        // Deterministic topological sort (smallest unit index first to preserve author order).
        let mut ready: Vec<usize> = (0..ucount).filter(|&u| u_in[u] == 0).collect();
        let mut order: Vec<usize> = Vec::with_capacity(ucount);
        let mut indeg = u_in.clone();
        while !ready.is_empty() {
            ready.sort_unstable();
            let u = ready.remove(0);
            order.push(u);
            for &next in &u_out[u] {
                indeg[next] = indeg[next].saturating_sub(1);
                if indeg[next] == 0 {
                    ready.push(next);
                }
            }
        }
        if order.len() != ucount {
            // Cyclic dependencies between subgraphs: fall back to standard layering.
            return None;
        }
        let mut layers: Vec<Vec<usize>> = Vec::new();
        let mut bands: Vec<(usize, usize, usize)> = Vec::new();
        let mut pending_free: Vec<usize> = Vec::new();
        let flush_free = |pending: &mut Vec<usize>, layers: &mut Vec<Vec<usize>>| {
            if !pending.is_empty() {
                layers.push(std::mem::take(pending));
            }
        };
        for u in order {
            match units[u] {
                Unit::Node(n) => {
                    // Only combine ungrouped nodes if no edge connects pending_free to n.
                    let depends = pending_free
                        .iter()
                        .any(|&p| self.edges.iter().any(|e| e.from == p && e.to == n));
                    if depends {
                        flush_free(&mut pending_free, &mut layers);
                    }
                    pending_free.push(n);
                }
                Unit::Group(g) => {
                    flush_free(&mut pending_free, &mut layers);
                    let members = &self.subgraphs[g].nodes;
                    let local_idx: HashMap<usize, usize> =
                        members.iter().enumerate().map(|(i, &n)| (n, i)).collect();
                    let m = members.len();
                    let mut out = vec![Vec::new(); m];
                    let mut ind = vec![0_usize; m];
                    for e in &self.edges {
                        if e.from != e.to
                            && let (Some(&lf), Some(&lt)) =
                                (local_idx.get(&e.from), local_idx.get(&e.to))
                        {
                            out[lf].push((lt, e.span));
                            ind[lt] += 1;
                        }
                    }
                    let orig_ind = ind.clone();
                    let mut q: VecDeque<usize> = (0..m).filter(|&i| ind[i] == 0).collect();
                    let mut lranks = vec![0_usize; m];
                    let mut vis = vec![false; m];
                    for first in 0..m {
                        if q.is_empty() && !vis[first] {
                            q.push_back(first);
                        }
                        while let Some(cur) = q.pop_front() {
                            if vis[cur] {
                                continue;
                            }
                            vis[cur] = true;
                            for &(nx, span) in &out[cur] {
                                if vis[nx] {
                                    continue;
                                }
                                lranks[nx] = lranks[nx].max(lranks[cur] + span);
                                ind[nx] = ind[nx].saturating_sub(1);
                                if ind[nx] == 0 {
                                    q.push_back(nx);
                                }
                            }
                        }
                    }
                    // Local source tightening inside the subgraph (e.g. WD right above FSM).
                    for i in 0..m {
                        if orig_ind[i] == 0 && !out[i].is_empty() {
                            if let Some(latest) = out[i]
                                .iter()
                                .map(|&(child, span)| lranks[child].saturating_sub(span))
                                .min()
                                && latest > lranks[i]
                            {
                                lranks[i] = latest;
                            }
                        }
                    }
                    let lcount = lranks.iter().max().copied().unwrap_or(0) + 1;
                    let mut local_layers = vec![Vec::new(); lcount];
                    for (i, r) in lranks.into_iter().enumerate() {
                        local_layers[r].push(members[i]);
                    }
                    local_layers.retain(|l| !l.is_empty());
                    let start_r = layers.len();
                    layers.extend(local_layers);
                    let end_r = layers.len().saturating_sub(1);
                    bands.push((g, start_r, end_r));
                }
            }
        }
        flush_free(&mut pending_free, &mut layers);
        if direction.reverse() {
            let total = layers.len();
            layers.reverse();
            for (_, s, e) in &mut bands {
                let ns = total - 1 - *e;
                let ne = total - 1 - *s;
                *s = ns;
                *e = ne;
            }
            bands.sort_by_key(|&(_, s, _)| s);
        }
        Some((layers, bands))
    }
}

impl Graph {
    fn order_layers(&self, layers: &mut [Vec<usize>]) {
        let mut pos = vec![0_usize; self.nodes.len()];
        for layer in layers.iter() {
            for (i, &n) in layer.iter().enumerate() {
                pos[n] = i;
            }
        }
        let mut parents = vec![Vec::new(); self.nodes.len()];
        let mut children = vec![Vec::new(); self.nodes.len()];
        for e in &self.edges {
            if e.from != e.to {
                children[e.from].push(e.to);
                parents[e.to].push(e.from);
            }
        }
        for _ in 0..3 {
            for r in 1..layers.len() {
                let mut scored: Vec<(usize, usize, usize)> = layers[r]
                    .iter()
                    .enumerate()
                    .map(|(orig, &n)| {
                        let nb: Vec<usize> = parents[n].iter().map(|&p| pos[p]).collect();
                        let score = if nb.is_empty() {
                            orig * 100
                        } else {
                            nb.iter().sum::<usize>() * 100 / nb.len()
                        };
                        (score, orig, n)
                    })
                    .collect();
                scored.sort_by_key(|&(s, o, _)| (s, o));
                layers[r] = scored.into_iter().map(|(_, _, n)| n).collect();
                for (i, &n) in layers[r].iter().enumerate() {
                    pos[n] = i;
                }
            }
            for r in (0..layers.len().saturating_sub(1)).rev() {
                let mut scored: Vec<(usize, usize, usize)> = layers[r]
                    .iter()
                    .enumerate()
                    .map(|(orig, &n)| {
                        let nb: Vec<usize> = children[n].iter().map(|&c| pos[c]).collect();
                        let score = if nb.is_empty() {
                            orig * 100
                        } else {
                            nb.iter().sum::<usize>() * 100 / nb.len()
                        };
                        (score, orig, n)
                    })
                    .collect();
                scored.sort_by_key(|&(s, o, _)| (s, o));
                layers[r] = scored.into_iter().map(|(_, _, n)| n).collect();
                for (i, &n) in layers[r].iter().enumerate() {
                    pos[n] = i;
                }
            }
        }
    }

    pub(super) fn draw(
        &self,
        limit: usize,
        glyphs: &DiagramGlyphs,
    ) -> Result<Vec<Vec<Span>>, String> {
        let structured = self.subgraphs.iter().any(|sg| {
            sg.parent.is_some()
                || sg.direction.is_some()
                || sg.boundary.is_some()
                || sg.nodes.is_empty()
                || sg.title.contains('\n')
        }) || (!self.subgraphs.is_empty()
            && (self.edges.iter().any(|edge| edge.attachment.is_some())
                || self.layered_with_subgraphs(self.direction).is_none()));
        let rows = if structured {
            let groups = GroupLayout::new(self);
            groups.draw_scope(None, self.direction, limit, glyphs)?
        } else {
            self.draw_layout(limit, glyphs)?
        };

        Ok(bounded_rows(rows, limit, &glyphs.punct.fallback_char))
    }

    fn place_notes(&self, layers: &mut [Vec<usize>]) {
        for edge in &self.edges {
            let Some((note, target)) = edge.note_and_target() else {
                continue;
            };
            for layer in layers.iter_mut() {
                let Some(pos) = layer.iter().position(|&node| node == note) else {
                    continue;
                };
                layer.remove(pos);
                if let Some(target) = layer.iter().position(|&node| node == target) {
                    layer.insert(
                        target + usize::from(matches!(edge.attachment, Some(NoteSide::Right))),
                        note,
                    );
                } else {
                    layer.insert(pos, note);
                }
                break;
            }
        }
    }

    fn draw_layout(
        &self,
        limit: usize,
        glyphs: &DiagramGlyphs,
    ) -> Result<Vec<Vec<Span>>, String> {
        let mut last_err = String::new();
        let has_subgraphs = self.subgraphs.iter().any(|sg| !sg.nodes.is_empty());
        if self.direction.horizontal() && !has_subgraphs {
            match self.draw_horizontal(self.direction, limit, glyphs) {
                Ok(rows) => return Ok(rows),
                Err(err) => last_err = err,
            }
        }
        let vertical = match self.direction {
            Direction::Right => Direction::Down,
            Direction::Left => Direction::Up,
            other => other,
        };
        let has_labels = self.edges.iter().any(Edge::has_label);
        // Progressive compaction ladder: airy unwrapped -> wrapped intermediate-rank edge labels
        // -> [1] callout badges + legend below diagram.
        let attempts: &[(Option<usize>, Option<usize>, usize, usize, bool)] = &[
            (None, None, 4, 4, false),
            (Some(32), Some(28), 3, 4, false),
            (Some(24), Some(22), 2, 4, false),
            (Some(18), Some(18), 2, 4, false),
            (Some(15), Some(14), 2, 2, false),
            (Some(24), None, 2, 4, true),
            (Some(18), None, 2, 4, true),
            (Some(14), None, 1, 2, true),
            (Some(10), None, 1, 2, true),
        ];
        for &(node_wrap, edge_wrap, cross_gap, box_pad, legend) in attempts {
            if legend && !has_labels {
                continue;
            }
            match self.draw_vertical(
                vertical, limit, node_wrap, edge_wrap, cross_gap, box_pad, legend, glyphs,
            ) {
                Ok(rows) => return Ok(rows),
                Err(err) => last_err = err,
            }
        }
        if limit >= 12 {
            return Ok(self.draw_outline(limit, glyphs));
        }
        Err(last_err)
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_vertical(
        &self,
        direction: Direction,
        limit: usize,
        node_wrap: Option<usize>,
        edge_wrap: Option<usize>,
        cross_gap: usize,
        box_pad: usize,
        use_legend: bool,
        glyphs: &DiagramGlyphs,
    ) -> Result<Vec<Vec<Span>>, String> {
        let (mut layers, bands) = self
            .layered_with_subgraphs(direction)
            .unwrap_or_else(|| (self.layers_for(direction), Vec::new()));
        self.order_layers(&mut layers);
        self.place_notes(&mut layers);
        let has_bands = !bands.is_empty();
        let mut band_starts_at: Vec<Option<usize>> = vec![None; layers.len()];
        let mut band_ends_at: Vec<Option<usize>> = vec![None; layers.len()];
        for (bi, &(_, s, e)) in bands.iter().enumerate() {
            if s < layers.len() && e < layers.len() {
                band_starts_at[s] = Some(bi);
                band_ends_at[e] = Some(bi);
            }
        }
        let mut rank_of = vec![0_usize; self.nodes.len()];
        for (r, layer) in layers.iter().enumerate() {
            for &n in layer {
                rank_of[n] = r;
            }
        }
        let labels: Vec<Vec<String>> = self
            .nodes
            .iter()
            .map(|node| wrap_lines(&node.labels(glyphs), node_wrap))
            .collect();
        let sizes: Vec<(usize, usize)> = labels
            .iter()
            .map(|lines| {
                let width = lines.iter().map(|l| text::width(l)).max().unwrap_or(0);
                (width.max(1) + box_pad, lines.len() + 2)
            })
            .collect();

        // Prepare edge labels (wrapped inline or promoted to [N] badge + legend).
        // Multi-rank skip edges always promote non-empty labels to the legend so they never float
        // in mid-air over unrelated intermediate layers.
        let mut edge_display: Vec<Vec<String>> = Vec::with_capacity(self.edges.len());
        let mut legend_items: Vec<(String, String, String, String)> = Vec::new();
        for edge in &self.edges {
            let is_skip = edge.from != edge.to && rank_of[edge.from].abs_diff(rank_of[edge.to]) > 1;
            let edge_label = edge.display_label(glyphs);
            if edge_label.is_empty() {
                edge_display.push(Vec::new());
            } else if is_skip || (use_legend && text::width(&edge_label) > 10) {
                let badge = format!("[{}]", legend_items.len() + 1);
                let from_t = self.nodes[edge.from].display_title(glyphs).replace('\n', " ");
                let to_t = self.nodes[edge.to].display_title(glyphs).replace('\n', " ");
                legend_items.push((badge.clone(), from_t, to_t, edge_label.replace('\n', " ")));
                edge_display.push(if is_skip { Vec::new() } else { vec![badge] });
            } else {
                edge_display.push(wrap_str(&edge_label, edge_wrap));
            }
        }

        // Reserve right-side padding for any self-loops (wire + optional label) so they never
        // collide with right-hand sibling nodes or overflow the canvas.
        let mut self_loops_on: Vec<Vec<usize>> = vec![Vec::new(); self.nodes.len()];
        for (ei, edge) in self.edges.iter().enumerate() {
            if edge.from == edge.to {
                self_loops_on[edge.from].push(ei);
            }
        }
        let node_right_pad: Vec<usize> = (0..self.nodes.len())
            .map(|n| {
                let loops = &self_loops_on[n];
                if loops.is_empty() {
                    return 0;
                }
                let max_lbl_w = loops
                    .iter()
                    .flat_map(|&ei| edge_display[ei].iter())
                    .map(|l| text::width(l))
                    .max()
                    .unwrap_or(0);
                let wire_span = 3 + 2 * loops.len().saturating_sub(1);
                wire_span + if max_lbl_w > 0 { 2 + max_lbl_w } else { 0 }
            })
            .collect();
        let footprint_w = |n: usize| sizes[n].0 + node_right_pad[n];

        let skip_count = self
            .edges
            .iter()
            .filter(|e| e.from != e.to && rank_of[e.from].abs_diff(rank_of[e.to]) > 1)
            .count();

        // Initial compact x placement per layer.
        let layer_widths: Vec<usize> = layers
            .iter()
            .map(|layer| {
                layer.iter().map(|&i| footprint_w(i)).sum::<usize>()
                    + cross_gap * layer.len().saturating_sub(1)
            })
            .collect();
        let pad_left = if has_bands { 2_usize } else { 1_usize };
        let title_min_inner = if has_bands {
            let max_title = bands
                .iter()
                .map(|&(g, _, _)| text::width(&self.subgraphs[g].title) + 4)
                .max()
                .unwrap_or(0);
            let max_allowed = limit.saturating_sub(pad_left + 2 + skip_count + 2);
            max_title.min(max_allowed)
        } else {
            0
        };
        let cross_total = layer_widths
            .iter()
            .copied()
            .max()
            .unwrap_or(1)
            .max(title_min_inner);
        let mut xs = vec![0_usize; self.nodes.len()];
        for (r, layer) in layers.iter().enumerate() {
            let mut x = pad_left + (cross_total - layer_widths[r]) / 2;
            for &n in layer {
                xs[n] = x;
                x += footprint_w(n) + cross_gap;
            }
        }

        // Parent/child barycenter coordinate refinement + 1-col parity straightening.
        let mut parents = vec![Vec::new(); self.nodes.len()];
        let mut children = vec![Vec::new(); self.nodes.len()];
        for e in &self.edges {
            if e.from != e.to && rank_of[e.from] != rank_of[e.to] {
                if rank_of[e.from] < rank_of[e.to] {
                    children[e.from].push(e.to);
                    parents[e.to].push(e.from);
                } else {
                    parents[e.from].push(e.to);
                    children[e.to].push(e.from);
                }
            }
        }
        let align_layer =
            |layer: &[usize], xs: &mut [usize], neighbors: &[Vec<usize>], max_right: usize| {
                if layer.is_empty() {
                    return;
                }
                let targets: Vec<usize> = layer
                    .iter()
                    .map(|&n| {
                        let nb = &neighbors[n];
                        if nb.is_empty() {
                            xs[n]
                        } else {
                            let avg_center =
                                nb.iter().map(|&p| xs[p] + sizes[p].0 / 2).sum::<usize>()
                                    / nb.len();
                            avg_center.saturating_sub(sizes[n].0 / 2)
                        }
                    })
                    .collect();
                // Left-to-right non-overlapping placement near targets.
                let mut placed = vec![0_usize; layer.len()];
                for i in 0..layer.len() {
                    let min_x = if i == 0 {
                        pad_left
                    } else {
                        placed[i - 1] + footprint_w(layer[i - 1]) + cross_gap
                    };
                    placed[i] = targets[i].max(min_x);
                }
                // Pull back from right edge if pushed past max_right.
                let last_right = placed[layer.len() - 1] + footprint_w(layer[layer.len() - 1]);
                if last_right > max_right {
                    let shift = last_right - max_right;
                    let mut cur_max = max_right;
                    for i in (0..layer.len()).rev() {
                        let w = footprint_w(layer[i]);
                        let desired = placed[i].saturating_sub(shift);
                        placed[i] = desired.min(cur_max.saturating_sub(w)).max(pad_left);
                        cur_max = placed[i].saturating_sub(cross_gap);
                    }
                }
                for (i, &n) in layer.iter().enumerate() {
                    xs[n] = placed[i];
                }
            };
        let canvas_right = pad_left + cross_total;
        for _ in 0..2 {
            for r in 1..layers.len() {
                align_layer(&layers[r], &mut xs, &parents, canvas_right);
            }
            for r in (0..layers.len().saturating_sub(1)).rev() {
                align_layer(&layers[r], &mut xs, &children, canvas_right);
            }
        }
        // Straighten 1-col parity jogs on 1-to-1 vertical edges.
        for r in 1..layers.len() {
            let layer = &layers[r];
            for (idx, &n) in layer.iter().enumerate() {
                if parents[n].len() == 1 {
                    let p = parents[n][0];
                    let pc = xs[p] + sizes[p].0 / 2;
                    let nc = xs[n] + sizes[n].0 / 2;
                    if pc.abs_diff(nc) == 1 {
                        let candidate = if pc > nc {
                            xs[n] + 1
                        } else {
                            xs[n].saturating_sub(1)
                        };
                        let left_ok = idx == 0
                            || candidate
                                >= xs[layer[idx - 1]] + footprint_w(layer[idx - 1]) + cross_gap;
                        let right_ok = idx + 1 == layer.len()
                            || candidate + footprint_w(n) + cross_gap <= xs[layer[idx + 1]];
                        if left_ok
                            && right_ok
                            && candidate >= pad_left
                            && candidate + footprint_w(n) <= canvas_right
                        {
                            xs[n] = candidate;
                        }
                    }
                }
            }
        }

        // Detect parallel non-self edges between the same unordered node pair so each gets a
        // distinct port column, track, and non-overlapping label anchor.
        let mut pair_totals: HashMap<(usize, usize), usize> = HashMap::new();
        let mut pair_seen: HashMap<(usize, usize), usize> = HashMap::new();
        for e in &self.edges {
            if e.from != e.to {
                let key = (e.from.min(e.to), e.from.max(e.to));
                *pair_totals.entry(key).or_default() += 1;
            }
        }
        let mut edge_pair_slot: Vec<(usize, usize)> = vec![(0, 1); self.edges.len()];
        for (ei, e) in self.edges.iter().enumerate() {
            if e.from != e.to {
                let key = (e.from.min(e.to), e.from.max(e.to));
                let idx = *pair_seen.entry(key).or_default();
                *pair_seen.get_mut(&key).unwrap() += 1;
                edge_pair_slot[ei] = (idx, pair_totals[&key]);
            }
        }
        let port_x = |node: usize, slot: usize, total: usize| -> usize {
            let w = sizes[node].0;
            if total <= 1 || w < 4 {
                return xs[node] + w / 2;
            }
            let interior = w - 2;
            let span = interior.min(total * 2 - 1);
            let start = xs[node] + (w - span) / 2;
            if span <= 1 {
                xs[node] + w / 2
            } else {
                start + slot * (span - 1) / (total - 1)
            }
        };

        // Per-gap routing tracks (Left-Edge packing) and non-overlapping label lanes.
        // Track entry tuple: (owner_node, target_node, span_lo, span_hi, has_start_mark, track).
        let num_gaps = layers.len().saturating_sub(1);
        let mut gap_tracks: Vec<Vec<(usize, usize, usize, usize, bool, usize)>> =
            vec![Vec::new(); num_gaps];
        let mut edge_track = vec![0_usize; self.edges.len()];
        // Offset exit port when a node has both unmarked and start-marked (e.g. `<-->`) outgoing edges
        // so the start arrowhead visibly belongs only to its own wire.
        let mut has_plain_out = vec![false; self.nodes.len()];
        let mut has_marked_out = vec![false; self.nodes.len()];
        for e in &self.edges {
            if e.from != e.to && rank_of[e.from] < rank_of[e.to] {
                if e.start.is_some() {
                    has_marked_out[e.from] = true;
                } else {
                    has_plain_out[e.from] = true;
                }
            }
        }
        let exit_port_x = |edge: &Edge, slot: usize, total: usize| -> usize {
            let base = port_x(edge.from, slot, total);
            if edge.start.is_some() && has_plain_out[edge.from] && has_marked_out[edge.from] {
                let right_edge = xs[edge.from] + sizes[edge.from].0.saturating_sub(2);
                (base + 3).min(right_edge)
            } else {
                base
            }
        };
        // Classify each edge's label placement into its gap.
        let mut gap_labels: Vec<Vec<(usize, usize, usize, Vec<String>)>> =
            vec![Vec::new(); num_gaps];
        let mut out_degree = vec![0_usize; self.nodes.len()];
        let mut in_degree = vec![0_usize; self.nodes.len()];
        for e in &self.edges {
            if e.from != e.to {
                out_degree[e.from] += 1;
                in_degree[e.to] += 1;
            }
        }
        let frame_right = canvas_right + 1;
        let skip_base = if has_bands {
            frame_right + 2
        } else if skip_count > 0 && canvas_right + skip_count + 2 <= limit {
            canvas_right + 1
        } else {
            canvas_right
        };
        let skip_stride = if has_bands && skip_count > 1 && skip_base + skip_count * 2 <= limit {
            2
        } else {
            1
        };
        let mut skip_entries_in_gap = vec![0_usize; num_gaps];
        let mut edge_skip_entry_track = vec![0_usize; self.edges.len()];
        let mut edge_skip_lane = vec![0_usize; self.edges.len()];
        let mut next_skip_lane = skip_base;
        for (ei, edge) in self.edges.iter().enumerate() {
            if edge.from == edge.to {
                continue;
            }
            let rf = rank_of[edge.from];
            let rt = rank_of[edge.to];
            if rf.abs_diff(rt) > 1 {
                let lane = next_skip_lane;
                edge_skip_lane[ei] = lane;
                next_skip_lane += skip_stride;
                if rt > rf && rf < num_gaps {
                    let (slot, total) = edge_pair_slot[ei];
                    let fx = exit_port_x(edge, slot, total);
                    let lo = fx.min(lane);
                    let hi = fx.max(lane);
                    let marked = edge.start.is_some();
                    let track = if !marked
                        && let Some(shared) = gap_tracks[rf]
                            .iter()
                            .find(|&&(owner, target, _, _, m, _)| {
                                owner == edge.from && target != edge.to && !m
                            })
                            .map(|&(_, _, _, _, _, t)| t)
                    {
                        shared
                    } else {
                        let mut t = 0;
                        while gap_tracks[rf]
                            .iter()
                            .any(|&(owner, target, s_lo, s_hi, m, tr)| {
                                tr == t
                                    && (owner != edge.from || target == edge.to || m != marked)
                                    && s_hi >= lo
                                    && hi >= s_lo
                            })
                        {
                            t += 1;
                        }
                        t
                    };
                    edge_track[ei] = track;
                    gap_tracks[rf].push((edge.from, edge.to, lo, hi, marked, track));
                }
                if has_bands && rt > rf && band_starts_at[rt].is_some() && rt > 0 {
                    let g = rt - 1;
                    edge_skip_entry_track[ei] = skip_entries_in_gap[g];
                    skip_entries_in_gap[g] += 1;
                }
                continue;
            }
            let gap_idx = rf.min(rt);
            if gap_idx >= num_gaps {
                continue;
            }
            let (slot, total) = edge_pair_slot[ei];
            let fx = exit_port_x(edge, slot, total);
            let tx = port_x(edge.to, slot, total);
            let marked = edge.start.is_some();
            if fx != tx {
                let lo = fx.min(tx);
                let hi = fx.max(tx);
                // Share bus row among fan-out siblings from the same source to *distinct* targets
                // with matching start markers; parallel edges to the same target get distinct tracks.
                let track = if total == 1
                    && !marked
                    && let Some(shared) = gap_tracks[gap_idx]
                        .iter()
                        .find(|&&(owner, target, _, _, m, _)| {
                            owner == edge.from && target != edge.to && !m
                        })
                        .map(|&(_, _, _, _, _, t)| t)
                {
                    shared
                } else {
                    let mut t = 0;
                    while gap_tracks[gap_idx]
                        .iter()
                        .any(|&(owner, target, s_lo, s_hi, m, tr)| {
                            tr == t
                                && (owner != edge.from || target == edge.to || m != marked)
                                && s_hi >= lo
                                && hi >= s_lo
                        })
                    {
                        t += 1;
                    }
                    t
                };
                edge_track[ei] = track;
                gap_tracks[gap_idx].push((edge.from, edge.to, lo, hi, marked, track));
            }
            if !edge_display[ei].is_empty() {
                // Anchor label on target drop for fan-out (gives each branch its own column!),
                // or on source drop for fan-in.
                let anchor_x = if in_degree[edge.to] > 1 && out_degree[edge.from] == 1 {
                    fx
                } else {
                    tx
                };
                gap_labels[gap_idx].push((ei, anchor_x, 0, edge_display[ei].clone()));
            }
        }

        // Compute non-overlapping label x-coordinates within each gap & total required canvas width.
        let mut max_x_needed = if has_bands {
            frame_right + 1
        } else {
            canvas_right + 1
        };
        let mut gap_label_rects: Vec<Vec<(usize, usize, Vec<String>)>> = vec![Vec::new(); num_gaps];
        let mut gap_heights = vec![3_usize; num_gaps];
        let mut gap_span = vec![1; num_gaps];
        for edge in &self.edges {
            let (from, to) = (rank_of[edge.from], rank_of[edge.to]);
            if from.abs_diff(to) == 1 {
                let gap = from.min(to);
                gap_span[gap] = gap_span[gap].max(edge.span);
            }
        }
        let mut gap_bus_rows = vec![1_usize; num_gaps];
        for g in 0..num_gaps {
            let bus_count = gap_tracks[g]
                .iter()
                .map(|&(_, _, _, _, _, t)| t + 1)
                .max()
                .unwrap_or(1);
            gap_bus_rows[g] = bus_count;
            let mut items = std::mem::take(&mut gap_labels[g]);
            items.sort_by_key(|&(_, ax, _, _)| ax);
            let mut placed: Vec<(usize, usize, Vec<String>)> = Vec::with_capacity(items.len());
            let mut max_lines = 0_usize;
            for (ei, ax, _, lines) in items {
                let lw = lines.iter().map(|l| text::width(l)).max().unwrap_or(0);
                max_lines = max_lines.max(lines.len());
                let mut lx = ax.saturating_sub(lw / 2).max(pad_left);
                if let Some((_, prev_x, prev_lines)) = placed.last() {
                    let prev_w = prev_lines.iter().map(|l| text::width(l)).max().unwrap_or(0);
                    let min_lx = prev_x + prev_w + 2;
                    if lx < min_lx {
                        lx = min_lx;
                    }
                }
                max_x_needed = max_x_needed.max(lx + lw + 1);
                placed.push((ei, lx, lines));
            }
            // Pull back label strip if it slightly overshoots max_x_needed while fitting in limit.
            if let Some((_, last_x, last_lines)) = placed.last() {
                let last_w = last_lines.iter().map(|l| text::width(l)).max().unwrap_or(0);
                if last_x + last_w + 1 > limit {
                    let total_lbl: usize = placed
                        .iter()
                        .map(|(_, _, ls)| ls.iter().map(|l| text::width(l)).max().unwrap_or(0))
                        .sum::<usize>()
                        + 2 * placed.len().saturating_sub(1);
                    if total_lbl + 2 <= limit {
                        let mut cur = limit.saturating_sub(1);
                        for (_, lx, ls) in placed.iter_mut().rev() {
                            let lw = ls.iter().map(|l| text::width(l)).max().unwrap_or(0);
                            if *lx + lw > cur {
                                *lx = cur.saturating_sub(lw).max(pad_left);
                            }
                            cur = lx.saturating_sub(2);
                        }
                        max_x_needed = placed
                            .iter()
                            .map(|(_, lx, ls)| {
                                lx + ls.iter().map(|l| text::width(l)).max().unwrap_or(0) + 1
                            })
                            .max()
                            .unwrap_or(canvas_right + 1)
                            .max(canvas_right + 1);
                    }
                }
            }
            gap_label_rects[g] = placed;
            let between_bands = band_ends_at[g].is_some()
                || (g + 1 < layers.len() && band_starts_at[g + 1].is_some());
            if between_bands {
                let extra_skips = skip_entries_in_gap[g];
                let lbl_h = if max_lines > 0 { max_lines + 1 } else { 0 };
                gap_heights[g] = (bus_count + extra_skips + lbl_h).max(1);
            } else {
                // Gap rows: 1 (exit stem) + bus_count + (max_lines + 1 if labels else 0) + 1 (entry arrow).
                gap_heights[g] = if max_lines > 0 {
                    1 + bus_count + max_lines + 2
                } else {
                    (1 + bus_count + 2).max(3)
                };
            }
            gap_heights[g] += gap_span[g] - 1;
        }

        // Compute y coordinates for each layer (accounting for self-loop label heights & subgraph frames).
        let layer_heights: Vec<usize> = layers
            .iter()
            .map(|layer| {
                layer
                    .iter()
                    .map(|&n| {
                        let loop_lines: usize = self_loops_on[n]
                            .iter()
                            .map(|&ei| edge_display[ei].len())
                            .sum();
                        sizes[n].1.max(1 + loop_lines)
                    })
                    .max()
                    .unwrap_or(3)
            })
            .collect();
        let mut ys = vec![0_usize; self.nodes.len()];
        let mut cur_y = 0_usize;
        let mut layer_top = vec![0_usize; layers.len()];
        let mut gap_start_y = vec![0_usize; num_gaps];
        let mut band_y: Vec<(usize, usize)> = vec![(0, 0); bands.len()];
        for (r, layer) in layers.iter().enumerate() {
            if let Some(bi) = band_starts_at[r] {
                band_y[bi].0 = cur_y;
                cur_y += 2; // Top border + 1 row inner top margin (also hosts incoming arrowheads).
            }
            layer_top[r] = cur_y;
            for &n in layer {
                ys[n] = cur_y + (layer_heights[r] - sizes[n].1) / 2;
            }
            cur_y += layer_heights[r];
            if let Some(bi) = band_ends_at[r] {
                cur_y += 1; // 1 row inner bottom margin (hosts outgoing stems / start arrowheads).
                band_y[bi].1 = cur_y;
                cur_y += 1; // Bottom border row.
            }
            if r < num_gaps {
                gap_start_y[r] = cur_y;
                cur_y += gap_heights[r];
            }
        }

        let skip_right = if skip_count > 0 {
            skip_base + (skip_count - 1) * skip_stride + 2
        } else {
            max_x_needed
        };
        let cols = max_x_needed.max(skip_right);
        let rows = cur_y + 1;
        let mut canvas = Canvas::new(cols, rows, limit)?;

        // First draw all wires.
        let mut loop_seen = vec![0_usize; self.nodes.len()];
        for (ei, edge) in self.edges.iter().enumerate() {
            if edge.stroke == Stroke::Invisible {
                continue;
            }
            let (x, y) = (xs[edge.from], ys[edge.from]);
            let (w, h) = sizes[edge.from];
            let (a, b) = (xs[edge.to], ys[edge.to]);
            let (s, t) = sizes[edge.to];
            let (points, end_dir, start_dir) = if edge.from == edge.to {
                let k = loop_seen[edge.from];
                loop_seen[edge.from] += 1;
                let begin = (x + w, y + 1);
                let return_y = (y + h.saturating_sub(2)).max(y + 2);
                let outer = (x + w + 2 + k * 2).min(cols.saturating_sub(1));
                (
                    vec![
                        begin,
                        (outer, begin.1),
                        (outer, return_y),
                        (x + w, return_y),
                    ],
                    ArrowDir::Left,
                    ArrowDir::Right,
                )
            } else if rank_of[edge.from] == rank_of[edge.to] {
                let right = x < a;
                let from = (if right { x + w } else { x.saturating_sub(1) }, y + h / 2);
                let to = (if right { a.saturating_sub(1) } else { a + s }, b + t / 2);
                let mid = (from.0 + to.0) / 2;
                (
                    vec![from, (mid, from.1), (mid, to.1), to],
                    if right { ArrowDir::Right } else { ArrowDir::Left },
                    if right { ArrowDir::Left } else { ArrowDir::Right },
                )
            } else {
                let (slot, total) = edge_pair_slot[ei];
                let down = y < b;
                let fx = exit_port_x(edge, slot, total);
                let tx = port_x(edge.to, slot, total);
                let from = (fx, if down { y + h } else { y.saturating_sub(1) });
                let to = (tx, if down { b.saturating_sub(1) } else { b + t });
                let rf = rank_of[edge.from];
                let rt = rank_of[edge.to];
                if rf.abs_diff(rt) == 1 {
                    let g = rf.min(rt);
                    let between_bands = band_ends_at[g].is_some()
                        || (g + 1 < layers.len() && band_starts_at[g + 1].is_some());
                    let bus_y = if between_bands {
                        (gap_start_y[g] + edge_track[ei]).min(to.1.max(from.1))
                    } else {
                        (gap_start_y[g] + 1 + edge_track[ei]).min(to.1.max(from.1))
                    };
                    let pts = if from.0 == to.0 {
                        vec![from, to]
                    } else {
                        vec![from, (from.0, bus_y), (to.0, bus_y), to]
                    };
                    (
                        pts,
                        if down { ArrowDir::Down } else { ArrowDir::Up },
                        if down { ArrowDir::Up } else { ArrowDir::Down },
                    )
                } else {
                    // Multi-rank skip / back edge: route along right gutter to avoid crossing boxes.
                    let g_from = rf.min(num_gaps.saturating_sub(1));
                    let y1 = if down {
                        let between_from = band_ends_at[g_from].is_some()
                            || (g_from + 1 < layers.len() && band_starts_at[g_from + 1].is_some());
                        let base_y = if between_from {
                            gap_start_y[g_from] + edge_track[ei]
                        } else {
                            gap_start_y[g_from] + 1 + edge_track[ei]
                        };
                        base_y.max(from.1 + usize::from(edge.start.is_some()))
                    } else {
                        from.1
                    };
                    let y2 = if down && has_bands && band_starts_at[rt].is_some() && rt > 0 {
                        let g_to = rt - 1;
                        gap_start_y[g_to] + gap_bus_rows[g_to] + edge_skip_entry_track[ei]
                    } else if down && rt > 0 && to.1 > layer_top[rt - 1] + layer_heights[rt - 1] + 1
                    {
                        to.1 - 1
                    } else {
                        to.1
                    };
                    let lane = edge_skip_lane[ei].min(cols.saturating_sub(1));
                    (
                        vec![from, (from.0, y1), (lane, y1), (lane, y2), (to.0, y2), to],
                        if down { ArrowDir::Down } else { ArrowDir::Up },
                        if down { ArrowDir::Up } else { ArrowDir::Down },
                    )
                }
            };
            edge.wire(&mut canvas, &points);
            if let Some(start) = edge.start {
                let mark = start.canvas_glyph(start_dir, true, glyphs);
                canvas.label(points[0], &mark, Role::Edge);
            }
            if let Some(end) = edge.end {
                if let Some(&last) = points.last() {
                    let mark = end.canvas_glyph(end_dir, false, glyphs);
                    canvas.label(last, &mark, Role::Edge);
                }
            }
        }

        // Draw boxes on top of wires.
        for i in 0..self.nodes.len() {
            canvas.rectangle(
                (xs[i], ys[i]),
                sizes[i].0,
                &labels[i],
                self.nodes[i].shape,
                glyphs,
            );
        }

        // Draw subgraph swimlane frames where wires don't cross, keeping titles always crisp.
        for (bi, &(g, _, _)) in bands.iter().enumerate() {
            let (top, bot) = band_y[bi];
            canvas.subgraph_frame(0, frame_right, top, bot, &self.subgraphs[g].title, glyphs);
        }

        // Draw self-loop labels cleanly to the right of each loop's outermost wire.
        for n in 0..self.nodes.len() {
            let loops = &self_loops_on[n];
            if loops.is_empty() {
                continue;
            }
            let outer_max = xs[n] + sizes[n].0 + 2 + 2 * loops.len().saturating_sub(1);
            let lx = outer_max + 2;
            let mut ly = ys[n] + 1;
            for &ei in loops {
                for text_line in &edge_display[ei] {
                    if ly < rows {
                        canvas.label((lx, ly), text_line, Role::Edge);
                    }
                    ly += 1;
                }
            }
        }

        // Draw non-overlapping wrapped edge labels in their dedicated inter-layer bands.
        for g in 0..num_gaps {
            let between_bands = band_ends_at[g].is_some()
                || (g + 1 < layers.len() && band_starts_at[g + 1].is_some());
            let label_top = if between_bands {
                gap_start_y[g] + gap_bus_rows[g] + skip_entries_in_gap[g]
            } else {
                gap_start_y[g] + 1 + gap_bus_rows[g]
            };
            for &(_, lx, ref lines) in &gap_label_rects[g] {
                for (li, text_line) in lines.iter().enumerate() {
                    let y = label_top + li;
                    if y < rows {
                        let lw = text::width(text_line);
                        let max_w = lines.iter().map(|l| text::width(l)).max().unwrap_or(lw);
                        let centered_x = lx + max_w.saturating_sub(lw) / 2;
                        canvas.label((centered_x, y), text_line, Role::Edge);
                    }
                }
            }
        }

        let mut out = canvas.finish(glyphs);
        if !legend_items.is_empty() {
            out.push(Vec::new());
            out.push(vec![Span::styled("Edges", Role::Muted)]);
            let cont_pad = if limit >= 12 { "     " } else { "  " };
            let first_budget = limit.saturating_sub(1).max(1);
            let cont_budget = limit.saturating_sub(cont_pad.len()).max(1);
            for (badge, from_t, to_t, label) in legend_items {
                let text = format!("{badge} {from_t} {} {to_t}: {label}", glyphs.arrows.thin_right);
                let glyphs = text::glyphs(&[Span::new(&text)], false);
                let first_parts = text::wrap(&glyphs, first_budget);
                let Some(first) = first_parts.first().cloned() else {
                    continue;
                };
                let chunk: String = glyphs[first].iter().map(|g| g.text.as_str()).collect();
                out.push(vec![
                    Span::styled(" ", Role::Muted),
                    Span::styled(chunk, Role::Edge),
                ]);
                if let Some(second) = first_parts.get(1) {
                    let tail = &glyphs[second.start..];
                    for part in text::wrap(tail, cont_budget) {
                        let chunk: String = tail[part].iter().map(|g| g.text.as_str()).collect();
                        out.push(vec![
                            Span::styled(cont_pad, Role::Muted),
                            Span::styled(chunk, Role::Text),
                        ]);
                    }
                }
            }
        }
        Ok(out)
    }

    fn draw_horizontal(
        &self,
        direction: Direction,
        limit: usize,
        glyphs: &DiagramGlyphs,
    ) -> Result<Vec<Vec<Span>>, String> {
        let mut layers = self.layers_for(direction);
        self.order_layers(&mut layers);
        let mut pair_totals: HashMap<(usize, usize), usize> = HashMap::new();
        let mut self_loop_counts = vec![0_usize; self.nodes.len()];
        for e in &self.edges {
            if e.from == e.to {
                self_loop_counts[e.from] += 1;
                if self_loop_counts[e.from] > 1 {
                    return Err("multiple self-loops: use vertical layout".into());
                }
            } else {
                let key = (e.from.min(e.to), e.from.max(e.to));
                *pair_totals.entry(key).or_default() += 1;
            }
        }
        let max_parallel = pair_totals.values().copied().max().unwrap_or(1);
        if max_parallel > 2 || (max_parallel == 2 && layers.iter().any(|l| l.len() > 1)) {
            return Err("parallel edges: use vertical layout".into());
        }
        let labels: Vec<Vec<String>> = self.nodes.iter().map(|n| n.labels(glyphs)).collect();
        let edge_labels: Vec<String> = self.edges.iter().map(|e| e.display_label(glyphs)).collect();
        let sizes: Vec<_> = labels
            .iter()
            .map(|lines| {
                let width = lines.iter().map(|l| text::width(l)).max().unwrap_or(0);
                (width.max(1) + 4, lines.len() + 2)
            })
            .collect();
        let node_loop_pad: Vec<usize> = (0..self.nodes.len())
            .map(|n| {
                self.edges
                    .iter()
                    .enumerate()
                    .filter(|(_, e)| e.from == n && e.to == n)
                    .map(|(ei, _)| {
                        let lw = edge_labels[ei]
                            .split('\n')
                            .map(text::width)
                            .max()
                            .unwrap_or(0);
                        3 + if lw > 0 { 2 + lw } else { 0 }
                    })
                    .max()
                    .unwrap_or(0)
            })
            .collect();
        let label_width = self
            .edges
            .iter()
            .enumerate()
            .filter(|(_, e)| e.from != e.to)
            .map(|(ei, _)| {
                edge_labels[ei]
                    .split('\n')
                    .map(text::width)
                    .max()
                    .unwrap_or(0)
            })
            .max()
            .unwrap_or(0);
        let max_label_lines = edge_labels
            .iter()
            .filter(|l| !l.is_empty())
            .map(|l| l.split('\n').count())
            .max()
            .unwrap_or(1);
        let span = self.edges.iter().map(|edge| edge.span).max().unwrap_or(1);
        let run_gap = (label_width + 4).max(6) + span - 1;
        let cross_gap = 3.max(max_label_lines + 1);
        let run_sizes: Vec<_> = layers
            .iter()
            .map(|layer| {
                layer
                    .iter()
                    .map(|&i| sizes[i].0 + node_loop_pad[i])
                    .max()
                    .unwrap_or(1)
            })
            .collect();
        let cross_sizes: Vec<_> = layers
            .iter()
            .map(|layer| {
                layer
                    .iter()
                    .map(|&i| {
                        let loop_lines = self
                            .edges
                            .iter()
                            .enumerate()
                            .filter(|(ei, e)| e.from == i && e.to == i && !edge_labels[*ei].is_empty())
                            .map(|(ei, _)| edge_labels[ei].split('\n').count())
                            .max()
                            .unwrap_or(0);
                        sizes[i].1.max(1 + loop_lines)
                    })
                    .sum::<usize>()
                    + cross_gap * layer.len().saturating_sub(1)
            })
            .collect();
        let run_total = run_sizes.iter().sum::<usize>() + run_gap * layers.len().saturating_sub(1);
        let cross_total = cross_sizes.iter().copied().max().unwrap_or(1);
        let top_margin = max_label_lines.max(2);
        let bottom_margin = if max_parallel == 2 {
            3 + max_label_lines
        } else {
            2
        };
        let cols = run_total + 4;
        let rows = cross_total + top_margin + bottom_margin;
        let mut canvas = Canvas::new(cols, rows, limit)?;
        let mut positions = vec![(0, 0); self.nodes.len()];
        let mut run = 1;
        for (rank, layer) in layers.iter().enumerate() {
            let mut cross = (cross_total - cross_sizes[rank]) / 2 + top_margin;
            for &i in layer {
                let (w, h) = sizes[i];
                positions[i] = (run + (run_sizes[rank] - w - node_loop_pad[i]) / 2, cross);
                cross += h + cross_gap;
            }
            run += run_sizes[rank] + run_gap;
        }
        let mut pair_seen: HashMap<(usize, usize), usize> = HashMap::new();
        let mut pending_labels: Vec<(usize, usize, Vec<String>)> = Vec::new();
        for (ei, edge) in self.edges.iter().enumerate() {
            let (x, y) = positions[edge.from];
            let (w, h) = sizes[edge.from];
            let (a, b) = positions[edge.to];
            let (s, t) = sizes[edge.to];
            let pair_idx = if edge.from != edge.to {
                let key = (edge.from.min(edge.to), edge.from.max(edge.to));
                let idx = *pair_seen.entry(key).or_default();
                *pair_seen.get_mut(&key).unwrap() += 1;
                idx
            } else {
                0
            };
            let label_lines: Vec<String> = if edge_labels[ei].is_empty() {
                Vec::new()
            } else {
                edge_labels[ei].split('\n').map(str::to_owned).collect()
            };
            let max_lw = label_lines
                .iter()
                .map(|l| text::width(l))
                .max()
                .unwrap_or(0);
            let (points, label_origin, end_dir, start_dir) = if edge.from == edge.to {
                let begin = (x + w, y + 1);
                let return_y = (y + h.saturating_sub(2)).max(y + 2);
                let outer = x + w + 2;
                (
                    vec![
                        begin,
                        (outer, begin.1),
                        (outer, return_y),
                        (x + w, return_y),
                    ],
                    (outer + 2, y + 1),
                    ArrowDir::Left,
                    ArrowDir::Right,
                )
            } else if x + w <= a || a + s <= x {
                let right = x < a;
                if pair_idx == 1 {
                    let bypass_y = (y + h).max(b + t) + 1;
                    let from = (x + w / 2, y + h);
                    let to = (a + s / 2, b + t);
                    let mid_x = (from.0 + to.0) / 2;
                    let lx = mid_x.saturating_sub(max_lw / 2).max(1);
                    (
                        vec![from, (from.0, bypass_y), (to.0, bypass_y), to],
                        (lx, bypass_y + 1),
                        ArrowDir::Up,
                        ArrowDir::Up,
                    )
                } else {
                    let from = (if right { x + w } else { x - 1 }, y + h / 2);
                    let to = (if right { a - 1 } else { a + s }, b + t / 2);
                    let mid = (from.0 + to.0) / 2;
                    let wire_y = from.1.min(to.1);
                    let ly = wire_y.saturating_sub(label_lines.len().max(1));
                    let left_x = from.0.min(to.0);
                    let lx = if left_x + 1 + max_lw <= from.0.max(to.0) {
                        left_x + 1
                    } else {
                        left_x
                    };
                    (
                        vec![from, (mid, from.1), (mid, to.1), to],
                        (lx, ly),
                        if right { ArrowDir::Right } else { ArrowDir::Left },
                        if right { ArrowDir::Left } else { ArrowDir::Right },
                    )
                }
            } else {
                let down = y < b;
                let from = (x + w / 2, if down { y + h } else { y - 1 });
                let to = (a + s / 2, if down { b - 1 } else { b + t });
                let mid = (from.1 + to.1) / 2;
                (
                    vec![from, (from.0, mid), (to.0, mid), to],
                    (from.0.max(to.0) + 1, mid),
                    if down { ArrowDir::Down } else { ArrowDir::Up },
                    if down { ArrowDir::Up } else { ArrowDir::Down },
                )
            };
            edge.wire(&mut canvas, &points);
            if !label_lines.is_empty() {
                if label_origin.0 + max_lw > cols || label_origin.1 + label_lines.len() > rows {
                    return Err(format!(
                        "edge label too wide: need {} cols",
                        label_origin.0 + max_lw
                    ));
                }
                pending_labels.push((label_origin.0, label_origin.1, label_lines));
            }
            if let Some(start) = edge.start {
                let mark = start.canvas_glyph(start_dir, true, glyphs);
                canvas.label(points[0], &mark, Role::Edge);
            }
            if let Some(end) = edge.end {
                let last = *points.last().ok_or_else(|| "empty edge route".to_owned())?;
                let mark = end.canvas_glyph(end_dir, false, glyphs);
                canvas.label(last, &mark, Role::Edge);
            }
        }
        for (i, &point) in positions.iter().enumerate() {
            canvas.rectangle(point, sizes[i].0, &labels[i], self.nodes[i].shape, glyphs);
        }
        for (lx, ly, lines) in pending_labels {
            for (li, text_line) in lines.iter().enumerate() {
                canvas.label((lx, ly + li), text_line, Role::Edge);
            }
        }
        Ok(canvas.finish(glyphs))
    }

    /// Tier 4 graceful degradation: structured topological flow outline when a dense graph
    /// genuinely cannot fit inside an ultra-narrow viewport.
    fn draw_outline(&self, limit: usize, glyphs: &DiagramGlyphs) -> Vec<Vec<Span>> {
        let long_header = format!("Flow outline (narrow pane {} Enter zoom)", glyphs.punct.mid_dot);
        let header = [
            long_header.as_str(),
            "Flow outline (Enter zoom)",
            "Flow outline",
        ]
        .into_iter()
        .find(|s| text::width(s) <= limit)
        .unwrap_or_else(|| text::clip("Flow outline", limit));
        let mut out = vec![vec![Span::styled(header, Role::Muted)]];
        let mut adj: Vec<Vec<&Edge>> = vec![Vec::new(); self.nodes.len()];
        for e in &self.edges {
            adj[e.from].push(e);
        }
        let (layers, bands) = self
            .layered_with_subgraphs(Direction::Down)
            .unwrap_or_else(|| (self.layers_for(Direction::Down), Vec::new()));
        let mut band_starts: HashMap<usize, usize> = HashMap::new();
        for &(g, s, _) in &bands {
            band_starts.insert(s, g);
        }
        let h2 = format!("{}{}", glyphs.box_draw.h, glyphs.box_draw.h);
        for (rank, layer) in layers.into_iter().enumerate() {
            if let Some(&group) = band_starts.get(&rank) {
                let heading = format!(
                    "{h2} {} {h2}",
                    self.subgraphs[group].title.replace('\n', " / ")
                );
                out.extend(wrap_row(&heading, Role::Muted, limit));
            }
            for node in layer {
                let mark_glyph: &str = match self.nodes[node].shape {
                    Shape::Diamond => &glyphs.uml.open_diamond,
                    Shape::Round => &glyphs.markers.state_start,
                    Shape::Stadium => &glyphs.markers.outline_stadium,
                    Shape::Cylinder => &glyphs.badges.database,
                    Shape::Hexagon => &glyphs.badges.hexagon,
                    Shape::DoubleSquare => &glyphs.badges.subproc,
                    Shape::Asymmetric => &glyphs.uml.hollow_right,
                    Shape::Note => &glyphs.badges.note,
                    Shape::Square => &glyphs.markers.outline_square,
                };
                let mark = format!("{mark_glyph} ");
                let cont = " ".repeat(text::width(&mark));
                for (line, label) in self.nodes[node].labels(glyphs).iter().enumerate() {
                    let prefix = if line == 0 {
                        mark.as_str()
                    } else {
                        cont.as_str()
                    };
                    let text = if label == SEP_SOLID {
                        h2.as_str()
                    } else {
                        label.as_str()
                    };
                    out.extend(wrap_row(&format!("{prefix}{text}"), Role::Node, limit));
                }
                for (i, edge) in adj[node].iter().enumerate() {
                    if edge.stroke == Stroke::Invisible && !edge.has_label() {
                        continue;
                    }
                    let branch: &str = if i + 1 == adj[node].len() {
                        &glyphs.box_draw.bl
                    } else {
                        &glyphs.box_draw.tee_left
                    };
                    let target = self.nodes[edge.to].display_title(glyphs).replace('\n', " / ");
                    let line = format!("  {branch}{}", edge.outline(&target, glyphs));
                    out.extend(wrap_row(&line, Role::Edge, limit));
                }
            }
        }
        out
    }
}

struct GroupLayout<'a> {
    graph: &'a Graph,
    boundaries: Vec<Option<usize>>,
    projected: Vec<usize>,
}

impl<'a> GroupLayout<'a> {
    fn new(graph: &'a Graph) -> Self {
        let mut boundaries = vec![None; graph.nodes.len()];
        for (group, sg) in graph.subgraphs.iter().enumerate() {
            if let Some(node) = sg.boundary {
                boundaries[node] = Some(group);
            }
        }
        let projected = (0..graph.nodes.len())
            .map(|node| {
                let mut projected = node;
                let mut scope = boundaries[node].or(graph.node_group[node]);
                while let Some(group) = scope {
                    let sg = &graph.subgraphs[group];
                    if sg.collapsed
                        && let Some(boundary) = sg.boundary
                    {
                        projected = boundary;
                    }
                    scope = sg.parent;
                }
                projected
            })
            .collect();
        Self {
            graph,
            boundaries,
            projected,
        }
    }

    fn draw_scope(
        &self,
        scope: Option<usize>,
        direction: Direction,
        limit: usize,
        glyphs: &DiagramGlyphs,
    ) -> Result<Vec<Vec<Span>>, String> {
        let graph = self.graph;
        let mut local = Graph {
            direction,
            ..Graph::default()
        };
        let mut indices = vec![None; graph.nodes.len()];
        for (node, index) in indices.iter_mut().enumerate() {
            if graph.node_group[node] == scope
                && self.projected[node] == node
                && self.boundaries[node].is_none_or(|group| graph.subgraphs[group].collapsed)
            {
                *index = Some(local.nodes.len());
                local.nodes.push(graph.nodes[node].clone());
                local.node_group.push(None);
            }
        }

        // A crossing edge belongs to the nearest scope containing both projected endpoints.
        let mut relations = Vec::new();
        for edge in &graph.edges {
            let from = self.projected[edge.from];
            let to = self.projected[edge.to];
            if from == to && (from != edge.from || to != edge.to) {
                continue;
            }
            if let (Some(from), Some(to)) = (indices[from], indices[to]) {
                let mut local_edge = edge.clone();
                local_edge.from = from;
                local_edge.to = to;
                local.edges.push(local_edge);
            } else if self.common_scope(from, to) == scope && edge.stroke != Stroke::Invisible {
                let from = self.endpoint_name(from, scope, glyphs);
                let to = self.endpoint_name(to, scope, glyphs);
                relations.push(format!("{from} {}", edge.outline(&to, glyphs)));
            }
        }
        let mut rows = if local.nodes.is_empty() {
            Vec::new()
        } else {
            local.draw_layout(limit, glyphs)?
        };
        for (group, sg) in graph.subgraphs.iter().enumerate() {
            if sg.parent != scope || sg.collapsed {
                continue;
            }
            let inner_limit = if limit >= 16 { limit - 4 } else { limit };
            let child_direction = sg.direction.unwrap_or(direction);
            let child = self.draw_scope(Some(group), child_direction, inner_limit, glyphs)?;
            append_group(&mut rows, child, sg, limit, inner_limit, glyphs);
        }
        if !relations.is_empty() {
            if !rows.is_empty() {
                rows.push(Vec::new());
            }
            rows.push(vec![Span::styled("Links", Role::Muted)]);
            for relation in relations {
                rows.extend(wrap_row(&relation, Role::Edge, limit));
            }
        }
        Ok(rows)
    }

    fn common_scope(&self, from: usize, to: usize) -> Option<usize> {
        let mut ancestor = self.graph.node_group[from];
        while let Some(scope) = ancestor {
            let mut other = self.graph.node_group[to];
            while let Some(group) = other {
                if scope == group {
                    return Some(scope);
                }
                other = self.graph.subgraphs[group].parent;
            }
            ancestor = self.graph.subgraphs[scope].parent;
        }
        None
    }

    fn endpoint_name(
        &self,
        node: usize,
        scope: Option<usize>,
        glyphs: &DiagramGlyphs,
    ) -> String {
        let mut path = vec![
            self.graph.nodes[node]
                .display_title(glyphs)
                .replace('\n', " / "),
        ];
        let mut ancestor = self.graph.node_group[node];
        while ancestor != scope {
            let Some(group) = ancestor else { break };
            let sg = &self.graph.subgraphs[group];
            path.push(sg.title.replace('\n', " / "));
            ancestor = sg.parent;
        }
        path.reverse();
        path.join(" / ")
    }
}

fn append_group(
    out: &mut Vec<Vec<Span>>,
    child: Vec<Vec<Span>>,
    group: &Subgraph,
    limit: usize,
    inner_limit: usize,
    glyphs: &DiagramGlyphs,
) {
    let bx = &glyphs.box_draw;
    if !out.is_empty() {
        out.push(Vec::new());
    }
    let line: &str = if group.region { &bx.dash_h } else { &bx.h };
    let title = group.title.replace('\n', " / ");
    if inner_limit == limit {
        out.extend(wrap_row(
            &format!("{line}{line} {title}"),
            Role::Guide,
            limit,
        ));
        out.extend(child);
        return;
    }
    let mut rows = wrap_row(&title, Role::Node, inner_limit);
    let title_rows = rows.len();
    rows.extend(child);
    let width = rows
        .iter()
        .map(|row| row_width(row))
        .max()
        .unwrap_or(0)
        .min(inner_limit);
    let bar = line.repeat(width + 2);
    out.push(vec![Span::styled(
        format!("{}{bar}{}", bx.round_tl, bx.round_tr),
        Role::Guide,
    )]);
    for (i, row) in rows.into_iter().enumerate() {
        if i == title_rows {
            out.push(vec![Span::styled(
                format!("{}{bar}{}", bx.tee_left, bx.tee_right),
                Role::Guide,
            )]);
        }
        let padding = width.saturating_sub(row_width(&row));
        let mut framed = vec![Span::styled(format!("{} ", bx.v), Role::Guide)];
        framed.extend(row);
        framed.push(Span::styled(
            format!("{} {}", " ".repeat(padding), bx.v),
            Role::Guide,
        ));
        out.push(framed);
    }
    out.push(vec![Span::styled(
        format!("{}{bar}{}", bx.round_bl, bx.round_br),
        Role::Guide,
    )]);
}

fn row_width(row: &[Span]) -> usize {
    row.iter().map(|span| text::width(&span.text)).sum()
}

fn bounded_rows(rows: Vec<Vec<Span>>, limit: usize, fallback: &str) -> Vec<Vec<Span>> {
    let mut out = Vec::with_capacity(rows.len());
    for mut row in rows {
        for span in &mut row {
            if span.text.contains('\t') {
                span.text = span.text.replace('\t', " ");
            }
        }
        while let Some(span) = row.last_mut() {
            span.text.truncate(span.text.trim_end().len());
            if !span.text.is_empty() {
                break;
            }
            row.pop();
        }
        if row_width(&row) <= limit && row.iter().all(|span| !span.text.contains('\n')) {
            out.push(row);
            continue;
        }
        let mut glyphs = text::glyphs(&row, false);
        for glyph in &mut glyphs {
            if glyph.width() > limit {
                glyph.text = fallback.into();
                glyph.set_width(1);
            }
        }
        for range in text::wrap(&glyphs, limit) {
            let mut spans: Vec<Span> = Vec::new();
            for glyph in &glyphs[range] {
                if let Some(last) = spans.last_mut().filter(|last| last.style == glyph.style) {
                    last.text.push_str(&glyph.text);
                } else {
                    spans.push(Span {
                        text: glyph.text.to_string(),
                        style: glyph.style,
                        ..Span::default()
                    });
                }
            }
            out.push(spans);
        }
    }
    out
}

fn keyword<'a>(input: &'a str, word: &str) -> Option<&'a str> {
    let head = input.get(..word.len())?;
    if !head.eq_ignore_ascii_case(word) {
        return None;
    }
    let tail = &input[word.len()..];
    tail.starts_with(char::is_whitespace)
        .then(|| tail.trim_start())
}

fn is_directive(line: &str, family: Family) -> bool {
    let word = line.split_whitespace().next().unwrap_or_default();
    match word.to_ascii_lowercase().as_str() {
        "style" | "classdef" | "click" => true,
        "class" => family != Family::Class,
        "linkstyle" => family == Family::Flow,
        "scale" => family == Family::State,
        "hide" => family == Family::State && line == "hide empty description",
        "cssclass" | "link" => family == Family::Class,
        _ => false,
    }
}

fn quoted(input: &str, quote: char) -> Option<(&str, &str)> {
    let body = input.strip_prefix(quote)?;
    // Markdown strings may contain ordinary double quotes until the closing backtick.
    if quote == '"'
        && let Some(markdown) = body.strip_prefix('\x60')
    {
        let end = markdown.find("\x60\"")?;
        return Some((&body[..end + 2], &markdown[end + 2..]));
    }
    let mut escaped = false;
    for (i, ch) in body.char_indices() {
        if ch == quote && !escaped {
            return Some((&body[..i], &body[i + ch.len_utf8()..]));
        }
        escaped = ch == '\\' && !escaped;
    }
    None
}

fn find_unquoted(input: &str, predicate: impl Fn(&str) -> bool) -> Option<usize> {
    let mut tail = input;
    while let Some(ch) = tail.chars().next() {
        if predicate(tail) {
            return Some(input.len() - tail.len());
        }
        if matches!(ch, '"' | '\x60') {
            tail = quoted(tail, ch)?.1;
        } else {
            tail = &tail[ch.len_utf8()..];
        }
    }
    None
}

fn split_unquoted(input: &str, delimiter: char) -> Option<(&str, &str)> {
    let end = find_unquoted(input, |tail| tail.starts_with(delimiter))?;
    Some((&input[..end], &input[end + delimiter.len_utf8()..]))
}

fn delimited_label<'a>(input: &'a str, close: &str) -> Option<(&'a str, &'a str)> {
    let end = find_unquoted(input, |tail| tail.starts_with(close))?;
    Some((&input[..end], &input[end + close.len()..]))
}

fn strip_comment(line: &str) -> &str {
    let mut tail = line;
    while let Some(ch) = tail.chars().next() {
        if tail.starts_with("%%") {
            return &line[..line.len() - tail.len()];
        }
        if matches!(ch, '"' | '\x60')
            && let Some((_, rest)) = quoted(tail, ch)
        {
            tail = rest;
            continue;
        }
        let closer = match ch {
            '[' => "]",
            '(' => ")",
            '{' => "}",
            '|' => "|",
            _ => "",
        };
        if !closer.is_empty()
            && let Some((_, rest)) = delimited_label(&tail[1..], closer)
        {
            tail = rest;
        } else {
            tail = &tail[ch.len_utf8()..];
        }
    }
    line
}

fn flow_continuation(line: &str) -> Option<char> {
    let mut tail = line;
    while let Some(ch) = tail.chars().next() {
        if tail.starts_with("%%") {
            return None;
        }
        if matches!(ch, '"' | '\x60') {
            match quoted(tail, ch) {
                Some((_, rest)) => tail = rest,
                None => return Some('\n'),
            }
        } else if tail.starts_with("@{") {
            match metadata_body(tail) {
                Some((_, rest)) => tail = rest,
                None => return Some('\n'),
            }
        } else if let Some(body) = tail.strip_prefix('|') {
            match delimited_label(body, "|") {
                Some((_, rest)) => tail = rest,
                None => return Some(';'),
            }
        } else {
            let body = &tail[ch.len_utf8()..];
            let closer = match ch {
                '[' => "]",
                '(' => ")",
                '{' => "}",
                _ => "",
            };
            tail = if !closer.is_empty() {
                delimited_label(body, closer).map_or(body, |(_, rest)| rest)
            } else {
                body
            };
        }
    }
    None
}

fn operand_id(input: &str, family: Family) -> Option<(&str, &str)> {
    let delim = if family == Family::Er { '"' } else { '\x60' };
    if let Some((id, tail)) = quoted(input, delim) {
        return (!id.is_empty()).then_some((id, tail));
    }
    let size = input
        .char_indices()
        .take_while(|&(i, ch)| {
            ch.is_alphanumeric()
                || ch == '_'
                || (family == Family::Er && ch == '*')
                || (family == Family::Flow
                    && (matches!(
                        ch,
                        '!' | '#' | '$' | '%' | '\'' | '*' | '+' | '?' | '\\' | '/'
                    ) || (ch == '=' && !input[i..].starts_with("=="))))
                || (matches!(ch, '-' | '.')
                    && !["--", "->", "-.", ".-", ".."]
                        .iter()
                        .any(|s| input[i..].starts_with(s)))
        })
        .map(|(i, ch)| i + ch.len_utf8())
        .last()?;
    Some(input.split_at(size))
}

fn skip_classes(mut tail: &str) -> &str {
    while let Some(classes) = tail.trim_start().strip_prefix(":::") {
        let Some((_, rest)) = operand_id(classes.trim_start(), Family::Class) else {
            break;
        };
        tail = rest;
        while let Some(after) = tail.trim_start().strip_prefix(',')
            && let Some((_, rest)) = operand_id(after.trim_start(), Family::Class)
        {
            tail = rest;
        }
    }
    tail
}

type LegacyShape<'a> = (Option<String>, Shape, Option<NodeBadge>, &'a str);

fn legacy_shape(input: &str) -> Option<Option<LegacyShape<'_>>> {
    let input = input.trim_start();
    let candidates: &[(&str, &str, Shape, Option<fn() -> NodeBadge>)] = &[
        ("(((", ")))", Shape::DoubleSquare, Some(|| NodeBadge::StateEnd)),
        ("((", "))", Shape::Round, Some(|| NodeBadge::Circle)),
        ("([", "])", Shape::Stadium, None),
        ("(-", "-)", Shape::Round, None),
        ("[[", "]]", Shape::DoubleSquare, None),
        ("[(", ")]", Shape::Cylinder, None),
        ("{{", "}}", Shape::Hexagon, None),
        ("[/", "/]", Shape::Asymmetric, None),
        ("[/", "\\]", Shape::Asymmetric, None),
        ("[\\", "\\]", Shape::Asymmetric, None),
        ("[\\", "/]", Shape::Asymmetric, None),
        ("[", "]", Shape::Square, None),
        ("(", ")", Shape::Round, None),
        ("{", "}", Shape::Diamond, None),
        (">", "]", Shape::Asymmetric, None),
    ];
    let Some((open, _, _, _)) = candidates
        .iter()
        .find(|(open, _, _, _)| input.starts_with(open))
    else {
        return Some(None);
    };
    let body = &input[open.len()..];
    let (label, tail, shape, badge) = candidates
        .iter()
        .filter(|(candidate, _, _, _)| candidate == open)
        .filter_map(|(_, close, shape, badge)| {
            let (label, tail) = delimited_label(body, close)?;
            Some((label, tail, *shape, badge.map(|f| f())))
        })
        .min_by_key(|(label, _, _, _)| label.len())?;
    let label = if *open == "[" {
        label
            .strip_prefix('|')
            .and_then(|data| data.split_once('|'))
            .filter(|(data, _)| data.contains(':'))
            .map_or(label, |(_, label)| label)
    } else {
        label
    };
    Some(Some((Some(clean_label(label)), shape, badge, tail)))
}

fn metadata_body(input: &str) -> Option<(&str, &str)> {
    let mut tail = input.strip_prefix("@{")?;
    let mut depth = 1;
    while let Some(ch) = tail.chars().next() {
        if matches!(ch, '"' | '\'' | '\x60')
            && let Some((_, rest)) = quoted(tail, ch)
        {
            tail = rest;
            continue;
        }
        let rest = &tail[ch.len_utf8()..];
        if ch == '{' {
            depth += 1;
        } else if ch == '}' {
            depth -= 1;
            if depth == 0 {
                return Some((&input[1..input.len() - rest.len()], rest));
            }
        }
        tail = rest;
    }
    None
}

fn parse_metadata(input: &str) -> Option<(Metadata, &str)> {
    let (map, rest) = metadata_body(input)?;
    if let Ok(data) = serde_yaml::from_str::<Metadata>(map) {
        return Some((data, rest));
    }
    None
}

fn metadata_text<'a>(map: &'a Metadata, key: &str) -> Option<&'a str> {
    map.get(key)?.as_str()
}

fn metadata_shape(alias: &str) -> Option<(Shape, Option<NodeBadge>)> {
    use NodeBadge::*;
    use Shape::*;
    let custom = |s: &str| Some(Custom(clean_label(s)));
    let (shape, badge) = match alias {
        "rect" | "proc" | "process" | "rectangle" | "squareRect" => (Square, None),
        "rounded" | "event" | "roundedRect" => (Round, None),
        "stadium" | "terminal" | "pill" => (Stadium, None),
        "fr-rect" | "subprocess" | "subproc" | "framed-rectangle" | "subroutine" => {
            (DoubleSquare, None)
        }
        "circle" | "circ" => (Round, Some(Circle)),
        "dbl-circ" | "double-circle" | "doublecircle" => (DoubleSquare, custom("double circle")),
        "sm-circ" | "start" | "small-circle" | "stateStart" => (Round, Some(StateStart)),
        "fr-circ" | "stop" | "framed-circle" | "stateEnd" => (DoubleSquare, Some(StateEnd)),
        "f-circ" | "junction" | "filled-circle" => (Round, Some(Junction)),
        "cross-circ" | "summary" | "crossed-circle" => (Round, Some(CrossCircle)),
        "diam" | "decision" | "diamond" | "question" | "choice" => (Diamond, None),
        "hex" | "hexagon" | "prepare" => (Hexagon, None),
        "cyl" | "db" | "database" | "cylinder" => (Cylinder, None),
        "h-cyl" | "das" | "horizontal-cylinder" => (Cylinder, custom("DAS")),
        "lin-cyl" | "disk" | "lined-cylinder" => (Cylinder, custom("disk")),
        "datastore" | "data-store" => (Cylinder, custom("data store")),
        "lean-r" | "lean-right" | "in-out" | "lean_right" => (Asymmetric, Some(LeanRight)),
        "lean-l" | "lean-left" | "out-in" | "lean_left" => (Asymmetric, Some(LeanLeft)),
        "trap-b" | "priority" | "trapezoid-bottom" | "trapezoid" => {
            (Asymmetric, custom("trapezoid"))
        }
        "trap-t" | "manual" | "trapezoid-top" | "inv-trapezoid" | "inv_trapezoid" => {
            (Asymmetric, custom("inverse trapezoid"))
        }
        "curv-trap" | "curved-trapezoid" | "display" => (Asymmetric, custom("display")),
        "sl-rect" | "manual-input" | "sloped-rectangle" => (Asymmetric, custom("manual input")),
        "odd" | "rect_left_inv_arrow" => (Asymmetric, None),
        "tri" | "extract" | "triangle" => (Asymmetric, Some(TriangleUp)),
        "flip-tri" | "manual-file" | "flipped-triangle" => (Asymmetric, Some(TriangleDown)),
        "delay" | "half-rounded-rectangle" => (Asymmetric, custom("delay")),
        "doc" | "document" => (Note, custom("document")),
        "lin-doc" | "lined-document" => (Note, custom("lined document")),
        "docs" | "documents" | "st-doc" | "stacked-document" => (Note, custom("documents")),
        "tag-doc" | "tagged-document" => (Note, custom("tagged document")),
        "brace" | "comment" | "brace-l" => (Note, custom("{")),
        "brace-r" => (Note, custom("}")),
        "braces" => (Note, custom("{ }")),
        "notch-rect" | "card" | "notched-rectangle" => (Asymmetric, custom("card")),
        "notch-pent" | "loop-limit" | "notched-pentagon" => (Asymmetric, custom("loop limit")),
        "div-rect" | "div-proc" | "divided-rectangle" | "divided-process" => {
            (DoubleSquare, custom("divided"))
        }
        "lin-rect" | "lined-rectangle" | "lined-process" | "lin-proc" | "shaded-process" => {
            (DoubleSquare, custom("lined"))
        }
        "st-rect" | "procs" | "processes" | "stacked-rectangle" => {
            (DoubleSquare, custom("stacked"))
        }
        "tag-rect" | "tagged-rectangle" | "tag-proc" | "tagged-process" => {
            (DoubleSquare, custom("tagged"))
        }
        "bow-rect" | "stored-data" | "bow-tie-rectangle" => (Asymmetric, custom("stored data")),
        "win-pane" | "internal-storage" | "window-pane" => (DoubleSquare, custom("window")),
        "flag" | "paper-tape" => (Note, custom("paper tape")),
        "folder" | "directory" => (Asymmetric, custom("folder")),
        "fork" | "join" | "forkJoin" => (DoubleSquare, Some(ForkJoin)),
        "hourglass" | "collate" => (Diamond, Some(Hourglass)),
        "bolt" | "com-link" | "lightning-bolt" => (Asymmetric, Some(Bolt)),
        "bang" => (Hexagon, custom("!")),
        "browser" => (Square, custom("browser")),
        "bucket" => (Cylinder, custom("bucket")),
        "cloud" => (Round, custom("cloud")),
        "console" => (DoubleSquare, custom("console")),
        "person" => (Round, custom("person")),
        "text" => (Note, None),
        "state" | "usecaseEllipse" | "iconRounded" | "iconCircle" | "mindmapCircle" => {
            (Round, None)
        }
        "note" => (Note, None),
        "composite" | "collapsedGroup" => (DoubleSquare, None),
        "rectWithTitle" | "labelRect" | "block_arrow" | "iconSquare" | "icon" | "imageSquare"
        | "anchor" | "kanbanItem" | "defaultMindmapNode" | "classBox" | "erBox"
        | "requirementBox" => (Square, None),
        _ => return None,
    };
    Some((shape, badge))
}

fn group_title(input: &str, family: Family) -> Option<(Option<String>, String)> {
    if let Some((id, tail)) = operand_id(input, family) {
        let tail = tail.trim_start();
        if tail.is_empty() {
            return Some((Some(id.into()), clean_label(input)));
        }
        if let Some((title, rest)) = tail
            .strip_prefix('[')
            .and_then(|text| delimited_label(text, "]"))
            && skip_classes(rest).trim().is_empty()
        {
            return Some((Some(id.into()), clean_label(title)));
        }
    }
    let title = clean_label(input);
    (!title.is_empty()).then_some((Some(title.clone()), title))
}

fn enqueue_scope_body(input: &str, lines: &mut VecDeque<Cow<'_, str>>) {
    let mut tail = input;
    let mut depth = 0_usize;
    while let Some(ch) = tail.chars().next() {
        if matches!(ch, '"' | '\x60')
            && let Some((_, rest)) = quoted(tail, ch)
        {
            tail = rest;
            continue;
        }
        if ch == '}' && depth == 0 {
            lines.push_front(Cow::Owned(tail.to_owned()));
            break;
        }
        match ch {
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
        tail = &tail[ch.len_utf8()..];
    }
    let body = &input[..input.len() - tail.len()];
    for statement in statements(body).into_iter().rev() {
        lines.push_front(Cow::Owned(statement.to_owned()));
    }
}

fn state_declaration(input: &str) -> Option<(&str, Option<String>, &str)> {
    if let Some((_, tail)) = quoted(input, '"') {
        let title = clean_label(&input[..input.len() - tail.len()]);
        let (id, tail) = operand_id(keyword(tail.trim_start(), "as")?, Family::State)?;
        Some((id, Some(title), skip_classes(tail).trim()))
    } else {
        let (id, tail) = operand_id(input, Family::State)?;
        Some((id, None, skip_classes(tail).trim()))
    }
}

fn state_kind(input: &str) -> Option<Option<&str>> {
    if input.is_empty() {
        return Some(None);
    }
    let kind = input
        .strip_prefix("<<")
        .and_then(|s| s.strip_suffix(">>"))
        .or_else(|| input.strip_prefix("[[").and_then(|s| s.strip_suffix("]]")))?;
    matches!(kind, "fork" | "join" | "choice").then_some(Some(kind))
}

fn stereotype(input: &str) -> Option<(String, &str)> {
    let input = input.trim_start().strip_prefix("<<")?;
    let (name, rest) = input.split_once(">>")?;
    Some((clean_label(name), rest))
}

fn generic_suffix(input: &str) -> Option<(String, &str)> {
    let mut source = input.strip_prefix('~')?;
    let mut result = String::from("<");
    let mut depth = 1;
    while let Some(ch) = source.chars().next() {
        source = &source[ch.len_utf8()..];
        if ch != '~' {
            result.push(ch);
        } else if source.starts_with(|ch: char| ch.is_alphanumeric() || matches!(ch, '_' | '\x60'))
        {
            depth += 1;
            result.push('<');
        } else {
            depth -= 1;
            result.push('>');
            if depth == 0 {
                return Some((result, source));
            }
        }
    }
    None
}

fn format_generics(input: &str) -> String {
    let mut remaining = input;
    let mut result = String::with_capacity(input.len());
    while let Some(pos) = remaining.find('~') {
        result.push_str(&remaining[..pos]);
        let tail = &remaining[pos..];
        if !result.is_empty()
            && result.ends_with(|ch: char| ch.is_alphanumeric() || matches!(ch, '_' | '\x60'))
            && let Some((formatted, rest)) = generic_suffix(tail)
        {
            result.push_str(&formatted);
            remaining = rest;
        } else {
            result.push('~');
            remaining = &tail[1..];
        }
    }
    result.push_str(remaining);
    result
}

fn block_line(graph: &mut Graph, block: &mut Block, line: &str) -> Option<bool> {
    let (body, closed) = if let Some((body, tail)) = split_unquoted(line, '}') {
        if !tail.trim().is_empty() {
            return None;
        }
        (body.trim(), true)
    } else {
        (line.trim(), false)
    };
    match block {
        Block::Class(node) => {
            for member in body.split(';') {
                graph.nodes[*node].member(member.trim());
            }
        }
        Block::Entity(node, input) => {
            input.push_str(body);
            input.push('\n');
            if closed {
                graph.nodes[*node].members.extend(er_attributes(input)?);
            }
        }
        Block::Note { .. } => return None,
    }
    Some(closed)
}

fn entity_block(input: &str) -> Option<(&str, &str)> {
    let (_, tail) = operand_id(input, Family::Er)?;
    let tail = tail.trim_start();
    let tail = if let Some(alias) = tail.strip_prefix('[') {
        delimited_label(alias, "]")?.1
    } else {
        tail
    };
    let tail = skip_classes(tail);
    let body = tail.trim_start().strip_prefix('{')?;
    Some((input[..input.len() - tail.len()].trim_end(), body))
}

fn er_attribute_token(input: &str) -> Option<(&str, &str)> {
    let input = input.trim_start();
    if let Some(rest) = input.strip_prefix('*')
        && let Some((_, after)) = quoted(rest, '\x60')
    {
        return Some(input.split_at(input.len() - after.len()));
    }
    if let Some(token) = quoted(input, '\x60') {
        return Some(token);
    }
    let mut depth = 0_usize;
    let end = input
        .char_indices()
        .find_map(|(offset, ch)| {
            if depth == 0 && (ch.is_whitespace() || matches!(ch, ',' | '"' | '\x60')) {
                return Some(offset);
            }
            match ch {
                '(' | '[' => depth += 1,
                ')' | ']' => depth = depth.saturating_sub(1),
                _ => {}
            }
            None
        })
        .unwrap_or(input.len());
    let (token, tail) = input.split_at(end);
    (!token.is_empty() && token.chars().any(char::is_alphanumeric)).then_some((token, tail))
}

fn er_attributes(mut input: &str) -> Option<Vec<MemberLine>> {
    let mut fields = Vec::new();
    while !input.trim().is_empty() {
        let (kind, tail) = er_attribute_token(input)?;
        let (name, tail) = er_attribute_token(tail)?;
        let mut field = format!("{} {}", clean_label(kind), clean_label(name));
        input = tail.trim_start();
        let mut first = true;
        while let Some((key, tail)) = er_attribute_token(input) {
            if !matches!(key, "PK" | "FK" | "UK") {
                break;
            }
            field.push_str(if first { " " } else { ", " });
            field.push_str(key);
            input = tail.trim_start();
            if let Some(tail) = input.strip_prefix(',') {
                input = tail.trim_start();
                first = false;
            } else {
                break;
            }
        }
        if let Some((comment, tail)) = quoted(input, '"') {
            fields.push(MemberLine::Annotated(field, clean_label(comment)));
            input = tail;
        } else {
            fields.push(MemberLine::Plain(field));
        }
    }
    Some(fields)
}

fn flow_marker(input: &str, left: bool) -> (Option<EdgeHead>, &str) {
    if let Some(tail) = input.strip_prefix(if left { '<' } else { '>' }) {
        (Some(EdgeHead::Arrow), tail)
    } else if let Some(tail) = input.strip_prefix('o') {
        (Some(EdgeHead::OpenDiamond), tail)
    } else if let Some(tail) = input.strip_prefix('x') {
        (Some(EdgeHead::Cross), tail)
    } else {
        (None, input)
    }
}

fn run(input: &str, ch: char) -> (usize, &str) {
    let len = input.bytes().take_while(|&byte| byte == ch as u8).count();
    (len, &input[len..])
}

fn flow_connector(input: &str, split: Option<Stroke>) -> Option<(Connector, &str)> {
    let (start, tail) = if split.is_none() {
        flow_marker(input, true)
    } else {
        (None, input)
    };
    let (stroke, count, tail) = if let Some(dots) = tail.strip_prefix("-.") {
        let (count, tail) = run(dots, '.');
        (Stroke::Dashed, count + 1, tail.strip_prefix('-')?)
    } else if tail.starts_with('.') {
        let (count, tail) = run(tail, '.');
        (Stroke::Dashed, count, tail.strip_prefix('-')?)
    } else if tail.starts_with('-') {
        let (count, tail) = run(tail, '-');
        (Stroke::Solid, count, tail)
    } else if tail.starts_with('=') {
        let (count, tail) = run(tail, '=');
        (Stroke::Thick, count, tail)
    } else {
        let (count, tail) = run(tail, '~');
        (count >= 3 && start.is_none() && split.is_none()).then_some(())?;
        return Some((
            Connector {
                stroke: Stroke::Invisible,
                span: (count - 2).min(10),
                ..Connector::default()
            },
            tail,
        ));
    };
    if split.is_some_and(|expected| expected != stroke) {
        return None;
    }
    let (end, tail) = flow_marker(tail, false);
    let min = if stroke == Stroke::Dashed {
        1
    } else if start.is_some() || end.is_some() {
        2
    } else {
        3
    };
    if count < min {
        return None;
    }
    Some((
        Connector {
            start,
            end,
            stroke,
            span: (count - min + 1).min(10),
        },
        tail,
    ))
}

fn flow_connection(input: &str) -> Option<(Connector, &str, String)> {
    let complete = flow_connector(input, None);
    if let Some((connector, tail)) = complete
        && (connector.start.is_none() || connector.end.is_some())
    {
        return Some((connector, tail, String::new()));
    }
    let (left, tail) = flow_marker(input, true);
    for (prefix, stroke) in [
        ("--", Stroke::Solid),
        ("-.", Stroke::Dashed),
        ("==", Stroke::Thick),
    ] {
        if let Some(body) = tail.strip_prefix(prefix) {
            let body = body.trim_start();
            let mut scan = body;
            while let Some(ch) = scan.chars().next() {
                let i = body.len() - scan.len();
                let label = body[..i].trim_end();
                if !label.is_empty()
                    && let Some((mut connector, rest)) = flow_connector(scan, Some(stroke))
                    && (left.is_none()
                        || matches!(
                            (left, connector.end),
                            (Some(EdgeHead::Arrow), Some(EdgeHead::Arrow))
                                | (Some(EdgeHead::OpenDiamond), Some(EdgeHead::OpenDiamond))
                                | (Some(EdgeHead::Cross), Some(EdgeHead::Cross))
                        ))
                {
                    connector.start = left;
                    return Some((connector, rest, clean_label(label)));
                }
                scan = if matches!(ch, '"' | '\x60')
                    && let Some((_, rest)) = quoted(scan, ch)
                {
                    rest
                } else {
                    &scan[ch.len_utf8()..]
                };
            }
        }
    }
    let (connector, tail) = complete?;
    Some((connector, tail, String::new()))
}

fn class_connection(input: &str) -> Option<(Connector, &str)> {
    let (start, tail) = class_marker(input, true);
    let (stroke, tail) = if let Some(tail) = tail.strip_prefix("--") {
        (Stroke::Solid, tail)
    } else {
        (Stroke::Dashed, tail.strip_prefix("..")?)
    };
    let (end, tail) = class_marker(tail, false);
    Some((
        Connector {
            start,
            end,
            stroke,
            ..Connector::default()
        },
        tail,
    ))
}

fn class_marker(input: &str, left: bool) -> (Option<EdgeHead>, &str) {
    let arrow = if left { "<" } else { ">" };
    let triangle = if left { "<|" } else { "|>" };
    for (syntax, head) in [
        (triangle, EdgeHead::HollowTriangle),
        ("()", EdgeHead::Lollipop),
        ("*", EdgeHead::FilledDiamond),
        ("o", EdgeHead::OpenDiamond),
        (arrow, EdgeHead::Arrow),
    ] {
        if let Some(tail) = input.strip_prefix(syntax) {
            return (Some(head), tail);
        }
    }
    (None, input)
}

fn phrase<'a>(input: &'a str, value: &str) -> Option<&'a str> {
    let mut input = input;
    let mut words = value.split_whitespace().peekable();
    while let Some(word) = words.next() {
        if !input.get(..word.len())?.eq_ignore_ascii_case(word) {
            return None;
        }
        input = &input[word.len()..];
        if words.peek().is_some() {
            if !input.starts_with(char::is_whitespace) {
                return None;
            }
            input = input.trim_start();
        }
    }
    (!input.starts_with(|ch: char| ch.is_alphanumeric() || ch == '_')).then_some(input)
}

fn cardinality(input: &str) -> Option<(EdgeHead, &str)> {
    let input = input.trim_start();
    for (symbol, head) in [
        ("||", EdgeHead::ErOnlyOne),
        ("|o", EdgeHead::ErZeroOrOne),
        ("o|", EdgeHead::ErZeroOrOne),
        ("}|", EdgeHead::ErOneOrMore),
        ("|{", EdgeHead::ErOneOrMore),
        ("}o", EdgeHead::ErZeroOrMore),
        ("o{", EdgeHead::ErZeroOrMore),
    ] {
        if let Some(tail) = input.strip_prefix(symbol) {
            return Some((head, tail));
        }
    }
    let aliases = [
        ("zero or one", EdgeHead::ErZeroOrOne),
        ("one or zero", EdgeHead::ErZeroOrOne),
        ("one or more", EdgeHead::ErOneOrMore),
        ("one or many", EdgeHead::ErOneOrMore),
        ("zero or more", EdgeHead::ErZeroOrMore),
        ("zero or many", EdgeHead::ErZeroOrMore),
        ("only one", EdgeHead::ErOnlyOne),
        ("many(1)", EdgeHead::ErOneOrMore),
        ("many(0)", EdgeHead::ErZeroOrMore),
        ("many", EdgeHead::ErZeroOrMore),
        ("one", EdgeHead::ErOnlyOne),
        ("1+", EdgeHead::ErOneOrMore),
        ("0+", EdgeHead::ErZeroOrMore),
        ("1", EdgeHead::ErOnlyOne),
        ("u", EdgeHead::ErUnknown),
    ];
    aliases
        .into_iter()
        .find_map(|(name, head)| phrase(input, name).map(|tail| (head, tail)))
}

fn er_connection(input: &str) -> Option<(Connector, &str)> {
    let (start, tail) = cardinality(input)?;
    let tail = tail.trim_start();
    let (stroke, tail) = if let Some(tail) = tail.strip_prefix("--").or_else(|| phrase(tail, "to"))
    {
        (Stroke::Solid, tail)
    } else {
        let tail = ["..", ".-", "-."]
            .iter()
            .find_map(|code| tail.strip_prefix(code))
            .or_else(|| phrase(tail, "optionally to"))?;
        (Stroke::Dashed, tail)
    };
    let (end, tail) = cardinality(tail)?;
    Some((
        Connector {
            start: Some(start),
            end: Some(end),
            stroke,
            ..Connector::default()
        },
        tail,
    ))
}
