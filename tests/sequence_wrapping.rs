use zmd::{diagram, text};

#[test]
fn sequence_headers_do_not_leave_one_letter_on_the_last_line() {
    let source = "sequenceDiagram\nparticipant T3 as ABCDEFGHIJKLMNOPQRSTUVWXY\nT3->>T3: ping";
    let rows = diagram::render_detailed(source, 140).unwrap();
    let labels: Vec<_> = rows
        .iter()
        .map(|row| row.iter().map(|s| s.text.as_str()).collect::<String>())
        .map(|row| {
            row.chars()
                .filter(char::is_ascii_uppercase)
                .collect::<String>()
        })
        .filter(|label| !label.is_empty())
        .collect();
    assert!(labels.len() >= 2, "{labels:?}");
    assert_eq!(labels[..2].concat(), "ABCDEFGHIJKLMNOPQRSTUVWXY");
    assert!(text::width(&labels[0]).abs_diff(text::width(&labels[1])) <= 1);
}
