use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    ops::Range,
};

use comrak::{
    Arena, Options,
    nodes::{AstNode, LineColumn, NodeValue},
    parse_document,
};

use super::{html, line_starts, source_range};

pub(super) enum Container {
    Open {
        title: String,
        closed: bool,
        callout: Option<String>,
        summary_end: usize,
    },
    Close {
        opening: usize,
    },
}

pub(super) struct Input<'a> {
    pub text: String,
    pub containers: HashMap<usize, Container>,
    pub frontmatter: Option<Properties>,
    original: Vec<usize>,
    source: &'a str,
    starts: &'a [usize],
    parsed_starts: Vec<usize>,
    pub tex_inline: HashSet<(usize, usize)>,
}

struct LineParts<'a> {
    quote: &'a str,
    depth: usize,
    indent: usize,
    lead: &'a str,
    content: &'a str,
    continuation: usize,
    list: bool,
}

impl LineParts<'_> {
    fn blank(&self) -> &str {
        self.quote.trim_end()
    }

    fn continuation_prefix(&self) -> String {
        format!("{}{}", self.quote, " ".repeat(self.continuation))
    }
}

fn line_parts<'a>(line: &'a str, indents: &mut HashMap<usize, usize>) -> LineParts<'a> {
    let (quote, tail, depth) = quote_prefix(line);
    indents.retain(|&d, _| d <= depth);
    let trimmed = tail.trim_start_matches(' ');
    let indent = tail.len() - trimmed.len();
    let list_indent = indents.get(&depth).copied().unwrap_or(0);
    if let Some((marker_indent, len, continuation, content)) = list_marker_prefix(tail)
        && marker_indent <= list_indent + 3
    {
        indents.insert(depth, continuation);
        return LineParts {
            quote,
            depth,
            indent: marker_indent,
            lead: &line[..quote.len() + len],
            content,
            continuation,
            list: true,
        };
    }
    if !trimmed.is_empty() && indent < list_indent {
        indents.insert(depth, indent);
    }
    LineParts {
        quote,
        depth,
        indent,
        lead: &line[..quote.len() + indent],
        content: trimmed,
        continuation: indent,
        list: false,
    }
}

pub(super) fn raw_math_delimiter(line: &str) -> bool {
    let raw = quote_prefix(line).1;
    let content = list_marker_prefix(raw).map_or(raw, |(_, _, _, content)| content);
    matches!(content.trim(), "$$" | "\\[")
}

fn list_marker_prefix(inner: &str) -> Option<(usize, usize, usize, &str)> {
    let bytes = inner.as_bytes();
    let mut pos = 0;
    while pos < bytes.len() && bytes[pos] == b' ' {
        pos += 1;
    }
    let indent = pos;
    if pos < bytes.len() && matches!(bytes[pos], b'-' | b'*' | b'+') {
        pos += 1;
    } else {
        let digits_start = pos;
        while pos < bytes.len() && bytes[pos].is_ascii_digit() && pos - digits_start < 9 {
            pos += 1;
        }
        if pos == digits_start || pos >= bytes.len() || !matches!(bytes[pos], b'.' | b')') {
            return None;
        }
        pos += 1;
    }
    let ws_start = pos;
    let mut col = pos;
    while pos < bytes.len() && matches!(bytes[pos], b' ' | b'\t') {
        if bytes[pos] == b'\t' {
            col += 4 - (col % 4);
        } else {
            col += 1;
        }
        pos += 1;
    }
    if pos == ws_start && pos < bytes.len() {
        return None;
    }
    let cont_indent = if pos == ws_start { col + 1 } else { col };
    Some((indent, pos, cont_indent, &inner[pos..]))
}

fn quote_prefix(line: &str) -> (&str, &str, usize) {
    let mut tail = line;
    let mut depth = 0;
    loop {
        let trimmed = tail.trim_start_matches(' ');
        if tail.len() - trimmed.len() > 3 {
            break;
        }
        let Some(rest) = trimmed.strip_prefix('>') else {
            break;
        };
        tail = rest.strip_prefix([' ', '\t']).unwrap_or(rest);
        depth += 1;
    }
    (&line[..line.len() - tail.len()], tail, depth)
}

