//! Clean-room read-only local WarcraftRecorder replay sidecar scanner, deterministic
//! match linker, round coverage classifier, and forward/inverse seek math (`ADR-0004`).
//!
//! Strictly read-only: never creates, edits, moves, or deletes any file in WarcraftRecorder
//! directories, and never reads or persists any cloud credentials or settings.

use crate::{Bracket, Match, Round};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    ffi::OsString,
    fs,
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

/// Provenance value stored in `"source"` for native `Nem-PvP-Coach` sidecars (`ADR-0007`).
pub const NATIVE_SIDECAR_SOURCE: &str = "nem-pvp-coach";
/// Current schema version for native `Nem-PvP-Coach` sidecars.
pub const NATIVE_SIDECAR_SCHEMA_VERSION: u32 = 1;
/// Anchor method value identifying exact frame-0 wall-clock + monotonic QPC timestamps (`ADR-0007`).
pub const NATIVE_ANCHOR_FRAME0_QPC: &str = "frame0_qpc";

/// Maximum number of directory entries inspected in a flat Replay Folder scan.
pub const MAX_SCAN_ENTRIES: usize = 5_000;
/// Maximum allowed `.json` Replay Sidecar file size in bytes (2 MiB).
pub const MAX_SIDECAR_BYTES: u64 = 2 * 1024 * 1024;
/// Maximum top-level ISO BMFF boxes walked while probing an `.mp4` container for `moov/mvhd`.
const MAX_MP4_TOP_LEVEL_BOXES: usize = 64;
/// Maximum prefix bytes read from an oversized `moov` box while scanning for `mvhd` (4 MiB).
const MAX_MP4_MOOV_SCAN_BYTES: usize = 4 * 1024 * 1024;
/// Upper bound on plausible probed MP4 duration (24 hours in ms).
const MAX_PLAUSIBLE_MP4_DURATION_MS: u64 = 86_400_000;
/// Maximum timestamp drift (ms) allowed between combat-log start and sidecar anchor.
pub const MATCH_WINDOW_MS: i64 = 15_000;
/// Boundary slack (ms) when checking whether a round falls inside a recording's duration.
pub const COVERAGE_SLACK_MS: i64 = 15_000;
/// Overrun tail (ms) tolerated after a round's recorded duration during inverse playhead mapping.
pub const ROUND_TAIL_MS: i64 = 3_000;
/// Default WarcraftRecorder overrun seconds when omitted from a sidecar.
pub const DEFAULT_OVERRUN_SECS: f64 = 3.0;
/// Default post-roll seconds after the exact mistake moment for a Mistake Loop Window (`G10`).
pub const MISTAKE_LOOP_POST_ROLL_SECS: u8 = 4;

/// Origin provenance of an indexed local replay (`ADR-0004`, `ADR-0007`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReplaySource {
    /// Strictly read-only WarcraftRecorder (or unknown-source) `.mp4` + `.json` pair.
    WarcraftRecorder,
    /// Native `.mp4` + `.json` recording created by `Nem-PvP-Coach`.
    NemPvPCoach,
}

/// Supported Retail PvP recording categories parsed from Replay Sidecars.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReplayCategory {
    Arena2v2,
    Arena3v3,
    Skirmish,
    SoloShuffle,
    Battlegrounds,
}

impl ReplayCategory {
    /// Canonical wire string written into Replay Sidecars.
    pub const fn as_wire_str(self) -> &'static str {
        match self {
            Self::Arena2v2 => "2v2",
            Self::Arena3v3 => "3v3",
            Self::Skirmish => "Skirmish",
            Self::SoloShuffle => "Solo Shuffle",
            Self::Battlegrounds => "Battlegrounds",
        }
    }

    /// Map an arena/BG combat-log `Bracket` to its replay category.
    pub const fn from_bracket(bracket: &Bracket) -> Option<Self> {
        match bracket {
            Bracket::Arena2v2 => Some(Self::Arena2v2),
            Bracket::Arena3v3 => Some(Self::Arena3v3),
            Bracket::Skirmish => Some(Self::Skirmish),
            Bracket::Shuffle => Some(Self::SoloShuffle),
            Bracket::Rbg | Bracket::Blitz | Bracket::UnratedBg => Some(Self::Battlegrounds),
            Bracket::Other(_) => None,
        }
    }

    /// Normalize legacy Korean category labels before parsing into a supported PvP category.
    pub fn parse(raw: &str) -> Option<Self> {
        let normalized = match raw {
            "연습전투" => "Skirmish",
            "1인전" => "Solo Shuffle",
            "전장" => "Battlegrounds",
            other => other,
        };
        match normalized {
            "2v2" => Some(Self::Arena2v2),
            "3v3" => Some(Self::Arena3v3),
            "Skirmish" => Some(Self::Skirmish),
            "Solo Shuffle" => Some(Self::SoloShuffle),
            "Battlegrounds" => Some(Self::Battlegrounds),
            _ => None,
        }
    }

    /// True when this recording category is eligible to link to `bracket`.
    pub const fn is_compatible_bracket(self, bracket: &Bracket) -> bool {
        matches!(
            (self, bracket),
            (Self::Arena2v2, Bracket::Arena2v2)
                | (Self::Arena3v3, Bracket::Arena3v3)
                | (Self::Skirmish, Bracket::Skirmish)
                | (Self::SoloShuffle, Bracket::Shuffle)
                | (
                    Self::Battlegrounds,
                    Bracket::Rbg | Bracket::Blitz | Bracket::UnratedBg
                )
        )
    }
}

/// One Solo Shuffle round marker from `soloShuffleTimeline`.
#[derive(Clone, Debug, PartialEq)]
pub struct ReplayTimelineSegment {
    pub round: u32,
    pub timestamp_s: f64,
    pub result: Option<bool>,
    pub duration_s: Option<f64>,
}

/// One player death marker from WarcraftRecorder sidecar `deaths`.
#[derive(Clone, Debug, PartialEq)]
pub struct ReplayDeathMarker {
    pub timestamp_s: f64,
    pub spec_id: Option<u32>,
    pub friendly: Option<bool>,
}

/// Indexed local `.mp4` + sibling `.json` Replay Sidecar pair.
#[derive(Clone, Debug, PartialEq)]
pub struct LocalReplay {
    pub video_path: PathBuf,
    pub sidecar_path: PathBuf,
    /// ASCII-lowercased `.mp4` filename stem without extension (matches `Settings.replay_offsets`).
    pub stem_key: String,
    pub source: ReplaySource,
    pub category: ReplayCategory,
    /// UTC epoch milliseconds from sidecar `start` (`frame0UtcMs` for native recordings).
    pub start_ms: i64,
    /// Optional `ARENA_MATCH_START` UTC epoch milliseconds from native sidecars (`matchStartUtcMs`).
    pub match_start_ms: Option<i64>,
    /// Optional anchor method identifier (e.g. `"frame0_qpc"` on native recordings).
    pub anchor_method: Option<String>,
    /// Recorded video duration in seconds from sidecar `duration`.
    pub duration_s: f64,
    /// True playable length probed from the local `.mp4` container `moov/mvhd` header (`ADR-0006`).
    pub container_duration_ms: Option<u64>,
    /// Optional overrun seconds from sidecar `overrun` (defaults to `3.0` when absent).
    pub overrun_s: Option<f64>,
    pub zone_id: Option<u32>,
    pub zone_name: Option<String>,
    pub player_spec_id: Option<u32>,
    pub solo_shuffle_timeline: Vec<ReplayTimelineSegment>,
    pub deaths: Vec<ReplayDeathMarker>,
    /// Whether this native recording is pinned against FIFO auto-pruning (always `false` for WR).
    pub pinned: bool,
    /// Combined `.mp4` + `.json` file sizes on disk in bytes.
    pub file_size_bytes: u64,
}

/// Player spec block written into Native Replay Sidecar JSON v1.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeSidecarPlayer {
    #[serde(rename = "_specID")]
    pub spec_id: u32,
}

