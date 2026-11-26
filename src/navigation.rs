use std::{
    collections::{BTreeMap, HashMap},
    env, fs,
    io::{self, Write},
    os::fd::AsRawFd,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{LazyLock, mpsc},
    time::{Duration, Instant},
};

use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{
    config::Theme,
    document::{Anchor, Document, FoldState, HeadingKey},
    text::Target,
};

fn normalized(ch: char) -> char {
    match ch {
        '\u{3000}' | '\u{00a0}' | '\u{2007}' | '\u{202f}' => ' ',
        '、' | '﹑' => ',',
        '。' | '｡' => '.',
        '「' | '『' | '“' | '”' | '〝' | '〞' => '"',
        '‘' | '’' => '\'',
        '【' | '〔' => '[',
        '】' | '〕' => ']',
        '〈' | '《' => '<',
        '〉' | '》' => '>',
        '—' | '–' | '−' => '-',
        '\u{ff01}'..='\u{ff5e}' => char::from_u32(ch as u32 - 0xfee0).unwrap_or(ch),
        _ => ch,
    }
}

fn normalize(input: &str) -> String {
    input.chars().map(normalized).collect()
}

#[derive(Debug)]
pub struct Search {
    expression: Regex,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Hit {
    pub source: usize,
    pub bytes: std::ops::Range<usize>,
}

impl Search {
    pub fn new(query: &str) -> Result<Option<Self>, regex::Error> {
        if query.is_empty() {
            return Ok(None);
        }
        let (query, regexp) = query
            .strip_prefix("re:")
            .or_else(|| query.strip_prefix("\\v"))
            .map_or((query, false), |text| (text, true));
        if query.is_empty() {
            return Ok(None);
        }
        let pattern = if regexp {
            let mut pattern = String::new();
            for ch in query.chars() {
                let folded = normalized(ch);
                if folded != ch
                    && folded.is_ascii_punctuation()
                    && ".+*?()|[]{}^$\\-".contains(folded)
                {
                    pattern.push('\\');
                }
                pattern.push(folded);
            }
            pattern
        } else {
            regex::escape(&normalize(query))
        };
        RegexBuilder::new(&pattern)
            .case_insensitive(!query.chars().any(char::is_uppercase))
            .size_limit(2_000_000)
            .build()
            .map(|expression| Some(Self { expression }))
    }

    pub fn ranges(&self, input: &str) -> Vec<std::ops::Range<usize>> {
        if input.is_ascii() {
            return self
                .expression
                .find_iter(input)
                .map(|item| item.range())
                .collect();
        }
        let mut normalized_input = String::with_capacity(input.len());
        let mut bytes = Vec::with_capacity(input.len() + 1);
        for (i, ch) in input.char_indices() {
            let n = normalized(ch);
            normalized_input.push(n);
            bytes.extend(std::iter::repeat_n(i, n.len_utf8()));
        }
        bytes.push(input.len());
        self.expression
            .find_iter(&normalized_input)
            .map(|item| bytes[item.start()]..bytes[item.end()])
            .collect()
    }

    pub fn hits(&self, source: &str) -> Vec<Hit> {
        source
            .lines()
            .enumerate()
            .flat_map(|(index, line)| {
                self.ranges(line).into_iter().map(move |bytes| Hit {
                    source: index + 1,
                    bytes,
                })
            })
            .collect()
    }
}

pub fn fuzzy(query: &str, item: &str) -> Option<usize> {
    let query = normalize(query).to_lowercase();
    if query.is_empty() {
        return Some(0);
    }
    let item = normalize(item).to_lowercase();
    let mut chars = item.chars().enumerate();
    let mut gap = 0;
    let mut previous = None;
    for ch in query.chars().filter(|ch| !ch.is_whitespace()) {
        let (i, _) = chars.find(|(_, candidate)| *candidate == ch)?;
        gap += previous.map_or(i * 2, |prior| i - prior - 1);
        previous = Some(i);
    }
    Some(gap)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Position {
    pub anchor: Anchor,
    pub folds: Vec<(HeadingKey, bool)>,
    pub marks: BTreeMap<char, Anchor>,
    pub theme: Option<Theme>,
}

impl Position {
    pub fn with_folds(mut self, state: &FoldState) -> Self {
        self.folds = state
            .0
            .iter()
            .map(|(key, closed)| (key.clone(), *closed))
            .collect();
        self.folds
            .sort_by(|(a, _), (b, _)| (&a.title, a.occurrence).cmp(&(&b.title, b.occurrence)));
        self
    }
}

pub fn document_key(path: &Path) -> String {
    let canonical = canonical_path(path);
    format!(
        "{:x}",
        Sha256::digest(canonical.as_os_str().as_encoded_bytes())
    )
}

pub fn canonical_path(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| {
        env::current_dir().map_or_else(|_| path.to_path_buf(), |cwd| cwd.join(path))
    })
}

pub struct Positions {
    file: Option<PathBuf>,
    original: HashMap<String, Position>,
    pending: HashMap<String, Position>,
}

impl Default for Positions {
    fn default() -> Self {
        let path = env::var_os("XDG_STATE_HOME")
            .filter(|p| !p.is_empty())
            .map(PathBuf::from)
            .or_else(|| dirs::home_dir().map(|home| home.join(".local/state")))
            .map(|p| p.join("zmd/positions.json"));
        Self::new(path)
    }
}

impl Positions {
    pub fn new(file: Option<PathBuf>) -> Self {
        let original = file.as_deref().and_then(Self::read).unwrap_or_default();
        Self {
            file,
            original,
            pending: HashMap::new(),
        }
    }

