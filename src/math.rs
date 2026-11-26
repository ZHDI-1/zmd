use crate::text::{subscript, superscript, width};

#[derive(Debug)]
enum Expr {
    Text(String),
    List(Vec<Expr>),
    Fraction(Box<Expr>, Box<Expr>),
    Root(Option<Box<Expr>>, Box<Expr>),
    Boxed(Box<Expr>),
    Scripts(Box<Expr>, Option<Box<Expr>>, Option<Box<Expr>>),
    Matrix(String, Vec<Vec<Expr>>),
}

struct Parser<'a> {
    input: &'a str,
    depth: usize,
}

impl<'a> Parser<'a> {
    fn new(input: &'a str) -> Self {
        Self { input, depth: 0 }
    }

    fn next(&mut self) -> Option<char> {
        let ch = self.input.chars().next()?;
        self.input = &self.input[ch.len_utf8()..];
        Some(ch)
    }

    fn trim(&mut self) {
        self.input = self.input.trim_start();
    }

    fn eat(&mut self, value: &str) -> bool {
        if let Some(rest) = self.input.strip_prefix(value) {
            self.input = rest;
            true
        } else {
            false
        }
    }

    fn sequence(&mut self, end: &[&str]) -> Option<Expr> {
        if self.depth >= 48 {
            return None;
        }
        self.depth += 1;
        let mut output = Vec::new();
        self.trim();
        while !self.input.is_empty() && !end.iter().any(|s| self.input.starts_with(s)) {
            let mut item = self.atom()?;
            let mut above = None;
            let mut below = None;
            self.trim();
            loop {
                if self.eat("^") {
                    above = Some(Box::new(self.atom()?));
                } else if self.eat("_") {
                    below = Some(Box::new(self.atom()?));
                } else if self.eat("'") {
                    let mut primes = "′".to_owned();
                    while self.eat("'") {
                        primes.push('′');
                    }
                    above = Some(Box::new(Expr::Text(primes)));
                } else {
                    break;
                }
                self.trim();
            }
            if above.is_some() || below.is_some() {
                item = Expr::Scripts(Box::new(item), above, below);
            }
            output.push(item);
        }
        self.depth -= 1;
        Some(Expr::List(output))
    }

    fn atom(&mut self) -> Option<Expr> {
        self.trim();
        match self.next()? {
            '{' => {
                let item = self.sequence(&["}"])?;
                self.eat("}").then_some(item)
            }
            '}' | '&' | '^' | '_' => None,
            '\\' => {
                self.depth += 1;
                if self.depth >= 48 {
                    return None;
                }
                let result = self.command();
                self.depth -= 1;
                result
            }
            '-' => Some(Expr::Text("−".into())),
            ch => Some(Expr::Text(ch.to_string())),
        }
    }

