use zmd::math::{DisplayMath, display, display_detailed, display_rich, inline, inline_rich};
use zmd::text::width;

fn rows(input: &str) -> Vec<String> {
    display_rich(input)
        .unwrap_or_else(|err| panic!("{input:?}: {err}"))
        .lines
}

fn assert_inline(input: &str, expected: &str) {
    assert_eq!(inline_rich(input).as_deref(), Ok(expected), "{input:?}");
    assert_eq!(inline(input).as_deref(), Some(expected), "{input:?}");
}

fn assert_rows(input: &str, expected: &[&str]) {
    assert_eq!(rows(input), expected, "{input:?}");
}

fn assert_syntax_error(input: &str, reason: &str) {
    assert_eq!(
        inline_rich(input).as_deref(),
        Err(&reason.to_owned()),
        "{input:?}"
    );
    assert_eq!(display_rich(input), Err(reason.to_owned()), "{input:?}");
    assert_eq!(inline(input), None, "{input:?}");
    assert_eq!(display(input, 240), None, "{input:?}");
}

#[test]
fn existing_math_and_width_limited_entry_points() {
    assert_inline(r"\mathbb{R}+\mathcal{A}+\alpha_i^2", "ℝ + 𝒜 + α²ᵢ");
    assert_inline(r"\frac12 + \sqrt[3]{x}", "¹⁄₂ + ³√x");
    for fraction in [r"\frac{1}{2}", r"\tfrac{1}{2}", r"\dfrac{1}{2}"] {
        assert_rows(fraction, &[" 1", "───", " 2"]);
        assert_eq!(display(fraction, 3).unwrap(), rows(fraction));
        assert_eq!(display(fraction, 2), None);
        assert_eq!(
            display_detailed(fraction, 2).unwrap_err(),
            "too wide: need 3 cols, pane 2"
        );
    }
    let grid = rows(r"\boxed{\frac{1+\sqrt{x}}{2}} = \frac{a}{b}");
    assert!(grid[0].starts_with('┌'));
    assert!(grid.iter().any(|line| line.contains('√')));
    assert!(
        grid.iter()
            .any(|line| line.contains('=') && line.contains('─'))
    );
    assert!(
        grid.iter()
            .any(|line| line.contains('2') && line.contains('b'))
    );

    let grid = rows(r"\frac{1}{2}+\sqrt[3]{x^2}=\boxed{\mathbb{R}}");
    for symbol in ['√', '³', '┌', 'ℝ'] {
        assert!(grid.iter().any(|line| line.contains(symbol)));
    }
    assert_inline("", "");
    assert_rows("", &[""]);
}

#[test]
fn lexer_discards_comments_and_keeps_escapes() {
    assert_inline(r"\frac12 % paper note", "¹⁄₂");
    assert_inline("\\frac% invalid syntax } \\unknown\n1%ignore\r\n2", "¹⁄₂");
    assert_inline("a% discard \\unknown & }\rb", "ab");
    assert_inline(r"50\%+\&\$\_\#\{\}", "50% + &$_#{}");
    assert_inline("\\text{ab% swallowed }\ncd\\%}", "abcd%");
    assert_rows(
        "\\begin{matrix}1 % \\end{matrix}\n &2\\\\ % note\n3&4\\end{matrix}",
        &["1  2", "3  4"],
    );
}

#[test]
fn alignment_environments_share_column_boundaries() {
    for env in ["aligned", "align", "align*", "split"] {
        let input = format!(r"\begin{{{env}}}x&=123&u&=1\\long&=2&uvw&=9\end{{{env}}}");
        let grid = rows(&input);
        assert_eq!(
            grid,
            ["   x = 123    u = 1", "long = 2    uvw = 9"],
            "{env}"
        );
        for line in &grid {
            assert_eq!(
                line.match_indices('=').map(|(i, _)| i).collect::<Vec<_>>(),
                [5, 16]
            );
        }
    }
    assert_rows(r"\begin{split}x&=1\\&=2\end{split}", &["x = 1", "  = 2"]);
    for env in ["gathered", "gather", "gather*"] {
        let input = format!(r"\begin{{{env}}}x=1\\xyz=2\end{{{env}}}");
        assert_rows(&input, &[" x = 1", "xyz = 2"]);
    }
    for env in ["equation", "equation*"] {
        let input = format!(r"\begin{{{env}}}[x]=1\end{{{env}}}");
        assert_rows(&input, &["[x] = 1"]);
    }
    for env in ["multline", "multline*"] {
        let input = format!(r"\begin{{{env}}}x=1\\xyz=2\\y=3\end{{{env}}}");
        assert_rows(&input, &["x = 1", "xyz = 2", "  y = 3"]);
    }
}

#[test]
fn positioning_and_spacing_arguments_do_not_render() {
    for pos in ["t", "b", "c"] {
        let input = format!(r"\begin{{aligned}}[{pos}]x&=1\\[4pt]y&=2\\*[2ex]z&=3\end{{aligned}}");
        assert_rows(&input, &["x = 1", "y = 2", "z = 3"]);
        assert_inline(&input, "[x, = 1; y, = 2; z, = 3]");
    }
    assert_rows(r"\begin{array}[t]{c}x\\[4pt]\end{array}", &["x"]);
    assert_rows(r"\begin{matrix}x\\\\y\end{matrix}", &["x", "", "y"]);
}

