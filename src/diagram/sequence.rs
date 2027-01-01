use std::collections::HashMap;

use crate::{
    text::{self, Span},
    theme::Role,
};

use super::{
    canvas::{Canvas, Shape, Stroke},
    clean_label,
    glyphs::DiagramGlyphs,
    valid_id, wrap_str,
};

const TRANSCRIPT_WIDTH: usize = 30;
const MAX_NESTING: usize = 128;

type Lane = usize;

#[derive(Default)]
pub(super) struct Sequence {
    lanes: Vec<Participant>,
    ids: HashMap<String, Lane>,
    boxes: Vec<String>,
    events: Vec<Event>,
    title: Option<String>,
}

struct Participant {
    id: String,
    label: String,
    shape: Shape,
    group: Option<usize>,
    created_in_sequence: bool,
}

enum Event {
    Message(Message),
    Note {
        placement: Placement,
        from: Lane,
        to: Lane,
        label: String,
    },
    Activation {
        lane: Lane,
        start: bool,
        call: bool,
    },
    Open(String),
    Branch(String),
    Close,
    Comment(String),
}

struct Message {
    from: Lane,
    to: Lane,
    arrow: Arrow,
    label: String,
    number: Option<String>,
    central: (bool, bool),
    activation: Option<bool>,
    create: Option<Lane>,
    destroy: Option<Lane>,
}

impl Message {
    fn new(from: Lane, to: Lane, arrow: Arrow, label: String) -> Self {
        Self {
            from,
            to,
            arrow,
            label,
            number: None,
            central: (false, false),
            activation: None,
            create: None,
            destroy: None,
        }
    }

    fn caption(&self) -> String {
        match &self.number {
            Some(number) => format!("{number}. {}", self.label),
            None => self.label.clone(),
        }
    }
}

#[derive(Clone, Copy)]
enum Placement {
    Left,
    Right,
    Over,
}

#[derive(Clone, Copy)]
enum Head {
    None,
    Filled,
    Both,
    Cross,
    Open,
    Half { top: bool, stick: bool },
}

#[derive(Clone, Copy)]
struct Arrow {
    stroke: Stroke,
    head: Head,
    reverse: bool,
}

impl Arrow {
    const CALL: Self = Self::new(false, Head::Filled, false);
    const REPLY: Self = Self::new(true, Head::Filled, false);
    const ASYNC: Self = Self::new(false, Head::Open, false);

    const fn new(dashed: bool, head: Head, reverse: bool) -> Self {
        Self {
            stroke: if dashed {
                Stroke::Dashed
            } else {
                Stroke::Solid
            },
            head,
            reverse,
        }
    }

    // Match each connector at its leading byte, with the longer forms first.
    fn parse(s: &str) -> Option<(&str, Self)> {
        const TOP: Head = Head::Half {
            top: true,
            stick: false,
        };
        const BOTTOM: Head = Head::Half {
            top: false,
            stick: false,
        };
        const STICK_TOP: Head = Head::Half {
            top: true,
            stick: true,
        };
        const STICK_BOTTOM: Head = Head::Half {
            top: false,
            stick: true,
        };
        const TOKENS: &[(&str, Head)] = &[
            ("<<-->>", Head::Both),
            ("<<->>", Head::Both),
            ("-->>", Head::Filled),
            ("->>", Head::Filled),
            ("-->", Head::None),
            ("->", Head::None),
            ("--x", Head::Cross),
            ("-x", Head::Cross),
            ("--)", Head::Open),
            ("-)", Head::Open),
            (r"--|\", TOP),
            (r"-|\", TOP),
            ("--|/", BOTTOM),
            ("-|/", BOTTOM),
            ("/|--", TOP),
            ("/|-", TOP),
            (r"\|--", BOTTOM),
            (r"\|-", BOTTOM),
            (r"--\\", STICK_TOP),
            (r"-\\", STICK_TOP),
            ("--//", STICK_BOTTOM),
            ("-//", STICK_BOTTOM),
            ("//--", STICK_TOP),
            ("//-", STICK_TOP),
            (r"\\--", STICK_BOTTOM),
            (r"\\-", STICK_BOTTOM),
        ];
        TOKENS.iter().find_map(|&(token, head)| {
            let reverse = token.starts_with(['/', '\\']);
            s.strip_prefix(token)
                .map(|rest| (rest, Self::new(token.contains("--"), head, reverse)))
        })
    }

    fn tip<'a>(self, right: bool, glyphs: &'a DiagramGlyphs) -> &'a str {
        let a = &glyphs.arrows;
        match (self.head, right) {
            (Head::None, _) => "",
            (Head::Filled | Head::Both, true) => &a.right,
            (Head::Filled | Head::Both, false) => &a.left,
            (Head::Cross, _) => &a.seq_destroy,
            (Head::Open, true) => &a.open_right,
            (Head::Open, false) => &a.open_left,
            (Head::Half { top, stick: false }, _) => match (top, right) {
                (true, true) => &a.half_upper_right,
                (true, false) => &a.half_upper_left,
                (false, true) => &a.half_lower_right,
                (false, false) => &a.half_lower_left,
            },
            (Head::Half { top, stick: true }, _) if top == right => &a.stick_down,
            (Head::Half { stick: true, .. }, _) => &a.stick_up,
        }
    }

    fn transcript(self, glyphs: &DiagramGlyphs) -> String {
        let unit = if self.stroke == Stroke::Dashed {
            glyphs.box_draw.dash_h.as_ref()
        } else {
            glyphs.box_draw.h.as_ref()
        };
        let shaft = format!("{unit}{unit}");
        let start = if self.reverse || matches!(self.head, Head::Both) {
            self.tip(false, glyphs)
        } else {
            ""
        };
        let end = if self.reverse {
            ""
        } else {
            self.tip(true, glyphs)
        };
        format!("{start}{shaft}{end}")
    }
}

pub(super) fn render_family(
    name: &str,
    raw_lines: &[&str],
    source_lines: &[usize],
    config: &HashMap<String, String>,
    limit: usize,
    glyphs: &DiagramGlyphs,
) -> Result<Vec<Vec<Span>>, String> {
    let source = raw_lines.join("\n");
    let mut sequence = Sequence::default();
    if name.eq_ignore_ascii_case("zenuml") {
        sequence.parse_zen(&source)
    } else {
        sequence.parse_mermaid(
            &source,
            enabled(config, "showSequenceNumbers"),
            enabled(config, "zmdLooseSemicolons"),
        )
    }
    .map_err(|line| {
        let original = source_lines.get(line).copied().unwrap_or(line + 2);
        format!("unsupported {name} syntax at line {original}")
    })?;
    if sequence.lanes.is_empty() {
        return Err(format!("unsupported {name} syntax: no participants"));
    }

    let mirror = enabled(config, "mirrorActors");
    let mut rows = match sequence.draw(limit, mirror, glyphs) {
        Ok(rows) => rows,
        Err(_) if limit >= TRANSCRIPT_WIDTH => sequence.transcript(limit, glyphs),
        Err(err) => return Err(err),
    };
    if let Some(title) = sequence.title.as_ref().filter(|title| !title.is_empty()) {
        let mut titled = Vec::new();
        transcript_row(&mut titled, title, Role::Node, 0, limit, glyphs);
        for span in titled.iter_mut().flatten() {
            span.style.bold = true;
        }
        titled.push(Vec::new());
        titled.append(&mut rows);
        rows = titled;
    }
    Ok(rows)
}

fn enabled(config: &HashMap<String, String>, key: &str) -> bool {
    config
        .get(key)
        .is_some_and(|value| value.eq_ignore_ascii_case("true"))
}

impl Sequence {
    fn lane(&mut self, id: String) -> Lane {
        if let Some(&lane) = self.ids.get(&id) {
            return lane;
        }
        let lane = self.lanes.len();
        self.lanes.push(Participant {
            label: if id.is_empty() {
                "External".into()
            } else {
                display_text(&id)
            },
            id: id.clone(),
            shape: Shape::Round,
            group: None,
            created_in_sequence: false,
        });
        self.ids.insert(id, lane);
        lane
    }

    fn declare(&mut self, tail: &str, kind: &str, group: Option<usize>) -> Option<Lane> {
        let (id, rest) = if let Some(start) = find_outside(tail, "@{") {
            (&tail[..start], &tail[start + 1..])
        } else {
            let (id, alias) = alias_parts(tail);
            let lane = self.lane(participant_id(id)?);
            self.set_participant(lane, kind, alias, group);
            return Some(lane);
        };
        let mut depth = 0;
        let end = outside(rest).find_map(|(at, ch)| match ch {
            '{' => {
                depth += 1;
                None
            }
            '}' => {
                depth -= 1;
                (depth == 0).then_some(at)
            }
            _ => None,
        })?;
        let metadata = parse_metadata(&rest[..=end])?;
        let after = rest[end + 1..].trim();
        let alias = if after.is_empty() {
            metadata.get("alias").and_then(serde_json::Value::as_str)
        } else {
            Some(after_keyword(after, "as")?)
        };
        let kind = metadata
            .get("type")
            .and_then(serde_json::Value::as_str)
            .unwrap_or(kind);
        let lane = self.lane(participant_id(id)?);
        self.set_participant(lane, kind, alias, group);
        Some(lane)
    }