    fn group_text(&mut self) -> Option<&'a str> {
        self.trim();
        if !self.eat("{") {
            return None;
        }
        let mut level = 1;
        let mut escaped = false;
        for (i, c) in self.input.char_indices() {
            match c {
                '{' if !escaped => level += 1,
                '}' if !escaped => level -= 1,
                _ => (),
            }
            if level == 0 {
                let (text, rest) = self.input.split_at(i);
                self.input = &rest[1..];
                return Some(text);
            }
            escaped = c == '\\' && !escaped;
        }
        None
    }

    fn command(&mut self) -> Option<Expr> {
        let end = self
            .input
            .bytes()
            .take_while(u8::is_ascii_alphabetic)
            .count();
        let name = if end == 0 {
            let start = self.input;
            let ch = self.next()?;
            &start[..ch.len_utf8()]
        } else {
            let (name, rest) = self.input.split_at(end);
            self.input = rest;
            name
        };
        match name {
            "frac" | "tfrac" | "dfrac" => Some(Expr::Fraction(
                Box::new(self.atom()?),
                Box::new(self.atom()?),
            )),
            "sqrt" => {
                self.trim();
                let index = if self.eat("[") {
                    let index = self.sequence(&["]"])?;
                    if !self.eat("]") {
                        return None;
                    }
                    Some(Box::new(index))
                } else {
                    None
                };
                Some(Expr::Root(index, Box::new(self.atom()?)))
            }
            "boxed" => Some(Expr::Boxed(Box::new(self.atom()?))),
            "text" | "operatorname" | "mathrm" | "mathbf" | "mathit" | "mathsf" | "mathtt" => {
                let text = self.group_text()?;
                Some(Expr::Text(text.replace("\\ ", " ")))
            }
            "mathbb" | "mathcal" | "mathscr" | "mathfrak" => {
                let value = linear(&self.atom()?);
                Some(Expr::Text(alphabet(&value, name)))
            }
            "begin" => {
                let name = self.group_text()?;
                self.matrix(name)
            }
            "left" | "right" | "big" | "Big" | "bigg" | "Bigg" | "bigl" | "bigr" | "Bigl"
            | "Bigr" => {
                self.trim();
                if self.eat(".") {
                    Some(Expr::Text(String::new()))
                } else {
                    self.atom()
                }
            }
            "overline" | "bar" | "hat" | "widehat" | "tilde" | "widetilde" | "vec" | "dot"
            | "ddot" => {
                let mark = match name {
                    "overline" | "bar" => '\u{0305}',
                    "hat" | "widehat" => '\u{0302}',
                    "tilde" | "widetilde" => '\u{0303}',
                    "vec" => '\u{20d7}',
                    "dot" => '\u{0307}',
                    _ => '\u{0308}',
                };
                Some(Expr::Text(
                    linear(&self.atom()?)
                        .chars()
                        .flat_map(|c| [c, mark])
                        .collect(),
                ))
            }
            _ => symbol(name).map(|value| Expr::Text(value.into())),
        }
    }

    fn matrix(&mut self, name: &str) -> Option<Expr> {
        if !matches!(
            name,
            "matrix"
                | "smallmatrix"
                | "pmatrix"
                | "bmatrix"
                | "Bmatrix"
                | "vmatrix"
                | "Vmatrix"
                | "aligned"
                | "gathered"
                | "cases"
                | "array"
        ) {
            return None;
        }
        if name == "array" {
            self.group_text()?;
        }
        let mut rows = Vec::new();
        let mut row = Vec::new();
        loop {
            if self.input.is_empty() || rows.len() > 200 || row.len() > 100 {
                return None;
            }
            row.push(self.sequence(&["&", "\\\\", "\\end"])?);
            if self.eat("&") {
                continue;
            }
            rows.push(std::mem::take(&mut row));
            if self.eat("\\\\") {
                continue;
            }
            if self.eat("\\end") && self.group_text()? == name {
                return Some(Expr::Matrix(name.into(), rows));
            }
            return None;
        }
    }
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
        "sum" => "∑",
        "prod" => "∏",
        "int" => "∫",
        "iint" => "∬",
        "oint" => "∮",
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
        "setminus" => "∖",
        "to" | "rightarrow" => "→",
        "leftarrow" | "gets" => "←",
        "Rightarrow" | "implies" => "⇒",
        "Leftarrow" => "⇐",
        "leftrightarrow" => "↔",
        "Leftrightarrow" | "iff" => "⇔",
        "mapsto" => "↦",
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
        "log" => "log",
        "ln" => "ln",
        "exp" => "exp",
        "lim" => "lim",
        "sin" => "sin",
        "cos" => "cos",
        "tan" => "tan",
        "min" => "min",
        "max" => "max",
        "det" => "det",
        "gcd" => "gcd",
        "ell" => "ℓ",
        "hbar" => "ℏ",
        "Re" => "ℜ",
        "Im" => "ℑ",
        "angle" => "∠",
        "degree" => "°",
        "," | ":" | ";" | " " | "enspace" => " ",
        "quad" => "  ",
        "qquad" => "    ",
        "!" | "displaystyle" | "textstyle" => "",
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

fn alphabet(value: &str, style: &str) -> String {
    let (upper, lower, digits, exceptions) = match style {
        "mathbb" => (0x1d538, 0x1d552, 0x1d7d8, "CℂHℍNℕPℙQℚRℝZℤ"),
        "mathfrak" => (0x1d504, 0x1d51e, 0, "CℭHℌIℑRℜZℨ"),
        _ => (0x1d49c, 0x1d4b6, 0, "BℬEℰFℱHℋIℐLℒMℳRℛeℯgℊoℴ"),
    };
    value
        .chars()
        .map(|c| {
            let mut map = exceptions.chars();
            while let (Some(base), Some(glyph)) = (map.next(), map.next()) {
                if base == c {
                    return glyph;
                }
            }
            let code = match c {
                'A'..='Z' => upper + c as u32 - 'A' as u32,
                'a'..='z' => lower + c as u32 - 'a' as u32,
                '0'..='9' if digits > 0 => digits + c as u32 - '0' as u32,
                _ => return c,
            };
            char::from_u32(code).unwrap_or(c)
        })
        .collect()
}

fn expression(input: &str) -> Option<Expr> {
    if input.len() > 16_384 {
        return None;
    }
    let mut parser = Parser::new(input);
    parser.sequence(&[])
}

pub fn inline(input: &str) -> Option<String> {
    expression(input).map(|expr| linear(&expr))
}