const MAX_QUOTE_DEPTH: usize = 64;

fn excess_quote(line: &str) -> Option<usize> {
    let mut tail = line;
    let mut quotes = 0;
    loop {
        let trimmed = tail.trim_start_matches([' ', '\t']);
        if let Some(rest) = trimmed.strip_prefix('>') {
            // An uninterrupted run by itself can be Comrak's multiline quote fence.
            if rest.starts_with(">>") && rest.trim_end().bytes().all(|c| c == b'>') {
                return None;
            }
            if quotes == MAX_QUOTE_DEPTH {
                return Some(line.len() - trimmed.len());
            }
            quotes += 1;
            tail = rest;
        } else if let Some((_, _, _, rest)) = list_marker_prefix(tail) {
            tail = rest;
        } else {
            return None;
        }
    }
}

// Cap before every Comrak parse, including the probes for protected code and TeX.
// For a line already inside literal code or HTML, restore the unescaped source.
fn cap_quotes<'a>(source: &'a str, options: &Options<'_>) -> Cow<'a, str> {
    let mut replacements = source
        .split_inclusive('\n')
        .enumerate()
        .filter_map(|(line, value)| Some((line + 1, excess_quote(value)?)))
        .peekable();
    if replacements.peek().is_none() {
        return Cow::Borrowed(source);
    }
    let candidates: HashMap<_, _> = replacements.collect();
    let rewrite = |literal: &HashSet<usize>| {
        let mut output = String::with_capacity(source.len() + candidates.len());
        for (index, line) in source.split_inclusive('\n').enumerate() {
            let number = index + 1;
            if let Some(&at) = candidates
                .get(&number)
                .filter(|_| !literal.contains(&number))
            {
                output.push_str(&line[..at]);
                output.push('\\');
                output.push_str(&line[at..]);
            } else {
                output.push_str(line);
            }
        }
        output
    };
    let capped = rewrite(&HashSet::new());
    let mut literal = HashSet::new();
    {
        let arena = Arena::new();
        let root = parse_document(&arena, &capped, options);
        for node in root.descendants() {
            let data = node.data.borrow();
            let pos = data.sourcepos;
            let first = match &data.value {
                NodeValue::CodeBlock(code) => pos.start.line + usize::from(code.fenced),
                NodeValue::HtmlBlock(_) | NodeValue::Code(_) => pos.start.line + 1,
                _ => continue,
            };
            literal.extend((first..=pos.end.line).filter(|line| candidates.contains_key(line)));
        }
    }
    if literal.is_empty() {
        Cow::Owned(capped)
    } else {
        Cow::Owned(rewrite(&literal))
    }
}

struct Fence {
    marker: char,
    len: usize,
    depth: usize,
    indent: usize,
}

fn fence_run(content: &str) -> Option<(char, usize, &str)> {
    let marker = content
        .chars()
        .next()
        .filter(|&ch| ch == '`' || ch == '~')?;
    let len = content.bytes().take_while(|&ch| ch == marker as u8).count();
    (len >= 3).then(|| (marker, len, &content[len..]))
}

fn closing_tag(input: &str, name: &str) -> Option<(usize, usize)> {
    html::tokens(input).find_map(|(at, token)| match token {
        html::Token::Tag(tag) if tag.closing && tag.is(name) => Some((at, at + tag.len)),
        _ => None,
    })
}

fn opening_tag<'a>(input: &'a str, name: &str) -> Option<html::Tag<'a>> {
    html::tag(input.trim_start()).filter(|tag| !tag.closing && !tag.self_closing && tag.is(name))
}