#[test]
fn arrays_apply_alignment_rules_and_horizontal_separators() {
    assert_rows(
        r"\begin{array}{r|l|c}1&999&s\\125&2&abcd\end{array}",
        &["  1 │ 999 │  s", "125 │ 2   │ abcd"],
    );
    assert_rows(
        r"\begin{array}{r\|l}1&999\\125&2\end{array}",
        &["  1 │ 999", "125 │ 2"],
    );
    assert_rows(r"\begin{array}{|r||l|}a&b\end{array}", &["│ a ││ b │"]);
    assert_rows(
        r"\begin{array}{r|l}\hline a&b\\\hline c&d\\\cline{2-2}\end{array}",
        &["──┬──", "a │ b", "──┼──", "c │ d", "  └──"],
    );
    assert_rows(r"\begin{matrix}a\\\hline b\end{matrix}", &["a", "─", "b"]);
    assert_inline(r"\begin{matrix}a\\\hline b\end{matrix}", "[a; b]");
    assert_rows(
        r"\begin{array}{r|l}\frac{a}{b}&c\\long&d\end{array}",
        &["  a  │", " ─── │ c", "  b  │", "long │ d"],
    );
}

#[test]
fn matrix_delimiter_intent_survives_both_layouts() {
    for (env, display, inline) in [
        ("matrix", "a  b", "[a, b]"),
        ("smallmatrix", "a  b", "[a, b]"),
        ("pmatrix", "(a  b)", "(a, b)"),
        ("bmatrix", "[a  b]", "[a, b]"),
        ("Bmatrix", "{a  b}", "{a, b}"),
        ("vmatrix", "|a  b|", "|a, b|"),
        ("Vmatrix", "‖a  b‖", "‖a, b‖"),
        ("cases", "{a  b", "{a, b}"),
        ("dcases", "{a  b", "{a, b}"),
        ("rcases", "a  b}", "{a, b}"),
    ] {
        let input = format!(r"\begin{{{env}}}a&b\end{{{env}}}");
        assert_inline(&input, inline);
        assert_rows(&input, &[display]);
    }
    assert_rows(
        r"\begin{pmatrix}a&b\\c&d\end{pmatrix}",
        &["⎛a  b⎞", "⎝c  d⎠"],
    );
    assert_rows(
        r"\begin{bmatrix}a&b\\c&d\end{bmatrix}",
        &["⎡a  b⎤", "⎣c  d⎦"],
    );
    assert_rows(r"\begin{vmatrix}a\\b\end{vmatrix}", &["│a│", "│b│"]);
    assert_rows(r"\begin{Vmatrix}a\\b\end{Vmatrix}", &["║a║", "║b║"]);
    assert_inline(r"\begin{cases}a&b\\c&d\end{cases}", "{a, b; c, d}");
    assert_rows(
        r"\begin{Bmatrix}a\\b\\c\end{Bmatrix}",
        &["⎧a⎫", "⎨b⎬", "⎩c⎭"],
    );
    assert_rows(r"\begin{rcases}a\\b\end{rcases}", &["a⎫", "b⎭"]);
}

#[test]
fn binomials_and_relation_labels_are_real_stacks() {
    for input in [
        r"\binom{n}{k}",
        r"\tbinom{n}{k}",
        r"\dbinom{n}{k}",
        r"{n\choose k}",
    ] {
        assert_inline(input, "binom(n, k)");
        assert_rows(input, &["⎛n⎞", "⎝k⎠"]);
    }
    assert_inline(r"2{n+1\choose k-1}", "2binom(n + 1, k − 1)");
    assert_rows(r"\binom{abc}{k}", &["⎛abc⎞", "⎝ k ⎠"]);
    assert_rows(r"\overset{\text{iid}}{\sim}", &["iid", " ∼"]);
    assert_inline(r"\overset{\text{iid}}{\sim}", "∼ⁱⁱᵈ");
    assert_rows(r"\underset{x}{\min}", &["min", " x"]);
    assert_inline(r"\underset{x}{\min}", "minₓ");
    assert_rows(r"\stackrel{d}{=}", &["d", "="]);
    assert_inline(r"\stackrel{kq}{=}", "=^{kq}");
    assert_rows(r"\overset{t}{\frac{a}{b}}", &[" t", " a", "───", " b"]);
}

