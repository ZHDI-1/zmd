use unicode_segmentation::UnicodeSegmentation;

use crate::text::{subscript, superscript, width};

const MAX_SOURCE_BYTES: usize = 16_384;
const MAX_DEPTH: usize = 48;
const MAX_WIDTH: usize = 240;
const MAX_HEIGHT: usize = 120;
const MAX_CELLS: usize = 16_384;
const BUDGET: &str = "math exceeds layout budget";

/// Rendered equation rows and explicit metadata in source order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DisplayMath {
    pub lines: Vec<String>,
    pub tag: Option<String>,
    pub labels: Vec<String>,
}

type MathResult<T> = Result<T, String>;

#[derive(Clone, Copy, Default)]
enum Font {
    #[default]
    Roman,
    Bold,
    Italic,
    Sans,
    Mono,
    DoubleStruck,
    Script,
    Roundhand,
    Fraktur,
}

#[derive(Clone, Copy)]
enum Operator {
    Function,
    Modulo,
    ParenthesizedModulo,
    NamedLimits,
    SymbolLimits,
    Integral,
}

impl Operator {
    fn named(self) -> bool {
        matches!(self, Self::Function | Self::NamedLimits | Self::Modulo)
    }

    fn display_limits(self) -> bool {
        matches!(self, Self::NamedLimits | Self::SymbolLimits)
    }
}

#[derive(Clone, Copy)]
enum Accent {
    Combining(char),
    Line(bool),
    Brace(bool),
}

#[derive(Clone, Copy)]
enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Default)]
struct Delimiter(Option<char>);

impl Delimiter {
    fn visible(ch: char) -> Self {
        Self(Some(ch))
    }

    fn width(self) -> usize {
        usize::from(self.0.is_some())
    }

    fn push(self, output: &mut String) {
        output.extend(self.0);
    }

    fn glyph(self, row: usize, height: usize) -> Option<char> {
        let ch = self.0?;
        if height == 1 {
            return Some(ch);
        }
        let first = row == 0;
        let last = row + 1 == height;
        let piece = if first {
            0
        } else if last {
            2
        } else {
            1
        };
        Some(match ch {
            '(' => ['⎛', '⎜', '⎝'][piece],
            ')' => ['⎞', '⎟', '⎠'][piece],
            '[' => ['⎡', '⎢', '⎣'][piece],
            ']' => ['⎤', '⎥', '⎦'][piece],
            '{' => ['⎧', '⎪', '⎨', '⎩'][brace_piece(row, height)],
            '}' => ['⎫', '⎪', '⎬', '⎭'][brace_piece(row, height)],
            '|' => '│',
            '‖' => '║',
            '⟨' => ['╱', '│', '╲'][piece],
            '⟩' => ['╲', '│', '╱'][piece],
            '⌊' | '⌋' if !last => '│',
            '⌈' | '⌉' if !first => '│',
            _ => ch,
        })
    }
}

fn brace_piece(row: usize, height: usize) -> usize {
    if row == 0 {
        0
    } else if row + 1 == height {
        3
    } else if row == (height - 1) / 2 {
        2
    } else {
        1
    }
}

enum Environment {
    Aligned,
    Gathered,
    Multline,
    Matrix(Option<char>, Option<char>),
    Cases {
        right: bool,
    },
    Array {
        alignment: Vec<Align>,
        rules: Vec<usize>,
    },
}

impl Environment {
    fn alignment(&self, col: usize, row: usize, height: usize) -> Align {
        match self {
            Self::Aligned if col % 2 == 0 => Align::Right,
            Self::Aligned | Self::Cases { .. } => Align::Left,
            Self::Array { alignment, .. } => alignment.get(col).copied().unwrap_or(Align::Center),
            Self::Multline if height > 1 && row == 0 => Align::Left,
            Self::Multline if height > 1 && row + 1 == height => Align::Right,
            _ => Align::Center,
        }
    }

    fn delimiters(&self) -> [Delimiter; 2] {
        match self {
            Self::Matrix(left, right) => [Delimiter(*left), Delimiter(*right)],
            Self::Cases { right: true } => [Delimiter(None), Delimiter(Some('}'))],
            Self::Cases { right: false } => [Delimiter(Some('{')), Delimiter(None)],
            _ => [Delimiter::default(); 2],
        }
    }

    fn column_rules(&self) -> &[usize] {
        match self {
            Self::Array { rules, .. } => rules,
            _ => &[],
        }
    }
}

enum TableRow<T> {
    Cells(Vec<T>),
    Rule(Option<(usize, usize)>),
}

struct Scripts {
    primes: String,
    upper: Option<Box<Expr>>,
    lower: Option<Box<Expr>>,
    limits: bool,
}

enum Expr {
    Empty,
    Text(String),
    List(Vec<Expr>),
    Operator(Box<Expr>, Operator),
    Fraction(Box<Expr>, Box<Expr>, bool),
    Root(Option<Box<Expr>>, Box<Expr>),
    Boxed(Box<Expr>),
    Scripts(Box<Expr>, Scripts),
    Table(Environment, Vec<TableRow<Expr>>),
    Styled(Font, Box<Expr>),
    Delimited(Vec<Delimiter>, Vec<Expr>),
    SizedDelimiter(Delimiter, usize),
    Annotated {
        base: Box<Expr>,
        label: Box<Expr>,
        above: bool,
    },
    Accented(Accent, Box<Expr>),
    Arrow(char, Option<Box<Expr>>, Box<Expr>),
    Phantom(Box<Expr>, bool),
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Token<'a> {
    Char(char),
    Command(&'a str),
    End,
}

#[derive(Clone, Copy)]
struct Lexer<'a> {
    rest: &'a str,
}

impl<'a> Lexer<'a> {
    fn next(&mut self) -> Token<'a> {
        loop {
            let Some(ch) = self.rest.chars().next() else {
                return Token::End;
            };
            self.rest = &self.rest[ch.len_utf8()..];
            match ch {
                '%' => {
                    self.rest = self
                        .rest
                        .split_once(['\r', '\n'])
                        .map_or("", |(line, rest)| {
                            if self.rest.as_bytes().get(line.len()) == Some(&b'\r') {
                                rest.strip_prefix('\n').unwrap_or(rest)
                            } else {
                                rest
                            }
                        });
                }
                '\\' => {
                    let word = self
                        .rest
                        .bytes()
                        .take_while(u8::is_ascii_alphabetic)
                        .count();
                    let len = if word == 0 {
                        self.rest.chars().next().map_or(0, char::len_utf8)
                    } else {
                        word
                    };
                    let (name, rest) = self.rest.split_at(len);
                    self.rest = rest;
                    return Token::Command(name);
                }
                _ => return Token::Char(ch),
            }
        }
    }
}

#[derive(Clone, Copy)]
enum Stop {
    Input,
    Group,
    Optional,
    Table,
    Delimiter,
    TextMath,
}

impl Stop {
    fn at(self, token: Token<'_>) -> bool {
        use Token::{Char, Command, End};
        token == End
            || match self {
                Self::Input => false,
                Self::Group => token == Char('}'),
                Self::Optional => matches!(token, Char(']' | '}')),
                Self::Table => matches!(token, Char('&' | '}') | Command("\\" | "end")),
                Self::Delimiter => {
                    matches!(
                        token,
                        Char('}' | '&') | Command("middle" | "right" | "end" | "\\")
                    )
                }
                Self::TextMath => matches!(token, Char('$' | '}')),
            }
    }
}

struct Parser<'a> {
    lexer: Lexer<'a>,
    lookahead: Option<Token<'a>>,
    tag: Option<String>,
    labels: Vec<String>,
}

impl<'a> Parser<'a> {
    fn new(input: &'a str) -> MathResult<Self> {
        if input.len() > MAX_SOURCE_BYTES {
            return Err(BUDGET.into());
        }
        Ok(Self {
            lexer: Lexer { rest: input },
            lookahead: None,
            tag: None,
            labels: Vec::new(),
        })
    }

