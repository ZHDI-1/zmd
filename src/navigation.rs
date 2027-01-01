use std::{
    collections::{BTreeMap, HashMap},
    env, fs,
    io::{self, Read, Write},
    ops::RangeInclusive,
    os::fd::AsRawFd,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc, LazyLock, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{
    char_tables,
    config::{CodeLinks, Config, Theme},
    document::{Anchor, Document, FoldState, HeadingKey},
    review::ReviewComment,
    text::Target,
};

pub const MAX_DOCUMENT_BYTES: usize = 64 * 1024 * 1024;

pub fn read_regular_file(path: &Path, max_bytes: usize) -> io::Result<String> {
    String::from_utf8(read_regular_bytes(path, max_bytes)?).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid UTF-8 at byte {}", error.utf8_error().valid_up_to()),
        )
    })
}

fn read_regular_bytes(path: &Path, max_bytes: usize) -> io::Result<Vec<u8>> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK);
    }
    let not_regular = || io::Error::new(io::ErrorKind::InvalidInput, "not a regular file");
    let file = options.open(path).map_err(|error| {
        // Unix sockets cannot be opened for reading. Diagnose the type on open failure too.
        if fs::metadata(path).is_ok_and(|metadata| !metadata.is_file()) {
            not_regular()
        } else {
            error
        }
    })?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(not_regular());
    }
    let too_large = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "file exceeds maximum supported size",
        )
    };
    if metadata.len() > max_bytes as u64 {
        return Err(too_large());
    }
    let mut bytes = Vec::new();
    file.take((max_bytes as u64).saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() > max_bytes {
        return Err(too_large());
    }
    Ok(bytes)
}

fn normalized(ch: char) -> char {
    char_tables::normalize_punct(ch).unwrap_or(ch)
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
        self.with_ranges(input, |ranges| ranges.collect())
    }

    pub(crate) fn with_ranges<T>(
        &self,
        input: &str,
        visit: impl FnOnce(&mut dyn Iterator<Item = std::ops::Range<usize>>) -> T,
    ) -> T {
        if input.is_ascii() || input.chars().all(|ch| normalized(ch) == ch) {
            return visit(&mut self.expression.find_iter(input).map(|item| item.range()));
        }
        let mut normalized_input = String::with_capacity(input.len());
        let mut bytes = Vec::with_capacity(input.len() + 1);
        for (i, ch) in input.char_indices() {
            let n = normalized(ch);
            normalized_input.push(n);
            bytes.extend(std::iter::repeat_n(i, n.len_utf8()));
        }
        bytes.push(input.len());
        visit(
            &mut self
                .expression
                .find_iter(&normalized_input)
                .map(|item| bytes[item.start()]..bytes[item.end()]),
        )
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
    fuzzy_matches(query, item, |_| {})
}

// Emit scalar offsets in normalized, lowercased text. Ranking and popup
// highlighting must agree even when the query skips whitespace or punctuation.
pub(crate) fn fuzzy_matches(
    query: &str,
    item: &str,
    mut matched: impl FnMut(usize),
) -> Option<usize> {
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
        matched(i);
        gap += previous.map_or(i * 2, |prior| i - prior - 1);
        previous = Some(i);
    }
    Some(gap)
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Position {
    pub anchor: Anchor,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text_byte: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub table_field: Option<crate::layout::table::TableField>,
    pub folds: Vec<(HeadingKey, bool)>,
    pub marks: BTreeMap<char, Anchor>,
    pub theme: Option<Theme>,
    #[serde(default)]
    pub updated_at: u64,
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
    root: Option<PathBuf>,
    pending: HashMap<String, Position>,
}

impl Default for Positions {
    fn default() -> Self {
        let dir = env::var_os("XDG_STATE_HOME")
            .filter(|p| !p.is_empty())
            .map(PathBuf::from)
            .or_else(|| dirs::home_dir().map(|home| home.join(".local/state")))
            .map(|p| p.join("zmd"));
        Self::new(dir)
    }
}

impl Positions {
    pub fn new(path: Option<PathBuf>) -> Self {
        let root = path.map(|p| {
            if p.file_name().is_some_and(|name| name == "positions.json") {
                p.parent()
                    .filter(|parent| !parent.as_os_str().is_empty())
                    .unwrap_or(Path::new("."))
                    .to_path_buf()
            } else {
                p
            }
        });
        if let Some(dir) = &root {
            Self::migrate_legacy(dir);
        }
        Self {
            root,
            pending: HashMap::new(),
        }
    }

    fn doc_dir(&self, key: &str) -> Option<PathBuf> {
        let root = self.root.as_ref()?;
        let prefix = key.get(..2).unwrap_or("00");
        Some(root.join("docs").join(prefix).join(key))
    }