fn summary<'a>(
    lines: &[&'a str],
    start: usize,
    depth: usize,
    rest: &'a str,
) -> (usize, String, String) {
    let mut at = start;
    let mut markup = rest.trim_start().to_owned();
    if markup.is_empty() {
        for (index, line) in lines.iter().enumerate().skip(start + 1).take(256) {
            let (_, inner, scope) = quote_prefix(line);
            if scope != depth {
                break;
            }
            if !inner.trim().is_empty() {
                markup = inner.trim_start().into();
                at = index;
                break;
            }
        }
    }
    if let Some(tag) = opening_tag(&markup, "summary") {
        let title_start = tag.len;
        // Collect complete lines and scan once, including comments and quoted attributes.
        let mut ends = vec![(markup.len(), at)];
        if closing_tag(&markup[title_start..], "summary").is_none() {
            for (index, line) in lines.iter().enumerate().skip(at + 1).take(256) {
                let (_, inner, scope) = quote_prefix(line);
                if scope != depth {
                    break;
                }
                markup.push('\n');
                markup.push_str(inner.trim_start());
                ends.push((markup.len(), index));
            }
        }
        if let Some((close, end)) = closing_tag(&markup[title_start..], "summary") {
            let (line_end, at) = ends
                .into_iter()
                .find(|(limit, _)| *limit >= title_start + end)
                .unwrap();
            return (
                at,
                markup[title_start..title_start + close].trim().to_owned(),
                markup[title_start + end..line_end].trim_start().to_owned(),
            );
        }
    }
    (start, "Details".into(), rest.trim_start().into())
}

fn div(content: &str) -> Option<(usize, String, String)> {
    let len = content.bytes().take_while(|&b| b == b':').count();
    if len < 3 {
        return None;
    }
    let rest = content[len..].trim();
    let (name, title) =
        if let Some(attrs) = rest.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
            let mut name = "";
            let mut title = "";
            let mut attrs = attrs.trim();
            while !attrs.is_empty() {
                if let Some(class) = attrs.strip_prefix('.') {
                    let end = class.find(char::is_whitespace).unwrap_or(class.len());
                    if name.is_empty() {
                        name = &class[..end];
                    }
                    attrs = &class[end..];
                } else if let Some((key, value, tail)) = html::attribute(attrs) {
                    if key == "title" {
                        title = value;
                    }
                    attrs = tail;
                } else {
                    let end = attrs.find(char::is_whitespace).unwrap_or(attrs.len());
                    attrs = &attrs[end..];
                }
                attrs = attrs.trim_start();
            }
            (name, title)
        } else {
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            let title = rest[end..].trim();
            (
                &rest[..end],
                title
                    .strip_prefix('[')
                    .and_then(|s| s.strip_suffix(']'))
                    .unwrap_or(title),
            )
        };
    let name = name.to_ascii_lowercase();
    matches!(
        name.as_str(),
        "note" | "warning" | "tip" | "danger" | "info" | "caution" | "details"
    )
    .then(|| (len, name, title.to_owned()))
}

fn protected_lines(source: &str, starts: &[usize], options: &Options<'_>) -> Vec<bool> {
    let arena = Arena::new();
    let root = parse_document(&arena, source, options);
    let mut code = vec![false; starts.len() + 1];
    for node in root.descendants() {
        let data = node.data.borrow();
        let pos = data.sourcepos;
        let first = match data.value {
            NodeValue::CodeBlock(_) => pos.start.line,
            NodeValue::Code(_) => pos.start.line + 1,
            _ => continue,
        };
        for line in first..=pos.end.line {
            if let Some(item) = code.get_mut(line) {
                *item = true;
            }
        }
    }
    code
}