    fn peek(&mut self) -> Token<'a> {
        *self.lookahead.get_or_insert_with(|| self.lexer.next())
    }

    fn next(&mut self) -> Token<'a> {
        self.lookahead.take().unwrap_or_else(|| self.lexer.next())
    }

    fn skip_space(&mut self) {
        while matches!(self.peek(), Token::Char(ch) if ch.is_whitespace()) {
            self.next();
        }
    }

    fn eat(&mut self, token: Token<'_>) -> bool {
        if self.peek() == token {
            self.next();
            true
        } else {
            false
        }
    }

    fn expect(&mut self, token: Token<'_>, reason: &str) -> MathResult<()> {
        if self.eat(token) {
            Ok(())
        } else {
            Err(reason.into())
        }
    }

    fn check_depth(depth: usize) -> MathResult<()> {
        if depth >= MAX_DEPTH {
            Err("math nesting too deep".into())
        } else {
            Ok(())
        }
    }

    fn sequence(&mut self, stop: Stop, depth: usize) -> MathResult<Expr> {
        self.sequence_inner(stop, depth, false)
    }

    fn sequence_inner(&mut self, stop: Stop, depth: usize, compact: bool) -> MathResult<Expr> {
        let mut items = Vec::new();
        let mut numerator = None;
        loop {
            self.skip_space();
            if stop.at(self.peek()) {
                break;
            }
            if self.eat(Token::Command("choose")) {
                if numerator.is_some() {
                    return Err("duplicate \\choose".into());
                }
                if items.is_empty() {
                    return Err("missing numerator for \\choose".into());
                }
                numerator = Some(sequence(std::mem::take(&mut items), compact));
                continue;
            }
            let base = self.atom(depth)?;
            if !matches!(base, Expr::Empty) {
                items.push(self.scripts(base, depth)?);
            }
        }
        if let Some(numerator) = numerator {
            if items.is_empty() {
                return Err("missing denominator for \\choose".into());
            }
            Ok(Expr::Fraction(
                Box::new(numerator),
                Box::new(sequence(items, compact)),
                false,
            ))
        } else {
            Ok(sequence(items, compact))
        }
    }

    fn atom(&mut self, depth: usize) -> MathResult<Expr> {
        self.atom_inner(depth, false)
    }

    fn atom_inner(&mut self, depth: usize, compact: bool) -> MathResult<Expr> {
        Self::check_depth(depth)?;
        self.skip_space();
        match self.next() {
            Token::Char('{') => {
                let result = self.sequence_inner(Stop::Group, depth + 1, compact)?;
                self.expect(Token::Char('}'), "unclosed group")?;
                Ok(result)
            }
            Token::Char('}') => Err("unexpected }".into()),
            Token::Char('&') => Err("unexpected &".into()),
            Token::Char('^' | '_') => Err("unexpected script".into()),
            Token::Char('-') => Ok(Expr::text("−")),
            Token::Char(ch) => Ok(Expr::Text(terminal_char(ch).to_string())),
            Token::Command(name) => self.command(name, depth + 1),
            Token::End => Err("missing math argument".into()),
        }
    }

    fn argument(&mut self, depth: usize) -> MathResult<Box<Expr>> {
        Ok(Box::new(self.atom(depth)?))
    }

    fn scripts(&mut self, base: Expr, depth: usize) -> MathResult<Expr> {
        let mut upper = None;
        let mut lower = None;
        let mut primes = String::new();
        let operator = base.operator();
        let compact = !matches!(base, Expr::Accented(Accent::Brace(_), _));
        let mut limits = operator.is_some_and(Operator::display_limits);
        loop {
            self.skip_space();
            match self.peek() {
                Token::Char(ch @ ('^' | '_')) => {
                    self.next();
                    let slot = if ch == '^' { &mut upper } else { &mut lower };
                    if slot.is_some() {
                        return Err("duplicate script".into());
                    }
                    *slot = Some(Box::new(self.atom_inner(depth + 1, compact)?));
                }
                Token::Char('\'') => {
                    self.next();
                    primes.push('′');
                }
                Token::Command(name @ ("limits" | "nolimits")) if operator.is_some() => {
                    self.next();
                    limits = name == "limits";
                }
                Token::Command(name @ ("tag" | "label" | "notag" | "nonumber")) => {
                    self.next();
                    self.command(name, depth + 1)?;
                }
                _ => break,
            }
        }
        if upper.is_none() && lower.is_none() && primes.is_empty() {
            Ok(base)
        } else {
            Ok(Expr::Scripts(
                Box::new(base),
                Scripts {
                    primes,
                    upper,
                    lower,
                    limits,
                },
            ))
        }
    }

    fn raw_group(&mut self) -> MathResult<String> {
        self.skip_space();
        self.expect(Token::Char('{'), "expected a braced argument")?;
        self.raw_argument('}')
    }

    fn raw_argument(&mut self, end: char) -> MathResult<String> {
        let mut text = String::new();
        let mut braces = 0;
        loop {
            match self.next() {
                Token::Char(ch) if ch == end && braces == 0 => return Ok(text),
                Token::Char('}') if braces == 0 => return Err("unclosed optional argument".into()),
                Token::Char(ch) => {
                    if ch == '{' {
                        braces += 1;
                    } else if ch == '}' {
                        braces -= 1;
                    }
                    text.push(terminal_char(ch));
                }
                Token::Command(name) => {
                    text.push('\\');
                    text.extend(name.chars().map(terminal_char));
                }
                Token::End => return Err("unclosed argument".into()),
            }
        }
    }

    fn skip_option(&mut self) -> MathResult<()> {
        self.skip_space();
        if self.eat(Token::Char('[')) {
            self.raw_argument(']')?;
        }
        Ok(())
    }

    fn optional_position(&mut self) {
        self.skip_space();
        let saved = (self.lexer, self.lookahead);
        if self.eat(Token::Char('[')) {
            self.skip_space();
            if matches!(self.next(), Token::Char('t' | 'b' | 'c')) {
                self.skip_space();
                if self.eat(Token::Char(']')) {
                    return;
                }
            }
            (self.lexer, self.lookahead) = saved;
        }
    }

    fn math_option(&mut self, depth: usize) -> MathResult<Option<Box<Expr>>> {
        self.skip_space();
        if !self.eat(Token::Char('[')) {
            return Ok(None);
        }
        let option = self.sequence(Stop::Optional, depth)?;
        self.expect(Token::Char(']'), "unclosed optional argument")?;
        Ok(Some(Box::new(option)))
    }

    fn text_group(&mut self, font: Font, depth: usize) -> MathResult<Expr> {
        self.skip_space();
        self.expect(Token::Char('{'), "expected a text group")?;
        Ok(Expr::Styled(font, Box::new(self.text_body(depth)?)))
    }

    fn text_body(&mut self, depth: usize) -> MathResult<Expr> {
        Self::check_depth(depth)?;
        let mut parts = Vec::new();
        let mut literal = String::new();
        loop {
            let part = match self.next() {
                Token::Char('}') => break,
                Token::Char('{') => self.text_body(depth + 1)?,
                Token::Char('$') => {
                    let math = self.sequence(Stop::TextMath, depth + 1)?;
                    self.expect(Token::Char('$'), "unclosed math in text group")?;
                    Expr::Styled(Font::Roman, Box::new(math))
                }
                Token::Char(ch) => {
                    literal.push(terminal_char(ch));
                    continue;
                }
                Token::Command(name) => {
                    if let Some(font) = text_font(name) {
                        self.text_group(font, depth + 1)?
                    } else if matches!(name, "$" | "%" | "_" | "&" | "{" | "}" | "#" | " " | "\\") {
                        literal.push_str(if name == "\\" { " " } else { name });
                        continue;
                    } else if name == "textbackslash" {
                        literal.push('\\');
                        continue;
                    } else {
                        return Err(unsupported("command \\", name));
                    }
                }
                Token::End => return Err("unclosed text group".into()),
            };
            if !literal.is_empty() {
                parts.push(Expr::Text(std::mem::take(&mut literal)));
            }
            parts.push(part);
        }
        if !literal.is_empty() {
            parts.push(Expr::Text(literal));
        }
        Ok(Expr::List(parts))
    }

    fn command(&mut self, name: &str, depth: usize) -> MathResult<Expr> {
        if let Some(font) = text_font(name) {
            return self.text_group(font, depth);
        }
        if let Some(font) = math_font(name) {
            return Ok(Expr::Styled(font, self.argument(depth)?));
        }
        if let Some((text, operator)) = operator(name) {
            return Ok(Expr::Operator(Box::new(Expr::text(text)), operator));
        }
        if let Some(accent) = accent(name) {
            return Ok(Expr::Accented(accent, self.argument(depth)?));
        }
        match name {
            "frac" | "tfrac" | "dfrac" | "binom" | "tbinom" | "dbinom" => Ok(Expr::Fraction(
                self.argument(depth)?,
                self.argument(depth)?,
                name.ends_with("frac"),
            )),
            "sqrt" => Ok(Expr::Root(self.math_option(depth)?, self.argument(depth)?)),
            "boxed" => Ok(Expr::Boxed(self.argument(depth)?)),
            "operatorname" => {
                self.skip_space();
                let kind = if self.eat(Token::Char('*')) {
                    Operator::NamedLimits
                } else {
                    Operator::Function
                };
                Ok(Expr::Operator(
                    Box::new(self.text_group(Font::Roman, depth)?),
                    kind,
                ))
            }
            "begin" => self.table(depth),
            "left" => self.delimited(depth),
            "right" => Err("unmatched \\right".into()),
            "middle" => Err("\\middle outside \\left...\\right".into()),
            "end" => Err("unmatched \\end".into()),
            "\\" => Err("row break outside an environment".into()),
            "limits" | "nolimits" => Err(format!("\\{name} requires an operator")),
            "overset" | "underset" | "stackrel" => Ok(Expr::Annotated {
                label: self.argument(depth)?,
                base: self.argument(depth)?,
                above: name != "underset",
            }),
            "xleftarrow" | "xrightarrow" => Ok(Expr::Arrow(
                if name == "xleftarrow" { '←' } else { '→' },
                self.math_option(depth)?,
                self.argument(depth)?,
            )),
            "not" => {
                let Expr::Text(value) = self.atom(depth)? else {
                    return Err("\\not requires a relation symbol".into());
                };
                Ok(Expr::Text(negate(&value)))
            }
            "tag" => {
                self.skip_space();
                self.eat(Token::Char('*'));
                let tag = self.text_group(Font::Roman, depth)?;
                if self.tag.is_none() {
                    self.tag = Some(linear(&tag, Font::Roman).trim().into());
                }
                Ok(Expr::Empty)
            }
            "label" => {
                let label = self.raw_group()?;
                self.labels.push(label.trim().into());
                Ok(Expr::Empty)
            }
            "phantom" | "hphantom" => Ok(Expr::Phantom(self.argument(depth)?, name == "phantom")),
            "color" | "textcolor" => {
                self.skip_option()?;
                self.raw_group()?;
                if name == "textcolor" {
                    self.atom(depth)
                } else {
                    Ok(Expr::Empty)
                }
            }
            "pmod" => Ok(Expr::Operator(
                Box::new(Expr::List(vec![
                    Expr::text("(mod "),
                    self.atom(depth)?,
                    Expr::text(")"),
                ])),
                Operator::ParenthesizedModulo,
            )),
            "mod" | "bmod" => Ok(Expr::Operator(
                Box::new(Expr::text("mod")),
                Operator::Modulo,
            )),
            "displaystyle" | "textstyle" | "scriptstyle" | "scriptscriptstyle" | "notag"
            | "nonumber" => Ok(Expr::Empty),
            "!" => Ok(Expr::text("")),
            "" => Err("unfinished command".into()),
            _ => {
                if let Some(size) = delimiter_size(name) {
                    return Ok(Expr::SizedDelimiter(self.delimiter()?, size));
                }
                symbol(name)
                    .map(Expr::text)
                    .ok_or_else(|| unsupported("command \\", name))
            }
        }
    }

    fn delimiter(&mut self) -> MathResult<Delimiter> {
        self.skip_space();
        let delimiter = match self.next() {
            Token::Char('.') => return Ok(Delimiter::default()),
            Token::Char(ch) if "()[]{}|‖⟨⟩⌊⌋⌈⌉/<>".contains(ch) => ch,
            Token::Command("backslash") => '\\',
            Token::Command(name) => match symbol(name) {
                Some(value) if "{}|‖⟨⟩⌊⌋⌈⌉".contains(value) && !value.is_empty() => {
                    value.chars().next().unwrap()
                }
                Some(_) => return Err(format!("invalid delimiter \\{name}")),
                None if operator(name).is_some() => {
                    return Err(format!("invalid delimiter \\{name}"));
                }
                None => return Err(unsupported("command \\", name)),
            },
            _ => return Err("expected delimiter".into()),
        };
        Ok(Delimiter::visible(delimiter))
    }

    fn delimited(&mut self, depth: usize) -> MathResult<Expr> {
        self.skip_space();
        if Stop::Delimiter.at(self.peek()) {
            return Err("unmatched \\left".into());
        }
        let mut delimiters = vec![self.delimiter()?];
        let mut parts = Vec::new();
        loop {
            parts.push(self.sequence(Stop::Delimiter, depth)?);
            if self.eat(Token::Command("middle")) {
                delimiters.push(self.delimiter()?);
            } else if self.eat(Token::Command("right")) {
                delimiters.push(self.delimiter()?);
                return Ok(Expr::Delimited(delimiters, parts));
            } else {
                return Err("unmatched \\left".into());
            }
        }
    }

    fn table(&mut self, depth: usize) -> MathResult<Expr> {
        let name = self.raw_group()?;
        let environment = match name.trim() {
            "aligned" | "align" | "align*" | "split" => Environment::Aligned,
            "gathered" | "gather" | "gather*" | "equation" | "equation*" => Environment::Gathered,
            "multline" | "multline*" => Environment::Multline,
            "matrix" | "smallmatrix" => Environment::Matrix(None, None),
            "pmatrix" => Environment::Matrix(Some('('), Some(')')),
            "bmatrix" => Environment::Matrix(Some('['), Some(']')),
            "Bmatrix" => Environment::Matrix(Some('{'), Some('}')),
            "vmatrix" => Environment::Matrix(Some('|'), Some('|')),
            "Vmatrix" => Environment::Matrix(Some('‖'), Some('‖')),
            "cases" | "dcases" => Environment::Cases { right: false },
            "rcases" => Environment::Cases { right: true },
            "array" => {
                self.skip_option()?;
                array_spec(&self.raw_group()?)?
            }
            _ => return Err(unsupported("environment ", name.trim())),
        };
        if !matches!(environment, Environment::Array { .. }) {
            self.optional_position();
        }
        let mut rows = Vec::new();
        let mut cells = Vec::new();
        loop {
            self.skip_space();
            if cells.is_empty() && self.eat(Token::Command("hline")) {
                rows.push(TableRow::Rule(None));
            } else if cells.is_empty() && self.eat(Token::Command("cline")) {
                let range = self.raw_group()?;
                let range = range.split_once('-').and_then(|(from, to)| {
                    let from: usize = from.trim().parse().ok()?;
                    let to = to.trim().parse().ok()?;
                    (from > 0 && from <= to).then_some((from, to))
                });
                rows.push(TableRow::Rule(Some(range.ok_or("invalid \\cline range")?)));
            } else {
                let cell = self.sequence(Stop::Table, depth)?;
                if self.eat(Token::Char('&')) {
                    cells.push(cell);
                    if cells.len() >= MAX_WIDTH {
                        return Err(BUDGET.into());
                    }
                    continue;
                }
                if self.eat(Token::Command("end")) {
                    if !cell.is_empty() || !cells.is_empty() || rows.is_empty() {
                        cells.push(cell);
                        rows.push(TableRow::Cells(cells));
                    }
                    let end = self.raw_group()?;
                    if end.trim() != name.trim() {
                        return Err(format!(
                            "expected \\end{{{}}}",
                            diagnostic_name(name.trim())
                        ));
                    }
                    return Ok(Expr::Table(environment, rows));
                }
                if !self.eat(Token::Command("\\")) {
                    return Err(format!(
                        "unclosed environment {}",
                        diagnostic_name(name.trim())
                    ));
                }
                cells.push(cell);
                rows.push(TableRow::Cells(std::mem::take(&mut cells)));
                self.eat(Token::Char('*'));
                self.skip_option()?;
            }
            if rows.len() > MAX_HEIGHT {
                return Err(BUDGET.into());
            }
        }
    }
}

