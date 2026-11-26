use zmd::{app::headless, config::Config};

#[test]
fn bilingual_layout_in_four_pane_widths() {
    let input = include_str!("fixtures/layout.md");
    let snapshots = [
        (60, include_str!("snapshots/layout-60.txt")),
        (80, include_str!("snapshots/layout-80.txt")),
        (100, include_str!("snapshots/layout-100.txt")),
        (140, include_str!("snapshots/layout-140.txt")),
    ];
    for (width, expected) in snapshots {
        let output = headless(input.to_owned(), width, &Config::default());
        assert_eq!(output, expected, "{width} columns");
    }
}
