//! Round replay snapshots and validated match-slice extraction sharing `engine::parse`
//! internals (zero-copy CSV slicing, ownership checks, timestamps, `Segment` rules,
//! and `BTreeSet` aura membership).
use crate::{
    Cooldown, Match, Outcome, Round, Spec, classes,
    parse::{self, GuidInterner, Segment, UnitId},
};
use std::{
    collections::HashMap,
    fmt,
    fs::{self, File},
    io::{self, BufRead, BufReader, Cursor, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

/// Casts this far around the selected moment are listed.
pub const AROUND_MS: u32 = 3000;
/// Upper bound for a single round or match slice. A larger range means the file changed.
pub const MAX_SLICE_BYTES: u64 = 256 << 20;
/// Allowed server/client rounding skew (seconds) on Shuffle `ARENA_MATCH_END` `duration_sec`.
const SHUFFLE_DURATION_SKEW_SEC: u32 = 2;
/// Allowed non-monotonic tail timestamp jitter (ms) on the final line of a round slice.
const TAIL_TIMESTAMP_JITTER_MS: u32 = 100;

/// Errors returned by replay snapshot loading and match-slice extraction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplayError {
    MissingSnapshot {
        path: PathBuf,
    },
    FileNotFound {
        path: PathBuf,
    },
    OffsetOutOfRange {
        path: PathBuf,
        start: u64,
        end: u64,
        file_len: u64,
    },
    ValidationMismatch {
        path: PathBuf,
        reason: String,
    },
    Io {
        path: PathBuf,
        message: String,
    },
}

fn display_filename(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| path.display().to_string())
}

impl fmt::Display for ReplayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingSnapshot { path } => write!(
                f,
                "No snapshot: the combat log for this round was deleted, moved or replaced. Your findings are saved. Put {} back in {} to see it.",
                path.file_name().unwrap_or_default().to_string_lossy(),
                path.parent().unwrap_or(path).display()
            ),
            Self::FileNotFound { path } => {
                let name = display_filename(path);
                if name.is_empty() {
                    write!(f, "original WoW combat log file was moved or deleted.")
                } else {
                    write!(
                        f,
                        "original WoW combat log file '{name}' was moved or deleted."
                    )
                }
            }
            Self::OffsetOutOfRange {
                path,
                start,
                end,
                file_len,
            } => write!(
                f,
                "recorded slice ({start}..{end}) is out of range for '{}' (size {file_len} bytes).",
                display_filename(path)
            ),
            Self::ValidationMismatch { path, reason } => write!(
                f,
                "combat log slice in '{}' failed validation ({reason}).",
                display_filename(path)
            ),
            Self::Io { path, message } => {
                write!(f, "could not read '{}': {message}", display_filename(path))
            }
        }
    }
}

impl std::error::Error for ReplayError {}

#[derive(Debug)]
struct Aura {
    on: usize,
    id: u32,
    name: String,
    from: u32,
    to: Option<u32>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Verb {
    Started,
    Finished,
    Cast,
    Kicked,
    Landed,
}

#[derive(Debug)]
struct SnapshotEvent {
    at: u32,
    who: usize,
    target: Option<usize>,
    verb: Verb,
    id: u32,
    spell: String,
}

#[derive(Debug)]
struct SnapshotPlayer {
    spec: Spec,
    team: u32,
}

/// One round's parsed log lines, ready to be queried at any millisecond offset.
#[derive(Default, Debug)]
pub struct RoundSnapshot {
    players: Vec<SnapshotPlayer>,
    me: Option<usize>,
    /// Per-player `(at_ms, health_ratio)` sorted chronologically for O(log H) lookup.
    health: Vec<Vec<(u32, f32)>>,
    deaths: Vec<(u32, usize)>,
    auras: Vec<Aura>,
    events: Vec<SnapshotEvent>,
    /// Owned pet/guardian `SPELL_CAST_SUCCESS` `(at_ms, owner_player_idx, spell_id)`.
    pet_casts: Vec<(u32, usize, u32)>,
}

pub struct Unit {
    pub spec: Spec,
    pub you: bool,
    pub ally: bool,
    /// 0.0 to 1.0, from the last advanced-logging sample before the moment.
    pub health: Option<f32>,
    pub dead: bool,
    /// Crowd control or immunity `(name, remaining_ms, is_immunity)`.
    pub aura: Option<(String, Option<u32>, bool)>,
}

pub struct Row {
    /// Milliseconds relative to the selected moment.
    pub offset: i64,
    pub who: Spec,
    pub you: bool,
    pub ally: bool,
    /// True when the same spec appears on both teams in this round.
    pub mirror: bool,
    pub verb: Verb,
    pub spell: String,
    pub id: u32,
    /// Target `(spec, ally, is_you)`.
    pub target: Option<(Spec, bool, bool)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Readiness {
    Ready,
    /// Milliseconds left, by the base cooldown.
    Wait(u32),
}

/// Compute serial-recharge readiness at `at_ms` from deduplicated cast timestamps.
/// Delegates to `engine::cooldown::CooldownTimeline`.
pub fn readiness_from_times(at_ms: u32, times: &[u32], cd_ms: u32, charges: u32) -> Readiness {
    crate::cooldown::CooldownTimeline::from_uses(cd_ms, charges, times).readiness_at(at_ms)
}

impl RoundSnapshot {
    /// Open and parse the saved combat-log byte slice for `round`.
    pub fn open(round: &Round) -> std::result::Result<Self, ReplayError> {
        Self::open_slice(
            &round.replay.file,
            round.replay.start,
            round.replay.end,
            &round.date,
        )
    }