fn terminal_char(ch: char) -> char {
    match ch {
        '\n' | '\r' | '\t' | '\u{2028}' | '\u{2029}' => ' ',
        ch if ch.is_control() => '�',
        ch => ch,
    }
}

fn diagnostic_name(name: &str) -> String {
    name.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(60)
        .collect()
}

fn unsupported(kind: &str, name: &str) -> String {
    format!("unsupported {kind}{}", diagnostic_name(name))
}

fn array_spec(spec: &str) -> MathResult<Environment> {
    let mut alignment = Vec::new();
    let mut rules = vec![0];
    for ch in spec
        .replace("\\|", "|")
        .chars()
        .filter(|ch| !ch.is_whitespace())
    {
        let align = match ch {
            'l' => Align::Left,
            'c' => Align::Center,
            'r' => Align::Right,
            '|' => {
                *rules.last_mut().unwrap() += 1;
                continue;
            }
            _ => return Err(format!("unsupported array column specifier {ch}")),
        };
        alignment.push(align);
        rules.push(0);
    }
    Ok(Environment::Array { alignment, rules })
}

fn delimiter_size(name: &str) -> Option<usize> {
    let base = name.strip_suffix(['l', 'r', 'm']).unwrap_or(name);
    Some(match base {
        "big" => 2,
        "Big" => 3,
        "bigg" => 4,
        "Bigg" => 5,
        _ => return None,
    })
}

fn text_font(name: &str) -> Option<Font> {
    Some(match name {
        "text" | "textrm" | "mbox" | "hbox" => Font::Roman,
        "textbf" => Font::Bold,
        "textit" => Font::Italic,
        "texttt" => Font::Mono,
        _ => return None,
    })
}

fn math_font(name: &str) -> Option<Font> {
    Some(match name {
        "mathrm" => Font::Roman,
        "mathbf" | "boldsymbol" | "bm" => Font::Bold,
        "mathit" => Font::Italic,
        "mathsf" => Font::Sans,
        "mathtt" => Font::Mono,
        "mathbb" | "mathbbm" => Font::DoubleStruck,
        "mathcal" => Font::Script,
        "mathscr" => Font::Roundhand,
        "mathfrak" => Font::Fraktur,
        _ => return None,
    })
}

fn accent(name: &str) -> Option<Accent> {
    Some(match name {
        "overline" => Accent::Line(true),
        "underline" => Accent::Line(false),
        "overbrace" => Accent::Brace(true),
        "underbrace" => Accent::Brace(false),
        "bar" => Accent::Combining('\u{0305}'),
        "hat" | "widehat" => Accent::Combining('\u{0302}'),
        "tilde" | "widetilde" => Accent::Combining('\u{0303}'),
        "vec" => Accent::Combining('\u{20d7}'),
        "dot" => Accent::Combining('\u{0307}'),
        "ddot" => Accent::Combining('\u{0308}'),
        _ => return None,
    })
}

fn operator(name: &str) -> Option<(&str, Operator)> {
    let glyph = match name {
        "sum" => "∑",
        "prod" => "∏",
        "coprod" => "∐",
        "bigcup" => "⋃",
        "bigcap" => "⋂",
        "bigsqcup" => "⨆",
        "bigoplus" => "⨁",
        "bigotimes" => "⨂",
        "bigwedge" => "⋀",
        "bigvee" => "⋁",
        "int" => return Some(("∫", Operator::Integral)),
        "iint" => return Some(("∬", Operator::Integral)),
        "iiint" => return Some(("∭", Operator::Integral)),
        "oint" => return Some(("∮", Operator::Integral)),
        "lim" | "liminf" | "limsup" | "sup" | "inf" | "max" | "min" | "argmax" | "argmin"
        | "Pr" | "det" | "gcd" => {
            let glyph = match name {
                "argmax" => "arg max",
                "argmin" => "arg min",
                "liminf" => "lim inf",
                "limsup" => "lim sup",
                _ => name,
            };
            return Some((glyph, Operator::NamedLimits));
        }
        "sin" | "cos" | "tan" | "cot" | "sec" | "csc" | "arcsin" | "arccos" | "arctan" | "sinh"
        | "cosh" | "tanh" | "log" | "ln" | "lg" | "exp" | "dim" | "ker" | "hom" | "deg" | "arg" => {
            return Some((name, Operator::Function));
        }
        _ => return None,
    };
    Some((glyph, Operator::SymbolLimits))
}

