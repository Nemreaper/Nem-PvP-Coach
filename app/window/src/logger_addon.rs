//! Companion WoW addon (`NemPvPLogger`) installer, version checker, and atomic `Config.lua` writer.
use crate::{
    paths::LogModes,
    storage::{write_atomic, write_atomic_bytes},
};
use std::{fs, path::Path};

pub const ADDON_DIR_NAME: &str = "NemPvPLogger";
const TOC_FILE: &str = "NemPvPLogger.toc";
const CONFIG_FILE: &str = "Config.lua";
const LUA_FILE: &str = "NemPvPLogger.lua";
const ICON_DIR: &str = "Media";
const ICON_FILE: &str = "logo.tga";
const ADDON_ICON_FILE: &str = "addon-icon.tga";

const BUNDLED_TOC: &str = include_str!("../../../addon/NemPvPLogger/NemPvPLogger.toc");
const BUNDLED_LUA: &str = include_str!("../../../addon/NemPvPLogger/NemPvPLogger.lua");
const BUNDLED_ICON: &[u8] = include_bytes!("../../../addon/NemPvPLogger/Media/logo.tga");
const BUNDLED_ADDON_ICON: &[u8] =
    include_bytes!("../../../addon/NemPvPLogger/Media/addon-icon.tga");

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AddonStatus {
    NotInstalled,
    Skipped,
    Installed { version: String },
    UpdateAvailable { installed: String, bundled: String },
}

/// Bundled addon version parsed directly from the canonical `NemPvPLogger.toc`.
pub fn bundled_version() -> &'static str {
    parse_toc_version(BUNDLED_TOC).unwrap_or("1.0.0")
}

/// Extract the value of `## Version:` from a WoW `.toc` file.
pub fn parse_toc_version(toc: &str) -> Option<&str> {
    for line in toc.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("## Version:") {
            let v = rest.trim();
            if !v.is_empty() {
                return Some(v);
            }
        }
    }
    None
}

/// Render `Config.lua` from the 6 PvP mode toggles.
pub fn render_config_lua(modes: LogModes) -> String {
    format!(
        "local _, ns = ...\nns.Config = {{\n    arena2v2 = {},\n    arena3v3 = {},\n    soloShuffle = {},\n    ratedBG = {},\n    bgBlitz = {},\n    unratedBG = {},\n}}\n",
        modes.arena_2v2,
        modes.arena_3v3,
        modes.solo_shuffle,
        modes.rated_bg,
        modes.bg_blitz,
        modes.unrated_bg,
    )
}

/// Inspect `<addons_dir>/NemPvPLogger/` and return the current install status.
pub fn detect_status(addons_dir: Option<&Path>, skipped: bool) -> AddonStatus {
    if let Some(dir) = addons_dir {
        let addon_dir = dir.join(ADDON_DIR_NAME);
        let toc_path = addon_dir.join(TOC_FILE);
        let lua_path = addon_dir.join(LUA_FILE);
        let icon_path = addon_dir.join(ICON_DIR).join(ICON_FILE);
        let addon_icon_path = addon_dir.join(ICON_DIR).join(ADDON_ICON_FILE);
        if toc_path.is_file()
            && let Ok(toc) = fs::read_to_string(&toc_path)
            && let Some(installed) = parse_toc_version(&toc)
        {
            let bundled = bundled_version();
            let toc_matches = toc
                .bytes()
                .filter(|&b| b != b'\r')
                .eq(BUNDLED_TOC.bytes().filter(|&b| b != b'\r'));
            let lua_matches = fs::read(&lua_path)
                .map(|bytes| bytes == BUNDLED_LUA.as_bytes())
                .unwrap_or(false);
            let icon_matches = fs::read(&icon_path)
                .map(|bytes| bytes == BUNDLED_ICON)
                .unwrap_or(false);
            let addon_icon_matches = fs::read(&addon_icon_path)
                .map(|bytes| bytes == BUNDLED_ADDON_ICON)
                .unwrap_or(false);
            if installed == bundled
                && toc_matches
                && lua_matches
                && icon_matches
                && addon_icon_matches
            {
                return AddonStatus::Installed {
                    version: installed.to_string(),
                };
            }
            return AddonStatus::UpdateAvailable {
                installed: installed.to_string(),
                bundled: bundled.to_string(),
            };
        }
    }
    if skipped {
        AddonStatus::Skipped
    } else {
        AddonStatus::NotInstalled
    }
}