    /// One-shot full migration from legacy single-file `positions.json` into
    /// sharded `docs/<xx>/<sha256>/position.json`, keeping a migration backup.
    fn migrate_legacy(state_dir: &Path) {
        let legacy = state_dir.join("positions.json");
        let Ok(bytes) = read_regular_bytes(&legacy, MAX_DOCUMENT_BYTES) else {
            return;
        };
        let Ok(map) = serde_json::from_slice::<HashMap<String, Position>>(&bytes) else {
            if Self::backup_corrupt_once(&legacy, state_dir, &bytes).is_ok() {
                let _ = fs::remove_file(&legacy);
            }
            return;
        };
        let mut all_ok = true;
        for (key, pos) in map {
            if key.len() < 4 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
                continue;
            }
            let doc_dir = state_dir.join("docs").join(&key[..2]).join(&key);
            let target = doc_dir.join("position.json");
            // A second reader may have migrated and saved a newer position
            // while we were parsing the old file. Check under the shard lock.
            let Ok(_lock) = fs::create_dir_all(&doc_dir).and_then(|_| Self::lock_dir(&doc_dir)) else {
                all_ok = false;
                continue;
            };
            match target.try_exists() {
                Ok(true) => continue,
                Err(_) => {
                    all_ok = false;
                    continue;
                }
                Ok(false) => {}
            }
            if Self::write_atomic(&target, &doc_dir, |file| {
                serde_json::to_writer(&mut *file, &pos)?;
                file.write_all(b"\n")
            }).is_err() {
                all_ok = false;
            }
        }
        if all_ok {
            let _ = fs::rename(&legacy, state_dir.join("positions.json.migrated"));
        }
    }

    fn read_position(path: &Path) -> Option<Position> {
        serde_json::from_slice(&read_regular_bytes(path, MAX_DOCUMENT_BYTES).ok()?).ok()
    }

    pub fn get(&self, path: &Path) -> Position {
        let key = document_key(path);
        if let Some(pos) = self.pending.get(&key) {
            return pos.clone();
        }
        self.doc_dir(&key)
            .and_then(|dir| Self::read_position(&dir.join("position.json")))
            .unwrap_or_default()
    }

    pub fn record(&mut self, path: &Path, mut position: Position) {
        position.updated_at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_millis() as u64);
        self.pending.insert(document_key(path), position);
    }

    pub fn save(&self) -> io::Result<()> {
        if self.root.is_none() || self.pending.is_empty() {
            return Ok(());
        }
        for (key, pending) in &self.pending {
            let Some(doc_dir) = self.doc_dir(key) else {
                continue;
            };
            fs::create_dir_all(&doc_dir)?;
            let _lock = Self::lock_dir(&doc_dir)?;
            let path = doc_dir.join("position.json");
            let existing = match read_regular_bytes(&path, MAX_DOCUMENT_BYTES) {
                Ok(data) => match serde_json::from_slice::<Position>(&data) {
                    Ok(saved) => Some(saved),
                    Err(_) => {
                        Self::backup_corrupt_once(&path, &doc_dir, &data)?;
                        None
                    }
                },
                Err(error) if error.kind() == io::ErrorKind::NotFound => None,
                Err(error) => return Err(error),
            };
            if existing
                .as_ref()
                .is_some_and(|saved| saved.updated_at > pending.updated_at)
            {
                continue;
            }
            Self::write_atomic(&path, &doc_dir, |file| {
                serde_json::to_writer(&mut *file, pending)?;
                file.write_all(b"\n")
            })?;
        }
        Ok(())
    }

    pub fn reviews(&self, path: &Path) -> Vec<ReviewComment> {
        let key = document_key(path);
        let Some(doc_dir) = self.doc_dir(&key) else {
            return Vec::new();
        };
        let file = doc_dir.join("reviews.json");
        read_regular_bytes(&file, MAX_DOCUMENT_BYTES)
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default()
    }

    pub fn comment_hint_dismissed(&self) -> bool {
        self.root
            .as_ref()
            .is_some_and(|dir| dir.join("comment-hint-dismissed").exists())
    }

    pub fn dismiss_comment_hint(&self) {
        if let Some(dir) = &self.root
            && fs::create_dir_all(dir).is_ok()
        {
            let _ = fs::write(dir.join("comment-hint-dismissed"), b"1\n");
        }
    }

    pub fn save_reviews(&self, path: &Path, comments: &[ReviewComment]) -> io::Result<()> {
        let key = document_key(path);
        let Some(doc_dir) = self.doc_dir(&key) else {
            return Ok(());
        };
        let file = doc_dir.join("reviews.json");
        if comments.is_empty() && !doc_dir.try_exists()? {
            return Ok(());
        }
        fs::create_dir_all(&doc_dir)?;
        let _lock = Self::lock_dir(&doc_dir)?;
        match read_regular_bytes(&file, MAX_DOCUMENT_BYTES) {
            Ok(data) => {
                if serde_json::from_slice::<Vec<ReviewComment>>(&data).is_err() {
                    Self::backup_corrupt_once(&file, &doc_dir, &data)?;
                }
                if comments.is_empty() {
                    fs::remove_file(&file)?;
                    return fs::File::open(&doc_dir)?.sync_all();
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                if comments.is_empty() {
                    return Ok(());
                }
            }
            Err(error) => return Err(error),
        }
        Self::write_atomic(&file, &doc_dir, |out| {
            serde_json::to_writer_pretty(&mut *out, comments)?;
            out.write_all(b"\n")
        })
    }

    fn lock_dir(directory: &Path) -> io::Result<fs::File> {
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(directory.join(".lock"))?;
        loop {
            if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX) } == 0 {
                return Ok(lock);
            }
            let error = io::Error::last_os_error();
            if error.kind() != io::ErrorKind::Interrupted {
                return Err(error);
            }
        }
    }

    fn backup_corrupt_once(path: &Path, directory: &Path, data: &[u8]) -> io::Result<()> {
        let mut backup_path = path.as_os_str().to_os_string();
        backup_path.push(".corrupt");
        let backup_path = Path::new(&backup_path);
        match fs::symlink_metadata(backup_path) {
            Ok(_) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                Self::write_atomic(backup_path, directory, |file| file.write_all(data))
            }
            Err(error) => Err(error),
        }
    }

    fn write_atomic(
        path: &Path,
        directory: &Path,
        write: impl FnOnce(&mut fs::File) -> io::Result<()>,
    ) -> io::Result<()> {
        let output = directory.join(format!(".state-{}.tmp", std::process::id()));
        let result = (|| {
            let mut file = fs::File::create(&output)?;
            write(&mut file)?;
            file.sync_all()?;
            fs::rename(&output, path)?;
            fs::File::open(directory)?.sync_all()
        })();
        if result.is_err() {
            let _ = fs::remove_file(output);
        }
        result
    }
}

