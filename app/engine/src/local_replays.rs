//! Clean-room read-only local WarcraftRecorder replay sidecar scanner, deterministic
//! match linker, round coverage classifier, and forward/inverse seek math (`ADR-0004`).
//!
//! Strictly read-only: never creates, edits, moves, or deletes any file in WarcraftRecorder
//! directories, and never reads or persists any cloud credentials or settings.

use crate::{Bracket, Match, Round};
use std::{
    collections::HashMap,
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
};

/// Maximum number of directory entries inspected in a flat Replay Folder scan.
pub const MAX_SCAN_ENTRIES: usize = 5_000;
/// Maximum allowed `.json` Replay Sidecar file size in bytes (2 MiB).
pub const MAX_SIDECAR_BYTES: u64 = 2 * 1024 * 1024;
/// Maximum timestamp drift (ms) allowed between combat-log start and sidecar anchor.
pub const MATCH_WINDOW_MS: i64 = 15_000;
/// Boundary slack (ms) when checking whether a round falls inside a recording's duration.
pub const COVERAGE_SLACK_MS: i64 = 15_000;
/// Overrun tail (ms) tolerated after a round's recorded duration during inverse playhead mapping.
pub const ROUND_TAIL_MS: i64 = 3_000;
/// Default WarcraftRecorder overrun seconds when omitted from a sidecar.
pub const DEFAULT_OVERRUN_SECS: f64 = 3.0;

/// Supported Retail PvP recording categories parsed from WarcraftRecorder Replay Sidecars.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReplayCategory {
    Arena2v2,
    Arena3v3,
    Skirmish,
    SoloShuffle,
    Battlegrounds,
}

impl ReplayCategory {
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

/// Indexed local `.mp4` + sibling `.json` Replay Sidecar pair.
#[derive(Clone, Debug, PartialEq)]
pub struct LocalReplay {
    pub video_path: PathBuf,
    pub sidecar_path: PathBuf,
    /// ASCII-lowercased `.mp4` filename stem without extension (matches `Settings.replay_offsets`).
    pub stem_key: String,
    pub category: ReplayCategory,
    /// UTC epoch milliseconds from sidecar `start`.
    pub start_ms: i64,
    /// Recorded video duration in seconds.
    pub duration_s: f64,
    /// Optional overrun seconds from sidecar `overrun` (defaults to `3.0` when absent).
    pub overrun_s: Option<f64>,
    pub zone_id: Option<u32>,
    pub zone_name: Option<String>,
    pub player_spec_id: Option<u32>,
    pub solo_shuffle_timeline: Vec<ReplayTimelineSegment>,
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

/// Coverage classification for one combat-log Round against a matched Local Replay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoundReplayCoverage {
    /// Round falls within the recording's window. `round_base_ms` is signed (`r_start_ms - sidecar.start`).
    Covered { round_base_ms: i64 },
    /// Round wall-clock start lies outside `[sidecar.start - 15s, sidecar.start + duration + 15s]`.
    OutsideRecording,
}

/// Deterministic link between a combat-log Match and one Local Replay.
#[derive(Clone, Debug, PartialEq)]
pub struct MatchedReplay {
    pub replay: LocalReplay,
    pub anchor_delta_ms: i64,
    pub round_coverage: Vec<RoundReplayCoverage>,
}

/// Compute the canonical ASCII-lowercased filename stem key (without extension) for a replay path.
pub fn stem_key_from_path(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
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

        match classify_sidecar_value(&value, video_path, json_path) {
            SidecarOutcome::Indexed(replay) => {
                diagnostics.indexed += 1;
                replays.push(replay);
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

enum SidecarOutcome {
    Indexed(LocalReplay),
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
) -> SidecarOutcome {
    let Some(obj) = value.as_object() else {
        return SidecarOutcome::SkippedInvalid;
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

    let stem_key = stem_key_from_path(&video_path);
    SidecarOutcome::Indexed(LocalReplay {
        video_path,
        sidecar_path,
        stem_key,
        category,
        start_ms,
        duration_s,
        overrun_s,
        zone_id,
        zone_name,
        player_spec_id,
        solo_shuffle_timeline,
    })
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
        return RoundReplayCoverage::OutsideRecording;
    };
    round_coverage_for_start(replay, r_start_ms)
}

fn round_coverage_for_start(replay: &LocalReplay, r_start_ms: i64) -> RoundReplayCoverage {
    let delta_ms = r_start_ms.saturating_sub(replay.start_ms);
    let video_dur_ms = video_duration_ms(replay.duration_s);
    if delta_ms >= -COVERAGE_SLACK_MS && delta_ms <= video_dur_ms.saturating_add(COVERAGE_SLACK_MS)
    {
        RoundReplayCoverage::Covered {
            round_base_ms: delta_ms,
        }
    } else {
        RoundReplayCoverage::OutsideRecording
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

        let video_dur_ms = video_duration_ms(replay.duration_s);
        let anchor_delta_ms = match replay.category {
            ReplayCategory::Arena2v2 | ReplayCategory::Arena3v3 | ReplayCategory::Skirmish => {
                let Some(match_start_ms) = round_starts[0] else {
                    continue;
                };
                let delta = match_start_ms.saturating_sub(replay.start_ms);
                if delta.saturating_abs() > MATCH_WINDOW_MS {
                    continue;
                }
                delta
            }
            ReplayCategory::SoloShuffle => {
                let mut anchors = Vec::with_capacity(1 + replay.solo_shuffle_timeline.len());
                anchors.push(replay.start_ms);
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

        let coverage: Vec<RoundReplayCoverage> = round_starts
            .iter()
            .map(|opt_start| match opt_start {
                Some(r_start_ms) => round_coverage_for_start(replay, *r_start_ms),
                None => RoundReplayCoverage::OutsideRecording,
            })
            .collect();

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
            spec_match,
            duration_diff_s,
            path_key,
        };

        let is_better = match &best {
            None => true,
            Some(cur) => {
                // 1. Spec match (true beats false)
                (!candidate.spec_match,)
                    .cmp(&(!cur.spec_match,))
                    // 2. Smallest |sidecar.duration - expected_duration_s|
                    .then_with(|| candidate.duration_diff_s.total_cmp(&cur.duration_diff_s))
                    // 3. Smallest |anchor_delta_ms|
                    .then_with(|| {
                        candidate
                            .anchor_delta_ms
                            .abs()
                            .cmp(&cur.anchor_delta_ms.abs())
                    })
                    // 4. Lexicographically smallest .mp4 path
                    .then_with(|| candidate.path_key.cmp(&cur.path_key))
                    .is_lt()
            }
        };

        if is_better {
            best = Some(candidate);
        }
    }

    best.map(|c| MatchedReplay {
        replay: c.replay.clone(),
        anchor_delta_ms: c.anchor_delta_ms,
        round_coverage: c.round_coverage,
    })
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