/// Install or update `NemPvPLogger` inside `addons_dir` atomically, writing `Config.lua`
/// from `modes`. Payload files are written before `NemPvPLogger.toc` so a failed write
/// never publishes the new version marker over stale Lua files.
pub fn install_or_update(addons_dir: &Path, modes: LogModes) -> Result<String, String> {
    let addon_dir = addons_dir.join(ADDON_DIR_NAME);
    fs::create_dir_all(&addon_dir)
        .map_err(|e| format!("Could not create {}: {e}", addon_dir.display()))?;
    write_atomic(&addon_dir.join(CONFIG_FILE), &render_config_lua(modes))
        .map_err(|e| format!("Could not write {CONFIG_FILE}: {e}"))?;
    write_atomic(&addon_dir.join(LUA_FILE), BUNDLED_LUA)
        .map_err(|e| format!("Could not write {LUA_FILE}: {e}"))?;
    write_atomic_bytes(&addon_dir.join(ICON_DIR).join(ICON_FILE), BUNDLED_ICON)
        .map_err(|e| format!("Could not write {ICON_DIR}/{ICON_FILE}: {e}"))?;
    write_atomic_bytes(
        &addon_dir.join(ICON_DIR).join(ADDON_ICON_FILE),
        BUNDLED_ADDON_ICON,
    )
    .map_err(|e| format!("Could not write {ICON_DIR}/{ADDON_ICON_FILE}: {e}"))?;
    write_atomic(&addon_dir.join(TOC_FILE), BUNDLED_TOC)
        .map_err(|e| format!("Could not write {TOC_FILE}: {e}"))?;
    Ok(bundled_version().to_string())
}

/// Atomically rewrite `Config.lua` inside an installed `NemPvPLogger` folder.
pub fn write_config(addons_dir: &Path, modes: LogModes) -> Result<(), String> {
    let config_path = addons_dir.join(ADDON_DIR_NAME).join(CONFIG_FILE);
    write_atomic(&config_path, &render_config_lua(modes))
        .map_err(|e| format!("Could not update {CONFIG_FILE}: {e}"))
}

/// Remove `NemPvPLogger` from `addons_dir` if present.
pub fn remove_addon(addons_dir: &Path) -> Result<(), String> {
    let addon_dir = addons_dir.join(ADDON_DIR_NAME);
    if addon_dir.exists() {
        fs::remove_dir_all(&addon_dir)
            .map_err(|e| format!("Could not remove {}: {e}", addon_dir.display()))?;
    }
    Ok(())
}