    fn read(path: &Path) -> Option<HashMap<String, Position>> {
        serde_json::from_slice(&fs::read(path).ok()?).ok()
    }

    pub fn get(&self, path: &Path) -> Position {
        let key = document_key(path);
        self.pending
            .get(&key)
            .or_else(|| self.original.get(&key))
            .cloned()
            .unwrap_or_default()
    }

    pub fn record(&mut self, path: &Path, position: Position) {
        self.pending.insert(document_key(path), position);
    }

    pub fn save(&self) -> io::Result<()> {
        let Some(path) = &self.file else {
            return Ok(());
        };
        if self.pending.is_empty() {
            return Ok(());
        }
        let directory = path
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        fs::create_dir_all(directory)?;
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(directory.join("positions.lock"))?;
        // The lock is released when this file descriptor is dropped.
        loop {
            if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX) } == 0 {
                break;
            }
            let error = io::Error::last_os_error();
            if error.kind() != io::ErrorKind::Interrupted {
                return Err(error);
            }
        }
        let mut merged = Self::read(path).unwrap_or_default();
        merged.extend(self.pending.clone());
        let output = directory.join(format!(".positions-{}.tmp", std::process::id()));
        let result = (|| {
            let mut file = fs::File::create(&output)?;
            serde_json::to_writer(&mut file, &merged)?;
            file.write_all(b"\n")?;
            file.sync_all()?;
            fs::rename(&output, path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(output);
        }
        result
    }
}

pub struct LiveReload {
    _watcher: RecommendedWatcher,
    path: PathBuf,
    events: mpsc::Receiver<notify::Result<notify::Event>>,
    deadline: Option<Instant>,
    hash: [u8; 32],
}

impl LiveReload {
    pub fn new(path: &Path, source: &str) -> notify::Result<Self> {
        let (send, events) = mpsc::channel();
        let mut watcher = notify::recommended_watcher(move |event| {
            let _ = send.send(event);
        })?;
        let path = canonical_path(path);
        let directory = path.parent().unwrap_or(Path::new("."));
        watcher.watch(directory, RecursiveMode::NonRecursive)?;
        Ok(Self {
            _watcher: watcher,
            path,
            events,
            deadline: None,
            hash: Sha256::digest(source).into(),
        })
    }

    pub fn changed(&mut self, now: Instant) -> io::Result<Option<String>> {
        for event in self.events.try_iter() {
            if event.is_ok_and(|event| {
                !matches!(event.kind, EventKind::Access(_))
                    && (event.need_rescan() || event.paths.iter().any(|path| path == &self.path))
            }) {
                self.deadline = Some(now + Duration::from_millis(120));
            }
        }
        if self.deadline.is_none_or(|time| now < time) {
            return Ok(None);
        }
        self.deadline = None;
        let source = match fs::read_to_string(&self.path) {
            Ok(source) => source,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                self.deadline = Some(now + Duration::from_millis(350));
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        Ok(self.accept(source))
    }

    pub fn accept(&mut self, source: String) -> Option<String> {
        let hash: [u8; 32] = Sha256::digest(&source).into();
        if hash == self.hash {
            return None;
        }
        self.hash = hash;
        Some(source)
    }
}

pub fn markdown_path(path: &Path) -> bool {
    path.extension().and_then(|s| s.to_str()).is_some_and(|s| {
        ["md", "markdown", "mdown", "mkd", "mdx"]
            .iter()
            .any(|ext| s.eq_ignore_ascii_case(ext))
    })
}

pub fn files(directory: &Path) -> Vec<PathBuf> {
    let mut files: Vec<_> = ignore::WalkBuilder::new(directory)
        .require_git(false)
        .build()
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_type()
                .is_some_and(|kind| kind.is_file() || kind.is_symlink())
                && markdown_path(entry.path())
        })
        .map(|entry| entry.into_path())
        .collect();
    files.sort();
    files
}

fn unescape(raw: &str) -> String {
    let mut data = Vec::with_capacity(raw.len());
    let mut rest = raw.as_bytes();
    while !rest.is_empty() {
        if let [b'%', a, b, next @ ..] = rest
            && let (Some(a), Some(b)) = (char::from(*a).to_digit(16), char::from(*b).to_digit(16))
        {
            data.push((a * 16 + b) as u8);
            rest = next;
        } else {
            data.push(rest[0]);
            rest = &rest[1..];
        }
    }
    String::from_utf8_lossy(&data).into_owned()
}