fn symbol(name: &str) -> Option<&'static str> {
    Some(match name {
        "alpha" => "α",
        "beta" => "β",
        "gamma" => "γ",
        "delta" => "δ",
        "epsilon" => "ϵ",
        "varepsilon" => "ε",
        "zeta" => "ζ",
        "eta" => "η",
        "theta" => "θ",
        "vartheta" => "ϑ",
        "iota" => "ι",
        "kappa" => "κ",
        "varkappa" => "ϰ",
        "lambda" => "λ",
        "mu" => "μ",
        "nu" => "ν",
        "xi" => "ξ",
        "omicron" => "ο",
        "pi" => "π",
        "varpi" => "ϖ",
        "rho" => "ρ",
        "varrho" => "ϱ",
        "sigma" => "σ",
        "varsigma" => "ς",
        "tau" => "τ",
        "upsilon" => "υ",
        "phi" => "ϕ",
        "varphi" => "φ",
        "chi" => "χ",
        "psi" => "ψ",
        "omega" => "ω",
        "Gamma" => "Γ",
        "Delta" => "Δ",
        "Theta" => "Θ",
        "Lambda" => "Λ",
        "Xi" => "Ξ",
        "Pi" => "Π",
        "Sigma" => "Σ",
        "Upsilon" => "Υ",
        "Phi" => "Φ",
        "Psi" => "Ψ",
        "Omega" => "Ω",
        "times" => "×",
        "div" => "÷",
        "cdot" => "·",
        "ast" => "∗",
        "star" => "⋆",
        "circ" => "∘",
        "pm" => "±",
        "mp" => "∓",
        "le" | "leq" => "≤",
        "ge" | "geq" => "≥",
        "ne" | "neq" => "≠",
        "approx" => "≈",
        "sim" => "∼",
        "simeq" => "≃",
        "equiv" => "≡",
        "cong" => "≅",
        "propto" => "∝",
        "infty" => "∞",
        "partial" => "∂",
        "nabla" => "∇",
        "emptyset" | "varnothing" => "∅",
        "forall" => "∀",
        "exists" => "∃",
        "nexists" => "∄",
        "neg" => "¬",
        "land" => "∧",
        "lor" => "∨",
        "in" => "∈",
        "notin" => "∉",
        "ni" => "∋",
        "cap" => "∩",
        "cup" => "∪",
        "subset" => "⊂",
        "supset" => "⊃",
        "subseteq" => "⊆",
        "supseteq" => "⊇",
        "setminus" | "smallsetminus" => "∖",
        "to" | "rightarrow" => "→",
        "leftarrow" | "gets" => "←",
        "Rightarrow" | "implies" => "⇒",
        "Leftarrow" => "⇐",
        "leftrightarrow" => "↔",
        "Leftrightarrow" | "iff" => "⇔",
        "mapsto" => "↦",
        "Longrightarrow" => "⟹",
        "Longleftarrow" => "⟸",
        "Longleftrightarrow" => "⟺",
        "longrightarrow" => "⟶",
        "longleftarrow" => "⟵",
        "longleftrightarrow" => "⟷",
        "impliedby" => "⇐",
        "hookrightarrow" => "↪",
        "hookleftarrow" => "↩",
        "twoheadrightarrow" => "↠",
        "rightleftharpoons" => "⇌",
        "uparrow" => "↑",
        "downarrow" => "↓",
        "langle" => "⟨",
        "rangle" => "⟩",
        "lfloor" => "⌊",
        "rfloor" => "⌋",
        "lceil" => "⌈",
        "rceil" => "⌉",
        "lvert" | "rvert" | "vert" | "mid" => "|",
        "lVert" | "rVert" | "Vert" | "|" => "‖",
        "ldots" | "dots" => "…",
        "cdots" => "⋯",
        "vdots" => "⋮",
        "ddots" => "⋱",
        "oplus" => "⊕",
        "otimes" => "⊗",
        "odot" => "⊙",
        "oslash" => "⊘",
        "ominus" => "⊖",
        "perp" => "⊥",
        "parallel" => "∥",
        "triangle" => "△",
        "triangledown" => "▽",
        "square" => "□",
        "blacksquare" => "■",
        "diamond" => "⋄",
        "lozenge" => "◊",
        "checkmark" => "✓",
        "dagger" => "†",
        "ddagger" => "‡",
        "therefore" => "∴",
        "because" => "∵",
        "models" | "vDash" => "⊨",
        "nvDash" => "⊭",
        "vdash" => "⊢",
        "nvdash" => "⊬",
        "dashv" => "⊣",
        "prec" => "≺",
        "succ" => "≻",
        "preceq" => "⪯",
        "succeq" => "⪰",
        "ll" => "≪",
        "gg" => "≫",
        "lesssim" => "≲",
        "gtrsim" => "≳",
        "triangleq" => "≜",
        "coloneqq" => "≔",
        "eqqcolon" => "≕",
        "asymp" => "≍",
        "doteq" => "≐",
        "prime" => "′",
        "imath" => "ı",
        "jmath" => "ȷ",
        "wp" => "℘",
        "aleph" => "ℵ",
        "ell" => "ℓ",
        "hbar" => "ℏ",
        "Re" => "ℜ",
        "Im" => "ℑ",
        "angle" => "∠",
        "degree" => "°",
        "," | ":" | ";" | " " | "enspace" => " ",
        "quad" => "  ",
        "qquad" => "    ",
        "{" | "lbrace" => "{",
        "}" | "rbrace" => "}",
        "_" => "_",
        "%" => "%",
        "$" => "$",
        "#" => "#",
        "&" => "&",
        _ => return None,
    })
}

fn negate(value: &str) -> String {
    match value {
        "=" => "≠",
        "∈" => "∉",
        "∋" => "∌",
        "⊂" => "⊄",
        "⊃" => "⊅",
        "⊆" => "⊈",
        "⊇" => "⊉",
        "≡" => "≢",
        "∼" => "≁",
        "≈" => "≉",
        "≤" => "≰",
        "≥" => "≱",
        "<" => "≮",
        ">" => "≯",
        "∣" | "|" => "∤",
        "∥" => "∦",
        "⊨" => "⊭",
        "⊢" => "⊬",
        _ => return format!("{value}\u{0338}"),
    }
    .into()
}

const GREEK: &str = "ΑΒΓΔΕΖΗΘΙΚΛΜΝΞΟΠΡϴΣΤΥΦΧΨΩ∇αβγδεζηθικλμνξοπρςστυφχψω∂ϵϑϰϕϱϖ";

// Only collapse the Mathematical Alphanumeric Symbols block. Whole-string NFKC
// would also flatten superscripts, fractions and distinct Greek letter variants.
pub(crate) fn apply_glyphs(value: String, mode: crate::config::MathGlyphs) -> String {
    if mode == crate::config::MathGlyphs::Unicode
        || !value
            .chars()
            .any(|c| matches!(c, '\u{1d400}'..='\u{1d7ff}'))
    {
        return value;
    }
    let mut output = String::with_capacity(value.len());
    let mut chars = value.chars().peekable();
    while let Some(ch) = chars.next() {
        let code = ch as u32;
        let base = match code {
            // Thirteen adjacent alphabets, each containing A-Z then a-z.
            0x1d400..=0x1d6a3 => {
                let index = (code - 0x1d400) % 52;
                let start = if index < 26 { b'A' } else { b'a' };
                char::from(start + (index % 26) as u8)
            }
            0x1d6a4 => 'ı',
            0x1d6a5 => 'ȷ',
            0x1d6a8..=0x1d7c9 => GREEK
                .chars()
                .nth(((code - 0x1d6a8) % 58) as usize)
                .unwrap_or(ch),
            0x1d7ca => 'Ϝ',
            0x1d7cb => 'ϝ',
            0x1d7ce..=0x1d7ff => char::from(b'0' + ((code - 0x1d7ce) % 10) as u8),
            _ => ch,
        };
        output.push(base);
        if base != ch && matches!(chars.peek(), Some('\u{fe00}' | '\u{fe01}')) {
            chars.next();
        }
    }
    output
}

fn alphabet(value: &str, font: Font) -> String {
    let (upper, lower, digits, exceptions) = match font {
        Font::Roman | Font::Mono => return value.into(),
        Font::Bold => (0x1d400, 0x1d41a, 0x1d7ce, ""),
        Font::Italic => (0x1d434, 0x1d44e, 0, "hℎı𝚤ȷ𝚥"),
        Font::Sans => (0x1d5a0, 0x1d5ba, 0x1d7e2, ""),
        Font::DoubleStruck => (0x1d538, 0x1d552, 0x1d7d8, "CℂHℍNℕPℙQℚRℝZℤ"),
        Font::Fraktur => (0x1d504, 0x1d51e, 0, "CℭHℌIℑRℜZℨ"),
        Font::Script | Font::Roundhand => (0x1d49c, 0x1d4b6, 0, "BℬEℰFℱHℋIℐLℒMℳRℛeℯgℊoℴ"),
    };
    let glyphs = value.chars().map(|ch| {
        let mut special = exceptions.chars();
        while let (Some(base), Some(glyph)) = (special.next(), special.next()) {
            if base == ch {
                return glyph;
            }
        }
        let code = match ch {
            'A'..='Z' => upper + ch as u32 - 'A' as u32,
            'a'..='z' => lower + ch as u32 - 'a' as u32,
            '0'..='9' if digits > 0 => digits + ch as u32 - '0' as u32,
            _ => {
                let start = match font {
                    Font::Bold => 0x1d6a8,
                    Font::Italic => 0x1d6e2,
                    _ => return ch,
                };
                let Some(offset) = GREEK.chars().position(|base| base == ch) else {
                    return ch;
                };
                start + offset as u32
            }
        };
        char::from_u32(code).unwrap_or(ch)
    });
    if matches!(font, Font::Roundhand) {
        // Unicode standardizes the roundhand variation for script capitals.
        value
            .chars()
            .zip(glyphs)
            .flat_map(|(base, glyph)| {
                [Some(glyph), base.is_ascii_uppercase().then_some('\u{fe01}')]
                    .into_iter()
                    .flatten()
            })
            .collect()
    } else {
        glyphs.collect()
    }
}

