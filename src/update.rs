use std::{
    cmp::Ordering,
    env, fs, io,
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

use crate::locale::Lang;

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const MANUAL_EN: &[u8] = include_bytes!("../man/zmd.1");
pub const MANUAL_ZH: &[u8] = include_bytes!("../man/zh_CN/zmd.1");
pub const CHANGELOG_EN: &str = include_str!("../CHANGELOG.md");
pub const CHANGELOG_ZH: &str = include_str!("../CHANGELOG.zh-CN.md");

pub const REPO_URL: &str = "https://github.com/ZHDI-1/zmd";
const CRATES_IO_INDEX_URL: &str = "https://index.crates.io/3/z/zmd";
const RAW_CHANGELOG_EN_URL: &str =
    "https://raw.githubusercontent.com/ZHDI-1/zmd/main/CHANGELOG.md";
const RAW_CHANGELOG_ZH_URL: &str =
    "https://raw.githubusercontent.com/ZHDI-1/zmd/main/CHANGELOG.zh-CN.md";

const CHECK_INTERVAL_SECS: u64 = 24 * 60 * 60;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const GLOBAL_TIMEOUT: Duration = Duration::from_secs(6);
const MAX_RESPONSE_BYTES: u64 = 512 * 1024;

pub fn manual_bytes(lang: Lang) -> &'static [u8] {
    match lang {
        Lang::En => MANUAL_EN,
        Lang::Zh => MANUAL_ZH,
    }
}

pub fn embedded_changelog(lang: Lang) -> &'static str {
    match lang {
        Lang::En => CHANGELOG_EN,
        Lang::Zh => CHANGELOG_ZH,
    }
}

pub fn default_man_dir() -> Option<PathBuf> {
    env::var_os("XDG_DATA_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| dirs::home_dir().map(|home| home.join(".local/share")))
        .map(|base| base.join("man"))
}

pub fn default_state_dir() -> Option<PathBuf> {
    env::var_os("XDG_STATE_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| dirs::home_dir().map(|home| home.join(".local/state")))
        .map(|dir| dir.join("zmd"))
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ManualInstallResult {
    pub base_dir: PathBuf,
    pub en_path: PathBuf,
    pub zh_path: PathBuf,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ManualStatus {
    UpToDate(PathBuf),
    Outdated(PathBuf),
    NotInstalled(PathBuf),
    Unavailable,
}

impl ManualStatus {
    pub fn is_up_to_date(&self) -> bool {
        matches!(self, Self::UpToDate(_))
    }

    pub fn display_path(&self) -> Option<String> {
        let path = match self {
            Self::UpToDate(p) | Self::Outdated(p) | Self::NotInstalled(p) => p,
            Self::Unavailable => return None,
        };
        Some(abbreviate_home(path))
    }
}

pub fn abbreviate_home(path: &Path) -> String {
    if let Some(home) = dirs::home_dir()
        && let Ok(rest) = path.strip_prefix(&home)
    {
        return format!("~/{}", rest.display());
    }
    path.display().to_string()
}

pub fn install_manuals(dir: Option<&Path>) -> io::Result<ManualInstallResult> {
    let base_dir = match dir {
        Some(path) if !path.as_os_str().is_empty() => path.to_path_buf(),
        _ => default_man_dir().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "cannot determine man directory (HOME and XDG_DATA_HOME are unset)",
            )
        })?,
    };
    let en_dir = base_dir.join("man1");
    let zh_dir = base_dir.join("zh_CN").join("man1");
    fs::create_dir_all(&en_dir)?;
    fs::create_dir_all(&zh_dir)?;
    let en_path = en_dir.join("zmd.1");
    let zh_path = zh_dir.join("zmd.1");
    write_atomic(&en_path, MANUAL_EN)?;
    write_atomic(&zh_path, MANUAL_ZH)?;
    Ok(ManualInstallResult {
        base_dir,
        en_path,
        zh_path,
    })
}

pub fn manual_status(dir: Option<&Path>) -> ManualStatus {
    let Some(base) = dir
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .or_else(default_man_dir)
    else {
        return ManualStatus::Unavailable;
    };
    let en_path = base.join("man1").join("zmd.1");
    let zh_path = base.join("zh_CN").join("man1").join("zmd.1");
    let en_bytes = fs::read(&en_path).ok();
    let zh_bytes = fs::read(&zh_path).ok();
    match (en_bytes, zh_bytes) {
        (Some(en), Some(zh)) if en == MANUAL_EN && zh == MANUAL_ZH => {
            ManualStatus::UpToDate(base)
        }
        (Some(_), _) | (_, Some(_)) => ManualStatus::Outdated(base),
        (None, None) => ManualStatus::NotInstalled(base),
    }
}

/// Extensible release metadata source. Crates.io sparse index is used today;
/// GitHub Releases can be added as another variant once CI artifacts ship.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ReleaseSource {
    #[default]
    CratesIo,
}