    fn set_participant(
        &mut self,
        lane: Lane,
        kind: &str,
        alias: Option<&str>,
        group: Option<usize>,
    ) {
        let participant = &mut self.lanes[lane];
        if let Some(shape) = participant_shape(kind) {
            participant.shape = shape;
        }
        if let Some(alias) = alias {
            participant.label = message_text(alias);
        }
        if group.is_some() {
            participant.group = group;
        }
    }

    fn message(&mut self, message: Message) {
        self.events.push(Event::Message(message));
    }

    fn activation(&mut self, lane: Lane, start: bool, call: bool) {
        self.events.push(Event::Activation { lane, start, call });
    }
}

fn participant_shape(kind: &str) -> Option<Shape> {
    Some(match kind.to_ascii_lowercase().as_str() {
        "participant" => Shape::Square,
        "actor" => Shape::Round,
        "boundary" => Shape::Asymmetric,
        "control" => Shape::Diamond,
        "entity" => Shape::Square,
        "database" => Shape::Cylinder,
        "collections" => Shape::DoubleSquare,
        "queue" => Shape::Hexagon,
        _ => return None,
    })
}

fn display_text(s: &str) -> String {
    text::safe(s).replace('\t', " ")
}

fn label_text(s: &str) -> String {
    let s = s.trim();
    let s = s
        .strip_prefix('\'')
        .and_then(|s| s.strip_suffix('\''))
        .unwrap_or(s);
    let mut normalized = String::new();
    let mut rest = s;
    while let Some(start) = rest.find('<') {
        normalized.push_str(&rest[..start]);
        rest = &rest[start + 1..];
        // The whitespace around the slash is optional, including in <BR />.
        if let Some(end) = rest.bytes().take(8).position(|byte| byte == b'>') {
            let tag = rest[..end].trim();
            if tag
                .trim_end_matches('/')
                .trim_end()
                .eq_ignore_ascii_case("br")
            {
                normalized.push_str("<br>");
                rest = &rest[end + 1..];
                continue;
            }
        }
        normalized.push('<');
    }
    normalized.push_str(rest);
    display_text(&clean_label(&normalized))
}

fn message_text(s: &str) -> String {
    let s = s.trim();
    let directive = s.strip_prefix(':').unwrap_or(s);
    label_text(
        directive
            .strip_prefix("wrap:")
            .or_else(|| directive.strip_prefix("nowrap:"))
            .unwrap_or(s),
    )
}

fn after_keyword<'a>(s: &'a str, key: &str) -> Option<&'a str> {
    let head = s.get(..key.len())?;
    let tail = &s[key.len()..];
    (head.eq_ignore_ascii_case(key) && (tail.is_empty() || tail.starts_with(char::is_whitespace)))
        .then(|| tail.trim_start())
}

fn title_text(s: &str) -> Option<&str> {
    after_keyword(s, "title").or_else(|| {
        let (head, tail) = s.split_once(':')?;
        head.trim_end()
            .eq_ignore_ascii_case("title")
            .then_some(tail.trim_start())
    })
}

#[derive(Default)]
struct Quotes {
    delimiter: Option<char>,
    escaped: bool,
}

impl Quotes {
    // Single quotes inside identifiers and prose are apostrophes.
    fn protected(&mut self, input: &str, at: usize, ch: char) -> bool {
        if let Some(quote) = self.delimiter {
            if self.escaped {
                self.escaped = false;
            } else if ch == '\\' {
                self.escaped = true;
            } else if ch == quote {
                self.delimiter = None;
            }
            true
        } else if matches!(ch, '"' | '`')
            || ch == '\''
                && (!input[..at].ends_with(char::is_alphanumeric) || input[..at].ends_with("-x"))
        {
            self.delimiter = Some(ch);
            true
        } else {
            false
        }
    }
}

fn outside(s: &str) -> impl Iterator<Item = (usize, char)> + '_ {
    let mut quotes = Quotes::default();
    s.char_indices()
        .filter(move |&(at, ch)| !quotes.protected(s, at, ch))
}

fn find_outside(s: &str, needle: &str) -> Option<usize> {
    outside(s).find_map(|(at, _)| s[at..].starts_with(needle).then_some(at))
}

fn alias_parts(s: &str) -> (&str, Option<&str>) {
    for (at, ch) in outside(s) {
        if ch.is_whitespace()
            && let Some(alias) = after_keyword(s[at..].trim_start(), "as")
        {
            return (&s[..at], Some(alias));
        }
    }
    (s, None)
}

fn participant_id(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let quote = raw.chars().next()?;
    if matches!(quote, '"' | '\'' | '`') {
        let mut id = String::new();
        let mut chars = raw[quote.len_utf8()..].char_indices().peekable();
        while let Some((at, ch)) = chars.next() {
            if ch == quote {
                return (!id.is_empty() && at + 2 * quote.len_utf8() == raw.len()).then_some(id);
            }
            if ch == '\\'
                && chars
                    .peek()
                    .is_some_and(|&(_, next)| next == quote || next == '\\')
            {
                if let Some((_, escaped)) = chars.next() {
                    id.push(escaped);
                }
            } else {
                id.push(ch);
            }
        }
        return None;
    }
    (valid_id(raw)
        || !raw
            .chars()
            .any(|ch| "<>+:,;@(){}[]/\\|\"`\n\r".contains(ch)))
    .then(|| raw.to_owned())
}

fn parse_metadata(s: &str) -> Option<serde_json::Value> {
    // Mermaid's participant map accepts YAML-style bare keys as well as JSON.
    if let Ok(value) = serde_json::from_str(s) {
        return Some(value);
    }
    let value: serde_yaml::Value = serde_yaml::from_str(s).ok()?;
    serde_json::to_value(value).ok()
}

fn is_entity_end(source: &str, at: usize) -> bool {
    let before = &source.as_bytes()[at.saturating_sub(13)..at];
    let Some(mark) = before.iter().rposition(|&byte| matches!(byte, b'&' | b'#')) else {
        return false;
    };
    let key = &before[mark + 1..];
    matches!(key, b"amp" | b"lt" | b"gt" | b"quot" | b"apos" | b"nbsp")
        || before[mark] == b'#'
            && (key
                .strip_prefix(b"x")
                .or_else(|| key.strip_prefix(b"X"))
                .is_some_and(|hex| !hex.is_empty() && hex.iter().all(u8::is_ascii_hexdigit))
                || !key.is_empty() && key.iter().all(u8::is_ascii_digit))
}

fn mermaid_statements(source: &str) -> Vec<(usize, &str)> {
    let (mut start, mut line, mut start_line) = (0, 0, 0);
    let (mut braces, mut comment) = (0_usize, false);
    let mut quotes = Quotes::default();
    let mut result = Vec::new();
    for (at, ch) in source.char_indices() {
        if comment {
            if ch == '\n' {
                line += 1;
                start = at + 1;
                start_line = line;
                comment = false;
            }
            continue;
        }
        if ch == '\n' && braces == 0 {
            result.push((start_line, source[start..at].trim_end()));
            start = at + 1;
            start_line = line + 1;
            quotes = Quotes::default();
        } else if !quotes.protected(source, at, ch) {
            match ch {
                '{' if braces > 0 || source[..at].ends_with('@') => braces += 1,
                '}' if braces > 0 => braces -= 1,
                '%' if braces == 0 && source[at..].starts_with("%%") => {
                    result.push((start_line, source[start..at].trim_end()));
                    comment = true;
                }
                '#' if braces == 0 && source[start..at].trim().is_empty() => {
                    comment = true;
                }
                ';' if braces == 0 && !is_entity_end(source, at) => {
                    result.push((start_line, source[start..at].trim_end()));
                    start = at + 1;
                    start_line = line;
                }
                _ => {}
            }
        }
        line += usize::from(ch == '\n');
    }
    if !comment {
        result.push((start_line, source[start..].trim_end()));
    }
    result.retain(|(_, statement)| !statement.trim_start().is_empty());
    result
}

struct Signal<'a> {
    from: String,
    to: String,
    arrow: Arrow,
    label: &'a str,
    central: (bool, bool),
    activation: Option<bool>,
}