impl Expr {
    fn text(value: &str) -> Self {
        Self::Text(value.into())
    }

    fn is_empty(&self) -> bool {
        match self {
            Self::Empty => true,
            Self::Text(text) => text.is_empty(),
            Self::List(items) => items.iter().all(Self::is_empty),
            _ => false,
        }
    }

    fn operator(&self) -> Option<Operator> {
        match self {
            Self::Operator(_, operator) => Some(*operator),
            Self::Styled(_, inner) | Self::Scripts(inner, _) => inner.operator(),
            Self::List(items) if items.len() == 1 => items[0].operator(),
            _ => None,
        }
    }

    fn boundary(&self, first: bool) -> Boundary {
        match self {
            Self::Text(text) => {
                let ch = if first {
                    text.chars().next()
                } else {
                    text.chars().next_back()
                };
                Boundary::from_char(ch)
            }
            Self::List(items) => {
                let item = if first { items.first() } else { items.last() };
                item.map_or(Boundary::Space, |item| item.boundary(first))
            }
            Self::Styled(_, body) | Self::Scripts(body, _) | Self::Annotated { base: body, .. } => {
                body.boundary(first)
            }
            Self::SizedDelimiter(delimiter, _) => Boundary::from_char(delimiter.0),
            Self::Delimited(delimiters, _) => {
                if first && delimiters[0].0.is_some() {
                    Boundary::Open
                } else {
                    Boundary::Operand
                }
            }
            Self::Phantom(..) | Self::Empty => Boundary::Space,
            _ => Boundary::Operand,
        }
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Boundary {
    Operand,
    Infix,
    Relation,
    Open,
    Close,
    Comma,
    Space,
}

impl Boundary {
    fn from_char(ch: Option<char>) -> Self {
        match ch {
            None => Self::Space,
            Some(ch) if ch.is_whitespace() => Self::Space,
            Some(
                '=' | '<' | '>' | '≤' | '≥' | '∈' | '∉' | '∋' | '∼' | '≃' | '≈' | '≠' | '≡' | '≢'
                | '≅' | '∝' | '≍' | '≐' | '≜' | '≔' | '≕' | '⊂' | '⊃' | '⊆' | '⊇' | '→' | '←' | '↔'
                | '⇒' | '⇐' | '⇔' | '↦' | '⟹' | '⟸' | '⟺' | '⟶' | '⟵' | '⟷' | '≺' | '≻' | '⪯'
                | '⪰' | '≪' | '≫' | '≲' | '≳' | '⊢' | '⊨' | '⊬' | '⊭' | '⊣',
            ) => Self::Relation,
            Some(
                '+' | '−' | '×' | '÷' | '·' | '±' | '∓' | '∧' | '∨' | '∩' | '∪' | '∖' | '⊕' | '⊗'
                | '⊙' | '⊘' | '⊖',
            ) => Self::Infix,
            Some('(' | '[' | '{' | '⟨' | '⌊' | '⌈') => Self::Open,
            Some(',') => Self::Comma,
            Some(')' | ']' | '}' | '⟩' | '⌋' | '⌉' | ';' | ':' | '.') => Self::Close,
            _ => Self::Operand,
        }
    }

    fn is_infix(self) -> bool {
        matches!(self, Self::Infix | Self::Relation)
    }
}

fn edge_digit(expr: &Expr, first: bool) -> bool {
    match expr {
        Expr::Text(text) => {
            let ch = if first {
                text.chars().next()
            } else {
                text.chars().next_back()
            };
            ch.is_some_and(|c| c.is_ascii_digit())
        }
        Expr::List(items) => {
            let item = if first { items.first() } else { items.last() };
            item.is_some_and(|item| edge_digit(item, first))
        }
        Expr::Styled(_, body) => edge_digit(body, first),
        _ => false,
    }
}

fn sequence(items: Vec<Expr>, compact: bool) -> Expr {
    let mut merged = Vec::new();
    let mut previous: Option<(Boundary, bool, bool)> = None;
    let mut trailing_space = false;
    // Merge adjacent glyph runs only after script binding so width sees whole graphemes.
    let mut iter = items.into_iter().peekable();
    while let Some(item) = iter.next() {
        let start = item.boundary(true);
        let after_operand = matches!(
            previous,
            Some((Boundary::Operand | Boundary::Close, _, _))
        );
        let operator = item.operator();
        let next_start = iter.peek().map(|next| next.boundary(true));
        let binary_infix = !compact
            && start.is_infix()
            && after_operand
            && next_start.is_some_and(|next| {
                matches!(next, Boundary::Operand | Boundary::Open | Boundary::Infix)
            });
        // In aligned/multline right cells (`&= 1` or `&= -\sin x`) or after explicit spacing
        // (`\ \le 300.00`), keep symmetric space after a relation.
        let leading_relation = !compact
            && start == Boundary::Relation
            && matches!(previous, None | Some((Boundary::Space, _, _)))
            && next_start.is_some_and(|next| {
                matches!(next, Boundary::Operand | Boundary::Open | Boundary::Infix)
            });
        let comma_space = !compact
            && start == Boundary::Comma
            && next_start.is_some_and(|next| {
                !matches!(next, Boundary::Space | Boundary::Close | Boundary::Comma)
            })
            && !(previous.is_some_and(|(_, _, prev_digit)| prev_digit)
                && iter.peek().is_some_and(|next| edge_digit(next, true)));
        let named_after_operand = after_operand
            && operator.is_some_and(Operator::named)
            && !matches!(previous, Some((Boundary::Space, _, _)));
        if binary_infix
            || (trailing_space && start != Boundary::Space)
            || named_after_operand
            || (after_operand
                && matches!(
                    operator,
                    Some(Operator::Modulo | Operator::ParenthesizedModulo)
                ))
            || (start == Boundary::Operand && matches!(previous, Some((_, true, _))))
        {
            push_item(&mut merged, Expr::text(" "));
        }
        previous = Some((
            item.boundary(false),
            operator.is_some_and(Operator::named),
            edge_digit(&item, false),
        ));
        trailing_space = binary_infix || leading_relation || comma_space;
        push_item(&mut merged, item);
    }
    if merged.len() == 1 {
        merged.pop().unwrap()
    } else {
        Expr::List(merged)
    }
}

fn push_item(items: &mut Vec<Expr>, item: Expr) {
    match (items.last_mut(), item) {
        (Some(Expr::Text(previous)), Expr::Text(text)) => previous.push_str(&text),
        (_, item) => items.push(item),
    }
}

fn normalize_script_char(ch: char) -> char {
    if ch == '−' {
        return '-';
    }
    let code = ch as u32;
    for (start, len, base) in [
        (0x1d400, 26, 'A'),
        (0x1d41a, 26, 'a'),
        (0x1d434, 26, 'A'),
        (0x1d44e, 26, 'a'),
        (0x1d5a0, 26, 'A'),
        (0x1d5ba, 26, 'a'),
        (0x1d670, 26, 'A'),
        (0x1d68a, 26, 'a'),
        (0x1d7ce, 10, '0'),
        (0x1d7e2, 10, '0'),
        (0x1d7f6, 10, '0'),
    ] {
        if code >= start && code < start + len {
            return char::from_u32(base as u32 + (code - start)).unwrap_or(ch);
        }
    }
    if ch == 'ℎ' {
        return 'h';
    }
    ch
}

fn script_glyph(value: &str, above: bool) -> Option<String> {
    let normalized: String = value.chars().map(normalize_script_char).collect();
    if above {
        superscript(&normalized)
    } else {
        subscript(&normalized)
    }
}

fn is_script_glyph_char(ch: char) -> bool {
    matches!(
        ch,
        '\u{00b2}'
            | '\u{00b3}'
            | '\u{00b9}'
            | '\u{02b0}'..='\u{02ff}'
            | '\u{1d2c}'..='\u{1dbf}'
            | '\u{2070}'..='\u{209f}'
    )
}

fn inline_script_suffix(value: &str, above: bool) -> String {
    if let Some(glyphs) = script_glyph(value, above) {
        return glyphs;
    }
    let op = if above { '^' } else { '_' };
    let mut chars = value.chars();
    let single_symbol = chars
        .next()
        .is_some_and(|ch| chars.next().is_none() && !ch.is_whitespace() && !is_script_glyph_char(ch));
    let simple = !value.is_empty()
        && (single_symbol
            || value.chars().all(|ch| {
                ch.is_ascii_alphanumeric()
                    || ch == '_'
                    || (ch.is_alphabetic() && !is_script_glyph_char(ch))
            }));
    if simple {
        format!("{op}{value}")
    } else {
        format!("{op}{{{value}}}")
    }
}

fn is_simple_radicand(text: &str) -> bool {
    if text.is_empty() || text.chars().all(|ch| ch.is_ascii_digit()) {
        return true;
    }
    let mut graphemes = text.graphemes(true);
    let Some(first) = graphemes.next() else {
        return true;
    };
    if first
        .chars()
        .any(|ch| ch.is_whitespace() || matches!(ch, '+' | '−' | '-' | '·' | '×' | '/' | '='))
    {
        return false;
    }
    graphemes.all(|g| {
        let mut chars = g.chars();
        let Some(ch) = chars.next() else {
            return false;
        };
        chars.next().is_none() && is_script_glyph_char(ch)
    })
}

fn inline_script(text: &mut String, value: &str, above: bool) {
    if let Some(value) = script_glyph(value, above) {
        text.push_str(&value);
    } else {
        text.push(if above { '^' } else { '_' });
        text.push('{');
        text.push_str(value);
        text.push('}');
    }
}

fn with_mark(value: &str, mark: char) -> String {
    let mut marked = String::new();
    for grapheme in value.graphemes(true) {
        marked.push_str(grapheme);
        if !grapheme.chars().all(char::is_whitespace) {
            marked.push(mark);
        }
    }
    marked
}

fn linear(expr: &Expr, font: Font) -> String {
    match expr {
        Expr::Empty => String::new(),
        Expr::Text(text) => alphabet(text, font),
        Expr::List(items) => {
            let mut text = String::new();
            for item in items {
                text.push_str(&linear(item, font));
            }
            text
        }
        Expr::Operator(body, _) => linear(body, font),
        Expr::Styled(font, body) => linear(body, *font),
        Expr::Fraction(a, b, bar) => {
            let (a, b) = (linear(a, font), linear(b, font));
            if !bar {
                format!("binom({a}, {b})")
            } else {
                match (script_glyph(&a, true), script_glyph(&b, false)) {
                    (Some(a), Some(b)) => format!("{a}⁄{b}"),
                    _ => format!("({a})⁄({b})"),
                }
            }
        }
        Expr::Root(index, value) => {
            let index = if let Some(index) = index {
                let index = linear(index, font);
                script_glyph(&index, true).unwrap_or_else(|| format!("[{index}]"))
            } else {
                String::new()
            };
            let value = linear(value, font);
            if width(&value) <= 1 {
                format!("{index}√{value}")
            } else {
                format!("{index}√({value})")
            }
        }
        Expr::Boxed(value) => format!("⟦{}⟧", linear(value, font)),
        Expr::Scripts(base, scripts) => {
            let mut text = linear(base, font);
            text.push_str(&scripts.primes);
            for (item, above) in [(&scripts.upper, true), (&scripts.lower, false)] {
                if let Some(item) = item {
                    inline_script(&mut text, &linear(item, font), above);
                }
            }
            text
        }
        Expr::Table(environment, rows) => {
            let pair = match environment {
                Environment::Matrix(Some(left), Some(right)) => [*left, *right],
                Environment::Cases { .. } => ['{', '}'],
                _ => ['[', ']'],
            };
            let mut lines = Vec::new();
            for row in rows {
                if let TableRow::Cells(cells) = row {
                    let cells = cells
                        .iter()
                        .map(|cell| linear(cell, font))
                        .collect::<Vec<_>>();
                    lines.push(cells.join(", "));
                }
            }
            format!("{}{}{}", pair[0], lines.join("; "), pair[1])
        }
        Expr::Delimited(delimiters, parts) => {
            let mut text = String::new();
            for (delimiter, part) in delimiters.iter().zip(parts) {
                delimiter.push(&mut text);
                text.push_str(&linear(part, font));
            }
            delimiters.last().unwrap().push(&mut text);
            text
        }
        Expr::SizedDelimiter(delimiter, _) => delimiter.0.into_iter().collect(),
        Expr::Annotated { base, label, above } => {
            let mut text = linear(base, font);
            inline_script(&mut text, &linear(label, font), *above);
            text
        }
        Expr::Accented(accent, body) => {
            let text = linear(body, font);
            match accent {
                Accent::Combining(mark) => {
                    if width(&text) <= 1 {
                        with_mark(&text, *mark)
                    } else {
                        let name = match mark {
                            '\u{0302}' => "hat",
                            '\u{0303}' => "tilde",
                            '\u{20d7}' => "vec",
                            '\u{0305}' => "bar",
                            '\u{0307}' => "dot",
                            '\u{0308}' => "ddot",
                            _ => return with_mark(&text, *mark),
                        };
                        format!("{name}({text})")
                    }
                }
                Accent::Line(above) => {
                    with_mark(&text, if *above { '\u{0305}' } else { '\u{0332}' })
                }
                Accent::Brace(above) => {
                    let name = if *above { "overbrace" } else { "underbrace" };
                    format!("{name}({text})")
                }
            }
        }
        Expr::Arrow(arrow, lower, upper) => {
            let mut text = arrow.to_string();
            inline_script(&mut text, &linear(upper, font), true);
            if let Some(lower) = lower {
                inline_script(&mut text, &linear(lower, font), false);
            }
            text
        }
        Expr::Phantom(body, _) => " ".repeat(width(&linear(body, font))),
    }
}

/// A bounded rectangular footprint with a row used for horizontal alignment.
/// Row strings can omit their trailing padding.
struct Grid {
    rows: Vec<String>,
    width: usize,
    baseline: usize,
}

fn check_size(cols: usize, rows: usize) -> MathResult<()> {
    if cols > MAX_WIDTH || rows > MAX_HEIGHT || cols * rows > MAX_CELLS {
        Err(BUDGET.into())
    } else {
        Ok(())
    }
}

fn spaces(line: &mut String, count: usize) {
    line.extend(std::iter::repeat_n(' ', count));
}

fn aligned(line: &mut String, text: &str, text_width: usize, total: usize, alignment: Align) {
    let padding = total - text_width;
    let left = match alignment {
        Align::Left => 0,
        Align::Center => padding / 2,
        Align::Right => padding,
    };
    spaces(line, left);
    line.push_str(text);
    spaces(
        line,
        padding - left + text_width.saturating_sub(width(text)),
    );
}

fn extents<'a>(grids: impl IntoIterator<Item = &'a Grid>) -> (usize, usize) {
    let (mut above, mut below) = (0, 0);
    for grid in grids {
        above = above.max(grid.baseline);
        below = below.max(grid.rows.len() - grid.baseline - 1);
    }
    (above, above + below + 1)
}

impl Grid {
    fn text(text: String) -> MathResult<Self> {
        let cols = width(&text);
        check_size(cols, 1)?;
        Ok(Self {
            rows: vec![text],
            width: cols,
            baseline: 0,
        })
    }