#[derive(Debug, PartialEq, Eq)]
pub enum Destination {
    Anchor(String),
    Document(PathBuf, Option<String>),
    Editor(PathBuf, usize),
    External(String),
    File(PathBuf),
    Footnote(String),
    Unsupported,
}

static SCHEME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z][A-Za-z0-9+.-]*:").unwrap());
static LINE_FRAGMENT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^L?(\d+)(?:-L?\d+)?$").unwrap());

pub fn destination(
    target: &Target,
    location: Option<&Path>,
    wiki_files: &[PathBuf],
) -> Destination {
    let raw = target.label();
    if matches!(target, Target::Footnote(_)) {
        return Destination::Footnote(raw.to_owned());
    }
    let directory = location
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .or_else(|| env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."));
    if let Some((name, suffix)) = raw.rsplit_once(':')
        && !name.is_empty()
        && !name.contains([':', '#'])
        && let Ok(line) = suffix.parse::<usize>()
        && Path::new(name).extension().is_some()
    {
        return Destination::Editor(directory.join(unescape(name)), line.max(1));
    }
    if SCHEME.is_match(raw) {
        return if ["http:", "https:", "mailto:", "ftp:", "file:"]
            .iter()
            .any(|prefix| {
                raw.get(..prefix.len())
                    .is_some_and(|s| s.eq_ignore_ascii_case(prefix))
            }) {
            Destination::External(raw.into())
        } else {
            Destination::Unsupported
        };
    }
    let (name, fragment) = raw.split_once('#').map_or((raw, None), |(name, fragment)| {
        (name, Some(unescape(fragment)))
    });
    if name.is_empty() {
        return fragment.map_or(Destination::Unsupported, Destination::Anchor);
    }
    let mut path = directory.join(unescape(name));
    if matches!(target, Target::Wiki(_)) {
        if path.extension().is_none() {
            path.set_extension("md");
        }
        if !path.exists()
            && let Some(found) = wiki_files
                .iter()
                .find(|file| file.file_stem() == path.file_stem())
        {
            path.clone_from(found);
        }
    }
    if markdown_path(&path) || matches!(target, Target::Wiki(_)) {
        return Destination::Document(path, fragment);
    }
    if let Some(line) = fragment
        .as_deref()
        .and_then(|text| LINE_FRAGMENT.captures(text))
        .and_then(|capture| capture[1].parse::<usize>().ok())
    {
        return Destination::Editor(path, line.max(1));
    }
    Destination::File(path)
}

pub fn anchor_line(doc: &Document, fragment: &str) -> Option<usize> {
    let stripped = fragment.trim_start_matches('#');
    if let Some(line) = LINE_FRAGMENT
        .captures(stripped)
        .and_then(|cap| cap[1].parse().ok())
    {
        return Some(line);
    }
    let mut slug = comrak::Anchorizer::new();
    let slugified = slug.anchorize(stripped.to_owned());
    doc.sections
        .iter()
        .find(|section| {
            section.slug == stripped
                || section.slug == slugified
                || doc.folds[section.fold]
                    .key
                    .title
                    .eq_ignore_ascii_case(stripped)
        })
        .map(|section| *doc.folds[section.fold].lines.start())
}

pub fn editor_command(setting: &str, path: &Path, line: usize) -> io::Result<Command> {
    let words = shlex::split(setting)
        .filter(|words| !words.is_empty())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid editor command"))?;
    let mut command = Command::new(&words[0]);
    command.args(&words[1..]);
    let basename = Path::new(&words[0])
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("");
    let mut with_line = path.as_os_str().to_os_string();
    with_line.push(format!(":{line}"));
    match basename {
        "hx" | "helix" => {
            command.arg(with_line);
        }
        "zed" | "zeditor" => {
            command.arg("--wait").arg(with_line);
        }
        "code" | "code-insiders" | "codium" => {
            command.arg("--wait").arg("--goto").arg(with_line);
        }
        _ => {
            command.arg(format!("+{line}")).arg(path);
        }
    }
    Ok(command)
}

pub fn edit(path: &Path, line: usize) -> io::Result<()> {
    let setting = env::var("VISUAL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| env::var("EDITOR").ok().filter(|s| !s.trim().is_empty()))
        .unwrap_or_else(|| "vi".into());
    let mut command = editor_command(&setting, path, line)?;
    if let Ok(tty) = fs::File::open("/dev/tty") {
        command.stdin(Stdio::from(tty));
    }
    let status = command.status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("editor exited with {status}")))
    }
}

pub fn tmux_hook(args: &[String], path: &Path, line: usize) -> io::Result<bool> {
    let Some((program, args)) = args.split_first().filter(|_| env::var_os("TMUX").is_some()) else {
        return Ok(false);
    };
    let line = line.to_string();
    let pane = env::var("TMUX_PANE").unwrap_or_default();
    let status = Command::new(program)
        .args(args.iter().map(|arg| {
            arg.replace("{file}", &path.to_string_lossy())
                .replace("{line}", &line)
                .replace("{pane}", &pane)
        }))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if status.success() {
        Ok(true)
    } else {
        Err(io::Error::other(format!("tmux hook exited with {status}")))
    }
}