fn mermaid_signal(s: &str) -> Option<Signal<'_>> {
    let colon = find_outside(s, ":")?;
    let link = &s[..colon];
    for (at, _) in outside(link) {
        let Some((right, arrow)) = Arrow::parse(&link[at..]) else {
            continue;
        };
        let left = link[..at].trim_end();
        let right = right.trim_start();
        let (left, central_from) = left.strip_suffix("()").map_or((left, false), |s| (s, true));
        let (right, central_to) = right
            .strip_prefix("()")
            .map_or((right, false), |s| (s, true));
        let (right, activation) = match right.trim_start().as_bytes().first() {
            Some(b'+') => (&right.trim_start()[1..], Some(true)),
            Some(b'-') if !right.trim_start().starts_with("--") => {
                (&right.trim_start()[1..], Some(false))
            }
            _ => (right, None),
        };
        if let (Some(from), Some(to)) = (participant_id(left), participant_id(right)) {
            return Some(Signal {
                from,
                to,
                arrow,
                label: &s[colon + 1..],
                central: (central_from, central_to),
                activation,
            });
        }
    }
    None
}

struct Numbering {
    visible: bool,
    next: i128,
    step: i128,
}

impl Numbering {
    fn new(visible: bool) -> Self {
        Self {
            visible,
            next: 100,
            step: 100,
        }
    }

    fn configure(&mut self, args: &str) -> Option<()> {
        if args.eq_ignore_ascii_case("off") {
            self.visible = false;
            return Some(());
        }
        let mut numbers = after_keyword(args, "start")
            .unwrap_or(args)
            .split_whitespace();
        if let Some(start) = numbers.next() {
            self.next = decimal(start)?;
            self.step = numbers.next().map_or(Some(100), decimal)?;
            if numbers.next().is_some() {
                return None;
            }
        }
        self.visible = true;
        Some(())
    }

    fn advance(&mut self) -> Option<String> {
        let current = self.next;
        self.next = self.next.saturating_add(self.step);
        if !self.visible {
            return None;
        }
        Some(match current % 100 {
            0 => (current / 100).to_string(),
            fraction => format!("{}.{fraction:02}", current / 100)
                .trim_end_matches('0')
                .to_owned(),
        })
    }
}

fn decimal(s: &str) -> Option<i128> {
    let (whole, fraction) = s.split_once('.').unwrap_or((s, ""));
    if whole.is_empty() && fraction.is_empty()
        || fraction.len() > 2
        || !whole
            .bytes()
            .chain(fraction.bytes())
            .all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let whole: i128 = if whole.is_empty() {
        0
    } else {
        whole.parse().ok()?
    };
    let scale = if fraction.len() == 1 { 10 } else { 1 };
    let fraction: i128 = if fraction.is_empty() {
        0
    } else {
        fraction.parse().ok()?
    };
    whole.checked_mul(100)?.checked_add(fraction * scale)
}

fn box_title(s: &str) -> String {
    const COLORS: &str = "aliceblue antiquewhite aqua aquamarine azure beige bisque black blanchedalmond blue \
        blueviolet brown burlywood cadetblue chartreuse chocolate coral cornflowerblue cornsilk \
        crimson cyan darkblue darkcyan darkgoldenrod darkgray darkgreen darkgrey darkkhaki \
        darkmagenta darkolivegreen darkorange darkorchid darkred darksalmon darkseagreen \
        darkslateblue darkslategray darkslategrey darkturquoise darkviolet deeppink deepskyblue \
        dimgray dimgrey dodgerblue firebrick floralwhite forestgreen fuchsia gainsboro ghostwhite \
        gold goldenrod gray green greenyellow grey honeydew hotpink indianred indigo ivory khaki \
        lavender lavenderblush lawngreen lemonchiffon lightblue lightcoral lightcyan \
        lightgoldenrodyellow lightgray lightgreen lightgrey lightpink lightsalmon lightseagreen \
        lightskyblue lightslategray lightslategrey lightsteelblue lightyellow lime limegreen linen \
        magenta maroon mediumaquamarine mediumblue mediumorchid mediumpurple mediumseagreen \
        mediumslateblue mediumspringgreen mediumturquoise mediumvioletred midnightblue mintcream \
        mistyrose moccasin navajowhite navy oldlace olive olivedrab orange orangered orchid \
        palegoldenrod palegreen paleturquoise palevioletred papayawhip peachpuff peru pink plum \
        powderblue purple rebeccapurple red rosybrown royalblue saddlebrown salmon sandybrown \
        seagreen seashell sienna silver skyblue slateblue slategray slategrey snow springgreen \
        steelblue tan teal thistle tomato transparent turquoise violet wheat white whitesmoke \
        yellow yellowgreen";
    let (first, rest) = s.split_once(char::is_whitespace).unwrap_or((s, ""));
    if first.strip_prefix('#').is_some_and(|hex| {
        matches!(hex.len(), 3 | 4 | 6 | 8) && hex.bytes().all(|byte| byte.is_ascii_hexdigit())
    }) || COLORS
        .split_ascii_whitespace()
        .any(|color| first.eq_ignore_ascii_case(color))
    {
        return message_text(rest);
    }
    if let Some((function, args)) = s.split_once('(')
        && ["rgb", "rgba", "hsl", "hsla"]
            .iter()
            .any(|f| function.trim_end().eq_ignore_ascii_case(f))
        && let Some((_, title)) = args.split_once(')')
    {
        return message_text(title);
    }
    message_text(s)
}

#[derive(Default)]
struct MermaidState {
    box_id: Option<usize>,
    fragments: Vec<&'static str>,
    create: Option<Lane>,
    destroy: Option<Lane>,
    active: HashMap<Lane, usize>,
}

impl Sequence {
    fn parse_mermaid(
        &mut self,
        source: &str,
        numbered: bool,
        loose_semicolons: bool,
    ) -> Result<(), usize> {
        let mut state = MermaidState::default();
        let mut numbers = Numbering::new(numbered);
        let mut end_line = 0;
        let mut after_label = false;
        for (line, statement) in mermaid_statements(source) {
            after_label = self
                .mermaid_statement(
                    statement,
                    &mut state,
                    &mut numbers,
                    loose_semicolons && after_label && line == end_line,
                )
                .ok_or(line)?;
            end_line = line;
        }
        (state.box_id.is_none()
            && state.fragments.is_empty()
            && state.create.is_none()
            && state.destroy.is_none())
        .then_some(())
        .ok_or(end_line)
    }

    /// Returns whether an unrecognized segment after a semicolon may extend this label.
    fn mermaid_statement(
        &mut self,
        raw: &str,
        state: &mut MermaidState,
        numbers: &mut Numbering,
        after_label: bool,
    ) -> Option<bool> {
        let s = raw.trim_start();
        let (head, tail) = s.split_once(char::is_whitespace).unwrap_or((s, ""));
        let kind = head.to_ascii_lowercase();
        let tail = tail.trim_start();
        if kind == "end" && tail.is_empty() {
            if state.box_id.take().is_none() {
                state.fragments.pop()?;
                self.events.push(Event::Close);
            }
        } else if kind == "box" && state.box_id.is_none() && state.fragments.is_empty() {
            state.box_id = Some(self.boxes.len());
            self.boxes.push(box_title(tail));
        } else if participant_shape(&kind).is_some()
            && (Arrow::parse(tail).is_none() || find_outside(tail, ":").is_none())
        {
            self.declare(tail, &kind, state.box_id)?;
        } else if state.box_id.is_some() {
            find_outside(s, "@{")?;
            self.declare(s, "participant", state.box_id)?;
        } else if kind == "create" {
            let (kind, declaration) = tail.split_once(char::is_whitespace)?;
            if state.create.is_some() || participant_shape(kind).is_none() {
                return None;
            }
            let new_lane = self.lanes.len();
            let lane = self.declare(declaration.trim_start(), kind, None)?;
            if lane != new_lane {
                return None;
            }
            self.lanes[lane].created_in_sequence = true;
            state.create = Some(lane);
        } else if kind == "destroy" {
            if state.destroy.is_some() {
                return None;
            }
            state.destroy = Some(self.lane(participant_id(tail)?));
        } else if let Some(signal) = mermaid_signal(s) {
            let from = self.lane(signal.from);
            let to = self.lane(signal.to);
            let mut message = Message::new(from, to, signal.arrow, message_text(signal.label));
            message.number = numbers.advance();
            message.central = signal.central;
            message.activation = signal.activation;
            message.create = state.create.take();
            message.destroy = state.destroy.take();
            if message.create.is_some_and(|lane| lane != to)
                || message
                    .destroy
                    .is_some_and(|lane| lane != to && lane != from)
            {
                return None;
            }
            if let Some(start) = message.activation {
                let target = if start { to } else { from };
                if start {
                    *state.active.entry(target).or_default() += 1;
                } else {
                    let depth = state.active.entry(target).or_default();
                    if *depth == 0 {
                        return None;
                    }
                    *depth -= 1;
                }
            }
            self.message(message);
            return Some(true);
        } else if matches!(kind.as_str(), "activate" | "deactivate") {
            let lane = self.lane(participant_id(tail)?);
            let start = kind == "activate";
            if start {
                *state.active.entry(lane).or_default() += 1;
            } else {
                let depth = state.active.entry(lane).or_default();
                if *depth == 0 {
                    return None;
                }
                *depth -= 1;
            }
            self.activation(lane, start, false);
        } else if kind == "note" {
            self.mermaid_note(tail)?;
            return Some(true);
        } else if kind == "autonumber" {
            numbers.configure(tail)?;
        } else if let Some(fragment) = sequence_fragment(&kind) {
            if state.fragments.len() == MAX_NESTING {
                return None;
            }
            state.fragments.push(fragment);
            self.events
                .push(Event::Open(fragment_caption(fragment, &message_text(tail))));
        } else if matches!(kind.as_str(), "else" | "and" | "option") {
            let fragment = *state.fragments.last()?;
            if !matches!(
                (fragment, kind.as_str()),
                ("alt", "else") | ("par" | "par_over", "and") | ("critical", "option")
            ) {
                return None;
            }
            self.events
                .push(Event::Branch(fragment_caption(&kind, &message_text(tail))));
        } else if let Some(title) = title_text(s) {
            self.title = Some(label_text(title));
        } else if matches!(kind.as_str(), "link" | "links" | "properties" | "details") {
            let colon = find_outside(tail, ":")?;
            self.lane(participant_id(&tail[..colon])?);
        } else if !matches!(kind.trim_end_matches(':'), "wrap" | "nowrap") {
            // The metadata spelling can appear without an explicit participant keyword.
            if find_outside(s, "@{").is_some() {
                self.declare(s, "participant", None)?;
            } else if after_label {
                // Only unknown syntax reaches this point. Valid statements and
                // invalid state transitions (e.g. unmatched end) keep their meaning.
                let label = match self.events.last_mut()? {
                    Event::Message(message) => &mut message.label,
                    Event::Note { label, .. } => label,
                    _ => return None,
                };
                label.push(';');
                label.push_str(&raw[..raw.len() - s.len()]);
                label.push_str(&label_text(s));
                return Some(true);
            } else {
                return None;
            }
        }
        Some(false)
    }

