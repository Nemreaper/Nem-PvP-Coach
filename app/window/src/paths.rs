//! Data folder, settings and World of Warcraft folder discovery. No personal paths.
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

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
    /// Whether matches from the given engine bracket label are currently enabled.
    pub fn allows_bracket(&self, bracket: &str) -> bool {
        match bracket {
            "2v2" | "2v2 Arena" => self.arena_2v2,
            "3v3" | "3v3 Arena" => self.arena_3v3,
            "Shuffle" | "Solo Shuffle" | "Rated Solo Shuffle" => self.solo_shuffle,
            "Skirmish" | "Arena Skirmish" => self.arena_2v2 || self.arena_3v3,
            "RBG" | "Rated BG" | "Rated Battleground" | "Rated Battlegrounds" => self.rated_bg,
            "Blitz" | "Battleground Blitz" | "Rated Battleground Blitz" => self.bg_blitz,
            "Unrated BG" | "Unrated Battleground" | "Unrated Battlegrounds" | "Battleground"
            | "Random Battleground" | "Epic Battleground" | "BG" => self.unrated_bg,
            _ => false,
        }
    }
}

#[derive(Default, Serialize, Deserialize, Clone)]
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
}
impl Settings {
    pub fn load(dir: &Path) -> Self {
        Self::load_with_notice(dir).0
    }

    /// Load `settings.json`. If the file exists but cannot be parsed, preserve the original
    /// corrupt bytes in `settings.json.bad` before returning defaults and a user-visible notice.
    pub fn load_with_notice(dir: &Path) -> (Self, Option<String>) {
        let path = dir.join("settings.json");
        let bytes = match fs::read(&path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (Self::default(), None),
            Err(e) => {
                return (
                    Self::default(),
                    Some(format!(
                        "Could not read settings.json ({e}). Default settings were loaded."
                    )),
                );
            }
        };
        match serde_json::from_slice::<Self>(&bytes) {
            Ok(settings) => (settings, None),
            Err(_) => {
                let bad_path = dir.join("settings.json.bad");
                if crate::logger_addon::write_atomic_bytes(&bad_path, &bytes).is_err() {
                    let _ = fs::write(&bad_path, &bytes);
                }
                (
                    Self::default(),
                    Some(
                        "Saved settings could not be read and were reset to defaults. The original file was backed up to settings.json.bad."
                            .into(),
                    ),
                )
            }
        }
    }

    pub fn save(&self, dir: &Path) {
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let _ = crate::logger_addon::write_atomic(&dir.join("settings.json"), &s);
        }
    }
}

/// R27 user calibration verdict for a flagged mistake in Review.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CalibrationVerdict {
    Fair,
    NotFair,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalibrationEntry {
    pub round_id: String,
    pub at_ms: u32,
    pub rule: String,
    pub fact: String,
    pub verdict: CalibrationVerdict,
}

/// Local persistence for R27 fair / not-fair rule calibration judgments (`calibration.json`).
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct CalibrationStore {
    #[serde(default)]
    pub entries: Vec<CalibrationEntry>,
}

impl CalibrationStore {
    #[allow(dead_code)]
    pub fn load(dir: &Path) -> Self {
        Self::load_with_notice(dir).0
    }

    /// Load `calibration.json`. If the file exists but cannot be parsed, preserve the original
    /// corrupt bytes in `calibration.json.bad` before returning an empty store and a notice.
    pub fn load_with_notice(dir: &Path) -> (Self, Option<String>) {
        let path = dir.join("calibration.json");
        let bytes = match fs::read(&path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (Self::default(), None),
            Err(e) => {
                return (
                    Self::default(),
                    Some(format!(
                        "Could not read calibration.json ({e}). Calibration verdicts were reset."
                    )),
                );
            }
        };
        match serde_json::from_slice::<Self>(&bytes) {
            Ok(store) => (store, None),
            Err(_) => {
                let bad_path = dir.join("calibration.json.bad");
                if crate::logger_addon::write_atomic_bytes(&bad_path, &bytes).is_err() {
                    let _ = fs::write(&bad_path, &bytes);
                }
                (
                    Self::default(),
                    Some(
                        "Saved calibration verdicts could not be read and were reset. The original file was backed up to calibration.json.bad."
                            .into(),
                    ),
                )
            }
        }
    }