    /// Open and parse a round slice directly from `(path, start, end, date)`.
    pub fn open_slice(
        path: &Path,
        start: u64,
        end: u64,
        date: &str,
    ) -> std::result::Result<Self, ReplayError> {
        let missing = || ReplayError::MissingSnapshot {
            path: path.to_path_buf(),
        };
        if end <= start || end - start > MAX_SLICE_BYTES {
            return Err(missing());
        }
        let mut file = File::open(path).map_err(|_| missing())?;
        file.seek(SeekFrom::Start(start)).map_err(|_| missing())?;
        let mut bytes = Vec::with_capacity((end - start).min(1 << 20) as usize);
        file.take(end - start)
            .read_to_end(&mut bytes)
            .map_err(|_| missing())?;
        let first_end = bytes
            .iter()
            .position(|&b| b == b'\n')
            .unwrap_or(bytes.len());
        let first = String::from_utf8_lossy(&bytes[..first_end]);
        if !first.contains("ARENA_MATCH_START") || !first.starts_with(date) {
            return Err(missing());
        }
        Self::from_reader(Cursor::new(bytes)).map_err(|_| missing())
    }

    /// Parse a round snapshot from any buffered reader using `engine::parse` internals.
    pub fn from_reader<R: BufRead>(mut reader: R) -> io::Result<Self> {
        let mut snap = Self::default();
        let mut guids = GuidInterner::default();
        let mut player_idx: HashMap<UnitId, usize> = HashMap::new();
        let mut owners: HashMap<UnitId, usize> = HashMap::new();
        let mut casting: HashMap<(usize, u32), ()> = HashMap::new();
        let mut open: HashMap<(usize, u32), usize> = HashMap::new();
        let mut zero = None::<i64>;
        let mut line_buf = Vec::with_capacity(512);
        let mut ranges: Vec<(usize, usize)> = Vec::with_capacity(48);

        loop {
            line_buf.clear();
            let n = reader.read_until(b'\n', &mut line_buf)?;
            if n == 0 {
                break;
            }
            let text = String::from_utf8_lossy(&line_buf);
            let line = text.trim_end_matches(['\r', '\n']);
            let Some((date, body)) = line.split_once("  ") else {
                continue;
            };
            let Some(ts) = parse::stamp(date) else {
                continue;
            };
            let zero = *zero.get_or_insert(ts);
            let Ok(at) = u32::try_from(ts.saturating_sub(zero)) else {
                continue;
            };
            parse::split_csv_ranges(body, &mut ranges, usize::MAX);
            let get = |i: usize| -> &str { ranges.get(i).map_or("", |&(s, e)| &body[s..e]) };
            let kind = get(0);
            if kind == "COMBATANT_INFO" {
                if let (Ok(team), Ok(spec_id)) = (get(2).parse::<u32>(), get(25).parse::<u32>()) {
                    let uid = guids.intern(get(1));
                    player_idx.entry(uid).or_insert_with(|| {
                        snap.players.push(SnapshotPlayer {
                            spec: classes::spec(spec_id),
                            team,
                        });
                        snap.health.push(Vec::new());
                        snap.players.len() - 1
                    });
                }
                continue;
            }
            if ranges.len() < 10 {
                continue;
            }
            let src_guid = get(1);
            let dst_guid = get(5);
            let src_uid = guids.get(src_guid);
            let dst_uid = guids.get(dst_guid);
            let src = src_uid.and_then(|u| player_idx.get(&u).copied());
            let dst = dst_uid.and_then(|u| player_idx.get(&u).copied());
            if src.is_some() && parse::owned(get(3)) {
                snap.me = src;
            }
            if dst.is_some() && parse::owned(get(7)) {
                snap.me = dst;
            }
            if kind == "SPELL_SUMMON"
                && let Some(owner_idx) = src
                && !dst_guid.is_empty()
            {
                let pet_uid = guids.intern(dst_guid);
                if pet_uid != parse::NO_UNIT {
                    owners.insert(pet_uid, owner_idx);
                }
            }
            let base = if kind.starts_with("SWING") { 9 } else { 12 };
            if ranges.len() >= base + 17 {
                let adv_unit = get(base);
                if (adv_unit.starts_with("Creature-") || adv_unit.starts_with("Pet-"))
                    && let Some(owner_uid) = guids.get(get(base + 1))
                    && let Some(&owner_idx) = player_idx.get(&owner_uid)
                {
                    let pet_uid = guids.intern(adv_unit);
                    owners.insert(pet_uid, owner_idx);
                }
                if let Some(adv_uid) = guids.get(adv_unit)
                    && let Some(&who) = player_idx.get(&adv_uid)
                    && let (Ok(cur), Ok(max)) =
                        (get(base + 2).parse::<f64>(), get(base + 3).parse::<f64>())
                    && max > 0.0
                {
                    snap.health[who].push((at, (cur / max).clamp(0.0, 1.0) as f32));
                }
            }
            if kind == "UNIT_DIED" && get(9) == "0" {
                if let Some(who) = dst {
                    snap.deaths.push((at, who));
                }
                continue;
            }
            let id: u32 = get(9).parse().unwrap_or(0);
            let name = || get(10).trim_matches('"').to_string();
            let is_ctrl = classes::is_control_aura(id);
            let tracked = is_ctrl || classes::is_immune_aura(id);
            match kind {
                "SPELL_AURA_APPLIED" | "SPELL_AURA_REFRESH" if tracked => {
                    let Some(on) = dst else { continue };
                    if let Some(i) = open.get(&(on, id)) {
                        snap.auras[*i].to = Some(at);
                    }
                    open.insert((on, id), snap.auras.len());
                    snap.auras.push(Aura {
                        on,
                        id,
                        name: name(),
                        from: at,
                        to: None,
                    });
                    if kind == "SPELL_AURA_APPLIED"
                        && is_ctrl
                        && let Some(who) = src
                    {
                        snap.events.push(SnapshotEvent {
                            at,
                            who,
                            target: dst,
                            verb: Verb::Landed,
                            id,
                            spell: name(),
                        });
                    }
                }
                "SPELL_AURA_REMOVED" | "SPELL_AURA_BROKEN" | "SPELL_AURA_BROKEN_SPELL"
                    if tracked =>
                {
                    if let Some(on) = dst
                        && let Some(i) = open.remove(&(on, id))
                    {
                        snap.auras[i].to = Some(at);
                    }
                }
                "SPELL_CAST_START" | "SPELL_CAST_SUCCESS" => {
                    if let Some(who) = src {
                        let verb = if kind == "SPELL_CAST_START" {
                            casting.insert((who, id), ());
                            Verb::Started
                        } else if casting.remove(&(who, id)).is_some() {
                            Verb::Finished
                        } else {
                            Verb::Cast
                        };
                        snap.events.push(SnapshotEvent {
                            at,
                            who,
                            target: dst.filter(|d| *d != who),
                            verb,
                            id,
                            spell: name(),
                        });
                    } else if kind == "SPELL_CAST_SUCCESS"
                        && let Some(pet_uid) = src_uid
                        && let Some(&owner_idx) = owners.get(&pet_uid)
                    {
                        snap.pet_casts.push((at, owner_idx, id));
                    }
                }
                "SPELL_INTERRUPT" => {
                    let Some(who) = src else { continue };
                    snap.events.push(SnapshotEvent {
                        at,
                        who,
                        target: dst,
                        verb: Verb::Kicked,
                        id,
                        spell: get(13).trim_matches('"').to_string(),
                    });
                }
                _ => {}
            }
        }
        for samples in &mut snap.health {
            if !samples.is_sorted_by_key(|&(ts, _)| ts) {
                samples.sort_by_key(|&(ts, _)| ts);
            }
        }
        Ok(snap)
    }