/// Solo Shuffle round marker written into Native Replay Sidecar JSON v1 (`soloShuffleTimeline`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NativeSidecarShuffleSegment {
    pub round: u32,
    pub timestamp: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<f64>,
}

/// Player death marker written into Native Replay Sidecar JSON v1 (`deaths`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NativeSidecarDeath {
    pub timestamp: f64,
    #[serde(rename = "specId", default, skip_serializing_if = "Option::is_none")]
    pub spec_id: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub friendly: Option<bool>,
}

/// Capture encoder & stream metadata block written into Native Replay Sidecar JSON v1 (`video`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeSidecarVideo {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub codec: String,
    pub encoder: String,
    pub audio: String,
}

/// Exact Native Replay Sidecar JSON v1 schema (`ADR-0007`), backward-compatible with WarcraftRecorder sidecars.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NativeSidecar {
    pub category: String,
    pub flavour: String,
    #[serde(rename = "zoneID", default, skip_serializing_if = "Option::is_none")]
    pub zone_id: Option<u32>,
    #[serde(rename = "zoneName", default, skip_serializing_if = "Option::is_none")]
    pub zone_name: Option<String>,
    pub start: i64,
    pub duration: f64,
    pub overrun: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player: Option<NativeSidecarPlayer>,
    #[serde(rename = "soloShuffleTimeline", default)]
    pub solo_shuffle_timeline: Vec<NativeSidecarShuffleSegment>,
    #[serde(default)]
    pub deaths: Vec<NativeSidecarDeath>,
    pub source: String,
    #[serde(rename = "schemaVersion")]
    pub schema_version: u32,
    #[serde(rename = "frame0UtcMs")]
    pub frame0_utc_ms: i64,
    #[serde(rename = "matchStartUtcMs", default)]
    pub match_start_utc_ms: Option<i64>,
    #[serde(rename = "firstRoundOffsetS", default)]
    pub first_round_offset_s: Option<f64>,
    #[serde(rename = "anchorMethod")]
    pub anchor_method: String,
    pub video: NativeSidecarVideo,
    #[serde(default)]
    pub pinned: bool,
    #[serde(rename = "truncatedBySafetyCap", default)]
    pub truncated_by_safety_cap: bool,
}

/// Outcome of scanning both the native recordings directory and WarcraftRecorder directory with
/// per-root error isolation (`F3`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DualScanResult {
    pub index: ReplayIndex,
    pub native_error: Option<String>,
    pub wr_error: Option<String>,
}

/// Summary returned by `prune_native_recordings` (`ADR-0007`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PruneOutcome {
    pub bytes_before: u64,
    pub bytes_after: u64,
    pub pinned_bytes: u64,
    pub unpinned_bytes: u64,
    pub deleted_count: usize,
    pub deleted_bytes: u64,
    pub skipped_active: bool,
    pub delete_errors: usize,
    pub cap_exceeded_by_pinned: bool,
    pub entry_cap_reached: bool,
}

impl LocalReplay {
    /// True playable duration in milliseconds, preferring probed positive `.mp4` Container Duration
    /// over combat-log-derived sidecar `duration` (`ADR-0006`).
    pub fn effective_duration_ms(&self) -> u64 {
        if let Some(d) = self.container_duration_ms.filter(|&d| d > 0) {
            d
        } else {
            secs_to_ms_clamped(self.duration_s) as u64
        }
    }
}

/// Diagnostic counters from scanning a local Replay Folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReplayScanDiagnostics {
    pub indexed: usize,
    pub matched: usize,
    pub skipped_missing_mp4: usize,
    pub skipped_non_pvp_or_clip: usize,
    pub skipped_deleted: usize,
    pub skipped_missing_start: usize,
    pub skipped_invalid: usize,
    pub entry_cap_reached: bool,
}

impl ReplayScanDiagnostics {
    /// Total sidecars excluded across all skip buckets.
    pub const fn total_skipped(&self) -> usize {
        self.skipped_missing_mp4
            + self.skipped_non_pvp_or_clip
            + self.skipped_deleted
            + self.skipped_missing_start
            + self.skipped_invalid
    }
}

/// Immutable snapshot of indexed Local Replays from one Replay Folder scan.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReplayIndex {
    pub replays: Vec<LocalReplay>,
    pub diagnostics: ReplayScanDiagnostics,
}

/// Directional reason why a combat-log Round falls outside a matched Local Replay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutsideReason {
    BeforeRecording,
    AfterRecording,
}

/// Coverage classification for one combat-log Round against a matched Local Replay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoundReplayCoverage {
    /// Round falls within the recording's window. `round_base_ms` is signed (`r_start_ms - sidecar.start`).
    Covered { round_base_ms: i64 },
    /// Round falls outside the recording's playable bounds.
    OutsideRecording(OutsideReason),
}

/// How a Mistake or inspected moment anchors to video playback time (`G9`, `G10`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MistakeTimeKind {
    PointInTime,
    DeathWindow,
    WindowEnd,
    RoundSpan,
}

/// Playability / bounds status of one resolved Moment Video Reference.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MomentVideoStatus {
    InRecording,
    ClampedToStart { shortfall_ms: u64 },
    BeforeRecordingStart { shortfall_ms: u64 },
    AfterRecordingEnd { overshoot_ms: u64 },
    RoundOutside(OutsideReason),
}

/// Resolved playback contract for one specific Mistake or inspected second against a matched Local Replay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MomentVideoRef {
    pub status: MomentVideoStatus,
    pub time_kind: MistakeTimeKind,
    pub round_at_ms: u32,
    pub exact_video_ms: Option<u64>,
    pub watch_start_ms: u64,
    pub applied_lead_in_ms: u32,
    pub loop_end_ms: u64,
    pub effective_duration_ms: u64,
}

/// Honest non-destructive sync diagnostic warning surfaced without applying silent shifts (`ADR-0006`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncWarning {
    RecordingTruncated,
    KeyframePreRollLikely,
    TimelineSkewDetected,
}

/// Cross-validation alignment diagnostics between the combat log, Replay Sidecar, and `.mp4` container.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SyncAlignmentInfo {
    pub effective_duration_ms: u64,
    pub sidecar_duration_ms: u64,
    pub container_duration_ms: Option<u64>,
    /// Signed `container_duration_ms - sidecar_duration_ms` when probed.
    pub duration_delta_ms: Option<i64>,
    /// Maximum absolute discrepancy (ms) between covered combat-log rounds and nearest `solo_shuffle_timeline` entry (<= 30_000 ms).
    pub round_anchor_discrepancy_ms: Option<u64>,
    /// Median signed `(sidecar_death_ms - log_death_ms)` across covered owner deaths paired within <= 15_000 ms.
    pub death_anchor_delta_ms: Option<i64>,
    pub warning: Option<SyncWarning>,
}

/// Deterministic link between a combat-log Match and one Local Replay.
#[derive(Clone, Debug, PartialEq)]
pub struct MatchedReplay {
    pub replay: LocalReplay,
    pub anchor_delta_ms: i64,
    pub round_coverage: Vec<RoundReplayCoverage>,
    pub alignment: SyncAlignmentInfo,
}