#[test]
fn line_and_brace_accents_keep_their_children_in_two_dimensions() {
    assert_rows(r"\overline{\frac{a}{b}}", &["───", " a", "───", " b"]);
    assert_rows(r"\underline{x+y}", &["x + y", "─────"]);
    assert_inline(r"\underline{x}", "x\u{0332}");
    assert_inline(r"\overline{x+y}", "x\u{0305} +\u{0305} y\u{0305}");
    assert_rows(r"\overbrace{a+b+c}^{top}", &["   top", "╭───┴───╮", "a + b + c"]);
    assert_rows(r"\underbrace{a+b+c}_{bot}", &["a + b + c", "╰───┬───╯", "   bot"]);
    assert_rows(r"\overbrace{x}^{\text{label}}", &["label", "  ⏞", "  x"]);
    assert_rows(
        r"\underbrace{\frac{a}{b}}_{k}",
        &[" a", "───", " b", "╰┬╯", " k"],
    );
    assert_inline(r"\overbrace{x}^{k}", "overbrace(x)ᵏ");
    assert_inline(r"\underbrace{x}_{k}", "underbrace(x)ₖ");
    for (accent, mark) in [
        ("bar", '\u{0305}'),
        ("hat", '\u{0302}'),
        ("widehat", '\u{0302}'),
        ("tilde", '\u{0303}'),
        ("widetilde", '\u{0303}'),
        ("vec", '\u{20d7}'),
        ("dot", '\u{0307}'),
        ("ddot", '\u{0308}'),
    ] {
        let input = format!(r"\{accent}{{x}}");
        let expected = format!("x{mark}");
        assert_inline(&input, &expected);
        assert_rows(&input, &[&expected]);
    }
    assert_rows(r"\hat{\frac{a}{b}}", &[" ^", " a", "───", " b"]);
    assert_inline(r"\hat{\frac{a}{b}}", "hat((a)⁄(b))");
}

#[test]
fn text_mode_keeps_spaces_escapes_and_nested_content() {
    assert_inline(r"\text{a {nested} \textbf{label}}", "a nested 𝐥𝐚𝐛𝐞𝐥");
    assert_inline(
        r"\text{  price \$50\% \_ \& \{a\} \#  }",
        "  price $50% _ & {a} #  ",
    );
    assert_inline(
        r"\text{a  b \textit{hi} $x^2$ \texttt{A0}}",
        "a  b ℎ𝑖 x² A0",
    );
    assert_inline(r"\textbf{a {b} \textrm{c} $x^2$}", "𝐚 𝐛 c x²");
    for name in ["text", "textrm", "mbox", "hbox"] {
        assert_inline(&format!(r"\{name}{{a  b}}"), "a  b");
    }
    assert_inline(r"\operatorname{a {b}} x", "a b x");
    assert_rows(r"\text{a $\frac12$ b}", &["   1", "a ─── b", "   2"]);
}

#[test]
fn math_styles_map_alphabets_and_keep_parsed_geometry() {
    for name in ["mathbf", "boldsymbol", "bm"] {
        assert_inline(
            &format!(r"\{name}{{AZaz09\Gamma\Omega\alpha\omega\nabla}}"),
            "𝐀𝐙𝐚𝐳𝟎𝟗𝚪𝛀𝛂𝛚𝛁",
        );
    }
    assert_inline(r"\mathbf{x}+x", "𝐱 + x");
    assert_inline(r"\mathbf{\nabla}", "𝛁");
    assert_inline(
        r"\mathbf{\varkappa\varepsilon\varphi\vartheta\varpi\varrho\varsigma}",
        "𝛞𝛆𝛗𝛝𝛡𝛠𝛓",
    );
    assert_inline(r"\mathbf{ΑϴΩαως∂ϵϕ}", "𝚨𝚹𝛀𝛂𝛚𝛓𝛛𝛜𝛟");
    assert_inline(r"\mathsf{AZaz09}", "𝖠𝖹𝖺𝗓𝟢𝟫");
    assert_inline(r"\mathtt{AZaz09}", "AZaz09");
    assert_inline(r"\mathrm{a b\alpha}", "abα");
    assert_inline(r"\mathit{hx}", "ℎ𝑥");
    for name in ["mathbb", "mathbbm"] {
        assert_inline(&format!(r"\{name}{{ACHNPQRZaz019}}"), "𝔸ℂℍℕℙℚℝℤ𝕒𝕫𝟘𝟙𝟡");
        assert_inline(
            &format!(r"\{name}{{ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789}}"),
            "𝔸𝔹ℂ𝔻𝔼𝔽𝔾ℍ𝕀𝕁𝕂𝕃𝕄ℕ𝕆ℙℚℝ𝕊𝕋𝕌𝕍𝕎𝕏𝕐ℤ𝕒𝕓𝕔𝕕𝕖𝕗𝕘𝕙𝕚𝕛𝕜𝕝𝕞𝕟𝕠𝕡𝕢𝕣𝕤𝕥𝕦𝕧𝕨𝕩𝕪𝕫𝟘𝟙𝟚𝟛𝟜𝟝𝟞𝟟𝟠𝟡",
        );
    }
    assert_inline(r"\mathcal{L}+\mathscr{L}+\mathfrak{g}", "ℒ + ℒ\u{fe01} + 𝔤");
    assert_rows(r"\mathscr{\frac{L}{g}}", &[" ℒ\u{fe01}", "───", " ℊ"]);
    assert_rows(r"\mathbb{\frac{R}{N}}", &[" ℝ", "───", " ℕ"]);
    assert_rows(r"\mathbf{\frac{a^2}{b}}", &[" 𝐚²", "────", " 𝐛"]);
    assert_rows(r"\mathbf{a+\mathrm{b}+\mathit{c}}", &["𝐚 + b + 𝑐"]);
}

