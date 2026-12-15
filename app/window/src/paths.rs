//! Data folder, settings and World of Warcraft folder discovery. No personal paths.
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

fn local_app_data() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
}

/// `%LOCALAPPDATA%\<app name without spaces>`, or the override from `--data-dir`.
pub fn data_dir(over: Option<PathBuf>) -> PathBuf {
    let dir = over.unwrap_or_else(|| local_app_data().join(crate::APP_NAME.replace(' ', "")));
    let _ = fs::create_dir_all(&dir);
    dir
}

/// Copy the earlier name's data once, when the new folder does not exist yet. The old
/// folder is left as it is.
pub fn adopt_old_data() {
    let base = local_app_data();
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

#[derive(Default, Serialize, Deserialize, Clone)]
pub struct Settings {
    pub logs_dir: Option<PathBuf>,
    /// Match ids the owner marked with a star.
    #[serde(default)]
    pub starred: Vec<String>,
}
impl Settings {
    pub fn load(dir: &Path) -> Self {
        fs::read_to_string(dir.join("settings.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }
    pub fn save(&self, dir: &Path) {
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let _ = fs::write(dir.join("settings.json"), s);
        }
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

/// Find the retail Logs folder: Blizzard's registry entries first, then the usual install
/// folders on every drive. Returns `None` when no World of Warcraft folder exists.
pub fn detect_logs() -> Option<PathBuf> {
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
        .into_iter()
        .filter(|r| r.join("_retail_").is_dir())
        .map(|r| r.join("_retail_").join("Logs"))
        .next()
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
fn registry_roots() -> Vec<PathBuf> {
    vec![]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_and_choices() {
        assert!(is_log_name("WoWCombatLog-121426_101010.txt"));
        assert!(is_log_name("Archive-WoWCombatLog-120326_172911.txt"));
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