/// Compute the canonical ASCII-lowercased filename stem key (without extension) for a replay path.
pub fn stem_key_from_path(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

/// Hardened stdlib ISO BMFF `moov/mvhd` reader (`ADR-0006`).
///
/// Walks top-level boxes (supporting 64-bit `size == 1` and EOF `size == 0`, capped at 64 boxes)
/// and parses `mvhd` v0/v1 duration in milliseconds. Returns `None` cleanly on non-MP4 files,
/// synthetic stubs, malformed or truncated boxes, zero timescales, indeterminate all-ones
/// durations, or implausible durations exceeding 24 hours.
pub fn probe_mp4_duration_ms(path: &Path) -> Option<u64> {
    let mut file = fs::File::open(path).ok()?;
    let file_len = file.metadata().ok()?.len();
    if file_len < 8 {
        return None;
    }

    let mut offset = 0u64;
    for _ in 0..MAX_MP4_TOP_LEVEL_BOXES {
        if offset >= file_len {
            break;
        }
        let remaining = file_len - offset;
        if remaining < 8 {
            return None;
        }
        file.seek(SeekFrom::Start(offset)).ok()?;
        let mut hdr = [0u8; 8];
        file.read_exact(&mut hdr).ok()?;
        let raw_size = u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]);
        let box_type = [hdr[4], hdr[5], hdr[6], hdr[7]];

        let (header_size, box_size) = match raw_size {
            0 => (8u64, remaining),
            1 => {
                if remaining < 16 {
                    return None;
                }
                let mut ext = [0u8; 8];
                file.read_exact(&mut ext).ok()?;
                let largesize = u64::from_be_bytes(ext);
                if largesize < 16 {
                    return None;
                }
                (16u64, largesize)
            }
            2..=7 => return None,
            n => (8u64, u64::from(n)),
        };

        if box_size > remaining {
            return None;
        }

        if box_type == *b"moov" {
            let payload_len = box_size - header_size;
            let to_read = payload_len.min(MAX_MP4_MOOV_SCAN_BYTES as u64) as usize;
            let mut buf = vec![0u8; to_read];
            file.read_exact(&mut buf).ok()?;
            return parse_mvhd_from_moov_prefix(&buf, payload_len);
        }

        offset = offset.checked_add(box_size)?;
    }

    None
}

fn parse_mvhd_from_moov_prefix(buf: &[u8], moov_payload_len: u64) -> Option<u64> {
    let mut pos = 0usize;
    while pos + 8 <= buf.len() {
        let raw_size = u32::from_be_bytes([buf[pos], buf[pos + 1], buf[pos + 2], buf[pos + 3]]);
        let box_type = [buf[pos + 4], buf[pos + 5], buf[pos + 6], buf[pos + 7]];

        let (header_size, box_size) = match raw_size {
            0 => (8usize, moov_payload_len.saturating_sub(pos as u64)),
            1 => {
                if pos + 16 > buf.len() {
                    return None;
                }
                let largesize = u64::from_be_bytes([
                    buf[pos + 8],
                    buf[pos + 9],
                    buf[pos + 10],
                    buf[pos + 11],
                    buf[pos + 12],
                    buf[pos + 13],
                    buf[pos + 14],
                    buf[pos + 15],
                ]);
                if largesize < 16 {
                    return None;
                }
                (16usize, largesize)
            }
            2..=7 => return None,
            n => (8usize, u64::from(n)),
        };

        let end = (pos as u64).checked_add(box_size)?;
        if end > moov_payload_len {
            return None;
        }

        if box_type == *b"mvhd" {
            if end > buf.len() as u64 {
                return None;
            }
            let payload = &buf[pos + header_size..end as usize];
            return parse_mvhd_payload(payload);
        }

        if box_size > (buf.len() - pos) as u64 {
            break;
        }
        pos += box_size as usize;
    }
    None
}

fn parse_mvhd_payload(payload: &[u8]) -> Option<u64> {
    let &version = payload.first()?;
    let (timescale, duration) = match version {
        0 => {
            if payload.len() < 20 {
                return None;
            }
            let ts = u32::from_be_bytes([payload[12], payload[13], payload[14], payload[15]]);
            let dur = u32::from_be_bytes([payload[16], payload[17], payload[18], payload[19]]);
            if ts == 0 || dur == 0 || dur == u32::MAX {
                return None;
            }
            (ts, u64::from(dur))
        }
        1 => {
            if payload.len() < 32 {
                return None;
            }
            let ts = u32::from_be_bytes([payload[20], payload[21], payload[22], payload[23]]);
            let dur = u64::from_be_bytes([
                payload[24],
                payload[25],
                payload[26],
                payload[27],
                payload[28],
                payload[29],
                payload[30],
                payload[31],
            ]);
            if ts == 0 || dur == 0 || dur == u64::MAX {
                return None;
            }
            (ts, dur)
        }
        _ => return None,
    };

    let ms_u128 = (u128::from(duration) * 1_000) / u128::from(timescale);
    let ms = u64::try_from(ms_u128).ok()?;
    if ms == 0 || ms > MAX_PLAUSIBLE_MP4_DURATION_MS {
        return None;
    }
    Some(ms)
}

/// Flat, non-recursive, strictly read-only scan of `dir` pairing `<stem>.json` with sibling `<stem>.mp4`.
pub fn scan_dir(dir: &Path) -> io::Result<ReplayIndex> {
    let mut mp4_by_stem: HashMap<OsString, PathBuf> = HashMap::new();
    let mut json_files: Vec<PathBuf> = Vec::new();
    let mut diagnostics = ReplayScanDiagnostics::default();

    for (count, entry_res) in fs::read_dir(dir)?.enumerate() {
        if count >= MAX_SCAN_ENTRIES {
            diagnostics.entry_cap_reached = true;
            break;
        }

        let Ok(entry) = entry_res else {
            continue;
        };
        let path = entry.path();
        let is_file = entry
            .file_type()
            .map(|ft| ft.is_file() || (ft.is_symlink() && path.is_file()))
            .unwrap_or(false);
        if !is_file {
            continue;
        }

        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        let Some(stem) = path.file_stem() else {
            continue;
        };

        if is_mp4_ext(ext) {
            mp4_by_stem.entry(stem.to_os_string()).or_insert(path);
        } else if is_json_ext(ext) {
            json_files.push(path);
        }
    }

    json_files.sort();

    let mut replays = Vec::new();
    for json_path in json_files {
        let Some(stem) = json_path.file_stem() else {
            continue;
        };

        // Step 1: Missing sibling .mp4 -> skipped_missing_mp4 (strictly before reading/parsing JSON).
        let video_path = match mp4_by_stem.get(stem) {
            Some(p) => p.clone(),
            None if diagnostics.entry_cap_reached => {
                let candidate = json_path.with_extension("mp4");
                if candidate.is_file() {
                    candidate
                } else {
                    diagnostics.skipped_missing_mp4 += 1;
                    continue;
                }
            }
            None => {
                diagnostics.skipped_missing_mp4 += 1;
                continue;
            }
        };

        // Step 2: Size > MAX_SIDECAR_BYTES, I/O read error, or malformed UTF-8/JSON -> skipped_invalid.
        let Ok(meta) = fs::metadata(&json_path) else {
            diagnostics.skipped_invalid += 1;
            continue;
        };
        if meta.len() > MAX_SIDECAR_BYTES {
            diagnostics.skipped_invalid += 1;
            continue;
        }
        let Ok(raw_text) = fs::read_to_string(&json_path) else {
            diagnostics.skipped_invalid += 1;
            continue;
        };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw_text) else {
            diagnostics.skipped_invalid += 1;
            continue;
        };

        let video_len = fs::metadata(&video_path).map(|m| m.len()).unwrap_or(0);
        let file_size_bytes = video_len.saturating_add(meta.len());

        match classify_sidecar_value(&value, video_path, json_path, file_size_bytes) {
            SidecarOutcome::Indexed(mut replay) => {
                replay.container_duration_ms = probe_mp4_duration_ms(&replay.video_path);
                diagnostics.indexed += 1;
                replays.push(*replay);
            }
            SidecarOutcome::SkippedDeleted => diagnostics.skipped_deleted += 1,
            SidecarOutcome::SkippedNonPvpOrClip => diagnostics.skipped_non_pvp_or_clip += 1,
            SidecarOutcome::SkippedMissingStart => diagnostics.skipped_missing_start += 1,
            SidecarOutcome::SkippedInvalid => diagnostics.skipped_invalid += 1,
        }
    }

    replays.sort_by(|a, b| a.video_path.cmp(&b.video_path));
    Ok(ReplayIndex {
        replays,
        diagnostics,
    })
}

fn canonical_dedup_key(path: &Path) -> String {
    let resolved = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let s = resolved.to_string_lossy();
    if cfg!(windows) {
        s.to_ascii_lowercase()
    } else {
        s.into_owned()
    }
}