/// Inspect a line outside literal code. Keep complete inline comments for
/// Comrak and remove multiline comments before a blank can split their body
/// into ordinary Markdown blocks.
fn comment_line(content: &str, active: &mut bool) -> (bool, Option<String>) {
    let mut rest = content;
    let mut saw_comment = *active;
    if *active {
        let Some((_, tail)) = rest.split_once("-->") else {
            return (true, Some(String::new()));
        };
        *active = false;
        rest = tail;
    }
    let visible_start = rest;
    while let Some(at) = rest.find(['<', '`', '\\']) {
        rest = &rest[at..];
        if let Some(tail) = rest.strip_prefix("<!--") {
            saw_comment = true;
            if let Some((_, after)) = tail.split_once("-->") {
                rest = after;
            } else {
                *active = true;
                let end = visible_start.len() - rest.len();
                let mut before = visible_start[..end].trim_end().to_owned();
                if !before.is_empty() {
                    before.push_str(" <!-- -->");
                }
                return (true, Some(before));
            }
        } else if let Some(tag) = html::tag(rest) {
            rest = &rest[tag.len..];
        } else if rest.starts_with('`') {
            let len = rest.bytes().take_while(|&b| b == b'`').count();
            let mut tail = &rest[len..];
            let mut close = None;
            while let Some(start) = tail.find('`') {
                let run = tail[start..].bytes().take_while(|&b| b == b'`').count();
                tail = &tail[start + run..];
                if run == len {
                    close = Some(tail);
                    break;
                }
            }
            rest = close.unwrap_or(&rest[len..]);
        } else if let Some(tail) = rest
            .strip_prefix("\\<")
            .or_else(|| rest.strip_prefix("\\\\"))
        {
            rest = tail;
        } else {
            rest = &rest[1..];
        }
    }
    let replacement =
        (visible_start.len() < content.len()).then(|| visible_start.trim_start().to_owned());
    (saw_comment, replacement)
}