/// Detected installation channel for generating accurate upgrade instructions
/// now and staying compatible with future Homebrew / GitHub CI releases.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum InstallMethod {
    CargoRegistry,
    CargoGit { url: Option<String> },
    Homebrew,
    SystemPackage,
    StandaloneBinary,
    DevBuild,
    Unknown,
}

impl InstallMethod {
    pub fn detect() -> Self {
        let exe = env::current_exe()
            .ok()
            .and_then(|p| fs::canonicalize(&p).ok().or(Some(p)));
        let cargo_home = env::var_os("CARGO_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| dirs::home_dir().map(|h| h.join(".cargo")));
        let crates2 = cargo_home
            .as_deref()
            .and_then(|h| fs::read_to_string(h.join(".crates2.json")).ok());
        Self::detect_from(exe.as_deref(), cargo_home.as_deref(), crates2.as_deref())
    }

    pub fn detect_from(
        exe: Option<&Path>,
        cargo_home: Option<&Path>,
        crates2_json: Option<&str>,
    ) -> Self {
        let Some(exe) = exe else {
            return Self::Unknown;
        };
        let normalized = exe.to_string_lossy();
        if normalized.contains("/target/debug/")
            || normalized.contains("/target/release/")
            || normalized.contains("\\target\\debug\\")
            || normalized.contains("\\target\\release\\")
        {
            return Self::DevBuild;
        }
        if normalized.contains("/Cellar/zmd/")
            || normalized.contains("/homebrew/Cellar/zmd/")
            || normalized.contains("/.linuxbrew/")
        {
            return Self::Homebrew;
        }
        if let Some(ch) = cargo_home {
            let cargo_bin = ch.join("bin");
            let canonical_bin = fs::canonicalize(&cargo_bin).unwrap_or(cargo_bin);
            if exe.starts_with(&canonical_bin) || exe.starts_with(ch.join("bin")) {
                return detect_cargo_source(crates2_json);
            }
        }
        if normalized.starts_with("/usr/bin/")
            || normalized.starts_with("/nix/store/")
            || normalized.starts_with("/snap/")
        {
            return Self::SystemPackage;
        }
        if normalized.contains("/.local/bin/") || normalized.starts_with("/usr/local/bin/") {
            return Self::StandaloneBinary;
        }
        Self::Unknown
    }

    pub const fn is_dev(&self) -> bool {
        matches!(self, Self::DevBuild)
    }

    pub fn label(&self, lang: Lang) -> &'static str {
        match self {
            Self::CargoRegistry => "cargo (crates.io)",
            Self::CargoGit { .. } => "cargo (git)",
            Self::Homebrew => "homebrew",
            Self::SystemPackage => lang.pick("system package", "系统包管理器"),
            Self::StandaloneBinary => lang.pick("standalone binary", "独立二进制"),
            Self::DevBuild => lang.pick("local dev build", "本地开发构建"),
            Self::Unknown => lang.pick("unknown install", "未知安装方式"),
        }
    }

    pub fn upgrade_command(&self) -> Option<String> {
        match self {
            Self::CargoRegistry | Self::StandaloneBinary | Self::Unknown => {
                Some("cargo install zmd --locked".into())
            }
            Self::CargoGit { url } => Some(format!(
                "cargo install --git {} --locked",
                url.as_deref().unwrap_or(REPO_URL)
            )),
            Self::Homebrew => Some("brew upgrade zmd".into()),
            Self::SystemPackage | Self::DevBuild => None,
        }
    }