fn canonical_dir_key(dir: &Path) -> String {
    match fs::canonicalize(dir) {
        Ok(c) => canonical_dedup_key(&c),
        Err(_) => canonical_dedup_key(dir),
    }
}

/// Scan one or more optional native recording folders plus an optional WarcraftRecorder folder
/// with per-root error isolation (`F3`).
///
/// - `io::ErrorKind::NotFound` on any root yields an empty list with `None` error.
/// - Any other I/O error records only that root's error without erasing other roots' libraries.
/// - Overlapping/shared directories (e.g., `replays_dir == recording_dir`) are scanned strictly
///   once so diagnostics are never double-counted, and replays are deduplicated by canonical `.mp4`
///   path while preserving true file-level `ReplaySource` parsed from each sidecar JSON.
pub fn scan_dirs_multi(native_dirs: &[&Path], wr_dir: Option<&Path>) -> DualScanResult {
    let mut scanned_dir_keys: HashSet<String> = HashSet::new();
    let mut seen_videos: HashSet<String> = HashSet::new();
    let mut replays: Vec<LocalReplay> = Vec::new();
    let mut diagnostics = ReplayScanDiagnostics::default();
    let mut native_error: Option<String> = None;
    let mut wr_error: Option<String> = None;

    let mut merge_index = |idx: ReplayIndex| {
        diagnostics.skipped_missing_mp4 += idx.diagnostics.skipped_missing_mp4;
        diagnostics.skipped_non_pvp_or_clip += idx.diagnostics.skipped_non_pvp_or_clip;
        diagnostics.skipped_deleted += idx.diagnostics.skipped_deleted;
        diagnostics.skipped_missing_start += idx.diagnostics.skipped_missing_start;
        diagnostics.skipped_invalid += idx.diagnostics.skipped_invalid;
        diagnostics.entry_cap_reached |= idx.diagnostics.entry_cap_reached;
        for replay in idx.replays {
            let key = canonical_dedup_key(&replay.video_path);
            if seen_videos.insert(key) {
                replays.push(replay);
            }
        }
    };

    let wr_key = wr_dir.map(canonical_dir_key);
    for &dir in native_dirs {
        let dir_key = canonical_dir_key(dir);
        if !scanned_dir_keys.insert(dir_key.clone()) {
            continue;
        }
        match scan_dir(dir) {
            Ok(idx) => merge_index(idx),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => {
                let msg = e.to_string();
                if wr_key.as_deref() == Some(dir_key.as_str()) && wr_error.is_none() {
                    wr_error = Some(msg.clone());
                }
                if native_error.is_none() {
                    native_error = Some(msg);
                }
            }
        }
    }

    if let Some(dir) = wr_dir {
        let dir_key = wr_key.unwrap_or_else(|| canonical_dir_key(dir));
        if scanned_dir_keys.insert(dir_key) {
            match scan_dir(dir) {
                Ok(idx) => merge_index(idx),
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => wr_error = Some(e.to_string()),
            }
        }
    }

    replays.sort_by(|a, b| a.video_path.cmp(&b.video_path));
    diagnostics.indexed = replays.len();

    DualScanResult {
        index: ReplayIndex {
            replays,
            diagnostics,
        },
        native_error,
        wr_error,
    }
}

/// Scan both the optional native recordings folder and optional WarcraftRecorder folder with
/// per-root error isolation (`F3`).
///
/// - `io::ErrorKind::NotFound` on either root yields an empty list with `None` error.
/// - Any other I/O error records only that root's error without erasing the other root's library.
/// - Overlapping paths are deduplicated by canonical `.mp4` path while preserving true file-level
///   `ReplaySource` parsed from each sidecar JSON.
pub fn scan_dirs(native_dir: Option<&Path>, wr_dir: Option<&Path>) -> DualScanResult {
    match native_dir {
        Some(dir) => scan_dirs_multi(&[dir], wr_dir),
        None => scan_dirs_multi(&[], wr_dir),
    }
}

fn atomic_write_bytes(target: &Path, bytes: &[u8]) -> io::Result<()> {
    static NEXT_TMP: AtomicU64 = AtomicU64::new(1);
    let parent = target.parent().unwrap_or_else(|| Path::new("."));
    let fname = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "sidecar.json".to_string());
    let seq = NEXT_TMP.fetch_add(1, Ordering::Relaxed);
    let tmp_path = parent.join(format!(".{fname}.tmp.{}.{seq}", std::process::id()));

    let write_res = (|| -> io::Result<()> {
        let mut file = fs::File::create(&tmp_path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();

    if let Err(e) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(e);
    }

    if let Err(e) = fs::rename(&tmp_path, target) {
        let _ = fs::remove_file(&tmp_path);
        return Err(e);
    }
    Ok(())
}

/// Atomically serialize and write a Native Replay Sidecar JSON v1 file (temp + `sync_all` + rename).
pub fn write_native_sidecar(sidecar_path: &Path, sidecar: &NativeSidecar) -> io::Result<()> {
    let bytes = serde_json::to_vec_pretty(sidecar)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    atomic_write_bytes(sidecar_path, &bytes)
}

/// Atomically update `"pinned"` on a native `Nem-PvP-Coach` sidecar file.
///
/// Strictly refuses non-native sidecars (`source != "nem-pvp-coach"`) with
/// `io::ErrorKind::PermissionDenied` without writing to disk (`ADR-0004`).
pub fn set_native_sidecar_pinned(sidecar_path: &Path, pinned: bool) -> io::Result<bool> {
    let meta = fs::metadata(sidecar_path)?;
    if meta.len() > MAX_SIDECAR_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "sidecar exceeds maximum allowed size",
        ));
    }
    let raw = fs::read_to_string(sidecar_path)?;
    let mut value: serde_json::Value =
        serde_json::from_str(&raw).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let Some(obj) = value.as_object_mut() else {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "sidecar is not a native Nem-PvP-Coach recording",
        ));
    };
    if obj.get("source").and_then(serde_json::Value::as_str) != Some(NATIVE_SIDECAR_SOURCE) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "cannot modify non-native WarcraftRecorder sidecar",
        ));
    }
    obj.insert("pinned".to_string(), serde_json::Value::Bool(pinned));
    let bytes = serde_json::to_vec_pretty(&value)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    atomic_write_bytes(sidecar_path, &bytes)?;
    Ok(pinned)
}