pub struct LiveReload {
    watcher: RecommendedWatcher,
    requested: PathBuf,
    requested_directory: PathBuf,
    target: Arc<RwLock<Option<PathBuf>>>,
    target_directory: Option<PathBuf>,
    canonical: Option<PathBuf>,
    dirty: Arc<AtomicBool>,
    debounce: Option<(Instant, Instant)>,
    next_target_check: Instant,
    hash: [u8; 32],
}

impl LiveReload {
    pub fn new(path: &Path, source: &str) -> notify::Result<Self> {
        let requested = std::path::absolute(path).map_err(notify::Error::io)?;
        let requested_directory = canonical_path(requested.parent().unwrap_or(Path::new(".")));
        let watched_name = requested_directory.join(requested.file_name().unwrap_or_default());
        let canonical = requested.canonicalize().ok();
        let target = Arc::new(RwLock::new(canonical.clone()));
        let dirty = Arc::new(AtomicBool::new(true));
        let watch_target = Arc::clone(&target);
        let watch_dirty = Arc::clone(&dirty);
        let watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
            if event.as_ref().is_err()
                || event.is_ok_and(|event| {
                    !matches!(event.kind, EventKind::Access(_))
                        && (event.need_rescan()
                            || event.paths.iter().any(|path| {
                                path == &watched_name
                                    || watch_target.read().unwrap().as_ref() == Some(path)
                            }))
                })
            {
                watch_dirty.store(true, Ordering::Release);
            }
        })?;
        let mut reload = Self {
            watcher,
            requested,
            requested_directory,
            target,
            target_directory: None,
            canonical,
            dirty,
            debounce: None,
            next_target_check: Instant::now(),
            hash: Sha256::digest(source).into(),
        };
        reload
            .watcher
            .watch(&reload.requested_directory, RecursiveMode::NonRecursive)?;
        let resolved = reload.canonical.clone();
        reload.watch_target(resolved.as_deref())?;
        Ok(reload)
    }

    pub fn canonical(&self) -> Option<&Path> {
        self.canonical.as_deref()
    }

    fn watch_target(&mut self, resolved: Option<&Path>) -> notify::Result<()> {
        let directory = resolved
            .and_then(Path::parent)
            .filter(|dir| *dir != self.requested_directory);
        if directory == self.target_directory.as_deref() {
            return Ok(());
        }
        if let Some(directory) = directory {
            self.watcher.watch(directory, RecursiveMode::NonRecursive)?;
        }
        if let Some(old) = self.target_directory.take() {
            let _ = self.watcher.unwatch(&old);
        }
        self.target_directory = directory.map(Path::to_path_buf);
        Ok(())
    }

    pub fn changed(&mut self, now: Instant) -> io::Result<Option<String>> {
        const QUIET: Duration = Duration::from_millis(100);
        const MAX_WAIT: Duration = Duration::from_millis(350);
        if self.dirty.swap(false, Ordering::AcqRel) {
            let (_, ceiling) = self.debounce.unwrap_or((now, now + MAX_WAIT));
            self.debounce = Some(((now + QUIET).min(ceiling), ceiling));
        }
        let due = self.debounce.is_some_and(|(deadline, _)| now >= deadline);
        if !due && now < self.next_target_check {
            return Ok(None);
        }
        self.next_target_check = now + MAX_WAIT;
        let resolved = self.requested.canonicalize().ok();
        let retargeted = *self.target.read().unwrap() != resolved;
        if retargeted {
            self.target.write().unwrap().clone_from(&resolved);
        }
        let watch_result = self.watch_target(resolved.as_deref());
        if !due && !retargeted {
            return watch_result.map(|()| None).map_err(io::Error::other);
        }
        self.debounce = None;
        let source = match read_regular_file(&self.requested, MAX_DOCUMENT_BYTES) {
            Ok(source) => source,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        self.canonical = resolved;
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Destination {
    Anchor(String),
    Document(PathBuf, Option<String>),
    Source(PathBuf, Option<RangeInclusive<usize>>),
    Editor(PathBuf, usize),
    Directory(PathBuf),
    Ambiguous(Vec<PathBuf>, Option<String>),
    External(String),
    File(PathBuf),
    Footnote(String),
    Unsupported,
}

static SCHEME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z][A-Za-z0-9+.-]*:").unwrap());
static LINE_FRAGMENT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^L?([0-9]+)(?:-L?([0-9]+))?$").unwrap());

pub fn parse_line_range(fragment: &str) -> Option<RangeInclusive<usize>> {
    let fragment = fragment.strip_prefix(['#', ':']).unwrap_or(fragment);
    let captures = LINE_FRAGMENT.captures(fragment)?;
    let start: usize = captures[1].parse().ok()?;
    let end = captures
        .get(2)
        .map_or(Some(start), |m| m.as_str().parse().ok())?;
    (start > 0 && end >= start).then_some(start..=end)
}

pub(crate) fn editor_target_range(
    raw: &str,
    resolved_path: &Path,
) -> Option<RangeInclusive<usize>> {
    let (path, fragment) = raw
        .split_once('#')
        .map_or((raw, None), |(path, fragment)| (path, Some(fragment)));
    fragment
        .and_then(|fragment| parse_line_range(&unescape(fragment)))
        .or_else(|| {
            let path = unescape(path.split('?').next()?);
            let (base, line) = path.rsplit_once(':')?;
            (Path::new(base).file_name() == resolved_path.file_name())
                .then(|| parse_line_range(line))
                .flatten()
        })
}

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

fn known_text(path: &Path) -> bool {
    matches!(
        extension(path).as_str(),
        "rs" | "py"
            | "c"
            | "h"
            | "cpp"
            | "hpp"
            | "cc"
            | "go"
            | "zig"
            | "ts"
            | "tsx"
            | "js"
            | "jsx"
            | "mjs"
            | "cjs"
            | "toml"
            | "json"
            | "jsonc"
            | "yaml"
            | "yml"
            | "sh"
            | "bash"
            | "zsh"
            | "sql"
            | "proto"
            | "nix"
            | "tf"
            | "hcl"
            | "graphql"
            | "gql"
            | "rb"
            | "kt"
            | "java"
            | "lua"
            | "vim"
            | "css"
            | "scss"
            | "html"
            | "xml"
            | "ini"
            | "cfg"
            | "conf"
            | "txt"
            | "log"
            | "diff"
            | "patch"
    ) || path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| {
            ["Dockerfile", "Containerfile", "Makefile", "Justfile"]
                .iter()
                .any(|known| name.eq_ignore_ascii_case(known))
        })
}

