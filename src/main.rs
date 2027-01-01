use std::{
    ffi::OsString,
    fs,
    io::{self, IsTerminal, Read, Write},
    ops::RangeInclusive,
    path::{Path, PathBuf},
    process::ExitCode,
    time::Duration,
};

use clap::{CommandFactory, Parser};
use zmd::{
    app::{self, App},
    config::{
        Alignment, CardStyle, CheckUpdates, CodeLinks, Config, HeadingMarkers, Icons, ListSpacing,
        MathGlyphs, Osc66, RuleStyle, TableBorder, TableStyle, Theme,
    },
    locale::Lang,
    navigation::{self, Destination, Positions},
    terminal::{self, Terminal},
    text::Target,
    update,
};

#[derive(Parser)]
#[command(
    version,
    about,
    long_about = "Read Markdown in the terminal with Vim navigation, native terminal selection, CJK typography, and pure-text diagrams. Pass a file, a directory, or - for stdin."
)]
struct Args {
    /// Print the zmd(1) manual in roff format (locale-aware EN/ZH) for man -l -.
    #[arg(long, exclusive = true)]
    man: bool,

    /// Install both English and Chinese zmd(1) manuals to DIR (default: ~/.local/share/man).
    #[arg(long, value_name = "DIR", num_args = 0..=1, default_missing_value = "", exclusive = true)]
    install_man: Option<PathBuf>,

    /// Print the embedded changelog (locale-aware EN/ZH) and exit.
    #[arg(long, exclusive = true)]
    changelog: bool,

    /// Check crates.io for a newer release, show install method and changelog, and exit.
    #[arg(long, exclusive = true)]
    check_update: bool,

    /// Markdown or source files, or directories. Use - to read standard input.
    paths: Vec<PathBuf>,

    /// Open source links in the reader or an editor.
    #[arg(long, value_enum)]
    code_links: Option<CodeLinks>,

    /// Base directory for relative links when reading standard input.
    #[arg(long)]
    base: Option<PathBuf>,

    /// Editor command for the session.
    #[arg(long)]
    editor: Option<String>,

    /// Render plain text and exit. Implied when stdout is not a terminal.
    #[arg(long, alias = "plain")]
    headless: bool,

    /// Set the output width in columns. Implies --headless.
    #[arg(long, value_parser = clap::value_parser!(u16).range(1..=4096))]
    width: Option<u16>,

    /// Opt in to terminal mouse reporting.
    #[arg(long, conflicts_with = "no_mouse")]
    mouse: bool,

    /// Leave the mouse available for native selection.
    #[arg(long)]
    no_mouse: bool,

    /// Reduce styled mathematical alphabets to portable letters in formulas.
    #[arg(long, value_enum)]
    math_glyphs: Option<MathGlyphs>,

    /// Enable Enter on display math for a local Kitty preview (optional Python MathText).
    #[arg(long)]
    kitty_math: bool,

    /// Override the terminal text sizing capability probe.
    #[arg(long, value_enum)]
    osc66: Option<Osc66>,

    /// Override the theme for this session.
    #[arg(long, value_enum)]
    theme: Option<Theme>,

    /// Override the icon style (nerd, unicode, ascii).
    #[arg(long, value_enum)]
    icons: Option<Icons>,

    /// Override the horizontal rule style (tapered, diamond, dot).
    #[arg(long, value_enum)]
    rule_style: Option<RuleStyle>,

    /// Override the heading prefix marker preset (square, rounded, diamond, circle).
    #[arg(long, value_enum)]
    heading_markers: Option<HeadingMarkers>,

    /// Override the table rendering mode (auto, grid, cards).
    #[arg(long, value_enum)]
    table_style: Option<TableStyle>,

    /// Override the grid table border style (booktabs, minimal, box).
    #[arg(long, value_enum)]
    table_border: Option<TableBorder>,

    /// Override the maximum card view width in columns.
    #[arg(long, value_parser = clap::value_parser!(u16).range(20..=4096))]
    card_width: Option<u16>,

    /// Override card view horizontal alignment (center, left, full).
    #[arg(long, value_enum)]
    card_align: Option<Alignment>,