fn linear(expr: &Expr) -> String {
    match expr {
        Expr::Text(text) => text.clone(),
        Expr::List(items) => items.iter().map(linear).collect(),
        Expr::Fraction(a, b) => {
            let (a, b) = (linear(a), linear(b));
            match (superscript(&a), subscript(&b)) {
                (Some(a), Some(b)) => format!("{a}⁄{b}"),
                _ => format!("({a})⁄({b})"),
            }
        }
        Expr::Root(index, value) => {
            let index = index.as_ref().map_or(String::new(), |index| {
                let text = linear(index);
                superscript(&text).unwrap_or(text)
            });
            let value = linear(value);
            if width(&value) <= 1 {
                format!("{index}√{value}")
            } else {
                format!("{index}√({value})")
            }
        }
        Expr::Boxed(value) => format!("⟦{}⟧", linear(value)),
        Expr::Scripts(base, above, below) => {
            let mut text = linear(base);
            for (item, high) in [(above, true), (below, false)] {
                if let Some(item) = item {
                    let item = linear(item);
                    if let Some(unicode) = if high {
                        superscript(&item)
                    } else {
                        subscript(&item)
                    } {
                        text.push_str(&unicode);
                    } else if high && item.chars().all(|c| c == '′') {
                        text.push_str(&item);
                    } else {
                        text.push_str(&format!("{}{{{item}}}", if high { '^' } else { '_' }));
                    }
                }
            }
            text
        }
        Expr::Matrix(_, rows) => {
            let rows: Vec<_> = rows
                .iter()
                .map(|row| row.iter().map(linear).collect::<Vec<_>>().join(", "))
                .collect();
            format!("[{}]", rows.join("; "))
        }
    }
}

#[derive(Clone)]
struct Grid {
    rows: Vec<String>,
    width: usize,
    baseline: usize,
}

impl Grid {
    fn text(text: String) -> Self {
        Self {
            width: width(&text),
            rows: vec![text],
            baseline: 0,
        }
    }

    fn horizontal(grids: &[Self], gap: usize) -> Self {
        let baseline = grids.iter().map(|g| g.baseline).max().unwrap_or(0);
        let descenders = grids
            .iter()
            .map(|g| g.rows.len() - g.baseline - 1)
            .max()
            .unwrap_or(0);
        let rows: Vec<_> = (0..=baseline + descenders)
            .map(|y| {
                let pieces: Vec<_> = grids
                    .iter()
                    .map(|g| {
                        let row = y
                            .checked_sub(baseline - g.baseline)
                            .and_then(|i| g.rows.get(i));
                        let row = row.map_or("", String::as_str);
                        format!("{row}{}", " ".repeat(g.width.saturating_sub(width(row))))
                    })
                    .collect();
                pieces.join(&" ".repeat(gap))
            })
            .collect();
        let width =
            grids.iter().map(|g| g.width).sum::<usize>() + gap * grids.len().saturating_sub(1);
        Self {
            rows,
            width,
            baseline,
        }
    }

    fn surround(self, left: [char; 3], right: [char; 3]) -> Self {
        let len = self.rows.len();
        let rows = self
            .rows
            .into_iter()
            .enumerate()
            .map(|(idx, row)| {
                let style = if len == 1 {
                    1
                } else if idx == 0 {
                    0
                } else if idx == len - 1 {
                    2
                } else {
                    1
                };
                format!(
                    "{}{row}{}{}",
                    left[style],
                    " ".repeat(self.width.saturating_sub(width(&row))),
                    right[style]
                )
            })
            .collect();
        Self {
            rows,
            width: self.width + 2,
            baseline: self.baseline,
        }
    }
}

fn centered(row: &str, line_width: usize) -> String {
    let padding = line_width.saturating_sub(width(row));
    format!(
        "{}{row}{}",
        " ".repeat(padding / 2),
        " ".repeat(padding - padding / 2)
    )
}