fn known_asset(path: &Path) -> bool {
    matches!(
        extension(path).as_str(),
        "png"
            | "jpg"
            | "jpeg"
            | "gif"
            | "svg"
            | "webp"
            | "avif"
            | "bmp"
            | "ico"
            | "tif"
            | "tiff"
            | "pdf"
            | "zip"
            | "gz"
            | "tgz"
            | "bz2"
            | "xz"
            | "zst"
            | "7z"
            | "rar"
            | "tar"
            | "mp3"
            | "wav"
            | "flac"
            | "ogg"
            | "mp4"
            | "webm"
            | "mov"
            | "mkv"
            | "woff"
            | "woff2"
            | "ttf"
            | "otf"
            | "exe"
            | "so"
            | "o"
            | "bin"
            | "doc"
            | "docx"
            | "xls"
            | "xlsx"
            | "ppt"
            | "pptx"
            | "epub"
            | "wasm"
            | "dylib"
    )
}

const SMALL_TEXT_LIMIT: usize = 256 * 1024;

fn small_text(path: &Path) -> Option<String> {
    let source = read_regular_file(path, SMALL_TEXT_LIMIT).ok()?;
    (!source.bytes().any(|b| matches!(b, 0..=8 | 14..=31))).then_some(source)
}

pub fn external_url(raw: &str) -> bool {
    if raw.contains(|ch: char| {
        ch.is_whitespace() || ch.is_control() || matches!(ch, '\\' | '<' | '>' | '"' | '`')
    }) || raw.bytes().enumerate().any(|(index, byte)| {
        byte == b'%'
            && !raw
                .as_bytes()
                .get(index + 1..index + 3)
                .is_some_and(|escape| escape.iter().all(u8::is_ascii_hexdigit))
    }) {
        return false;
    }
    let Some((scheme, rest)) = raw.split_once(':') else {
        return false;
    };
    match scheme.to_ascii_lowercase().as_str() {
        "http" | "https" | "ftp" => {
            let Some(rest) = rest.strip_prefix("//") else {
                return false;
            };
            let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
            let host = if let Some((user_info, host)) = authority.split_once('@') {
                if user_info.is_empty() || host.contains('@') {
                    return false;
                }
                host
            } else {
                authority
            };
            let (host, port) = if let Some(ipv6) = host.strip_prefix('[') {
                let Some((address, suffix)) = ipv6.split_once(']') else {
                    return false;
                };
                if address.parse::<std::net::Ipv6Addr>().is_err() {
                    return false;
                }
                (address, suffix)
            } else {
                let host_end = host.find(':').unwrap_or(host.len());
                let name = &host[..host_end];
                if !name
                    .chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_'))
                {
                    return false;
                }
                (&host[..host_end], &host[host_end..])
            };
            !host.is_empty()
                && (port.is_empty()
                    || port
                        .strip_prefix(':')
                        .is_some_and(|port| port.parse::<u16>().is_ok()))
        }
        "mailto" => {
            let (address, query) = rest.split_once('?').unwrap_or((rest, ""));
            !rest.contains('#')
                && if address.is_empty() {
                    !query.is_empty()
                } else {
                    address.split(',').all(|item| {
                        item.rsplit_once('@').is_some_and(|(user, host)| {
                            !user.is_empty() && !host.is_empty() && !host.contains('/')
                        })
                    })
                }
        }
        _ => false,
    }
}

