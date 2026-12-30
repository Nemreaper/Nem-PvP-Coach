//! Data folder, settings and World of Warcraft folder discovery. No personal paths.
use crate::storage::JsonFile;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

const SETTINGS_FILE: JsonFile<Settings> =
    JsonFile::new("settings.json", "settings", "Saved settings", true);
const CALIBRATION_FILE: JsonFile<CalibrationStore> = JsonFile::new(
    "calibration.json",
    "calibration verdicts",
    "Saved calibration verdicts",
    false,
);

fn app_data_base_for(
    os: &str,
    local_app_data: Option<&std::ffi::OsStr>,
    home: Option<&std::ffi::OsStr>,
    xdg_data_home: Option<&std::ffi::OsStr>,
) -> Option<PathBuf> {
    match os {
        "windows" => local_app_data
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                home.filter(|v| !v.is_empty())
                    .map(|h| PathBuf::from(h).join("AppData").join("Local"))
            }),
        "macos" => home
            .filter(|v| !v.is_empty())
            .map(|h| PathBuf::from(h).join("Library").join("Application Support")),
        _ => xdg_data_home
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                home.filter(|v| !v.is_empty())
                    .map(|h| PathBuf::from(h).join(".local").join("share"))
            }),
    }
}

fn local_app_data() -> Option<PathBuf> {
    app_data_base_for(
        std::env::consts::OS,
        std::env::var_os("LOCALAPPDATA").as_deref(),
        std::env::var_os("HOME").as_deref(),
        std::env::var_os("XDG_DATA_HOME").as_deref(),
    )
}

fn resolve_data_dir(base: Option<&Path>, over: Option<PathBuf>) -> Result<PathBuf, String> {
    if let Some(dir) = over {
        return Ok(dir);
    }
    base.map(|b| b.join(crate::APP_NAME.replace(' ', "")))
        .ok_or_else(|| {
            "Could not determine persistent application data directory (HOME / LOCALAPPDATA is unset or empty). Pass --data-dir <PATH> to specify a data folder.".to_string()
        })
}

/// Platform app-data directory (`%LOCALAPPDATA%\NemPvPCoach` on Windows,
/// `~/Library/Application Support/NemPvPCoach` on macOS), or the override from `--data-dir`.
/// Returns an error rather than falling back to a temporary directory when no persistent
/// home/data location is available.
pub fn data_dir(over: Option<PathBuf>) -> Result<PathBuf, String> {
    let base = if over.is_some() {
        None
    } else {
        local_app_data()
    };
    let dir = resolve_data_dir(base.as_deref(), over)?;
    let _ = fs::create_dir_all(&dir);
    Ok(dir)
}

/// Open a folder in the platform's file manager (Explorer on Windows, Finder on macOS).
pub fn open_folder(path: &Path) {
    #[cfg(windows)]
    let mut cmd = std::process::Command::new("explorer");
    #[cfg(target_os = "macos")]
    let mut cmd = std::process::Command::new("open");
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = std::process::Command::new("xdg-open");
    let _ = cmd.arg(path).spawn();
}

/// Copy the earlier name's data once, when the new folder does not exist yet. The old
/// folder is left as it is.
pub fn adopt_old_data() {
    let Some(base) = local_app_data() else {
        return;
    };
    copy_once(
        &base.join(crate::OLD_DATA_NAME),
        &base.join(crate::APP_NAME.replace(' ', "")),
    );
}

fn copy_once(old: &Path, new: &Path) {
    if new.exists() || !old.is_dir() {
        return;
    }
    // Copy beside the target and rename, so a half copy is never taken for the data.
    let staging = new.with_extension("copying");
    let _ = fs::remove_dir_all(&staging);
    if copy_dir(old, &staging).is_ok() {
        let _ = fs::rename(&staging, new);
    }
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for e in fs::read_dir(from)? {
        let e = e?;
        let target = to.join(e.file_name());
        if e.file_type()?.is_dir() {
            copy_dir(&e.path(), &target)?;
        } else {
            fs::copy(e.path(), target)?;
        }
    }
    Ok(())
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct LogModes {
    pub arena_2v2: bool,
    pub arena_3v3: bool,
    pub solo_shuffle: bool,
    pub rated_bg: bool,
    pub bg_blitz: bool,
    pub unrated_bg: bool,
}

impl Default for LogModes {
    fn default() -> Self {
        Self {
            arena_2v2: true,
            arena_3v3: true,
            solo_shuffle: true,
            rated_bg: true,
            bg_blitz: true,
            unrated_bg: false,
        }
    }
}

impl LogModes {
    /// Whether matches from the given engine bracket are currently enabled.
    pub fn allows_bracket(&self, bracket: impl AsRef<str>) -> bool {
        match engine::Bracket::parse(bracket.as_ref()) {
            engine::Bracket::Arena2v2 => self.arena_2v2,
            engine::Bracket::Arena3v3 => self.arena_3v3,
            engine::Bracket::Shuffle => self.solo_shuffle,
            engine::Bracket::Skirmish => self.arena_2v2 || self.arena_3v3,
            engine::Bracket::Rbg => self.rated_bg,
            engine::Bracket::Blitz => self.bg_blitz,
            engine::Bracket::UnratedBg => self.unrated_bg,
            engine::Bracket::Other(_) => false,
        }
    }
}

/// Review severity filter persisted in `settings.json`.
/// Uses a lenient deserializer so unrecognized strings fall back to `All` without
/// triggering a `.bad` settings quarantine (`MN-N6`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ImpactFilter {
    #[default]
    All,
    CriticalHigh,
}

impl<'de> Deserialize<'de> for ImpactFilter {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = serde_json::Value::deserialize(deserializer)?;
        Ok(match raw.as_str() {
            Some("critical_high") => Self::CriticalHigh,
            _ => Self::All,
        })
    }
}

/// External video player preference for Local Replays (`ADR-0005`).
/// Uses a lenient deserializer so unrecognized strings fall back to `Auto` without
/// triggering a `.bad` settings quarantine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReplayPlayerKind {
    #[default]
    Auto,
    Mpv,
    Ffplay,
    Vlc,
    OsDefault,
    Custom,
}

impl ReplayPlayerKind {
    pub const ALL: [Self; 6] = [
        Self::Auto,
        Self::Mpv,
        Self::Ffplay,
        Self::Vlc,
        Self::OsDefault,
        Self::Custom,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Mpv => "mpv",
            Self::Ffplay => "ffplay",
            Self::Vlc => "VLC",
            Self::OsDefault => "OS Default",
            Self::Custom => "Custom",
        }
    }
}

impl<'de> Deserialize<'de> for ReplayPlayerKind {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = serde_json::Value::deserialize(deserializer)?;
        Ok(match raw.as_str() {
            Some("mpv") => Self::Mpv,
            Some("ffplay") => Self::Ffplay,
            Some("vlc") => Self::Vlc,
            Some("os_default") => Self::OsDefault,
            Some("custom") => Self::Custom,
            _ => Self::Auto,
        })
    }
}

/// External video player playback speed preset (`0.5x`, `0.75x`, `1.0x`).
/// Uses a lenient deserializer so unrecognized strings fall back to `Normal` without
/// triggering a `.bad` settings quarantine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReplaySpeed {
    Half,
    ThreeQuarter,
    #[default]
    Normal,
}

impl ReplaySpeed {
    pub const ALL: [Self; 3] = [Self::Half, Self::ThreeQuarter, Self::Normal];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Half => "0.5x",
            Self::ThreeQuarter => "0.75x",
            Self::Normal => "1x",
        }
    }

    pub const fn arg_value(self) -> &'static str {
        match self {
            Self::Half => "0.5",
            Self::ThreeQuarter => "0.75",
            Self::Normal => "1.0",
        }
    }
}

impl<'de> Deserialize<'de> for ReplaySpeed {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = serde_json::Value::deserialize(deserializer)?;
        Ok(match raw.as_str() {
            Some("half") => Self::Half,
            Some("three_quarter") => Self::ThreeQuarter,
            _ => Self::Normal,
        })
    }
}

pub const DEFAULT_REPLAY_CUSTOM_ARGS: &str = "--start={seconds} {file}";
pub const DEFAULT_REPLAY_LEAD_IN_SECS: u8 = 3;
pub const MAX_REPLAY_LEAD_IN_SECS: u8 = 10;
pub const MIN_REPLAY_OFFSET_MS: i32 = -30_000;
pub const MAX_REPLAY_OFFSET_MS: i32 = 30_000;
pub const MAX_REPLAY_OFFSETS: usize = 256;

/// Built-in recording video quality preset (`ADR-0007`).
/// Uses a lenient deserializer so unknown strings fall back to `P1080Fps60` without `.bad` quarantine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordingPreset {
    P720Fps60,
    P1080Fps30,
    #[default]
    P1080Fps60,
}

impl RecordingPreset {
    pub const ALL: [Self; 3] = [Self::P720Fps60, Self::P1080Fps30, Self::P1080Fps60];

    pub const fn label(self) -> &'static str {
        match self {
            Self::P720Fps60 => "720p60",
            Self::P1080Fps30 => "1080p30",
            Self::P1080Fps60 => "1080p60",
        }
    }

    pub const fn dimensions(self) -> (u32, u32) {
        match self {
            Self::P720Fps60 => (1280, 720),
            Self::P1080Fps30 | Self::P1080Fps60 => (1920, 1080),
        }
    }

    pub const fn fps(self) -> u32 {
        match self {
            Self::P720Fps60 | Self::P1080Fps60 => 60,
            Self::P1080Fps30 => 30,
        }
    }

    pub const fn bitrate_bps(self) -> u32 {
        match self {
            Self::P720Fps60 => 6_000_000,
            Self::P1080Fps30 => 8_000_000,
            Self::P1080Fps60 => 12_000_000,
        }
    }
}

impl<'de> Deserialize<'de> for RecordingPreset {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = serde_json::Value::deserialize(deserializer)?;
        Ok(match raw.as_str() {
            Some("p720_fps60") | Some("720p60") => Self::P720Fps60,
            Some("p1080_fps30") | Some("1080p30") => Self::P1080Fps30,
            _ => Self::P1080Fps60,
        })
    }
}

/// Built-in recording audio capture mode (`ADR-0007`).
/// Uses a lenient deserializer so unknown strings fall back to `GameOnly` without `.bad` quarantine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordingAudioMode {
    #[default]
    GameOnly,
    System,
    Off,
}

impl RecordingAudioMode {
    pub const ALL: [Self; 3] = [Self::GameOnly, Self::System, Self::Off];

    pub const fn label(self) -> &'static str {
        match self {
            Self::GameOnly => "WoW Game Audio",
            Self::System => "System Audio",
            Self::Off => "Off",
        }
    }

    pub const fn wire_str(self) -> &'static str {
        match self {
            Self::GameOnly => "game",
            Self::System => "system",
            Self::Off => "off",
        }
    }
}

impl<'de> Deserialize<'de> for RecordingAudioMode {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = serde_json::Value::deserialize(deserializer)?;
        Ok(match raw.as_str() {
            Some("system") => Self::System,
            Some("off") => Self::Off,
            _ => Self::GameOnly,
        })
    }
}

/// Arena brackets eligible for built-in recording (`ADR-0002`: Battlegrounds excluded).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecordingModeFilter {
    pub arena_2v2: bool,
    pub arena_3v3: bool,
    pub solo_shuffle: bool,
    pub skirmish: bool,
}

impl Default for RecordingModeFilter {
    fn default() -> Self {
        Self {
            arena_2v2: true,
            arena_3v3: true,
            solo_shuffle: true,
            skirmish: true,
        }
    }
}

impl RecordingModeFilter {
    /// True when built-in recording is enabled for `bracket` (Battlegrounds always `false`).
    pub const fn allows_bracket(&self, bracket: &engine::Bracket) -> bool {
        match bracket {
            engine::Bracket::Arena2v2 => self.arena_2v2,
            engine::Bracket::Arena3v3 => self.arena_3v3,
            engine::Bracket::Shuffle => self.solo_shuffle,
            engine::Bracket::Skirmish => self.skirmish,
            engine::Bracket::Blitz
            | engine::Bracket::Rbg
            | engine::Bracket::UnratedBg
            | engine::Bracket::Other(_) => false,
        }
    }
}

