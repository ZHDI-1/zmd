use zmd::{
    app::{App, headless},
    config::{Config, MathGlyphs},
    navigation::Positions,
    terminal::Capabilities,
};

#[test]
fn portable_letters_only_affect_math_and_never_enable_graphics_in_plain_text() {
    let source = r"Ordinary 𝛁 and `𝟙`

$\mathbf{\nabla} + \mathbb{1} + \mathcal{N} + \mathbb{R} + x^2$

$$
\mathbf{\alpha} + \mathscr{N} + \mathsf{9}
$$
";
    let original = headless(source.into(), 96, &Config::default());
    assert!(original.contains("𝛁 + 𝟙 + 𝒩 + ℝ + x²"), "{original}");
    let config = Config {
        math_glyphs: MathGlyphs::Portable,
        kitty_math: true,
        ..Config::default()
    };
    let rendered = headless(source.into(), 96, &config);
    assert!(rendered.contains("Ordinary 𝛁 and 𝟙"), "{rendered}");
    assert!(rendered.contains("∇ + 1 + N + ℝ + x²"), "{rendered}");
    assert!(rendered.contains("α + N + 9"), "{rendered}");
    assert!(!rendered.contains(['\x1b', '\u{fe01}']));
    for width in [12, 25, 42, 90] {
        let output = headless(source.into(), width, &config);
        assert!(output.lines().all(|row| zmd::text::width(row) <= width));
    }
}

#[test]
fn formula_zoom_is_opt_in_and_preserves_document_and_source_view() {
    let source = include_str!("../examples/math-preview.md");
    let mut app = App::new(
        source.into(),
        None,
        None,
        Config::default(),
        Capabilities::default(),
        (80, 24),
        Positions::new(None),
    );
    let document_rows = app.lines.len();
    app.key("Enter");
    assert_eq!(app.lines.len(), document_rows);
    app.config.kitty_math = true;
    app.key("Enter");
    assert!(app.lines.len() < document_rows);
    app.key("s");
    assert!(
        app.lines
            .iter()
            .any(|line| line.plain(0, 80).contains(r"\frac"))
    );
    app.key("s");
    app.key("Esc");
    assert_eq!(app.lines.len(), document_rows);
    assert_eq!(app.doc.source, source);
}
