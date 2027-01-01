//! Run in separate processes with `cargo run --release --example layout_bench -- on`
//! and `off`. The output is TSV. Times include synchronous App work, not terminal I/O.
use std::time::Instant;
use zmd::{app::App, config::Config, navigation::Positions, terminal::Capabilities};

fn main() {
    let enabled = match std::env::args().nth(1).as_deref() {
        Some("on") => true,
        Some("off") => false,
        _ => panic!("expected on or off"),
    };
    let mut source = String::new();
    for i in 0..500 {
        source.push_str(&format!("# Section {i}\n\nMixed 中文 with **emphasis** and [a link](https://example.org/{i}).\n\n- Item {i}\n- More text\n\n"));
        if i % 10 == 0 {
            source.push_str("| Header | Value |\n|---|---|\n| row | 中文 mixed |\n\n");
        }
    }
    source.push_str("# End\n\nLast needle\n");
    let mut app = App::new(
        source,
        None,
        None,
        Config::default(),
        Capabilities::default(),
        (96, 32),
        Positions::new(None),
    );
    app.set_layout_cache_enabled(enabled);
    println!("enabled\tsample\top\tmicros\trows\thits\tmisses\tbypassed\tbytes");
    for n in 0..11 {
        app.key("g");
        app.key("g");
        for op in ["fold", "open", "narrow", "wide", "search"] {
            let start = Instant::now();
            match op {
                "fold" | "open" => {
                    app.key("Tab");
                }
                "narrow" => app.resize(60, 32),
                "wide" => app.resize(96, 32),
                _ => {
                    app.start_search("needle");
                }
            }
            let us = start.elapsed().as_micros();
            let stats = app.layout_stats();
            println!(
                "{enabled}\t{n}\t{op}\t{us}\t{}\t{}\t{}\t{}\t{}",
                app.lines.len(),
                stats.hits,
                stats.misses,
                stats.bypassed,
                stats.bytes
            );
        }
    }
}