    /// Override card view style (rule, bands).
    #[arg(long, value_enum)]
    card_style: Option<CardStyle>,

    /// Override list item spacing (structural, source, wrapped).
    #[arg(long, value_enum)]
    list_spacing: Option<ListSpacing>,

    /// Load a specific TOML configuration file.
    #[arg(long)]
    config: Option<PathBuf>,

    /// Disable live file watching.
    #[arg(long)]
    no_watch: bool,

    /// Disable background update checks and post-update changelog popups for this session.
    #[arg(long)]
    no_update_check: bool,

    /// Disable clean stepped indentation under headings.
    #[arg(long)]
    no_section_indent: bool,

    /// Disable 1/8-height top micro-rules before H2/H3 sections.
    #[arg(long)]
    no_section_rule: bool,
}

fn run(args: Args, start: Option<Start>) -> Result<(), Box<dyn std::error::Error>> {
    let lang = Lang::detect();
    if args.man {
        return match io::stdout().lock().write_all(update::manual_bytes(lang)) {
            Err(e) if e.kind() != io::ErrorKind::BrokenPipe => Err(e.into()),
            _ => Ok(()),
        };
    }
    if let Some(dir) = args.install_man.as_deref() {
        let target = (!dir.as_os_str().is_empty()).then_some(dir);
        let installed = update::install_manuals(target)?;
        let msg = match lang {
            Lang::En => format!(
                "Installed English and Chinese zmd(1) manuals:\n  {}\n  {}\nRun `man zmd` to read.\n",
                installed.en_path.display(),
                installed.zh_path.display(),
            ),
            Lang::Zh => format!(
                "已安装中英文 zmd(1) 手册:\n  {}\n  {}\n运行 `man zmd` 即可查看。\n",
                installed.en_path.display(),
                installed.zh_path.display(),
            ),
        };
        return match io::stdout().lock().write_all(msg.as_bytes()) {
            Err(e) if e.kind() != io::ErrorKind::BrokenPipe => Err(e.into()),
            _ => Ok(()),
        };
    }
    if args.changelog {
        let body = update::embedded_changelog(lang);
        return match io::stdout().lock().write_all(body.as_bytes()) {
            Err(e) if e.kind() != io::ErrorKind::BrokenPipe => Err(e.into()),
            _ => Ok(()),
        };
    }
    if args.check_update {
        let report = update::run_cli_check_update(lang)?;
        return match io::stdout().lock().write_all(report.as_bytes()) {
            Err(e) if e.kind() != io::ErrorKind::BrokenPipe => Err(e.into()),
            _ => Ok(()),
        };
    }
    let mut config = Config::load(args.config.as_deref())?;
    if let Some(theme) = args.theme {
        config.theme = theme;
    }
    if let Some(icons) = args.icons {
        config.icons = icons;
    }
    if let Some(rule_style) = args.rule_style {
        config.rule_style = rule_style;
    }
    if let Some(heading_markers) = args.heading_markers {
        config.heading_markers = heading_markers;
    }
    if let Some(table_style) = args.table_style {
        config.table_style = table_style;
    }
    if let Some(table_border) = args.table_border {
        config.table_border = table_border;
    }
    if let Some(card_width) = args.card_width {
        config.card_width = usize::from(card_width);
    }
    if let Some(card_align) = args.card_align {
        config.card_align = card_align;
    }
    if let Some(card_style) = args.card_style {
        config.card_style = card_style;
    }
    if let Some(list_spacing) = args.list_spacing {
        config.list_spacing = list_spacing;
    }
    if let Some(glyphs) = args.math_glyphs {
        config.math_glyphs = glyphs;
    }
    config.kitty_math |= args.kitty_math;
    if let Some(osc66) = args.osc66 {
        config.osc66 = osc66;
    }
    if args.mouse {
        config.mouse_capture = true;
    }
    if args.no_mouse {
        config.mouse_capture = false;
    }
    if args.no_watch {
        config.live_reload = false;
    }
    if args.no_update_check {
        config.check_updates = CheckUpdates::Off;
    }
    if args.no_section_indent {
        config.section_indent = false;
    }
    if args.no_section_rule {
        config.section_rule = false;
    }
    if let Some(mode) = args.code_links {
        config.code_links = mode;
    }
    if let Some(editor) = args.editor {
        config.editor = Some(editor);
    }
    let cwd = std::env::current_dir()?;
    let mut targets = args
        .paths
        .iter()
        .map(|path| input_target(path, &cwd))
        .collect::<Result<Vec<_>, _>>()?;
    let (input, root) = match targets.first_mut() {
        None if io::stdin().is_terminal() => {
            return Err("pass a file, a directory, or pipe Markdown on standard input".into());
        }
        None => (None, args.base),
        Some(target) if target.path == Path::new("-") => (None, args.base),
        Some(target) if target.path.is_dir() => {
            let directory = navigation::canonical_path(&target.path);
            let picked = navigation::directory_readme(&directory)
                .or_else(|| navigation::files(&directory).into_iter().next())
                .ok_or_else(|| format!("{} has no Markdown files", directory.display()))?;
            target.path = picked;
            (Some(&*target), Some(directory))
        }
        Some(target) => (Some(&*target), None),
    };
    let path = input.map(|input| input.path.clone());
    let source = if let Some(path) = &path {
        read_file(path)?
    } else {
        read_stdin()?
    };
    let range = input.and_then(|target| target.range.clone());
    let fragment = input.and_then(|target| target.fragment.as_deref());
    if args.headless
        || args.width.is_some()
        || !io::stdout().is_terminal()
        || fs::File::open("/dev/tty").is_err()
    {
        let width = args
            .width
            .map(usize::from)
            .or_else(|| std::env::var("COLUMNS").ok()?.parse().ok())
            .or_else(|| {
                crossterm::terminal::size()
                    .ok()
                    .map(|(width, _)| usize::from(width))
            })
            .unwrap_or(80);
        let width = width.clamp(1, 4096);
        let mut writer = io::BufWriter::new(io::stdout().lock());
        let result = if path.as_deref().is_none_or(navigation::markdown_path) {
            app::write_headless(source, width, &config, &mut writer)
        } else {
            let doc = App::parse_input(source, path.as_deref(), range, &config);
            app::write_headless_document(&doc, width, &config, &mut writer)
        };
        if let Err(error) = result.and_then(|()| writer.flush())
            && error.kind() != io::ErrorKind::BrokenPipe
        {
            return Err(error.into());
        }
        return Ok(());
    }
    let doc = App::parse_input(source, path.as_deref(), None, &config);
    terminal::install_signal_handlers()?;
    let default_panic = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        terminal::panic_teardown();
        default_panic(info);
    }));
    let mut terminal = Terminal::new(config.mouse_capture)?;
    let (capabilities, input) =
        terminal::probe(config.osc66, Duration::from_millis(config.probe_timeout_ms));
    if let Some(signal) = terminal::pending_signal() {
        let _ = terminal.suspend();
        terminal::reraise(signal);
    }
    if capabilities.enhanced_keys {
        terminal.enable_enhanced_keys()?;
    }
    let (width, height) = crossterm::terminal::size()?;
    let mut app = App::from_document(
        doc,
        path,
        root,
        config,
        capabilities,
        (width.into(), height.into()),
        Positions::default(),
    );
    app.init_updates(args.no_update_check);
    if let Some(theme) = args.theme {
        app.override_theme(theme);
    }
    let line = match start {
        Some(Start::Line(line)) => Some(line),
        _ => fragment
            .and_then(|value| navigation::anchor_line(&app.doc, value))
            .or_else(|| range.as_ref().map(|range| *range.start())),
    };
    if let Some(line) = line {
        app.start_at(line, range);
    } else if let Some(fragment) = fragment {
        app.start_at_anchor(fragment);
    }
    if let Some(Start::Pattern(pattern)) = start {
        app.start_search(&pattern);
    }
    if !targets.is_empty() {
        app.set_session_files(
            targets
                .iter()
                .filter(|target| target.path != Path::new("-"))
                .map(|target| target.path.clone())
                .collect(),
        );
    }
    app::run(app, terminal, &input)?;
    Ok(())
}