pub const MIN_RECORDING_MAX_DURATION_MINS: u16 = 5;
pub const MAX_RECORDING_MAX_DURATION_MINS: u16 = 120;
pub const DEFAULT_RECORDING_MAX_DURATION_MINS: u16 = 30;
pub const RECORDING_DURATION_CHIPS: [u16; 4] = [15, 30, 45, 60];

pub const MIN_RECORDING_STORAGE_CAP_GB: u32 = 5;
pub const MAX_RECORDING_STORAGE_CAP_GB: u32 = 2000;
pub const DEFAULT_RECORDING_STORAGE_CAP_GB: u32 = 50;
pub const RECORDING_CAP_GB_CHIPS: [u32; 4] = [25, 50, 100, 200];

pub fn clamp_recording_max_duration_mins(mins: u16) -> u16 {
    mins.clamp(
        MIN_RECORDING_MAX_DURATION_MINS,
        MAX_RECORDING_MAX_DURATION_MINS,
    )
}

pub fn clamp_recording_storage_cap_gb(gb: u32) -> u32 {
    gb.clamp(MIN_RECORDING_STORAGE_CAP_GB, MAX_RECORDING_STORAGE_CAP_GB)
}

fn default_recording_max_duration_mins() -> u16 {
    DEFAULT_RECORDING_MAX_DURATION_MINS
}

fn default_recording_storage_cap_gb() -> u32 {
    DEFAULT_RECORDING_STORAGE_CAP_GB
}

fn deserialize_recording_max_duration_mins<'de, D>(deserializer: D) -> Result<u16, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw = serde_json::Value::deserialize(deserializer)?;
    let parsed = raw
        .as_u64()
        .and_then(|n| u16::try_from(n).ok())
        .unwrap_or(DEFAULT_RECORDING_MAX_DURATION_MINS);
    Ok(clamp_recording_max_duration_mins(parsed))
}

fn deserialize_recording_storage_cap_gb<'de, D>(deserializer: D) -> Result<u32, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw = serde_json::Value::deserialize(deserializer)?;
    let parsed = raw
        .as_u64()
        .and_then(|n| u32::try_from(n).ok())
        .unwrap_or(DEFAULT_RECORDING_STORAGE_CAP_GB);
    Ok(clamp_recording_storage_cap_gb(parsed))
}

fn default_replay_custom_args() -> String {
    DEFAULT_REPLAY_CUSTOM_ARGS.to_string()
}

fn default_replay_lead_in_secs() -> u8 {
    DEFAULT_REPLAY_LEAD_IN_SECS
}

fn default_replay_follow_video() -> bool {
    true
}

pub fn clamp_replay_lead_in(secs: u8) -> u8 {
    secs.min(MAX_REPLAY_LEAD_IN_SECS)
}

pub fn clamp_replay_offset_ms(ms: i32) -> i32 {
    ms.clamp(MIN_REPLAY_OFFSET_MS, MAX_REPLAY_OFFSET_MS)
}

/// Normalize a replay filename, path, or stem into the canonical ASCII-lowercased `.mp4` stem key.
/// Splits on both `/` and `\` so Windows and POSIX paths normalize identically on every OS.
pub fn normalize_replay_stem_key(stem_or_path: &str) -> String {
    let trimmed = stem_or_path.trim_end_matches(['/', '\\']);
    let name = trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed);
    let lower = name.to_ascii_lowercase();
    lower.strip_suffix(".mp4").unwrap_or(&lower).to_string()
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Settings {
    pub logs_dir: Option<PathBuf>,
    /// Match ids the owner marked with a star.
    #[serde(default)]
    pub starred: Vec<String>,
    #[serde(default)]
    pub addons_dir: Option<PathBuf>,
    #[serde(default)]
    pub logger_skipped: bool,
    #[serde(default)]
    pub log_modes: LogModes,
    /// Rule slugs muted locally by the player (sorted, deduped; unknown slugs ignored harmlessly).
    #[serde(default)]
    pub muted_rules: Vec<String>,
    /// Persisted Review impact filter (`all` or `critical_high`).
    #[serde(default)]
    pub review_impact_filter: ImpactFilter,
    /// One-time migration version for rule-split mute inheritance (`RULE_VERSION = 10`).
    #[serde(default)]
    pub rule_split_migration: u32,
    /// Optional explicit local WarcraftRecorder Replay Folder (`None` = auto-detect unless `--no-detect`).
    #[serde(default)]
    pub replays_dir: Option<PathBuf>,
    #[serde(default)]
    pub replay_player: ReplayPlayerKind,
    #[serde(default)]
    pub replay_custom_exe: Option<String>,
    #[serde(default = "default_replay_custom_args")]
    pub replay_custom_args: String,
    #[serde(default = "default_replay_lead_in_secs")]
    pub replay_lead_in_secs: u8,
    #[serde(default)]
    pub replay_default_offset_ms: i32,
    #[serde(default = "default_replay_follow_video")]
    pub replay_follow_video: bool,
    #[serde(default)]
    pub replay_loop_mistake: bool,
    #[serde(default)]
    pub replay_speed: ReplaySpeed,
    /// Per-replay sync offsets (ms), keyed strictly by ASCII-lowercased `.mp4` stem.
    #[serde(default)]
    pub replay_offsets: BTreeMap<String, i32>,
    /// Built-in local recording opt-in toggle (`false` on first launch, `D3`).
    #[serde(default)]
    pub recording_enabled: bool,
    /// Optional explicit folder for native recordings (`None` = `<OS Videos>\Nem-PvP-Coach` when not under `--no-detect`).
    #[serde(default)]
    pub recording_dir: Option<PathBuf>,
    #[serde(default)]
    pub recording_preset: RecordingPreset,
    #[serde(default)]
    pub recording_audio_mode: RecordingAudioMode,
    #[serde(
        default = "default_recording_max_duration_mins",
        deserialize_with = "deserialize_recording_max_duration_mins"
    )]
    pub recording_max_duration_mins: u16,
    #[serde(
        default = "default_recording_storage_cap_gb",
        deserialize_with = "deserialize_recording_storage_cap_gb"
    )]
    pub recording_storage_cap_gb: u32,
    #[serde(default)]
    pub recording_modes: RecordingModeFilter,
    /// ASCII-lowercased `.mp4` stem keys of native recordings pinned against FIFO auto-pruning (separate from `starred`).
    #[serde(default)]
    pub pinned_replays: BTreeSet<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            logs_dir: None,
            starred: Vec::new(),
            addons_dir: None,
            logger_skipped: false,
            log_modes: LogModes::default(),
            muted_rules: Vec::new(),
            review_impact_filter: ImpactFilter::default(),
            rule_split_migration: 0,
            replays_dir: None,
            replay_player: ReplayPlayerKind::Auto,
            replay_custom_exe: None,
            replay_custom_args: default_replay_custom_args(),
            replay_lead_in_secs: default_replay_lead_in_secs(),
            replay_default_offset_ms: 0,
            replay_follow_video: default_replay_follow_video(),
            replay_loop_mistake: false,
            replay_speed: ReplaySpeed::Normal,
            replay_offsets: BTreeMap::new(),
            recording_enabled: false,
            recording_dir: None,
            recording_preset: RecordingPreset::P1080Fps60,
            recording_audio_mode: RecordingAudioMode::GameOnly,
            recording_max_duration_mins: DEFAULT_RECORDING_MAX_DURATION_MINS,
            recording_storage_cap_gb: DEFAULT_RECORDING_STORAGE_CAP_GB,
            recording_modes: RecordingModeFilter::default(),
            pinned_replays: BTreeSet::new(),
        }
    }
}

impl Settings {
    /// Resolve the effective sync offset (ms) for a replay given its provenance (`F2`).
    ///
    /// Explicit per-stem overrides in `replay_offsets` always win. When no per-stem override
    /// exists, native `NemPvPCoach` recordings strictly default to `0 ms` (never inheriting
    /// WarcraftRecorder's `replay_default_offset_ms`), while WarcraftRecorder recordings use
    /// `clamp_replay_offset_ms(replay_default_offset_ms)`.
    #[cfg(test)]
    pub fn effective_replay_offset_ms(
        &self,
        stem_or_path: &str,
        source: engine::local_replays::ReplaySource,
    ) -> i32 {
        let key = normalize_replay_stem_key(stem_or_path);
        if !key.is_empty()
            && let Some(&ms) = self.replay_offsets.get(&key)
        {
            return clamp_replay_offset_ms(ms);
        }
        match source {
            engine::local_replays::ReplaySource::NemPvPCoach => 0,
            engine::local_replays::ReplaySource::WarcraftRecorder => {
                clamp_replay_offset_ms(self.replay_default_offset_ms)
            }
        }
    }

    /// Update a per-replay sync offset with provenance-aware default removal (`F2`).
    ///
    /// Clamps values to `-30_000..=30_000`, removes the key when the value matches that source's
    /// default (`0` for `NemPvPCoach`, `replay_default_offset_ms` for `WarcraftRecorder`), and
    /// evicts the lexicographically earliest key via `pop_first()` before inserting once `len >= 256`.
    pub fn set_replay_offset_for_source(
        &mut self,
        stem_or_path: &str,
        source: engine::local_replays::ReplaySource,
        offset_ms: i32,
    ) {
        let key = normalize_replay_stem_key(stem_or_path);
        if key.is_empty() {
            return;
        }
        let clamped = clamp_replay_offset_ms(offset_ms);
        let source_default = match source {
            engine::local_replays::ReplaySource::NemPvPCoach => 0,
            engine::local_replays::ReplaySource::WarcraftRecorder => {
                clamp_replay_offset_ms(self.replay_default_offset_ms)
            }
        };
        if clamped == source_default {
            self.replay_offsets.remove(&key);
            return;
        }
        if !self.replay_offsets.contains_key(&key) {
            while self.replay_offsets.len() >= MAX_REPLAY_OFFSETS {
                self.replay_offsets.pop_first();
            }
        }
        self.replay_offsets.insert(key, clamped);
    }

    /// Update a per-replay sync offset keyed strictly by the ASCII-lowercased `.mp4` stem
    /// (compatibility wrapper defaulting to `ReplaySource::WarcraftRecorder`).
    #[cfg(test)]
    pub fn set_replay_offset(&mut self, stem_or_path: &str, offset_ms: i32) {
        self.set_replay_offset_for_source(
            stem_or_path,
            engine::local_replays::ReplaySource::WarcraftRecorder,
            offset_ms,
        );
    }
    /// Apply one-time parent->child mute inheritance for split rules without overwriting
    /// later manual child unmutes on subsequent launches.
    fn apply_rule_split_migration(&mut self) -> bool {
        if self.rule_split_migration >= 1 {
            return false;
        }
        for &(parent, child) in engine::RULE_SPLITS {
            if self.muted_rules.iter().any(|s| s == parent)
                && !self.muted_rules.iter().any(|s| s == child)
            {
                self.muted_rules.push(child.to_string());
            }
        }
        self.muted_rules.sort();
        self.muted_rules.dedup();
        self.rule_split_migration = 1;
        true
    }

    /// Load `settings.json`, returning `Ok(Default)` only if the file does not exist.
    pub fn load(dir: &Path) -> Result<Self, String> {
        let existed = dir.join("settings.json").exists();
        let mut s = SETTINGS_FILE.load(dir)?;
        if s.apply_rule_split_migration() && existed {
            let _ = s.save(dir);
        }
        Ok(s)
    }

    /// Load `settings.json` at startup with `.bad` backup and I/O-error pause recovery.
    pub fn load_with_notice(dir: &Path) -> Result<(Self, Option<String>), String> {
        let existed = dir.join("settings.json").exists();
        let (mut s, notice) = SETTINGS_FILE.load_with_notice(dir)?;
        if s.apply_rule_split_migration() && existed && notice.is_none() {
            let _ = s.save(dir);
        }
        Ok((s, notice))
    }

    pub fn save(&self, dir: &Path) -> Result<(), String> {
        SETTINGS_FILE.save(dir, self)
    }

