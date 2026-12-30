# Changelog

All notable changes to Nem PvP Coach are documented in this file.

## [1.4.2] - 2026-12-30

### Stationary 1-Click In-Place Updater
- Replaced the top-bar update drawer and GitHub download options with a single stationary Update/Install button that downloads, verifies, paints a visible `Installing...` frame, and swaps in place with no dropdowns.

### Automatic Windows Icon-Cache Refresh & Safety Guards
- Fires Win32 `SHChangeNotify` right after an in-place Windows `.exe` swap so Desktop/Start Menu/Taskbar icons refresh automatically, blocks auto-install during active or finalizing arena recordings, and displays persistent manual-restore instructions if a rollback ever fails.

## [1.4.1] - 2026-12-29

### Nem-Obsidian Suite Panel Polish
- Adopted the darker canonical Nem-Obsidian neutral surface ladder (`#090909`–`#262626`) and standardized `52px` top-bar chrome with a `28×28` machined obsidian icon and recessed `#090909` tab pill while preserving layout, typography, WoW class colors, W/L indicators, Blaze Orange Mistakes, and Review severity badges.

### In-App mpv Download Fix
- Configured `rustls::crypto::ring::default_provider()` in `mpv_installer.rs` to fix the stuck `0.0 MB` download panic, and added two-layer dead-thread recovery so failed downloads transition cleanly to an Error state with Retry.

### Default Recordings Folder (`Videos\Nem-PvP-Coach`)
- Pre-filled the OS `<Videos>\Nem-PvP-Coach` default recordings folder for new users (editable), preserved legacy v1.4.0 `"Nem PvP Coach"` recordings via multi-root scanning without silently moving or deleting videos, and added shared WarcraftRecorder folder deduplication plus native-only storage-cap pruning.

## [1.4.0] - 2026-12-29

### Built-In Local Gameplay Recording (Windows)
- Added native Windows local arena recording built on Windows Graphics Capture (`WGC`), D3D11 NV12 color conversion, Media Foundation hardware H.264 encoding, and WASAPI process loopback (`WoW Game Audio` with System Audio fallback).
- Anchored video timestamps with `frame0_qpc` zero-drift sync (`0 ms` default offset) so recorded clips align accurately with combat-log moments and mistakes.
- Added a configurable recording storage cap (`50 GB` default; `25/50/100/200 GB` presets or custom) with off-UI-thread FIFO auto-pruning and per-match `Keep / Pin` protection.
- Kept automatic recording strictly opt-in (`OFF` on first launch) and added a live top-bar `REC MM:SS` status pill while recording.

### Out-of-the-Box Playback
- Added a 1-click SHA-256-verified official `mpv-player/mpv v0.42.0` sidecar installer on Windows with a strict GitHub release host allowlist, zip-slip archive protection, and priority `mpv` discovery (with Homebrew guidance on macOS).

### Preserved Read-Only WarcraftRecorder Import
- Added a dual-root replay index that preserves existing WarcraftRecorder `.mp4` / `.json` recordings and global or per-replay sync offsets read-only alongside native recordings.

## [1.3.0] - 2026-12-29

### Exact Mistake-to-Video Sync
- Added an ISO BMFF `mvhd` duration probe and unified `MomentVideoRef` active-moment sync math so combat-log events and mistakes map accurately to WarcraftRecorder video timestamps.
- Upgraded the `mpv` IPC bridge with readiness gating, auto-play, mistake loop (`L`), playback speed controls (`0.5x`, `0.75x`, `1x`), and bidirectional playhead sync, plus float seek precision for VLC.
- Added explicit one-click `Gate is here` and `Mistake is here` calibration controls to dial in per-replay timing offsets directly from Review.

### Integrated Verdict Dock & Layout Revamp
- Replaced the separate 34 px Replay Strip with an Integrated Verdict Dock in Review, featuring clickable per-card `▶` Watch chips and a compact elevated `Video Sync` popover.
- Upgraded the Match Timeline with a collision-safe `VID` playhead pill, an inline track legend, and moments overflow arrows.
- Promoted **Local Replays** to its own Settings sub-tab, added clickable Solo Shuffle replay coverage badges and round cues in Matches, and tightened the Trends layout with replay badges.

## [1.2.2] - 2026-12-29

