use std::{path::Path, sync::Arc};

use crossterm::style::Color;
use zmd::{
    app::headless,
    config::Config,
    layout::HighlightCache,
    text::{self, Span, Style},
    theme::{self, Palette, Role, Surface},
};

// The layout module currently re-exports only HighlightCache.
mod code {
    include!("../src/layout/code.rs");

    pub(super) fn grammar_name(language: &str) -> Option<&'static str> {
        syntax_for_language(canonical_language(language)).map(|syntax| syntax.name.as_str())
    }
}

use code::{
    canonical_language, detect_language_for_path, infer_language, is_ansi_language,
    is_diff_language, parse_ansi_lines,
};

fn spans(line: &[Span]) -> Vec<(&str, Style)> {
    line.iter()
        .map(|span| (span.text.as_str(), span.style))
        .collect()
}

fn is_highlighted(line: &[Span]) -> bool {
    line.iter()
        .any(|span| matches!(span.style.role, Role::Syntax(_)))
}

#[test]
fn aliases_use_the_expected_bundled_grammars() {
    let mut cache = HighlightCache::default();
    let cases: &[(&str, &str, &[&str])] = &[
        (
            "TypeScript",
            "let count: number = 3;",
            &["ts", "mts", "cts", "typescript"],
        ),
        (
            "TypeScriptReact",
            "const badge = <b>Hi</b>;",
            &["jsx", "tsx", "TypeScriptReact"],
        ),
        (
            "JavaScript",
            "const count = 3;",
            &["js", "mjs", "cjs", "javascript"],
        ),
        (
            "Rust",
            "fn greet() {}",
            &["rs", "rust", "RUST", " Rust ", ".rs"],
        ),
        ("Go", "package main", &["go", "golang"]),
        ("Zig", "const x: u8 = 3;", &["zig"]),
        ("TOML", "answer = 42", &["toml"]),
        ("YAML", "count: true", &["yaml", "yml"]),
        ("JSON", r#"{"count":3}"#, &["json", "jsonc", "json5"]),
        (
            "SQL",
            "SELECT now();",
            &[
                "sql",
                "psql",
                "mysql",
                "postgresql",
                "postgres",
                "sqlite",
                "plsql",
                "tsql",
            ],
        ),
        (
            "Bourne Again Shell (bash)",
            "export PATH=$project/bin",
            &[
                "bash",
                "sh",
                "shell",
                "zsh",
                "ksh",
                "ash",
                "dash",
                "shell-session",
                "shellsession",
                "console",
            ],
        ),
        (
            "Dockerfile",
            "FROM alpine:3",
            &["dockerfile", "docker", "Containerfile"],
        ),
        (
            "Protocol Buffer",
            r#"syntax = "proto3";"#,
            &["proto", "protobuf"],
        ),
        ("Nix", "{ pkgs }: pkgs.hello", &["nix"]),
        (
            "Terraform",
            r#"resource "aws_instance" "web" {"#,
            &["tf", "hcl", "terraform"],
        ),
        (
            "GraphQL",
            "query Example { user { id } }",
            &["gql", "graphql"],
        ),
        ("C", "int value = 1;", &["c", "h", ".H"]),
        (
            "C++",
            "namespace demo { bool ready = true; }",
            &["c++", "cxx", "cc", "cpp", "hpp", "hh", "hxx"],
        ),
        (
            "Python",
            "def hello(): pass",
            &["py", "py3", "python3", "python"],
        ),
        (
            "log",
            "2025-01-01 12:00:00 ERROR Connection closed",
            &["log", "logs"],
        ),
        ("Ruby", "def hello; nil; end", &["rb", "ruby"]),
        (
            "Kotlin",
            "val name: String = \"demo\"",
            &["kt", "kts", "kotlin"],
        ),
        ("Markdown", "# Example", &["md", "markdown"]),
        ("Makefile", "foo: bar", &["mk", "makefile"]),
        ("INI", "[section]", &["ini", "cfg", "conf"]),
        ("XML", r#"<demo key="foo"/>"#, &["xml", "svg", "plist"]),
        ("HTML", "<b>sample</b>", &["htm", "html"]),
        ("CSS", ".logo { color: blue; }", &["css"]),
        ("SCSS", "$primary: #333;", &["scss"]),
        ("Less", "@primary: #333;", &["less"]),
        ("VimL", "let g:answer = 42", &["vim", "viml", "vimscript"]),
        ("Lua", "local answer = true", &["lua"]),
    ];
    for &(name, sample, aliases) in cases {
        for &alias in aliases {
            assert_eq!(code::grammar_name(alias), Some(name), "{alias}");
            let result = cache.get(alias, "", sample, false, 2048);
            assert!(is_highlighted(&result[0]), "{alias} is plain");
            assert_eq!(text::plain(&result[0]), sample, "{alias}");
        }
    }
}

#[test]
fn file_detection_covers_special_names_and_extensions() {
    let cases = [
        ("container/Dockerfile", "dockerfile"),
        ("container/Containerfile", "dockerfile"),
        ("build/Makefile", "makefile"),
        ("project/Cargo.toml", "toml"),
        ("home/.bashrc", "bash"),
        ("home/.zshrc", "bash"),
        ("build/CMakeLists.txt", "cmake"),
        ("build/Justfile", "makefile"),
        ("module.RS", "rust"),
        ("file.py", "python"),
        ("file.ts", "typescript"),
        ("file.tsx", "tsx"),
        ("file.jsx", "tsx"),
        ("file.go", "go"),
        ("file.zig", "zig"),
        ("file.toml", "toml"),
        ("file.json", "json"),
        ("file.jsonc", "json"),
        ("file.yaml", "yaml"),
        ("file.yml", "yaml"),
        ("file.sql", "sql"),
        ("file.sh", "bash"),
        ("file.bash", "bash"),
        ("file.zsh", "bash"),
        ("file.proto", "proto"),
        ("file.nix", "nix"),
        ("file.tf", "terraform"),
        ("file.hcl", "terraform"),
        ("file.graphql", "graphql"),
        ("file.c", "c"),
        ("file.h", "c"),
        ("file.cpp", "cpp"),
        ("file.hpp", "cpp"),
        ("file.diff", "diff"),
        ("file.patch", "diff"),
        ("file.log", "log"),
        ("file.txt", "text"),
        ("file.unknown", "text"),
    ];
    for (file, expected) in cases {
        assert_eq!(
            detect_language_for_path(Path::new(file)),
            expected,
            "{file}"
        );
    }
    let mut cache = HighlightCache::default();
    for (file, token, sample) in [
        ("project/Containerfile", "dockerfile", "FROM alpine:3"),
        (
            "project/CMakeLists.txt",
            "cmake",
            "cmake_minimum_required(VERSION 3.15)",
        ),
        ("project/src/main.rs", "rust", "fn main() {}"),
        ("project/include/file.h", "c", "int value = 1;"),
    ] {
        let via_path = cache.get("unknown", file, sample, false, 2048);
        let via_token = cache.get(token, "", sample, false, 2048);
        assert!(is_highlighted(&via_path[0]), "{file}");
        assert_eq!(spans(&via_path[0]), spans(&via_token[0]), "{file}");
    }
    let objective_c = "@interface Base : NSObject";
    let as_header = cache.get("h", "file.m", objective_c, false, 2048);
    let as_objective_c = cache.get("objective-c", "", objective_c, false, 2048);
    let as_c = cache.get("c", "", objective_c, false, 2048);
    assert_eq!(spans(&as_header[0]), spans(&as_objective_c[0]));
    assert_ne!(spans(&as_header[0]), spans(&as_c[0]));
}

#[test]
fn bounded_first_line_inference_respects_explicit_plain_text_and_file_syntax() {
    let mut cache = HighlightCache::default();
    for (source, language) in [
        ("#!/usr/bin/env python3\ndef main(): pass", "python"),
        ("#!/bin/bash\nexport PATH=$project/bin", "bash"),
        ("<?xml version=\"1.0\"?>\n<element/>", "xml"),
    ] {
        assert_eq!(infer_language(source), Some(language));
        let inferred = cache.get("", "untitled.unknown", source, false, 2048);
        let explicit = cache.get(language, "", source, false, 2048);
        assert!(is_highlighted(&inferred[1]));
        assert_eq!(spans(&inferred[1]), spans(&explicit[1]));
    }
    let shebang = "#!/usr/bin/env python3\ndef main(): pass";
    for plain in ["text", ".TEXT", "plain", "txt", "plaintext", "none", "raw"] {
        assert_eq!(canonical_language(plain), "text");
        for file in ["", "untitled.unknown", "code.txt"] {
            let result = cache.get(plain, file, shebang, false, 2048);
            assert_eq!(
                spans(&result[0]),
                vec![(shebang.lines().next().unwrap(), Style::default())]
            );
        }
        assert!(is_highlighted(
            &cache.get(plain, "code.py", shebang, false, 2048)[1]
        ));
    }
    assert!(!is_highlighted(
        &cache.get("", "code.txt", shebang, false, 2048)[1]
    ));
    let hidden_shebang = format!("\n{shebang}");
    assert_eq!(infer_language(&hidden_shebang), None);
    assert!(!is_highlighted(
        &cache.get("", "", &hidden_shebang, false, 2048)[1]
    ));
    assert_eq!(
        infer_language(&format!("{} {shebang}", "x".repeat(256))),
        None
    );
    assert_eq!(
        infer_language(&format!("{}é{shebang}", "x".repeat(255))),
        None
    );
    assert_eq!(canonical_language(" .rS "), "rust");
    assert_eq!(canonical_language("JAVA"), "java");
}

#[test]
fn bare_diff_keeps_layout_surfaces_and_patch_aliases_get_diff_syntax() {
    let mut cache = HighlightCache::default();
    let patch = "--- a/source\n+++ b/source\n@@ -1 +1 @@\n-old\n+new";
    for language in ["diff", "DIFF"] {
        assert!(is_diff_language(language));
        assert!(!is_highlighted(
            &cache.get(language, "", patch, false, 2048)[3]
        ));
        assert!(is_highlighted(
            &cache.get(language, "file.diff", patch, false, 2048)[3]
        ));
    }
    for language in ["patch", "UDIFF", " .PaTcH "] {
        assert!(is_diff_language(language));
        assert!(is_highlighted(
            &cache.get(language, "", patch, false, 2048)[3]
        ));
    }
    assert!(!is_diff_language("diffusion"));
}

#[test]
fn skipping_an_oversized_line_restarts_rust_at_top_level() {
    let mut cache = HighlightCache::default();
    let next = "fn resumed() {}";
    let baseline = cache.get("rust", "", next, false, 2048);
    let keyword_style = baseline[0]
        .iter()
        .find(|span| span.text == "fn")
        .unwrap()
        .style;
    assert!(matches!(keyword_style.role, Role::Syntax(_)));
    for end in [" */", ""] {
        let long = format!("{}{end}", "x".repeat(2090));
        let source = format!("/* begin\n{long}\n{next}");
        let result = cache.get("rust", "", &source, false, 2048);
        let comment_style = result[0][0].style;
        assert_ne!(comment_style, keyword_style);
        assert_eq!(spans(&result[1]), vec![(long.as_str(), Style::default())]);
        assert_eq!(spans(&result[2]), spans(&baseline[0]));
    }
    let long_opener = format!("/* {}\n{next}", "x".repeat(2090));
    let result = cache.get("rust", "", &long_opener, false, 2048);
    assert_eq!(spans(&result[1]), spans(&baseline[0]));
}

#[test]
fn ansi_applies_sgr_and_resets_individual_attributes() {
    let source = concat!(
        "\x1b[31;1;2;3;4;9mA",
        "\x1b[22mB",
        "\x1b[23;24;29mC\n",
        "D\x1b[39mE",
        "\x1b[38;5;196mF",
        "\x1b[38;5;244mG",
        "\x1b[38;2;1;23;45mH",
        "\x1b[48;2;1;2;3;58;5;4mI",
        "\x1b[48;5;0;100;49;999mJ",
        "\x1b[mK",
        "\x1b[1mL\x1b[0mM",
    );
    let dark = parse_ansi_lines(source, false);
    let style = |index: usize| dark[0][index].style;
    assert_eq!(
        style(0),
        Style {
            role: Role::Muted,
            bold: true,
            italic: true,
            underline: true,
            strike: true,
            ..Style::default()
        }
    );
    let red = style(1).role;
    assert!(matches!(red, Role::Syntax(_)));
    assert_eq!(
        style(1),
        Style {
            role: red,
            bold: false,
            italic: true,
            underline: true,
            strike: true,
            ..Style::default()
        }
    );
    assert_eq!(style(2), Style::role(red));
    assert_eq!(
        spans(&dark[1]),
        vec![
            ("D", Style::role(red)),
            ("E", Style::default()),
            ("F", Style::role(Role::Syntax([255, 0, 0]))),
            ("G", Style::role(Role::Syntax([128, 128, 128]))),
            ("HIJ", Style::role(Role::Syntax([1, 23, 45]))),
            ("K", Style::default()),
            (
                "L",
                Style {
                    bold: true,
                    ..Style::default()
                }
            ),
            ("M", Style::default()),
        ]
    );

    let mut cache = HighlightCache::default();
    for language in ["ansi", "ANSI", "terminal", "console-ansi"] {
        assert!(is_ansi_language(language));
        let cached = cache.get(language, "", source, false, 2048);
        assert_eq!(spans(&cached[0]), spans(&dark[0]));
        assert_eq!(spans(&cached[1]), spans(&dark[1]));
    }
    assert!(!is_ansi_language("console"));
    let disabled = cache.get("ansi", "", source, false, 0);
    assert_eq!(spans(&disabled[0]), vec![("ABC", Style::default())]);
    assert_eq!(spans(&disabled[1]), vec![("DEFGHIJKLM", Style::default())]);
}

#[test]
fn ansi_standard_colors_have_contrast_against_code_surfaces() {
    for theme in theme::THEMES {
        let palette = Palette::new(theme, false);
        let bg = palette.surface(Surface::Code);
        if bg == Color::Reset {
            continue;
        }
        for code in (30..=37).chain(90..=97) {
            let source = format!("\x1b[{code}mX");
            let line = parse_ansi_lines(&source, palette.light);
            let Role::Syntax([r, g, b]) = line[0][0].style.role else {
                panic!("ANSI color {code} missing");
            };
            let ratio = theme::contrast(Color::Rgb { r, g, b }, bg).unwrap();
            assert!(
                ratio >= 4.5,
                "{} SGR {code} has contrast {ratio}",
                palette.name
            );
        }
    }
}

#[test]
fn ansi_strips_control_strings_csi_and_other_escapes() {
    let source = concat!(
        "safe",
        "\x1b]52;c;clipboard\x07",
        "\x1b]8;;https://example.org\x1b\\",
        " link",
        "\x1b]8;;\x1b\\",
        "\x1b[2J\x1b[?25l\x1b[4;3H",
        "\x1b(0\x1b7",
        "\x1bP1;rDCS payload\nsecond DCS line\x1b\\",
        "\x1b_Some APC\x1b\\",
        "\x1b^Some PM\x1b\\",
        "\x1bXSome SOS\x1b\\",
        "\u{9d}52;c;inert\u{9c}",
        "\u{90}ignored\u{9c}",
        "\u{9b}2J",
        "\x1b[4;31m有色\x1b[0m\x00\x08\x7f\r\tend\x1b[31",
    );
    let result = parse_ansi_lines(source, false);
    assert_eq!(result.len(), 2);
    assert_eq!(text::plain(&result[0]), "safe link");
    assert_eq!(text::plain(&result[1]), "有色\tend");
    assert!(result[1][0].style.underline);
    assert!(matches!(result[1][0].style.role, Role::Syntax(_)));
}

#[test]
fn ansi_fences_render_sanitized_visible_text() {
    let source = "~~~ANSI\n\x1b]52;c;hidden\x07\x1b[31mvisible\x1b[0m\n~~~\n";
    let output = headless(source.into(), 80, &Config::default());
    assert!(
        output
            .lines()
            .any(|line| line.trim_end().ends_with("visible"))
    );
    assert!(!output.contains("[31m"));
    assert!(!output.contains("hidden"));
    assert!(!output.contains('\x1b'));
}

#[test]
fn ansi_budgets_bound_span_creation_and_keep_stripping_controls() {
    let dense = "\x1b[31mR\x1b[0mN".repeat(400);
    let source = format!("{dense}\nnext\n\x1b[{}mend", "1;".repeat(1000));
    let result = parse_ansi_lines(&source, false);
    assert!(is_highlighted(&result[0]));
    assert!(result[0].len() <= 257);
    assert_eq!(text::plain(&result[0]), "RN".repeat(400));
    assert_eq!(result[0].last().unwrap().style, Style::default());
    assert_eq!(spans(&result[1]), vec![("next", Style::default())]);
    assert_eq!(spans(&result[2]), vec![("end", Style::default())]);

    let source = format!(
        "{}\n\x1b[1;31mend\x1b[0m\x1b]52;c;ignored\x07",
        format!("{dense}\n").repeat(150)
    );
    let result = parse_ansi_lines(&source, true);
    assert!(
        result
            .iter()
            .flatten()
            .filter(|span| matches!(span.style.role, Role::Syntax(_)))
            .count()
            < 32_768
    );
    assert_eq!(
        spans(result.last().unwrap()),
        vec![("end", Style::default())]
    );
}

#[test]
fn syntax_work_budgets_keep_tail_lines_plain_and_complete() {
    let mut cache = HighlightCache::default();
    let source = format!("{}fn tail() {{}}", "\n".repeat(10_000));
    let result = cache.get("rust", "", &source, false, 2048);
    assert_eq!(result.len(), 10_001);
    assert_eq!(
        spans(&result[10_000]),
        vec![("fn tail() {}", Style::default())]
    );

    let oversized = "x".repeat(2 * 1024 * 1024);
    let source = format!("fn head() {{}}\n{oversized}\nfn tail() {{}}");
    let result = cache.get("rust", "", &source, false, usize::MAX);
    assert!(is_highlighted(&result[0]));
    assert_eq!(
        spans(&result[1]),
        vec![(oversized.as_str(), Style::default())]
    );
    assert_eq!(spans(&result[2]), vec![("fn tail() {}", Style::default())]);

    let expensive = format!("//{}\n", "x".repeat(2045));
    let source = expensive.repeat(18);
    let result = cache.get("rust", "", &source, false, 2048);
    assert!(is_highlighted(&result[0]));
    assert_eq!(
        spans(&result[16]),
        vec![(expensive.trim_end(), Style::default())]
    );
}

#[test]
fn cache_keys_compare_source_and_options_and_account_for_styled_spans() {
    let mut cache = code::HighlightCache::default();
    let source = "fn first() {}";
    let one = cache.get("rust", "", source, false, 2048);
    let same = cache.get(" .RS ", "", source, false, 2048);
    assert!(Arc::ptr_eq(&one, &same));
    for different in [
        cache.get("rust", "", "fn second() {}", false, 2048),
        cache.get("rust", "", source, true, 2048),
        cache.get_with_theme("rust", "", source, theme::SyntaxTheme::OneHalfLight, 2048),
        cache.get_with_theme("rust", "", source, theme::SyntaxTheme::Github, 2048),
        cache.get("rust", "", source, false, 3),
        cache.get("rust", "one.rs", source, false, 2048),
    ] {
        assert!(!Arc::ptr_eq(&one, &different));
    }

    let dense = "\x1b[31mR\x1b[0mN".repeat(128);
    let source = format!("{dense}\n").repeat(120);
    let oldest = cache.get("ansi", "oldest", &source, false, 2048);
    for index in 0..5 {
        cache.get("ansi", &index.to_string(), &source, false, 2048);
    }
    let recent = cache.get("ansi", "4", &source, false, 2048);
    assert!(Arc::ptr_eq(
        &recent,
        &cache.get("ansi", "4", &source, false, 2048)
    ));
    assert!(!Arc::ptr_eq(
        &oldest,
        &cache.get("ansi", "oldest", &source, false, 2048)
    ));
}