impl<'a> Input<'a> {
    pub fn new(source: &'a str, starts: &'a [usize], options: &Options<'_>) -> Self {
        let capped = cap_quotes(source, options);
        let lines: Vec<_> = capped
            .split('\n')
            .map(|line| line.trim_end_matches('\r'))
            .collect();
        let mut input = Self {
            text: String::with_capacity(capped.len().saturating_add(1)),
            original: vec![0],
            containers: HashMap::new(),
            frontmatter: properties(&lines),
            source,
            starts,
            tex_inline: HashSet::new(),
            parsed_starts: Vec::new(),
        };
        let start = input.frontmatter.as_ref().map_or(0, |(_, end, _)| *end);
        let needs_prepass = source.contains(":::")
            || source.contains("<!--")
            || (source.contains('<') && source.to_ascii_lowercase().contains("<details"));
        if !needs_prepass {
            for (i, line) in lines.into_iter().enumerate().skip(start) {
                input.line(line, i + 1);
            }
            input.finish(options);
            return input;
        }
        let parsed_starts = line_starts(&capped);
        let parsed_code = protected_lines(
            &capped[parsed_starts.get(start).copied().unwrap_or(capped.len())..],
            &parsed_starts[start.min(parsed_starts.len())..],
            options,
        );
        let mut fence: Option<Fence> = None;
        let mut comment = false;
        let mut indents = HashMap::new();
        let mut divs: Vec<(usize, usize, usize, usize, String, String)> = Vec::new();
        let mut div_markers = HashMap::new();
        let mut parts = Vec::new();
        for (i, &line) in lines.iter().enumerate().skip(start) {
            let (_, inner, depth) = quote_prefix(line);
            let allowed = indents.get(&depth).copied().unwrap_or(0) + 3;
            let part = line_parts(line, &mut indents);
            let indent = part.indent;
            if fence.as_ref().is_some_and(|f| {
                depth < f.depth
                    || (depth == f.depth
                        && !inner.trim().is_empty()
                        && (indent < f.indent || (part.list && indent < f.indent + 4)))
            }) {
                fence = None;
            }
            let run = fence_run(part.content);
            let in_comment = comment;
            let mut replacement = None;
            let protected = if let Some(active) = &fence {
                if depth == active.depth
                    && indent <= active.indent + 3
                    && let Some((marker, len, tail)) = run
                    && marker == active.marker
                    && len >= active.len
                    && tail.trim().is_empty()
                {
                    fence = None;
                }
                true
            } else if !comment && parsed_code.get(i + 1 - start).copied().unwrap_or(false) {
                true
            } else if {
                let (detected, rewritten) = comment_line(part.content, &mut comment);
                replacement = rewritten;
                detected
            } {
                true
            } else if indent <= allowed
                && let Some((marker, len, tail)) = run
                && (marker != '`' || !tail.contains('`'))
            {
                fence = Some(Fence {
                    marker,
                    len,
                    depth,
                    indent: if part.list {
                        part.continuation
                    } else {
                        indent.min(allowed.saturating_sub(3))
                    },
                });
                true
            } else {
                indent > allowed || inner.starts_with('\t')
            };
            if !protected {
                while divs.last().is_some_and(|&(_, d, n, _, _, _)| {
                    depth < d || depth == d && indent < n && !part.content.is_empty()
                }) {
                    divs.pop();
                }
                let colons = part.content.trim_end();
                if colons.len() >= 3 && colons.bytes().all(|b| b == b':') {
                    if divs.last().is_some_and(|&(_, d, n, len, _, _)| {
                        d == depth && n == indent && colons.len() >= len
                    }) {
                        let (open, _, _, _, name, title) = divs.pop().unwrap();
                        let is_details = name == "details";
                        let title = if title.is_empty() {
                            if is_details {
                                "Details"
                            } else {
                                super::Callout::lookup(&name).name
                            }
                            .into()
                        } else {
                            title
                        };
                        div_markers.insert(
                            open,
                            Container::Open {
                                title,
                                closed: is_details,
                                callout: (!is_details).then_some(name),
                                summary_end: open + 1,
                            },
                        );
                        div_markers.insert(i, Container::Close { opening: open + 1 });
                    }
                } else if let Some((len, name, title)) = div(part.content) {
                    divs.push((i, depth, part.continuation, len, name, title));
                }
            }
            let replacement = replacement.map(|visible| {
                let prefix = if in_comment && (part.list || visible.is_empty()) {
                    part.blank()
                } else {
                    part.lead
                };
                format!("{prefix}{visible}")
            });
            parts.push((protected, part, replacement));
        }

        let mut details = Vec::new();
        let mut i = start;
        while i < lines.len() {
            let (protected, part, replacement) = &parts[i - start];
            let content = part.content;
            if let Some(marker) = div_markers.remove(&i) {
                input.marker(part, i + 1, marker);
            } else if !protected && let Some(tag) = opening_tag(content, "details") {
                let (after, title, body) = summary(&lines, i, part.depth, &content[tag.len..]);
                input.marker(
                    part,
                    i + 1,
                    Container::Open {
                        title,
                        closed: tag.attr("open").is_none(),
                        callout: None,
                        summary_end: after + 1,
                    },
                );
                let prefix = part.continuation_prefix();
                let inline_close =
                    closing_tag(&body, "details").filter(|&(_, end)| body[end..].trim().is_empty());
                let body = inline_close.map_or(body.as_str(), |(at, _)| body[..at].trim_end());
                if !body.is_empty() {
                    input.line(&format!("{prefix}{body}"), after + 1);
                }
                if inline_close.is_some() {
                    input.marker_with(
                        part.blank(),
                        &prefix,
                        true,
                        after + 1,
                        Container::Close { opening: i + 1 },
                    );
                } else {
                    details.push((part.depth, part.continuation, i + 1));
                }
                i = after;
            } else if !protected
                && let Some(tag) = html::tag(content)
                && tag.closing
                && tag.is("details")
                && content[tag.len..].trim().is_empty()
                && let Some(pos) = details.iter().rposition(|&(depth, indent, _)| {
                    depth == part.depth && part.indent <= indent + 3
                })
            {
                let (_, _, opening) = details.remove(pos);
                input.marker(part, i + 1, Container::Close { opening });
            } else {
                input.line(replacement.as_deref().unwrap_or(lines[i]), i + 1);
            }
            i += 1;
        }
        input.finish(options);
        input
    }

    fn finish(&mut self, options: &Options<'_>) {
        self.parsed_starts = line_starts(&self.text);
        self.tex(options);
    }