### Release & Cross-Platform Portability
- Fixed cross-platform path-separator normalization in `normalize_replay_stem_key` (resolving the macOS failure in `paths::tests::settings_defaults_v110_migration_lenient_player_and_offsets_cap`) so macOS Universal and Windows x64 release builds both pass all tests cleanly.
- First published `1.2.x` release shipping the complete `v1.2.0` **Arena Mistake Coverage (`RULE_VERSION = 10`)** and **Local WarcraftRecorder Replay Integration** feature set.

## [1.2.1] - 2026-12-29

### Release & Public-Mirror Portability
- Fixed `arena_mistakes_matrix` integration test portability when `research/RULE-COVERAGE.md` is excluded from clean public-mirror exports, keeping all 29-rule, 7-group, and label assertions unconditional while running doc-parity checks when the file is present.
- First published `1.2.x` release shipping the complete `v1.2.0` **Arena Mistake Coverage (`RULE_VERSION = 10`)** and **Local WarcraftRecorder Replay Integration** feature set.

## [1.2.0] - 2026-12-29

### Arena Mistake Coverage (`RULE_VERSION = 10`)
- Expanded Arena and Solo Shuffle coaching coverage across crowd control, dispel, offensive burst, and tempo/survival rule slices with typed findings and consistent Review, CLI, and Trends counts.
- Suppressed stored Penance and Precognition orphan alerts while preserving factual observed Precognition events in Review timelines and recaps.

### Local WarcraftRecorder Replay Integration
- Added 100% local, read-only WarcraftRecorder integration with automatic `config-v3.json` discovery and `.mp4` / `.json` sidecar matching (zero cloud keys or uploads, and zero video or sidecar files included in Match Export `.zip` archives).
- Added a process-isolated external player bridge supporting `mpv` bidirectional JSON IPC (with a `file_ready` seek state machine for initial loads and match switches), `ffplay`, `VLC`, `OS Default` timestamp copy, and custom player templates with `.bat` / `.cmd` rejection.
- Moved player backend detection onto the background replay worker cache so UI rendering performs zero filesystem or `PATH` probes.
- Added the **Settings → Local Replays** card (with `--replays <PATH>` session override), **Matches** replay badges and **Has Replay** filter, and a **Review** replay sync strip with Timeline video playhead, auto-follow round transitions, `±0.5 s` per-replay sync offsets, and `V` / `Space` hotkeys.

## [1.1.0] - 2026-12-27

### Interactive Match Timeline
- Added a four-track Match Timeline swimlane in Review with a full-duration downsampled HP curve, tightened `GoodTrade` highlights, and legacy SQLite fallback for older rounds.
- Added Key Moment chips, `[` / `]` bracket-hotkey stepping, synchronized inspector selection, independent zoom/pan controls, and an **Overlay Pin** option.

### Holy Priest & Solo Shuffle Coaching Accuracy (`RULE_VERSION = 9`)
- Replaced noisy healer trinket false positives with the held-trinket rule (`trk.held`), focusing feedback on deaths where PvP trinket stayed available through fatal crowd control.
- Fixed self-defensive tracking, Guardian Spirit / Guardian Angel cooldown accuracy, Power Infusion deduplication, and Silence immunity plus Sleep Walk movement handling.
- Added relocated combat-log lookup during Match Export so archived or moved logs still package cleanly.

### macOS First-Launch Documentation
- Added prominent macOS Gatekeeper (`xattr -cr "/Applications/Nem PvP Coach.app"`) first-launch instructions to `README.md`.

## [1.0.0] - 2026-12-26

### In-App Self-Updater & Windows Installer
- Added in-app self-updates with SHA-256 verified release downloads, prompt-to-close installation guarded against active log imports, match exports, and `coach.sqlite` writes, plus automatic rollback and startup cleanup of staged binaries.
- Added a per-user Windows `Setup.exe` installer (Inno Setup 6, no admin/UAC prompt) with Start Menu and optional Desktop shortcuts and a clean uninstall flow that preserves local settings and match history by default.

### Mistake Notification Tuning (`RULE_VERSION = 7`)
- Added a Battleground gate so Rated Battlegrounds, Battleground Blitz, and Unrated Battlegrounds stay auto-log only without arena coaching noise.
- Consolidated per-death defensive mistakes into grouped summaries and tightened conservative slip detection with non-empty coaching tips across the rule catalog.
- Added impact-based mistake sorting, confidence badges, and local **Not fair** dismissal/restoration controls in Match Review.
- Added a **Coaching rules** card in **Settings** for per-rule muting alongside updated coaching and export privacy notices.

