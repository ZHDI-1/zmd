use super::{
    Builder, Context, Inline, Kind, MAX_AST_DEPTH, Prefix, Table, TableAlignment, html,
    line_starts, trim_spans,
};
use crate::{
    text::{self, Span, Target},
    theme::Role,
};

pub(super) struct HtmlInline {
    base: Inline,
    plain: Inline,
    stack: Vec<(String, Inline)>,
    overflow: usize,
}

impl HtmlInline {
    pub fn new(base: Inline) -> Self {
        Self {
            plain: Inline {
                depth: base.depth,
                ..Inline::default()
            },
            base,
            stack: Vec::new(),
            overflow: 0,
        }
    }

    pub fn current(&self) -> &Inline {
        if self.overflow > 0 {
            &self.plain
        } else {
            self.stack.last().map_or(&self.base, |(_, inline)| inline)
        }
    }

    fn close(&mut self, name: &str) {
        if let Some(index) = self
            .stack
            .iter()
            .rposition(|(open, _)| open.eq_ignore_ascii_case(name))
        {
            self.stack.truncate(index);
        }
    }
}

struct Markup<'a> {
    tokens: Vec<(usize, html::Token<'a>)>,
    starts: Vec<usize>,
    start: usize,
}

impl Markup<'_> {
    fn source(&self, offset: usize) -> usize {
        self.start
            + self
                .starts
                .partition_point(|&start| start <= offset)
                .saturating_sub(1)
    }
}