    fn mermaid_note(&mut self, tail: &str) -> Option<()> {
        let colon = find_outside(tail, ":")?;
        let target = tail[..colon].trim();
        let (placement, ids) = if let Some(ids) = after_keyword(target, "over") {
            (Placement::Over, ids)
        } else if let Some(ids) = after_keyword(target, "left").and_then(|s| after_keyword(s, "of"))
        {
            (Placement::Left, ids)
        } else {
            (
                Placement::Right,
                after_keyword(after_keyword(target, "right")?, "of")?,
            )
        };
        let comma = find_outside(ids, ",");
        let a = comma.map_or(ids, |at| &ids[..at]);
        let from = self.lane(participant_id(a)?);
        let to = if let Some(comma) = comma {
            if !matches!(placement, Placement::Over) {
                return None;
            }
            self.lane(participant_id(&ids[comma + 1..])?)
        } else {
            from
        };
        self.events.push(Event::Note {
            placement,
            from,
            to,
            label: message_text(&tail[colon + 1..]),
        });
        Some(())
    }
}

fn sequence_fragment(kind: &str) -> Option<&'static str> {
    [
        "loop", "opt", "alt", "par", "par_over", "critical", "break", "rect",
    ]
    .into_iter()
    .find(|&fragment| fragment == kind)
}

fn fragment_caption(kind: &str, tail: &str) -> String {
    if tail.is_empty() {
        format!("[{kind}]")
    } else {
        format!("[{kind} {tail}]")
    }
}