    fn my_team(&self) -> u32 {
        self.me.map_or(0, |i| self.players[i].team)
    }

    /// Owner HP trajectory `(at_ms, ratio)` (`0.0..=1.0`) for legacy `timeline: None` fallback.
    pub fn owner_hp_curve(&self) -> Option<&[(u32, f32)]> {
        let idx = self.me?;
        let series = self.health.get(idx)?;
        (!series.is_empty()).then_some(series.as_slice())
    }

    /// All players, the owner's team first and the owner at its head.
    pub fn units(&self, at_ms: u32) -> Vec<Unit> {
        let team = self.my_team();
        let mut order: Vec<usize> = (0..self.players.len()).collect();
        order.sort_by_key(|&i| (self.players[i].team != team, Some(i) != self.me, i));
        order
            .into_iter()
            .map(|i| {
                let dead = self.deaths.iter().any(|&(t, who)| who == i && t <= at_ms);
                let health = self.health.get(i).and_then(|samples| {
                    let idx = samples.partition_point(|&(t, _)| t <= at_ms);
                    idx.checked_sub(1).map(|j| samples[j].1)
                });
                let active = self
                    .auras
                    .iter()
                    .filter(|a| a.on == i && a.from <= at_ms && a.to.is_none_or(|to| to > at_ms));
                let aura = active
                    .max_by_key(|a| {
                        (
                            classes::is_control_aura(a.id),
                            a.to.unwrap_or(u32::MAX).saturating_sub(at_ms),
                        )
                    })
                    .map(|a| {
                        (
                            a.name.clone(),
                            a.to.map(|to| to - at_ms),
                            classes::is_immune_aura(a.id) && !classes::is_control_aura(a.id),
                        )
                    });
                Unit {
                    spec: self.players[i].spec.clone(),
                    you: Some(i) == self.me,
                    ally: self.players[i].team == team,
                    health: if dead { Some(0.0) } else { health },
                    dead,
                    aura: if dead { None } else { aura },
                }
            })
            .collect()
    }

    /// Up to `max` casts around `at_ms`, prioritizing causal/focused spells and
    /// casts immediately adjacent to `at_ms`, returning `(rows, total_near)`.
    pub fn casts_around(
        &self,
        at_ms: u32,
        max: usize,
        focus_spell: Option<&str>,
        focus_text: Option<&str>,
    ) -> (Vec<Row>, usize) {
        let mut near: Vec<&SnapshotEvent> = self
            .events
            .iter()
            .filter(|e| e.at.abs_diff(at_ms) <= AROUND_MS)
            .collect();
        let total_near = near.len();
        let rank = |e: &SnapshotEvent| {
            let dist = e.at.abs_diff(at_ms);
            let is_focus_own =
                Some(e.who) == self.me && focus_spell.is_some_and(|s| s == e.spell) && dist <= 250;
            let is_focus_mentioned = !e.spell.is_empty()
                && focus_text.is_some_and(|t| t.contains(e.spell.as_str()))
                && dist <= 1500;
            let is_kick_here = e.verb == Verb::Kicked && dist <= 500;
            if is_focus_own || is_focus_mentioned || is_kick_here {
                0
            } else if dist <= 600
                && (Some(e.who) == self.me
                    || matches!(
                        e.verb,
                        Verb::Started | Verb::Finished | Verb::Landed | Verb::Kicked
                    ))
            {
                1
            } else if (Some(e.who) == self.me && e.verb != Verb::Landed) || e.verb == Verb::Kicked {
                2
            } else if e.verb == Verb::Landed {
                3
            } else if matches!(e.verb, Verb::Started | Verb::Finished) {
                4
            } else {
                5
            }
        };
        near.sort_by_key(|e| (rank(e), e.at.abs_diff(at_ms)));
        near.truncate(max);
        near.sort_by_key(|e| {
            let tie = if e.at <= at_ms {
                usize::MAX - rank(e)
            } else {
                rank(e)
            };
            (e.at, tie)
        });
        let team = self.my_team();
        let is_mirror = |who: usize| {
            let p = &self.players[who];
            p.spec.id != 0
                && self
                    .players
                    .iter()
                    .any(|o| o.team != p.team && o.spec.id == p.spec.id)
        };
        let rows = near
            .into_iter()
            .map(|e| Row {
                offset: i64::from(e.at) - i64::from(at_ms),
                who: self.players[e.who].spec.clone(),
                you: Some(e.who) == self.me,
                ally: self.players[e.who].team == team,
                mirror: is_mirror(e.who),
                verb: e.verb,
                spell: e.spell.clone(),
                id: e.id,
                target: e.target.map(|i| {
                    (
                        self.players[i].spec.clone(),
                        self.players[i].team == team,
                        Some(i) == self.me,
                    )
                }),
            })
            .collect();
        (rows, total_near)
    }