    pub fn inline_code(&self, open: LineColumn, markup: &str, close: LineColumn) -> Option<&str> {
        let from = offset(&self.parsed_starts, open.line, open.column)?;
        let to = offset(&self.parsed_starts, close.line, close.column)?;
        if open.line != close.line || !self.text.get(from..)?.starts_with(markup) {
            return None;
        }
        self.text.get(from + markup.len()..to)
    }

    fn line(&mut self, line: &str, source: usize) {
        self.text.push_str(line);
        self.text.push('\n');
        self.original.push(source);
    }

    fn marker(&mut self, part: &LineParts<'_>, source: usize, marker: Container) {
        self.marker_with(part.blank(), part.lead, !part.list, source, marker);
    }

    fn marker_with(
        &mut self,
        blank: &str,
        prefix: &str,
        leading_blank: bool,
        source: usize,
        marker: Container,
    ) {
        if leading_blank {
            self.line(blank, source);
        }
        let index = self.original.len();
        self.containers.insert(index, marker);
        self.line(&format!("{prefix}<!--zmd:details-->"), source);
        self.line(blank, source);
    }

    pub fn source(&self, line: usize) -> usize {
        self.original
            .get(line)
            .copied()
            .or_else(|| self.original.last().copied())
            .unwrap_or(1)
            .max(1)
    }

    pub fn source_range(&self, start: usize, end: usize) -> &str {
        source_range(self.source, self.starts, start, end)
    }
}

fn offset(starts: &[usize], line: usize, col: usize) -> Option<usize> {
    starts
        .get(line.checked_sub(1)?)
        .map(|start| start + col.saturating_sub(1))
}