pub fn destination(
    target: &Target,
    location: Option<&Path>,
    wiki_files: &[PathBuf],
) -> Destination {
    destination_with_mode(target, location, None, wiki_files, CodeLinks::Editor)
}

pub fn destination_with_mode(
    target: &Target,
    current: Option<&Path>,
    root: Option<&Path>,
    files: &[PathBuf],
    code_links: CodeLinks,
) -> Destination {
    let raw = target.label();
    if matches!(target, Target::Footnote(_)) {
        return Destination::Footnote(raw.to_owned());
    }
    let directory = current
        .and_then(Path::parent)
        .or(root)
        .map(Path::to_path_buf)
        .or_else(|| env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."));
    let raw = if raw
        .get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("file://"))
    {
        let rest = &raw[7..];
        if rest.starts_with('/') {
            rest
        } else if let Some((authority, path)) = rest.split_once('/')
            && authority.eq_ignore_ascii_case("localhost")
        {
            &rest[rest.len() - path.len() - 1..]
        } else {
            return Destination::Unsupported;
        }
    } else if external_url(raw) {
        return Destination::External(raw.to_owned());
    } else {
        raw
    };
    let (name, fragment) = raw.split_once('#').map_or((raw, None), |(name, fragment)| {
        (name, Some(unescape(fragment)))
    });
    let name = name.split('?').next().unwrap_or_default();
    let fragment = fragment.filter(|fragment| !fragment.is_empty());
    if name.is_empty() {
        return fragment.map_or(Destination::Unsupported, Destination::Anchor);
    }
    let wiki = matches!(target, Target::Wiki(_) | Target::Embed(_));
    let has_scheme = SCHEME.is_match(name);
    let decoded = unescape(name);
    let mut name = decoded.as_str();
    let mut range = fragment.as_deref().and_then(parse_line_range);
    let literal = directory.join(name);
    let source_suffix = name.rsplit_once(':').and_then(|(base, suffix)| {
        let lines = parse_line_range(suffix)?;
        (!base.is_empty()
            && !markdown_path(Path::new(base))
            && (known_text(Path::new(base)) || directory.join(base).is_file()))
        .then_some((base, lines))
    });
    if has_scheme && source_suffix.is_none() && !wiki {
        return Destination::Unsupported;
    }
    if let Some((base, lines)) = source_suffix
        && !literal.exists()
    {
        name = base;
        range = range.or(Some(lines));
    }
    if name.starts_with('-') && !literal.exists() && !wiki {
        return Destination::Unsupported;
    }
    if name.contains('\0') {
        return Destination::Unsupported;
    }

    let mut qualified = PathBuf::from(name);
    let mut path = directory.join(&qualified);
    if wiki {
        if !markdown_path(&qualified) && !known_asset(&qualified) && !known_text(&qualified) {
            qualified.as_mut_os_string().push(".md");
            path = directory.join(&qualified);
        }
        if !path.exists() {
            let workspace = root.map(|root| root.join(&qualified));
            if let Some(workspace) = workspace.filter(|path| path.exists()) {
                path = workspace;
            } else {
                let mut candidates: Vec<_> = files
                    .iter()
                    .filter(|file| file.ends_with(&qualified))
                    .cloned()
                    .collect();
                if candidates.is_empty()
                    && !name.contains('/')
                    && let Some(stem) = qualified.file_stem().and_then(|stem| stem.to_str())
                {
                    let stem = stem.to_lowercase();
                    candidates.extend(
                        files
                            .iter()
                            .filter(|file| {
                                file.file_stem()
                                    .and_then(|item| item.to_str())
                                    .is_some_and(|item| item.to_lowercase() == stem)
                            })
                            .cloned(),
                    );
                }
                candidates.sort();
                candidates.dedup();
                match candidates.len() {
                    0 => (),
                    1 => path = candidates.pop().unwrap(),
                    _ => return Destination::Ambiguous(candidates, fragment),
                }
            }
        }
    }
    if path.is_dir() {
        Destination::Directory(path)
    } else if markdown_path(&path) {
        Destination::Document(path, fragment)
    } else if known_text(&path) || (!known_asset(&path) && small_text(&path).is_some()) {
        match code_links {
            CodeLinks::Reader => Destination::Source(path, range),
            CodeLinks::Editor => {
                Destination::Editor(path, range.as_ref().map_or(1, |r| *r.start()))
            }
        }
    } else {
        Destination::File(path)
    }
}