#[test]
fn left_middle_right_share_the_exact_child_height() {
    assert_rows(r"\left(\frac{a}{b}\right)", &["⎛ a ⎞", "⎜───⎟", "⎝ b ⎠"]);
    assert_rows(r"\left[\frac{a}{b}\right]", &["⎡ a ⎤", "⎢───⎥", "⎣ b ⎦"]);
    assert_rows(r"\left\{\frac{a}{b}\right\}", &["⎧ a ⎫", "⎨───⎬", "⎩ b ⎭"]);
    assert_rows(r"\left.\frac{a}{b}\right\|", &[" a ║", "───║", " b ║"]);
    assert_rows(r"\left|\frac{a}{b}\right.", &["│ a", "│───", "│ b"]);
    assert_rows(
        r"\left(\frac{a}{b}\middle|\frac{1}{2}\right)",
        &["⎛ a │ 1 ⎞", "⎜───│───⎟", "⎝ b │ 2 ⎠"],
    );
    assert_rows(
        r"\left\lfloor\frac{a}{b}\middle\lVert x\right\rceil",
        &["│ a ║ ⌉", "│───║x│", "⌊ b ║ │"],
    );
    assert_rows(
        r"\left\langle\frac{a}{b}\right\rangle",
        &["╱ a ╲", "│───│", "╲ b ╱"],
    );
    assert_rows(
        r"\left\lceil\frac{a}{b}\right\rfloor",
        &["⌈ a │", "│───│", "│ b ⌋"],
    );
    assert_rows(
        r"\left\{\frac{a}{b}\middle.\underline{c}\middle\rvert d\right\}",
        &["⎧ a  │ ⎫", "⎨───c│d⎬", "⎩ b ─│ ⎭"],
    );
    assert_inline(r"\left\lvert\left(x\middle|y\right)\right\rvert", "|(x|y)|");
    assert_inline(r"\left\lVert x\right\rVert", "‖x‖");
    assert_rows(r"\left(x\middle.y\right]", &["(xy]"]);
}

#[test]
fn explicit_delimiter_sizes_and_variants() {
    for (size, height) in [("big", 2), ("Big", 3), ("bigg", 4), ("Bigg", 5)] {
        for suffix in ["", "l", "r", "m"] {
            let input = format!("\\{size}{suffix}(");
            assert_inline(&input, "(");
            let grid = rows(&input);
            assert_eq!(grid.len(), height);
            assert_eq!(grid[0], "⎛");
            assert_eq!(grid[height - 1], "⎝");
        }
    }
    assert_inline(r"\bigl(x\Bigm\vert y\Biggr)", "(x|y)");
    assert_rows(r"\Bigg.", &[""]);
}

#[test]
fn named_operators_and_functions_space_their_arguments() {
    for (name, glyph) in [
        ("sin", "sin"),
        ("cos", "cos"),
        ("tan", "tan"),
        ("cot", "cot"),
        ("sec", "sec"),
        ("csc", "csc"),
        ("arcsin", "arcsin"),
        ("arccos", "arccos"),
        ("arctan", "arctan"),
        ("sinh", "sinh"),
        ("cosh", "cosh"),
        ("tanh", "tanh"),
        ("log", "log"),
        ("ln", "ln"),
        ("lg", "lg"),
        ("exp", "exp"),
        ("det", "det"),
        ("dim", "dim"),
        ("ker", "ker"),
        ("hom", "hom"),
        ("deg", "deg"),
        ("arg", "arg"),
        ("gcd", "gcd"),
        ("max", "max"),
        ("min", "min"),
        ("sup", "sup"),
        ("inf", "inf"),
        ("lim", "lim"),
        ("Pr", "Pr"),
        ("liminf", "lim inf"),
        ("limsup", "lim sup"),
        ("argmin", "arg min"),
        ("argmax", "arg max"),
    ] {
        let input = format!(r"\{name} x");
        let expected = format!("{glyph} x");
        assert_inline(&input, &expected);
        assert_rows(&input, &[&expected]);
    }
    assert_inline(r"\sin x + \log n", "sin x + log n");
    assert_inline(r"\sin x+\log n+x^{-1}", "sin x + log n + x⁻¹");
    assert_rows(r"\sin x+\log n", &["sin x + log n"]);
    assert_inline(r"\sin(x)+\log\,2", "sin(x) + log 2");
    assert_inline(r"\sin\cos x", "sin cos x");
    assert_inline(r"\sin\!x", "sinx");
    assert_inline(r"\sin^2 x", "sin² x");
    assert_inline(r"\sin\frac12", "sin ¹⁄₂");
    assert_inline(
        r"a\mod n, b\bmod 2, c\pmod{n+1}",
        "a mod n, b mod 2, c (mod n + 1)",
    );
    assert_inline(r"\bmod n", "mod n");
    assert_inline(r"\pmod{n}", "(mod n)");
    assert_inline(r"a\,\bmod n", "a mod n");
}

