use zmd::{diagram, text};

fn render(source: &str, width: usize) -> String {
    diagram::render_detailed(source, width)
        .unwrap()
        .into_iter()
        .map(|row| row.into_iter().map(|span| span.text).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn syntax_errors_report_original_diagram_lines() {
    for (source, line) in [
        ("sequenceDiagram\n\n\nA->>B: ping\ninvalid syntax", 5),
        ("sequenceDiagram\n%% skip\nA->>B: ping; invalid syntax", 3),
        (
            "\u{feff}---\r\ntitle: Hello\r\n---\r\n%%{init: {\r\n\"mirrorActors\": false\r\n}}%%\r\nsequenceDiagram\r\naccTitle: Test\r\naccDescr {\r\nDetails\r\n}\r\n\r\nA->>B: ping\r\ninvalid syntax",
            14,
        ),
        ("sequenceDiagram\nA->>B: ping\n\n%% comment\nalt pending", 5),
    ] {
        assert_eq!(
            diagram::render_detailed(source, 120).unwrap_err(),
            format!("unsupported sequenceDiagram syntax at line {line}"),
        );
    }
}

#[test]
fn self_messages_use_the_gap_on_the_drawing_side() {
    let label = "abcdefghijklmnopqrstuvwxyz0123456789";
    for lane in ["T1", "T2", "T3"] {
        let diagram = format!(
            "sequenceDiagram\nparticipant T1\nparticipant T2\nparticipant T3 as ABCDEFGHIJKLMNOPQRSTUVWXY\n{lane}->>{lane}: {label}"
        );
        let wide = render(&diagram, 140);
        assert!(wide.contains(label), "{wide}");
        for width in [30, 32, 40, 48, 60, 80] {
            let narrow = render(&diagram, width);
            assert!(
                narrow.lines().all(|line| text::width(line) <= width),
                "{width}: {narrow}"
            );
        }
    }
    assert!(render(&format!("sequenceDiagram\nA->>A: {label}"), 80).contains(label));
}

#[test]
fn literal_semicolons_are_scoped_to_explicitly_enabled_labels() {
    const OPT_IN: &str = "---\nzmdLooseSemicolons: true\n---\n";
    let source = "sequenceDiagram\nA->>B: foo(); bar(); baz(); B-->>A: pong\nNote over A,B: a; b";
    assert!(diagram::render_detailed(source, 120).is_err());
    let escaped = "sequenceDiagram\nA->>B: foo()&#59; bar()&#59; baz(); B-->>A: pong\nNote over A,B: a&#59; b";
    let out = render(&format!("{OPT_IN}{source}"), 120);
    assert_eq!(out, render(escaped, 120));
    assert!(
        out.contains("foo(); bar(); baz()") && out.contains("pong"),
        "{out}"
    );
    for malformed in [
        "A->>B: hello\nunknown",
        "participant A; unknown",
        "A->>B: hello; end",
        "A->>B: hello; deactivate B",
        "A->>B: hello; participant C; unknown",
    ] {
        let source = format!("{OPT_IN}sequenceDiagram\n{malformed}");
        assert!(diagram::render_detailed(&source, 120).is_err(), "{source}");
    }
}