    fn blank(cols: usize, rows: usize, baseline: usize) -> MathResult<Self> {
        check_size(cols, rows)?;
        Ok(Self {
            rows: vec![" ".repeat(cols); rows],
            width: cols,
            baseline,
        })
    }

    fn row_at(&self, row: usize, baseline: usize) -> &str {
        row.checked_sub(baseline - self.baseline)
            .and_then(|index| self.rows.get(index))
            .map_or("", String::as_str)
    }

    fn horizontal(grids: &[Self]) -> MathResult<Self> {
        let cols = grids.iter().map(|grid| grid.width).sum();
        let (baseline, height) = extents(grids);
        check_size(cols, height)?;
        let mut rows = Vec::with_capacity(height);
        for y in 0..height {
            let mut row = String::new();
            for grid in grids {
                let value = grid.row_at(y, baseline);
                row.push_str(value);
                spaces(&mut row, grid.width.saturating_sub(width(value)));
            }
            rows.push(row);
        }
        Ok(Self {
            rows,
            width: cols,
            baseline,
        })
    }

    fn vertical(grids: &[Self], cols: usize, baseline: usize, align: Align) -> MathResult<Self> {
        let cols = cols.max(grids.iter().map(|grid| grid.width).max().unwrap_or(0));
        let height = grids.iter().map(|grid| grid.rows.len()).sum();
        check_size(cols, height)?;
        let mut rows = Vec::with_capacity(height);
        for grid in grids {
            for value in &grid.rows {
                let mut row = String::new();
                aligned(&mut row, value, grid.width, cols, align);
                rows.push(row);
            }
        }
        Ok(Self {
            rows,
            width: cols,
            baseline,
        })
    }

    fn delimited(parts: &[Self], delimiters: &[Delimiter]) -> MathResult<Self> {
        let cols = parts.iter().map(|part| part.width).sum::<usize>()
            + delimiters
                .iter()
                .map(|delimiter| delimiter.width())
                .sum::<usize>();
        let (baseline, height) = extents(parts);
        check_size(cols, height)?;
        let mut rows = Vec::with_capacity(height);
        for y in 0..height {
            let mut row = String::new();
            for (delimiter, part) in delimiters.iter().zip(parts) {
                row.extend(delimiter.glyph(y, height));
                let value = part.row_at(y, baseline);
                row.push_str(value);
                spaces(&mut row, part.width.saturating_sub(width(value)));
            }
            row.extend(delimiters.last().unwrap().glyph(y, height));
            rows.push(row);
        }
        Ok(Self {
            rows,
            width: cols,
            baseline,
        })
    }

    fn sized_delimiter(delimiter: Delimiter, height: usize) -> MathResult<Self> {
        if delimiter.0.is_none() {
            return Self::text(String::new());
        }
        check_size(delimiter.width(), height)?;
        let rows = (0..height)
            .map(|y| delimiter.glyph(y, height).into_iter().collect())
            .collect();
        Ok(Self {
            rows,
            width: delimiter.width(),
            baseline: (height - 1) / 2,
        })
    }