impl Input<'_> {
    /// Keep delimiter width and every newline unchanged so Comrak positions
    /// continue to refer to the same source locations.
    fn tex(&mut self, options: &Options<'_>) {
        if !self.text.contains("\\(") && !self.text.contains("\\[") {
            return;
        }
        let starts = &self.parsed_starts;
        let mut protected: Vec<Range<usize>> = Vec::new();
        let mut inline_regions = Vec::new();
        {
            let arena = Arena::new();
            let root = parse_document(&arena, &self.text, options);
            for node in root.descendants() {
                let data = node.data.borrow();
                let pos = data.sourcepos;
                let from = offset(starts, pos.start.line, pos.start.column);
                let to = offset(starts, pos.end.line, pos.end.column).map(|end| end + 1);
                let range = match &data.value {
                    NodeValue::Paragraph | NodeValue::Heading(_) | NodeValue::TableCell => {
                        if let Some((from, to)) = from.zip(to) {
                            inline_regions.push(from..to);
                        }
                        None
                    }
                    NodeValue::CodeBlock(_) | NodeValue::HtmlBlock(_) => {
                        starts.get(pos.start.line.saturating_sub(1)).map(|&from| {
                            from..starts.get(pos.end.line).copied().unwrap_or(self.text.len())
                        })
                    }
                    NodeValue::Code(code) => from.zip(to).map(|(from, to)| {
                        from.saturating_sub(code.num_backticks)
                            ..to.saturating_add(code.num_backticks)
                    }),
                    NodeValue::HtmlInline(markup) => {
                        let closing = html::tag(markup)
                            .filter(|tag| !tag.closing && !tag.self_closing && tag.is("code"))
                            .and_then(|_| inline_code_end(node))
                            .and_then(|close| {
                                let position = close.data.borrow().sourcepos.end;
                                offset(starts, position.line, position.column).map(|end| end + 1)
                            });
                        from.zip(closing.or(to)).map(|(from, to)| from..to)
                    }
                    NodeValue::Math(_) | NodeValue::WikiLink(_) => {
                        from.zip(to).map(|(from, to)| from..to)
                    }
                    NodeValue::Link(_) | NodeValue::Image(_) => {
                        let label_end = node.last_child().and_then(|child| {
                            let position = child.data.borrow().sourcepos.end;
                            offset(starts, position.line, position.column).map(|end| end + 1)
                        });
                        label_end.or(from).zip(to).map(|(from, to)| from..to)
                    }
                    _ => None,
                };
                if let Some(range) = range {
                    protected.push(range);
                }
            }
        }
        protected.sort_unstable_by_key(|range| range.start);
        let mut blocked = protected.into_iter().peekable();
        let mut protection_end = 0;
        let mut opener = None;
        let mut replacements = Vec::new();
        let mut prev_slash = None;
        let mut slash_count = 0;
        inline_regions.sort_unstable_by_key(|range| range.start);
        let mut region = 0;
        for (at, _) in self.text.match_indices('\\') {
            let line = starts.partition_point(|&from| from <= at);
            while inline_regions
                .get(region)
                .is_some_and(|range| range.end <= at)
            {
                region += 1;
                opener = None;
            }
            if !inline_regions
                .get(region)
                .is_some_and(|range| range.contains(&at))
            {
                continue;
            }
            while blocked.peek().is_some_and(|range| range.start <= at) {
                protection_end = protection_end.max(blocked.next().unwrap().end);
            }
            slash_count = if prev_slash == at.checked_sub(1) {
                slash_count + 1
            } else {
                1
            };
            prev_slash = Some(at);
            if at < protection_end || slash_count % 2 == 0 {
                continue;
            }
            let delimiter = self.text.as_bytes().get(at + 1).copied();
            match delimiter {
                Some(b'(' | b'[') => {
                    let inline = delimiter == Some(b'(');
                    if opener.is_none_or(|(_, _, prior_inline)| prior_inline == inline) {
                        opener = Some((at, line, inline));
                    }
                }
                Some(b')' | b']') => {
                    if let Some((from, start_line, inline)) = opener
                        && inline == (delimiter == Some(b')'))
                    {
                        opener = None;
                        let formula = &self.text[from + 2..at];
                        if !formula.trim().is_empty() {
                            replacements.push((from, at, inline));
                            if inline {
                                self.tex_inline
                                    .insert((start_line, from - starts[start_line - 1] + 3));
                            }
                        }
                    }
                }
                _ => (),
            }
        }
        for (from, to, inline) in replacements.into_iter().rev() {
            self.text
                .replace_range(to..to + 2, if inline { "`$" } else { "$$" });
            self.text
                .replace_range(from..from + 2, if inline { "$`" } else { "$$" });
        }
    }
}

/// Keep Markdown delimiters literal within an HTML code element.
pub(super) fn inline_code_end<'n>(open: &'n AstNode<'n>) -> Option<&'n AstNode<'n>> {
    for sibling in std::iter::successors(open.next_sibling(), |next| next.next_sibling()).take(256)
    {
        let data = sibling.data.borrow();
        if let NodeValue::HtmlInline(markup) = &data.value
            && let Some(tag) = html::tag(markup)
            && tag.is("code")
        {
            return tag.closing.then_some(sibling);
        }
    }
    None
}