fn read_file(path: &Path) -> Result<String, Box<dyn std::error::Error>> {
    navigation::read_regular_file(path, navigation::MAX_DOCUMENT_BYTES)
        .map_err(|error| format!("{}: {error}", path.display()).into())
}

fn read_stdin() -> io::Result<String> {
    let mut input = String::new();
    io::stdin().lock().read_to_string(&mut input)?;
    Ok(input)
}

struct InputTarget {
    path: PathBuf,
    fragment: Option<String>,
    range: Option<RangeInclusive<usize>>,
}

fn input_target(path: &Path, cwd: &Path) -> Result<InputTarget, String> {
    let literal = || InputTarget {
        path: path.to_path_buf(),
        fragment: None,
        range: None,
    };
    if path.exists() || path == Path::new("-") {
        return Ok(literal());
    }
    let Some(raw) = path.to_str() else {
        return Ok(literal());
    };
    match navigation::destination_with_mode(
        &Target::Link(raw.into()),
        None,
        Some(cwd),
        &[],
        CodeLinks::Reader,
    ) {
        Destination::Document(path, fragment) => Ok(InputTarget {
            path,
            fragment,
            range: None,
        }),
        Destination::Source(path, range) => Ok(InputTarget {
            path,
            fragment: None,
            range,
        }),
        Destination::Directory(path) | Destination::File(path) => Ok(InputTarget {
            path,
            fragment: None,
            range: None,
        }),
        Destination::Unsupported
            if raw
                .get(..7)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case("file://")) =>
        {
            Err(format!("Unsupported file URI: {raw}"))
        }
        _ => Ok(literal()),
    }
}

