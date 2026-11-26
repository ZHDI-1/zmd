use std::{
    fs,
    io::{self, IsTerminal, Read, Write},
    path::{Path, PathBuf},
    process::ExitCode,
    time::Duration,
};

use clap::Parser;
use zmd::{
    app::{self, App},
    config::{Config, Osc66, Theme},
    navigation::{self, Positions},
    terminal::{self, Terminal},
};

#[derive(Parser)]
#[command(
    version,
    about,
    long_about = "Read Markdown in the terminal with Vim navigation, native terminal selection, CJK typography, and pure-text diagrams. Pass a file, a directory, or - for stdin."
)]
struct Args {
    /// Markdown file or directory. Use - to read standard input.
    path: Option<PathBuf>,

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

    /// Override the terminal text sizing capability probe.
    #[arg(long, value_enum)]
    osc66: Option<Osc66>,

    /// Override the theme for this session.
    #[arg(long, value_enum)]
    theme: Option<Theme>,

    /// Load a specific TOML configuration file.
    #[arg(long)]
    config: Option<PathBuf>,

    /// Disable live file watching.
    #[arg(long)]
    no_watch: bool,
}

fn run(args: Args) -> Result<(), Box<dyn std::error::Error>> {
    let mut config = Config::load(args.config.as_deref())?;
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
    let mut root = None;
    let (path, source) = match args.path.as_deref() {
        None if io::stdin().is_terminal() => {
            return Err(
                "pass a Markdown file, a directory, or pipe Markdown on standard input".into(),
            );
        }
        None => (None, read_stdin()?),
        Some(path) if path == Path::new("-") => (None, read_stdin()?),
        Some(path) if path.is_dir() => {
            let directory = navigation::canonical_path(path);
            let candidates = navigation::files(&directory);
            let picked = candidates
                .iter()
                .find(|file| {
                    file.parent() == Some(directory.as_path())
                        && file
                            .file_stem()
                            .is_some_and(|name| name.eq_ignore_ascii_case("README"))
                })
                .or(candidates.first());
            let picked = picked
                .cloned()
                .ok_or_else(|| format!("{} has no Markdown files", directory.display()))?;
            let source = read_file(&picked)?;
            root = Some(directory);
            (Some(picked), source)
        }
        Some(path) => (Some(path.to_path_buf()), read_file(path)?),
    };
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
        let result = app::headless(source, width.clamp(1, 4096), &config);
        if let Err(error) = io::stdout().lock().write_all(result.as_bytes())
            && error.kind() != io::ErrorKind::BrokenPipe
        {
            return Err(error.into());
        }
        return Ok(());
    }
    let mut terminal = Terminal::new(config.mouse_capture)?;
    let (capabilities, input) =
        terminal::probe(config.osc66, Duration::from_millis(config.probe_timeout_ms));
    if capabilities.enhanced_keys {
        terminal.enable_enhanced_keys()?;
    }
    let (width, height) = crossterm::terminal::size()?;
    let mut app = App::new(
        source,
        path,
        root,
        config,
        capabilities,
        (width.into(), height.into()),
        Positions::default(),
    );
    if let Some(theme) = args.theme {
        app.override_theme(theme);
    }
    app::run(app, terminal, &input)?;
    Ok(())
}

fn read_file(path: &Path) -> Result<String, Box<dyn std::error::Error>> {
    fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()).into())
}

fn read_stdin() -> io::Result<String> {
    let mut input = String::new();
    io::stdin().lock().read_to_string(&mut input)?;
    Ok(input)
}

fn main() -> ExitCode {
    match run(Args::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("zmd: {error}");
            ExitCode::FAILURE
        }
    }
}