/// Enforce `cap_bytes` strictly on native `Nem-PvP-Coach` recordings across one or more
/// directories (e.g. default `<Videos>\Nem-PvP-Coach` plus legacy v1.4.0 `<Videos>\Nem PvP Coach`),
/// deleting the oldest unpinned, non-active native pairs first (`.mp4` deleted before `.json` so
/// partial failures never leave unindexed orphan `.mp4` files).
///
/// - Treats `io::ErrorKind::NotFound` on any directory as zero usage.
/// - Never deletes WarcraftRecorder pairs, pinned native pairs, or orphan `.mp4` files lacking
///   verified native sidecars, and respects `MAX_SCAN_ENTRIES`.
/// - `active_video_path` explicitly protects live `mpv` IPC playback sessions; non-IPC players
///   (`ffplay`, `VLC`, `OS Default`) do not expose their active file path and rely on OS file
///   locks plus per-file error continuation (`delete_errors`).
pub fn prune_native_recordings_in_dirs(
    dirs: &[&Path],
    cap_bytes: u64,
    extra_pinned_stems: &BTreeSet<String>,
    active_video_path: Option<&Path>,
) -> io::Result<PruneOutcome> {
    let mut scanned_dir_keys: HashSet<String> = HashSet::new();
    let mut seen_videos: HashSet<String> = HashSet::new();
    let mut native_replays: Vec<LocalReplay> = Vec::new();
    let mut entry_cap_reached = false;

    for &dir in dirs {
        let dir_key = canonical_dir_key(dir);
        if !scanned_dir_keys.insert(dir_key) {
            continue;
        }
        let index = match scan_dir(dir) {
            Ok(idx) => idx,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        };
        entry_cap_reached |= index.diagnostics.entry_cap_reached;
        for replay in index.replays {
            if replay.source != ReplaySource::NemPvPCoach {
                continue;
            }
            let key = canonical_dedup_key(&replay.video_path);
            if seen_videos.insert(key) {
                native_replays.push(replay);
            }
        }
    }

    let active_key = active_video_path.map(canonical_dedup_key);

    let mut bytes_before = 0u64;
    let mut pinned_bytes = 0u64;
    let mut unpinned_bytes = 0u64;
    let mut protected_bytes = 0u64;

    let mut candidates: Vec<(LocalReplay, bool)> = Vec::new();
    for replay in native_replays.drain(..) {
        let size = replay.file_size_bytes;
        bytes_before = bytes_before.saturating_add(size);
        let is_pinned = replay.pinned || extra_pinned_stems.contains(&replay.stem_key);
        let is_active = active_key
            .as_deref()
            .is_some_and(|ak| canonical_dedup_key(&replay.video_path) == ak);
        if is_pinned {
            pinned_bytes = pinned_bytes.saturating_add(size);
            protected_bytes = protected_bytes.saturating_add(size);
        } else {
            unpinned_bytes = unpinned_bytes.saturating_add(size);
            if is_active {
                protected_bytes = protected_bytes.saturating_add(size);
            }
            candidates.push((replay, is_active));
        }
    }

    // Oldest first by (start_ms, stem_key).
    candidates.sort_by(|(a, _), (b, _)| {
        a.start_ms
            .cmp(&b.start_ms)
            .then_with(|| a.stem_key.cmp(&b.stem_key))
    });

    let mut current_bytes = bytes_before;
    let mut deleted_count = 0usize;
    let mut deleted_bytes = 0u64;
    let mut skipped_active = false;
    let mut delete_errors = 0usize;

    for (replay, is_active) in candidates {
        if current_bytes <= cap_bytes {
            break;
        }
        if is_active {
            skipped_active = true;
            continue;
        }

        let mp4_len = fs::metadata(&replay.video_path)
            .map(|m| m.len())
            .unwrap_or(0);
        let json_len = fs::metadata(&replay.sidecar_path)
            .map(|m| m.len())
            .unwrap_or(0);

        // Delete .mp4 strictly BEFORE .json so partial failures never orphan unindexed videos.
        if fs::remove_file(&replay.video_path).is_err() {
            delete_errors += 1;
            continue;
        }

        let mut removed_for_pair = mp4_len;
        if fs::remove_file(&replay.sidecar_path).is_err() {
            delete_errors += 1;
        } else {
            removed_for_pair = removed_for_pair.saturating_add(json_len);
        }

        // Fall back to scanned file_size_bytes if metadata was unavailable.
        let effective_removed = if removed_for_pair > 0 {
            removed_for_pair
        } else {
            replay.file_size_bytes
        };
        deleted_count += 1;
        deleted_bytes = deleted_bytes.saturating_add(effective_removed);
        current_bytes = current_bytes.saturating_sub(effective_removed);
        unpinned_bytes = unpinned_bytes.saturating_sub(effective_removed);
    }

    let cap_exceeded_by_pinned = protected_bytes > cap_bytes;

    Ok(PruneOutcome {
        bytes_before,
        bytes_after: current_bytes,
        pinned_bytes,
        unpinned_bytes,
        deleted_count,
        deleted_bytes,
        skipped_active,
        delete_errors,
        cap_exceeded_by_pinned,
        entry_cap_reached,
    })
}

/// Enforce `cap_bytes` strictly on native `Nem-PvP-Coach` recordings inside `dir`.
pub fn prune_native_recordings(
    dir: &Path,
    cap_bytes: u64,
    extra_pinned_stems: &BTreeSet<String>,
    active_video_path: Option<&Path>,
) -> io::Result<PruneOutcome> {
    prune_native_recordings_in_dirs(&[dir], cap_bytes, extra_pinned_stems, active_video_path)
}

enum SidecarOutcome {
    Indexed(Box<LocalReplay>),
    SkippedDeleted,
    SkippedNonPvpOrClip,
    SkippedMissingStart,
    SkippedInvalid,
}

fn is_mp4_ext(ext: &str) -> bool {
    if cfg!(windows) {
        ext.eq_ignore_ascii_case("mp4")
    } else {
        ext == "mp4"
    }
}

fn is_json_ext(ext: &str) -> bool {
    if cfg!(windows) {
        ext.eq_ignore_ascii_case("json")
    } else {
        ext == "json"
    }
}

/// Apply steps 2 (object shape) through 6 of the mutually exclusive sidecar classification precedence.
fn classify_sidecar_value(
    value: &serde_json::Value,
    video_path: PathBuf,
    sidecar_path: PathBuf,
    file_size_bytes: u64,
) -> SidecarOutcome {
    let Some(obj) = value.as_object() else {
        return SidecarOutcome::SkippedInvalid;
    };

    // Only exact "source": "nem-pvp-coach" classifies as native; everything else is read-only WR.
    let source =
        if obj.get("source").and_then(serde_json::Value::as_str) == Some(NATIVE_SIDECAR_SOURCE) {
            ReplaySource::NemPvPCoach
        } else {
            ReplaySource::WarcraftRecorder
        };

    // Step 3: delete == Some(true) -> skipped_deleted.
    if obj.get("delete").and_then(serde_json::Value::as_bool) == Some(true) {
        return SidecarOutcome::SkippedDeleted;
    }

    // Step 4: Clips, derived clip (parentCategory present), non-PvP/unknown category,
    // or non-Retail flavour -> skipped_non_pvp_or_clip.
    let has_parent_category = obj.get("parentCategory").is_some_and(|v| match v {
        serde_json::Value::Null => false,
        serde_json::Value::String(s) => !s.is_empty(),
        _ => true,
    });
    if has_parent_category {
        return SidecarOutcome::SkippedNonPvpOrClip;
    }

    if let Some(flavour_val) = obj.get("flavour")
        && !flavour_val.is_null()
        && flavour_val.as_str() != Some("Retail")
    {
        return SidecarOutcome::SkippedNonPvpOrClip;
    }

    let Some(raw_category) = obj.get("category").and_then(serde_json::Value::as_str) else {
        return SidecarOutcome::SkippedNonPvpOrClip;
    };
    let Some(category) = ReplayCategory::parse(raw_category) else {
        return SidecarOutcome::SkippedNonPvpOrClip;
    };

    // Step 5: start missing, non-finite, or <= 0 -> skipped_missing_start.
    let Some(start_ms) = obj.get("start").and_then(parse_positive_i64) else {
        return SidecarOutcome::SkippedMissingStart;
    };

    // Step 6: duration missing, non-finite, or < 0 -> skipped_invalid.
    let Some(duration_s) = obj
        .get("duration")
        .and_then(serde_json::Value::as_f64)
        .filter(|d| d.is_finite() && *d >= 0.0)
    else {
        return SidecarOutcome::SkippedInvalid;
    };

    let overrun_s = obj
        .get("overrun")
        .and_then(serde_json::Value::as_f64)
        .filter(|o| o.is_finite() && *o >= 0.0);

    let zone_id = obj
        .get("zoneID")
        .and_then(serde_json::Value::as_u64)
        .and_then(|z| u32::try_from(z).ok())
        .filter(|&z| z > 0);

    let zone_name = obj
        .get("zoneName")
        .and_then(serde_json::Value::as_str)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);

    let player_spec_id = obj
        .get("player")
        .and_then(serde_json::Value::as_object)
        .and_then(|p| p.get("_specID"))
        .and_then(serde_json::Value::as_u64)
        .and_then(|s| u32::try_from(s).ok())
        .filter(|&s| s > 0);

    let mut solo_shuffle_timeline = Vec::new();
    if let Some(items) = obj
        .get("soloShuffleTimeline")
        .and_then(serde_json::Value::as_array)
    {
        for item in items {
            let Some(seg_obj) = item.as_object() else {
                continue;
            };
            let Some(round) = seg_obj
                .get("round")
                .and_then(serde_json::Value::as_u64)
                .and_then(|r| u32::try_from(r).ok())
            else {
                continue;
            };
            let Some(timestamp_s) = seg_obj
                .get("timestamp")
                .and_then(serde_json::Value::as_f64)
                .filter(|t| t.is_finite() && *t >= 0.0)
            else {
                continue;
            };
            let result = seg_obj.get("result").and_then(serde_json::Value::as_bool);
            let duration_s = seg_obj
                .get("duration")
                .and_then(serde_json::Value::as_f64)
                .filter(|d| d.is_finite() && *d >= 0.0);
            solo_shuffle_timeline.push(ReplayTimelineSegment {
                round,
                timestamp_s,
                result,
                duration_s,
            });
        }
    }

    let mut deaths = Vec::new();
    if let Some(items) = obj.get("deaths").and_then(serde_json::Value::as_array) {
        for item in items {
            let Some(d_obj) = item.as_object() else {
                continue;
            };
            let Some(timestamp_s) = d_obj
                .get("timestamp")
                .and_then(serde_json::Value::as_f64)
                .filter(|t| t.is_finite() && *t >= 0.0)
            else {
                continue;
            };
            let spec_id = d_obj
                .get("specId")
                .or_else(|| d_obj.get("specID"))
                .or_else(|| d_obj.get("_specID"))
                .and_then(serde_json::Value::as_u64)
                .and_then(|s| u32::try_from(s).ok())
                .filter(|&s| s > 0);
            let friendly = d_obj.get("friendly").and_then(serde_json::Value::as_bool);
            deaths.push(ReplayDeathMarker {
                timestamp_s,
                spec_id,
                friendly,
            });
        }
    }

    let (match_start_ms, anchor_method, pinned) = if source == ReplaySource::NemPvPCoach {
        let m_start = obj.get("matchStartUtcMs").and_then(parse_positive_i64);
        let a_method = obj
            .get("anchorMethod")
            .and_then(serde_json::Value::as_str)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
        let is_pinned = obj
            .get("pinned")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        (m_start, a_method, is_pinned)
    } else {
        (None, None, false)
    };

    let stem_key = stem_key_from_path(&video_path);
    SidecarOutcome::Indexed(Box::new(LocalReplay {
        video_path,
        sidecar_path,
        stem_key,
        source,
        category,
        start_ms,
        match_start_ms,
        anchor_method,
        duration_s,
        container_duration_ms: None,
        overrun_s,
        zone_id,
        zone_name,
        player_spec_id,
        solo_shuffle_timeline,
        deaths,
        pinned,
        file_size_bytes,
    }))
}