    /// Read `settings.json`, apply `f`, and save atomically.
    pub fn update(dir: &Path, f: impl FnOnce(&mut Self)) -> Result<Self, String> {
        SETTINGS_FILE.update(dir, |s| {
            s.apply_rule_split_migration();
            f(s);
        })
    }
}

/// R27 user calibration verdict for a flagged mistake in Review (re-exported from `engine`).
pub use engine::CalibrationVerdict;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalibrationEntry {
    pub round_id: String,
    pub at_ms: u32,
    pub rule: String,
    pub fact: String,
    pub verdict: CalibrationVerdict,
}

fn entry_key(e: &CalibrationEntry) -> (&str, u32, &str, &str) {
    (
        e.round_id.as_str(),
        e.at_ms,
        e.rule.as_str(),
        e.fact.as_str(),
    )
}

/// Local persistence for R27 fair / not-fair rule calibration judgments (`calibration.json`).
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct CalibrationStore {
    #[serde(default)]
    pub entries: Vec<CalibrationEntry>,
    /// True when the startup read failed with an I/O error; blocks saves until a re-read succeeds.
    #[serde(skip)]
    pub read_failed: bool,
}

impl CalibrationStore {
    pub fn load(dir: &Path) -> Result<Self, String> {
        CALIBRATION_FILE.load(dir)
    }

    /// Load `calibration.json` at startup with `.bad` backup and I/O-error pause recovery.
    pub fn load_with_notice(dir: &Path) -> Result<(Self, Option<String>), String> {
        CALIBRATION_FILE.load_with_notice(dir)
    }

    pub fn save(&self, dir: &Path) -> Result<(), String> {
        if self.read_failed {
            return Err(
                "Saving calibration.json is paused because the file could not be read at startup."
                    .into(),
            );
        }
        CALIBRATION_FILE.save(dir, self)
    }

    /// Build the engine `MistakeFilter` carrying EVERY calibration entry (`Fair` and `NotFair`)
    /// alongside muted rules so `stored_triple_count` matches identically on both sides (`MN-F5`).
    pub fn to_mistake_filter(&self, muted_rules: &[String]) -> engine::MistakeFilter {
        engine::MistakeFilter {
            muted_rules: muted_rules.iter().cloned().collect(),
            calibration: self
                .entries
                .iter()
                .map(|e| engine::CalibrationRecord {
                    round_id: e.round_id.clone(),
                    at_ms: e.at_ms,
                    rule: e.rule.clone(),
                    fact: e.fact.clone(),
                    verdict: e.verdict,
                })
                .collect(),
        }
    }

    #[allow(dead_code)]
    pub fn verdict_for(
        &self,
        round_id: &str,
        at_ms: u32,
        rule: &str,
        fact: &str,
    ) -> Option<CalibrationVerdict> {
        engine::match_calibration_index(
            &self.entries,
            round_id,
            at_ms,
            rule,
            fact,
            0,
            entry_key,
            |e| e.verdict,
        )
        .map(|idx| self.entries[idx].verdict)
    }

    /// Resolve verdict for a projected Review `Mistake` using the shared engine matcher and
    /// `m.triple_count`. Legacy all-individually-dismissed death groups (`m.dismissed == true`)
    /// report active `CalibrationVerdict::NotFair` even when no primary grouped entry exists.
    pub fn verdict_for_mistake(
        &self,
        round_id: &str,
        m: &crate::model::Mistake,
    ) -> Option<CalibrationVerdict> {
        let rule = m.rule.as_deref().unwrap_or("other");
        if let Some(idx) = engine::match_calibration_index(
            &self.entries,
            round_id,
            m.at_ms,
            rule,
            &m.text,
            m.triple_count as usize,
            entry_key,
            |e| e.verdict,
        ) {
            return Some(self.entries[idx].verdict);
        }
        m.dismissed.then_some(CalibrationVerdict::NotFair)
    }

    /// Toggle a verdict for a specific finding and persist atomically.
    /// Clicking the already-active verdict clears it and returns `Ok(None)`.
    /// If reading or saving fails, leaves existing disk data untouched and returns `Err`.
    #[allow(dead_code)]
    pub fn toggle(
        &mut self,
        dir: &Path,
        round_id: &str,
        at_ms: u32,
        rule: &str,
        fact: &str,
        verdict: CalibrationVerdict,
    ) -> Result<Option<CalibrationVerdict>, String> {
        self.toggle_inner(
            dir,
            round_id,
            at_ms,
            rule,
            fact,
            1,
            false,
            &[],
            None,
            verdict,
        )
    }

    /// Toggle a verdict for a projected Review `Mistake`, preserving `m.triple_count` and
    /// single-click aggregate restore (`G1-D1`) on dismissed grouped death cards.
    pub fn toggle_mistake(
        &mut self,
        dir: &Path,
        round_id: &str,
        m: &crate::model::Mistake,
        verdict: CalibrationVerdict,
    ) -> Result<Option<CalibrationVerdict>, String> {
        let rule = m.rule.as_deref().unwrap_or("other");
        self.toggle_inner(
            dir,
            round_id,
            m.at_ms,
            rule,
            &m.text,
            m.triple_count as usize,
            m.dismissed,
            &m.member_keys,
            m.grouped_text.as_deref(),
            verdict,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn toggle_inner(
        &mut self,
        dir: &Path,
        round_id: &str,
        at_ms: u32,
        rule: &str,
        fact: &str,
        triple_count: usize,
        dismissed: bool,
        member_keys: &[(String, String)],
        grouped_text: Option<&str>,
        verdict: CalibrationVerdict,
    ) -> Result<Option<CalibrationVerdict>, String> {
        if self.read_failed {
            let reloaded = Self::load(dir)?;
            self.entries = reloaded.entries;
            self.read_failed = false;
        }
        let prev = self.entries.clone();
        // G1-D1: When `dismissed == true && !member_keys.is_empty()` (e.g. an all-individually-dismissed
        // legacy death group or a dismissed v7 grouped death card), run the aggregate restore clearing
        // ALL matching `member_keys` `NotFair` entries BEFORE the ordinary single-entry exact-match
        // toggle branch so sibling legacy entries are never left behind.
        let out = if dismissed && !member_keys.is_empty() {
            let mut removed_any = false;
            self.entries.retain(|e| {
                let is_member_not_fair = e.round_id == round_id
                    && e.at_ms == at_ms
                    && e.verdict == CalibrationVerdict::NotFair
                    && member_keys
                        .iter()
                        .any(|(mr, mf)| e.rule == *mr && e.fact == *mf);
                if is_member_not_fair {
                    removed_any = true;
                    false
                } else {
                    true
                }
            });
            // Also clear any grouped-card NotFair entry (v7 grouped dismissal case).
            if let Some(idx) = engine::match_calibration_index(
                &self.entries,
                round_id,
                at_ms,
                rule,
                fact,
                triple_count,
                entry_key,
                |e| e.verdict,
            ) && self.entries[idx].verdict == CalibrationVerdict::NotFair
            {
                self.entries.remove(idx);
                removed_any = true;
            }
            if removed_any {
                match verdict {
                    CalibrationVerdict::NotFair => None,
                    CalibrationVerdict::Fair => {
                        // F1: Store the regrouped card's text when flipping a fully-dismissed
                        // legacy death group to Fair so re-projection matches immediately.
                        let fair_fact = grouped_text.unwrap_or(fact);
                        if let Some(idx) = engine::match_calibration_index(
                            &self.entries,
                            round_id,
                            at_ms,
                            rule,
                            fair_fact,
                            triple_count,
                            entry_key,
                            |e| e.verdict,
                        ) {
                            self.entries[idx].rule = rule.to_string();
                            self.entries[idx].verdict = CalibrationVerdict::Fair;
                            self.entries[idx].fact = fair_fact.to_string();
                        } else {
                            self.entries.push(CalibrationEntry {
                                round_id: round_id.to_string(),
                                at_ms,
                                rule: rule.to_string(),
                                fact: fair_fact.to_string(),
                                verdict: CalibrationVerdict::Fair,
                            });
                        }
                        Some(CalibrationVerdict::Fair)
                    }
                }
            } else {
                self.entries.push(CalibrationEntry {
                    round_id: round_id.to_string(),
                    at_ms,
                    rule: rule.to_string(),
                    fact: fact.to_string(),
                    verdict,
                });
                Some(verdict)
            }
        } else if let Some(idx) = engine::match_calibration_index(
            &self.entries,
            round_id,
            at_ms,
            rule,
            fact,
            triple_count,
            entry_key,
            |e| e.verdict,
        ) {
            if self.entries[idx].verdict == verdict {
                self.entries.remove(idx);
                None
            } else if self.entries[idx].rule != rule {
                // Matched via legacy split parent fallback: remove parent and store under child.
                self.entries.remove(idx);
                self.entries.push(CalibrationEntry {
                    round_id: round_id.to_string(),
                    at_ms,
                    rule: rule.to_string(),
                    fact: fact.to_string(),
                    verdict,
                });
                Some(verdict)
            } else {
                self.entries[idx].verdict = verdict;
                self.entries[idx].fact = fact.to_string();
                Some(verdict)
            }
        } else {
            self.entries.push(CalibrationEntry {
                round_id: round_id.to_string(),
                at_ms,
                rule: rule.to_string(),
                fact: fact.to_string(),
                verdict,
            });
            Some(verdict)
        };
        if let Err(e) = self.save(dir) {
            self.entries = prev;
            return Err(e);
        }
        Ok(out)
    }

    /// Return `(fair_count, total_count, fair_pct)` for a given rule slug.
    #[allow(dead_code)]
    pub fn rule_stats(&self, rule: &str) -> (usize, usize, Option<f64>) {
        let mut fair = 0usize;
        let mut total = 0usize;
        for e in &self.entries {
            if e.rule == rule {
                total += 1;
                if e.verdict == CalibrationVerdict::Fair {
                    fair += 1;
                }
            }
        }
        let pct = (total > 0).then(|| 100.0 * fair as f64 / total as f64);
        (fair, total, pct)
    }

    /// True when a rule has >= 50 reviewed cases and falls below 90% fair.
    #[allow(dead_code)]
    pub fn needs_tightening(&self, rule: &str) -> bool {
        let (fair, total, _) = self.rule_stats(rule);
        total >= 50 && fair * 10 < total * 9
    }
}

/// Combat log files the engine reads: `WoWCombatLog*.txt` and `Archive-WoWCombatLog*.txt`,
/// delegated to the canonical `engine::list_combat_logs` lister as `(path, size, modified seconds)`.
pub fn list_logs(dir: &Path) -> Vec<(PathBuf, u64, u64)> {
    engine::list_combat_logs(dir)
        .unwrap_or_default()
        .into_iter()
        .map(|f| (f.path, f.size, f.modified_secs))
        .collect()
}

/// Turn a folder the player picked into the Logs folder: accepts the WoW folder,
/// a game flavour folder such as `_retail_`, or the Logs folder itself.
pub fn normalize_choice(p: &Path) -> PathBuf {
    let name = p
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if name == "logs" {
        return p.to_path_buf();
    }
    if p.join("_retail_").is_dir() {
        return p.join("_retail_").join("Logs");
    }
    if name.starts_with('_') && name.ends_with('_') || p.join("Logs").is_dir() {
        return p.join("Logs");
    }
    p.to_path_buf()
}

/// Turn a folder the player picked into the AddOns folder: accepts the WoW root,
/// a game flavour folder such as `_retail_`, `Interface`, `AddOns`, or `AddOns/NemPvPLogger`.
pub fn normalize_addons_choice(p: &Path) -> PathBuf {
    let name = p
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if name == "nempvplogger"
        && let Some(parent) = p.parent()
    {
        return parent.to_path_buf();
    }
    if name == "addons" {
        return p.to_path_buf();
    }
    if name == "interface" {
        return p.join("AddOns");
    }
    if p.join("_retail_").is_dir() {
        return p.join("_retail_").join("Interface").join("AddOns");
    }
    if (name.starts_with('_') && name.ends_with('_')) || p.join("Interface").is_dir() {
        return p.join("Interface").join("AddOns");
    }
    p.to_path_buf()
}

/// Derive `<flavor>/Interface/AddOns` from a detected or chosen `<flavor>/Logs` folder.
pub fn addons_from_logs(logs: &Path) -> Option<PathBuf> {
    let name = logs.file_name()?.to_string_lossy().to_ascii_lowercase();
    if name != "logs" {
        return None;
    }
    let parent = logs.parent()?;
    let parent_name = parent.file_name()?.to_string_lossy().to_ascii_lowercase();
    if (parent_name.starts_with('_') && parent_name.ends_with('_'))
        || parent.join("Interface").is_dir()
    {
        return Some(parent.join("Interface").join("AddOns"));
    }
    None
}

/// Standard macOS World of Warcraft install root candidates, in priority order.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn macos_wow_roots(home: Option<&Path>) -> Vec<PathBuf> {
    let mut roots = vec![PathBuf::from("/Applications/World of Warcraft")];
    if let Some(h) = home {
        roots.push(h.join("Applications").join("World of Warcraft"));
    }
    roots.push(PathBuf::from("/Users/Shared/World of Warcraft"));
    roots.push(PathBuf::from("/Users/Shared/Blizzard/World of Warcraft"));
    roots.push(PathBuf::from("/Users/Shared/Battle.net/World of Warcraft"));
    if let Some(h) = home {
        roots.push(h.join("Games").join("World of Warcraft"));
    }
    roots
}

#[cfg(windows)]
fn platform_wow_roots() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = registry_roots();
    for letter in b'C'..=b'Z' {
        let drive = PathBuf::from(format!("{}:\\", letter as char));
        if !drive.exists() {
            continue;
        }
        for sub in [
            "World of Warcraft",
            "Program Files (x86)\\World of Warcraft",
            "Program Files\\World of Warcraft",
            "Games\\World of Warcraft",
            "Blizzard\\World of Warcraft",
            "Battle.net\\World of Warcraft",
            "Program Files (x86)\\Battle.net\\World of Warcraft",
        ] {
            roots.push(drive.join(sub));
        }
    }
    roots
}