#[test]
fn display_limits_differ_from_integral_and_inline_scripts() {
    assert_rows(r"\sum_{i=1}^n", &[" n", " ∑", "i=1"]);
    assert_rows(r"\sum\limits_{i=1}^n", &[" n", " ∑", "i=1"]);
    assert_rows(r"\sum\nolimits_{i=1}^n", &[" n", "∑", " i=1"]);
    assert_rows(r"\sum_{i=1}\nolimits^n", &[" n", "∑", " i=1"]);
    assert_rows(r"\int_0^1", &[" 1", "∫", " 0"]);
    assert_rows(r"\int\limits_{i=0}^1", &[" 1", " ∫", "i=0"]);
    assert_rows(r"\lim_{x\to0} f", &["lim f", "x→0"]);
    assert_rows(r"\operatorname*{rank}_{i=1} A", &["rank A", "i=1"]);
    assert_rows(r"\operatorname{rank}_{i=1} A", &["rank    A", "    i=1"]);
    assert_inline(r"\sum\limits_{i=1}^n", "∑ⁿᵢ₌₁");
    assert_inline(r"\operatorname*{rank}_{i=1} A", "rankᵢ₌₁ A");
    for (name, glyph) in [
        ("prod", "∏"),
        ("coprod", "∐"),
        ("bigcup", "⋃"),
        ("bigcap", "⋂"),
        ("bigsqcup", "⨆"),
        ("bigoplus", "⨁"),
        ("bigotimes", "⨂"),
        ("bigwedge", "⋀"),
        ("bigvee", "⋁"),
        ("liminf", "lim inf"),
        ("limsup", "lim sup"),
        ("sup", "sup"),
        ("inf", "inf"),
        ("min", "min"),
        ("max", "max"),
        ("argmin", "arg min"),
        ("argmax", "arg max"),
        ("Pr", "Pr"),
        ("det", "det"),
        ("gcd", "gcd"),
    ] {
        let input = format!(r"\{name}_{{ij}}^{{uv}}");
        let grid = rows(&input);
        assert_eq!(
            grid.iter().map(|row| row.trim()).collect::<Vec<_>>(),
            ["uv", glyph, "ij"]
        );
    }
    for (name, glyph) in [("iint", "∬"), ("iiint", "∭"), ("oint", "∮")] {
        let input = format!(r"\{name}_0^1");
        assert_rows(&input, &[" 1", glyph, " 0"]);
        assert_inline(&input, &format!("{glyph}¹₀"));
    }
}

#[test]
fn primes_signs_and_unconvertible_root_indices() {
    assert_inline("x'^2", "x′²");
    assert_inline("x''_i", "x′′ᵢ");
    assert_inline("f'''(x)", "f′′′(x)");
    assert_inline("x^2'_i", "x′²ᵢ");
    assert_rows("x'^2", &["x′²"]);
    assert_rows("x''_i", &["x′′ᵢ"]);
    assert_inline("x^{-1}_{−2}", "x⁻¹₋₂");
    assert_inline(r"\sqrt[kq]{x}", "[kq]√x");
    assert_inline(r"\sqrt[3]{x+y}", "³√(x + y)");
    assert_inline(r"\sqrt[-2]x", "⁻²√x");
    assert_rows(r"\sqrt[kq]{x}", &["[kq]√x"]);
    assert_rows(r"\sqrt[\frac{a}{b}]{x}", &[" a  ╭─", "───√ x", " b"]);
}

#[test]
fn equation_metadata_is_stripped_and_returned_in_source_order() {
    assert_eq!(
        display_rich(r"x=1\tag{1}\label{eq:x}"),
        Ok(DisplayMath {
            lines: vec!["x = 1".into()],
            tag: Some("1".into()),
            labels: vec!["eq:x".into()]
        })
    );
    assert_eq!(
        display_rich(
            r"\begin{align}x&=1\notag\label{eq:x}\\y&=2\tag*{A/B $x^2$}\label{eq:y}\\z&=3\nonumber\end{align}"
        ),
        Ok(DisplayMath {
            lines: vec!["x = 1".into(), "y = 2".into(), "z = 3".into()],
            tag: Some("A/B x²".into()),
            labels: vec!["eq:x".into(), "eq:y".into()]
        })
    );
    assert_eq!(
        display_rich(r"\tag{first}\label{eq:before}x\label{eq:after}^2\tag{second}").unwrap(),
        DisplayMath {
            lines: vec!["x²".into()],
            tag: Some("first".into()),
            labels: vec!["eq:before".into(), "eq:after".into()]
        }
    );
    assert_eq!(display_rich(r"\nonumber x").unwrap().tag, None);
    assert_inline(r"x\tag*{1}\label{eq:x}", "x");
    assert_eq!(display_detailed(r"x\tag{a long label}", 1).unwrap(), ["x"]);
}