fn parse_positive_i64(val: &serde_json::Value) -> Option<i64> {
    if let Some(n) = val.as_i64() {
        return (n > 0).then_some(n);
    }
    let f = val.as_f64()?;
    if !f.is_finite() || f <= 0.0 || f > i64::MAX as f64 {
        return None;
    }
    let rounded = f.round() as i64;
    (rounded > 0).then_some(rounded)
}

/// Compute per-round coverage for `round` inside `replay`.
/// Preserves signed `round_base_ms = r_start_ms - replay.start_ms` without clamping to zero.
pub fn round_coverage(replay: &LocalReplay, round: &Round) -> RoundReplayCoverage {
    let Some(r_start_ms) = crate::parse::stamp(&round.date) else {
        return RoundReplayCoverage::OutsideRecording(OutsideReason::BeforeRecording);
    };
    round_coverage_for_start(replay, r_start_ms, round.duration_ms)
}

fn effective_duration_i64(replay: &LocalReplay) -> i64 {
    i64::try_from(replay.effective_duration_ms()).unwrap_or(i64::MAX / 4)
}

fn round_coverage_for_start(
    replay: &LocalReplay,
    r_start_ms: i64,
    round_duration_ms: u32,
) -> RoundReplayCoverage {
    let delta_ms = r_start_ms.saturating_sub(replay.start_ms);
    let eff_dur_ms = effective_duration_i64(replay);
    if delta_ms < -COVERAGE_SLACK_MS {
        return RoundReplayCoverage::OutsideRecording(OutsideReason::BeforeRecording);
    }
    if round_duration_ms > 0 && delta_ms.saturating_add(i64::from(round_duration_ms)) <= 0 {
        return RoundReplayCoverage::OutsideRecording(OutsideReason::BeforeRecording);
    }
    if delta_ms > eff_dur_ms {
        return RoundReplayCoverage::OutsideRecording(OutsideReason::AfterRecording);
    }
    RoundReplayCoverage::Covered {
        round_base_ms: delta_ms,
    }
}

/// Safe finite/clamped seconds-to-milliseconds conversion preventing overflow even on `1e300` inputs.
fn secs_to_ms_clamped(secs: f64) -> i64 {
    const MAX_SAFE_MS: i64 = i64::MAX / 4;
    if !secs.is_finite() || secs <= 0.0 {
        return 0;
    }
    let ms = secs * 1_000.0;
    if !ms.is_finite() || ms >= MAX_SAFE_MS as f64 {
        return MAX_SAFE_MS;
    }
    ms.round() as i64
}

fn video_duration_ms(duration_s: f64) -> i64 {
    secs_to_ms_clamped(duration_s)
}

