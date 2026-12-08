#[path = "graph_layout.rs"]
mod layout;

use std::{
    borrow::Cow,
    collections::{HashMap, VecDeque},
};

use super::{
    canvas::{Canvas, Point, SEP_SOLID, Shape, Stroke},
    clean_label,
    glyphs::{ArrowDir, DiagramGlyphs},
    statements,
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

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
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