    pub fn upgrade_hint(&self, lang: Lang) -> String {
        if let Some(cmd) = self.upgrade_command() {
            return cmd;
        }
        match self {
            Self::SystemPackage => lang
                .pick(
                    "Upgrade with your system package manager",
                    "请使用系统包管理器升级",
                )
                .into(),
            Self::DevBuild => lang
                .pick(
                    "Local dev build (git pull && cargo build --release)",
                    "本地开发构建（git pull && cargo build --release）",
                )
                .into(),
            _ => "cargo install zmd --locked".into(),
        }
    }
}

fn detect_cargo_source(crates2_json: Option<&str>) -> InstallMethod {
    let Some(raw) = crates2_json else {
        return InstallMethod::CargoRegistry;
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(raw) else {
        return InstallMethod::CargoRegistry;
    };
    let Some(installs) = value.get("installs").and_then(|v| v.as_object()) else {
        return InstallMethod::CargoRegistry;
    };
    for key in installs.keys() {
        if let Some(rest) = key.strip_prefix("zmd ") {
            if let Some(git_part) = rest.split("git+").nth(1) {
                let url = git_part
                    .split(['#', '?', ')'])
                    .next()
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned);
                return InstallMethod::CargoGit { url };
            }
            return InstallMethod::CargoRegistry;
        }
    }
    InstallMethod::CargoRegistry
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SemVer {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub pre: Option<String>,
}

impl SemVer {
    pub fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim().trim_start_matches(['v', 'V']);
        let without_build = trimmed.split('+').next()?;
        let (core, pre) = match without_build.split_once('-') {
            Some((c, p)) if !p.is_empty() => (c, Some(p.to_string())),
            Some(_) => return None,
            None => (without_build, None),
        };
        let mut parts = core.split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next()?.parse().ok()?;
        let patch = parts.next()?.parse().ok()?;
        if parts.next().is_some() {
            return None;
        }
        Some(Self {
            major,
            minor,
            patch,
            pre,
        })
    }

    pub const fn is_prerelease(&self) -> bool {
        self.pre.is_some()
    }
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (&self.pre, &other.pre) {
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(a), Some(b)) => cmp_prerelease(a, b),
            })
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn cmp_prerelease(a: &str, b: &str) -> Ordering {
    let mut ai = a.split('.');
    let mut bi = b.split('.');
    loop {
        match (ai.next(), bi.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) => {
                let ord = match (x.parse::<u64>(), y.parse::<u64>()) {
                    (Ok(xn), Ok(yn)) => xn.cmp(&yn),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    (Err(_), Err(_)) => x.cmp(y),
                };
                if ord != Ordering::Equal {
                    return ord;
                }
            }
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReleaseEntry {
    pub version: String,
    pub date: Option<String>,
    pub bullets: Vec<String>,
}

/// Parse Keep-a-Changelog style markdown (`## [0.1.5] - 2027-01-02`).
pub fn parse_changelog(markdown: &str) -> Vec<ReleaseEntry> {
    let mut entries = Vec::new();
    let mut current: Option<ReleaseEntry> = None;
    for raw_line in markdown.lines() {
        let line = raw_line.trim();
        if let Some(rest) = line.strip_prefix("## ") {
            if let Some(entry) = current.take() {
                entries.push(entry);
            }
            if let Some((version, date)) = parse_release_heading(rest) {
                current = Some(ReleaseEntry {
                    version,
                    date,
                    bullets: Vec::new(),
                });
            }
            continue;
        }
        let Some(entry) = current.as_mut() else {
            continue;
        };
        if let Some(bullet) = line
            .strip_prefix("- ")
            .or_else(|| line.strip_prefix("* "))
        {
            let cleaned = strip_inline_markdown(bullet.trim());
            if !cleaned.is_empty() {
                entry.bullets.push(cleaned);
            }
        }
    }
    if let Some(entry) = current {
        entries.push(entry);
    }
    entries
}

fn parse_release_heading(rest: &str) -> Option<(String, Option<String>)> {
    let rest = rest.trim();
    let (ver_raw, tail) = if let Some(inner) = rest.strip_prefix('[') {
        let (v, after) = inner.split_once(']')?;
        (v.trim(), after.trim())
    } else {
        match rest.split_once(char::is_whitespace) {
            Some((v, after)) => (v.trim(), after.trim()),
            None => (rest, ""),
        }
    };
    let ver_clean = ver_raw.trim_start_matches(['v', 'V']);
    if SemVer::parse(ver_clean).is_none() {
        return None;
    }
    let date = tail
        .trim_start_matches(['-', '–', '—', ' '])
        .trim()
        .to_string();
    let date = (!date.is_empty()).then_some(date);
    Some((ver_clean.to_string(), date))
}

fn strip_inline_markdown(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if i + 1 < chars.len() && chars[i] == '*' && chars[i + 1] == '*' {
            i += 2;
            continue;
        }
        if chars[i] == '`' {
            i += 1;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

pub fn parse_crates_io_index_latest(ndjson: &str, include_prerelease: bool) -> Option<String> {
    #[derive(Deserialize)]
    struct IndexRow {
        vers: String,
        #[serde(default)]
        yanked: bool,
    }
    let mut best: Option<(SemVer, String)> = None;
    for line in ndjson.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let Ok(row) = serde_json::from_str::<IndexRow>(line) else {
            continue;
        };
        if row.yanked {
            continue;
        }
        let Some(ver) = SemVer::parse(&row.vers) else {
            continue;
        };
        if ver.is_prerelease() && !include_prerelease {
            continue;
        }
        if best.as_ref().is_none_or(|(cur, _)| ver > *cur) {
            best = Some((ver, row.vers));
        }
    }
    best.map(|(_, s)| s)
}

pub fn is_newer(remote: &str, current: &str) -> bool {
    match (SemVer::parse(remote), SemVer::parse(current)) {
        (Some(r), Some(c)) => r > c,
        _ => false,
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, Eq, PartialEq)]
#[serde(default)]
pub struct UpdateState {
    pub last_seen_version: Option<String>,
    pub dismissed_version: Option<String>,
    pub last_checked_at: Option<u64>,
    pub remote_latest: Option<String>,
    pub remote_changelog: Option<String>,
    pub remote_changelog_lang: Option<String>,
    pub etag: Option<String>,
}

impl UpdateState {
    pub fn load(state_dir: &Path) -> Option<Self> {
        let raw = fs::read_to_string(state_dir.join("update.json")).ok()?;
        serde_json::from_str(&raw).ok()
    }

    pub fn save(&self, state_dir: &Path) -> io::Result<()> {
        fs::create_dir_all(state_dir)?;
        let bytes = serde_json::to_vec_pretty(self)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        write_atomic(&state_dir.join("update.json"), &bytes)
    }

    fn is_stale(&self, now: u64) -> bool {
        match self.last_checked_at {
            Some(ts) => now.saturating_sub(ts) >= CHECK_INTERVAL_SECS,
            None => true,
        }
    }
}

pub fn has_prior_user_state(state_dir: &Path) -> bool {
    state_dir.join("docs").is_dir()
        || state_dir.join("positions.json").is_file()
        || state_dir.join("positions.json.migrated").is_file()
}

pub fn env_suppresses_update_check() -> bool {
    ["ZMD_NO_UPDATE_CHECK", "NO_UPDATE_NOTIFIER", "CI"]
        .iter()
        .any(|key| env::var_os(key).is_some_and(|v| !v.is_empty() && v != "0"))
}

fn env_forces_whats_new() -> bool {
    env::var_os("ZMD_SHOW_WHATS_NEW")
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
}

pub fn should_auto_show_whats_new(
    state_dir: Option<&Path>,
    loaded_state: Option<&UpdateState>,
    suppressed: bool,
) -> bool {
    if suppressed {
        return false;
    }
    if env_forces_whats_new() {
        return true;
    }
    if let Some(state) = loaded_state {
        if let Some(seen) = state.last_seen_version.as_deref() {
            return seen != CURRENT_VERSION;
        }
    }
    state_dir.is_some_and(has_prior_user_state)
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn write_atomic(target: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = target.parent().unwrap_or_else(|| Path::new("."));
    let file_name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("tmp");
    let temp = parent.join(format!(".{file_name}.tmp.{}", std::process::id()));
    fs::write(&temp, bytes)?;
    fs::rename(&temp, target).inspect_err(|_| {
        let _ = fs::remove_file(&temp);
    })
}

#[derive(Clone, Debug)]
pub struct RemoteCheckResult {
    pub latest_version: Option<String>,
    pub changelog: Option<String>,
    pub changelog_lang: Option<String>,
    pub etag: Option<String>,
    pub not_modified: bool,
    pub checked_at: u64,
}

fn resolve_https_proxy() -> Option<ureq::Proxy> {
    // Match curl's standard precedence for HTTPS URLs: HTTPS_PROXY before ALL_PROXY.
    for key in ["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy"] {
        let Some(raw) = env::var(key).ok().filter(|v| !v.trim().is_empty()) else {
            continue;
        };
        if let Ok(proxy) = ureq::Proxy::new(raw.trim()) {
            return Some(proxy);
        }
    }
    None
}

fn http_agent() -> ureq::Agent {
    let mut builder = ureq::Agent::config_builder()
        .timeout_connect(Some(CONNECT_TIMEOUT))
        .timeout_global(Some(GLOBAL_TIMEOUT))
        .http_status_as_error(false)
        .user_agent(format!("zmd/{CURRENT_VERSION}"));
    if let Some(proxy) = resolve_https_proxy() {
        builder = builder.proxy(Some(proxy));
    }
    builder.build().into()
}

pub fn fetch_remote_release(
    lang: Lang,
    cached_etag: Option<&str>,
    _source: ReleaseSource,
) -> Result<RemoteCheckResult, String> {
    let agent = http_agent();
    let mut req = agent.get(CRATES_IO_INDEX_URL);
    if let Some(etag) = cached_etag {
        req = req.header("If-None-Match", etag);
    }
    let mut resp = req.call().map_err(|e| format!("{e}"))?;
    let status = resp.status().as_u16();
    let checked_at = now_unix_secs();
    if status == 304 {
        return Ok(RemoteCheckResult {
            latest_version: None,
            changelog: None,
            changelog_lang: None,
            etag: cached_etag.map(str::to_owned),
            not_modified: true,
            checked_at,
        });
    }
    if !(200..300).contains(&status) {
        return Err(format!("HTTP {status}"));
    }
    let etag = resp
        .headers()
        .get("etag")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let body = resp
        .body_mut()
        .with_config()
        .limit(MAX_RESPONSE_BYTES)
        .read_to_string()
        .map_err(|e| format!("{e}"))?;
    let include_pre = SemVer::parse(CURRENT_VERSION).is_some_and(|v| v.is_prerelease());
    let latest_version = parse_crates_io_index_latest(&body, include_pre);
    let (changelog, changelog_lang) = if latest_version
        .as_deref()
        .is_some_and(|latest| is_newer(latest, CURRENT_VERSION))
    {
        fetch_remote_changelog(&agent, lang)
    } else {
        (None, None)
    };
    Ok(RemoteCheckResult {
        latest_version,
        changelog,
        changelog_lang,
        etag,
        not_modified: false,
        checked_at,
    })
}

fn fetch_remote_changelog(agent: &ureq::Agent, lang: Lang) -> (Option<String>, Option<String>) {
    let urls: &[(&str, &str)] = match lang {
        Lang::Zh => &[
            (RAW_CHANGELOG_ZH_URL, "zh"),
            (RAW_CHANGELOG_EN_URL, "en"),
        ],
        Lang::En => &[(RAW_CHANGELOG_EN_URL, "en")],
    };
    for &(url, code) in urls {
        let Ok(mut resp) = agent.get(url).call() else {
            continue;
        };
        if !(200..300).contains(&resp.status().as_u16()) {
            continue;
        }
        if let Ok(text) = resp
            .body_mut()
            .with_config()
            .limit(MAX_RESPONSE_BYTES)
            .read_to_string()
            && !parse_changelog(&text).is_empty()
        {
            return (Some(text), Some(code.to_string()));
        }
    }
    (None, None)
}

enum WorkerMsg {
    Done(Result<RemoteCheckResult, String>),
}

/// Non-blocking update manager for interactive `App`.
/// Background HTTP requests run on a detached thread and never block startup,
/// input handling, or exit.
pub struct UpdateManager {
    pub lang: Lang,
    pub install: InstallMethod,
    pub state_dir: Option<PathBuf>,
    pub state: UpdateState,
    pub suppressed: bool,
    pub checking: bool,
    pub last_error: Option<String>,
    rx: Option<mpsc::Receiver<WorkerMsg>>,
}

impl UpdateManager {
    pub fn disabled(lang: Lang) -> Self {
        Self {
            lang,
            install: InstallMethod::detect(),
            state_dir: None,
            state: UpdateState::default(),
            suppressed: true,
            checking: false,
            last_error: None,
            rx: None,
        }
    }

    pub fn new(
        state_dir: Option<PathBuf>,
        config_enabled: bool,
        cli_disabled: bool,
        lang: Lang,
    ) -> (Self, bool) {
        let suppressed = !config_enabled || cli_disabled || env_suppresses_update_check();
        let loaded = state_dir.as_deref().and_then(UpdateState::load);
        let open_whats_new =
            should_auto_show_whats_new(state_dir.as_deref(), loaded.as_ref(), suppressed);
        let state = loaded.unwrap_or_default();
        let install = InstallMethod::detect();
        let mut manager = Self {
            lang,
            install,
            state_dir,
            state,
            suppressed,
            checking: false,
            last_error: None,
            rx: None,
        };
        if !suppressed
            && !manager.install.is_dev()
            && manager.state.is_stale(now_unix_secs())
        {
            manager.spawn_check(false);
        }
        (manager, open_whats_new)
    }

    pub fn trigger_refresh(&mut self) {
        if self.checking {
            return;
        }
        self.last_error = None;
        self.spawn_check(true);
    }

    fn spawn_check(&mut self, force: bool) {
        let (tx, rx) = mpsc::channel();
        let lang = self.lang;
        let etag = if force {
            None
        } else {
            self.state.etag.clone()
        };
        let spawned = thread::Builder::new()
            .name("zmd-update".into())
            .spawn(move || {
                let res = fetch_remote_release(lang, etag.as_deref(), ReleaseSource::CratesIo);
                let _ = tx.send(WorkerMsg::Done(res));
            });
        if spawned.is_ok() {
            self.checking = true;
            self.rx = Some(rx);
        }
    }

    /// Non-blocking poll invoked by `App::background()`.
    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.rx else {
            return false;
        };
        match rx.try_recv() {
            Ok(WorkerMsg::Done(result)) => {
                self.checking = false;
                self.rx = None;
                match result {
                    Ok(remote) => {
                        self.last_error = None;
                        self.state.last_checked_at = Some(remote.checked_at);
                        if !remote.not_modified {
                            self.state.etag = remote.etag;
                            if remote.latest_version.is_some() {
                                self.state.remote_latest = remote.latest_version;
                            }
                            if remote.changelog.is_some() {
                                self.state.remote_changelog = remote.changelog;
                                self.state.remote_changelog_lang = remote.changelog_lang;
                            } else if self.remote_update_version().is_none() {
                                self.state.remote_changelog = None;
                                self.state.remote_changelog_lang = None;
                            }
                        }
                        self.persist();
                    }
                    Err(err) => {
                        self.last_error = Some(err);
                    }
                }
                true
            }
            Err(mpsc::TryRecvError::Empty) => false,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.checking = false;
                self.rx = None;
                false
            }
        }
    }

    pub fn remote_update_version(&self) -> Option<&str> {
        let latest = self.state.remote_latest.as_deref()?;
        is_newer(latest, CURRENT_VERSION).then_some(latest)
    }

    pub fn has_visible_badge(&self) -> bool {
        if self.suppressed || self.install.is_dev() {
            return false;
        }
        let Some(latest) = self.remote_update_version() else {
            return false;
        };
        self.state.dismissed_version.as_deref() != Some(latest)
    }

    pub fn mark_seen(&mut self) {
        if self.state.last_seen_version.as_deref() != Some(CURRENT_VERSION) {
            self.state.last_seen_version = Some(CURRENT_VERSION.to_string());
            self.persist();
        }
    }

    pub fn dismiss_remote(&mut self) -> bool {
        let Some(latest) = self.remote_update_version().map(str::to_owned) else {
            return false;
        };
        self.state.dismissed_version = Some(latest);
        self.persist();
        true
    }

    pub fn persist(&self) {
        if let Some(dir) = self.state_dir.as_deref() {
            let _ = self.state.save(dir);
        }
    }

    /// Return parsed changelog entries combining any fetched newer releases with embedded history.
    pub fn changelog_entries(&self) -> Vec<ReleaseEntry> {
        let local = parse_changelog(embedded_changelog(self.lang));
        let Some(remote_raw) = self.state.remote_changelog.as_deref() else {
            return local;
        };
        let remote = parse_changelog(remote_raw);
        if remote.is_empty() {
            return local;
        }
        let mut combined = Vec::new();
        for entry in remote {
            if is_newer(&entry.version, CURRENT_VERSION) {
                combined.push(entry);
            }
        }
        for entry in local {
            if !combined.iter().any(|e| e.version == entry.version) {
                combined.push(entry);
            }
        }
        combined
    }
}

/// Format foreground CLI output for `zmd --check-update`.
pub fn run_cli_check_update(lang: Lang) -> Result<String, String> {
    let install = InstallMethod::detect();
    let res = fetch_remote_release(lang, None, ReleaseSource::CratesIo)?;
    if let Some(dir) = default_state_dir() {
        let mut state = UpdateState::load(&dir).unwrap_or_default();
        state.last_checked_at = Some(res.checked_at);
        state.etag = res.etag.clone();
        if res.latest_version.is_some() {
            state.remote_latest = res.latest_version.clone();
        }
        if res.changelog.is_some() {
            state.remote_changelog = res.changelog.clone();
            state.remote_changelog_lang = res.changelog_lang.clone();
        }
        let _ = state.save(&dir);
    }

    let mut out = String::new();
    let latest = res.latest_version.as_deref().unwrap_or(CURRENT_VERSION);
    out.push_str(&format!(
        "{}: v{CURRENT_VERSION}\n",
        lang.pick("Current version", "当前版本")
    ));
    out.push_str(&format!(
        "{}: v{latest}\n",
        lang.pick("Latest on crates.io", "crates.io 最新版本")
    ));
    out.push_str(&format!(
        "{}: {}\n",
        lang.pick("Install method", "安装方式"),
        install.label(lang)
    ));

    if is_newer(latest, CURRENT_VERSION) {
        out.push_str(&format!(
            "\n{} v{CURRENT_VERSION} -> v{latest}\n",
            lang.pick("Update available:", "发现新版本:")
        ));
        out.push_str(&format!(
            "{}: {}\n",
            lang.pick("Upgrade", "升级命令"),
            install.upgrade_hint(lang)
        ));
        if let Some(raw) = res.changelog.as_deref() {
            let newer: Vec<_> = parse_changelog(raw)
                .into_iter()
                .filter(|e| is_newer(&e.version, CURRENT_VERSION))
                .collect();
            if !newer.is_empty() {
                out.push('\n');
                out.push_str(lang.pick("Changes:\n", "更新内容:\n"));
                for entry in newer {
                    match entry.date {
                        Some(d) => out.push_str(&format!("  v{} ({d})\n", entry.version)),
                        None => out.push_str(&format!("  v{}\n", entry.version)),
                    }
                    for b in entry.bullets {
                        out.push_str(&format!("    - {b}\n"));
                    }
                }
            }
        }
    } else {
        out.push_str(&format!(
            "\n{}\n",
            lang.pick("zmd is up to date.", "zmd 已是最新版本。")
        ));
    }

    let manual = manual_status(None);
    if !manual.is_up_to_date() {
        out.push_str(&format!(
            "{}\n",
            lang.pick(
                "Tip: run `zmd --install-man` to install/update English & Chinese man pages.",
                "提示: 运行 `zmd --install-man` 可一键安装或更新中英文 man 手册。"
            )
        ));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_ordering_and_prerelease() {
        let v014 = SemVer::parse("0.1.4").unwrap();
        let v015_rc1 = SemVer::parse("0.1.5-rc.1").unwrap();
        let v015_rc2 = SemVer::parse("0.1.5-rc.2").unwrap();
        let v015 = SemVer::parse("v0.1.5").unwrap();
        let v020 = SemVer::parse("0.2.0").unwrap();
        assert!(v014 < v015_rc1);
        assert!(v015_rc1 < v015_rc2);
        assert!(v015_rc2 < v015);
        assert!(v015 < v020);
        assert!(is_newer("0.1.6", "0.1.5"));
        assert!(!is_newer("0.1.5", "0.1.5"));
        assert!(!is_newer("0.1.4", "0.1.5"));
    }

    #[test]
    fn parses_crates_io_sparse_index_ndjson() {
        let sample = r#"
{"name":"zmd","vers":"0.1.4","yanked":false}
{"name":"zmd","vers":"0.1.6-beta.1","yanked":false}
{"name":"zmd","vers":"0.1.5","yanked":false}
{"name":"zmd","vers":"0.2.0","yanked":true}
"#;
        assert_eq!(
            parse_crates_io_index_latest(sample, false).as_deref(),
            Some("0.1.5")
        );
        assert_eq!(
            parse_crates_io_index_latest(sample, true).as_deref(),
            Some("0.1.6-beta.1")
        );
    }

    #[test]
    fn parses_embedded_bilingual_changelogs() {
        let en = parse_changelog(CHANGELOG_EN);
        let zh = parse_changelog(CHANGELOG_ZH);
        assert!(!en.is_empty());
        assert_eq!(en.len(), zh.len());
        assert_eq!(en[0].version, zh[0].version);
        assert!(!en[0].bullets.is_empty());
        assert!(!zh[0].bullets.is_empty());
    }

    #[test]
    fn detects_install_methods() {
        let cargo_home = Path::new("/home/alice/.cargo");
        assert_eq!(
            InstallMethod::detect_from(
                Some(Path::new("/home/alice/repo/target/release/zmd")),
                Some(cargo_home),
                None,
            ),
            InstallMethod::DevBuild
        );
        assert_eq!(
            InstallMethod::detect_from(
                Some(Path::new("/opt/homebrew/Cellar/zmd/0.1.5/bin/zmd")),
                Some(cargo_home),
                None,
            ),
            InstallMethod::Homebrew
        );
        let reg_json = r#"{"installs":{"zmd 0.1.5 (registry+https://github.com/rust-lang/crates.io-index)":{}}}"#;
        assert_eq!(
            InstallMethod::detect_from(
                Some(Path::new("/home/alice/.cargo/bin/zmd")),
                Some(cargo_home),
                Some(reg_json),
            ),
            InstallMethod::CargoRegistry
        );
        let git_json = r#"{"installs":{"zmd 0.1.5 (git+https://github.com/ZHDI-1/zmd#abc123)":{}}}"#;
        assert_eq!(
            InstallMethod::detect_from(
                Some(Path::new("/home/alice/.cargo/bin/zmd")),
                Some(cargo_home),
                Some(git_json),
            ),
            InstallMethod::CargoGit {
                url: Some("https://github.com/ZHDI-1/zmd".into())
            }
        );
        assert_eq!(
            InstallMethod::detect_from(Some(Path::new("/usr/bin/zmd")), Some(cargo_home), None),
            InstallMethod::SystemPackage
        );
    }

    #[test]
    fn installs_and_verifies_bilingual_manuals() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            manual_status(Some(dir.path())),
            ManualStatus::NotInstalled(dir.path().to_path_buf())
        );
        let installed = install_manuals(Some(dir.path())).unwrap();
        assert_eq!(fs::read(&installed.en_path).unwrap(), MANUAL_EN);
        assert_eq!(fs::read(&installed.zh_path).unwrap(), MANUAL_ZH);
        assert_eq!(
            manual_status(Some(dir.path())),
            ManualStatus::UpToDate(dir.path().to_path_buf())
        );
        fs::write(&installed.zh_path, b"old").unwrap();
        assert_eq!(
            manual_status(Some(dir.path())),
            ManualStatus::Outdated(dir.path().to_path_buf())
        );
    }

    #[test]
    fn auto_whats_new_triggers_on_upgrade_not_fresh_dir() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!should_auto_show_whats_new(Some(dir.path()), None, false));

        // Legacy user upgrading from <=0.1.4 (has docs/ dir, no update.json)
        fs::create_dir(dir.path().join("docs")).unwrap();
        assert!(should_auto_show_whats_new(Some(dir.path()), None, false));

        // After seeing current version
        let seen = UpdateState {
            last_seen_version: Some(CURRENT_VERSION.to_string()),
            ..Default::default()
        };
        assert!(!should_auto_show_whats_new(
            Some(dir.path()),
            Some(&seen),
            false
        ));

        // Upgrading from an older seen version
        let older = UpdateState {
            last_seen_version: Some("0.0.1".into()),
            ..Default::default()
        };
        assert!(should_auto_show_whats_new(
            Some(dir.path()),
            Some(&older),
            false
        ));
        // Suppressed disables auto-popup
        assert!(!should_auto_show_whats_new(
            Some(dir.path()),
            Some(&older),
            true
        ));
    }
}