### NemPvPLogger Addon
- Switched the bundled `NemPvPLogger` AddOn List emblem to the hex-only `Media/addon-icon.tga` icon.

## [0.9.5] - 2026-12-25

- Added a `64x64` flagship `.tga` emblem (`## IconTexture:`) to the bundled `NemPvPLogger` companion addon and embedded installer.
- Hardened Windows and macOS release binaries with scrubbed PDB/local paths, fat LTO, and Windows static CRT (`+crt-static`, removing the `VCRUNTIME140.dll` runtime dependency) while preserving `panic = "unwind"`.
- Improved background updater spawn error recovery and thread-safe screenshot flag handling (`AtomicBool`), plus expanded engine and UI test coverage.

## [0.9.4] - 2026-12-24

### Architecture & Engine Refactor
- Unified round replay snapshots and match-slice verification inside `engine::replay`, removing the duplicate desktop parser and validator.
- Replaced fragile prose string parsing with typed `KickOutcome`, `FindingKind`, `RoundMistake`, and `ReportWarning` structures while preserving legacy v5/v6 SQLite fallback, calibration verdict matching, and CLI JSON wire compatibility.
- Consolidated serial-recharge cooldown simulation into `engine::cooldown::CooldownTimeline`, standardized `Bracket` enum serialization with tolerant fallback, deduplicated record aggregation, and routed death-review distance queries through the indexed round ledger.
- Extracted local atomic persistence and `.bad` corrupt-file recovery into `window::storage` and unified combat-log discovery under `engine::list_combat_logs`.
- Decomposed desktop application state into focused coordinators (`TimelineLoader`, `ExportCoordinator`, `LoggerState`, `ViewCaches`), moved export source-log availability probes off the UI render thread, slimmed `shell.rs` to window chrome, and organized cross-view UI tests by domain.
- Added end-to-end CLI JSON wire-contract verification tests.

## [0.9.3] - 2026-12-24

### Coaching Accuracy & Review (`RULE_VERSION = 6`, `DATA_REVISION = 5`)
- Persisted untruncated owner findings so Review mistake counts and Trends insights track every slip instead of stopping at the 3-card summary cap.
- Improved Review cooldown readiness tracking to match aliased spells and pet casts.
- Fixed teammate pet interrupt attribution during round analysis.
- Gated full coaching analysis to verified WoW builds so unverified patches do not skew coaching results.
- Ensured 6th Solo Shuffle rounds complete cleanly and switched Penance and dispel checks to locale-independent spell-ID matching.

### Data Safety & Reliability
- Protected settings and calibration data against read errors so transient I/O failures never overwrite saved state, with safe `.bad` backup recovery for corrupt files.
- Added `sync_all()` durability to atomic file persistence.
- Added isolated round panic recovery and retry backoff so a malformed round cannot stall log imports.

### Performance & Responsiveness
- Moved Timeline log loading to the background worker and switched live log scanning to incremental parsing for smoother active-session updates.
- Reduced memory overhead and improved UI rendering performance across views.

### NemPvPLogger Addon
- Preserved combat-log ownership across `/reload` and added bounded retry handling during logger startup.

## [0.9.2] - 2026-12-23

### Performance
- Replaced `chrono` timestamp parsing with a fast ASCII combat-log timestamp parser, switched log line parsing to zero-copy slices, and indexed state-ledger lookups for faster combat-log imports and round analysis.

### Stability & Hardening
- Enforced a 4 MiB per-line cap in the combat-log parser and live file scanner so oversized or malformed log lines are skipped cleanly without unbounded memory usage.
- Hardened timestamp, duration, and cooldown arithmetic with checked and saturating math across the analysis engine, history grouping, and match exporter.
- Cleaned up temporary files automatically if an atomic write fails while saving settings or updating `NemPvPLogger`.
- Fixed read-only persistence regression tests for POSIX/macOS directory permissions so macOS Universal release builds pass cleanly.

### Visuals
- Updated the application icons and README cover artwork.

## [0.9.1] - 2026-12-23

- Superseded by `v0.9.2` after fixing macOS CI test compatibility (no GitHub Release published).

## [0.9.0] - 2026-12-22