type Properties = (&'static str, usize, Vec<(String, String, usize)>);

fn array_item(value: String) -> String {
    if value.contains([',', '\n', '\r', '"']) || value.trim() != value || value.is_empty() {
        serde_json::to_string(&value).unwrap_or(value)
    } else {
        value
    }
}

fn yaml_property(value: &serde_yaml::Value) -> String {
    use serde_yaml::Value;
    match value {
        Value::String(text) => text.to_owned(),
        Value::Sequence(items)
            if items.iter().all(|item| {
                matches!(item, Value::String(_) | Value::Bool(_) | Value::Number(_))
            }) =>
        {
            items
                .iter()
                .map(yaml_property)
                .map(array_item)
                .collect::<Vec<_>>()
                .join(", ")
        }
        _ => serde_yaml::to_string(value)
            .unwrap_or_default()
            .trim()
            .to_owned(),
    }
}

fn toml_property(value: &toml::Value) -> String {
    match value {
        toml::Value::String(text) => text.to_owned(),
        toml::Value::Array(items)
            if items
                .iter()
                .all(|item| !item.is_array() && !item.is_table()) =>
        {
            items
                .iter()
                .map(toml_property)
                .map(array_item)
                .collect::<Vec<_>>()
                .join(", ")
        }
        _ => value.to_string(),
    }
}

fn toml_strings(line: &str, multiline: &mut Option<u8>) {
    let bytes = line.as_bytes();
    let mut at = 0;
    let mut single = None;
    while let Some(&ch) = bytes.get(at) {
        let quote = (*multiline).or(single);
        if ch == b'\\' && quote == Some(b'"') {
            at += 2;
        } else if ch == b'#' && quote.is_none() {
            break;
        } else if matches!(ch, b'\'' | b'"') && quote.is_none_or(|q| q == ch) {
            let run = bytes[at..].iter().take_while(|&&b| b == ch).count();
            if multiline.is_some() {
                if run >= 3 {
                    *multiline = None;
                }
                at += run;
            } else if single.is_some() {
                single = None;
                at += 1;
            } else if run >= 3 {
                *multiline = Some(ch);
                at += 3;
            } else {
                single = Some(ch);
                at += 1;
            }
        } else {
            at += 1;
        }
    }
}

fn property_key(line: &str, delimiter: char, toml: bool) -> Option<&str> {
    if line.starts_with('#') {
        return None;
    }
    let line = if toml {
        line.trim_start_matches('[').trim_start()
    } else {
        line
    };
    if let Some(quote @ ('\'' | '"')) = line.chars().next() {
        let end = line[1..].find(quote)? + 1;
        Some(&line[1..end])
    } else {
        let key = if toml {
            line.split([delimiter, ']', '.']).next()?
        } else {
            line.split_once(delimiter)?.0
        }
        .trim_end();
        (!key.is_empty()).then_some(key)
    }
}

fn properties(lines: &[&str]) -> Option<Properties> {
    let marker = lines
        .first()?
        .trim_start_matches('\u{feff}')
        .trim_end_matches([' ', '\t']);
    let (title, delimiter, toml) = match marker {
        "---" => ("YAML frontmatter", ':', false),
        "+++" => ("TOML frontmatter", '=', true),
        _ => return None,
    };
    let mut multiline = None;
    let mut key_lines = HashMap::new();
    let mut end = None;
    for (i, line) in lines.iter().enumerate().skip(1) {
        let trimmed = line.trim_end_matches([' ', '\t']);
        if multiline.is_none() {
            if trimmed == marker || (!toml && trimmed == "...") {
                end = Some(i);
                break;
            }
            let body = line.trim_start();
            if let Some(key) = property_key(body, delimiter, toml) {
                let indent = line.len() - body.len();
                let location = key_lines.entry(key).or_insert((indent, i + 1));
                if indent < location.0 {
                    *location = (indent, i + 1);
                }
            }
        }
        if toml {
            toml_strings(line, &mut multiline);
        }
    }
    let end = end?;
    let content = lines[1..end].join("\n");
    let mut result = Vec::new();
    let mut add = |key: String, value: String| {
        let line = key_lines.get(key.as_str()).map_or(2, |&(_, line)| line);
        result.push((key, value, line));
    };
    if toml {
        for (key, value) in toml::from_str::<toml::Table>(&content).ok()? {
            add(key, toml_property(&value));
        }
    } else {
        match serde_yaml::from_str::<serde_yaml::Value>(&content).ok()? {
            serde_yaml::Value::Mapping(map) => {
                for (key, value) in map {
                    let key = key.as_str().map(str::to_owned).unwrap_or_else(|| {
                        serde_yaml::to_string(&key)
                            .unwrap_or_default()
                            .trim()
                            .to_owned()
                    });
                    add(key, yaml_property(&value));
                }
            }
            serde_yaml::Value::Null
                if content
                    .lines()
                    .all(|line| line.trim().is_empty() || line.trim_start().starts_with('#')) => {}
            _ => return None,
        }
    }
    Some((title, end + 1, result))
}