pub fn anchor_line(doc: &Document, fragment: &str) -> Option<usize> {
    let stripped = fragment.trim_start_matches('#');
    let exact = |slug: &str| {
        doc.sections
            .iter()
            .find(|section| section.slug == slug)
            .map(|section| *doc.folds[section.fold].lines.start())
    };
    doc.anchors
        .get(fragment)
        .or_else(|| doc.anchors.get(stripped))
        .or_else(|| doc.anchors.get(&format!("#{stripped}")))
        .copied()
        .or_else(|| exact(stripped))
        .or_else(|| doc.github_slugs.get(stripped).copied())
        .or_else(|| {
            let slug = comrak::Anchorizer::new().anchorize(stripped.to_owned());
            doc.sections.iter().find_map(|section| {
                let fold = &doc.folds[section.fold];
                (section.slug == slug
                    || fold.title.eq_ignore_ascii_case(stripped)
                    || fold.key.title.eq_ignore_ascii_case(stripped))
                    .then_some(*fold.lines.start())
            })
        })
        .or_else(|| {
            parse_line_range(fragment)
                .map(|lines| *lines.start())
                .filter(|&line| line <= doc.line_count())
        })
}

pub fn directory_readme(directory: &Path) -> Option<PathBuf> {
    let mut files: Vec<_> = fs::read_dir(directory)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            markdown_path(path)
                && path.is_file()
                && path
                    .file_stem()
                    .is_some_and(|stem| stem.eq_ignore_ascii_case("README"))
        })
        .collect();
    files.sort();
    files.into_iter().next()
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Backlink {
    pub source_path: PathBuf,
    pub line_number: usize,
    pub snippet: String,
}

pub fn backlinks(target: &Path, files: &[PathBuf], root: Option<&Path>) -> Vec<Backlink> {
    backlinks_with_config(target, files, root, &Config::default()).links
}

#[derive(Default)]
pub(crate) struct BacklinkScan {
    pub links: Vec<Backlink>,
    pub skipped_files: usize,
    pub limited: bool,
}

pub(crate) fn backlinks_with_config(
    target: &Path,
    files: &[PathBuf],
    root: Option<&Path>,
    config: &Config,
) -> BacklinkScan {
    let target = canonical_path(target);
    let mut scan = BacklinkScan::default();
    let mut scanned = 0;
    for (index, path) in files.iter().filter(|path| markdown_path(path)).enumerate() {
        if canonical_path(path) == target {
            continue;
        }
        if index >= 4096 || scanned >= 8 * 1024 * 1024 || scan.links.len() >= 1024 {
            scan.limited = true;
            break;
        }
        let Some(source) = small_text(path) else {
            scan.skipped_files += 1;
            continue;
        };
        scanned += source.len();
        let doc = Document::parse_with_config(source, config);
        let mut lines = std::collections::BTreeSet::new();
        let mut seen = std::collections::HashSet::new();
        for (_, line, span) in doc.link_spans() {
            if span.link_id.is_some_and(|id| !seen.insert(id)) {
                continue;
            }
            let Some(link) = &span.target else {
                continue;
            };
            let found =
                match destination_with_mode(link, Some(path), root, files, CodeLinks::Reader) {
                    Destination::Document(path, _)
                    | Destination::Source(path, _)
                    | Destination::Directory(path)
                    | Destination::File(path) => canonical_path(&path) == target,
                    _ => false,
                };
            if found {
                lines.insert(line);
            }
        }
        let remaining = 1024 - scan.links.len();
        scan.limited |= lines.len() > remaining;
        for line_number in lines.into_iter().take(remaining) {
            scan.links.push(Backlink {
                source_path: path.clone(),
                line_number,
                snippet: crate::text::clip(doc.source_range(line_number, line_number).trim(), 160)
                    .into(),
            });
        }
    }
    scan
}

fn escaped_vim_filename(path: &std::ffi::OsStr) -> String {
    use std::fmt::Write as _;
    let mut literal = String::from("\"");
    for &byte in path.as_encoded_bytes() {
        match byte {
            b' '..=b'~' if !matches!(byte, b'\\' | b'"') => literal.push(char::from(byte)),
            _ => {
                let _ = write!(literal, "\\x{byte:02x}");
            }
        }
    }
    literal.push('"');
    format!("fnameescape({literal})")
}