    pub fn save(&self, dir: &Path) {
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let _ = crate::logger_addon::write_atomic(&dir.join("calibration.json"), &s);
        }
    }

    pub fn verdict_for(
        &self,
        round_id: &str,
        at_ms: u32,
        rule: &str,
        fact: &str,
    ) -> Option<CalibrationVerdict> {
        self.entries
            .iter()
            .find(|e| e.round_id == round_id && e.at_ms == at_ms && e.rule == rule && e.fact == fact)
            .map(|e| e.verdict)
    }

    /// Toggle a verdict for a specific finding and persist atomically.
    /// Clicking the already-active verdict clears it and returns `None`.
    pub fn toggle(
        &mut self,
        dir: &Path,
        round_id: &str,
        at_ms: u32,
        rule: &str,
        fact: &str,
        verdict: CalibrationVerdict,
    ) -> Option<CalibrationVerdict> {
        let out = if let Some(idx) = self.entries.iter().position(|e| {
            e.round_id == round_id && e.at_ms == at_ms && e.rule == rule && e.fact == fact
        }) {
            if self.entries[idx].verdict == verdict {
                self.entries.remove(idx);
                None
            } else {
                self.entries[idx].verdict = verdict;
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
        self.save(dir);
        out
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
/// recursively, as `(path, size, modified seconds)`.
pub fn list_logs(dir: &Path) -> Vec<(PathBuf, u64, u64)> {
    let mut out = vec![];
    fn walk(dir: &Path, out: &mut Vec<(PathBuf, u64, u64)>, depth: usize) {
        let Ok(rd) = fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let Ok(ty) = e.file_type() else { continue };
            if ty.is_dir() && depth < 4 {
                walk(&e.path(), out, depth + 1);
            } else if ty.is_file()
                && is_log_name(&e.file_name().to_string_lossy())
                // Ask the file, not the directory entry: Windows keeps the entry's size stale
                // while another program (WoW) still has the file open.
                && let Ok(md) = fs::metadata(e.path())
            {
                let modified = md
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_secs());
                out.push((e.path(), md.len(), modified));
            }
        }
    }
    walk(dir, &mut out, 0);
    out.sort();
    out
}

pub fn is_log_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    (n.starts_with("wowcombatlog") || n.starts_with("archive-wowcombatlog")) && n.ends_with(".txt")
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
        assert!(is_log_name("WoWCombatLog-sample-01.txt"));
        assert!(is_log_name("Archive-WoWCombatLog-sample-01.txt"));
        assert!(!is_log_name("Client.log"));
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
        assert_eq!(resolve_data_dir(None, Some(custom.clone())).unwrap(), custom);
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
        assert_eq!(
            addons_from_logs(&retail.join("Logs")),
            Some(addons.clone())
        );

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
        let s = Settings::load(&t);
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

        let (mut loaded, notice) = Settings::load_with_notice(&t);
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
        loaded.save(&t);
        assert_eq!(
            fs::read(t.join("settings.json.bad")).unwrap(),
            corrupt,
            "settings.json.bad must remain untouched after saving defaults"
        );
        let (reloaded, notice2) = Settings::load_with_notice(&t);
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

        let mut store = CalibrationStore::load(&t);
        assert!(store.entries.is_empty());

        let v1 = store.toggle(&t, "r1", 10_000, "ctl.walled", "Fact A", CalibrationVerdict::Fair);
        assert_eq!(v1, Some(CalibrationVerdict::Fair));
        assert_eq!(
            store.verdict_for("r1", 10_000, "ctl.walled", "Fact A"),
            Some(CalibrationVerdict::Fair)
        );

        // Reload from disk verifies atomic persistence.
        let reloaded = CalibrationStore::load(&t);
        assert_eq!(
            reloaded.verdict_for("r1", 10_000, "ctl.walled", "Fact A"),
            Some(CalibrationVerdict::Fair)
        );

        // Switching to NotFair updates in place; clicking NotFair again clears it.
        let v2 = store.toggle(&t, "r1", 10_000, "ctl.walled", "Fact A", CalibrationVerdict::NotFair);
        assert_eq!(v2, Some(CalibrationVerdict::NotFair));
        let v3 = store.toggle(&t, "r1", 10_000, "ctl.walled", "Fact A", CalibrationVerdict::NotFair);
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
        assert!(store.needs_tightening("ctl.empty"), "44/50 = 88% < 90% needs tightening");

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

        let (mut loaded, notice) = CalibrationStore::load_with_notice(&t);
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
        loaded.toggle(&t, "r2", 5_000, "ctl.walled", "Fact B", CalibrationVerdict::Fair);
        assert_eq!(
            fs::read(t.join("calibration.json.bad")).unwrap(),
            corrupt,
            "calibration.json.bad must remain untouched after saving new verdicts"
        );
        let (reloaded, notice2) = CalibrationStore::load_with_notice(&t);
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
        let (s, notice) = Settings::load_with_notice(&t);
        assert!(notice.is_some());
        assert!(s.starred.is_empty());
        assert_eq!(fs::read(t.join("settings.json.bad")).unwrap(), b"");

        // 2) Unknown future schema fields -> gracefully ignored
        fs::write(
            t.join("settings.json"),
            r#"{"schema_version": 999, "future_flag": true, "starred": ["m9"], "log_modes": {"arena_2v2": false, "extra_mode": true}}"#,
        )
        .unwrap();
        let (s2, notice2) = Settings::load_with_notice(&t);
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
            let (sb, nb) = Settings::load_with_notice(&t);
            assert!(nb.is_some(), "expected notice for {bad}");
            assert!(sb.starred.is_empty());
        }

        // 4) Calibration: negative at_ms -> rejected & backed up; extreme u32::MAX -> accepted
        fs::write(
            t.join("calibration.json"),
            r#"{"entries":[{"round_id":"r1","at_ms":-5,"rule":"x","fact":"y","verdict":"fair"}]}"#,
        )
        .unwrap();
        let (c_neg, n_neg) = CalibrationStore::load_with_notice(&t);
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
        let (c_max, n_max) = CalibrationStore::load_with_notice(&t);
        assert!(n_max.is_none());
        assert_eq!(c_max.entries.len(), 1);
        assert_eq!(c_max.entries[0].at_ms, u32::MAX);

        let _ = fs::remove_dir_all(&t);
    }

    #[test]
    fn breakit_cat3_cat4_paths_readonly_unicode_and_leftover_tmp_files() {
        let base = std::env::temp_dir().join(format!("mc-breakit-cat34-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let unicode_dir = base.join("Üñîçødé & Spâces (1)").join("a").join("b").join("c");
        fs::create_dir_all(&unicode_dir).unwrap();

        // Missing directory load returns defaults cleanly with no notice
        let missing = base.join("never-created");
        let (s_missing, n_missing) = Settings::load_with_notice(&missing);
        assert!(n_missing.is_none());
        assert!(s_missing.starred.is_empty());

        // Leftover .tmp files do not interfere with loading or saving
        fs::write(unicode_dir.join(".settings.json.tmp.99999.0"), b"half-written").unwrap();
        let mut s = Settings {
            starred: vec!["ok".into()],
            ..Default::default()
        };
        s.save(&unicode_dir);
        let (reloaded, notice) = Settings::load_with_notice(&unicode_dir);
        assert!(notice.is_none());
        assert_eq!(reloaded.starred, vec!["ok"]);

        // Read-only target (settings.json on Windows; parent dir on Unix, where rename(2) replaces read-only files):
        // saving must not panic or destroy the existing file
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
        s.save(&unicode_dir);

        // Clear read-only before assertions and cleanup
        #[cfg(windows)]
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

        let (still_good, _) = Settings::load_with_notice(&unicode_dir);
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