#[cfg(target_os = "macos")]
fn platform_wow_roots() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    macos_wow_roots(home.as_deref())
}

#[cfg(not(any(windows, target_os = "macos")))]
fn platform_wow_roots() -> Vec<PathBuf> {
    vec![]
}

fn detect_logs_in(roots: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    roots
        .into_iter()
        .filter(|r| r.join("_retail_").is_dir())
        .map(|r| r.join("_retail_").join("Logs"))
        .next()
}

fn detect_addons_in(roots: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    roots
        .into_iter()
        .filter(|r| r.join("_retail_").is_dir())
        .map(|r| r.join("_retail_").join("Interface").join("AddOns"))
        .next()
}

/// Find the retail Logs folder using platform-appropriate install locations.
/// Returns `None` when no World of Warcraft folder exists.
pub fn detect_logs() -> Option<PathBuf> {
    detect_logs_in(platform_wow_roots())
}

/// Find the retail AddOns folder using platform-appropriate install locations.
/// Returns `None` when no World of Warcraft folder exists.
pub fn detect_addons() -> Option<PathBuf> {
    detect_addons_in(platform_wow_roots())
}

const MAX_WR_CONFIG_BYTES: u64 = 2 * 1024 * 1024;

/// Strictly read-only discovery of WarcraftRecorder's local Replay Folder inside `user_data_dir`.
/// Probes `config-v3.json`, `config-v2.json`, and `config.json` extracting ONLY the string key
/// `storagePath` (ignoring all `cloud*` keys), then falls back to `Warcraft Recorder Videos`.
pub fn detect_replays_in(user_data_dir: &Path) -> Option<PathBuf> {
    for cfg_name in ["config-v3.json", "config-v2.json", "config.json"] {
        let cfg_path = user_data_dir.join(cfg_name);
        let Ok(meta) = fs::metadata(&cfg_path) else {
            continue;
        };
        if !meta.is_file() || meta.len() > MAX_WR_CONFIG_BYTES {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&cfg_path) else {
            continue;
        };
        let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
            continue;
        };
        if let Some(storage_path) = val
            .as_object()
            .and_then(|o| o.get("storagePath"))
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let candidate = PathBuf::from(storage_path);
            if candidate.is_dir() {
                return Some(candidate);
            }
        }
    }

    let fallback = user_data_dir.join("Warcraft Recorder Videos");
    fallback.is_dir().then_some(fallback)
}

fn warcraft_recorder_user_data_dir_for(
    os: &str,
    app_data: Option<&std::ffi::OsStr>,
    home: Option<&std::ffi::OsStr>,
    user_profile: Option<&std::ffi::OsStr>,
) -> Option<PathBuf> {
    match os {
        "windows" => app_data
            .filter(|v| !v.is_empty())
            .map(|p| PathBuf::from(p).join("WarcraftRecorder"))
            .or_else(|| {
                user_profile.filter(|v| !v.is_empty()).map(|h| {
                    PathBuf::from(h)
                        .join("AppData")
                        .join("Roaming")
                        .join("WarcraftRecorder")
                })
            }),
        "macos" => home.filter(|v| !v.is_empty()).map(|h| {
            PathBuf::from(h)
                .join("Library")
                .join("Application Support")
                .join("WarcraftRecorder")
        }),
        _ => None,
    }
}

/// Auto-detect WarcraftRecorder's local Replay Folder read-only from the current OS user data dir.
pub fn detect_warcraft_recorder_replays_dir() -> Option<PathBuf> {
    let dir = warcraft_recorder_user_data_dir_for(
        std::env::consts::OS,
        std::env::var_os("APPDATA").as_deref(),
        std::env::var_os("HOME").as_deref(),
        std::env::var_os("USERPROFILE").as_deref(),
    )?;
    detect_replays_in(&dir)
}