pub fn editor_command(setting: &str, path: &Path, line: usize) -> io::Result<Command> {
    let words = shlex::split(setting)
        .filter(|words| !words.is_empty())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid editor command"))?;
    let mut command = Command::new(&words[0]);
    let basename = Path::new(&words[0])
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("");
    let mut with_line = path.as_os_str().to_os_string();
    with_line.push(format!(":{line}"));
    let args = &words[1..];
    let separator = args
        .iter()
        .position(|arg| arg == "--")
        .unwrap_or(args.len());
    if basename == "nvim"
        && let Some(remote) = args[..separator].iter().position(|arg| {
            matches!(
                arg.as_str(),
                "--remote" | "--remote-silent" | "--remote-tab" | "--remote-tab-silent"
            )
        })
    {
        // Neovim treats arguments after --remote as filenames. Send :drop +line
        // as one RPC so an already-open buffer and a new buffer take the same jump.
        let tab = if args[remote].contains("-tab") {
            "tab "
        } else {
            ""
        };
        let mut expression = format!(
            "execute('{tab}drop +{line} ' . {}",
            escaped_vim_filename(path.as_os_str())
        );
        for file in args[remote + 1..].iter().filter(|arg| *arg != "--") {
            expression.push_str(" . ' ' . ");
            expression.push_str(&escaped_vim_filename(file.as_ref()));
        }
        expression.push(')');
        command
            .args(&args[..remote])
            .arg("--remote-expr")
            .arg(expression);
        return Ok(command);
    }

    match basename {
        "hx" | "helix" => {
            command.args(args).arg(with_line);
        }
        "zed" | "zeditor" => {
            command.args(args).arg("--wait").arg(with_line);
        }
        "code" | "code-insiders" | "codium" => {
            command
                .args(args)
                .arg("--wait")
                .arg("--goto")
                .arg(with_line);
        }
        _ => {
            command
                .args(&args[..separator])
                .arg(format!("+{line}"))
                .arg("--")
                .args(args.get(separator + 1..).unwrap_or_default())
                .arg(path);
        }
    }
    Ok(command)
}

pub fn edit(path: &Path, line: usize) -> io::Result<()> {
    edit_with_config(path, line, &Config::default())
}

pub fn edit_with_config(path: &Path, line: usize, config: &Config) -> io::Result<()> {
    let setting = config
        .editor
        .clone()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| env::var("VISUAL").ok().filter(|s| !s.trim().is_empty()))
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
    tmux_hook_range(args, path, line, line)
}