#[test]
fn symbols_cover_logic_sets_relations_arrows_and_greek_variants() {
    for (command, glyph) in [
        ("oplus", "⊕"),
        ("otimes", "⊗"),
        ("odot", "⊙"),
        ("oslash", "⊘"),
        ("ominus", "⊖"),
        ("perp", "⊥"),
        ("parallel", "∥"),
        ("triangle", "△"),
        ("triangledown", "▽"),
        ("square", "□"),
        ("blacksquare", "■"),
        ("diamond", "⋄"),
        ("lozenge", "◊"),
        ("checkmark", "✓"),
        ("dagger", "†"),
        ("ddagger", "‡"),
        ("therefore", "∴"),
        ("because", "∵"),
        ("models", "⊨"),
        ("vDash", "⊨"),
        ("nvDash", "⊭"),
        ("vdash", "⊢"),
        ("nvdash", "⊬"),
        ("dashv", "⊣"),
        ("prec", "≺"),
        ("succ", "≻"),
        ("preceq", "⪯"),
        ("succeq", "⪰"),
        ("ll", "≪"),
        ("gg", "≫"),
        ("lesssim", "≲"),
        ("gtrsim", "≳"),
        ("triangleq", "≜"),
        ("coloneqq", "≔"),
        ("eqqcolon", "≕"),
        ("hookrightarrow", "↪"),
        ("hookleftarrow", "↩"),
        ("twoheadrightarrow", "↠"),
        ("rightleftharpoons", "⇌"),
        ("Longrightarrow", "⟹"),
        ("Longleftarrow", "⟸"),
        ("Longleftrightarrow", "⟺"),
        ("longrightarrow", "⟶"),
        ("longleftarrow", "⟵"),
        ("longleftrightarrow", "⟷"),
        ("iff", "⇔"),
        ("implies", "⇒"),
        ("impliedby", "⇐"),
        ("setminus", "∖"),
        ("smallsetminus", "∖"),
        ("prime", "′"),
        ("varkappa", "ϰ"),
        ("varepsilon", "ε"),
        ("varphi", "φ"),
        ("vartheta", "ϑ"),
        ("varpi", "ϖ"),
        ("varrho", "ϱ"),
        ("varsigma", "ς"),
        ("ell", "ℓ"),
        ("hbar", "ℏ"),
        ("imath", "ı"),
        ("jmath", "ȷ"),
        ("wp", "℘"),
        ("Re", "ℜ"),
        ("Im", "ℑ"),
        ("aleph", "ℵ"),
        ("emptyset", "∅"),
        ("varnothing", "∅"),
        ("propto", "∝"),
        ("asymp", "≍"),
        ("cong", "≅"),
        ("simeq", "≃"),
        ("doteq", "≐"),
        ("equiv", "≡"),
        ("dots", "…"),
        ("ldots", "…"),
        ("cdots", "⋯"),
        ("vdots", "⋮"),
        ("ddots", "⋱"),
    ] {
        let input = format!("\\{command}");
        assert_inline(&input, glyph);
        assert_rows(&input, &[glyph]);
    }
}

#[test]
fn negation_and_labeled_arrows_consume_their_arguments() {
    for (input, expected) in [
        (r"\not=", "≠"),
        (r"\not\in", "∉"),
        (r"\not\subset", "⊄"),
        (r"\not\equiv", "≢"),
        (r"\not\sim", "≁"),
        (r"\not\approx", "≉"),
        (r"\not\le", "≰"),
        (r"\not\ge", "≱"),
        (r"\not\cong", "≅\u{0338}"),
    ] {
        assert_inline(input, expected);
        assert_rows(input, &[expected]);
    }
    assert_inline(r"a\xrightarrow[kq]{f}b", "a→ᶠ_{kq}b");
    assert_rows(r"a\xrightarrow[kq]{f}b", &[" f", "a─→b", " kq"]);
    assert_rows(r"\xleftarrow{abc}", &["abc", "←──"]);
    assert_rows(r"\xrightarrow{\frac{a}{b}}", &[" a", "───", " b", "──→"]);
}

#[test]
fn phantom_color_spacing_and_style_modifiers() {
    assert_inline(r"a\phantom{中x}b\hphantom{12}c", "a   b  c");
    assert_rows(r"a\phantom{\frac{a}{b}}b", &["", "a   b", ""]);
    assert_rows(r"a\hphantom{\frac{a}{b}}b", &["a   b"]);
    assert_rows(
        r"\color{red}a+\textcolor{blue}{\frac{1}{2}}",
        &["     1", "a + ───", "     2"],
    );
    assert_inline(r"\textcolor[RGB]{0,0,0}{\mathbf{x}}", "𝐱");
    assert_inline(
        r"\displaystyle a\textstyle b\scriptstyle c\scriptscriptstyle d",
        "abcd",
    );
    assert_inline(
        r"a\,b\;c\:d\!e\quad f\qquad g\ h\enspace i",
        "a b c de  f    g h i",
    );
    assert_rows("a👩‍💻e\u{0301}中", &["a👩‍💻e\u{0301}中"]);
    assert_eq!(width(&rows("a👩‍💻e\u{0301}中")[0]), 6);
}