enum ZenToken<'a> {
    Statement(&'a str),
    Comment(&'a str),
    Open,
    Close,
}

fn zen_tokens(source: &str) -> Vec<(usize, ZenToken<'_>)> {
    let mut tokens = Vec::new();
    let (mut start, mut start_line, mut line) = (0, 0, 0);
    let (mut parens, mut message_braces) = (0_usize, 0_usize);
    let (mut comment, mut arrow, mut message) = (None, false, false);
    let mut quotes = Quotes::default();

    for (at, ch) in source.char_indices() {
        if let Some(from) = comment {
            if ch == '\n' {
                tokens.push((line, ZenToken::Comment(source[from..at].trim())));
                comment = None;
                start = at + 1;
                start_line = line + 1;
            }
        } else if !quotes.protected(source, at, ch) {
            let rest = &source[at..];
            let inline_comment = rest.starts_with("//")
                && (at == start || source[..at].ends_with(|c: char| c.is_whitespace() || c == ')'));
            let separator = if inline_comment {
                comment = Some(at + 2);
                true
            } else if !message && matches!(ch, '(' | '[') {
                parens += 1;
                false
            } else if !message && matches!(ch, ')' | ']') && parens > 0 {
                parens -= 1;
                false
            } else if parens > 0 {
                false
            } else {
                match ch {
                    '-' if rest.starts_with("->") => {
                        arrow = true;
                        false
                    }
                    ':' if arrow => {
                        message = true;
                        false
                    }
                    '{' if message => {
                        message_braces += 1;
                        false
                    }
                    '}' if message_braces > 0 => {
                        message_braces -= 1;
                        false
                    }
                    '{' | '}' | '\n' => true,
                    ';' => !is_entity_end(source, at),
                    _ => false,
                }
            };
            if separator {
                push_zen_statement(&mut tokens, start_line, &source[start..at]);
                if !inline_comment {
                    match ch {
                        '{' => tokens.push((line, ZenToken::Open)),
                        '}' => tokens.push((line, ZenToken::Close)),
                        _ => {}
                    }
                }
                start = at + 1;
                start_line = line + usize::from(ch == '\n');
                arrow = false;
                message = false;
                message_braces = 0;
            }
        }
        line += usize::from(ch == '\n');
    }
    if let Some(from) = comment {
        tokens.push((line, ZenToken::Comment(source[from..].trim())));
    } else {
        push_zen_statement(&mut tokens, start_line, &source[start..]);
    }
    tokens
}

fn push_zen_statement<'a>(
    tokens: &mut Vec<(usize, ZenToken<'a>)>,
    line: usize,
    statement: &'a str,
) {
    let statement = statement.trim();
    if !statement.is_empty() {
        tokens.push((line, ZenToken::Statement(statement)));
    }
}

struct Call {
    from: Lane,
    to: Lane,
    assignment: Option<String>,
    replied: bool,
}

enum ZenScope {
    Group(usize),
    Fragment(&'static str),
    Call(Call),
}

#[derive(Default)]
struct ZenState {
    scopes: Vec<ZenScope>,
    closed_fragment: Option<&'static str>,
    comments: Vec<String>,
    reply: bool,
}

impl ZenState {
    fn current_group(&self) -> Option<usize> {
        match self.scopes.last()? {
            ZenScope::Group(group) => Some(*group),
            _ => None,
        }
    }

    fn active_call(&mut self) -> Option<&mut Call> {
        self.scopes.iter_mut().rev().find_map(|scope| match scope {
            ZenScope::Call(call) => Some(call),
            _ => None,
        })
    }
}

impl Sequence {
    fn parse_zen(&mut self, source: &str) -> Result<(), usize> {
        let mut state = ZenState::default();
        let mut tokens = zen_tokens(source).into_iter().peekable();
        let mut end_line = 0;
        while let Some((line, token)) = tokens.next() {
            end_line = line;
            match token {
                ZenToken::Comment(comment) => state.comments.push(label_text(comment)),
                ZenToken::Open => return Err(line),
                ZenToken::Close => {
                    self.close_zen_fragment(&mut state);
                    state.comments.clear();
                    match state.scopes.pop().ok_or(line)? {
                        ZenScope::Group(_) => {}
                        ZenScope::Fragment(kind) => state.closed_fragment = Some(kind),
                        ZenScope::Call(call) => self.finish_call(call),
                    }
                }
                ZenToken::Statement(s) => {
                    let opens = matches!(tokens.peek(), Some((_, ZenToken::Open)));
                    if opens {
                        tokens.next();
                        if state.scopes.len() == MAX_NESTING {
                            return Err(line);
                        }
                    }
                    self.zen_statement(s, opens, &mut state).ok_or(line)?;
                }
            }
        }
        self.close_zen_fragment(&mut state);
        (state.scopes.is_empty() && !state.reply)
            .then_some(())
            .ok_or(end_line)
    }

    fn close_zen_fragment(&mut self, state: &mut ZenState) {
        if state.closed_fragment.take().is_some() {
            self.events.push(Event::Close);
        }
    }

    fn add_comments(&mut self, state: &mut ZenState) {
        if !state.comments.is_empty() {
            self.events.push(Event::Comment(state.comments.join("\n")));
            state.comments.clear();
        }
    }

    fn zen_statement(&mut self, s: &str, opens: bool, state: &mut ZenState) -> Option<()> {
        if opens
            && let Some(previous) = state.closed_fragment
            && let Some((branch, condition)) = zen_branch(previous, s)
        {
            state.closed_fragment = None;
            self.add_comments(state);
            self.events.push(Event::Branch(fragment_caption(
                branch,
                &label_text(condition),
            )));
            state.scopes.push(ZenScope::Fragment(previous));
            return Some(());
        }
        self.close_zen_fragment(state);

        if opens && let Some(title) = after_keyword(s, "group") {
            if !state.scopes.is_empty() {
                return None;
            }
            state.comments.clear();
            let group = self.boxes.len();
            self.boxes.push(label_text(title));
            state.scopes.push(ZenScope::Group(group));
            return Some(());
        }
        if opens && let Some((kind, condition)) = zen_control(s) {
            if state.current_group().is_some() {
                return None;
            }
            self.add_comments(state);
            self.events
                .push(Event::Open(fragment_caption(kind, &label_text(condition))));
            state.scopes.push(ZenScope::Fragment(kind));
            return Some(());
        }

        let mut s = s;
        if let Some(tail) = after_keyword(s, "@return").or_else(|| after_keyword(s, "@reply")) {
            state.reply = true;
            if tail.is_empty() {
                return (!opens).then_some(());
            }
            s = tail;
        }
        if !opens && let Some(title) = title_text(s) {
            self.title = Some(label_text(title));
            state.comments.clear();
            return Some(());
        }
        if !opens && let Some(value) = after_keyword(s, "return") {
            let call = state.active_call()?;
            call.replied = true;
            let reply = Message::new(
                call.to,
                call.from,
                Arrow::REPLY,
                if value.is_empty() {
                    "return".into()
                } else {
                    label_text(value)
                },
            );
            self.add_comments(state);
            self.message(reply);
            state.reply = false;
            return Some(());
        }

        let (sender, body) = zen_top_level_token(s, "->")
            .map_or((None, s), |at| (Some(&s[..at]), s[at + 2..].trim_start()));
        if let Some(sender) = sender
            && let Some(colon) = zen_top_level_token(body, ":")
        {
            if opens || state.current_group().is_some() {
                return None;
            }
            let from = self.lane(participant_id(sender)?);
            let to = self.lane(participant_id(&body[..colon])?);
            let arrow = if std::mem::take(&mut state.reply) {
                for scope in state.scopes.iter_mut().rev() {
                    if let ZenScope::Call(call) = scope
                        && call.to == from
                        && call.from == to
                    {
                        call.replied = true;
                        break;
                    }
                }
                Arrow::REPLY
            } else {
                Arrow::ASYNC
            };
            self.add_comments(state);
            self.message(Message::new(
                from,
                to,
                arrow,
                message_text(&body[colon + 1..]),
            ));
            return Some(());
        }

        // An assignment may precede the explicit sender or follow it.
        let (sender, assignment, body) = if let Some(sender) = sender {
            if let Some(eq) = zen_top_level_token(sender, "=") {
                (
                    Some(sender[eq + 1..].trim()),
                    Some(sender[..eq].trim()),
                    body,
                )
            } else {
                let (assignment, body) = zen_assignment(body);
                (Some(sender), assignment, body)
            }
        } else {
            let (assignment, body) = zen_assignment(body);
            (None, assignment, body)
        };
        if let Some((target, method, create)) = zen_call(body) {
            if state.reply || state.current_group().is_some() {
                return None;
            }
            let from = if let Some(sender) = sender {
                self.lane(participant_id(sender)?)
            } else if let Some(call) = state.active_call() {
                call.to
            } else {
                self.lane(String::new())
            };
            let to = self.lane(target);
            self.add_comments(state);
            let mut message = Message::new(from, to, Arrow::CALL, label_text(method));
            if create {
                message.create = Some(to);
            }
            self.message(message);
            let call = Call {
                from,
                to,
                assignment: assignment.map(label_text),
                replied: false,
            };
            self.activation(to, true, true);
            if opens {
                state.scopes.push(ZenScope::Call(call));
            } else {
                self.finish_call(call);
            }
        } else {
            if sender.is_some() || assignment.is_some() || opens || state.reply {
                return None;
            }
            let (kind, declaration) = if let Some(annotation) = s.strip_prefix('@') {
                let (kind, declaration) = annotation.split_once(char::is_whitespace)?;
                (kind, declaration.trim_start())
            } else {
                ("participant", s)
            };
            self.declare(declaration, kind, state.current_group())?;
            state.comments.clear();
        }
        Some(())
    }

    fn finish_call(&mut self, call: Call) {
        if let Some(assignment) = call.assignment.filter(|_| !call.replied) {
            self.message(Message::new(call.to, call.from, Arrow::REPLY, assignment));
        }
        self.activation(call.to, false, true);
    }
}

fn zen_control(s: &str) -> Option<(&'static str, &str)> {
    ["if", "while", "for", "forEach", "loop", "opt", "par", "try"]
        .into_iter()
        .find_map(|kind| zen_condition(s, kind).map(|condition| (kind, condition)))
}

fn zen_branch<'a>(fragment: &str, s: &'a str) -> Option<(&'static str, &'a str)> {
    match fragment {
        "if" => {
            let tail = after_keyword(s, "else")?;
            if tail.is_empty() {
                Some(("else", tail))
            } else {
                Some(("else if", zen_condition(tail, "if")?))
            }
        }
        "try" => ["catch", "finally"]
            .into_iter()
            .find_map(|kind| zen_condition(s, kind).map(|condition| (kind, condition))),
        _ => None,
    }
}

fn zen_condition<'a>(s: &'a str, key: &str) -> Option<&'a str> {
    let head = s.get(..key.len())?;
    if !head.eq_ignore_ascii_case(key) {
        return None;
    }
    let tail = &s[key.len()..];
    if tail.is_empty() {
        Some(tail)
    } else if let Some(condition) = tail.trim_start().strip_prefix('(') {
        condition.strip_suffix(')').map(str::trim)
    } else if tail.starts_with(char::is_whitespace) {
        Some(tail.trim_start())
    } else {
        None
    }
}

fn zen_top_level_token(s: &str, needle: &str) -> Option<usize> {
    let mut nesting = 0_usize;
    for (at, ch) in outside(s) {
        if nesting == 0 && s[at..].starts_with(needle) {
            return Some(at);
        }
        match ch {
            '(' | '[' => nesting += 1,
            ')' | ']' => nesting = nesting.saturating_sub(1),
            _ => {}
        }
    }
    None
}

fn zen_assignment(s: &str) -> (Option<&str>, &str) {
    zen_top_level_token(s, "=").map_or((None, s), |eq| {
        (Some(s[..eq].trim()), s[eq + 1..].trim_start())
    })
}

fn zen_call(s: &str) -> Option<(String, &str, bool)> {
    if let Some(rest) = after_keyword(s, "new") {
        let end = zen_top_level_token(rest, "(").unwrap_or(rest.len());
        if end != rest.len() && !rest.ends_with(')') {
            return None;
        }
        Some((participant_id(&rest[..end])?, s, true))
    } else {
        let dot = zen_top_level_token(s, ".")?;
        let method = s[dot + 1..].trim_start();
        let end = zen_top_level_token(method, "(").unwrap_or(method.len());
        if !valid_id(method[..end].trim_end()) || end != method.len() && !method.ends_with(')') {
            return None;
        }
        Some((participant_id(&s[..dot])?, method, false))
    }
}

struct LaneLayout {
    x: usize,
    width: usize,
    labels: Vec<String>,
}

impl LaneLayout {
    fn center(&self) -> usize {
        self.x + self.width / 2
    }
}

struct Layout {
    cols: usize,
    inset: usize,
    lanes: Vec<LaneLayout>,
}

impl Layout {
    fn left(&self) -> usize {
        self.inset
    }

    fn right(&self) -> usize {
        self.cols - self.inset - 1
    }

    fn body_width(&self) -> usize {
        self.right() - self.left() + 1
    }

    fn self_turn(&self, lane: Lane) -> usize {
        let center = self.lanes[lane].center();
        let next = self
            .lanes
            .get(lane + 1)
            .map_or(self.right(), |lane| lane.center() - 2);
        if next >= center + 5 {
            next
        } else {
            self.lanes
                .get(lane.wrapping_sub(1))
                .map_or(self.left(), |lane| lane.center() + 2)
        }
    }

    fn message_bounds(&self, message: &Message) -> (usize, usize) {
        let from = self.lanes[message.from].center();
        let to = if message.from == message.to {
            self.self_turn(message.from)
        } else {
            self.lanes[message.to].center()
        };
        (from.min(to) + 1, from.abs_diff(to).saturating_sub(1).max(1))
    }