/// Deterministically link a combat-log `Match` to the best eligible `LocalReplay` in `index`.
pub fn match_replay_for_match(index: &ReplayIndex, m: &Match) -> Option<MatchedReplay> {
    let first_round = m.rounds.first()?;
    let round_starts: Vec<Option<i64>> = m
        .rounds
        .iter()
        .map(|r| crate::parse::stamp(&r.date))
        .collect();
    let match_map_id = first_round.map_id;

    struct Candidate<'a> {
        replay: &'a LocalReplay,
        anchor_delta_ms: i64,
        round_coverage: Vec<RoundReplayCoverage>,
        covered_rounds: usize,
        spec_match: bool,
        duration_diff_s: f64,
        path_key: String,
    }

    let mut best: Option<Candidate<'_>> = None;

    for replay in &index.replays {
        if !replay.category.is_compatible_bracket(&m.bracket) {
            continue;
        }

        // Zone / map ID eligibility.
        if replay.category == ReplayCategory::Battlegrounds {
            let Some(zone_id) = replay.zone_id.filter(|&z| z > 0) else {
                continue;
            };
            if match_map_id == 0 || zone_id != match_map_id {
                continue;
            }
        } else if let Some(zone_id) = replay.zone_id.filter(|&z| z > 0)
            && match_map_id > 0
            && zone_id != match_map_id
        {
            continue;
        }

        let video_dur_ms = effective_duration_i64(replay);
        let anchor_delta_ms = match replay.category {
            ReplayCategory::Arena2v2 | ReplayCategory::Arena3v3 | ReplayCategory::Skirmish => {
                let Some(match_start_ms) = round_starts[0] else {
                    continue;
                };
                // Native prep-room recordings anchor linking to matchStartUtcMs while seek math
                // stays anchored to frame0UtcMs (`replay.start_ms`).
                let anchor_ms = replay.match_start_ms.unwrap_or(replay.start_ms);
                let delta = match_start_ms.saturating_sub(anchor_ms);
                if delta.saturating_abs() > MATCH_WINDOW_MS {
                    continue;
                }
                delta
            }
            ReplayCategory::SoloShuffle => {
                let mut anchors = Vec::with_capacity(2 + replay.solo_shuffle_timeline.len());
                anchors.push(replay.start_ms);
                if let Some(m_start) = replay.match_start_ms {
                    anchors.push(m_start);
                }
                for seg in &replay.solo_shuffle_timeline {
                    let seg_ms = secs_to_ms_clamped(seg.timestamp_s);
                    anchors.push(replay.start_ms.saturating_add(seg_ms));
                }

                let mut min_abs_delta: Option<i64> = None;
                for r_start in round_starts.iter().flatten() {
                    for &anchor in &anchors {
                        let abs_delta = r_start.saturating_sub(anchor).saturating_abs();
                        if abs_delta <= MATCH_WINDOW_MS
                            && min_abs_delta.is_none_or(|cur| abs_delta < cur)
                        {
                            min_abs_delta = Some(abs_delta);
                        }
                    }
                }
                let Some(delta) = min_abs_delta else {
                    continue;
                };
                delta
            }
            ReplayCategory::Battlegrounds => {
                let Some(match_start_ms) = round_starts[0] else {
                    continue;
                };
                if match_start_ms < replay.start_ms.saturating_sub(MATCH_WINDOW_MS)
                    || match_start_ms > replay.start_ms.saturating_add(video_dur_ms)
                {
                    continue;
                }
                match_start_ms.saturating_sub(replay.start_ms)
            }
        };

        let coverage: Vec<RoundReplayCoverage> = m
            .rounds
            .iter()
            .zip(&round_starts)
            .map(|(r, opt_start)| match opt_start {
                Some(r_start_ms) => round_coverage_for_start(replay, *r_start_ms, r.duration_ms),
                None => RoundReplayCoverage::OutsideRecording(OutsideReason::BeforeRecording),
            })
            .collect();
        let covered_rounds = coverage
            .iter()
            .filter(|c| matches!(c, RoundReplayCoverage::Covered { .. }))
            .count();

        let spec_match = replay
            .player_spec_id
            .is_some_and(|sid| sid > 0 && m.own.id > 0 && sid == m.own.id);

        let expected_duration_s = expected_match_duration_s(m, &round_starts, &coverage, replay);
        let duration_diff_s = (replay.duration_s - expected_duration_s).abs();
        let path_key = replay.video_path.to_string_lossy().into_owned();

        let candidate = Candidate {
            replay,
            anchor_delta_ms,
            round_coverage: coverage,
            covered_rounds,
            spec_match,
            duration_diff_s,
            path_key,
        };

        let is_better = match &best {
            None => true,
            Some(cur) => {
                let cand_is_native = candidate.replay.source == ReplaySource::NemPvPCoach;
                let cur_is_native = cur.replay.source == ReplaySource::NemPvPCoach;
                // 1. Highest covered-round count (complete captures beat partial Shuffle captures)
                cur.covered_rounds
                    .cmp(&candidate.covered_rounds)
                    // 2. Native Nem-PvP-Coach beats read-only WarcraftRecorder
                    .then_with(|| (!cand_is_native).cmp(&(!cur_is_native)))
                    // 3. Spec match (true beats false)
                    .then_with(|| (!candidate.spec_match).cmp(&(!cur.spec_match)))
                    // 4. Smallest |sidecar.duration - expected_duration_s|
                    .then_with(|| candidate.duration_diff_s.total_cmp(&cur.duration_diff_s))
                    // 5. Smallest |anchor_delta_ms|
                    .then_with(|| {
                        candidate
                            .anchor_delta_ms
                            .abs()
                            .cmp(&cur.anchor_delta_ms.abs())
                    })
                    // 6. Lexicographically smallest .mp4 path
                    .then_with(|| candidate.path_key.cmp(&cur.path_key))
                    .is_lt()
            }
        };

        if is_better {
            best = Some(candidate);
        }
    }

    best.map(|c| {
        let alignment = compute_sync_alignment(c.replay, m, &c.round_coverage);
        MatchedReplay {
            replay: c.replay.clone(),
            anchor_delta_ms: c.anchor_delta_ms,
            round_coverage: c.round_coverage,
            alignment,
        }
    })
}

fn compute_sync_alignment(
    replay: &LocalReplay,
    m: &Match,
    round_coverage: &[RoundReplayCoverage],
) -> SyncAlignmentInfo {
    let effective_duration_ms = replay.effective_duration_ms();
    let sidecar_duration_ms = secs_to_ms_clamped(replay.duration_s) as u64;
    let container_duration_ms = replay.container_duration_ms;
    let duration_delta_ms = container_duration_ms.map(|c| {
        (i128::from(c) - i128::from(sidecar_duration_ms))
            .clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64
    });

    let mut round_anchor_discrepancy_ms: Option<u64> = None;
    if !replay.solo_shuffle_timeline.is_empty() {
        for cov in round_coverage {
            let RoundReplayCoverage::Covered { round_base_ms } = *cov else {
                continue;
            };
            let nearest = replay
                .solo_shuffle_timeline
                .iter()
                .map(|seg| round_base_ms.abs_diff(secs_to_ms_clamped(seg.timestamp_s)))
                .filter(|&d| d <= 30_000)
                .min();
            if let Some(d) = nearest {
                round_anchor_discrepancy_ms =
                    Some(round_anchor_discrepancy_ms.map_or(d, |cur| cur.max(d)));
            }
        }
    }

    let mut death_deltas: Vec<i64> = Vec::new();
    if !replay.deaths.is_empty() {
        for (r, cov) in m.rounds.iter().zip(round_coverage) {
            let RoundReplayCoverage::Covered { round_base_ms } = *cov else {
                continue;
            };
            let Some(death) = &r.death else {
                continue;
            };
            let log_death_ms = round_base_ms.saturating_add(i64::from(death.at_ms));
            let best_pair = replay
                .deaths
                .iter()
                .filter_map(|d| {
                    let sidecar_ms = secs_to_ms_clamped(d.timestamp_s);
                    let signed_delta = sidecar_ms.saturating_sub(log_death_ms);
                    let abs_diff = signed_delta.unsigned_abs();
                    if abs_diff > 15_000 {
                        return None;
                    }
                    let friendly_rank = match d.friendly {
                        Some(true) => 0u8,
                        None => 1,
                        Some(false) => 2,
                    };
                    let spec_rank = if r.own.id > 0 && d.spec_id == Some(r.own.id) {
                        0u8
                    } else if d.spec_id.is_none() {
                        1
                    } else {
                        2
                    };
                    Some(((friendly_rank, spec_rank, abs_diff), signed_delta))
                })
                .min_by_key(|(rank, _)| *rank);
            if let Some((_, delta)) = best_pair {
                death_deltas.push(delta);
            }
        }
    }

    let death_anchor_delta_ms = if death_deltas.is_empty() {
        None
    } else {
        death_deltas.sort_unstable();
        let mid = death_deltas.len() / 2;
        let median = if death_deltas.len() % 2 == 1 {
            death_deltas[mid]
        } else {
            let a = i128::from(death_deltas[mid - 1]);
            let b = i128::from(death_deltas[mid]);
            ((a + b) / 2) as i64
        };
        Some(median)
    };

    let is_native_frame0_qpc = replay.source == ReplaySource::NemPvPCoach
        && replay.anchor_method.as_deref() == Some(NATIVE_ANCHOR_FRAME0_QPC);
    let warning =
        if container_duration_ms.is_some_and(|c| c.saturating_add(3_000) < sidecar_duration_ms) {
            Some(SyncWarning::RecordingTruncated)
        } else if round_anchor_discrepancy_ms.is_some_and(|d| d > 5_000)
            || death_anchor_delta_ms.is_some_and(|d| d.unsigned_abs() > 5_000)
        {
            Some(SyncWarning::TimelineSkewDetected)
        } else if !is_native_frame0_qpc && duration_delta_ms.is_some_and(|d| d > 1_000) {
            Some(SyncWarning::KeyframePreRollLikely)
        } else {
            None
        };

    SyncAlignmentInfo {
        effective_duration_ms,
        sidecar_duration_ms,
        container_duration_ms,
        duration_delta_ms,
        round_anchor_discrepancy_ms,
        death_anchor_delta_ms,
        warning,
    }
}

