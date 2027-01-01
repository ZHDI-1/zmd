use std::process::Command;
use zmd::{config::Config, update};

const MANUAL_EN: &str = include_str!("../man/zmd.1");
const MANUAL_ZH: &str = include_str!("../man/zh_CN/zmd.1");

#[test]
fn embedded_manual_follows_unix_locale_without_config_or_terminal() {
    let temp = tempfile::tempdir().unwrap();
    std::fs::create_dir(temp.path().join("zmd")).unwrap();
    std::fs::write(temp.path().join("zmd/config.toml"), "malformed = [").unwrap();

    let en = Command::new(env!("CARGO_BIN_EXE_zmd"))
        .env("XDG_CONFIG_HOME", temp.path())
        .env("LC_ALL", "C")
        .env_remove("LC_MESSAGES")
        .env_remove("LANGUAGE")
        .env("LANG", "zh_CN.UTF-8")
        .arg("--man")
        .output()
        .unwrap();
    assert!(en.status.success());
    assert!(en.stderr.is_empty());
    assert_eq!(en.stdout, MANUAL_EN.as_bytes());

    let zh = Command::new(env!("CARGO_BIN_EXE_zmd"))
        .env("XDG_CONFIG_HOME", temp.path())
        .env("LC_ALL", "zh_CN.UTF-8")
        .arg("--man")
        .output()
        .unwrap();
    assert!(zh.status.success());
    assert!(zh.stderr.is_empty());
    assert_eq!(zh.stdout, MANUAL_ZH.as_bytes());
}

#[test]
fn install_man_writes_both_english_and_chinese_pages() {
    let temp = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_zmd"))
        .env("LC_ALL", "zh_CN.UTF-8")
        .arg("--install-man")
        .arg(temp.path())
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(
        std::fs::read(temp.path().join("man1/zmd.1")).unwrap(),
        update::MANUAL_EN
    );
    assert_eq!(
        std::fs::read(temp.path().join("zh_CN/man1/zmd.1")).unwrap(),
        update::MANUAL_ZH
    );
}

#[test]
fn changelog_flag_respects_locale_and_prints_without_ansi() {
    for (locale, expected) in [("C", update::CHANGELOG_EN), ("zh_CN.UTF-8", update::CHANGELOG_ZH)] {
        let output = Command::new(env!("CARGO_BIN_EXE_zmd"))
            .env("LC_ALL", locale)
            .arg("--changelog")
            .output()
            .unwrap();
        assert!(output.status.success());
        assert!(output.stderr.is_empty());
        assert_eq!(output.stdout, expected.as_bytes());
        assert!(!output.stdout.contains(&0x1b));
    }
}

fn verify_manual_config_schema(name: &str, manual: &str) {
    let entries = manual
        .split_once(".SH CONFIGURATION")
        .unwrap_or_else(|| panic!("{name}: missing .SH CONFIGURATION"))
        .1;
    let entries = entries
        .split_once(".SH FILES")
        .unwrap_or_else(|| panic!("{name}: missing .SH FILES"))
        .0;
    let defaults = entries
        .lines()
        .filter_map(|line| line.strip_prefix(".B "))
        .filter(|line| line.contains(" = "))
        .collect::<Vec<_>>()
        .join("\n")
        .replace("\\(dq", "\"");
    assert_eq!(
        toml::from_str::<Config>(&defaults)
            .unwrap_or_else(|e| panic!("{name}: defaults parse failed: {e}\n{defaults}")),
        Config::default(),
        "{name}: defaults do not match Config::default()"
    );
    let fields = include_str!("../src/config.rs")
        .split_once("pub struct Config {")
        .unwrap()
        .1
        .split_once('}')
        .unwrap()
        .0;
    for field in fields
        .lines()
        .filter_map(|line| line.trim().strip_prefix("pub "))
    {
        let key = field.split_once(':').unwrap().0;
        assert!(
            entries.lines().any(|l| l
                .strip_prefix(".B ")
                .and_then(|s| s.split_whitespace().next())
                == Some(key)),
            "{name}: missing config key {key}"
        );
    }
    for block in entries.split(".nf\n").skip(1) {
        let sample = block.split_once(".fi").unwrap().0;
        toml::from_str::<Config>(sample)
            .unwrap_or_else(|e| panic!("{name}: example TOML invalid: {e}\n{sample}"));
    }
}

#[test]
fn both_manuals_cover_config_schema_and_parse_as_defaults() {
    verify_manual_config_schema("man/zmd.1", MANUAL_EN);
    verify_manual_config_schema("man/zh_CN/zmd.1", MANUAL_ZH);
}
