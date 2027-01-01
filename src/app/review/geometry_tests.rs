use super::App;
use crate::{
    config::{Alignment, CodeWidth, Config, TableStyle},
    navigation::Positions,
    terminal::Capabilities,
};

fn reader(width: usize, config: Config) -> App {
    let source = format!(
        "Review this block\n\n```text\n{}\n```\n\n| Id | Value |\n|---|---|\n| 1 | {} |\n\n```mermaid\nflowchart LR\nA[{}] --> B[{}]\n```\n\n$$\n{}\n$$\n",
        "X".repeat(160),
        "Y".repeat(150),
        "first node ".repeat(6),
        "second node ".repeat(6),
        "x+".repeat(69) + "x",
    );
    App::new(
        source,
        None,
        None,
        config,
        Capabilities::default(),
        (width, 35),
        Positions::new(None),
    )
}

fn assert_clear(app: &App) {
    let (rail_x, rail_width) = app.review_rail_rect().expect("wide rail");
    let side = app.sidebar_width();
    assert!((32..=40).contains(&rail_width));
    assert!(rail_x + rail_width + 3 <= app.width);
    for line in &app.lines {
        assert!(
            side + line.x + line.width + 4 <= rail_x,
            "source {} spans {}..{} with rail at {rail_x}",
            line.source,
            side + line.x,
            side + line.x + line.width
        );
    }
}

#[test]
fn natural_margin_rail_caps_breakouts_without_moving_prose() {
    let mut app = reader(180, Config::default());
    let frames = |app: &App| {
        app.lines
            .iter()
            .map(|line| (line.x, line.width))
            .collect::<Vec<_>>()
    };
    let original = frames(&app);
    assert!(original.iter().any(|(x, w)| x + w > 141));
    app.key("c");
    assert_clear(&app);
    assert_eq!(frames(&app)[0], original[0]);
    assert_eq!(app.review_rail_rect(), Some((141, 36)));
    assert!(
        app.lines
            .iter()
            .any(|line| line.content_width() >= 160 && line.horizontal_overflow() > 0)
    );
    app.key("a");
    app.key("Ctrl-s");
    assert_eq!(frames(&app), original);
    app.key("g");
    app.key("R");
    assert_clear(&app);
    app.resize(85, 35);
    assert!(app.review_rail_rect().is_none());
    app.resize(180, 35);
    assert_clear(&app);
    app.key("T");
    assert!(app.sidebar_width() > 0);
    assert_clear(&app);
    app.key("T");
    app.key("g");
    app.key("R");
    assert_eq!(frames(&app), original);
}

#[test]
fn reserved_and_natural_rails_protect_all_block_frames() {
    for alignment in [Alignment::Center, Alignment::Left, Alignment::Full] {
        for code_width in [CodeWidth::Measure, CodeWidth::Full] {
            let mut app = reader(
                150,
                Config {
                    alignment,
                    code_width,
                    table_style: TableStyle::Grid,
                    ..Config::default()
                },
            );
            app.key("c");
            for width in [150, 109, 173, 180, 232] {
                app.resize(width, 35);
                assert_clear(&app);
            }
        }
    }
}

#[test]
fn shrinking_a_pane_does_not_confirm_discard_or_lose_a_draft() {
    for already_prompted in [false, true] {
        let mut app = reader(80, Config::default());
        app.key("c");
        app.key("X");
        if already_prompted {
            app.key("Esc");
        }
        for (width, height) in [(23, 7), (22, 7), (1, 1), (80, 24)] {
            app.resize(width, height);
            if width < 24 {
                app.paste_into_overlay("hidden");
                for key in ["Z", "Esc", "Esc"] {
                    app.key(key);
                }
            }
            let (_, (x, y)) = crate::app::ui::frame(&app);
            assert!(x < width && y < height);
        }
        app.key("Ctrl-s");
        assert_eq!(app.reviews.first().map(|r| r.body.as_str()), Some("X"));
    }
}

#[test]
fn rail_keeps_active_draft_visible_above_readonly_cards() {
    let mut app = App::new(
        "first\n\nsecond".into(),
        None,
        None,
        Config::default(),
        Capabilities::default(),
        (140, 8),
        Positions::new(None),
    );
    for k in [
        "c", "a", "Enter", "b", "Enter", "c", "Enter", "d", "Ctrl-s", "g", "R", "j", "j", "c", "X",
    ] {
        app.key(k);
    }
    assert!(app.reviews_expanded);
    let (x, _) = app.review_rail_rect().unwrap();
    let (rows, cursor) = crate::app::ui::frame(&app);
    assert!(
        cursor.0 >= x && rows[cursor.1].base.contains('X'),
        "{cursor:?}"
    );
}