    /// Readiness for a `Cooldown` at `at_ms`: uses the engine's persisted deduplicated
    /// `cast_times` when available, falling back to alias- and pet-aware timeline scan
    /// for older serialized rows.
    pub fn cooldown_readiness(&self, at_ms: u32, c: &Cooldown) -> Readiness {
        if !c.cast_times.is_empty() {
            return readiness_from_times(at_ms, &c.cast_times, c.cd_ms, c.charges);
        }
        if c.uses == 0 {
            return Readiness::Ready;
        }
        self.readiness(at_ms, c.id, c.cd_ms, c.charges)
    }

    /// The owner's ability readiness at `at_ms` by base cooldown and charges (alias- and pet-aware).
    pub fn readiness(&self, at_ms: u32, id: u32, cd_ms: u32, charges: u32) -> Readiness {
        let (cast_ids, include_pet) = crate::spell_cast_matcher(id);
        let mut raw_times: Vec<u32> = self
            .events
            .iter()
            .filter(|e| {
                Some(e.who) == self.me
                    && e.at <= at_ms
                    && cast_ids.contains(&e.id)
                    && matches!(e.verb, Verb::Cast | Verb::Finished)
            })
            .map(|e| e.at)
            .collect();
        if include_pet {
            for &(t, owner, spell_id) in &self.pet_casts {
                if Some(owner) == self.me && t <= at_ms && cast_ids.contains(&spell_id) {
                    raw_times.push(t);
                }
            }
        }
        raw_times.sort_unstable();
        let mut times: Vec<u32> = Vec::with_capacity(raw_times.len());
        let dedup = include_pet || cast_ids.len() > 1;
        for t in raw_times {
            if dedup
                && times
                    .last()
                    .is_some_and(|&prev| t.saturating_sub(prev) <= 250)
            {
                continue;
            }
            times.push(t);
        }
        readiness_from_times(at_ms, &times, cd_ms, charges)
    }