pub fn tmux_hook_range(
    args: &[String],
    path: &Path,
    line: usize,
    end_line: usize,
) -> io::Result<bool> {
    let Some((program, args)) = args.split_first().filter(|_| env::var_os("TMUX").is_some()) else {
        return Ok(false);
    };
    let line = line.to_string();
    let end_line = end_line.to_string();
    let pane = env::var("TMUX_PANE").unwrap_or_default();
    let status = Command::new(program)
        .args(args.iter().map(|arg| {
            arg.replace("{file}", &path.to_string_lossy())
                .replace("{line}", &line)
                .replace("{end_line}", &end_line)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_reader_rejects_special_files_and_invalid_input() {
        let work = tempfile::tempdir().unwrap();
        let file = work.path().join("document.md");
        fs::write(&file, "é").unwrap();
        assert_eq!(read_regular_file(&file, 2).unwrap(), "é");
        assert_eq!(
            read_regular_file(&file, 1).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        fs::write(&file, b"\xff").unwrap();
        let error = read_regular_file(&file, 2).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(error.to_string().contains("UTF-8"));
        assert_eq!(
            read_regular_file(work.path(), 2).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );

        let fifo = work.path().join("fifo.md");
        let path = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
        let (done, result) = std::sync::mpsc::channel();
        std::thread::spawn(move || done.send(read_regular_file(&fifo, 2)).unwrap());
        let error = result
            .recv_timeout(Duration::from_secs(2))
            .unwrap()
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        assert_eq!(error.to_string(), "not a regular file");
    }

    #[test]
    fn live_reload_reattaches_and_bounds_debounce_under_continuous_writes() {
        use std::os::unix::fs::symlink;

        let work = tempfile::tempdir().unwrap();
        let a = work.path().join("a");
        let b = work.path().join("b");
        fs::create_dir(&a).unwrap();
        fs::create_dir(&b).unwrap();
        let old = a.join("doc.md");
        let new = b.join("doc.md");
        fs::write(&old, "old").unwrap();
        fs::write(&new, "new").unwrap();
        let path = work.path().join("link.md");
        symlink(&old, &path).unwrap();
        let mut watch = LiveReload::new(&path, "old").unwrap();
        let start = Instant::now();
        assert!(watch.changed(start).unwrap().is_none());
        fs::write(&old, "updated").unwrap();
        for ms in [50, 100, 150, 200, 250, 300] {
            watch.dirty.store(true, Ordering::Relaxed);
            assert!(
                watch
                    .changed(start + Duration::from_millis(ms))
                    .unwrap()
                    .is_none()
            );
        }
        watch.dirty.store(true, Ordering::Relaxed);
        assert_eq!(
            watch
                .changed(start + Duration::from_millis(350))
                .unwrap()
                .as_deref(),
            Some("updated")
        );
        let replacement = work.path().join("replacement");
        symlink(&new, &replacement).unwrap();
        fs::rename(&replacement, &path).unwrap();
        assert_eq!(
            watch
                .changed(start + Duration::from_millis(700))
                .unwrap()
                .as_deref(),
            Some("new")
        );
        assert_eq!(
            watch.canonical(),
            Some(new.canonicalize().unwrap().as_path())
        );
        assert_eq!(watch.target_directory, Some(b.canonicalize().unwrap()));
    }

    #[test]
    fn position_merge_keeps_newer_records_and_migrates_legacy_file() {
        let work = tempfile::tempdir().unwrap();
        let document = work.path().join("document.md");
        let legacy = work.path().join("positions.json");
        let key = document_key(&document);
        fs::write(
            &legacy,
            serde_json::json!({ &key: { "anchor": { "source": 1, "relative": 0 } } }).to_string(),
        )
        .unwrap();
        let mut delayed = Positions::new(Some(legacy.clone()));
        // Only a complete migration retires the legacy file.
        assert!(!legacy.exists());
        assert!(work.path().join("positions.json.migrated").is_file());
        assert_eq!(delayed.get(&document).anchor.source, 1);
        assert_eq!(delayed.get(&document).updated_at, 0);

        let older = Position {
            anchor: Anchor {
                source: 3,
                ..Anchor::default()
            },
            ..Position::default()
        };
        delayed.record(&document, older);
        let timestamp = delayed.get(&document).updated_at;
        assert!(timestamp > 0);

        let mut newer = delayed.get(&document);
        newer.anchor.source = 5;
        newer.updated_at += 1;
        let doc_file = delayed.doc_dir(&key).unwrap().join("position.json");
        fs::write(&doc_file, serde_json::to_vec(&newer).unwrap()).unwrap();
        delayed.save().unwrap();

        let merged = Positions::new(Some(work.path().to_path_buf()));
        assert_eq!(merged.get(&document).anchor.source, 5);
        assert_eq!(merged.get(&document).updated_at, timestamp + 1);
    }

    #[test]
    fn migration_retries_failed_shards_without_clobbering_existing_positions() {
        let work = tempfile::tempdir().unwrap();
        let root = work.path();
        let document = root.join("reader.md");
        let key = document_key(&document);
        let legacy = root.join("positions.json");
        let shard = root.join("docs").join(&key[..2]).join(&key);
        fs::create_dir_all(shard.join(".lock")).unwrap();
        fs::write(&legacy, serde_json::to_vec(&HashMap::from([(key, Position::default())])).unwrap()).unwrap();
        Positions::new(Some(root.to_owned()));
        assert!(legacy.exists());
        fs::remove_dir(shard.join(".lock")).unwrap();
        let newer = Position { updated_at: 88, ..Position::default() };
        fs::write(shard.join("position.json"), serde_json::to_vec(&newer).unwrap()).unwrap();
        let store = Positions::new(Some(root.to_owned()));
        assert_eq!(store.get(&document).updated_at, 88);
        assert!(!legacy.exists());
    }

    #[test]
    fn corrupt_reviews_are_preserved_before_recovery() {
        let work = tempfile::tempdir().unwrap();
        let path = work.path().join("reader.md");
        let store = Positions::new(Some(work.path().to_owned()));
        let shard = store.doc_dir(&document_key(&path)).unwrap();
        fs::create_dir_all(&shard).unwrap();
        fs::write(shard.join("reviews.json"), b"[broken").unwrap();
        assert!(store.reviews(&path).is_empty());
        store.save_reviews(&path, &[]).unwrap();
        assert_eq!(fs::read(shard.join("reviews.json.corrupt")).unwrap(), b"[broken");
        assert!(!shard.join("reviews.json").exists());
    }

    #[test]
    fn corrupt_positions_are_backed_up_once_before_recovery() {
        let work = tempfile::tempdir().unwrap();
        let document = work.path().join("document.md");
        let key = document_key(&document);
        let mut positions = Positions::new(Some(work.path().to_path_buf()));
        let doc_dir = positions.doc_dir(&key).unwrap();
        let path = doc_dir.join("position.json");
        let backup = doc_dir.join("position.json.corrupt");
        fs::create_dir_all(&doc_dir).unwrap();
        positions.record(&document, Position::default());
        fs::write(&path, b"{\"broken\":").unwrap();
        positions.save().unwrap();
        assert!(Positions::read_position(&path).is_some());
        assert_eq!(fs::read(&backup).unwrap(), b"{\"broken\":");
        fs::write(&path, b"\xff").unwrap();
        positions.save().unwrap();
        assert!(Positions::read_position(&path).is_some());
        assert_eq!(fs::read(&backup).unwrap(), b"{\"broken\":");
    }
}
