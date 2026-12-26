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

/// Errors returned by replay snapshot loading and match-slice extraction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplayError {
    MissingSnapshot { path: PathBuf },
    MissingLog,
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
            Self::MissingLog => write!(f, "original WoW combat log file was moved or deleted."),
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
                owners.insert(pet_uid, owner_idx);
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
    duration_sec: u32,
    mmr0: u32,
    mmr1: u32,
}

fn parse_arena_match_end(body: &str) -> Option<ArenaMatchEnd> {
    let mut f = body.split(',');
    if f.next()? != "ARENA_MATCH_END" {
        return None;
    }
    let winner: u32 = f.next()?.parse().ok()?;
    let duration_sec: u32 = f.next()?.parse().ok()?;
    let mmr0: u32 = f.next()?.parse().ok()?;
    let mmr1: u32 = f.next()?.parse().ok()?;
    if f.next().is_some() {
        return None;
    }
    if !matches!(winner, 0 | 1 | 255) {
        return None;
    }
    duration_sec.checked_mul(1000)?;
    Some(ArenaMatchEnd {
        winner,
        duration_sec,
        mmr0,
        mmr1,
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

fn verify_round_boundaries_fast(r: &Round) -> bool {
    const MAX_HEAD: u64 = 64 * 1024;
    let path = &r.replay.file;
    let (start, end) = (r.replay.start, r.replay.end);
    if path.as_os_str().is_empty() || end <= start || end - start > MAX_SLICE_BYTES {
        return false;
    }
    let Some(len) = file_len(path) else {
        return false;
    };
    if end > len {
        return false;
    }
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    if !is_start_on_line_boundary(&mut file, start) {
        return false;
    }
    if file.seek(SeekFrom::Start(start)).is_err() {
        return false;
    }
    let head_cap = (end - start).min(MAX_HEAD);
    let mut reader = BufReader::new((&mut file).take(head_cap));
    let mut first_buf = Vec::new();
    let Ok(first_n) = reader.read_until(b'\n', &mut first_buf) else {
        return false;
    };
    if first_n == 0 || !first_buf.ends_with(b"\n") {
        return false;
    }
    let Ok(first_line) = std::str::from_utf8(&first_buf) else {
        return false;
    };
    let Some(start_ms) = validate_round_start_line(first_line, r) else {
        return false;
    };

    let single_line = start + first_n as u64 == end;
    let last_line = if single_line {
        first_line.to_string()
    } else {
        let Some(line) = read_last_line_bounded(&mut file, start, end) else {
            return false;
        };
        line
    };
    let Some((date, body)) = last_line.trim_end().split_once("  ") else {
        return false;
    };
    let Some(end_ms) = parse::stamp(date) else {
        return false;
    };
    let Some(elapsed_ms) = end_ms
        .checked_sub(start_ms)
        .and_then(|d| u32::try_from(d).ok())
    else {
        return false;
    };

    let shuffle = r.bracket.is_shuffle();
    if r.has_end {
        let Some(end_info) = parse_arena_match_end(body) else {
            return false;
        };
        if shuffle {
            return elapsed_ms >= r.duration_ms && end_info.duration_sec >= r.duration_ms / 1000;
        }
        if end_info.duration_sec.checked_mul(1000) != Some(r.duration_ms) {
            return false;
        }
        if let Some([a, b]) = r.team_mmr {
            let mmr_matches = (end_info.mmr0 == a && end_info.mmr1 == b)
                || (end_info.mmr0 == b && end_info.mmr1 == a);
            if !mmr_matches {
                return false;
            }
        }
        true
    } else if single_line {
        r.duration_ms == 0
    } else if is_boundary_event_line(&last_line) {
        false
    } else if shuffle {
        elapsed_ms >= r.duration_ms && (r.complete || elapsed_ms == r.duration_ms)
    } else {
        elapsed_ms == r.duration_ms
    }
}

/// Fast O(1) boundary check for whether every round's source combat log is still present
/// and matches its recorded start and end boundary lines.
pub fn quick_check_match_slice(m: &Match) -> bool {
    if m.rounds.is_empty() {
        return false;
    }
    let mut total: u64 = 0;
    for r in &m.rounds {
        let (start, end) = (r.replay.start, r.replay.end);
        if end <= start {
            return false;
        }
        total = total.saturating_add(end - start);
        if total > MAX_SLICE_BYTES {
            return false;
        }
        if !verify_round_boundaries_fast(r) {
            return false;
        }
    }
    true
}

fn validate_round_slice(bytes: &[u8], r: &Round) -> bool {
    if !bytes.ends_with(b"\n") {
        return false;
    }
    let mut line_slices = bytes.split_inclusive(|&b| b == b'\n');
    let Some(first_raw) = line_slices.next() else {
        return false;
    };
    let Ok(first_line) = std::str::from_utf8(first_raw) else {
        return false;
    };
    let Some(start_ms) = validate_round_start_line(first_line, r) else {
        return false;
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
                return false;
            }
            if let Some((date, body)) = mid_line.trim_end().split_once("  ") {
                seg.line_with(date, body, 0, &mut ranges);
            }
        }
        prev_raw = raw;
        line_count += 1;
    }

    let Ok(last_line) = std::str::from_utf8(prev_raw) else {
        return false;
    };
    let Some((date, body)) = last_line.trim_end().split_once("  ") else {
        return false;
    };
    let Some(end_ms) = parse::stamp(date) else {
        return false;
    };
    let Some(elapsed_ms) = end_ms
        .checked_sub(start_ms)
        .and_then(|d| u32::try_from(d).ok())
    else {
        return false;
    };

    let single_line = line_count == 1;
    let shuffle = r.bracket.is_shuffle();
    if r.has_end {
        let Some(end_info) = parse_arena_match_end(body) else {
            return false;
        };
        if shuffle {
            if elapsed_ms < r.duration_ms || end_info.duration_sec < r.duration_ms / 1000 {
                return false;
            }
        } else if end_info.duration_sec.checked_mul(1000) != Some(r.duration_ms) {
            return false;
        }
        seg.line_with(date, body, 0, &mut ranges);
        seg.resolve_metadata();
        if shuffle {
            seg.r.duration_ms == r.duration_ms
                && seg.r.own.id == r.own.id
                && seg.r.complete == r.complete
                && seg.r.result == r.result
        } else {
            seg.r.own.id == r.own.id
                && seg.r.complete == r.complete
                && seg.r.result == r.result
                && seg.r.team_mmr == r.team_mmr
        }
    } else {
        if single_line {
            let kind = body.split(',').next().unwrap_or("");
            if kind != "ARENA_MATCH_START" || r.duration_ms != 0 {
                return false;
            }
        } else {
            if is_boundary_event_line(last_line) {
                return false;
            }
            seg.line_with(date, body, 0, &mut ranges);
        }
        seg.resolve_metadata();
        if shuffle {
            elapsed_ms >= r.duration_ms
                && (r.complete || elapsed_ms == r.duration_ms)
                && seg.r.duration_ms == r.duration_ms
                && seg.r.own.id == r.own.id
                && seg.r.complete == r.complete
                && seg.r.result == r.result
        } else {
            elapsed_ms == r.duration_ms
                && seg.r.own.id == r.own.id
                && !r.complete
                && r.result == Outcome::Unknown
                && r.team_mmr.is_none()
        }
    }
}

fn read_validated_round_slice(r: &Round) -> std::result::Result<Vec<u8>, ReplayError> {
    let path = &r.replay.file;
    let (start, end) = (r.replay.start, r.replay.end);
    if path.as_os_str().is_empty() || end <= start || end - start > MAX_SLICE_BYTES {
        return Err(ReplayError::MissingLog);
    }
    let len = file_len(path).ok_or(ReplayError::MissingLog)?;
    if end > len {
        return Err(ReplayError::MissingLog);
    }
    let mut file = File::open(path).map_err(|_| ReplayError::MissingLog)?;
    if !is_start_on_line_boundary(&mut file, start) {
        return Err(ReplayError::MissingLog);
    }
    file.seek(SeekFrom::Start(start))
        .map_err(|_| ReplayError::MissingLog)?;
    let want = (end - start) as usize;
    let mut bytes = Vec::with_capacity(want);
    file.take(end - start)
        .read_to_end(&mut bytes)
        .map_err(|_| ReplayError::MissingLog)?;
    if bytes.len() != want || !validate_round_slice(&bytes, r) {
        return Err(ReplayError::MissingLog);
    }
    Ok(bytes)
}

/// Read ONLY the selected match's validated per-round combat-log slices from disk.
/// Each round is strictly sliced at `[start..end]` and verified using `engine::parse::Segment`
/// rules so intervening matches or corrupted offsets are never exported.
pub fn extract_match_slice(m: &Match) -> std::result::Result<Vec<u8>, ReplayError> {
    if m.rounds.is_empty() {
        return Err(ReplayError::MissingLog);
    }
    let mut total: u64 = 0;
    for r in &m.rounds {
        let (start, end) = (r.replay.start, r.replay.end);
        if end <= start {
            return Err(ReplayError::MissingLog);
        }
        total = total.saturating_add(end - start);
        if total > MAX_SLICE_BYTES {
            return Err(ReplayError::MissingLog);
        }
    }
    let mut out = Vec::with_capacity(total as usize);
    for r in &m.rounds {
        let chunk = read_validated_round_slice(r)?;
        if !out.is_empty() && !out.ends_with(b"\n") {
            out.push(b'\n');
        }
        out.extend_from_slice(&chunk);
    }
    if out.is_empty() {
        return Err(ReplayError::MissingLog);
    }
    Ok(out)
}