enum Start {
    Line(usize),
    Pattern(String),
}

fn extract_start() -> (Vec<OsString>, Option<Start>) {
    let mut args = std::env::args_os();
    let mut parsed: Vec<_> = args.next().into_iter().collect();
    let mut start = None;
    let command = Args::command();
    while let Some(arg) = args.next() {
        if arg == "--" {
            parsed.push(arg);
            parsed.extend(args);
            break;
        }
        if let Some(value) = arg.to_str().and_then(|s| s.strip_prefix('+')) {
            if let Some(pattern) = value.strip_prefix('/') {
                start = Some(Start::Pattern(pattern.into()));
                continue;
            }
            if let Ok(line) = value.parse::<usize>() {
                start = Some(Start::Line(line));
                continue;
            }
        }
        let takes_value = arg
            .to_str()
            .and_then(|s| s.strip_prefix("--"))
            .is_some_and(|option| {
                command
                    .get_arguments()
                    .any(|arg| arg.get_long() == Some(option) && arg.get_action().takes_values())
            });
        parsed.push(arg);
        if takes_value {
            parsed.extend(args.next());
        }
    }
    (parsed, start)
}

fn main() -> ExitCode {
    let (args, start) = extract_start();
    let args = match Args::try_parse_from(args) {
        Ok(args) => args,
        Err(error) => {
            if error.use_stderr() {
                eprint!("{}", zmd::text::safe(&error.to_string()).replace('\t', " "));
            } else {
                let _ = error.print();
            }
            return ExitCode::from(error.exit_code() as u8);
        }
    };
    match run(args, start) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let error = zmd::text::safe(&error.to_string()).replace(['\n', '\r', '\t'], " ");
            eprintln!("zmd: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manual_lists_all_cli_options_and_choices() {
        let manual = include_str!("../man/zmd.1").replace("\\-", "-");
        let mut command = Args::command();
        command.build();
        for arg in command.get_arguments() {
            let Some(long) = arg.get_long() else { continue };
            let option = format!("--{long}");
            assert!(manual.lines().any(|line| line.starts_with(".B ") && line.split_whitespace().any(|word| word.trim_end_matches(',') == option)), "missing {option}");
            for value in arg.get_possible_values() {
                assert!(manual.contains(value.get_name()), "{option} {}", value.get_name());
            }
        }
    }
}