impl Builder<'_> {
    fn html_anchor(&mut self, tag: &html::Tag<'_>, source: usize) {
        if !tag.closing {
            if let Some(id) = tag.attr("id") {
                self.anchor_id(html::decode(id), source);
            }
            if tag.is("a")
                && let Some(name) = tag.attr("name")
            {
                self.anchor_id(html::decode(name), source);
            }
        }
    }

    pub(super) fn html_tag(
        &mut self,
        tag: &html::Tag<'_>,
        source: usize,
        scope: &mut HtmlInline,
        output: &mut Vec<Span>,
    ) {
        let name = tag.name.to_ascii_lowercase();
        let container = matches!(
            name.as_str(),
            "a" | "kbd"
                | "code"
                | "mark"
                | "sub"
                | "sup"
                | "del"
                | "s"
                | "strike"
                | "ins"
                | "u"
                | "b"
                | "strong"
                | "i"
                | "em"
                | "abbr"
        );
        if tag.closing {
            if scope.overflow == 0 {
                scope.close(&name);
            } else if container {
                scope.overflow -= 1;
            }
            return;
        }
        self.html_anchor(tag, source);
        if container && scope.base.depth + scope.stack.len() >= MAX_AST_DEPTH {
            scope.overflow += usize::from(!tag.self_closing);
            return;
        }
        let mut inline = scope.current().clone();
        match name.as_str() {
            "br" => {
                inline.script = None;
                output.push(inline.span("\n", source));
                return;
            }
            "img" => {
                let alt = tag.attr("alt").map(html::decode).unwrap_or_default();
                if let Some(src) = tag.attr("src") {
                    let title = tag
                        .attr("title")
                        .map(html::decode)
                        .and_then(|title| super::title(&title));
                    output.push(inline.image(
                        &alt,
                        &html::decode(src),
                        title,
                        source,
                        self.link_id(),
                        self.icons,
                    ));
                } else if !alt.is_empty() {
                    output.push(inline.span(&alt, source));
                }
                return;
            }
            "a" => {
                if let Some(href) = tag.attr("href") {
                    let title = tag.attr("title").map(html::decode);
                    inline.link(
                        Target::Link(html::decode(href)),
                        title.as_deref(),
                        self.link_id(),
                    );
                }
            }
            "kbd" | "code" => inline.style.role = Role::Code,
            "mark" => inline.style.highlight = true,
            "sub" => inline.script = Some(false),
            "sup" => inline.script = Some(true),
            "del" | "s" | "strike" => inline.style.strike = true,
            "ins" | "u" => inline.style.underline = true,
            "b" | "strong" => inline.style.bold = true,
            "i" | "em" => inline.style.italic = true,
            "abbr" => {
                if let Some(title) = tag.attr("title") {
                    inline.title = super::title(&html::decode(title));
                    inline.style.underline = true;
                }
            }
            _ => return,
        }
        if !tag.self_closing {
            scope.stack.push((name, inline));
        }
    }

    pub(super) fn html_blocks(&mut self, input: &str, start: usize, ctx: &Context) {
        let markup = Markup {
            tokens: html::tokens(input).collect(),
            starts: line_starts(input),
            start,
        };
        self.html_flow(&markup, &markup.tokens, ctx, ctx.depth);
    }

    fn html_flow(
        &mut self,
        markup: &Markup<'_>,
        mut tokens: &[(usize, html::Token<'_>)],
        ctx: &Context,
        depth: usize,
    ) {
        if depth >= MAX_AST_DEPTH {
            let mut spans: Vec<_> = tokens
                .iter()
                .filter_map(|(at, token)| {
                    let html::Token::Text(value) = token else {
                        return None;
                    };
                    Some(Inline::default().span(
                        &html::decode(value).replace(['\n', '\r'], " "),
                        markup.source(*at),
                    ))
                })
                .collect();
            let source = spans.first().map_or(markup.start, |span| span.source);
            trim_spans(&mut spans);
            self.prose_block(spans, source, ctx);
            return;
        }
        while !tokens.is_empty() {
            let head = tokens
                .iter()
                .position(|(_, token)| {
                    matches!(token, html::Token::Tag(tag)
                if !tag.closing && block_tag(tag).is_some())
                })
                .unwrap_or(tokens.len());
            if head > 0 {
                let (spans, source) = self.html_spans(markup, &tokens[..head], Inline::default());
                self.prose_block(spans, source, ctx);
                tokens = &tokens[head..];
                continue;
            }
            let (at, html::Token::Tag(tag)) = &tokens[0] else {
                unreachable!()
            };
            let source = markup.source(*at);
            self.html_anchor(tag, source);
            let name = block_tag(tag).unwrap();
            tokens = &tokens[1..];
            if name == "hr" {
                self.push(Kind::Rule, source, ctx, None);
                continue;
            }
            let (body, tail) = if tag.self_closing {
                (&tokens[..0], tokens)
            } else {
                element(tokens, name)
            };
            tokens = tail;
            match name {
                "script" | "style" => {}
                "div" | "figure" | "details" => self.html_flow(markup, body, ctx, depth + 1),
                "blockquote" => {
                    let mut inside = ctx.clone();
                    inside.prefixes.push(Prefix::Quote);
                    inside.container_path.push(self.alloc_container());
                    self.html_flow(markup, body, &inside, depth + 1);
                }
                "table" => self.html_table(markup, body, source, ctx),
                "p" | "figcaption" => {
                    let mut inline = Inline::default();
                    if name == "figcaption" {
                        inline.style.role = Role::Muted;
                        inline.style.italic = true;
                    }
                    let (spans, _) = self.html_spans(markup, body, inline);
                    self.prose_block(spans, source, ctx);
                }
                _ => {
                    let (title, _) = self.html_spans(markup, body, Inline::default());
                    if !title.is_empty() {
                        let level = name.as_bytes()[1] - b'0';
                        self.heading_slug(&text::plain(&title), source);
                        self.push(Kind::Heading { level, title }, source, ctx, None);
                    }
                }
            }
        }
    }

    fn html_spans(
        &mut self,
        markup: &Markup<'_>,
        tokens: &[(usize, html::Token<'_>)],
        base: Inline,
    ) -> (Vec<Span>, usize) {
        let mut source = None;
        let mut output = Vec::new();
        let mut inline = HtmlInline::new(base);
        for (at, token) in tokens {
            let line = markup.source(*at);
            let before = output.len();
            match token {
                html::Token::Text(raw) => {
                    let raw = html::decode(raw);
                    output.push(inline.current().span(&raw.replace(['\n', '\r'], " "), line));
                }
                html::Token::Tag(tag) => self.html_tag(tag, line, &mut inline, &mut output),
                html::Token::Comment => {}
            }
            if output[before..]
                .iter()
                .any(|span| !span.text.trim().is_empty())
            {
                source.get_or_insert(line);
            }
        }
        trim_spans(&mut output);
        (output, source.unwrap_or(markup.start))
    }

    fn html_table(
        &mut self,
        markup: &Markup<'_>,
        tokens: &[(usize, html::Token<'_>)],
        source: usize,
        ctx: &Context,
    ) {
        let mut rows: Vec<Vec<Vec<Span>>> = Vec::new();
        let mut sources = Vec::new();
        let mut complex = false;
        let mut row: Option<usize> = None;
        let mut cell: Option<usize> = None;
        for (index, (at, token)) in tokens.iter().enumerate() {
            let html::Token::Tag(tag) = token else {
                continue;
            };
            self.html_anchor(tag, markup.source(*at));
            if tag.is("tr") {
                if tag.closing {
                    complex |= cell.is_some() || row.is_none();
                    if let (Some(from), Some(row)) = (cell.take(), row) {
                        rows[row].push(
                            self.html_spans(markup, &tokens[from..index], Inline::default())
                                .0,
                        );
                    }
                    row = None;
                } else {
                    complex |= row.is_some();
                    if let (Some(from), Some(row)) = (cell.take(), row) {
                        rows[row].push(
                            self.html_spans(markup, &tokens[from..index], Inline::default())
                                .0,
                        );
                    }
                    row = Some(rows.len());
                    rows.push(Vec::new());
                    sources.push(markup.source(*at));
                }
            } else if tag.is("td") || tag.is("th") {
                complex |= tag.attr("colspan").is_some_and(|value| value != "1")
                    || tag.attr("rowspan").is_some_and(|value| value != "1");
                if let Some(row) = row {
                    if let Some(from) = cell.take() {
                        rows[row].push(
                            self.html_spans(markup, &tokens[from..index], Inline::default())
                                .0,
                        );
                        complex |= !tag.closing;
                    } else {
                        complex |= tag.closing;
                    }
                } else {
                    complex = true;
                }
                if !tag.closing {
                    cell = Some(index + 1);
                }
            } else if tag.is("table") {
                complex = true;
            }
        }
        if let (Some(from), Some(row)) = (cell, row) {
            rows[row].push(
                self.html_spans(markup, &tokens[from..], Inline::default())
                    .0,
            );
        }
        let columns = rows.first().map_or(0, Vec::len);
        if !complex && row.is_none() && columns > 0 && rows.iter().all(|row| row.len() == columns) {
            self.push(
                Kind::Table(Table {
                    markdown: Vec::new(),
                    rows,
                    sources,
                    aligns: vec![TableAlignment::None; columns],
                }),
                source,
                ctx,
                None,
            );
        } else if rows.iter().any(|row| !row.is_empty()) {
            for (row, line) in rows.into_iter().zip(sources) {
                let mut spans = Vec::new();
                for (index, cell) in row.into_iter().enumerate() {
                    if index > 0 {
                        spans.push(Span::new(format!(" {} ", self.icons.typo.mid_dot)));
                    }
                    spans.extend(cell);
                }
                self.prose_block(spans, line, ctx);
            }
        } else {
            let (spans, _) = self.html_spans(markup, tokens, Inline::default());
            self.prose_block(spans, source, ctx);
        }
    }
}

fn block_tag(tag: &html::Tag<'_>) -> Option<&'static str> {
    [
        "p",
        "div",
        "blockquote",
        "figure",
        "figcaption",
        "table",
        "hr",
        "script",
        "style",
        "details",
        "h1",
        "h2",
        "h3",
        "h4",
        "h5",
        "h6",
    ]
    .into_iter()
    .find(|name| tag.is(name))
}

fn element<'a, 'b>(
    tokens: &'a [(usize, html::Token<'b>)],
    name: &str,
) -> (
    &'a [(usize, html::Token<'b>)],
    &'a [(usize, html::Token<'b>)],
) {
    let mut depth = 1;
    for (index, (_, token)) in tokens.iter().enumerate() {
        if let html::Token::Tag(tag) = token
            && tag.is(name)
        {
            if tag.closing {
                depth -= 1;
                if depth == 0 {
                    return (&tokens[..index], &tokens[index + 1..]);
                }
            } else if !tag.self_closing {
                depth += 1;
            }
        }
    }
    (tokens, &[])
}