fn geometry(expr: &Expr) -> Grid {
    match expr {
        Expr::Text(text) => Grid::text(text.clone()),
        Expr::List(items) => Grid::horizontal(&items.iter().map(geometry).collect::<Vec<_>>(), 0),
        Expr::Fraction(num, den) => {
            let (a, b) = (geometry(num), geometry(den));
            let width = a.width.max(b.width) + 2;
            let baseline = a.rows.len();
            let rows = a
                .rows
                .iter()
                .map(|row| centered(row, width))
                .chain(std::iter::once("─".repeat(width)))
                .chain(b.rows.iter().map(|row| centered(row, width)))
                .collect();
            Grid {
                rows,
                width,
                baseline,
            }
        }
        Expr::Root(index, inner) => {
            let inner = geometry(inner);
            let index = index.as_ref().map_or(String::new(), |value| linear(value));
            let index = superscript(&index).unwrap_or(index);
            let indent = width(&index);
            let mut rows = vec![format!(
                "{}╭{}",
                " ".repeat(indent + 1),
                "─".repeat(inner.width)
            )];
            for (i, row) in inner.rows.iter().enumerate() {
                rows.push(format!(
                    "{}{}{row}",
                    if i == 0 {
                        index.clone()
                    } else {
                        " ".repeat(indent)
                    },
                    if i == inner.rows.len() - 1 {
                        "√ "
                    } else {
                        " │"
                    }
                ));
            }
            Grid {
                rows,
                width: inner.width + indent + 2,
                baseline: inner.baseline + 1,
            }
        }
        Expr::Boxed(inner) => {
            let inner = geometry(inner);
            let mut rows = vec![format!("┌{}┐", "─".repeat(inner.width + 2))];
            rows.extend(inner.rows.iter().map(|row| {
                format!(
                    "│ {row}{} │",
                    " ".repeat(inner.width.saturating_sub(width(row)))
                )
            }));
            rows.push(format!("└{}┘", "─".repeat(inner.width + 2)));
            Grid {
                rows,
                width: inner.width + 4,
                baseline: inner.baseline + 1,
            }
        }
        Expr::Scripts(base, above, below) => {
            let base = geometry(base);
            let upper = above.as_ref().map(|x| geometry(x));
            let lower = below.as_ref().map(|x| geometry(x));
            let baseline = upper.as_ref().map_or(0, |g| g.rows.len());
            let width = upper
                .as_ref()
                .map_or(0, |g| g.width)
                .max(lower.as_ref().map_or(0, |g| g.width));
            let rows = upper
                .into_iter()
                .flat_map(|g| g.rows)
                .chain(std::iter::once(String::new()))
                .chain(lower.into_iter().flat_map(|g| g.rows))
                .collect();
            Grid::horizontal(
                &[
                    base,
                    Grid {
                        rows,
                        width,
                        baseline,
                    },
                ],
                0,
            )
        }
        Expr::Matrix(name, matrix) => {
            let cells: Vec<Vec<Grid>> = matrix
                .iter()
                .map(|row| row.iter().map(geometry).collect())
                .collect();
            let columns = cells.iter().map(Vec::len).max().unwrap_or(0);
            let widths: Vec<_> = (0..columns)
                .map(|col| {
                    cells
                        .iter()
                        .filter_map(|row| row.get(col))
                        .map(|g| g.width)
                        .max()
                        .unwrap_or(0)
                })
                .collect();
            let rows: Vec<_> = cells
                .into_iter()
                .flat_map(|mut row| {
                    row.resize_with(columns, || Grid::text(String::new()));
                    for (col, (cell, &limit)) in row.iter_mut().zip(&widths).enumerate() {
                        for line in &mut cell.rows {
                            if name == "aligned" {
                                let pad = " ".repeat(limit.saturating_sub(width(line)));
                                *line = if col % 2 == 0 {
                                    format!("{pad}{line}")
                                } else {
                                    format!("{line}{pad}")
                                };
                            } else {
                                *line = centered(line, limit);
                            }
                        }
                        cell.width = limit;
                    }
                    Grid::horizontal(&row, 2).rows
                })
                .collect();
            let grid = Grid {
                width: widths.iter().sum::<usize>() + columns.saturating_sub(1) * 2,
                baseline: rows.len().saturating_sub(1) / 2,
                rows,
            };
            match name.as_str() {
                "pmatrix" => grid.surround(['⎛', '⎜', '⎝'], ['⎞', '⎟', '⎠']),
                "bmatrix" => grid.surround(['⎡', '⎢', '⎣'], ['⎤', '⎥', '⎦']),
                "Bmatrix" => grid.surround(['⎧', '⎨', '⎩'], ['⎫', '⎬', '⎭']),
                "vmatrix" => grid.surround(['│'; 3], ['│'; 3]),
                "Vmatrix" => grid.surround(['║'; 3], ['║'; 3]),
                "cases" => grid.surround(['⎧', '⎨', '⎩'], [' '; 3]),
                _ => grid,
            }
        }
    }
}

pub fn display(input: &str, max_width: usize) -> Option<Vec<String>> {
    let grid = geometry(&expression(input)?);
    (grid.width <= max_width && grid.rows.len() <= 400).then(|| {
        grid.rows
            .into_iter()
            .map(|row| row.trim_end().into())
            .collect()
    })
}