    fn note_bounds(
        &self,
        placement: Placement,
        from: Lane,
        to: Lane,
        label: &str,
    ) -> (usize, usize) {
        let lane = &self.lanes[from];
        let center = lane.center();
        let desired = (label_width(label) + 4).max(8);
        match placement {
            Placement::Left => {
                let right = center - 1;
                let local = self
                    .lanes
                    .get(from.wrapping_sub(1))
                    .map_or(self.left(), |lane| lane.center() + 1);
                let left = if right >= local + 7 {
                    local
                } else {
                    self.left()
                };
                let width = desired.min(right - left + 1);
                (right + 1 - width, width)
            }
            Placement::Right => {
                let left = center + 1;
                let local = self
                    .lanes
                    .get(from + 1)
                    .map_or(self.right(), |lane| lane.center() - 1);
                let right = if local >= left + 7 {
                    local
                } else {
                    self.right()
                };
                (left, desired.min(right - left + 1))
            }
            Placement::Over if from == to => {
                let width = desired.min(self.body_width());
                let left = center
                    .saturating_sub(width / 2)
                    .clamp(self.left(), self.right() + 1 - width);
                (left, width)
            }
            Placement::Over => {
                let left = &self.lanes[from.min(to)];
                let right = &self.lanes[from.max(to)];
                (left.x, right.x + right.width - left.x)
            }
        }
    }
}

fn label_width(s: &str) -> usize {
    s.split('\n').map(text::width).max().unwrap_or(0)
}

fn wrapped(s: &str, width: usize, fallback: &str) -> Vec<String> {
    let mut rows = Vec::new();
    for row in wrap_str(s, Some(width)) {
        let row = row.trim_end();
        if text::width(row) <= width {
            rows.push(row.to_owned());
            continue;
        }
        let mut glyphs = text::glyphs(&[Span::new(row)], false);
        for glyph in &mut glyphs {
            // A grapheme wider than its entire line cannot be split across cells.
            if glyph.width() > width {
                glyph.text = fallback.into();
                glyph.set_width(1);
            }
        }
        rows.extend(text::wrap(&glyphs, width).into_iter().map(|range| {
            glyphs[range]
                .iter()
                .map(|glyph| glyph.text.as_str())
                .collect()
        }));
    }
    rows
}