### Tier-2 Coaching Rules (`RULE_VERSION = 6`, `DATA_REVISION = 4`)
- Added 13 guarded Tier-2 coaching rules built on the combat-log state ledger:
  - **Crowd control & trinkets:** same-DR control overlap, calm-state trinket usage, missed targeted CC windows, and Retribution Blessing of Sanctuary stun saves.
  - **Dispels & interrupts:** missed and slow dispel checks with Midnight 12.1.7 Unstable Affliction protection, plus expanded interruptible cast and heal prompts.
  - **Offense & burst:** physical burst spent into Evasion or Die by the Sword, unused priority cooldown gaps, and solo 3v3 offensive burst checks.
  - **Defensives & survival:** continuous low-HP held-save detection, major defensive overlap, and curated low-confidence death-save checks.
  - **Shuffle review:** Shuffle repeat-mistake Trends view highlighting recurring slips across rounds.

### Calibration & Trends
- Added Fair / Not fair coaching calibration controls with atomic saves and `.bad` backup recovery for corrupt calibration files.
- Separated v5 and v6 kick and tempo metrics in Trends so historical and current rule versions remain distinct.

## [0.8.0] - 2026-12-22

### Combat-Log Parser & State Tracking (`RULE_VERSION = 6`, `DATA_REVISION = 3`)
- Added `SPELL_DISPEL` event parsing and unit HP column extraction to the arena combat-log parser.
- Added a single-pass 20-second diminishing-returns (DR) and immunity/protection ledger across every round.

### New Coaching Slip Detectors
- `ctl.walled` — flags crowd-control casts landed into full DR or active immunity.
- `ctl.wakeup` — flags damage that breaks teammate crowd control, with a 250 ms in-flight grace window.
- `brst.sealed` — flags major offensive burst spent into enemy immunity windows.
- `brst.bounce` — flags offensive burst fired into spell reflection or damage redirection.

### Defensive & Crowd-Control Catalog Accuracy
- Marked Roar of Sacrifice and Unending Resolve as usable while stunned.
- Classified Axe Toss as a stun and mapped Incapacitating Roar (`99`) to the incapacitate DR category.
- Refined PvP damage-reduction handling and fail-closed fear/Dispersion eligibility checks.

### Seamless History Migration
- Bumped analysis storage to `RULE_VERSION = 6` / `DATA_REVISION = 3` with automatic read fallback that preserves previously imported v5 rounds even when original combat log files are gone.
- Kept v5 and v6 coaching trend lines cleanly separated with clear UI notices in Trends.

## [0.7.0] - 2026-12-22

### Performance
- Cached filtered indices, records, and insights using borrowed slices and virtualized match rows, reducing 2,000-match release frame times from 182 ms to 0.18 ms on Matches and from 576 ms to 0.22 ms on Trends.
- Batched multi-file combat log imports into a single database reload.
- Restricted `UNIT_DIED` scan triggers to events inside arena start/end markers.

### Coaching Accuracy & Midnight 12.2 Readiness
- Derived missed-kick mistakes directly from recorded kick opportunities so 0/4 kicks counts accurately as 4 mistakes.
- Added a 6-second window to Medallion-then-control findings (`DATA_REVISION` bumped from `1` to `2` to trigger clean re-analysis of existing logs).
- Excluded unsupported game-build rounds from coaching trends with a clear notice in the Trends view.

### Data Safety & Reliability
- Skipped corrupt database rows with a warning instead of hiding all saved match history.
- Made settings writes atomic and backed up unparseable files to `settings.json.bad`.
- Added worker disconnect handling and per-file panic isolation (`catch_unwind`) during imports.
- Updated `NemPvPLogger` TOC comparison to ignore `\r` line-ending differences during status checks.
- Fixed Reset error handling and ordering so saved results remain visible if a reset fails.
- Switched egui match rows and context menus to stable match-derived IDs.
- Cleared failed "log missing" snapshots when refreshing.

### UI & Review Polish
- Refined layout, cast-causality presentation, mirror-spec and immunity clarity, keyboard navigation, Trends honesty, and visual polish across Review, Matches, Trends, Timeline, and Settings.

## [0.6.1] - 2026-12-18

- Excluded unpreventable deaths from Mistakes and clarified logger skip messaging.

## [0.6.0] - 2026-12-18

- Added 13-class Mistakes engine and 1-click Export Match (`.zip`).

## [0.5.0] - 2026-12-17

- Switched to Defender-safe update notifier with native browser launch (`ShellExecuteW`).