    fn framed(self) -> MathResult<Self> {
        let cols = self.width + 4;
        let height = self.rows.len() + 2;
        check_size(cols, height)?;
        let mut rows = Vec::with_capacity(height);
        rows.push(format!("┌{}┐", "─".repeat(cols - 2)));
        for value in &self.rows {
            let mut row = format!("│ {value}");
            spaces(&mut row, self.width.saturating_sub(width(value)));
            row.push_str(" │");
            rows.push(row);
        }
        rows.push(format!("└{}┘", "─".repeat(cols - 2)));
        Ok(Self {
            rows,
            width: cols,
            baseline: self.baseline + 1,
        })
    }

    fn radical(self) -> MathResult<Self> {
        let cols = self.width + 2;
        let height = self.rows.len() + 1;
        check_size(cols, height)?;
        let mut rows = Vec::with_capacity(height);
        rows.push(format!(" ╭{}", "─".repeat(self.width)));
        for (i, value) in self.rows.into_iter().enumerate() {
            let sign = if i + 2 == height { "√ " } else { " │" };
            rows.push(format!("{sign}{value}"));
        }
        Ok(Self {
            rows,
            width: cols,
            baseline: self.baseline + 1,
        })
    }

    fn stack(self, upper: Option<Self>, lower: Option<Self>) -> MathResult<Self> {
        self.stack_aligned(upper, lower, Align::Center)
    }

    fn stack_aligned(
        self,
        upper: Option<Self>,
        lower: Option<Self>,
        align: Align,
    ) -> MathResult<Self> {
        let baseline = self.baseline + upper.as_ref().map_or(0, |grid| grid.rows.len());
        let grids: Vec<_> = upper.into_iter().chain([self]).chain(lower).collect();
        Self::vertical(&grids, 0, baseline, align)
    }
}

fn fraction(numerator: Grid, denominator: Grid, bar: bool) -> MathResult<Grid> {
    let baseline = numerator.rows.len();
    let cols = numerator.width.max(denominator.width);
    if bar {
        let cols = cols + 2;
        check_size(cols, baseline + 1 + denominator.rows.len())?;
        Grid::vertical(
            &[numerator, Grid::text("─".repeat(cols))?, denominator],
            cols,
            baseline,
            Align::Center,
        )
    } else {
        check_size(cols + 2, baseline + denominator.rows.len())?;
        let grid = Grid::vertical(&[numerator, denominator], cols, baseline - 1, Align::Center)?;
        Grid::delimited(&[grid], &[Delimiter::visible('('), Delimiter::visible(')')])
    }
}

fn accented(base: Grid, accent: Accent) -> MathResult<Grid> {
    let (above, brace) = match accent {
        Accent::Combining(mark) => {
            if base.rows.len() == 1 && base.width <= 1 {
                return Ok(Grid {
                    rows: base.rows.iter().map(|row| with_mark(row, mark)).collect(),
                    ..base
                });
            }
            let cols = base.width.max(1);
            let top = match mark {
                '\u{0302}' => "^".into(),
                '\u{0303}' => "~".into(),
                '\u{20d7}' => format!("{}→", "─".repeat(cols - 1)),
                '\u{0305}' => "─".repeat(cols),
                '\u{0307}' => "·".into(),
                '\u{0308}' => "··".into(),
                _ => {
                    return Ok(Grid {
                        rows: base.rows.iter().map(|row| with_mark(row, mark)).collect(),
                        ..base
                    });
                }
            };
            let line = Grid::text(top)?;
            return base.stack(Some(line), None);
        }
        Accent::Line(above) => (above, false),
        Accent::Brace(above) => (above, true),
    };
    let cols = base.width.max(1);
    check_size(cols, base.rows.len() + 1)?;
    let line = if brace {
        let (small, left, center, right) = if above {
            ('⏞', '╭', '┴', '╮')
        } else {
            ('⏟', '╰', '┬', '╯')
        };
        if cols < 3 {
            small.to_string()
        } else {
            let half = (cols - 3) / 2;
            format!(
                "{left}{}{center}{}{right}",
                "─".repeat(half),
                "─".repeat(cols - 3 - half)
            )
        }
    } else {
        "─".repeat(cols)
    };
    let line = Grid::text(line)?;
    if above {
        base.stack(Some(line), None)
    } else {
        base.stack(None, Some(line))
    }
}

struct TableColumns {
    widths: Vec<usize>,
    starts: Vec<usize>,
    rules: Vec<usize>,
    boundary_rules: Vec<std::ops::Range<usize>>,
    width: usize,
}

impl TableColumns {
    fn new(environment: &Environment, rows: &[TableRow<Grid>]) -> MathResult<Self> {
        let mut widths = match environment {
            Environment::Array { alignment, .. } => vec![0; alignment.len()],
            _ => Vec::new(),
        };
        for row in rows {
            if let TableRow::Cells(cells) = row {
                widths.resize(widths.len().max(cells.len()), 0);
                for (col, cell) in cells.iter().enumerate() {
                    widths[col] = widths[col].max(cell.width);
                }
            }
        }
        let mut starts = Vec::new();
        let mut rules = Vec::new();
        let mut boundary_rules = Vec::with_capacity(widths.len() + 1);
        let mut x = 0;
        let has_cols = !widths.is_empty();
        for col in 0..=widths.len() {
            let interior = col > 0 && col < widths.len();
            let count = environment.column_rules().get(col).copied().unwrap_or(0);
            let aligned_pair =
                matches!(environment, Environment::Aligned) && interior && col % 2 == 1 && count == 0;
            let before = usize::from(interior || (has_cols && col == widths.len() && count > 0));
            let after = if aligned_pair {
                0
            } else {
                usize::from(interior || (has_cols && col == 0 && count > 0))
            };
            x += before;
            check_size(x + count + after, 1)?;
            let rule_start = x;
            rules.extend(x..x + count);
            boundary_rules.push(rule_start..rule_start + count);
            x += count + after;
            if let Some(cols) = widths.get(col) {
                starts.push(x);
                x += cols;
            }
        }
        Ok(Self {
            widths,
            starts,
            rules,
            boundary_rules,
            width: x,
        })
    }

    fn push_gap(&self, line: &mut String, from: usize, to: usize) {
        let mut x = from;
        for &rule in self.rules.iter().filter(|&&col| from <= col && col < to) {
            spaces(line, rule - x);
            line.push('│');
            x = rule + 1;
        }
        spaces(line, to - x);
    }