fn expected_match_duration_s(
    m: &Match,
    round_starts: &[Option<i64>],
    coverage: &[RoundReplayCoverage],
    replay: &LocalReplay,
) -> f64 {
    if replay.category == ReplayCategory::SoloShuffle {
        let overrun = replay.overrun_s.unwrap_or(DEFAULT_OVERRUN_SECS);
        let mut first_covered: Option<i64> = None;
        let mut last_covered_end: Option<i64> = None;
        for ((r, opt_start), cov) in m.rounds.iter().zip(round_starts).zip(coverage) {
            if matches!(cov, RoundReplayCoverage::Covered { .. })
                && let Some(start_ms) = *opt_start
            {
                let end_ms = start_ms.saturating_add(i64::from(r.duration_ms));
                first_covered = Some(first_covered.map_or(start_ms, |f| f.min(start_ms)));
                last_covered_end = Some(last_covered_end.map_or(end_ms, |l| l.max(end_ms)));
            }
        }
        if let (Some(first), Some(last)) = (first_covered, last_covered_end) {
            return ((last - first).max(0) as f64) / 1_000.0 + overrun;
        }
        let mut first_any: Option<i64> = None;
        let mut last_any: Option<i64> = None;
        for (r, opt_start) in m.rounds.iter().zip(round_starts) {
            if let Some(start_ms) = *opt_start {
                let end_ms = start_ms.saturating_add(i64::from(r.duration_ms));
                first_any = Some(first_any.map_or(start_ms, |f| f.min(start_ms)));
                last_any = Some(last_any.map_or(end_ms, |l| l.max(end_ms)));
            }
        }
        if let (Some(first), Some(last)) = (first_any, last_any) {
            return ((last - first).max(0) as f64) / 1_000.0 + overrun;
        }
    }
    f64::from(m.duration_ms) / 1_000.0
}

/// Resolve a complete `MomentVideoRef` (status, exact moment video ms, watch start, actual
/// applied lead-in, and loop end) for one Mistake or inspected second against a matched Local Replay.
#[allow(clippy::too_many_arguments)]
pub fn resolve_moment_video(
    replay: &LocalReplay,
    coverage: RoundReplayCoverage,
    at_ms: u32,
    sync_offset_ms: i32,
    lead_in_secs: u8,
    apply_lead_in: bool,
    time_kind: MistakeTimeKind,
    post_roll_secs: u8,
) -> MomentVideoRef {
    let effective_duration_ms = replay.effective_duration_ms();
    let (effective_at_ms, effective_apply_lead_in) = match time_kind {
        MistakeTimeKind::RoundSpan => (0u32, false),
        MistakeTimeKind::PointInTime
        | MistakeTimeKind::DeathWindow
        | MistakeTimeKind::WindowEnd => (at_ms, apply_lead_in),
    };

    let RoundReplayCoverage::Covered { round_base_ms } = coverage else {
        let reason = match coverage {
            RoundReplayCoverage::OutsideRecording(r) => r,
            RoundReplayCoverage::Covered { .. } => unreachable!(),
        };
        return MomentVideoRef {
            status: MomentVideoStatus::RoundOutside(reason),
            time_kind,
            round_at_ms: effective_at_ms,
            exact_video_ms: None,
            watch_start_ms: 0,
            applied_lead_in_ms: 0,
            loop_end_ms: 0,
            effective_duration_ms,
        };
    };

    let effective_lead_in_secs = if !effective_apply_lead_in {
        0
    } else if time_kind == MistakeTimeKind::DeathWindow {
        lead_in_secs.clamp(5, 10)
    } else {
        lead_in_secs.min(10)
    };
    let lead_in_ms = i64::from(effective_lead_in_secs) * 1_000;
    let post_roll_ms = u64::from(post_roll_secs) * 1_000;
    let effective_dur_i64 = effective_duration_i64(replay);

    let raw_exact_ms = round_base_ms
        .saturating_add(i64::from(effective_at_ms))
        .saturating_add(i64::from(sync_offset_ms));

    let status = if raw_exact_ms < -2_000 {
        MomentVideoStatus::BeforeRecordingStart {
            shortfall_ms: raw_exact_ms.unsigned_abs(),
        }
    } else if raw_exact_ms < 0 {
        MomentVideoStatus::ClampedToStart {
            shortfall_ms: raw_exact_ms.unsigned_abs(),
        }
    } else if raw_exact_ms > effective_dur_i64.saturating_add(1_000) {
        MomentVideoStatus::AfterRecordingEnd {
            overshoot_ms: raw_exact_ms.saturating_sub(effective_dur_i64) as u64,
        }
    } else {
        MomentVideoStatus::InRecording
    };

    let exact_clamped = raw_exact_ms.clamp(0, effective_dur_i64) as u64;
    let watch_start_ms = (exact_clamped as i64).saturating_sub(lead_in_ms).max(0) as u64;
    let applied_lead_in_ms = exact_clamped.saturating_sub(watch_start_ms) as u32;
    let loop_end_ms = exact_clamped
        .saturating_add(post_roll_ms)
        .min(effective_duration_ms);

    let exact_video_ms = match status {
        MomentVideoStatus::InRecording | MomentVideoStatus::ClampedToStart { .. } => {
            Some(exact_clamped)
        }
        MomentVideoStatus::BeforeRecordingStart { .. }
        | MomentVideoStatus::AfterRecordingEnd { .. }
        | MomentVideoStatus::RoundOutside(_) => None,
    };

    MomentVideoRef {
        status,
        time_kind,
        round_at_ms: effective_at_ms,
        exact_video_ms,
        watch_start_ms,
        applied_lead_in_ms,
        loop_end_ms,
        effective_duration_ms,
    }
}

/// Forward seek: map a combat-log round moment (`at_ms`) into video playback milliseconds.
///
/// `round_base_ms` must be passed signed; only the final seek target is clamped to `[0, max_video_ms]`.
pub fn forward_seek_ms(
    round_base_ms: i64,
    at_ms: u32,
    sync_offset_ms: i32,
    lead_in_secs: u8,
    apply_lead_in: bool,
    duration_s: f64,
) -> u64 {
    let lead_in_ms = if apply_lead_in {
        i64::from(lead_in_secs.min(10)) * 1_000
    } else {
        0
    };
    let max_video_ms = video_duration_ms(duration_s);
    let raw_ms = round_base_ms
        .saturating_add(i64::from(at_ms))
        .saturating_add(i64::from(sync_offset_ms))
        .saturating_sub(lead_in_ms);
    let clamped = if max_video_ms > 0 {
        raw_ms.clamp(0, max_video_ms)
    } else {
        raw_ms.max(0)
    };
    clamped as u64
}

/// Inverse mapping: map a live video position (`video_pos_ms`) back to `(round_index, round_at_ms)`.
pub fn inverse_map_video_ms(
    replay: &LocalReplay,
    rounds: &[Round],
    video_pos_ms: i64,
    sync_offset_ms: i32,
) -> Option<(usize, u32)> {
    let eff_dur_ms = effective_duration_i64(replay);
    if eff_dur_ms > 0 && video_pos_ms > eff_dur_ms.saturating_add(ROUND_TAIL_MS) {
        return None;
    }
    let adjusted_ms = video_pos_ms.saturating_sub(i64::from(sync_offset_ms));
    let mut best: Option<(i64, usize, u32)> = None;

    for (ri, round) in rounds.iter().enumerate() {
        let RoundReplayCoverage::Covered { round_base_ms } = round_coverage(replay, round) else {
            continue;
        };
        let lower = round_base_ms.max(0);
        let upper = round_base_ms
            .saturating_add(i64::from(round.duration_ms))
            .saturating_add(ROUND_TAIL_MS);
        if adjusted_ms >= lower && adjusted_ms <= upper {
            let round_at_ms = adjusted_ms
                .saturating_sub(round_base_ms)
                .clamp(0, i64::from(round.duration_ms)) as u32;
            if best.is_none_or(|(best_base, _, _)| round_base_ms > best_base) {
                best = Some((round_base_ms, ri, round_at_ms));
            }
        }
    }

    best.map(|(_, ri, at_ms)| (ri, at_ms))
}