/// Middle-truncate a long filesystem path for compact display.
pub fn truncate_path(path: &str, max_chars: usize) -> String {
    let chars: Vec<char> = path.chars().collect();
    if chars.len() <= max_chars || max_chars < 10 {
        return path.to_string();
    }
    let keep_head = (max_chars - 1) / 2;
    let keep_tail = max_chars - 1 - keep_head;
    let head: String = chars[..keep_head].iter().collect();
    let tail: String = chars[chars.len() - keep_tail..].iter().collect();
    format!("{head}…{tail}")
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUNDLED_CONFIG: &str = include_str!("../../../addon/NemPvPLogger/Config.lua");

    #[test]
    fn bundled_toc_version_and_default_config_match_canonical_files() {
        assert_eq!(bundled_version(), "1.0.0");
        assert_eq!(
            render_config_lua(LogModes::default()),
            BUNDLED_CONFIG.replace("\r\n", "\n")
        );
        // Zero forbidden slash commands anywhere in bundled addon files.
        for src in [BUNDLED_TOC, BUNDLED_CONFIG, BUNDLED_LUA] {
            let lower = src.to_ascii_lowercase();
            assert!(!lower.contains("/nempvp"));
            assert!(!lower.contains("/eqol"));
            assert!(!lower.contains("slashcmdlist"));
        }
        // P1-4: TOC declares per-character SavedVariable and Lua restores it only on /reload + active logging.
        assert!(BUNDLED_TOC.contains("## SavedVariablesPerCharacter: NemPvPLoggerOwned"));
        assert!(
            BUNDLED_TOC
                .contains("## IconTexture: Interface\\AddOns\\NemPvPLogger\\Media\\addon-icon")
        );
        assert!(BUNDLED_LUA.contains("isReloadingUi == true"));
        assert!(BUNDLED_LUA.contains("NemPvPLoggerOwned == true and queryLogging() == true"));
        // P1-5: Bounded start retry with generation token and manual-stop suppression until next instance.
        assert!(BUNDLED_LUA.contains("START_RETRY_MAX_ATTEMPTS"));
        assert!(BUNDLED_LUA.contains("startRetryGen"));
        assert!(BUNDLED_LUA.contains("manuallyStoppedInInstance"));
    }

    #[test]
    fn bundled_icon_is_valid_uncompressed_32bit_64x64_tga() {
        const HEADER_LEN: usize = 18;
        const PIXEL_BYTES: usize = 64 * 64 * 4;
        assert!(
            BUNDLED_ICON.len() >= HEADER_LEN + PIXEL_BYTES,
            "TGA too short: {} bytes",
            BUNDLED_ICON.len()
        );
        assert_eq!(BUNDLED_ICON[0], 0, "expected 0 ID length");
        assert_eq!(BUNDLED_ICON[1], 0, "expected no color map");
        assert_eq!(
            BUNDLED_ICON[2], 2,
            "expected uncompressed true-color TGA (type 2)"
        );
        let width = u16::from_le_bytes([BUNDLED_ICON[12], BUNDLED_ICON[13]]);
        let height = u16::from_le_bytes([BUNDLED_ICON[14], BUNDLED_ICON[15]]);
        assert_eq!((width, height), (64, 64));
        assert_eq!(BUNDLED_ICON[16], 32, "expected 32-bit RGBA pixel depth");
        assert_eq!(BUNDLED_ICON[17] & 0x0F, 8, "expected 8 alpha channel bits");
    }

    #[test]
    fn bundled_addon_icon_is_valid_uncompressed_32bit_128x128_tga() {
        const HEADER_LEN: usize = 18;
        const PIXEL_BYTES: usize = 128 * 128 * 4;
        assert!(
            BUNDLED_ADDON_ICON.len() >= HEADER_LEN + PIXEL_BYTES,
            "TGA too short: {} bytes",
            BUNDLED_ADDON_ICON.len()
        );
        assert_eq!(BUNDLED_ADDON_ICON[0], 0, "expected 0 ID length");
        assert_eq!(BUNDLED_ADDON_ICON[1], 0, "expected no color map");
        assert_eq!(
            BUNDLED_ADDON_ICON[2], 2,
            "expected uncompressed true-color TGA (type 2)"
        );
        let width = u16::from_le_bytes([BUNDLED_ADDON_ICON[12], BUNDLED_ADDON_ICON[13]]);
        let height = u16::from_le_bytes([BUNDLED_ADDON_ICON[14], BUNDLED_ADDON_ICON[15]]);
        assert_eq!((width, height), (128, 128));
        assert_eq!(
            BUNDLED_ADDON_ICON[16], 32,
            "expected 32-bit RGBA pixel depth"
        );
        assert_eq!(
            BUNDLED_ADDON_ICON[17] & 0x0F,
            8,
            "expected 8 alpha channel bits"
        );
    }

    #[test]
    fn status_requires_exact_bundled_icon_bytes() {
        let base = std::env::temp_dir().join(format!("mc-addon-icon-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let addons = base.join("_retail_").join("Interface").join("AddOns");
        fs::create_dir_all(&addons).unwrap();

        install_or_update(&addons, LogModes::default()).unwrap();
        let bundled = bundled_version();
        let icon_path = addons.join(ADDON_DIR_NAME).join(ICON_DIR).join(ICON_FILE);
        let addon_icon_path = addons
            .join(ADDON_DIR_NAME)
            .join(ICON_DIR)
            .join(ADDON_ICON_FILE);
        assert_eq!(fs::read(&icon_path).unwrap(), BUNDLED_ICON);
        assert_eq!(fs::read(&addon_icon_path).unwrap(), BUNDLED_ADDON_ICON);
        assert_eq!(
            detect_status(Some(&addons), false),
            AddonStatus::Installed {
                version: bundled.into(),
            }
        );

        for (path, expected) in [
            (&icon_path, BUNDLED_ICON),
            (&addon_icon_path, BUNDLED_ADDON_ICON),
        ] {
            // Corrupt/stale icon bytes must report UpdateAvailable.
            fs::write(path, b"stale-icon").unwrap();
            assert_eq!(
                detect_status(Some(&addons), false),
                AddonStatus::UpdateAvailable {
                    installed: bundled.into(),
                    bundled: bundled.into(),
                }
            );

            // Missing icon file must also report UpdateAvailable.
            fs::remove_file(path).unwrap();
            assert_eq!(
                detect_status(Some(&addons), false),
                AddonStatus::UpdateAvailable {
                    installed: bundled.into(),
                    bundled: bundled.into(),
                }
            );

            // Reinstall restores exact icon bytes and Installed status.
            install_or_update(&addons, LogModes::default()).unwrap();
            assert_eq!(fs::read(path).unwrap(), expected);
            assert_eq!(
                detect_status(Some(&addons), false),
                AddonStatus::Installed {
                    version: bundled.into(),
                }
            );
        }

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn render_config_lua_serializes_all_six_keys_for_toggled_combinations() {
        let custom = LogModes {
            arena_2v2: false,
            arena_3v3: true,
            solo_shuffle: false,
            rated_bg: false,
            bg_blitz: true,
            unrated_bg: true,
        };
        let rendered = render_config_lua(custom);
        assert!(rendered.contains("arena2v2 = false,"));
        assert!(rendered.contains("arena3v3 = true,"));
        assert!(rendered.contains("soloShuffle = false,"));
        assert!(rendered.contains("ratedBG = false,"));
        assert!(rendered.contains("bgBlitz = true,"));
        assert!(rendered.contains("unratedBG = true,"));
    }

    #[test]
    fn install_status_detection_update_config_rewrite_and_remove() {
        let base = std::env::temp_dir().join(format!("mc-addon-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let addons = base.join("_retail_").join("Interface").join("AddOns");
        fs::create_dir_all(&addons).unwrap();

        // Initially not installed (or skipped when flag is set).
        assert_eq!(
            detect_status(Some(&addons), false),
            AddonStatus::NotInstalled
        );
        assert_eq!(detect_status(Some(&addons), true), AddonStatus::Skipped);
        assert_eq!(detect_status(None, false), AddonStatus::NotInstalled);

        // Install with defaults.
        let installed_ver = install_or_update(&addons, LogModes::default()).unwrap();
        assert_eq!(installed_ver, "1.0.0");
        assert_eq!(
            detect_status(Some(&addons), false),
            AddonStatus::Installed {
                version: "1.0.0".into()
            }
        );
        // Even if skipped was previously true, once installed it reports Installed.
        assert_eq!(
            detect_status(Some(&addons), true),
            AddonStatus::Installed {
                version: "1.0.0".into()
            }
        );

        // Toggle modes and rewrite Config.lua atomically.
        let modes = LogModes {
            arena_2v2: false,
            unrated_bg: true,
            ..Default::default()
        };
        write_config(&addons, modes).unwrap();
        let cfg = fs::read_to_string(addons.join(ADDON_DIR_NAME).join(CONFIG_FILE)).unwrap();
        assert!(cfg.contains("arena2v2 = false,"));
        assert!(cfg.contains("unratedBG = true,"));

        // Simulate older version installed -> UpdateAvailable.
        let toc_path = addons.join(ADDON_DIR_NAME).join(TOC_FILE);
        let old_toc = BUNDLED_TOC.replace("## Version: 1.0.0", "## Version: 0.9.0");
        fs::write(&toc_path, old_toc).unwrap();
        assert_eq!(
            detect_status(Some(&addons), false),
            AddonStatus::UpdateAvailable {
                installed: "0.9.0".into(),
                bundled: "1.0.0".into(),
            }
        );

        // Update brings it back to Installed 1.0.0 and preserves current modes.
        install_or_update(&addons, modes).unwrap();
        assert_eq!(
            detect_status(Some(&addons), false),
            AddonStatus::Installed {
                version: "1.0.0".into()
            }
        );
        let cfg_after = fs::read_to_string(addons.join(ADDON_DIR_NAME).join(CONFIG_FILE)).unwrap();
        assert!(cfg_after.contains("arena2v2 = false,"));
        assert!(cfg_after.contains("unratedBG = true,"));

        // Remove returns status to NotInstalled.
        remove_addon(&addons).unwrap();
        assert_eq!(
            detect_status(Some(&addons), false),
            AddonStatus::NotInstalled
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn repeated_atomic_overwrites_replace_existing_files_cleanly() {
        let base = std::env::temp_dir().join(format!("mc-addon-overwrite-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let addons = base.join("_retail_").join("Interface").join("AddOns");
        fs::create_dir_all(&addons).unwrap();
        let addon_dir = addons.join(ADDON_DIR_NAME);

        for i in 0..10 {
            let modes = LogModes {
                arena_2v2: i % 2 == 0,
                arena_3v3: i % 3 == 0,
                solo_shuffle: true,
                rated_bg: i % 2 == 1,
                bg_blitz: true,
                unrated_bg: i % 4 == 0,
            };
            let ver = install_or_update(&addons, modes).unwrap();
            assert_eq!(ver, bundled_version());
            write_config(&addons, modes).unwrap();
            let cfg = fs::read_to_string(addon_dir.join(CONFIG_FILE)).unwrap();
            assert_eq!(cfg, render_config_lua(modes));
            assert_eq!(
                fs::read_to_string(addon_dir.join(LUA_FILE)).unwrap(),
                BUNDLED_LUA
            );
            assert_eq!(
                fs::read(addon_dir.join(ICON_DIR).join(ICON_FILE)).unwrap(),
                BUNDLED_ICON
            );
            assert_eq!(
                fs::read(addon_dir.join(ICON_DIR).join(ADDON_ICON_FILE)).unwrap(),
                BUNDLED_ADDON_ICON
            );
            assert_eq!(
                fs::read_to_string(addon_dir.join(TOC_FILE)).unwrap(),
                BUNDLED_TOC
            );
        }

        // Zero stray temporary files left behind.
        for dir in [&addon_dir, &addon_dir.join(ICON_DIR)] {
            let names: Vec<String> = fs::read_dir(dir)
                .unwrap()
                .filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect();
            assert!(!names.iter().any(|n| n.contains(".tmp.")), "{names:?}");
        }

        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(windows)]
    #[test]
    fn failed_lua_replace_preserves_old_toc_and_update_available_status() {
        use std::os::windows::fs::OpenOptionsExt;

        let base = std::env::temp_dir().join(format!("mc-addon-order-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let addons = base.join("_retail_").join("Interface").join("AddOns");
        let addon_dir = addons.join(ADDON_DIR_NAME);
        fs::create_dir_all(&addon_dir).unwrap();

        let old_toc = BUNDLED_TOC.replace("## Version: 1.0.0", "## Version: 0.9.0");
        let old_lua = "-- stale 0.9.0 lua\n";
        fs::write(addon_dir.join(TOC_FILE), &old_toc).unwrap();
        fs::write(addon_dir.join(LUA_FILE), old_lua).unwrap();
        fs::write(
            addon_dir.join(CONFIG_FILE),
            render_config_lua(LogModes::default()),
        )
        .unwrap();

        assert_eq!(
            detect_status(Some(&addons), false),
            AddonStatus::UpdateAvailable {
                installed: "0.9.0".into(),
                bundled: bundled_version().into(),
            }
        );

        // Lock NemPvPLogger.lua with exclusive sharing (share_mode = 0) so replacing it fails.
        let lock = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(addon_dir.join(LUA_FILE))
            .unwrap();

        let err = install_or_update(&addons, LogModes::default()).unwrap_err();
        assert!(err.contains(LUA_FILE), "unexpected error: {err}");

        // TOC was written last, so it must still declare 0.9.0 and status must remain UpdateAvailable.
        assert_eq!(
            fs::read_to_string(addon_dir.join(TOC_FILE)).unwrap(),
            old_toc
        );
        assert_eq!(
            detect_status(Some(&addons), false),
            AddonStatus::UpdateAvailable {
                installed: "0.9.0".into(),
                bundled: bundled_version().into(),
            }
        );

        // Release lock: original Lua bytes must still be intact (no unlink gap), and retry succeeds.
        drop(lock);
        assert_eq!(
            fs::read_to_string(addon_dir.join(LUA_FILE)).unwrap(),
            old_lua
        );

        let ver = install_or_update(&addons, LogModes::default()).unwrap();
        assert_eq!(ver, bundled_version());
        assert_eq!(
            detect_status(Some(&addons), false),
            AddonStatus::Installed {
                version: bundled_version().into(),
            }
        );
        assert_eq!(
            fs::read_to_string(addon_dir.join(LUA_FILE)).unwrap(),
            BUNDLED_LUA
        );
        assert_eq!(
            fs::read_to_string(addon_dir.join(TOC_FILE)).unwrap(),
            BUNDLED_TOC
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn status_requires_exact_bundled_lua_bytes_while_allowing_config_changes() {
        let base = std::env::temp_dir().join(format!("mc-addon-verify-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let addons = base.join("_retail_").join("Interface").join("AddOns");
        let addon_dir = addons.join(ADDON_DIR_NAME);
        fs::create_dir_all(&addon_dir).unwrap();

        let bundled = bundled_version();

        // Same-version TOC + stale Lua must report UpdateAvailable, not Installed.
        fs::write(addon_dir.join(TOC_FILE), BUNDLED_TOC).unwrap();
        fs::write(addon_dir.join(LUA_FILE), "-- stale 1.0.0 lua\n").unwrap();
        fs::write(
            addon_dir.join(CONFIG_FILE),
            render_config_lua(LogModes::default()),
        )
        .unwrap();
        assert_eq!(
            detect_status(Some(&addons), false),
            AddonStatus::UpdateAvailable {
                installed: bundled.into(),
                bundled: bundled.into(),
            }
        );

        // Missing Lua with same-version TOC also reports UpdateAvailable.
        fs::remove_file(addon_dir.join(LUA_FILE)).unwrap();
        assert_eq!(
            detect_status(Some(&addons), false),
            AddonStatus::UpdateAvailable {
                installed: bundled.into(),
                bundled: bundled.into(),
            }
        );

        // Reinstalling brings Lua bytes in sync -> Installed.
        install_or_update(&addons, LogModes::default()).unwrap();
        assert_eq!(
            detect_status(Some(&addons), false),
            AddonStatus::Installed {
                version: bundled.into(),
            }
        );

        // Toggling Config.lua modes leaves status Installed as long as TOC and Lua match.
        let toggled = LogModes {
            arena_2v2: false,
            arena_3v3: false,
            solo_shuffle: true,
            rated_bg: false,
            bg_blitz: false,
            unrated_bg: true,
        };
        write_config(&addons, toggled).unwrap();
        assert_eq!(
            detect_status(Some(&addons), false),
            AddonStatus::Installed {
                version: bundled.into(),
            }
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(windows)]
    #[test]
    fn same_version_reinstall_over_locked_stale_lua_stays_update_available() {
        use std::os::windows::fs::OpenOptionsExt;

        let base =
            std::env::temp_dir().join(format!("mc-addon-same-ver-lock-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let addons = base.join("_retail_").join("Interface").join("AddOns");
        let addon_dir = addons.join(ADDON_DIR_NAME);
        fs::create_dir_all(&addon_dir).unwrap();

        let bundled = bundled_version();
        let stale_lua = "-- stale 1.0.0 lua\n";
        fs::write(addon_dir.join(TOC_FILE), BUNDLED_TOC).unwrap();
        fs::write(addon_dir.join(LUA_FILE), stale_lua).unwrap();
        fs::write(
            addon_dir.join(CONFIG_FILE),
            render_config_lua(LogModes::default()),
        )
        .unwrap();

        assert_eq!(
            detect_status(Some(&addons), false),
            AddonStatus::UpdateAvailable {
                installed: bundled.into(),
                bundled: bundled.into(),
            }
        );

        // Lock stale Lua with exclusive sharing so same-version reinstall fails.
        let lock = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(addon_dir.join(LUA_FILE))
            .unwrap();

        let err = install_or_update(&addons, LogModes::default()).unwrap_err();
        assert!(err.contains(LUA_FILE), "unexpected error: {err}");
        assert_eq!(
            detect_status(Some(&addons), false),
            AddonStatus::UpdateAvailable {
                installed: bundled.into(),
                bundled: bundled.into(),
            }
        );

        // Release lock: stale Lua still reports UpdateAvailable until reinstall succeeds.
        drop(lock);
        assert_eq!(
            detect_status(Some(&addons), false),
            AddonStatus::UpdateAvailable {
                installed: bundled.into(),
                bundled: bundled.into(),
            }
        );

        let ver = install_or_update(&addons, LogModes::default()).unwrap();
        assert_eq!(ver, bundled);
        assert_eq!(
            detect_status(Some(&addons), false),
            AddonStatus::Installed {
                version: bundled.into(),
            }
        );
        assert_eq!(
            fs::read(addon_dir.join(LUA_FILE)).unwrap(),
            BUNDLED_LUA.as_bytes()
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn p11_toc_interface_change_detects_update_and_ignores_crlf_differences() {
        let base = std::env::temp_dir().join(format!("mc-addon-p11-toc-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let addons = base.join("_retail_").join("Interface").join("AddOns");
        let addon_dir = addons.join(ADDON_DIR_NAME);
        fs::create_dir_all(&addon_dir).unwrap();

        install_or_update(&addons, LogModes::default()).unwrap();
        let bundled = bundled_version();

        // CRLF vs LF line-ending difference alone must still count as Installed.
        let lf_toc = BUNDLED_TOC.replace("\r\n", "\n");
        let crlf_toc = lf_toc.replace('\n', "\r\n");
        fs::write(addon_dir.join(TOC_FILE), &lf_toc).unwrap();
        assert_eq!(
            detect_status(Some(&addons), false),
            AddonStatus::Installed {
                version: bundled.into(),
            }
        );
        fs::write(addon_dir.join(TOC_FILE), &crlf_toc).unwrap();
        assert_eq!(
            detect_status(Some(&addons), false),
            AddonStatus::Installed {
                version: bundled.into(),
            }
        );

        // Changing ## Interface while keeping ## Version identical must report UpdateAvailable.
        let stale_interface_toc = lf_toc
            .lines()
            .map(|line| {
                if line.starts_with("## Interface:") {
                    "## Interface: 110002"
                } else {
                    line
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
            + "\n";
        assert_ne!(stale_interface_toc, lf_toc);
        fs::write(addon_dir.join(TOC_FILE), &stale_interface_toc).unwrap();
        assert_eq!(
            detect_status(Some(&addons), false),
            AddonStatus::UpdateAvailable {
                installed: bundled.into(),
                bundled: bundled.into(),
            }
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn breakit_cat3_cat4_cat7_invalid_addons_path_truncated_files_readonly_and_repeated_install() {
        let base = std::env::temp_dir().join(format!("mc-breakit-addon-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();

        // 1) Invalid AddOns path pointing to a regular file -> graceful Err, no panic
        let file_as_dir = base.join("not_a_dir");
        fs::write(&file_as_dir, b"file").unwrap();
        assert!(install_or_update(&file_as_dir, LogModes::default()).is_err());
        assert_eq!(
            detect_status(Some(&file_as_dir), false),
            AddonStatus::NotInstalled
        );

        // 2) Unicode + spaces + deep AddOns path
        let addons = base
            .join("Üñîçødé & Spâces")
            .join("_retail_")
            .join("Interface")
            .join("AddOns");
        let addon_dir = addons.join(ADDON_DIR_NAME);
        fs::create_dir_all(&addon_dir).unwrap();

        // 3) Half-written/truncated .toc (no Version header) -> NotInstalled; truncated .lua -> UpdateAvailable
        fs::write(
            addon_dir.join(TOC_FILE),
            "## Interface: 120001\n## Title: Nem",
        )
        .unwrap();
        assert_eq!(
            detect_status(Some(&addons), false),
            AddonStatus::NotInstalled
        );

        fs::write(addon_dir.join(TOC_FILE), BUNDLED_TOC).unwrap();
        fs::write(addon_dir.join(LUA_FILE), "local _, ns = ...").unwrap();
        assert!(matches!(
            detect_status(Some(&addons), false),
            AddonStatus::UpdateAvailable { .. }
        ));

        // 4) Repeated install 3x in a row -> idempotent, Installed, zero .tmp files
        for _ in 0..3 {
            let ver = install_or_update(&addons, LogModes::default()).unwrap();
            assert_eq!(ver, bundled_version());
            assert_eq!(
                detect_status(Some(&addons), false),
                AddonStatus::Installed {
                    version: bundled_version().into(),
                }
            );
        }
        let entries: Vec<String> = fs::read_dir(&addon_dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(!entries.iter().any(|n| n.contains(".tmp.")), "{entries:?}");

        // 5) Read-only target (file on Windows; parent dir on Unix, where rename(2) replaces read-only files)
        //    -> write_config returns Err cleanly, leaves original file intact and zero .tmp
        let cfg_path = addon_dir.join(CONFIG_FILE);
        let original_cfg = fs::read(&cfg_path).unwrap();
        #[cfg(windows)]
        {
            let mut perms = fs::metadata(&cfg_path).unwrap().permissions();
            perms.set_readonly(true);
            fs::set_permissions(&cfg_path, perms).unwrap();
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&addon_dir, fs::Permissions::from_mode(0o555)).unwrap();
        }

        let err = write_config(
            &addons,
            LogModes {
                arena_2v2: false,
                ..Default::default()
            },
        );

        #[cfg(windows)]
        #[allow(clippy::permissions_set_readonly_false)]
        {
            let mut perms = fs::metadata(&cfg_path).unwrap().permissions();
            perms.set_readonly(false);
            fs::set_permissions(&cfg_path, perms).unwrap();
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&addon_dir, fs::Permissions::from_mode(0o755)).unwrap();
        }

        assert!(err.is_err(), "read-only Config.lua must return Err");
        assert_eq!(fs::read(&cfg_path).unwrap(), original_cfg);
        let entries_after: Vec<String> = fs::read_dir(&addon_dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            !entries_after.iter().any(|n| n.contains(".tmp.")),
            "failed replace must not leave .tmp behind: {entries_after:?}"
        );

        let _ = fs::remove_dir_all(&base);
    }
}