    fn rule(
        &self,
        range: Option<(usize, usize)>,
        has_above: bool,
        has_below: bool,
    ) -> MathResult<String> {
        let (from, to) = if let Some((first, last)) = range {
            match (self.starts.get(first - 1), self.starts.get(last - 1)) {
                (Some(&start_first), Some(&start_last)) => {
                    let left_rule = &self.boundary_rules[first - 1];
                    let right_rule = &self.boundary_rules[last];
                    let from = if !left_rule.is_empty() {
                        left_rule.end - 1
                    } else {
                        start_first
                    };
                    let to = if !right_rule.is_empty() {
                        right_rule.start + 1
                    } else {
                        start_last + self.widths[last - 1]
                    };
                    (from, to)
                }
                _ => return Err("\\cline extends beyond the table".into()),
            }
        } else {
            (0, self.width)
        };
        Ok((0..self.width)
            .map(|x| {
                let in_h = (from..to).contains(&x);
                let has_v = self.rules.contains(&x);
                match (in_h, has_v) {
                    (false, false) => ' ',
                    (false, true) => '│',
                    (true, false) => '─',
                    (true, true) => {
                        let left = x > from;
                        let right = x + 1 < to;
                        match (has_above, has_below, left, right) {
                            (true, true, true, true) => '┼',
                            (true, true, false, true) => '├',
                            (true, true, true, false) => '┤',
                            (false, true, true, true) => '┬',
                            (true, false, true, true) => '┴',
                            (false, true, false, true) => '┌',
                            (false, true, true, false) => '┐',
                            (true, false, false, true) => '└',
                            (true, false, true, false) => '┘',
                            (false, false, _, _) => '─',
                            _ => '│',
                        }
                    }
                }
            })
            .collect())
    }
}

fn table_geometry(
    environment: &Environment,
    rows: &[TableRow<Expr>],
    font: Font,
) -> MathResult<Grid> {
    let rows = rows
        .iter()
        .map(|row| {
            Ok(match row {
                TableRow::Cells(cells) => TableRow::Cells(
                    cells
                        .iter()
                        .map(|cell| geometry(cell, font))
                        .collect::<MathResult<_>>()?,
                ),
                TableRow::Rule(range) => TableRow::Rule(*range),
            })
        })
        .collect::<MathResult<Vec<_>>>()?;
    let columns = TableColumns::new(environment, &rows)?;
    let delimiters = environment.delimiters();
    let breathe = matches!(
        environment,
        Environment::Aligned
            | Environment::Gathered
            | Environment::Multline
            | Environment::Cases { .. }
    );
    let row_heights: Vec<usize> = rows
        .iter()
        .map(|row| match row {
            TableRow::Cells(grids) => extents(grids).1,
            TableRow::Rule(_) => 1,
        })
        .collect();
    let spacer_before = |row: usize| -> bool {
        breathe
            && row > 0
            && matches!(rows[row - 1], TableRow::Cells(_))
            && matches!(rows[row], TableRow::Cells(_))
            && (row_heights[row - 1] > 1 || row_heights[row] > 1)
    };
    let spacers = (0..rows.len()).filter(|&row| spacer_before(row)).count();
    let height = (row_heights.iter().sum::<usize>() + spacers).max(1);
    check_size(
        columns.width + delimiters.iter().map(|delim| delim.width()).sum::<usize>(),
        height,
    )?;

    let mut output = Vec::with_capacity(height);
    for (row, value) in rows.iter().enumerate() {
        if spacer_before(row) {
            output.push(String::new());
        }
        match value {
            TableRow::Cells(cells) => {
                let (baseline, height) = extents(cells);
                for y in 0..height {
                    let mut line = String::new();
                    let mut x = 0;
                    for (col, (&start, &cols)) in
                        columns.starts.iter().zip(&columns.widths).enumerate()
                    {
                        columns.push_gap(&mut line, x, start);
                        let (value, cell_width) = cells
                            .get(col)
                            .map_or(("", 0), |cell| (cell.row_at(y, baseline), cell.width));
                        aligned(
                            &mut line,
                            value,
                            cell_width,
                            cols,
                            environment.alignment(col, row, rows.len()),
                        );
                        x = start + cols;
                    }
                    columns.push_gap(&mut line, x, columns.width);
                    output.push(line);
                }
            }
            TableRow::Rule(range) => {
                let has_above = row > 0;
                let has_below = row + 1 < rows.len();
                output.push(columns.rule(*range, has_above, has_below)?);
            }
        }
    }
    if output.is_empty() {
        output.push(String::new());
    }
    let grid = Grid {
        rows: output,
        width: columns.width,
        baseline: (height - 1) / 2,
    };
    if delimiters.iter().any(|delim| delim.0.is_some()) {
        Grid::delimited(&[grid], &delimiters)
    } else {
        Ok(grid)
    }
}

fn script_geometry(expr: &Expr, scripts: &Scripts, font: Font) -> MathResult<Grid> {
    let mut upper = scripts
        .upper
        .as_ref()
        .map(|expr| geometry(expr, font))
        .transpose()?;
    let mut lower = scripts
        .lower
        .as_ref()
        .map(|expr| geometry(expr, font))
        .transpose()?;
    let mut base = if let Expr::Accented(accent @ Accent::Brace(above), body) = expr {
        let base = accented(geometry(body, font)?, *accent)?;
        if *above {
            base.stack(upper.take(), None)?
        } else {
            base.stack(None, lower.take())?
        }
    } else {
        geometry(expr, font)?
    };
    if !scripts.primes.is_empty() {
        let primes = Grid::text(scripts.primes.clone())?;
        if base.rows.len() == 1 {
            base = Grid::horizontal(&[base, primes])?;
        } else {
            upper = Some(match upper {
                Some(upper) => Grid::horizontal(&[primes, upper])?,
                None => primes,
            });
        }
    }
    if upper.is_none() && lower.is_none() {
        return Ok(base);
    }
    if scripts.limits {
        return base.stack(upper, lower);
    }
    if base.rows.len() == 1 && expr.operator().is_none() {
        match (&upper, &lower) {
            (Some(u), None) if u.rows.len() == 1 => {
                let text = u.rows[0].trim_end();
                if text.is_empty() {
                    return Ok(base);
                }
                let suffix = Grid::text(inline_script_suffix(text, true))?;
                return Grid::horizontal(&[base, suffix]);
            }
            (None, Some(l)) if l.rows.len() == 1 => {
                let text = l.rows[0].trim_end();
                if text.is_empty() {
                    return Ok(base);
                }
                let suffix = Grid::text(inline_script_suffix(text, false))?;
                return Grid::horizontal(&[base, suffix]);
            }
            (Some(u), Some(l)) if u.rows.len() == 1 && l.rows.len() == 1 => {
                let u_text = u.rows[0].trim_end();
                let l_text = l.rows[0].trim_end();
                if let (Some(low_g), Some(up_g)) =
                    (script_glyph(l_text, false), script_glyph(u_text, true))
                {
                    let suffix = Grid::text(format!("{low_g}{up_g}"))?;
                    return Grid::horizontal(&[base, suffix]);
                }
            }
            _ => {}
        }
    }
    let side = Grid::text(String::new())?.stack_aligned(upper, lower, Align::Left)?;
    Grid::horizontal(&[base, side])
}

fn geometry(expr: &Expr, font: Font) -> MathResult<Grid> {
    match expr {
        Expr::Empty => Grid::text(String::new()),
        Expr::Text(text) => Grid::text(alphabet(text, font)),
        Expr::List(items) => {
            let grids = items
                .iter()
                .map(|item| geometry(item, font))
                .collect::<MathResult<Vec<_>>>()?;
            Grid::horizontal(&grids)
        }
        Expr::Operator(body, _) => geometry(body, font),
        Expr::Styled(font, body) => geometry(body, *font),
        Expr::Fraction(a, b, bar) => fraction(geometry(a, font)?, geometry(b, font)?, *bar),
        Expr::Root(index, body) => {
            let body_grid = geometry(body, font)?;
            let index_grid = index
                .as_ref()
                .map(|index| geometry(index, font))
                .transpose()?;
            if body_grid.rows.len() == 1
                && index_grid.as_ref().is_none_or(|idx| idx.rows.len() == 1)
            {
                let prefix = if let Some(idx) = index_grid {
                    let text = idx.rows[0].trim_end();
                    script_glyph(text, true).unwrap_or_else(|| format!("[{text}]"))
                } else {
                    String::new()
                };
                let body_text = body_grid.rows[0].trim_end();
                let rendered = if is_simple_radicand(body_text) {
                    format!("{prefix}√{body_text}")
                } else {
                    format!("{prefix}√({body_text})")
                };
                return Grid::text(rendered);
            }
            let mut radical = body_grid.radical()?;
            if let Some(mut index) = index_grid {
                if index.rows.len() == 1
                    && let Some(glyphs) = script_glyph(index.rows[0].trim_end(), true)
                {
                    index = Grid::text(glyphs)?;
                }
                let baseline = radical.baseline + index.baseline.saturating_sub(1);
                radical.baseline = 1;
                let mut combined = Grid::horizontal(&[index, radical])?;
                combined.baseline = baseline;
                Ok(combined)
            } else {
                Ok(radical)
            }
        }
        Expr::Boxed(body) => geometry(body, font)?.framed(),
        Expr::Scripts(base, scripts) => script_geometry(base, scripts, font),
        Expr::Table(environment, rows) => table_geometry(environment, rows, font),
        Expr::Delimited(delimiters, parts) => {
            let grids = parts
                .iter()
                .map(|part| geometry(part, font))
                .collect::<MathResult<Vec<_>>>()?;
            Grid::delimited(&grids, delimiters)
        }
        Expr::SizedDelimiter(delimiter, height) => Grid::sized_delimiter(*delimiter, *height),
        Expr::Annotated { base, label, above } => {
            let base = geometry(base, font)?;
            let label = geometry(label, font)?;
            if *above {
                base.stack(Some(label), None)
            } else {
                base.stack(None, Some(label))
            }
        }
        Expr::Accented(accent, body) => accented(geometry(body, font)?, *accent),
        Expr::Arrow(arrow, lower, upper) => {
            let upper = geometry(upper, font)?;
            let lower = lower
                .as_ref()
                .map(|lower| geometry(lower, font))
                .transpose()?;
            let cols = upper
                .width
                .max(lower.as_ref().map_or(0, |lower| lower.width))
                .max(1);
            check_size(
                cols,
                upper.rows.len() + lower.as_ref().map_or(0, |lower| lower.rows.len()) + 1,
            )?;
            let arrow = if *arrow == '←' {
                format!("←{}", "─".repeat(cols - 1))
            } else {
                format!("{}→", "─".repeat(cols - 1))
            };
            Grid::text(arrow)?.stack(Some(upper), lower)
        }
        Expr::Phantom(body, vertical) => {
            let body = geometry(body, font)?;
            if *vertical {
                Grid::blank(body.width, body.rows.len(), body.baseline)
            } else {
                Grid::blank(body.width, 1, 0)
            }
        }
    }
}

pub fn inline(input: &str) -> Option<String> {
    inline_rich(input).ok()
}

/// Render an equation on one line or return a syntax diagnostic.
pub fn inline_rich(input: &str) -> Result<String, String> {
    let expr = Parser::new(input)?.sequence(Stop::Input, 0)?;
    Ok(linear(&expr, Font::Roman))
}

pub fn display(input: &str, max_width: usize) -> Option<Vec<String>> {
    display_detailed(input, max_width).ok()
}

/// Render an equation within the layout budget. The first explicit tag is retained.
pub fn display_rich(input: &str) -> Result<DisplayMath, String> {
    render_display(input).map(|(math, _)| math)
}

pub fn display_detailed(input: &str, max_width: usize) -> Result<Vec<String>, String> {
    let (math, width) = render_display(input)?;
    if width > max_width {
        return Err(format!("too wide: need {width} cols, pane {max_width}"));
    }
    Ok(math.lines)
}

fn render_display(input: &str) -> MathResult<(DisplayMath, usize)> {
    let mut parser = Parser::new(input)?;
    let expr = parser.sequence(Stop::Input, 0)?;
    let grid = geometry(&expr, Font::Roman)?;
    let lines = grid
        .rows
        .into_iter()
        .map(|row| row.trim_end().into())
        .collect();
    Ok((
        DisplayMath {
            lines,
            tag: parser.tag,
            labels: parser.labels,
        },
        grid.width,
    ))
}