#[cfg(windows)]
fn registry_roots() -> Vec<PathBuf> {
    use winreg::{RegKey, enums::HKEY_LOCAL_MACHINE};
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let mut out = vec![];
    for (key, value) in [
        (
            r"SOFTWARE\WOW6432Node\Blizzard Entertainment\World of Warcraft",
            "InstallPath",
        ),
        (
            r"SOFTWARE\Blizzard Entertainment\World of Warcraft",
            "InstallPath",
        ),
        (
            r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\World of Warcraft",
            "InstallLocation",
        ),
        (
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\World of Warcraft",
            "InstallLocation",
        ),
    ] {
        if let Ok(k) = hklm.open_subkey(key)
            && let Ok(v) = k.get_value::<String, _>(value)
        {
            let p = PathBuf::from(v.trim_end_matches(['\\', '/']));
            // InstallPath usually points at `_retail_`; normalise to the WoW root.
            let root = if p
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with('_'))
            {
                p.parent().map(Path::to_path_buf).unwrap_or(p)
            } else {
                p
            };
            out.push(root);
        }
    }
    out
}
#[cfg(not(windows))]
#[allow(dead_code)]
fn registry_roots() -> Vec<PathBuf> {
    vec![]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_and_choices() {
        assert!(engine::is_combat_log_name("WoWCombatLog-sample-01.txt"));
        assert!(engine::is_combat_log_name(
            "Archive-WoWCombatLog-sample-01.txt"
        ));
        assert!(!engine::is_combat_log_name("Client.log"));
        let t = std::env::temp_dir().join(format!("mc-paths-{}", std::process::id()));
        let wow = t.join("World of Warcraft");
        fs::create_dir_all(wow.join("_retail_").join("Logs")).unwrap();
        let logs = wow.join("_retail_").join("Logs");
        assert_eq!(normalize_choice(&wow), logs);
        assert_eq!(normalize_choice(&wow.join("_retail_")), logs);
        assert_eq!(normalize_choice(&logs), logs);
        fs::remove_dir_all(t).unwrap();
    }

    #[test]
    fn data_dir_resolution_per_platform() {
        use std::ffi::OsStr;

        let mac_base = app_data_base_for("macos", None, Some(OsStr::new("/Users/player")), None)
            .expect("macos base should resolve when HOME is set");
        assert_eq!(
            mac_base,
            PathBuf::from("/Users/player")
                .join("Library")
                .join("Application Support")
        );
        assert_eq!(
            resolve_data_dir(Some(&mac_base), None).unwrap(),
            PathBuf::from("/Users/player")
                .join("Library")
                .join("Application Support")
                .join("NemPvPCoach")
        );

        let win_base = app_data_base_for(
            "windows",
            Some(OsStr::new(r"C:\Users\player\AppData\Local")),
            None,
            None,
        )
        .expect("windows base should resolve when LOCALAPPDATA is set");
        assert_eq!(
            resolve_data_dir(Some(&win_base), None).unwrap(),
            PathBuf::from(r"C:\Users\player\AppData\Local").join("NemPvPCoach")
        );

        let custom = PathBuf::from("/custom/data");
        assert_eq!(
            resolve_data_dir(Some(&mac_base), Some(custom.clone())).unwrap(),
            custom
        );
    }

    #[test]
    fn macos_missing_or_empty_home_never_falls_back_to_temp_dir() {
        use std::ffi::OsStr;

        let tmp = std::env::temp_dir();

        let missing = app_data_base_for("macos", None, None, None);
        assert_eq!(missing, None);
        assert_ne!(missing.as_deref(), Some(tmp.as_path()));

        let empty = app_data_base_for("macos", None, Some(OsStr::new("")), None);
        assert_eq!(empty, None);
        assert_ne!(empty.as_deref(), Some(tmp.as_path()));

        let ignored_other_env = app_data_base_for(
            "macos",
            Some(OsStr::new(r"C:\Users\player\AppData\Local")),
            Some(OsStr::new("")),
            Some(OsStr::new("/var/data")),
        );
        assert_eq!(ignored_other_env, None);

        let err = resolve_data_dir(missing.as_deref(), None);
        assert!(err.is_err());

        let custom = PathBuf::from("/custom/data");
        assert_eq!(
            resolve_data_dir(None, Some(custom.clone())).unwrap(),
            custom
        );
    }

    #[test]
    fn macos_wow_candidates_and_detection() {
        let home = Path::new("/Users/player");
        let roots = macos_wow_roots(Some(home));
        assert_eq!(roots[0], PathBuf::from("/Applications/World of Warcraft"));
        assert_eq!(
            roots[1],
            home.join("Applications").join("World of Warcraft")
        );
        assert!(roots.contains(&PathBuf::from("/Users/Shared/World of Warcraft")));
        assert!(roots.contains(&PathBuf::from("/Users/Shared/Blizzard/World of Warcraft")));
        assert!(roots.contains(&PathBuf::from("/Users/Shared/Battle.net/World of Warcraft")));

        // Verify detection picks the first existing `_retail_` root and appends `Logs`.
        let t = std::env::temp_dir().join(format!("mc-mac-wow-{}", std::process::id()));
        let _ = fs::remove_dir_all(&t);
        let missing = t.join("Applications").join("World of Warcraft");
        let present = t
            .join("Users")
            .join("player")
            .join("Applications")
            .join("World of Warcraft");
        fs::create_dir_all(present.join("_retail_")).unwrap();
        let found = detect_logs_in([missing, present.clone()]);
        assert_eq!(found, Some(present.join("_retail_").join("Logs")));
        let found_addons = detect_addons_in([t.join("Missing"), present.clone()]);
        assert_eq!(
            found_addons,
            Some(present.join("_retail_").join("Interface").join("AddOns"))
        );
        fs::remove_dir_all(&t).unwrap();
    }

    #[test]
    fn addons_path_normalization_handles_all_levels() {
        let t = std::env::temp_dir().join(format!("mc-addons-norm-{}", std::process::id()));
        let _ = fs::remove_dir_all(&t);
        let wow = t.join("World of Warcraft");
        let retail = wow.join("_retail_");
        let interface = retail.join("Interface");
        let addons = interface.join("AddOns");
        let logger = addons.join("NemPvPLogger");
        fs::create_dir_all(&logger).unwrap();

        assert_eq!(normalize_addons_choice(&wow), addons);
        assert_eq!(normalize_addons_choice(&retail), addons);
        assert_eq!(normalize_addons_choice(&interface), addons);
        assert_eq!(normalize_addons_choice(&addons), addons);
        assert_eq!(normalize_addons_choice(&logger), addons);

        // Also supports another flavor folder directly (e.g. _ptr_)
        let ptr = wow.join("_ptr_");
        let ptr_addons = ptr.join("Interface").join("AddOns");
        fs::create_dir_all(&ptr_addons).unwrap();
        assert_eq!(normalize_addons_choice(&ptr), ptr_addons);
        assert_eq!(addons_from_logs(&retail.join("Logs")), Some(addons.clone()));

        let _ = fs::remove_dir_all(&t);
    }

    #[test]
    fn settings_json_backward_compat_and_log_modes_defaults() {
        let t = std::env::temp_dir().join(format!("mc-settings-compat-{}", std::process::id()));
        let _ = fs::remove_dir_all(&t);
        fs::create_dir_all(&t).unwrap();
        fs::write(
            t.join("settings.json"),
            r#"{"logs_dir": "C:/WoW/_retail_/Logs", "starred": ["m1"]}"#,
        )
        .unwrap();
        let s = Settings::load(&t).unwrap();
        assert_eq!(s.starred, vec!["m1"]);
        assert_eq!(s.addons_dir, None);
        assert!(!s.logger_skipped);
        assert_eq!(s.log_modes, LogModes::default());
        assert!(s.log_modes.arena_2v2);
        assert!(s.log_modes.arena_3v3);
        assert!(s.log_modes.solo_shuffle);
        assert!(s.log_modes.rated_bg);
        assert!(s.log_modes.bg_blitz);
        assert!(!s.log_modes.unrated_bg);
        let _ = fs::remove_dir_all(&t);
    }

    #[test]
    fn log_modes_allows_bracket_is_strict_for_all_modes_skirmish_and_unknown() {
        let none = LogModes {
            arena_2v2: false,
            arena_3v3: false,
            solo_shuffle: false,
            rated_bg: false,
            bg_blitz: false,
            unrated_bg: false,
        };
        for b in [
            "2v2",
            "3v3",
            "Shuffle",
            "RBG",
            "Blitz",
            "Unrated BG",
            "Skirmish",
            "Arena Skirmish",
            "UnknownBracket",
            "",
        ] {
            assert!(!none.allows_bracket(b), "all-false must reject {b:?}");
        }

        let mut only_2v2 = none;
        only_2v2.arena_2v2 = true;
        assert!(only_2v2.allows_bracket("2v2"));
        assert!(only_2v2.allows_bracket("Skirmish"));
        assert!(!only_2v2.allows_bracket("3v3"));
        assert!(!only_2v2.allows_bracket("RBG"));
        assert!(!only_2v2.allows_bracket("UnknownBracket"));

        let mut only_rbg = none;
        only_rbg.rated_bg = true;
        assert!(only_rbg.allows_bracket("RBG"));
        assert!(only_rbg.allows_bracket("Rated Battleground"));
        assert!(!only_rbg.allows_bracket("Unrated BG"));
        assert!(!only_rbg.allows_bracket("Skirmish"));

        let mut only_unrated = none;
        only_unrated.unrated_bg = true;
        assert!(only_unrated.allows_bracket("Unrated BG"));
        assert!(only_unrated.allows_bracket("Battleground"));
        assert!(!only_unrated.allows_bracket("RBG"));
        assert!(!only_unrated.allows_bracket("Blitz"));
    }

    #[test]
    fn p6_corrupt_settings_backed_up_to_dot_bad_and_atomic_save_leaves_no_tmp() {
        let t = std::env::temp_dir().join(format!("mc-settings-p6-{}", std::process::id()));
        let _ = fs::remove_dir_all(&t);
        fs::create_dir_all(&t).unwrap();

        let corrupt = b"{ \"logs_dir\": \"C:/WoW\", \"starred\": [\"m1\", corrupt";
        fs::write(t.join("settings.json"), corrupt).unwrap();

        let (mut loaded, notice) = Settings::load_with_notice(&t).unwrap();
        assert!(
            notice
                .as_deref()
                .is_some_and(|n| n.contains("settings.json.bad")),
            "expected user-visible notice mentioning settings.json.bad, got {notice:?}"
        );
        assert_eq!(loaded.starred, Vec::<String>::new());
        assert_eq!(
            fs::read(t.join("settings.json.bad")).unwrap(),
            corrupt,
            "original corrupt bytes must be preserved in settings.json.bad"
        );

        // Saving defaults afterwards atomically replaces settings.json without touching .bad.
        loaded.logs_dir = Some(PathBuf::from("C:/Detected/Logs"));
        loaded.save(&t).unwrap();
        assert_eq!(
            fs::read(t.join("settings.json.bad")).unwrap(),
            corrupt,
            "settings.json.bad must remain untouched after saving defaults"
        );
        let (reloaded, notice2) = Settings::load_with_notice(&t).unwrap();
        assert!(notice2.is_none());
        assert_eq!(reloaded.logs_dir, Some(PathBuf::from("C:/Detected/Logs")));

        // No stray .tmp files left behind.
        let names: Vec<String> = fs::read_dir(&t)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(!names.iter().any(|n| n.contains(".tmp.")), "{names:?}");

        let _ = fs::remove_dir_all(&t);
    }

    #[test]
    fn r27_calibration_store_persists_toggles_and_evaluates_90pct_threshold() {
        let t = std::env::temp_dir().join(format!("mc-cal-r27-{}", std::process::id()));
        let _ = fs::remove_dir_all(&t);
        fs::create_dir_all(&t).unwrap();

        let mut store = CalibrationStore::load(&t).unwrap();
        assert!(store.entries.is_empty());

        let v1 = store
            .toggle(
                &t,
                "r1",
                10_000,
                "ctl.walled",
                "Fact A",
                CalibrationVerdict::Fair,
            )
            .unwrap();
        assert_eq!(v1, Some(CalibrationVerdict::Fair));
        assert_eq!(
            store.verdict_for("r1", 10_000, "ctl.walled", "Fact A"),
            Some(CalibrationVerdict::Fair)
        );

        // Reload from disk verifies atomic persistence.
        let reloaded = CalibrationStore::load(&t).unwrap();
        assert_eq!(
            reloaded.verdict_for("r1", 10_000, "ctl.walled", "Fact A"),
            Some(CalibrationVerdict::Fair)
        );

        // Switching to NotFair updates in place; clicking NotFair again clears it.
        let v2 = store
            .toggle(
                &t,
                "r1",
                10_000,
                "ctl.walled",
                "Fact A",
                CalibrationVerdict::NotFair,
            )
            .unwrap();
        assert_eq!(v2, Some(CalibrationVerdict::NotFair));
        let v3 = store
            .toggle(
                &t,
                "r1",
                10_000,
                "ctl.walled",
                "Fact A",
                CalibrationVerdict::NotFair,
            )
            .unwrap();
        assert_eq!(v3, None);
        assert!(store.entries.is_empty());

        // R27 threshold: < 90% fair over >= 50 reviewed cases triggers needs_tightening.
        for i in 0..50u32 {
            let verdict = if i < 44 {
                CalibrationVerdict::Fair
            } else {
                CalibrationVerdict::NotFair
            };
            store.entries.push(CalibrationEntry {
                round_id: format!("r-{i}"),
                at_ms: i * 1000,
                rule: "ctl.empty".into(),
                fact: format!("F{i}"),
                verdict,
            });
        }
        assert_eq!(store.rule_stats("ctl.empty").0, 44);
        assert_eq!(store.rule_stats("ctl.empty").1, 50);
        assert!(
            store.needs_tightening("ctl.empty"),
            "44/50 = 88% < 90% needs tightening"
        );

        store.entries[49].verdict = CalibrationVerdict::Fair;
        assert!(!store.needs_tightening("ctl.empty"), "45/50 = 90% passes");

        let _ = fs::remove_dir_all(&t);
    }

    #[test]
    fn n1_corrupt_calibration_backed_up_to_dot_bad_and_returns_notice() {
        let t = std::env::temp_dir().join(format!("mc-cal-n1-{}", std::process::id()));
        let _ = fs::remove_dir_all(&t);
        fs::create_dir_all(&t).unwrap();

        let corrupt = b"{ \"entries\": [{\"round_id\": \"r1\", broken";
        fs::write(t.join("calibration.json"), corrupt).unwrap();

        let (mut loaded, notice) = CalibrationStore::load_with_notice(&t).unwrap();
        assert!(
            notice
                .as_deref()
                .is_some_and(|n| n.contains("calibration.json.bad")),
            "expected user-visible notice mentioning calibration.json.bad, got {notice:?}"
        );
        assert!(loaded.entries.is_empty());
        assert_eq!(
            fs::read(t.join("calibration.json.bad")).unwrap(),
            corrupt,
            "original corrupt bytes must be preserved in calibration.json.bad"
        );

        // Saving a fresh verdict afterwards atomically replaces calibration.json without touching .bad.
        loaded
            .toggle(
                &t,
                "r2",
                5_000,
                "ctl.walled",
                "Fact B",
                CalibrationVerdict::Fair,
            )
            .unwrap();
        assert_eq!(
            fs::read(t.join("calibration.json.bad")).unwrap(),
            corrupt,
            "calibration.json.bad must remain untouched after saving new verdicts"
        );
        let (reloaded, notice2) = CalibrationStore::load_with_notice(&t).unwrap();
        assert!(notice2.is_none());
        assert_eq!(
            reloaded.verdict_for("r2", 5_000, "ctl.walled", "Fact B"),
            Some(CalibrationVerdict::Fair)
        );

        let names: Vec<String> = fs::read_dir(&t)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(!names.iter().any(|n| n.contains(".tmp.")), "{names:?}");

        let _ = fs::remove_dir_all(&t);
    }

    #[test]
    fn breakit_cat2_settings_and_calibration_empty_unknown_wrong_types_and_extreme_values() {
        let t = std::env::temp_dir().join(format!("mc-breakit-cat2-{}", std::process::id()));
        let _ = fs::remove_dir_all(&t);
        fs::create_dir_all(&t).unwrap();

        // 1) 0-byte empty settings.json -> backs up to .bad and returns defaults + notice
        fs::write(t.join("settings.json"), b"").unwrap();
        let (s, notice) = Settings::load_with_notice(&t).unwrap();
        assert!(notice.is_some());
        assert!(s.starred.is_empty());
        assert_eq!(fs::read(t.join("settings.json.bad")).unwrap(), b"");

        // 2) Unknown future schema fields -> gracefully ignored
        fs::write(
            t.join("settings.json"),
            r#"{"schema_version": 999, "future_flag": true, "starred": ["m9"], "log_modes": {"arena_2v2": false, "extra_mode": true}}"#,
        )
        .unwrap();
        let (s2, notice2) = Settings::load_with_notice(&t).unwrap();
        assert!(notice2.is_none());
        assert_eq!(s2.starred, vec!["m9"]);
        assert!(!s2.log_modes.arena_2v2);

        // 3) Wrong types (starred as number, JSON null) -> backs up to .bad and resets
        for bad in [
            r#"{"starred": 12345}"#,
            r#"{"log_modes": {"arena_2v2": "yes"}}"#,
            "null",
            "[]",
        ] {
            fs::write(t.join("settings.json"), bad).unwrap();
            let (sb, nb) = Settings::load_with_notice(&t).unwrap();
            assert!(nb.is_some(), "expected notice for {bad}");
            assert!(sb.starred.is_empty());
        }

        // 4) Calibration: negative at_ms -> rejected & backed up; extreme u32::MAX -> accepted
        fs::write(
            t.join("calibration.json"),
            r#"{"entries":[{"round_id":"r1","at_ms":-5,"rule":"x","fact":"y","verdict":"fair"}]}"#,
        )
        .unwrap();
        let (c_neg, n_neg) = CalibrationStore::load_with_notice(&t).unwrap();
        assert!(n_neg.is_some());
        assert!(c_neg.entries.is_empty());

        fs::write(
            t.join("calibration.json"),
            format!(
                r#"{{"entries":[{{"round_id":"r1","at_ms":{},"rule":"x","fact":"y","verdict":"fair","extra":123}}]}}"#,
                u32::MAX
            ),
        )
        .unwrap();
        let (c_max, n_max) = CalibrationStore::load_with_notice(&t).unwrap();
        assert!(n_max.is_none());
        assert_eq!(c_max.entries.len(), 1);
        assert_eq!(c_max.entries[0].at_ms, u32::MAX);

        let _ = fs::remove_dir_all(&t);
    }

    #[test]
    fn breakit_cat3_cat4_paths_readonly_unicode_and_leftover_tmp_files() {
        let base = std::env::temp_dir().join(format!("mc-breakit-cat34-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let unicode_dir = base
            .join("Üñîçødé & Spâces (1)")
            .join("a")
            .join("b")
            .join("c");
        fs::create_dir_all(&unicode_dir).unwrap();

        // Missing directory load returns defaults cleanly with no notice
        let missing = base.join("never-created");
        let (s_missing, n_missing) = Settings::load_with_notice(&missing).unwrap();
        assert!(n_missing.is_none());
        assert!(s_missing.starred.is_empty());

        // Leftover .tmp files do not interfere with loading or saving
        fs::write(
            unicode_dir.join(".settings.json.tmp.99999.0"),
            b"half-written",
        )
        .unwrap();
        let mut s = Settings {
            starred: vec!["ok".into()],
            ..Default::default()
        };
        s.save(&unicode_dir).unwrap();
        let (reloaded, notice) = Settings::load_with_notice(&unicode_dir).unwrap();
        assert!(notice.is_none());
        assert_eq!(reloaded.starred, vec!["ok"]);

        // Read-only target (settings.json on Windows; parent dir on Unix, where rename(2) replaces read-only files):
        // saving must return Err without panicking or destroying the existing file
        #[cfg(windows)]
        {
            let settings_path = unicode_dir.join("settings.json");
            let mut perms = fs::metadata(&settings_path).unwrap().permissions();
            perms.set_readonly(true);
            fs::set_permissions(&settings_path, perms).unwrap();
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&unicode_dir, fs::Permissions::from_mode(0o555)).unwrap();
        }

        s.starred.push("should-not-overwrite".into());
        let save_err = s.save(&unicode_dir);

        // Clear read-only before assertions and cleanup
        #[cfg(windows)]
        #[allow(clippy::permissions_set_readonly_false)]
        {
            let settings_path = unicode_dir.join("settings.json");
            let mut perms = fs::metadata(&settings_path).unwrap().permissions();
            perms.set_readonly(false);
            fs::set_permissions(&settings_path, perms).unwrap();
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&unicode_dir, fs::Permissions::from_mode(0o755)).unwrap();
        }

        assert!(
            save_err.is_err(),
            "P1-11: read-only settings.json save must surface Err"
        );
        let (still_good, _) = Settings::load_with_notice(&unicode_dir).unwrap();
        assert_eq!(still_good.starred, vec!["ok"]);

        // Stale .copying dir from interrupted copy_once is cleaned and replaced cleanly
        let old = base.join("OldData");
        let new = base.join("NewData");
        let stale = new.with_extension("copying");
        fs::create_dir_all(&old).unwrap();
        fs::write(old.join("coach.sqlite"), b"good").unwrap();
        fs::create_dir_all(&stale).unwrap();
        fs::write(stale.join("half.tmp"), b"corrupt").unwrap();
        copy_once(&old, &new);
        assert_eq!(fs::read(new.join("coach.sqlite")).unwrap(), b"good");
        assert!(!new.join("half.tmp").exists());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn p0_1_unreadable_settings_and_calibration_stay_byte_identical_and_recover() {
        let base = std::env::temp_dir().join(format!("mc-p0-1-lock-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();

        let settings_path = base.join("settings.json");
        let cal_path = base.join("calibration.json");
        let original_settings = Settings {
            logs_dir: Some(PathBuf::from("C:/WoW/_retail_/Logs")),
            starred: vec!["star-1".into(), "star-2".into()],
            addons_dir: Some(PathBuf::from("C:/WoW/_retail_/Interface/AddOns")),
            logger_skipped: false,
            log_modes: LogModes::default(),
            muted_rules: Vec::new(),
            review_impact_filter: ImpactFilter::All,
            rule_split_migration: 1,
            ..Settings::default()
        };
        original_settings.save(&base).unwrap();
        let original_settings_bytes = fs::read(&settings_path).unwrap();

        let mut original_cal = CalibrationStore::default();
        original_cal
            .toggle(
                &base,
                "r-keep",
                12_000,
                "ctl.walled",
                "Kept verdict",
                CalibrationVerdict::Fair,
            )
            .unwrap();
        let original_cal_bytes = fs::read(&cal_path).unwrap();

        // Make both files unreadable (exclusive lock on Windows; mode 0o000 + dir 0o555 on Unix).
        #[cfg(windows)]
        let (_lock_s, _lock_c) = {
            use std::os::windows::fs::OpenOptionsExt;
            let ls = fs::OpenOptions::new()
                .read(true)
                .write(true)
                .share_mode(0)
                .open(&settings_path)
                .unwrap();
            let lc = fs::OpenOptions::new()
                .read(true)
                .write(true)
                .share_mode(0)
                .open(&cal_path)
                .unwrap();
            (ls, lc)
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&settings_path, fs::Permissions::from_mode(0o000)).unwrap();
            fs::set_permissions(&cal_path, fs::Permissions::from_mode(0o000)).unwrap();
            fs::set_permissions(&base, fs::Permissions::from_mode(0o555)).unwrap();
        }

        let load_s = Settings::load_with_notice(&base);
        let update_s = Settings::update(&base, |s| s.starred.push("star-3".into()));

        let load_c = CalibrationStore::load_with_notice(&base);
        let mut blocked_cal = CalibrationStore {
            entries: Vec::new(),
            read_failed: true,
        };
        let save_c = blocked_cal.save(&base);
        let toggle_c = blocked_cal.toggle(
            &base,
            "r-new",
            5_000,
            "ctl.empty",
            "New verdict",
            CalibrationVerdict::NotFair,
        );

        // Restore readability before assertions and cleanup.
        #[cfg(windows)]
        drop((_lock_s, _lock_c));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&base, fs::Permissions::from_mode(0o755)).unwrap();
            fs::set_permissions(&settings_path, fs::Permissions::from_mode(0o644)).unwrap();
            fs::set_permissions(&cal_path, fs::Permissions::from_mode(0o644)).unwrap();
        }

        assert!(load_s.is_err(), "unreadable settings.json must return Err");
        assert!(
            update_s.is_err(),
            "Settings::update must abort on read error"
        );
        assert!(
            load_c.is_err(),
            "unreadable calibration.json must return Err"
        );
        assert!(
            save_c.is_err(),
            "blocked CalibrationStore::save must return Err"
        );
        assert!(
            toggle_c.is_err(),
            "blocked CalibrationStore::toggle must return Err"
        );

        // Both files must remain byte-identical on disk (zero wipe/overwrite).
        assert_eq!(fs::read(&settings_path).unwrap(), original_settings_bytes);
        assert_eq!(fs::read(&cal_path).unwrap(), original_cal_bytes);

        // Once readable again, updates merge cleanly on top of preserved data.
        let updated = Settings::update(&base, |s| s.starred.push("star-3".into())).unwrap();
        assert_eq!(updated.starred, vec!["star-1", "star-2", "star-3"]);
        assert_eq!(
            updated.logs_dir,
            Some(PathBuf::from("C:/WoW/_retail_/Logs"))
        );

        let toggled = blocked_cal
            .toggle(
                &base,
                "r-new",
                5_000,
                "ctl.empty",
                "New verdict",
                CalibrationVerdict::NotFair,
            )
            .unwrap();
        assert_eq!(toggled, Some(CalibrationVerdict::NotFair));
        assert!(!blocked_cal.read_failed);
        assert_eq!(
            blocked_cal.verdict_for("r-keep", 12_000, "ctl.walled", "Kept verdict"),
            Some(CalibrationVerdict::Fair),
            "existing calibration verdict must be preserved after recovery"
        );
        assert_eq!(
            blocked_cal.verdict_for("r-new", 5_000, "ctl.empty", "New verdict"),
            Some(CalibrationVerdict::NotFair)
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn p1_11_calibration_save_error_is_surfaced_without_corrupting_file() {
        let base = std::env::temp_dir().join(format!("mc-p1-11-cal-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();

        let cal_path = base.join("calibration.json");
        let mut store = CalibrationStore::default();
        store
            .toggle(
                &base,
                "r1",
                1000,
                "ctl.walled",
                "Fact",
                CalibrationVerdict::Fair,
            )
            .unwrap();
        let before = fs::read(&cal_path).unwrap();

        #[cfg(windows)]
        {
            let mut perms = fs::metadata(&cal_path).unwrap().permissions();
            perms.set_readonly(true);
            fs::set_permissions(&cal_path, perms).unwrap();
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&base, fs::Permissions::from_mode(0o555)).unwrap();
        }

        let err = store.toggle(
            &base,
            "r2",
            2000,
            "ctl.empty",
            "Fact 2",
            CalibrationVerdict::NotFair,
        );

        #[cfg(windows)]
        #[allow(clippy::permissions_set_readonly_false)]
        {
            let mut perms = fs::metadata(&cal_path).unwrap().permissions();
            perms.set_readonly(false);
            fs::set_permissions(&cal_path, perms).unwrap();
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&base, fs::Permissions::from_mode(0o755)).unwrap();
        }

        assert!(
            err.is_err(),
            "read-only calibration.json toggle must surface Err"
        );
        assert_eq!(fs::read(&cal_path).unwrap(), before);
        assert_eq!(
            store.verdict_for("r2", 2000, "ctl.empty", "Fact 2"),
            None,
            "failed save must roll back in-memory entries"
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn p0_1_corrupt_settings_writes_defaults_after_backup_so_update_succeeds() {
        let base = std::env::temp_dir().join(format!("mc-p0-1-corrupt-upd-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();

        let corrupt = b"{ truncated corrupt json [1, 2";
        fs::write(base.join("settings.json"), corrupt).unwrap();

        let (loaded, notice) = Settings::load_with_notice(&base).unwrap();
        assert!(notice.is_some());
        assert!(loaded.starred.is_empty());
        assert_eq!(
            fs::read(base.join("settings.json.bad")).unwrap(),
            corrupt,
            "settings.json.bad must hold exact original corrupt bytes"
        );

        // Default settings.json must already be valid on disk so subsequent Settings::update works.
        let disk_default = Settings::load(&base).expect("default settings.json must parse cleanly");
        assert!(disk_default.starred.is_empty());

        let updated = Settings::update(&base, |s| {
            s.starred.push("m-after-corrupt".into());
            s.logger_skipped = true;
        })
        .expect("Settings::update must succeed after corrupt backup + default write");
        assert_eq!(updated.starred, vec!["m-after-corrupt".to_string()]);
        assert!(updated.logger_skipped);

        let reloaded = Settings::load(&base).unwrap();
        assert_eq!(reloaded.starred, vec!["m-after-corrupt".to_string()]);
        assert!(reloaded.logger_skipped);

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn detect_replays_in_probes_configs_and_ignores_cloud_keys() {
        let dir = std::env::temp_dir().join(format!("mc-wr-detect-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let videos_v3 = dir.join("V3Videos");
        let videos_v2 = dir.join("V2Videos");
        let videos_fallback = dir.join("Warcraft Recorder Videos");
        fs::create_dir_all(&videos_v3).unwrap();
        fs::create_dir_all(&videos_v2).unwrap();
        fs::create_dir_all(&videos_fallback).unwrap();

        // 1. config-v3.json takes precedence and cloud* keys are strictly ignored.
        let cfg_v3 = serde_json::json!({
            "storagePath": videos_v3.to_string_lossy(),
            "cloudStorage": true,
            "cloudUpload": true,
            "cloudAccountName": "secret_user",
            "cloudAccountPassword": "super_secret_password_123",
            "cloudGuildName": "SecretGuild"
        });
        fs::write(dir.join("config-v3.json"), cfg_v3.to_string()).unwrap();
        let cfg_v2 = serde_json::json!({
            "storagePath": videos_v2.to_string_lossy()
        });
        fs::write(dir.join("config-v2.json"), cfg_v2.to_string()).unwrap();
        assert_eq!(detect_replays_in(&dir), Some(videos_v3.clone()));

        // 2. Empty storagePath in config-v3 falls back to config-v2.json.
        fs::write(dir.join("config-v3.json"), r#"{"storagePath":""}"#).unwrap();
        assert_eq!(detect_replays_in(&dir), Some(videos_v2.clone()));

        // 3. Removing config-v2 falls back to Warcraft Recorder Videos default folder.
        fs::remove_file(dir.join("config-v2.json")).unwrap();
        assert_eq!(detect_replays_in(&dir), Some(videos_fallback.clone()));

        // 4. Removing fallback returns None without creating any files.
        fs::remove_dir_all(&videos_fallback).unwrap();
        assert_eq!(detect_replays_in(&dir), None);
        assert!(!videos_fallback.exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn settings_defaults_v110_migration_lenient_player_and_offsets_cap() {
        let dir = std::env::temp_dir().join(format!("mc-wr-settings-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        // Fresh install defaults.
        let fresh = Settings::default();
        assert_eq!(fresh.replays_dir, None);
        assert_eq!(fresh.replay_player, ReplayPlayerKind::Auto);
        assert_eq!(fresh.replay_custom_exe, None);
        assert_eq!(fresh.replay_custom_args, DEFAULT_REPLAY_CUSTOM_ARGS);
        assert_eq!(fresh.replay_lead_in_secs, 3);
        assert_eq!(fresh.replay_default_offset_ms, 0);
        assert!(fresh.replay_follow_video);
        assert!(!fresh.replay_loop_mistake);
        assert_eq!(fresh.replay_speed, ReplaySpeed::Normal);
        assert!(fresh.replay_offsets.is_empty());

        // v1.1.0 settings.json with zero replay_* fields gets exact non-zero defaults & zero .bad backup.
        fs::write(
            dir.join("settings.json"),
            r#"{"logs_dir":null,"starred":["m1"],"logger_skipped":false,"rule_split_migration":1}"#,
        )
        .unwrap();
        let (loaded, notice) = Settings::load_with_notice(&dir).unwrap();
        assert!(notice.is_none());
        assert!(!dir.join("settings.json.bad").exists());
        assert_eq!(loaded.replay_lead_in_secs, 3);
        assert!(loaded.replay_follow_video);
        assert!(!loaded.replay_loop_mistake);
        assert_eq!(loaded.replay_speed, ReplaySpeed::Normal);
        assert_eq!(loaded.replay_custom_args, "--start={seconds} {file}");
        assert_eq!(loaded.replay_player, ReplayPlayerKind::Auto);

        // Unknown replay_player and replay_speed strings fall back leniently without .bad quarantine.
        fs::write(
            dir.join("settings.json"),
            r#"{"logs_dir":null,"replay_player":"future_player_99","replay_speed":"warp_9","replay_loop_mistake":true,"rule_split_migration":1}"#,
        )
        .unwrap();
        let (lenient, notice2) = Settings::load_with_notice(&dir).unwrap();
        assert!(notice2.is_none());
        assert!(!dir.join("settings.json.bad").exists());
        assert_eq!(lenient.replay_player, ReplayPlayerKind::Auto);
        assert_eq!(lenient.replay_speed, ReplaySpeed::Normal);
        assert!(lenient.replay_loop_mistake);

        // Known replay_speed round-trip serialization.
        for sp in [
            ReplaySpeed::Half,
            ReplaySpeed::ThreeQuarter,
            ReplaySpeed::Normal,
        ] {
            let s_sp = Settings {
                replay_speed: sp,
                replay_loop_mistake: true,
                rule_split_migration: 1,
                ..Settings::default()
            };
            s_sp.save(&dir).unwrap();
            let (rt, n) = Settings::load_with_notice(&dir).unwrap();
            assert!(n.is_none());
            assert_eq!(rt.replay_speed, sp);
            assert!(rt.replay_loop_mistake);
        }

        // set_replay_offset: lowercased stem key (both Windows and POSIX paths), ±30 s clamping, 0-removal, and 256-cap pop_first eviction.
        let mut s = Settings::default();
        s.set_replay_offset(r"C:\Videos\2026-12-14_Match_A.MP4", 99_999);
        assert_eq!(s.replay_offsets.get("2026-12-14_match_a"), Some(&30_000));
        s.set_replay_offset("/Users/player/Videos/2026-12-14_Match_A.MP4", 22_345);
        assert_eq!(s.replay_offsets.get("2026-12-14_match_a"), Some(&22_345));
        s.set_replay_offset("2026-12-14_MATCH_A.mp4", -99_999);
        assert_eq!(s.replay_offsets.get("2026-12-14_match_a"), Some(&-30_000));
        s.set_replay_offset("2026-12-14_Match_A", 0);
        assert!(!s.replay_offsets.contains_key("2026-12-14_match_a"));

        for i in 0..256u32 {
            s.set_replay_offset(&format!("2026-12-14_{i:04}.mp4"), 500);
        }
        assert_eq!(s.replay_offsets.len(), 256);
        assert!(s.replay_offsets.contains_key("2026-12-14_0000"));
        s.set_replay_offset("2026-12-14_9999.mp4", 1_000);
        assert_eq!(s.replay_offsets.len(), 256);
        assert!(!s.replay_offsets.contains_key("2026-12-14_0000"));
        assert!(s.replay_offsets.contains_key("2026-12-14_0001"));
        assert_eq!(s.replay_offsets.get("2026-12-14_9999"), Some(&1_000));

        // N1: When default offset is non-zero, explicit per-video 0 stays stored and reachable,
        // and only matching the global default removes the override key.
        let mut s_nonzero = Settings {
            replay_default_offset_ms: 1_500,
            ..Settings::default()
        };
        s_nonzero.set_replay_offset("2026-12-14_match_b.mp4", 0);
        assert_eq!(
            s_nonzero.replay_offsets.get("2026-12-14_match_b"),
            Some(&0),
            "N1: explicit 0 override must persist when replay_default_offset_ms != 0"
        );
        s_nonzero.set_replay_offset("2026-12-14_match_b.mp4", 1_500);
        assert!(
            !s_nonzero.replay_offsets.contains_key("2026-12-14_match_b"),
            "N1: setting back to replay_default_offset_ms removes redundant override key"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn gv18_lenient_recording_settings_and_source_aware_zero_ms_native_offsets() {
        use engine::local_replays::ReplaySource;

        let dir = std::env::temp_dir().join(format!("mc-gv18-settings-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        // 1. Existing v1.3.0 settings.json without any recording_* or pinned_replays fields loads cleanly.
        fs::write(
            dir.join("settings.json"),
            r#"{
                "logs_dir": "C:/WoW/_retail_/Logs",
                "starred": ["m-star"],
                "replay_default_offset_ms": -1500,
                "rule_split_migration": 1
            }"#,
        )
        .unwrap();
        let (loaded, notice) = Settings::load_with_notice(&dir).unwrap();
        assert!(notice.is_none());
        assert!(!dir.join("settings.json.bad").exists());
        assert!(!loaded.recording_enabled);
        assert_eq!(loaded.recording_dir, None);
        assert_eq!(loaded.recording_preset, RecordingPreset::P1080Fps60);
        assert_eq!(loaded.recording_audio_mode, RecordingAudioMode::GameOnly);
        assert_eq!(loaded.recording_max_duration_mins, 30);
        assert_eq!(loaded.recording_storage_cap_gb, 50);
        assert_eq!(loaded.recording_modes, RecordingModeFilter::default());
        assert!(loaded.pinned_replays.is_empty());

        // Battlegrounds are always rejected by RecordingModeFilter (ADR-0002).
        assert!(
            loaded
                .recording_modes
                .allows_bracket(&engine::Bracket::Arena2v2)
        );
        assert!(
            loaded
                .recording_modes
                .allows_bracket(&engine::Bracket::Arena3v3)
        );
        assert!(
            loaded
                .recording_modes
                .allows_bracket(&engine::Bracket::Shuffle)
        );
        assert!(
            loaded
                .recording_modes
                .allows_bracket(&engine::Bracket::Skirmish)
        );
        assert!(
            !loaded
                .recording_modes
                .allows_bracket(&engine::Bracket::Blitz)
        );
        assert!(!loaded.recording_modes.allows_bracket(&engine::Bracket::Rbg));
        assert!(
            !loaded
                .recording_modes
                .allows_bracket(&engine::Bracket::UnratedBg)
        );

        // 2. Unrecognized enum strings and out-of-range caps fall back / clamp leniently without .bad quarantine.
        fs::write(
            dir.join("settings.json"),
            r#"{
                "recording_preset": "8k_240fps",
                "recording_audio_mode": "surround_atmos",
                "recording_max_duration_mins": 9999,
                "recording_storage_cap_gb": 1,
                "rule_split_migration": 1
            }"#,
        )
        .unwrap();
        let (lenient, notice2) = Settings::load_with_notice(&dir).unwrap();
        assert!(notice2.is_none());
        assert!(!dir.join("settings.json.bad").exists());
        assert_eq!(lenient.recording_preset, RecordingPreset::P1080Fps60);
        assert_eq!(lenient.recording_audio_mode, RecordingAudioMode::GameOnly);
        assert_eq!(
            lenient.recording_max_duration_mins,
            MAX_RECORDING_MAX_DURATION_MINS
        );
        assert_eq!(
            lenient.recording_storage_cap_gb,
            MIN_RECORDING_STORAGE_CAP_GB
        );

        // 3. F2: Source-aware offsets with non-zero global WR default (-1_500 ms).
        let mut s = loaded;
        assert_eq!(s.replay_default_offset_ms, -1_500);
        assert_eq!(
            s.effective_replay_offset_ms("native_match.mp4", ReplaySource::NemPvPCoach),
            0,
            "native recordings must strictly default to 0 ms independent of WR global default"
        );
        assert_eq!(
            s.effective_replay_offset_ms("wr_match.mp4", ReplaySource::WarcraftRecorder),
            -1_500
        );

        // Explicit per-stem override wins on native, and setting back to 0 clears the override key.
        s.set_replay_offset_for_source("native_match.mp4", ReplaySource::NemPvPCoach, -500);
        assert_eq!(s.replay_offsets.get("native_match"), Some(&-500));
        assert_eq!(
            s.effective_replay_offset_ms("native_match.mp4", ReplaySource::NemPvPCoach),
            -500
        );
        s.set_replay_offset_for_source("native_match.mp4", ReplaySource::NemPvPCoach, 0);
        assert!(!s.replay_offsets.contains_key("native_match"));
        assert_eq!(
            s.effective_replay_offset_ms("native_match.mp4", ReplaySource::NemPvPCoach),
            0
        );

        // WR override to 0 stays stored while global default is -1_500; resetting to -1_500 removes it.
        s.set_replay_offset_for_source("wr_match.mp4", ReplaySource::WarcraftRecorder, 0);
        assert_eq!(s.replay_offsets.get("wr_match"), Some(&0));
        assert_eq!(
            s.effective_replay_offset_ms("wr_match.mp4", ReplaySource::WarcraftRecorder),
            0
        );
        s.set_replay_offset_for_source("wr_match.mp4", ReplaySource::WarcraftRecorder, -1_500);
        assert!(!s.replay_offsets.contains_key("wr_match"));
        assert_eq!(
            s.effective_replay_offset_ms("wr_match.mp4", ReplaySource::WarcraftRecorder),
            -1_500
        );

        let _ = fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod copy_tests {
    use super::*;
    #[test]
    fn old_data_is_copied_once_and_left_in_place() {
        let base = std::env::temp_dir().join(format!("mc-copy-{}", std::process::id()));
        let (old, new) = (base.join("MatchCoach"), base.join("NemPvPCoach"));
        fs::create_dir_all(old.join("sub")).unwrap();
        fs::write(old.join("coach.sqlite"), "db").unwrap();
        fs::write(old.join("sub").join("a"), "a").unwrap();
        copy_once(&old, &new);
        assert_eq!(fs::read_to_string(new.join("coach.sqlite")).unwrap(), "db");
        assert!(new.join("sub").join("a").is_file() && old.join("coach.sqlite").is_file());
        // A second start must not overwrite what the new program has saved since.
        fs::write(new.join("coach.sqlite"), "newer").unwrap();
        copy_once(&old, &new);
        assert_eq!(
            fs::read_to_string(new.join("coach.sqlite")).unwrap(),
            "newer"
        );
        fs::remove_dir_all(&base).unwrap();
    }
}

#[cfg(test)]
mod t03_tests {
    use super::*;
    use engine::{DeathFinding, DeathRule, Finding, Participant, Round, Side, Spec};

    #[test]
    fn t03_settings_lenient_impact_filter_unknown_slugs_and_defaults() {
        let dir = std::env::temp_dir().join(format!("mc-t03-settings-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        // 1. Unknown string for `review_impact_filter` defaults cleanly to `All` with NO `.bad` backup (MN-N6).
        fs::write(
            dir.join("settings.json"),
            r#"{"review_impact_filter": "future_severity_tier", "muted_rules": ["ctl.empty", "future.unknown.slug"]}"#,
        )
        .unwrap();
        let (loaded, notice) = Settings::load_with_notice(&dir).unwrap();
        assert!(
            notice.is_none(),
            "unknown review_impact_filter must not quarantine settings.json: {notice:?}"
        );
        assert!(!dir.join("settings.json.bad").exists());
        assert_eq!(loaded.review_impact_filter, ImpactFilter::All);
        assert_eq!(
            loaded.muted_rules,
            vec!["ctl.empty".to_string(), "future.unknown.slug".to_string()]
        );

        // 2. Round-trip `critical_high` and `muted_rules`.
        let mut s = loaded;
        s.review_impact_filter = ImpactFilter::CriticalHigh;
        s.save(&dir).unwrap();
        let (reloaded, notice2) = Settings::load_with_notice(&dir).unwrap();
        assert!(notice2.is_none());
        assert_eq!(reloaded.review_impact_filter, ImpactFilter::CriticalHigh);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn t03_g1_d1_calibration_toggle_restores_all_individually_dismissed_legacy_death_group() {
        let dir = std::env::temp_dir().join(format!("mc-t03-g1d1-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let owner = Participant {
            side: Side::Owner,
            slot: 1,
            spec: Spec {
                id: 70,
                class: "Paladin".into(),
                name: "Retribution".into(),
            },
        };
        let fact_a =
            "Divine Protection was estimated ready for you when you died after Chaos Bolt.";
        let fact_b =
            "Shield of Vengeance was estimated ready for you when you died after Chaos Bolt.";
        let r = Round {
            id: "r-g1d1".into(),
            complete: true,
            death_findings: vec![
                DeathFinding {
                    rule: DeathRule::D2,
                    actor: owner.clone(),
                    victim: owner.clone(),
                    spell_id: 403876,
                    spell: "Divine Protection".into(),
                    lethal_source: "Chaos Bolt".into(),
                    distance_yd: None,
                    finding: Finding {
                        round: 1,
                        at_ms: 50_000,
                        fact: fact_a.into(),
                        confidence: "Medium".into(),
                        tip: "Use Divine Protection.".into(),
                        ..Default::default()
                    },
                },
                DeathFinding {
                    rule: DeathRule::D2,
                    actor: owner.clone(),
                    victim: owner,
                    spell_id: 184662,
                    spell: "Shield of Vengeance".into(),
                    lethal_source: "Chaos Bolt".into(),
                    distance_yd: None,
                    finding: Finding {
                        round: 1,
                        at_ms: 50_000,
                        fact: fact_b.into(),
                        confidence: "Low".into(),
                        tip: "Use Shield of Vengeance.".into(),
                        ..Default::default()
                    },
                },
            ],
            ..Default::default()
        };

        // Legacy v6 state: BOTH saves individually dismissed as NotFair.
        let mut store = CalibrationStore {
            entries: vec![
                CalibrationEntry {
                    round_id: r.id.clone(),
                    at_ms: 50_000,
                    rule: "death.d2".into(),
                    fact: fact_a.into(),
                    verdict: CalibrationVerdict::NotFair,
                },
                CalibrationEntry {
                    round_id: r.id.clone(),
                    at_ms: 50_000,
                    rule: "death.d2".into(),
                    fact: fact_b.into(),
                    verdict: CalibrationVerdict::NotFair,
                },
            ],
            read_failed: false,
        };
        store.save(&dir).unwrap();

        let projected =
            crate::model::mistakes_with_dismissed(&r, false, &store.to_mistake_filter(&[]));
        assert_eq!(projected.len(), 1);
        let m = &projected[0];
        assert!(m.dismissed);
        assert_eq!(m.text, fact_a);
        assert_eq!(m.triple_count, 2);
        assert_eq!(m.member_keys.len(), 2);
        assert_eq!(
            store.verdict_for_mistake(&r.id, m),
            Some(CalibrationVerdict::NotFair)
        );

        // G1-D1: single click on NotFair must clear BOTH sibling member_keys entries BEFORE
        // the ordinary single-entry exact-match branch!
        let res = store
            .toggle_mistake(&dir, &r.id, m, CalibrationVerdict::NotFair)
            .unwrap();
        assert_eq!(res, None);
        assert!(
            store.entries.is_empty(),
            "G1-D1: ALL sibling member_keys NotFair entries must be cleared, remaining: {:?}",
            store.entries
        );
        let reloaded = CalibrationStore::load(&dir).unwrap();
        assert!(reloaded.entries.is_empty());

        // Re-projecting now restores the active grouped card with both saves.
        let restored =
            crate::model::mistakes_with_dismissed(&r, false, &store.to_mistake_filter(&[]));
        assert_eq!(restored.len(), 1);
        assert!(!restored[0].dismissed);
        assert!(
            restored[0]
                .text
                .contains("also estimated ready: Shield of Vengeance")
        );

        // Also verify F1: flipping from all-individually-dismissed directly to Fair clears both
        // NotFair entries, stores the regrouped card's text, and matches `Some(Fair)` on re-projection!
        store.entries = vec![
            CalibrationEntry {
                round_id: r.id.clone(),
                at_ms: 50_000,
                rule: "death.d2".into(),
                fact: fact_a.into(),
                verdict: CalibrationVerdict::NotFair,
            },
            CalibrationEntry {
                round_id: r.id.clone(),
                at_ms: 50_000,
                rule: "death.d2".into(),
                fact: fact_b.into(),
                verdict: CalibrationVerdict::NotFair,
            },
        ];
        let flip = store
            .toggle_mistake(&dir, &r.id, m, CalibrationVerdict::Fair)
            .unwrap();
        assert_eq!(flip, Some(CalibrationVerdict::Fair));
        assert_eq!(store.entries.len(), 1);
        assert_eq!(store.entries[0].verdict, CalibrationVerdict::Fair);
        assert!(
            store.entries[0]
                .fact
                .contains("also estimated ready: Shield of Vengeance"),
            "F1: Fair flip must persist the regrouped card text, got: {}",
            store.entries[0].fact
        );
        let reprojected_fair =
            crate::model::mistakes_with_dismissed(&r, false, &store.to_mistake_filter(&[]));
        assert_eq!(reprojected_fair.len(), 1);
        assert!(!reprojected_fair[0].dismissed);
        assert_eq!(
            store.verdict_for_mistake(&r.id, &reprojected_fair[0]),
            Some(CalibrationVerdict::Fair),
            "F1: re-projected regrouped card must preserve Fair verdict"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn t01_rule_split_mute_migration_runs_once_and_legacy_calibration_c8_counts_all_parents() {
        let dir = std::env::temp_dir().join(format!("mc-t01-split-mig-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        // 1. Legacy settings.json (no `rule_split_migration` field) with all 4 muted parents.
        let legacy_json = r#"{
            "logs_dir": null,
            "muted_rules": ["brst.evade", "clr.haven", "clr.linger", "clr.slow"]
        }"#;
        fs::write(dir.join("settings.json"), legacy_json).unwrap();
        let loaded = Settings::load(&dir).unwrap();
        assert_eq!(loaded.rule_split_migration, 1);
        for expected in [
            "brst.evade",
            "brst.parry",
            "clr.haven",
            "clr.haven_slow",
            "clr.linger",
            "clr.curse",
            "clr.slow",
            "clr.curse_slow",
        ] {
            assert!(
                loaded.muted_rules.iter().any(|s| s == expected),
                "expected inherited rule {expected} in {:?}",
                loaded.muted_rules
            );
        }

        // User manually unmutes `brst.parry`; reload must NOT re-mute it.
        Settings::update(&dir, |s| {
            s.muted_rules.retain(|r| r != "brst.parry");
        })
        .unwrap();
        let reloaded = Settings::load(&dir).unwrap();
        assert_eq!(reloaded.rule_split_migration, 1);
        assert!(
            !reloaded.muted_rules.iter().any(|s| s == "brst.parry"),
            "manual child unmute must persist across restarts without re-migration"
        );
        assert!(reloaded.muted_rules.iter().any(|s| s == "brst.evade"));

        // 2. C8 legacy Calibration parent->child fallback:
        //    - Single parent NotFair matches child when triple_count == 1.
        //    - Toggling child removes legacy parent entry and stores under child.
        //    - >1 parent entries (e.g. one Fair + one NotFair) must NOT match child!
        let child_m = crate::model::Mistake {
            at_ms: 25_000,
            cat: crate::model::Cat::Pressure,
            impact: crate::model::Impact::High,
            text: "2 melee hits parried into Die by the Sword.".into(),
            tip: "Swap targets.".into(),
            tag: "PARRIED".into(),
            spell: Some("Mortal Strike".into()),
            who: None,
            target: Some("Enemy Arms Warrior".into()),
            rule: Some("brst.parry".into()),
            confidence: "Medium".into(),
            dismissed: false,
            triple_count: 1,
            member_keys: vec![],
            grouped_text: None,
        };
        let mut store = CalibrationStore {
            entries: vec![CalibrationEntry {
                round_id: "r1".into(),
                at_ms: 25_000,
                rule: "brst.evade".into(),
                fact: "Old merged parry fact.".into(),
                verdict: CalibrationVerdict::NotFair,
            }],
            read_failed: false,
        };
        assert_eq!(
            store.verdict_for_mistake("r1", &child_m),
            Some(CalibrationVerdict::NotFair)
        );
        // Flipping verdict on child replaces legacy parent entry with child slug.
        let flipped = store
            .toggle_mistake(&dir, "r1", &child_m, CalibrationVerdict::Fair)
            .unwrap();
        assert_eq!(flipped, Some(CalibrationVerdict::Fair));
        assert_eq!(store.entries.len(), 1);
        assert_eq!(store.entries[0].rule, "brst.parry");
        assert_eq!(store.entries[0].verdict, CalibrationVerdict::Fair);

        // Single parent Fair must NOT match child.
        store.entries = vec![CalibrationEntry {
            round_id: "r1".into(),
            at_ms: 25_000,
            rule: "brst.evade".into(),
            fact: "Old merged parry fact.".into(),
            verdict: CalibrationVerdict::Fair,
        }];
        assert_eq!(store.verdict_for_mistake("r1", &child_m), None);

        // C8: Two parent entries (one Fair + one NotFair) -> count ALL matching parent entries
        // BEFORE checking verdict -> parent_count == 2 -> MUST return None!
        store.entries = vec![
            CalibrationEntry {
                round_id: "r1".into(),
                at_ms: 25_000,
                rule: "brst.evade".into(),
                fact: "Old fact 1.".into(),
                verdict: CalibrationVerdict::Fair,
            },
            CalibrationEntry {
                round_id: "r1".into(),
                at_ms: 25_000,
                rule: "brst.evade".into(),
                fact: "Old fact 2.".into(),
                verdict: CalibrationVerdict::NotFair,
            },
        ];
        assert_eq!(
            store.verdict_for_mistake("r1", &child_m),
            None,
            "C8: multiple parent entries (even mixed Fair/NotFair) must NOT inherit to child"
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
