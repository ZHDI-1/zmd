use std::fs;

use zmd::{
    app::App,
    config::{Config, TableStyle},
    navigation::{Position, Positions},
    terminal::Capabilities,
};

fn glyph(app: &App) -> &str {
    let mut end = 0;
    app.active_line()
        .content
        .iter()
        .find(|g| {
            end += g.width();
            end > app.cursor.col
        })
        .unwrap()
        .text
        .as_str()
}

fn reader(input: String, width: usize) -> App {
    App::new(
        input,
        None,
        None,
        Config::default(),
        Capabilities::default(),
        (width, 12),
        Positions::new(None),
    )
}

#[test]
fn jump_history_and_resize_restore_the_character_inside_a_wrapped_row() {
    let source = format!(
        "# First\n\n{}始点 trailing words\n\n# Second\n\n{}終点 trailing words\n",
        "prefix ".repeat(18),
        "next ".repeat(21),
    );
    let mut app = reader(source.clone(), 35);
    app.start_search("始");
    assert_eq!(glyph(&app), "始");
    app.key("]");
    app.key("h");
    assert_eq!(app.source_line(), 5);
    app.start_search("終");
    app.resize(71, 12);
    assert_eq!(glyph(&app), "終");
    app.key("Ctrl-o");
    assert_eq!(glyph(&app), "始");
    app.resize(27, 12);
    app.key("Ctrl-i");
    assert_eq!(glyph(&app), "終");
    assert!(app.reload(format!("intro\n\n{source}")));
    assert_eq!(glyph(&app), "終");
    assert_eq!(app.source_line(), 9);
}

#[test]
fn sticky_column_clamps_to_wide_glyph_then_recovers_through_short_and_blank_rows() {
    let mut app = reader("~~~text\nabcdefg\n中文界\n\nx\nabcdefg\n~~~\n".into(), 42);
    app.start_search("f");
    assert_eq!(app.cursor.col, 5);
    app.key("j");
    assert_eq!(app.cursor.col, 4);
    assert_eq!(glyph(&app), "界");
    app.key("j");
    assert_eq!(app.cursor.col, 0);
    app.key("j");
    assert_eq!(app.cursor.col, 0);
    app.key("j");
    assert_eq!(app.cursor.col, 5);
    assert_eq!(glyph(&app), "f");
}

#[test]
fn auto_cards_reopen_and_reflow_into_the_same_field_and_byte_in_the_grid() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("table.md");
    let state = dir.path().join("state");
    let input = format!(
        "| Key | Left | Right |\n| --- | --- | --- |\n| item | {}左 | {}右 |\n",
        "alpha ".repeat(9),
        "bravo ".repeat(9),
    );
    fs::write(&path, &input).unwrap();
    let open = |width, table_style| {
        App::new(
            input.clone(),
            Some(path.clone()),
            None,
            Config {
                live_reload: false,
                table_style,
                ..Config::default()
            },
            Capabilities::default(),
            (width, 18),
            Positions::new(Some(state.clone())),
        )
    };
    let mut app = open(26, TableStyle::Auto);
    app.start_search("右");
    assert!(app.active_line().table_cards);
    assert_eq!(glyph(&app), "右");
    app.save().unwrap();
    let saved = Positions::new(Some(state.clone())).get(&path);
    let field = saved.table_field.unwrap();
    assert_eq!(field.column, 2);
    assert!(!field.label);
    assert_eq!(saved.text_byte, Some("bravo ".len() * 9));

    let mut reopened = open(43, TableStyle::Cards);
    assert_eq!(glyph(&reopened), "右");
    reopened.resize(32, 18);
    assert_eq!(glyph(&reopened), "右");
    let grid = open(150, TableStyle::Grid);
    assert!(!grid.active_line().table_cards);
    assert_eq!(glyph(&grid), "右");
    app.resize(150, 18);
    assert!(!app.active_line().table_cards);
    assert_eq!(glyph(&app), "右");
    app.resize(26, 18);
    assert_eq!(glyph(&app), "右");
}

#[test]
fn card_label_and_value_have_distinct_byte_spaces_across_inline_and_stacked_layouts() {
    let source = "| ID | Label |\n| --- | --- |\n| 1 | Value |\n";
    let mut app = App::new(
        source.into(),
        None,
        None,
        Config {
            table_style: TableStyle::Cards,
            ..Config::default()
        },
        Capabilities::default(),
        (60, 12),
        Positions::new(None),
    );
    app.start_search("Label");
    assert_eq!(glyph(&app), "L");
    app.resize(21, 12);
    assert_eq!(glyph(&app), "L");
    app.start_search("Value");
    assert_eq!(glyph(&app), "V");
    app.resize(60, 12);
    assert_eq!(glyph(&app), "V");
    let legacy: Position = serde_json::from_str(r#"{"text_byte":7}"#).unwrap();
    assert_eq!(legacy.text_byte, Some(7));
    assert_eq!(legacy.table_field, None);
}

#[test]
fn visual_till_repeat_progresses_and_stays_on_wide_glyph_boundaries() {
    let mut app = reader("~~~text\na界,乙丙,丁戊,己\n~~~\n".into(), 42);
    app.start_search("界");
    app.key("h");
    app.key("v");
    app.key("t");
    app.key(",");
    assert_eq!(glyph(&app), "界");
    app.key(";");
    assert_eq!(glyph(&app), "丙");
    app.key(";");
    assert_eq!(glyph(&app), "戊");
    app.key(",");
    assert_eq!(glyph(&app), "丁");
    app.key(",");
    assert_eq!(glyph(&app), "乙");
}