    pub fn is_empty(&self) -> bool {
        self.players.is_empty()
    }
}

// ---------------------------------------------------------------------------
// Match-slice quick verification and validated extraction (sharing `parse::Segment`)
// ---------------------------------------------------------------------------

fn file_len(path: &Path) -> Option<u64> {
    fs::metadata(path)
        .ok()
        .filter(|md| md.is_file())
        .map(|md| md.len())
}

fn validate_round_start_line(line: &str, r: &Round) -> Option<i64> {
    let (date, body) = line.trim_end().split_once("  ")?;
    if date != r.date {
        return None;
    }
    let start_ms = parse::stamp(date)?;
    let (map_id, bracket) = parse::parse_start_fields(body)?;
    if map_id != r.map_id || bracket != r.bracket {
        return None;
    }
    Some(start_ms)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ArenaMatchEnd {
    winner: u32,
    duration_sec: Option<u32>,
    mmr: Option<[u32; 2]>,
}

/// Parse `ARENA_MATCH_END` aligned with `parse.rs`: accepts 3..=5 fields, validates winner
/// (`0 | 1 | 255`), allows signed/zero MMR (storing `Some([a, b])` only when both `> 0`), and
/// rejects garbage tokens or trailing extra commas.
fn parse_arena_match_end(body: &str) -> Option<ArenaMatchEnd> {
    let mut f = body.split(',');
    if f.next()? != "ARENA_MATCH_END" {
        return None;
    }
    let winner: u32 = f.next()?.parse().ok()?;
    if !matches!(winner, 0 | 1 | 255) {
        return None;
    }
    let dur_str = f.next()?;
    let duration_sec = if dur_str.is_empty() {
        None
    } else {
        let d: u32 = dur_str.parse().ok()?;
        d.checked_mul(1000)?;
        Some(d)
    };
    let mmr0_raw = f.next();
    let mmr1_raw = f.next();
    if f.next().is_some() {
        return None;
    }
    let parse_mmr = |opt: Option<&str>| -> Option<Option<u32>> {
        match opt {
            None => Some(None),
            Some(s) => {
                let v: i64 = s.parse().ok()?;
                if v > 0 {
                    Some(u32::try_from(v).ok())
                } else {
                    Some(None)
                }
            }
        }
    };
    let mmr = match (parse_mmr(mmr0_raw)?, parse_mmr(mmr1_raw)?) {
        (Some(a), Some(b)) => Some([a, b]),
        _ => None,
    };
    Some(ArenaMatchEnd {
        winner,
        duration_sec,
        mmr,
    })
}

fn is_boundary_event_line(line: &str) -> bool {
    line.trim_end()
        .split_once("  ")
        .and_then(|(_, body)| body.split(',').next())
        .is_some_and(|kind| {
            matches!(
                kind,
                "ARENA_MATCH_START" | "ARENA_MATCH_END" | "ZONE_CHANGE" | "COMBAT_LOG_VERSION"
            )
        })
}

fn is_start_on_line_boundary(file: &mut File, start: u64) -> bool {
    if start == 0 {
        return true;
    }
    if file.seek(SeekFrom::Start(start - 1)).is_err() {
        return false;
    }
    let mut prev = [0u8; 1];
    file.read_exact(&mut prev).is_ok() && prev[0] == b'\n'
}

fn read_last_line_bounded(file: &mut File, start: u64, end: u64) -> Option<String> {
    const MAX_TAIL: u64 = 64 * 1024;
    if end <= start {
        return None;
    }
    let window_start = start.max(end.saturating_sub(MAX_TAIL));
    let len = (end - window_start) as usize;
    file.seek(SeekFrom::Start(window_start)).ok()?;
    let mut buf = vec![0u8; len];
    file.read_exact(&mut buf).ok()?;
    if !buf.ends_with(b"\n") {
        return None;
    }
    let body = &buf[..buf.len() - 1];
    let line_start = match body.iter().rposition(|&b| b == b'\n') {
        Some(pos) => pos + 1,
        None if window_start == start => 0,
        None => return None,
    };
    String::from_utf8(buf[line_start..].to_vec()).ok()
}

fn verify_round_boundaries_at(
    path: &Path,
    start: u64,
    end: u64,
    r: &Round,
) -> std::result::Result<(), ReplayError> {
    const MAX_HEAD: u64 = 64 * 1024;
    if path.as_os_str().is_empty() {
        return Err(ReplayError::FileNotFound {
            path: path.to_path_buf(),
        });
    }
    let Some(len) = file_len(path) else {
        return Err(ReplayError::FileNotFound {
            path: path.to_path_buf(),
        });
    };
    if end <= start || end - start > MAX_SLICE_BYTES || end > len {
        return Err(ReplayError::OffsetOutOfRange {
            path: path.to_path_buf(),
            start,
            end,
            file_len: len,
        });
    }
    let mut file = File::open(path).map_err(|e| {
        if e.kind() == io::ErrorKind::NotFound {
            ReplayError::FileNotFound {
                path: path.to_path_buf(),
            }
        } else {
            ReplayError::Io {
                path: path.to_path_buf(),
                message: e.to_string(),
            }
        }
    })?;
    let mismatch = |reason: &str| ReplayError::ValidationMismatch {
        path: path.to_path_buf(),
        reason: reason.to_string(),
    };
    if !is_start_on_line_boundary(&mut file, start) {
        return Err(mismatch("slice start is not on a line boundary"));
    }
    file.seek(SeekFrom::Start(start))
        .map_err(|e| ReplayError::Io {
            path: path.to_path_buf(),
            message: e.to_string(),
        })?;
    let head_cap = (end - start).min(MAX_HEAD);
    let mut reader = BufReader::new((&mut file).take(head_cap));
    let mut first_buf = Vec::new();
    let first_n = reader
        .read_until(b'\n', &mut first_buf)
        .map_err(|e| ReplayError::Io {
            path: path.to_path_buf(),
            message: e.to_string(),
        })?;
    if first_n == 0 || !first_buf.ends_with(b"\n") {
        return Err(mismatch("start line is truncated"));
    }
    let first_line =
        std::str::from_utf8(&first_buf).map_err(|_| mismatch("start line is not valid UTF-8"))?;
    let Some(start_ms) = validate_round_start_line(first_line, r) else {
        return Err(mismatch("ARENA_MATCH_START header does not match round"));
    };

    let single_line = start + first_n as u64 == end;
    let last_line = if single_line {
        first_line.to_string()
    } else {
        read_last_line_bounded(&mut file, start, end)
            .ok_or_else(|| mismatch("trailing line is truncated or missing newline"))?
    };
    let Some((date, body)) = last_line.trim_end().split_once("  ") else {
        return Err(mismatch("trailing line is missing timestamp separator"));
    };
    let Some(end_ms) = parse::stamp(date) else {
        return Err(mismatch("trailing line has invalid timestamp"));
    };
    let Some(elapsed_ms) = end_ms
        .checked_sub(start_ms)
        .and_then(|d| u32::try_from(d).ok())
    else {
        return Err(mismatch("trailing timestamp precedes round start"));
    };

    let shuffle = r.bracket.is_shuffle();
    if r.has_end {
        let Some(end_info) = parse_arena_match_end(body) else {
            return Err(mismatch("malformed ARENA_MATCH_END line"));
        };
        if shuffle {
            let dur_ok = end_info.duration_sec.is_none_or(|sec| {
                sec.saturating_add(SHUFFLE_DURATION_SKEW_SEC) >= r.duration_ms / 1000
            });
            if elapsed_ms.saturating_add(TAIL_TIMESTAMP_JITTER_MS) < r.duration_ms || !dur_ok {
                return Err(mismatch("Shuffle ARENA_MATCH_END duration mismatch"));
            }
            return Ok(());
        }
        let expected_ms = end_info
            .duration_sec
            .and_then(|d| d.checked_mul(1000))
            .unwrap_or(elapsed_ms);
        if expected_ms.abs_diff(r.duration_ms) > TAIL_TIMESTAMP_JITTER_MS {
            return Err(mismatch("ARENA_MATCH_END duration mismatch"));
        }
        if let Some([a, b]) = r.team_mmr {
            let mmr_matches = end_info
                .mmr
                .is_some_and(|[m0, m1]| (m0 == a && m1 == b) || (m0 == b && m1 == a));
            if !mmr_matches {
                return Err(mismatch("ARENA_MATCH_END MMR mismatch"));
            }
        }
        Ok(())
    } else if single_line {
        if r.duration_ms == 0 {
            Ok(())
        } else {
            Err(mismatch("single-line slice has non-zero duration"))
        }
    } else if is_boundary_event_line(&last_line) {
        Err(mismatch("slice ends on unexpected boundary event"))
    } else if shuffle {
        if elapsed_ms.saturating_add(TAIL_TIMESTAMP_JITTER_MS) >= r.duration_ms
            && (r.complete || elapsed_ms.abs_diff(r.duration_ms) <= TAIL_TIMESTAMP_JITTER_MS)
        {
            Ok(())
        } else {
            Err(mismatch(
                "Shuffle tail timestamp does not match round duration",
            ))
        }
    } else if elapsed_ms.abs_diff(r.duration_ms) <= TAIL_TIMESTAMP_JITTER_MS {
        Ok(())
    } else {
        Err(mismatch("tail timestamp does not match round duration"))
    }
}

/// Scan a candidate combat log file for a round matching `r.date`, `r.map_id`, and `r.bracket`,
/// returning its half-open byte range `(start, end)` if found and boundary-valid.
fn scan_file_for_round(path: &Path, r: &Round) -> Option<(u64, u64)> {
    let file = File::open(path).ok()?;
    let mut reader = BufReader::with_capacity(128 * 1024, file);
    let mut buf = Vec::with_capacity(512);
    let mut offset = 0u64;
    let mut found_start: Option<u64> = None;
    let mut found_end: Option<u64> = None;

    loop {
        buf.clear();
        let n = reader.read_until(b'\n', &mut buf).ok()?;
        if n == 0 {
            if found_start.is_some() {
                found_end = Some(offset);
            }
            break;
        }
        let line_begin = offset;
        offset += n as u64;
        let Ok(line) = std::str::from_utf8(&buf) else {
            continue;
        };
        if let Some(start) = found_start {
            if offset.saturating_sub(start) > MAX_SLICE_BYTES {
                return None;
            }
            let kind = line
                .trim_end()
                .split_once("  ")
                .and_then(|(_, body)| body.split(',').next())
                .unwrap_or("");
            if kind == "ARENA_MATCH_END" {
                found_end = Some(if r.has_end { offset } else { line_begin });
                break;
            }
            if matches!(
                kind,
                "ARENA_MATCH_START" | "ZONE_CHANGE" | "COMBAT_LOG_VERSION"
            ) {
                found_end = Some(line_begin);
                break;
            }
        } else if line.contains("ARENA_MATCH_START") && validate_round_start_line(line, r).is_some()
        {
            found_start = Some(line_begin);
        }
    }

    let (start, end) = (found_start?, found_end?);
    if end <= start || end - start > MAX_SLICE_BYTES {
        return None;
    }
    verify_round_boundaries_at(path, start, end, r)
        .ok()
        .map(|()| (start, end))
}

fn fallback_candidate_paths(original: &Path, logs_dir: Option<&Path>) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    let mut push_unique = |p: PathBuf| {
        if p != original && !candidates.contains(&p) && p.is_file() {
            candidates.push(p);
        }
    };

    // 1. Sibling `Archive-<filename>` (or un-archived `<filename>`) in the same directory.
    if let (Some(parent), Some(fname)) = (original.parent(), original.file_name()) {
        let name = fname.to_string_lossy();
        let lower = name.to_ascii_lowercase();
        if lower.starts_with("archive-") {
            if let Some(stripped) = name.get(8..) {
                push_unique(parent.join(stripped));
            }
        } else {
            push_unique(parent.join(format!("Archive-{name}")));
        }
    }

    // 2. Scan configured `logs_dir` and original parent directory via `list_combat_logs`.
    let mut search_dirs: Vec<&Path> = Vec::new();
    if let Some(dir) = logs_dir
        && dir.is_dir()
    {
        search_dirs.push(dir);
    }
    if let Some(parent) = original.parent()
        && parent.is_dir()
        && !search_dirs.contains(&parent)
    {
        search_dirs.push(parent);
    }
    for dir in search_dirs {
        if let Ok(files) = crate::list_combat_logs(dir) {
            for f in files {
                push_unique(f.path);
            }
        }
    }
    candidates
}

/// Resolve a round's `(path, start, end)` on disk. When `r.replay.file` is missing,
/// searches sibling `Archive-<filename>` and configured `logs_dir` (via `list_combat_logs`)
/// before returning `ReplayError::FileNotFound`.
fn resolve_round_source(
    r: &Round,
    logs_dir: Option<&Path>,
) -> std::result::Result<(PathBuf, u64, u64), ReplayError> {
    let orig = &r.replay.file;
    match verify_round_boundaries_at(orig, r.replay.start, r.replay.end, r) {
        Ok(()) => return Ok((orig.clone(), r.replay.start, r.replay.end)),
        Err(ReplayError::FileNotFound { .. }) => {}
        Err(err) => return Err(err),
    }

    for cand in fallback_candidate_paths(orig, logs_dir) {
        if verify_round_boundaries_at(&cand, r.replay.start, r.replay.end, r).is_ok() {
            return Ok((cand, r.replay.start, r.replay.end));
        }
        if let Some((start, end)) = scan_file_for_round(&cand, r) {
            return Ok((cand, start, end));
        }
    }

    Err(ReplayError::FileNotFound { path: orig.clone() })
}

/// Fast boundary check for whether every round's source combat log is still present
/// (or resolvable via `Archive-*` / `logs_dir`) and matches its recorded boundary lines.
pub fn quick_check_match_slice_with_logs(m: &Match, logs_dir: Option<&Path>) -> bool {
    if m.rounds.is_empty() {
        return false;
    }
    let mut total: u64 = 0;
    for r in &m.rounds {
        let Ok((_, start, end)) = resolve_round_source(r, logs_dir) else {
            return false;
        };
        if end <= start {
            return false;
        }
        total = total.saturating_add(end - start);
        if total > MAX_SLICE_BYTES {
            return false;
        }
    }
    true
}

/// Fast O(1) boundary check (checking sibling `Archive-*` and parent directory on missing file).
pub fn quick_check_match_slice(m: &Match) -> bool {
    quick_check_match_slice_with_logs(m, None)
}

fn validate_round_slice(
    bytes: &[u8],
    r: &Round,
    path: &Path,
) -> std::result::Result<(), ReplayError> {
    let mismatch = |reason: &str| ReplayError::ValidationMismatch {
        path: path.to_path_buf(),
        reason: reason.to_string(),
    };
    if !bytes.ends_with(b"\n") {
        return Err(mismatch("slice does not end with a newline"));
    }
    let mut line_slices = bytes.split_inclusive(|&b| b == b'\n');
    let Some(first_raw) = line_slices.next() else {
        return Err(mismatch("slice is empty"));
    };
    let first_line =
        std::str::from_utf8(first_raw).map_err(|_| mismatch("first line is not valid UTF-8"))?;
    let Some(start_ms) = validate_round_start_line(first_line, r) else {
        return Err(mismatch("ARENA_MATCH_START header does not match round"));
    };

    let mut seg = Segment::new_for_validation(&r.bracket, start_ms);
    let mut ranges = Vec::with_capacity(32);
    let mut line_count = 1usize;
    let mut prev_raw = first_raw;
    for raw in line_slices {
        if line_count > 1
            && let Ok(mid_line) = std::str::from_utf8(prev_raw)
        {
            if is_boundary_event_line(mid_line) {
                return Err(mismatch("unexpected boundary event inside round slice"));
            }
            if let Some((date, body)) = mid_line.trim_end().split_once("  ") {
                seg.line_with(date, body, 0, &mut ranges);
            }
        }
        prev_raw = raw;
        line_count += 1;
    }

    let last_line =
        std::str::from_utf8(prev_raw).map_err(|_| mismatch("last line is not valid UTF-8"))?;
    let Some((date, body)) = last_line.trim_end().split_once("  ") else {
        return Err(mismatch("last line is missing timestamp separator"));
    };
    let Some(end_ms) = parse::stamp(date) else {
        return Err(mismatch("last line has invalid timestamp"));
    };
    let Some(elapsed_ms) = end_ms
        .checked_sub(start_ms)
        .and_then(|d| u32::try_from(d).ok())
    else {
        return Err(mismatch("last line timestamp precedes round start"));
    };

    let single_line = line_count == 1;
    let shuffle = r.bracket.is_shuffle();
    if r.has_end {
        let Some(end_info) = parse_arena_match_end(body) else {
            return Err(mismatch("malformed ARENA_MATCH_END line"));
        };
        if shuffle {
            let dur_ok = end_info.duration_sec.is_none_or(|sec| {
                sec.saturating_add(SHUFFLE_DURATION_SKEW_SEC) >= r.duration_ms / 1000
            });
            if elapsed_ms.saturating_add(TAIL_TIMESTAMP_JITTER_MS) < r.duration_ms || !dur_ok {
                return Err(mismatch("Shuffle ARENA_MATCH_END duration mismatch"));
            }
        } else {
            let expected_ms = end_info
                .duration_sec
                .and_then(|d| d.checked_mul(1000))
                .unwrap_or(elapsed_ms);
            if expected_ms.abs_diff(r.duration_ms) > TAIL_TIMESTAMP_JITTER_MS {
                return Err(mismatch("ARENA_MATCH_END duration mismatch"));
            }
        }
        seg.line_with(date, body, 0, &mut ranges);
        seg.resolve_metadata();
        if shuffle {
            if seg.r.duration_ms.abs_diff(r.duration_ms) <= TAIL_TIMESTAMP_JITTER_MS
                && seg.r.own.id == r.own.id
                && seg.r.complete == r.complete
                && seg.r.result == r.result
            {
                Ok(())
            } else {
                Err(mismatch(
                    "Shuffle round metadata does not match recorded round",
                ))
            }
        } else if seg.r.own.id == r.own.id
            && seg.r.complete == r.complete
            && seg.r.result == r.result
            && seg.r.team_mmr == r.team_mmr
        {
            Ok(())
        } else {
            Err(mismatch(
                "round result or MMR does not match recorded round",
            ))
        }
    } else {
        if single_line {
            let kind = body.split(',').next().unwrap_or("");
            if kind != "ARENA_MATCH_START" || r.duration_ms != 0 {
                return Err(mismatch("single-line slice does not match round start"));
            }
        } else {
            if is_boundary_event_line(last_line) {
                return Err(mismatch("slice ends on unexpected boundary event"));
            }
            seg.line_with(date, body, 0, &mut ranges);
        }
        seg.resolve_metadata();
        if shuffle {
            if elapsed_ms.saturating_add(TAIL_TIMESTAMP_JITTER_MS) >= r.duration_ms
                && (r.complete || elapsed_ms.abs_diff(r.duration_ms) <= TAIL_TIMESTAMP_JITTER_MS)
                && seg.r.duration_ms.abs_diff(r.duration_ms) <= TAIL_TIMESTAMP_JITTER_MS
                && seg.r.own.id == r.own.id
                && seg.r.complete == r.complete
                && seg.r.result == r.result
            {
                Ok(())
            } else {
                Err(mismatch("Shuffle round slice metadata mismatch"))
            }
        } else if elapsed_ms.abs_diff(r.duration_ms) <= TAIL_TIMESTAMP_JITTER_MS
            && seg.r.own.id == r.own.id
            && !r.complete
            && r.result == Outcome::Unknown
            && r.team_mmr.is_none()
        {
            Ok(())
        } else {
            Err(mismatch("incomplete round slice metadata mismatch"))
        }
    }
}

fn read_validated_round_slice(
    r: &Round,
    logs_dir: Option<&Path>,
) -> std::result::Result<Vec<u8>, ReplayError> {
    let (path, start, end) = resolve_round_source(r, logs_dir)?;
    let len = file_len(&path).ok_or_else(|| ReplayError::FileNotFound { path: path.clone() })?;
    if end <= start || end - start > MAX_SLICE_BYTES || end > len {
        return Err(ReplayError::OffsetOutOfRange {
            path,
            start,
            end,
            file_len: len,
        });
    }
    let mut file = File::open(&path).map_err(|e| {
        if e.kind() == io::ErrorKind::NotFound {
            ReplayError::FileNotFound { path: path.clone() }
        } else {
            ReplayError::Io {
                path: path.clone(),
                message: e.to_string(),
            }
        }
    })?;
    if !is_start_on_line_boundary(&mut file, start) {
        return Err(ReplayError::ValidationMismatch {
            path,
            reason: "slice start is not on a line boundary".into(),
        });
    }
    file.seek(SeekFrom::Start(start))
        .map_err(|e| ReplayError::Io {
            path: path.clone(),
            message: e.to_string(),
        })?;
    let want = (end - start) as usize;
    let mut bytes = Vec::with_capacity(want);
    file.take(end - start)
        .read_to_end(&mut bytes)
        .map_err(|e| ReplayError::Io {
            path: path.clone(),
            message: e.to_string(),
        })?;
    if bytes.len() != want {
        return Err(ReplayError::OffsetOutOfRange {
            path,
            start,
            end,
            file_len: bytes.len() as u64 + start,
        });
    }
    validate_round_slice(&bytes, r, &path)?;
    Ok(bytes)
}

/// Synthesize a leading `COMBAT_LOG_VERSION` header line dated at round 1's timestamp whenever
/// `r.replay.build` is non-empty, so exported slices retain full build verification on re-import.
pub fn build_version_header(m: &Match, use_crlf: bool) -> Option<String> {
    let build = m.rounds.iter().find_map(|r| {
        let b: String = r
            .replay
            .build
            .trim()
            .chars()
            .filter(|&c| !matches!(c, '\r' | '\n' | ','))
            .collect();
        (!b.is_empty()).then_some(b)
    })?;
    let date = m
        .rounds
        .first()
        .map(|r| r.date.trim())
        .filter(|d| !d.is_empty())
        .unwrap_or_else(|| m.date.trim());
    if date.is_empty() {
        return None;
    }
    let eol = if use_crlf { "\r\n" } else { "\n" };
    Some(format!(
        "{date}  COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,{build}{eol}"
    ))
}

/// Read ONLY the selected match's validated per-round combat-log slices from disk, resolving
/// missing files via sibling `Archive-<filename>` and `logs_dir` fallback, and prepending a
/// valid `COMBAT_LOG_VERSION` header when `replay.build` is non-empty.
pub fn extract_match_slice_with_logs(
    m: &Match,
    logs_dir: Option<&Path>,
) -> std::result::Result<Vec<u8>, ReplayError> {
    if m.rounds.is_empty() {
        return Err(ReplayError::ValidationMismatch {
            path: PathBuf::new(),
            reason: "match contains no rounds".into(),
        });
    }
    let mut chunks = Vec::with_capacity(m.rounds.len());
    let mut total: u64 = 0;
    for r in &m.rounds {
        let chunk = read_validated_round_slice(r, logs_dir)?;
        total = total.saturating_add(chunk.len() as u64);
        if total > MAX_SLICE_BYTES {
            return Err(ReplayError::OffsetOutOfRange {
                path: r.replay.file.clone(),
                start: r.replay.start,
                end: r.replay.end,
                file_len: total,
            });
        }
        chunks.push(chunk);
    }
    let use_crlf = chunks
        .first()
        .is_some_and(|c| c.windows(2).any(|w| w == b"\r\n"));
    let header = build_version_header(m, use_crlf);
    let header_len = header.as_ref().map_or(0, String::len);
    let mut out = Vec::with_capacity(total as usize + header_len);
    if let Some(h) = header {
        out.extend_from_slice(h.as_bytes());
    }
    for chunk in chunks {
        if !out.is_empty() && !out.ends_with(b"\n") {
            out.push(b'\n');
        }
        out.extend_from_slice(&chunk);
    }
    if out.is_empty() {
        return Err(ReplayError::ValidationMismatch {
            path: PathBuf::new(),
            reason: "extracted match slice is empty".into(),
        });
    }
    Ok(out)
}

/// Read ONLY the selected match's validated per-round combat-log slices from disk.
/// Each round is strictly sliced at `[start..end]` (with sibling `Archive-*` and parent-directory
/// fallback on missing file), verified using `engine::parse::Segment` rules, and prefixed with
/// a `COMBAT_LOG_VERSION` header whenever `replay.build` is known.
pub fn extract_match_slice(m: &Match) -> std::result::Result<Vec<u8>, ReplayError> {
    extract_match_slice_with_logs(m, None)
}