#[test]
fn syntax_errors_report_the_first_problem() {
    for (input, reason) in [
        (r"x+\foo\bar", r"unsupported command \foo"),
        (r"\begin{foo}x\end{foo}", "unsupported environment foo"),
        ("\\begin{foo\nbar}", "unsupported environment foo bar"),
        (r"\begin{matrix}a\end{aligned}", r"expected \end{matrix}"),
        (r"\begin{aligned}x", "unclosed environment aligned"),
        (r"{\begin{aligned}x}", "unclosed environment aligned"),
        (r"\left(x", r"unmatched \left"),
        (r"\left", r"unmatched \left"),
        (r"{\left(x}", r"unmatched \left"),
        (r"\begin{matrix}\left(x&y\end{matrix}", r"unmatched \left"),
        (r"\right)x", r"unmatched \right"),
        (r"\left(x\right)y\right)", r"unmatched \right"),
        (r"\middle|", r"\middle outside \left...\right"),
        (r"\left\foo x\right)", r"unsupported command \foo"),
        (r"\left\sin x\right)", r"invalid delimiter \sin"),
        (r"\left(x\right", "expected delimiter"),
        (r"\end{matrix}", r"unmatched \end"),
        (r"x^1^2", "duplicate script"),
        (r"x_a_b", "duplicate script"),
        (r"x'^1^2", "duplicate script"),
        (r"x^", "missing math argument"),
        (r"x\limits_i", r"\limits requires an operator"),
        (r"{x", "unclosed group"),
        (r"x}", "unexpected }"),
        (r"a&b", "unexpected &"),
        (r"\choose k", r"missing numerator for \choose"),
        (r"{n\choose}", r"missing denominator for \choose"),
        (r"{n\choose k\choose n}", r"duplicate \choose"),
        (r"\frac1", "missing math argument"),
        (r"\sqrt[1", "unclosed optional argument"),
        (r"\text{abc", "unclosed text group"),
        (r"\text{a $x}", "unclosed math in text group"),
        (r"\text{a \foo}", r"unsupported command \foo"),
        (r"\text{x} \", "unfinished command"),
    ] {
        assert_syntax_error(input, reason);
    }
    assert_eq!(
        display_rich(r"\begin{matrix}a\\\cline{0-1}\end{matrix}").unwrap_err(),
        r"invalid \cline range"
    );
    assert_eq!(
        display_rich(r"\begin{matrix}a\\\cline{1-2}\end{matrix}").unwrap_err(),
        r"\cline extends beyond the table"
    );
}

fn matrix(first: &str, height: usize) -> String {
    format!(
        "\\begin{{matrix}}{first}{}\\end{{matrix}}",
        r"\\x".repeat(height - 1)
    )
}

fn assert_budget(input: &str) {
    assert_eq!(
        display_rich(input).unwrap_err(),
        "math exceeds layout budget"
    );
    assert_eq!(display(input, usize::MAX), None);
}

#[test]
fn independent_grid_width_height_and_cell_budgets() {
    assert_eq!(width(&rows(&"x".repeat(240))[0]), 240);
    assert_eq!(width(&rows(&"中".repeat(120))[0]), 240);
    assert_budget(&"x".repeat(241));
    assert_budget(&"中".repeat(121));
    // A grapheme contributes its terminal width, independent of its byte length.
    assert_eq!(width(&rows(&"👩‍💻".repeat(120))[0]), 240);

    assert_eq!(rows(&matrix("x", 120)).len(), 120);
    assert_budget(&matrix("x", 121));
    assert_eq!(rows(&matrix(&"a".repeat(160), 102)).len(), 102);
    assert_budget(&matrix(&"a".repeat(160), 103));
    assert_eq!(rows(&matrix(&"a".repeat(128), 120)).len(), 120);
    let exact = matrix(&"a".repeat(128), 64);
    let exact = format!(
        r"\begin{{array}}{{r|l}}{exact}&{}\end{{array}}",
        "b".repeat(109)
    );
    assert_eq!(width(&rows(&exact)[31]), 240);
}

#[test]
fn composers_check_the_resulting_footprint() {
    assert_budget(&format!("{}{}", matrix("x", 100), "x".repeat(165)));
    assert_budget(&format!(r"\overline{{{}}}", matrix(&"a".repeat(160), 102)));
    assert_budget(&format!(r"\underbrace{{{}}}_{{label}}", matrix("x", 119)));
    assert_budget(&format!(r"\left({}\right)", "a".repeat(239)));
    assert_budget(&format!(
        r"\left.{}\middle|{}\right.",
        matrix("x", 100),
        "a".repeat(162)
    ));
    assert_budget(&format!(r"\boxed{{{}}}", "a".repeat(237)));
    assert_budget(&format!(r"\boxed{{{}}}", matrix("x", 119)));
    assert_budget(&format!(r"\boxed{{{}}}", matrix(&"a".repeat(165), 98)));
    assert_budget(&format!(
        r"\frac{{{}}}{{{}}}",
        matrix("x", 60),
        matrix("x", 60)
    ));
    assert_budget(&format!(r"\binom{{{}}}{{x}}", "a".repeat(239)));
    assert_budget(&format!(r"\sqrt{{{}}}", "a".repeat(239)));
    assert_budget(&format!(
        r"\begin{{array}}{{r|l}}{}&{}\end{{array}}",
        "a".repeat(120),
        "b".repeat(120)
    ));
}

#[test]
fn parses_with_bounded_source_and_nesting() {
    assert_syntax_error(&" ".repeat(16_385), "math exceeds layout budget");
    let nested = format!("{}x{}", "{".repeat(60), "}".repeat(60));
    assert_syntax_error(&nested, "math nesting too deep");
    let nested_text = format!(r"\text{{{}x{}}}", "{".repeat(60), "}".repeat(60));
    assert_syntax_error(&nested_text, "math nesting too deep");
    let nested = format!("{}x", r"\mathbf".repeat(60));
    assert_syntax_error(&nested, "math nesting too deep");
}

#[test]
fn pure_text_2d_layout_rules_cover_scripts_radicals_accents_arrays_and_spacing() {
    // 1. Single-side scripts & primes stay inline; dual Unicode scripts inline; complex dual stays 2D.
    assert_rows(r"S_{\text{MB}}(\mathcal{Q}(\theta))", &["S_MB(𝒬(θ))"]);
    assert_rows(r"\text{PPL}_{\text{zh\_wiki}}(\theta)", &["PPL_zh_wiki(θ)"]);
    assert_rows(r"T_{\text{training step}}", &["T_{training step}"]);
    assert_rows(r"f''_i(x)", &["f′′ᵢ(x)"]);
    assert_rows(r"\left\lVert X\mathbf{w}-\mathbf{y}\right\rVert_2^2", &["‖X𝐰 − 𝐲‖₂²"]);
    assert_rows(r"R_m^{(j)}", &["Rₘ⁽ʲ⁾"]);
    assert_rows(
        r"Y_{b,h,i}^{(\ell+1)}",
        &[" (ℓ+1)", "Y", " b,h,i"],
    );
    assert_rows(
        r"\left.\frac{-e^{-\lambda t}}{\lambda}\right|_a^b",
        &[" −e^{−λt} │b", "──────────│", "    λ     │a"],
    );

    // 2. Plane-1 transpose \mathsf{T} normalizes to superscript ᵀ.
    assert_rows(
        r"\frac{QK^{\mathsf{T}}}{\sqrt{d_k}}",
        &[" QKᵀ", "─────", " √dₖ"],
    );
    assert_inline(r"q_i^{\mathsf{T}}k_j", "qᵀᵢkⱼ");

    // 3. Compact 1-row radicals vs multi-row 2D radicals.
    assert_rows(r"\sqrt{x^2+1}", &["√(x² + 1)"]);
    assert_rows(r"\sqrt[3]{x+y}", &["³√(x + y)"]);
    assert_rows(r"\sqrt{2}", &["√2"]);
    assert_rows(
        r"\sqrt{\frac{k}{m}}",
        &[" ╭───", " │ k", " │───", "√  m"],
    );

    // 4. Binary vs unary minus, thousand-separator commas, named operators after operands.
    assert_rows(
        r"\begin{aligned}-\sin x-\cos(-x)&=-\sin x-\cos x\\\exp(-x)-(-\exp x)&=\exp(-x)+\exp x\end{aligned}",
        &[
            "  −sin x − cos(−x) = −sin x − cos x",
            "exp(−x) − (−exp x) = exp(−x) + exp x",
        ],
    );
    assert_rows(r"A\cos(\omega_0 t+\phi)", &["A cos(ω₀t + ϕ)"]);
    assert_rows(r"\frac{\text{Bytes}(\texttt{model.gguf})}{1{,}000{,}000}\le 380.00", &[
        " Bytes(model.gguf)",
        "─────────────────── ≤ 380.00",
        "     1,000,000",
    ]);

    // 5. Breathing blank row between tall multiline equation rows (and compact 1-row lines).
    assert_rows(
        r"\begin{aligned}a&=\frac{1}{2}\\b&=3\\c&=4\end{aligned}",
        &["     1", "a = ───", "     2", "", "b = 3", "c = 4"],
    );
    assert_rows(
        r"\begin{cases}\frac{x^2}{2},&x\le 1\\x,&x>1\end{cases}",
        &["⎧ x²", "⎪────,  x ≤ 1", "⎨ 2", "⎪", "⎩x,     x > 1"],
    );

    // 6. Combining accents stay combining on single-cell bases and stack cleanly on wide/tall bases.
    assert_rows(r"\hat{x}", &["x\u{0302}"]);
    assert_rows(r"\widehat{AB}", &["^", "AB"]);
    assert_rows(r"\widetilde{x+y}", &["  ~", "x + y"]);
    assert_rows(r"\vec{AB}", &["─→", "AB"]);

    // 7. Ruled array outer padding, box-drawing corners/junctions, and connected \cline.
    assert_rows(
        r"\begin{array}{|l|c|r|}\hline A&B&C\\\hline 1&2&3\\\cline{2-3}4&5&6\\\hline\end{array}",
        &[
            "┌───┬───┬───┐",
            "│ A │ B │ C │",
            "├───┼───┼───┤",
            "│ 1 │ 2 │ 3 │",
            "│   ├───┼───┤",
            "│ 4 │ 5 │ 6 │",
            "└───┴───┴───┘",
        ],
    );

    // 8. \texttt / \mathtt emit plain ASCII monospace characters instead of Plane-1 tofu.
    assert_rows(r"\texttt{llama.cpp 0.15.2}", &["llama.cpp 0.15.2"]);
    assert_inline(r"\texttt{solver\_config.toml}", "solver_config.toml");
}