impl Sequence {
    fn frame_inset(&self) -> usize {
        let (mut depth, mut max) = (0_usize, 0);
        for event in &self.events {
            match event {
                Event::Open(_) => {
                    depth += 1;
                    max = max.max(depth);
                }
                Event::Close => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
        max.max(1)
    }

    fn layout(&self, limit: usize, glyphs: &DiagramGlyphs) -> Result<Layout, String> {
        let count = self.lanes.len();
        let inset = self.frame_inset();
        // The first and last entries are the padding outside the participant boxes.
        let mut desired = vec![0; count + 1];
        let mut min_left: usize = 0;
        let mut min_right: usize = 0;
        let mut wide_label = 0;
        for event in &self.events {
            match event {
                Event::Message(message) => {
                    let (left, right) =
                        (message.from.min(message.to), message.from.max(message.to));
                    let label = label_width(&message.caption()) + 2;
                    if left != right {
                        for gap in &mut desired[left + 1..=right] {
                            *gap = (*gap).max(label.div_ceil(right - left));
                        }
                    } else if count == 1 {
                        min_right = min_right.max(6);
                        desired[count] = desired[count].max(label);
                    } else {
                        // self_turn prefers the right. For the last lane this is
                        // the outer padding, not the preceding inter-lane gap.
                        let gap = left + 1;
                        desired[gap] = desired[gap].max(label + 2);
                    }
                }
                Event::Note {
                    placement,
                    from,
                    to,
                    label,
                } => {
                    let width = label_width(label) + 5;
                    match placement {
                        Placement::Left if *from == 0 => {
                            min_left = min_left.max(8);
                            desired[0] = desired[0].max(width);
                        }
                        Placement::Right if *from + 1 == count => {
                            min_right = min_right.max(8);
                            desired[count] = desired[count].max(width);
                        }
                        Placement::Left => desired[*from] = desired[*from].max(width),
                        Placement::Right => desired[*from + 1] = desired[*from + 1].max(width),
                        Placement::Over if from == to => wide_label = wide_label.max(width),
                        Placement::Over => {}
                    }
                }
                Event::Open(label) | Event::Branch(label) | Event::Comment(label) => {
                    wide_label = wide_label.max(label_width(label) + 4);
                }
                _ => {}
            }
        }

        let widths: Vec<_> = self
            .lanes
            .iter()
            .map(|lane| label_width(&lane.label).max(4))
            .collect();
        let tight = limit < TRANSCRIPT_WIDTH;
        let tiers: &[(usize, usize, usize)] = if tight {
            &[(usize::MAX, 6, 4)]
        } else {
            &[
                (24, 7, 4),
                (18, 5, 4),
                (13, 4, 4),
                (9, 3, 4),
                (13, 3, 2),
                (9, 2, 2),
                (6, 2, 2),
                (4, 2, 2),
            ]
        };
        let mut required = 0;
        for &(cap, gutter, padding) in tiers {
            let widths: Vec<_> = widths.iter().map(|&w| w.min(cap) + padding).collect();
            let mut gaps = vec![gutter; count + 1];
            gaps[0] = min_left.saturating_sub(widths[0] / 2);
            let last_right_half = (widths[count - 1] - 1) / 2;
            gaps[count] = min_right.saturating_sub(last_right_half);
            let mut cols = 2 * inset + widths.iter().sum::<usize>() + gaps.iter().sum::<usize>();
            let mut extra: Vec<_> = desired
                .iter()
                .enumerate()
                .map(|(i, &want)| {
                    let heads = match i {
                        0 => widths[0] / 2,
                        i if i == count => last_right_half,
                        i => widths[i - 1].div_ceil(2) + widths[i] / 2,
                    };
                    want.saturating_sub(heads + gaps[i])
                })
                .collect();

            let mut needed = extra.iter().sum::<usize>();
            let wide_extra = wide_label.saturating_sub(cols + needed - 2 * inset);
            extra[count] += wide_extra;
            needed += wide_extra;
            required = cols + if tight { needed } else { 0 };
            if required > limit {
                continue;
            }

            let tracks: Vec<_> = gaps
                .into_iter()
                .zip(extra)
                .map(|(min, want)| text::widths::Track {
                    min,
                    preferred: min + want,
                    max: min + want,
                    weight: want,
                })
                .collect();
            let fixed = 2 * inset + widths.iter().sum::<usize>();
            let Some(gaps) = text::widths::allocate(&tracks, limit - fixed) else {
                continue;
            };
            cols = fixed + gaps.iter().sum::<usize>();

            let mut x = inset + gaps[0];
            let lanes = self
                .lanes
                .iter()
                .zip(widths)
                .zip(gaps.into_iter().skip(1))
                .map(|((lane, width), gap)| {
                    let layout = LaneLayout {
                        x,
                        width,
                        labels: if label_width(&lane.label) > width - padding {
                            text::wrap_plain(
                                &lane.label,
                                width - padding,
                                text::WrapMode::Balanced,
                                None,
                            )
                        } else {
                            wrapped(&lane.label, width - padding, &glyphs.punct.fallback_char)
                        },
                    };
                    x += width + gap;
                    layout
                })
                .collect();
            return Ok(Layout { cols, inset, lanes });
        }
        Err(format!("too wide: need {required} cols, pane {limit}"))
    }

    fn box_bands(&self, layout: &Layout, glyphs: &DiagramGlyphs) -> Vec<(usize, usize, Vec<String>)> {
        let mut bands = Vec::new();
        for (group, run) in self
            .lanes
            .chunk_by(|a, b| a.group == b.group)
            .scan(0, |offset, run| {
                let start = *offset;
                *offset += run.len();
                Some((run[0].group, start..*offset))
            })
        {
            if let Some(group) = group {
                let left = layout.lanes[run.start].x;
                let last = &layout.lanes[run.end - 1];
                let width = last.x + last.width - left;
                bands.push((
                    left,
                    width,
                    wrapped(&self.boxes[group], width - 4, &glyphs.punct.fallback_char),
                ));
            }
        }
        bands
    }
}

struct VisualEvent {
    row: usize,
    left: usize,
    width: usize,
    lines: Vec<String>,
}

impl VisualEvent {
    fn new(event: &Event, layout: &Layout, row: usize, glyphs: &DiagramGlyphs) -> Self {
        let fallback = glyphs.punct.fallback_char.as_ref();
        let (left, width, lines) = match event {
            Event::Message(message) => {
                let (left, width) = layout.message_bounds(message);
                let caption = message.caption();
                // Very short routes get a wider caption row anchored to their midpoint.
                let number_width = message.number.as_ref().map_or(0, |n| n.len() + 1);
                let widest_word = caption
                    .split_whitespace()
                    .map(text::width)
                    .max()
                    .unwrap_or(0);
                let wider = if width < 12 && widest_word > width {
                    12
                } else {
                    width
                }
                .max(number_width)
                .min(layout.body_width());
                let left = left
                    .saturating_sub((wider - width) / 2)
                    .clamp(layout.left(), layout.right() + 1 - wider);
                let lines = if caption.is_empty() {
                    Vec::new()
                } else {
                    wrapped(&caption, wider, fallback)
                };
                (left, wider, lines)
            }
            Event::Note {
                placement,
                from,
                to,
                label,
            } => {
                let (left, width) = layout.note_bounds(*placement, *from, *to, label);
                let padding = if label_width(label) > width - 4 && width < 12 {
                    2
                } else {
                    4
                };
                (left, width, wrapped(label, width - padding, fallback))
            }
            Event::Open(label) | Event::Branch(label) => {
                let width = layout.body_width();
                (layout.left(), width, wrapped(label, width - 2, fallback))
            }
            Event::Comment(label) => {
                let width = layout.body_width();
                (layout.left(), width, wrapped(label, width, fallback))
            }
            Event::Close | Event::Activation { .. } => (0, 0, Vec::new()),
        };
        Self {
            row,
            left,
            width,
            lines,
        }
    }

    fn height(&self, event: &Event, layout: &Layout) -> usize {
        match event {
            Event::Message(message) => {
                self.lines.len()
                    + 1
                    + usize::from(message.from == message.to)
                    + message
                        .create
                        .map_or(0, |lane| layout.lanes[lane].labels.len() + 2)
            }
            Event::Note { .. } => self.lines.len() + 2,
            _ => self.lines.len().max(1),
        }
    }
}

struct Lifeline {
    alive: bool,
    depth: usize,
}

impl Sequence {
    fn lifelines(&self) -> Vec<Lifeline> {
        let mut initially_alive = vec![None; self.lanes.len()];
        for event in &self.events {
            match event {
                Event::Message(message) => {
                    for lane in [message.from, message.to] {
                        initially_alive[lane].get_or_insert(message.create != Some(lane));
                    }
                }
                Event::Note { from, to, .. } => {
                    initially_alive[*from].get_or_insert(true);
                    initially_alive[*to].get_or_insert(true);
                }
                Event::Activation { lane, .. } => {
                    initially_alive[*lane].get_or_insert(true);
                }
                _ => {}
            }
        }
        initially_alive
            .into_iter()
            .zip(&self.lanes)
            .map(|(alive, lane)| Lifeline {
                alive: !lane.created_in_sequence && alive.unwrap_or(true),
                depth: 0,
            })
            .collect()
    }

    fn draw(
        &self,
        limit: usize,
        mirror: bool,
        glyphs: &DiagramGlyphs,
    ) -> Result<Vec<Vec<Span>>, String> {
        let bx = &glyphs.box_draw;
        let layout = self.layout(limit, glyphs)?;
        let bands = self.box_bands(&layout, glyphs);
        let header = bands
            .iter()
            .map(|(_, _, labels)| labels.len())
            .max()
            .unwrap_or(0);
        let headers_height = layout
            .lanes
            .iter()
            .map(|lane| lane.labels.len())
            .max()
            .unwrap_or(1);
        let mut next_y = header + headers_height + 2;
        let mut plans = Vec::new();
        for event in &self.events {
            let plan = VisualEvent::new(event, &layout, next_y, glyphs);
            next_y += plan.height(event, &layout);
            if next_y > 600 {
                return Err("sequence diagram too tall".into());
            }
            plans.push(plan);
        }
        let mut canvas = Canvas::new(
            layout.cols,
            next_y + if mirror { headers_height + 2 } else { 0 },
            limit,
        )?;
        for (x, width, labels) in bands {
            for (row, label) in labels.iter().enumerate() {
                draw_rule(
                    &mut canvas,
                    x,
                    x + width - 1,
                    row,
                    label,
                    (&bx.cap_left, &bx.h, &bx.cap_right),
                );
            }
        }
        let mut lifelines = self.lifelines();
        self.draw_headers(&mut canvas, &layout, &lifelines, header, headers_height, glyphs);
        let mut depth = 0_usize;
        for (event, plan) in self.events.iter().zip(plans) {
            let end = plan.row + plan.height(event, &layout) - 1;
            for (lane, state) in lifelines.iter().enumerate() {
                if state.alive {
                    let center = layout.lanes[lane].center();
                    let last = match event {
                        Event::Message(message) if message.destroy == Some(lane) => {
                            plan.row + plan.lines.len() + usize::from(message.from == message.to)
                        }
                        _ => end,
                    };
                    let first = plan.row;
                    canvas.wire(&[(center, first - 1), (center, last)]);
                    for y in first..=last {
                        if state.depth != 0 {
                            canvas.label((center, y), &bx.thick_v, Role::Edge);
                        }
                        if state.depth > 1 {
                            canvas.label(
                                (center + 1, y),
                                if state.depth > 2 {
                                    bx.thick_v.as_ref()
                                } else {
                                    bx.v.as_ref()
                                },
                                Role::Edge,
                            );
                        }
                    }
                }
            }

            if matches!(event, Event::Close) {
                depth = depth.saturating_sub(1);
            }
            for level in 0..depth {
                let right = layout.cols - 1 - level;
                canvas.wire_stroke(&[(level, plan.row - 1), (level, end)], Stroke::Solid);
                canvas.wire_stroke(&[(right, plan.row - 1), (right, end)], Stroke::Solid);
            }
            match event {
                Event::Message(message) => {
                    self.draw_message(&mut canvas, &layout, &plan, message, &mut lifelines, glyphs)
                }
                Event::Note { .. } => {
                    let blank = " ".repeat(plan.width - 2);
                    for y in plan.row + 1..end {
                        canvas.label((plan.left + 1, y), &blank, Role::Text);
                    }
                    canvas.rectangle(
                        (plan.left, plan.row),
                        plan.width,
                        &plan.lines,
                        Shape::Note,
                        glyphs,
                    )
                }
                Event::Activation { lane, start, .. } => {
                    let center = layout.lanes[*lane].center();
                    set_activation(&mut lifelines[*lane], *start);
                    let mark = if *start || lifelines[*lane].depth > 0 {
                        bx.thick_v.as_ref()
                    } else {
                        bx.thick_v_end.as_ref()
                    };
                    canvas.label((center, plan.row), mark, Role::Edge);
                }
                Event::Open(_) | Event::Branch(_) => {
                    let open = matches!(event, Event::Open(_));
                    let edge = if open { depth } else { depth.saturating_sub(1) };
                    let rule: (&str, &str, &str) = if open {
                        (&bx.round_tl, &bx.h, &bx.round_tr)
                    } else {
                        (&bx.tee_left, &bx.dash_h, &bx.tee_right)
                    };
                    for (offset, caption) in plan.lines.iter().enumerate() {
                        let rule = if offset == 0 {
                            rule
                        } else {
                            (bx.v.as_ref(), " ", bx.v.as_ref())
                        };
                        draw_rule(
                            &mut canvas,
                            edge,
                            layout.cols - 1 - edge,
                            plan.row + offset,
                            caption,
                            rule,
                        );
                    }
                    depth += usize::from(open);
                }
                Event::Close => {
                    draw_rule(
                        &mut canvas,
                        depth,
                        layout.cols - 1 - depth,
                        plan.row,
                        "",
                        (&bx.round_bl, &bx.h, &bx.round_br),
                    );
                }
                Event::Comment(_) => {
                    paint_lines(&mut canvas, &plan, Role::Guide);
                }
            }
        }
        if mirror {
            self.draw_headers(&mut canvas, &layout, &lifelines, next_y, headers_height, glyphs);
        }
        let mut rows = canvas.finish_with_dash(glyphs, &bx.msg_dash_h);
        for row in &mut rows {
            while let Some(last) = row.last_mut() {
                last.text.truncate(last.text.trim_end().len());
                if !last.text.is_empty() {
                    break;
                }
                row.pop();
            }
        }
        Ok(rows)
    }

    fn draw_headers(
        &self,
        canvas: &mut Canvas,
        layout: &Layout,
        lifelines: &[Lifeline],
        row: usize,
        height: usize,
        glyphs: &DiagramGlyphs,
    ) {
        for ((lane, participant), state) in layout.lanes.iter().zip(&self.lanes).zip(lifelines) {
            if state.alive {
                let mut labels = lane.labels.clone();
                labels.resize(height, String::new());
                canvas.rectangle(
                    (lane.x, row),
                    lane.width,
                    &labels,
                    participant.shape,
                    glyphs,
                );
            }
        }
    }

    fn draw_message(
        &self,
        canvas: &mut Canvas,
        layout: &Layout,
        plan: &VisualEvent,
        message: &Message,
        lifelines: &mut [Lifeline],
        glyphs: &DiagramGlyphs,
    ) {
        paint_lines(canvas, plan, Role::Text);
        let (from, to) = (
            layout.lanes[message.from].center(),
            layout.lanes[message.to].center(),
        );
        let y = plan.row + plan.lines.len();
        let self_call = from == to;
        let turn = if self_call {
            layout.self_turn(message.from)
        } else {
            to
        };
        if self_call {
            canvas.wire_stroke(
                &[(from, y), (turn, y), (turn, y + 1), (to, y + 1)],
                message.arrow.stroke,
            );
        } else {
            canvas.wire_stroke(&[(from, y), (to, y)], message.arrow.stroke);
        }
        let end_y = y + usize::from(self_call);
        let away_right = from < turn;
        let start_tip = if away_right { from + 1 } else { from - 1 };
        let end_tip = if self_call {
            start_tip
        } else if away_right {
            to - 1
        } else {
            to + 1
        };
        if message.arrow.reverse || matches!(message.arrow.head, Head::Both) {
            canvas.label(
                (start_tip, y),
                message.arrow.tip(!away_right, glyphs),
                Role::Edge,
            );
        }
        let cross_at_destroyed = message.destroy == Some(message.to)
            && !message.arrow.reverse
            && matches!(message.arrow.head, Head::Cross);
        if !message.arrow.reverse && !cross_at_destroyed {
            canvas.label(
                (end_tip, end_y),
                message.arrow.tip(away_right != self_call, glyphs),
                Role::Edge,
            );
        }
        if let Some(start) = message.activation {
            let lane = if start { message.to } else { message.from };
            set_activation(&mut lifelines[lane], start);
            if start {
                canvas.label((to, end_y), &glyphs.box_draw.thick_v, Role::Edge);
            }
        }
        if message.central.0 {
            canvas.label((from, y), &glyphs.arrows.seq_central, Role::Edge);
        }
        if message.central.1 {
            canvas.label((to, end_y), &glyphs.arrows.seq_central, Role::Edge);
        }
        if let Some(lane) = message.create {
            let header = &layout.lanes[lane];
            canvas.label((header.center(), end_y), &glyphs.arrows.seq_create, Role::Node);
            canvas.rectangle(
                (header.x, end_y + 1),
                header.width,
                &header.labels,
                self.lanes[lane].shape,
                glyphs,
            );
            lifelines[lane].alive = true;
        }
        if let Some(lane) = message.destroy {
            canvas.label(
                (layout.lanes[lane].center(), end_y),
                &glyphs.arrows.seq_destroy,
                Role::Node,
            );
            lifelines[lane] = Lifeline {
                alive: false,
                depth: 0,
            };
        }
    }
}

fn set_activation(lifeline: &mut Lifeline, start: bool) {
    if start {
        lifeline.depth += 1;
    } else {
        lifeline.depth = lifeline.depth.saturating_sub(1);
    }
}

fn paint_lines(canvas: &mut Canvas, plan: &VisualEvent, role: Role) {
    for (dy, line) in plan.lines.iter().enumerate() {
        let x = plan.left + plan.width.saturating_sub(text::width(line)) / 2;
        canvas.label((x, plan.row + dy), line, role);
    }
}

fn draw_rule(
    canvas: &mut Canvas,
    left: usize,
    right: usize,
    y: usize,
    caption: &str,
    (start, bar, end): (&str, &str, &str),
) {
    canvas.label((left, y), start, Role::Guide);
    let size = right - left - 1;
    let caption = if caption.is_empty() {
        String::new()
    } else {
        format!(" {caption} ")
    };
    let caption_width = text::width(&caption);
    canvas.label((left + 1, y), &caption, Role::Node);
    let rest = size.saturating_sub(caption_width);
    canvas.label((right - rest, y), &bar.repeat(rest), Role::Guide);
    canvas.label((right, y), end, Role::Guide);
}

impl Sequence {
    fn transcript(&self, limit: usize, glyphs: &DiagramGlyphs) -> Vec<Vec<Span>> {
        let mut rows = Vec::new();
        transcript_row(&mut rows, "Sequence transcript", Role::Node, 0, limit, glyphs);
        let refs: Vec<_> = self
            .lanes
            .iter()
            .enumerate()
            .map(|(i, lane)| {
                if !lane.id.is_empty()
                    && !lane.id.starts_with('[')
                    && text::width(&lane.id) <= 10
                    && !lane.id.contains(char::is_whitespace)
                {
                    lane.id.clone()
                } else {
                    format!("[{}]", i + 1)
                }
            })
            .collect();

        let mut previous_group = None;
        for (i, lane) in self.lanes.iter().enumerate() {
            if let Some(group) = lane.group
                && lane.group != previous_group
            {
                let name = &self.boxes[group];
                let title = if name.is_empty() {
                    "Box".into()
                } else {
                    format!("Box {name}")
                };
                transcript_row(&mut rows, &title, Role::Node, 0, limit, glyphs);
            }
            let name = if lane.id.is_empty() || lane.id == lane.label || lane.id == refs[i] {
                lane.label.clone()
            } else {
                format!("{} as {}", lane.id, lane.label)
            };
            let key = if name == refs[i] {
                name
            } else {
                format!("{}  {name}", refs[i])
            };
            transcript_row(&mut rows, &key, Role::Text, 2, limit, glyphs);
            previous_group = lane.group;
        }
        rows.push(Vec::new());

        let mut depth = 0;
        for event in &self.events {
            let indent = |depth: usize| (2 * depth).min(limit / 3);
            match event {
                Event::Message(message) => {
                    let at = indent(depth);
                    let from = &refs[message.from];
                    let to = &refs[message.to];
                    if let Some(lane) = message.create {
                        let label = format!("create {}", refs[lane]);
                        transcript_row(&mut rows, &label, Role::Guide, at, limit, glyphs);
                    }
                    let prefix = message
                        .number
                        .as_ref()
                        .map_or_else(String::new, |n| format!("{n}. "));
                    let start = if message.central.0 {
                        glyphs.arrows.seq_central.as_ref()
                    } else {
                        ""
                    };
                    let end = if message.central.1 {
                        glyphs.arrows.seq_central.as_ref()
                    } else {
                        ""
                    };
                    let connector = message.arrow.transcript(glyphs);
                    let mut label = format!("{prefix}{from}{start} {connector} {end}{to}");
                    if !message.label.is_empty() {
                        label.push_str(": ");
                        label.push_str(&message.label);
                    }
                    transcript_row(&mut rows, &label, Role::Text, at, limit, glyphs);
                    if let Some(start) = message.activation {
                        let label = if start {
                            format!("activate {to}")
                        } else {
                            format!("deactivate {from}")
                        };
                        transcript_row(&mut rows, &label, Role::Guide, at, limit, glyphs);
                    }
                    if let Some(lane) = message.destroy {
                        let label = format!("destroy {} {}", refs[lane], glyphs.arrows.seq_destroy);
                        transcript_row(&mut rows, &label, Role::Guide, at, limit, glyphs);
                    }
                }
                Event::Note {
                    placement,
                    from,
                    to,
                    label,
                } => {
                    let placement = match placement {
                        Placement::Left => "left of",
                        Placement::Right => "right of",
                        Placement::Over => "over",
                    };
                    let endpoints = if from == to {
                        refs[*from].clone()
                    } else {
                        format!("{}, {}", refs[*from], refs[*to])
                    };
                    let caption = format!("Note {placement} {endpoints}: {label}");
                    transcript_row(&mut rows, &caption, Role::Guide, indent(depth), limit, glyphs);
                }
                Event::Activation { lane, start, call } => {
                    if *call && !start {
                        depth = depth.saturating_sub(1);
                    }
                    let verb = if *start { "activate" } else { "deactivate" };
                    let caption = format!("{verb} {}", refs[*lane]);
                    transcript_row(&mut rows, &caption, Role::Guide, indent(depth), limit, glyphs);
                    if *call && *start {
                        depth += 1;
                    }
                }
                Event::Open(label) => {
                    transcript_row(&mut rows, label, Role::Node, indent(depth), limit, glyphs);
                    depth += 1;
                }
                Event::Branch(label) => {
                    transcript_row(
                        &mut rows,
                        label,
                        Role::Node,
                        indent(depth.saturating_sub(1)),
                        limit,
                        glyphs,
                    );
                }
                Event::Close => {
                    depth = depth.saturating_sub(1);
                    transcript_row(&mut rows, "end", Role::Node, indent(depth), limit, glyphs);
                }
                Event::Comment(label) => {
                    let caption = label
                        .split('\n')
                        .map(|line| format!("// {line}"))
                        .collect::<Vec<_>>()
                        .join("\n");
                    transcript_row(&mut rows, &caption, Role::Guide, indent(depth), limit, glyphs);
                }
            }
        }
        rows
    }
}

fn transcript_row(
    rows: &mut Vec<Vec<Span>>,
    s: &str,
    role: Role,
    indent: usize,
    limit: usize,
    glyphs: &DiagramGlyphs,
) {
    let width = limit.saturating_sub(indent);
    for line in wrapped(s, width, &glyphs.punct.fallback_char) {
        if line.is_empty() {
            rows.push(Vec::new());
        } else {
            rows.push(vec![Span::styled(
                format!("{}{line}", " ".repeat(indent)),
                role,
            )]);
        }
    }
}
