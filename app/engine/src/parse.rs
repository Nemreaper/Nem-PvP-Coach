use super::*;
use std::{
    collections::HashMap,
    fs::File,
    hash::{Hash, Hasher},
    io::{BufRead, BufReader, Seek, SeekFrom},
};

pub(super) type UnitId = u32;
pub(super) const NO_UNIT: UnitId = 0;

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum EventKind {
    #[default]
    None,
    SwingDamage,
    SpellDamage,
    SpellPeriodicDamage,
    RangeDamage,
    DamageShield,
    DamageSplit,
    SpellCastSuccess,
    SpellCastStart,
    SpellCastFailed,
    SpellInterrupt,
    SpellDispel,
    SpellStolen,
    SpellAbsorbed,
    SpellMissed,
    SwingMissed,
    RangeMissed,
    SpellPeriodicMissed,
    SpellAuraApplied,
    SpellAuraRefresh,
    SpellAuraRemoved,
    SpellAuraBroken,
    SpellAuraBrokenSpell,
    SpellHeal,
    SpellSummon,
    UnitDied,
}

impl EventKind {
    #[inline]
    pub(super) fn parse(kind: &str) -> Self {
        match kind {
            "SWING_DAMAGE" => Self::SwingDamage,
            "SPELL_DAMAGE" => Self::SpellDamage,
            "SPELL_PERIODIC_DAMAGE" => Self::SpellPeriodicDamage,
            "RANGE_DAMAGE" => Self::RangeDamage,
            "DAMAGE_SHIELD" => Self::DamageShield,
            "DAMAGE_SPLIT" => Self::DamageSplit,
            "SPELL_CAST_SUCCESS" => Self::SpellCastSuccess,
            "SPELL_CAST_START" => Self::SpellCastStart,
            "SPELL_CAST_FAILED" => Self::SpellCastFailed,
            "SPELL_INTERRUPT" => Self::SpellInterrupt,
            "SPELL_DISPEL" => Self::SpellDispel,
            "SPELL_STOLEN" => Self::SpellStolen,
            "SPELL_ABSORBED" => Self::SpellAbsorbed,
            "SPELL_MISSED" => Self::SpellMissed,
            "SWING_MISSED" => Self::SwingMissed,
            "RANGE_MISSED" => Self::RangeMissed,
            "SPELL_PERIODIC_MISSED" => Self::SpellPeriodicMissed,
            "SPELL_AURA_APPLIED" => Self::SpellAuraApplied,
            "SPELL_AURA_REFRESH" => Self::SpellAuraRefresh,
            "SPELL_AURA_REMOVED" => Self::SpellAuraRemoved,
            "SPELL_AURA_BROKEN" => Self::SpellAuraBroken,
            "SPELL_AURA_BROKEN_SPELL" => Self::SpellAuraBrokenSpell,
            "SPELL_HEAL" => Self::SpellHeal,
            "SPELL_SUMMON" => Self::SpellSummon,
            "UNIT_DIED" => Self::UnitDied,
            _ => Self::None,
        }
    }

    #[inline]
    pub(super) const fn is_damage(self) -> bool {
        matches!(
            self,
            Self::SwingDamage
                | Self::SpellDamage
                | Self::SpellPeriodicDamage
                | Self::RangeDamage
                | Self::DamageShield
                | Self::DamageSplit
        )
    }

    #[inline]
    pub(super) const fn is_core(self) -> bool {
        matches!(
            self,
            Self::SpellCastSuccess
                | Self::SpellCastStart
                | Self::SpellCastFailed
                | Self::SpellInterrupt
                | Self::SpellDispel
                | Self::SpellStolen
                | Self::SpellMissed
                | Self::SwingMissed
                | Self::RangeMissed
                | Self::SpellPeriodicMissed
                | Self::SpellAuraApplied
                | Self::SpellAuraRefresh
                | Self::SpellAuraRemoved
                | Self::SpellAuraBroken
                | Self::SpellAuraBrokenSpell
                | Self::UnitDied
        )
    }
}

/// Per-segment GUID interner mapping unit GUID strings to compact 1-based `UnitId`s (`0` = none).
#[derive(Default)]
pub(super) struct GuidInterner {
    to_id: HashMap<String, UnitId>,
    to_str: Vec<String>,
}

impl GuidInterner {
    pub(super) fn intern(&mut self, guid: &str) -> UnitId {
        if guid.is_empty() || guid == "0000000000000000" {
            return NO_UNIT;
        }
        if let Some(&id) = self.to_id.get(guid) {
            return id;
        }
        if self.to_str.is_empty() {
            self.to_str.push(String::new());
        }
        let id = self.to_str.len() as UnitId;
        let owned = guid.to_string();
        self.to_str.push(owned.clone());
        self.to_id.insert(owned, id);
        id
    }

    #[inline]
    pub(super) fn get(&self, guid: &str) -> Option<UnitId> {
        self.to_id.get(guid).copied()
    }

    #[inline]
    pub(super) fn resolve(&self, id: UnitId) -> &str {
        self.to_str.get(id as usize).map_or("", String::as_str)
    }
}

#[derive(Default)]
pub(super) struct Player {
    pub team: u32,
    pub spec: u32,
    pub entries: Vec<u32>,
    pub pvp: Vec<u32>,
    pub gear: Vec<u32>,
    /// Sorted equipped trinket item IDs from `COMBATANT_INFO` slots 12 and 13 (`0` if empty).
    pub trinkets: [u32; 2],
    /// Forward-only same-match Solo Shuffle cast proof for `336126` (Gladiator's Medallion).
    pub medallion_proven_in_match: bool,
}
#[derive(Default)]
pub(super) struct Event {
    pub at: u32,
    pub kind: EventKind,
    pub src: UnitId,
    pub dst: UnitId,
    pub adv_unit: UnitId,
    pub id: u32,
    pub name: String,
    pub extra_id: u32,
    pub extra: String,
    pub damage: Option<u64>,
    pub school: u32,
    pub player_death: bool,
    pub overkill: u64,
    pub position: Option<(f32, f32)>,
    pub health: Option<(u32, u32)>,
}
#[derive(Default)]
pub(super) struct Segment {
    pub r: Round,
    pub guids: GuidInterner,
    pub players: BTreeMap<UnitId, Player>,
    pub owners: HashMap<UnitId, UnitId>,
    pub me: UnitId,
    pub events: Vec<Event>,
    pub death: Option<(u32, UnitId, u32)>,
    pub own_death: Option<u32>,
    start: i64,
    winner: Option<u32>,
    mmr: Option<[u32; 2]>,
    prep: bool,
    skip_events: bool,
}
/// Compact privacy-safe per-round Medallion cast-proof metadata persisted on `Stored`
/// so resumed incremental imports reproduce full batch forward-only Shuffle propagation (`C1`, `G2`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct MedallionRoundProof {
    /// Deterministic FNV-1a hash of the recording owner's GUID (no raw GUID persisted).
    pub owner_guid_hash: u64,
    /// Sorted equipped trinket item IDs from slots 12 and 13 (`0` when absent/empty).
    pub trinkets: [u32; 2],
    /// True when the recording owner cast `336126` (`Gladiator's Medallion`) in this round.
    pub cast_336126: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Stored {
    pub start: i64,
    pub roster: u64,
    pub round: Round,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub medallion_proof: Option<MedallionRoundProof>,
}

/// Summary of a previously imported round used to seed forward-only Shuffle Medallion proof.
#[derive(Clone, Debug)]
pub(super) struct LobbyRoundSeed {
    pub round_id: String,
    pub start: i64,
    pub duration_ms: u32,
    pub roster: u64,
    pub bracket: Bracket,
    pub map_id: u32,
    pub has_end: bool,
    pub medallion_proof: Option<MedallionRoundProof>,
}

impl LobbyRoundSeed {
    pub(super) fn from_stored(s: &Stored) -> Self {
        Self {
            round_id: s.round.id.clone(),
            start: s.start,
            duration_ms: s.round.duration_ms,
            roster: s.roster,
            bracket: s.round.bracket.clone(),
            map_id: s.round.map_id,
            has_end: s.round.has_end,
            medallion_proof: s.medallion_proof.clone(),
        }
    }
}

#[derive(Clone, Debug)]
struct ActiveShuffleLobby {
    roster: u64,
    bracket: Bracket,
    map_id: u32,
    prev_start_ms: i64,
    prev_end_ms: i64,
    rounds_in_lobby: usize,
    prev_has_end: bool,
    /// Proven `(owner_guid_hash, sorted_complete_trinkets)` pairs in this active lobby.
    proven: BTreeSet<(u64, [u32; 2])>,
}

/// Forward-only (`R_i -> R_j`, `j >= i`) same-match Solo Shuffle Medallion cast-proof tracker
/// reusing the exact `history.rs:321-337` lobby join predicate (`C1`, `G2`).
#[derive(Default)]
pub(super) struct LobbyProofTracker {
    prior_seeds: Vec<LobbyRoundSeed>,
    seeded: bool,
    active: Option<ActiveShuffleLobby>,
}

impl LobbyProofTracker {
    pub(super) fn from_seeds(mut prior_seeds: Vec<LobbyRoundSeed>) -> Self {
        prior_seeds.sort_by_key(|r| r.start);
        Self {
            prior_seeds,
            seeded: false,
            active: None,
        }
    }

    fn ensure_seeded_before(&mut self, first_start: i64, first_round_id: &str) {
        if self.seeded {
            return;
        }
        self.seeded = true;
        let seeds = std::mem::take(&mut self.prior_seeds);
        for seed in seeds {
            if seed.round_id == first_round_id || seed.start >= first_start {
                continue;
            }
            let _ = self.advance(
                &seed.bracket,
                seed.roster,
                seed.start,
                seed.duration_ms,
                seed.map_id,
                seed.has_end,
                seed.medallion_proof.as_ref(),
            );
        }
    }

    /// Evaluate and advance forward-only lobby state for a round, returning whether the
    /// owner's Medallion ownership is proven in this round (directly or via earlier round in
    /// the same Shuffle lobby).
    #[allow(clippy::too_many_arguments)]
    fn advance(
        &mut self,
        bracket: &Bracket,
        roster: u64,
        start: i64,
        duration_ms: u32,
        map_id: u32,
        has_end: bool,
        proof: Option<&MedallionRoundProof>,
    ) -> bool {
        let joins = bracket.is_shuffle()
            && roster != 0
            && self.active.as_ref().is_some_and(|prev| {
                roster == prev.roster
                    && start >= prev.prev_start_ms
                    && start.saturating_sub(prev.prev_end_ms) < 300_000
                    && *bracket == prev.bracket
                    && prev.rounds_in_lobby < 6
                    && map_id == prev.map_id
                    && !prev.prev_has_end
            });

        let complete_loadout = proof
            .filter(|p| p.owner_guid_hash != 0 && p.trinkets[0] != 0 && p.trinkets[1] != 0)
            .map(|p| (p.owner_guid_hash, p.trinkets, p.cast_336126));

        let direct_cast = proof.is_some_and(|p| p.cast_336126);

        if joins {
            let lobby = self.active.as_mut().unwrap();
            let inherited =
                complete_loadout.is_some_and(|(gh, tr, _)| lobby.proven.contains(&(gh, tr)));
            if let Some((gh, tr, true)) = complete_loadout {
                lobby.proven.insert((gh, tr));
            }
            lobby.prev_start_ms = start;
            lobby.prev_end_ms = start.saturating_add(i64::from(duration_ms));
            lobby.rounds_in_lobby += 1;
            lobby.prev_has_end = has_end;
            if has_end {
                lobby.proven.clear();
            }
            direct_cast || inherited
        } else {
            if bracket.is_shuffle() && roster != 0 {
                let mut proven = BTreeSet::new();
                if !has_end && let Some((gh, tr, true)) = complete_loadout {
                    proven.insert((gh, tr));
                }
                self.active = Some(ActiveShuffleLobby {
                    roster,
                    bracket: bracket.clone(),
                    map_id,
                    prev_start_ms: start,
                    prev_end_ms: start.saturating_add(i64::from(duration_ms)),
                    rounds_in_lobby: 1,
                    prev_has_end: has_end,
                    proven,
                });
            } else {
                self.active = None;
            }
            direct_cast
        }
    }
}

fn hash_guid_fnv1a(guid: &str) -> u64 {
    if guid.is_empty() {
        return 0;
    }
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in guid.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}
pub(super) struct ParsedFile {
    pub rows: Vec<Stored>,
    pub warnings: Vec<String>,
    pub resume_offset: u64,
    pub resume_build: String,
}

#[cfg(test)]
thread_local! {
    pub(crate) static TEST_PANIC_MAP_ID: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
}
#[inline]
const fn is_leap_year(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

#[inline]
const fn days_in_month(y: i32, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(y) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

/// Days since 1970-01-01 (Howard Hinnant's civil-to-days formula; exact for proleptic Gregorian).
#[inline]
const fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = y as i64 - if m <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m = m as u64;
    let d = d as u64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64 - 719_468
}

#[inline]
fn parse_1_or_2_digits(b: &[u8], i: &mut usize) -> Option<u32> {
    let d0 = b.get(*i)?.wrapping_sub(b'0');
    if d0 > 9 {
        return None;
    }
    *i += 1;
    if let Some(&c1) = b.get(*i) {
        let d1 = c1.wrapping_sub(b'0');
        if d1 <= 9 {
            *i += 1;
            return Some(u32::from(d0) * 10 + u32::from(d1));
        }
    }
    Some(u32::from(d0))
}

#[inline]
fn parse_fixed_digits(b: &[u8], i: &mut usize, n: usize) -> Option<u32> {
    let slice = b.get(*i..*i + n)?;
    let mut val = 0u32;
    for &c in slice {
        let d = c.wrapping_sub(b'0');
        if d > 9 {
            return None;
        }
        val = val * 10 + u32::from(d);
    }
    *i += n;
    Some(val)
}

pub(crate) fn stamp(date: &str) -> Option<i64> {
    let b = date.as_bytes();
    let mut i = 0;
    let month = parse_1_or_2_digits(b, &mut i)?;
    if month == 0 || month > 12 || *b.get(i)? != b'/' {
        return None;
    }
    i += 1;
    let day = parse_1_or_2_digits(b, &mut i)?;
    if day == 0 || *b.get(i)? != b'/' {
        return None;
    }
    i += 1;
    let year = parse_fixed_digits(b, &mut i, 4)? as i32;
    if day > days_in_month(year, month) {
        return None;
    }
    if !b.get(i)?.is_ascii_whitespace() {
        return None;
    }
    while b.get(i).is_some_and(u8::is_ascii_whitespace) {
        i += 1;
    }
    let hour = parse_1_or_2_digits(b, &mut i)?;
    if hour > 23 || *b.get(i)? != b':' {
        return None;
    }
    i += 1;
    let min = parse_1_or_2_digits(b, &mut i)?;
    if min > 59 || *b.get(i)? != b':' {
        return None;
    }
    i += 1;
    let sec = parse_1_or_2_digits(b, &mut i)?;
    if sec > 59 || *b.get(i)? != b'.' {
        return None;
    }
    i += 1;
    let ms = parse_fixed_digits(b, &mut i, 3)?;
    let days = days_from_civil(year, month, day);
    let secs = days
        .checked_mul(86_400)?
        .checked_add(i64::from(hour) * 3_600 + i64::from(min) * 60 + i64::from(sec))?;
    let ts_ms = secs.checked_mul(1_000)?.checked_add(i64::from(ms))?;
    let rest = date.get(i..)?;
    let offset_ms = if rest.is_empty() {
        0
    } else if (rest.starts_with('+') || rest.starts_with('-')) && rest.contains('.') {
        match rest.parse::<f64>() {
            Ok(hours) => {
                if !hours.is_finite() || hours.abs() > 14.0 {
                    return None;
                }
                (hours * 3_600_000.0).round() as i64
            }
            Err(_) => 0,
        }
    } else {
        let offset = rest.parse::<i64>().unwrap_or(0);
        offset.checked_mul(3_600_000)?
    };
    ts_ms.checked_sub(offset_ms)
}

/// Split `body` on unquoted ASCII commas into reusable `(start, end)` byte-range spans,
/// stopping after `max_fields` fields have been recorded (`usize::MAX` for all fields).
/// Safe on arbitrary UTF-8 because ASCII `"` (`0x22`) and `,` (`0x2C`) never appear inside multi-byte sequences.
#[inline]
pub(crate) fn split_csv_ranges(body: &str, out: &mut Vec<(usize, usize)>, max_fields: usize) {
    out.clear();
    let bytes = body.as_bytes();
    let mut quoted = false;
    let mut start = 0;
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'"' {
            quoted = !quoted;
        } else if b == b',' && !quoted {
            out.push((start, i));
            start = i + 1;
            if out.len() >= max_fields {
                return;
            }
        }
    }
    out.push((start, bytes.len()));
}
fn numbers(s: &str) -> Vec<u32> {
    s.split(',')
        .filter_map(|v| v.trim_matches(['(', ')']).parse().ok())
        .collect()
}
pub(crate) fn owned(flags: &str) -> bool {
    u32::from_str_radix(flags.trim_start_matches("0x"), 16).is_ok_and(|v| v & 0x401 == 0x401)
}

pub(crate) fn parse_start_fields(body: &str) -> Option<(u32, Bracket)> {
    let mut f = body.split(',');
    if f.next()? != "ARENA_MATCH_START" {
        return None;
    }
    let map_id: u32 = f.next()?.parse().ok()?;
    let _instance_type = f.next()?;
    let label = f.next()?.trim_matches('"');
    let bracket = Bracket::from_start_fields(label, f.next())?;
    Some((map_id, bracket))
}

impl Segment {
    pub(crate) fn new_for_validation(bracket: &Bracket, start: i64) -> Self {
        Self {
            start,
            skip_events: true,
            r: Round {
                bracket: bracket.clone(),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    pub(crate) fn resolve_metadata(&mut self) {
        let shuffle = self.r.bracket.is_shuffle();
        if shuffle && let Some((at, _, _)) = &self.death {
            self.r.duration_ms = *at;
        }
        self.r.complete = if shuffle {
            self.death.is_some() || self.prep || self.r.has_end
        } else {
            self.r.has_end
        };
        self.r.rules = (RULE_VERSION, DATA_REVISION);
        self.r.reason = "No confirmed winner or local team.".into();
        if let Some(me) = self.players.get(&self.me) {
            self.r.own = spec(me.spec);
            let mut winner = None;
            if !shuffle && self.winner.is_some() {
                winner = self.winner;
                self.r.reason = "Arena match end.".into();
                self.r.team_mmr =
                    self.mmr
                        .filter(|_| self.r.bracket.is_rated_arena())
                        .map(|mut a| {
                            if me.team == 1 {
                                a.swap(0, 1)
                            }
                            a
                        });
            } else if shuffle && let Some((_, target, id)) = &self.death {
                winner = Some(1 - self.players[target].team);
                self.r.reason = if *id == 211319 {
                    "Spirit of Redemption (211319)."
                } else {
                    "First conscious player death."
                }
                .into();
            }
            self.r.result = match winner {
                Some(w) if w == me.team => Outcome::Win,
                Some(0 | 1) => Outcome::Loss,
                _ => Outcome::Unknown,
            };
        } else {
            self.r.complete = false;
            self.r.own = spec(0);
            self.r.reason =
                "Missing local COMBATANT_INFO or player identity. Check advanced combat logging."
                    .into();
        }
    }

    fn finish(mut self, lobby_proof: &mut LobbyProofTracker) -> Stored {
        #[cfg(test)]
        if TEST_PANIC_MAP_ID.with(std::cell::Cell::get) == Some(self.r.map_id) {
            panic!("injected round finish panic for map {}", self.r.map_id);
        }
        let sorted_player_ids: Vec<UnitId> = {
            let mut sorted_players: Vec<(UnitId, &str)> = self
                .players
                .keys()
                .map(|&id| (id, self.guids.resolve(id)))
                .collect();
            sorted_players.sort_unstable_by(|a, b| a.1.cmp(b.1));
            sorted_players.into_iter().map(|(id, _)| id).collect()
        };
        let mut h = std::collections::hash_map::DefaultHasher::new();
        if sorted_player_ids.len() == 6 {
            for &pid in &sorted_player_ids {
                self.guids.resolve(pid).hash(&mut h)
            }
        }
        let roster = if sorted_player_ids.len() == 6 {
            h.finish()
        } else {
            0
        };
        let shuffle = self.r.bracket.is_shuffle();
        if shuffle && let Some((at, _, _)) = &self.death {
            self.events.retain(|e| e.at <= *at);
        }
        self.resolve_metadata();
        lobby_proof.ensure_seeded_before(self.start, &self.r.id);
        let medallion_proof = self.players.get(&self.me).map(|me| {
            let owner_guid_hash = hash_guid_fnv1a(self.guids.resolve(self.me));
            // Spell ID 336126 (Gladiator's Medallion) is the sole cast proof signal.
            let cast_336126 = self
                .events
                .iter()
                .any(|e| e.cast() && e.src == self.me && e.id == 336126);
            MedallionRoundProof {
                owner_guid_hash,
                trinkets: me.trinkets,
                cast_336126,
            }
        });
        let proven = lobby_proof.advance(
            &self.r.bracket,
            roster,
            self.start,
            self.r.duration_ms,
            self.r.map_id,
            self.r.has_end,
            medallion_proof.as_ref(),
        );
        if let Some(me) = self.players.get_mut(&self.me) {
            me.medallion_proven_in_match = proven;
        }
        if let Some(me) = self.players.get(&self.me) {
            let my_team = me.team;
            for &pid in &sorted_player_ids {
                let p = &self.players[&pid];
                if p.team == my_team {
                    self.r.allies.push(spec(p.spec))
                } else {
                    self.r.enemies.push(spec(p.spec))
                }
            }
            if shuffle {
                self.own_death = self.own_death.filter(|at| *at <= self.r.duration_ms);
            }
            analyze::run(&mut self);
        }
        Stored {
            round: self.r,
            start: self.start,
            roster,
            medallion_proof,
        }
    }
    #[cfg(test)]
    fn line(&mut self, date: &str, body: &str, end: u64) {
        let mut ranges = Vec::with_capacity(48);
        self.line_with(date, body, end, &mut ranges);
    }
    pub(crate) fn line_with(
        &mut self,
        date: &str,
        body: &str,
        end: u64,
        ranges: &mut Vec<(usize, usize)>,
    ) {
        let raw_kind = if !body.starts_with('"') {
            Some(body.split_once(',').map_or(body, |(k, _)| k))
        } else {
            None
        };
        if self.prep && raw_kind.is_some_and(|k| k != "ARENA_MATCH_END") {
            return;
        }
        let Some(time) = stamp(date) else { return };
        let Some(at) = time
            .checked_sub(self.start)
            .and_then(|d| u32::try_from(d).ok())
        else {
            return;
        };
        let shuffle_post_death =
            self.r.bracket.is_shuffle() && self.death.is_some_and(|(death_at, _, _)| at > death_at);
        let is_absorbed = raw_kind == Some("SPELL_ABSORBED");
        // Fast path: in Shuffle after the deciding death, only ARENA_MATCH_END, Arena Prep
        // (32727), and replay.end (plus local player discovery if still unset) matter.
        if shuffle_post_death
            && raw_kind.is_some_and(|k| {
                k != "ARENA_MATCH_END" && k != "SPELL_AURA_APPLIED" && self.me != NO_UNIT
            })
        {
            self.r.replay.end = end;
            return;
        }
        // Only quoted spell names may contain commas in the event prefix.
        split_csv_ranges(
            body,
            ranges,
            if self.skip_events {
                if raw_kind == Some("COMBATANT_INFO") {
                    26
                } else {
                    10
                }
            } else if is_absorbed {
                12
            } else if shuffle_post_death {
                10
            } else {
                usize::MAX
            },
        );
        let get = |i: usize| -> &str { ranges.get(i).map_or("", |&(s, e)| &body[s..e]) };
        let kind_str = get(0);
        if self.prep && kind_str != "ARENA_MATCH_END" {
            return;
        }
        self.r.replay.end = end;
        if kind_str == "ARENA_MATCH_END" {
            self.r.has_end = true;
            if !self.r.bracket.is_shuffle() {
                self.winner = get(1).parse().ok();
                self.r.duration_ms = get(2)
                    .parse::<u32>()
                    .ok()
                    .and_then(|d| d.checked_mul(1000))
                    .unwrap_or(at);
                if let (Ok(a), Ok(b)) = (get(3).parse(), get(4).parse())
                    && a > 0
                    && b > 0
                {
                    self.mmr = Some([a, b]);
                }
            }
            return;
        }
        if shuffle_post_death {
            let field_count = ranges.len();
            if field_count >= 10 {
                if self.me == NO_UNIT {
                    let (src_s, dst_s) = (get(1), get(5));
                    for (id_s, flags) in [(src_s, get(3)), (dst_s, get(7))] {
                        if id_s.starts_with("Player-") && owned(flags) {
                            self.me = self.guids.intern(id_s);
                        }
                    }
                }
                if kind_str == "SPELL_AURA_APPLIED" && get(9) == "32727" && at > 1000 {
                    self.prep = true;
                }
            }
            return;
        }
        self.r.duration_ms = self.r.duration_ms.max(at);
        if kind_str == "COMBATANT_INFO" {
            let (Ok(team @ 0..=1), Ok(spec)) = (get(2).parse::<u32>(), get(25).parse()) else {
                return;
            };
            let pid = self.guids.intern(get(1));
            if self.skip_events {
                self.players.insert(
                    pid,
                    Player {
                        team,
                        spec,
                        ..Default::default()
                    },
                );
                return;
            }
            let (tree, pvp) = body
                .split_once('[')
                .and_then(|(_, x)| x.split_once("],"))
                .unwrap_or_default();
            let entries = tree
                .split("),")
                .filter_map(|s| {
                    let v = numbers(s);
                    (v.len() == 3 && v[2] > 0).then(|| v[1])
                })
                .collect();
            // Item rows start with (item ID, item level, (enchants...)).
            let gear: Vec<u32> = pvp
                .split_once("[(")
                .map(|(_, items)| {
                    items
                        .split("),(")
                        .filter_map(|row| {
                            let mut cols = row.splitn(3, ',');
                            let item = cols.next()?.parse().ok()?;
                            cols.next()?.parse::<u32>().ok()?;
                            cols.next()?.starts_with('(').then_some(item)
                        })
                        .collect()
                })
                .unwrap_or_default();
            // Equipped trinket slots are indices 12 and 13 in COMBATANT_INFO gear arrays.
            let mut trinkets = [
                gear.get(12).copied().unwrap_or(0),
                gear.get(13).copied().unwrap_or(0),
            ];
            trinkets.sort_unstable();
            self.players.insert(
                pid,
                Player {
                    gear,
                    trinkets,
                    medallion_proven_in_match: false,
                    team,
                    spec,
                    entries,
                    pvp: numbers(pvp.split("),").next().unwrap_or("")),
                },
            );
            return;
        }
        let field_count = ranges.len();
        if field_count < 10 {
            return;
        }
        let (src_s, dst_s) = (get(1), get(5));
        for (id_s, flags) in [(src_s, get(3)), (dst_s, get(7))] {
            if id_s.starts_with("Player-") && owned(flags) {
                let uid = self.guids.intern(id_s);
                self.me = uid;
            }
        }
        let kind = EventKind::parse(kind_str);
        if kind == EventKind::SpellAbsorbed {
            // Retain spell-sourced SPELL_ABSORBED (numeric u32 spell ID at field 9) with
            // damage: None so death-recap math is unaffected. Swing absorbs carry a `Player-`
            // GUID at field 9 and stay ignored.
            let Ok(spell_id) = get(9).parse::<u32>() else {
                return;
            };
            if self.skip_events {
                return;
            }
            let src = self.guids.intern(src_s);
            let dst = self.guids.intern(dst_s);
            let raw_school = get(11);
            let school = if let Some(hex) = raw_school
                .strip_prefix("0x")
                .or_else(|| raw_school.strip_prefix("0X"))
            {
                u32::from_str_radix(hex, 16).unwrap_or(0)
            } else {
                raw_school.parse().unwrap_or(0)
            };
            self.events.push(Event {
                at,
                kind,
                src,
                dst,
                adv_unit: NO_UNIT,
                id: spell_id,
                name: get(10).trim_matches('"').into(),
                extra_id: 0,
                extra: String::new(),
                position: None,
                health: None,
                damage: None,
                player_death: false,
                school,
                overkill: 0,
            });
            return;
        }
        let swing = kind == EventKind::SwingDamage;
        let swing_missed = kind == EventKind::SwingMissed;
        let id = if swing || swing_missed {
            0
        } else {
            get(9).parse().unwrap_or(0)
        };
        if kind == EventKind::SpellAuraApplied
            && id == 32727
            && self.r.bracket.is_shuffle()
            && at > 1000
        {
            self.prep = true;
            return;
        }
        let dst_player = self
            .guids
            .get(dst_s)
            .filter(|uid| self.players.contains_key(uid));
        let player_death = ((kind == EventKind::UnitDied && get(9) == "0")
            || (kind == EventKind::SpellAuraApplied && id == 211319))
            && dst_player.is_some();
        if let Some(dead_uid) = dst_player.filter(|_| player_death) {
            if dead_uid == self.me {
                self.own_death.get_or_insert(at);
            }
            self.death.get_or_insert((at, dead_uid, id));
        }
        if self.skip_events {
            return;
        }
        let base = if swing { 9 } else { 12 };
        if kind_str == "SPELL_SUMMON"
            && let Some(src_uid) = self
                .guids
                .get(src_s)
                .filter(|uid| self.players.contains_key(uid))
        {
            let dst_uid = self.guids.intern(dst_s);
            if dst_uid != NO_UNIT {
                self.owners.insert(dst_uid, src_uid);
            }
        }
        let adv_unit_s = get(base);
        if (adv_unit_s.starts_with("Creature-") || adv_unit_s.starts_with("Pet-"))
            && let Some(owner_uid) = self
                .guids
                .get(get(base + 1))
                .filter(|uid| self.players.contains_key(uid))
        {
            let pet_uid = self.guids.intern(adv_unit_s);
            self.owners.insert(pet_uid, owner_uid);
        }
        let damage = if kind.is_damage() {
            get(if field_count >= base + 29 {
                base + 19
            } else {
                base
            })
            .parse()
            .ok()
        } else {
            None
        };
        let adv_player_uid = if adv_unit_s.starts_with("Player-") {
            self.guids
                .get(adv_unit_s)
                .unwrap_or_else(|| self.guids.intern(adv_unit_s))
        } else {
            NO_UNIT
        };
        let position = if adv_player_uid != NO_UNIT {
            get(base + 14).parse().ok().zip(get(base + 15).parse().ok())
        } else {
            None
        };
        let health = if adv_player_uid != NO_UNIT {
            get(base + 2)
                .parse::<u32>()
                .ok()
                .zip(get(base + 3).parse::<u32>().ok())
                .filter(|&(cur, max)| max > 0 && cur <= max)
        } else {
            None
        };
        let adv_unit = if position.is_some() || health.is_some() {
            adv_player_uid
        } else {
            NO_UNIT
        };
        let retained_heal = kind == EventKind::SpellHeal && id == 48153;
        // Retain roster-source Grounding Totem (204336) summons targeting exact NPC 5925 (B3).
        let retained_summon = kind == EventKind::SpellSummon
            && id == 204336
            && self
                .guids
                .get(src_s)
                .is_some_and(|uid| self.players.contains_key(&uid))
            && is_grounding_totem_guid(dst_s);
        if damage.is_none() && !kind.is_core() && !retained_heal && !retained_summon {
            if adv_unit != NO_UNIT {
                self.events.push(Event {
                    at,
                    adv_unit,
                    position,
                    health,
                    ..Default::default()
                });
            }
            return;
        }
        let has_extra_spell = matches!(
            kind,
            EventKind::SpellInterrupt
                | EventKind::SpellDispel
                | EventKind::SpellStolen
                | EventKind::SpellAuraBrokenSpell
        );
        let extra_id = if has_extra_spell {
            get(12).parse().unwrap_or(0)
        } else {
            0
        };
        let extra = if swing_missed {
            get(9).trim_matches('"').into()
        } else if has_extra_spell {
            get(13).trim_matches('"').into()
        } else if matches!(
            kind,
            EventKind::SpellCastFailed
                | EventKind::SpellMissed
                | EventKind::RangeMissed
                | EventKind::SpellPeriodicMissed
        ) {
            get(12).trim_matches('"').into()
        } else {
            String::new()
        };
        let school = if swing || swing_missed {
            1
        } else if damage.is_some() {
            let s = get(if field_count >= base + 29 {
                base + 22
            } else {
                base + 3
            });
            s.parse().unwrap_or_else(|_| {
                u32::from_str_radix(get(11).trim_start_matches("0x"), 16).unwrap_or(0)
            })
        } else {
            let raw = get(11);
            if let Some(hex) = raw.strip_prefix("0x").or_else(|| raw.strip_prefix("0X")) {
                u32::from_str_radix(hex, 16).unwrap_or(0)
            } else {
                raw.parse().unwrap_or(0)
            }
        };
        let needs_name = damage.is_some()
            || matches!(
                kind,
                EventKind::SpellAuraApplied
                    | EventKind::SpellAuraRefresh
                    | EventKind::SpellCastSuccess
                    | EventKind::SpellCastStart
                    | EventKind::SpellDispel
                    | EventKind::SpellMissed
                    | EventKind::RangeMissed
            );
        let src = self.guids.intern(src_s);
        let dst = self.guids.intern(dst_s);
        self.events.push(Event {
            at,
            kind,
            src,
            dst,
            adv_unit,
            id,
            name: if !needs_name {
                String::new()
            } else if swing || swing_missed {
                "Melee".into()
            } else {
                get(10).trim_matches('"').into()
            },
            extra_id,
            extra,
            position,
            health,
            damage,
            player_death,
            school,
            overkill: if damage.is_some() {
                get(if field_count >= base + 29 {
                    base + 21
                } else {
                    base + 2
                })
                .parse()
                .unwrap_or(0)
            } else {
                0
            },
        });
    }
}

/// True when `guid` is a Grounding Totem creature GUID (`Creature-...-5925-...`, NPC ID `5925`).
#[inline]
pub(crate) fn is_grounding_totem_guid(guid: &str) -> bool {
    guid.starts_with("Creature-") && guid.split('-').nth(5) == Some("5925")
}

fn panic_payload_text(payload: Box<dyn std::any::Any + Send>) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "unexpected panic".to_string()
    }
}

pub(super) fn parse_with_tracker(
    file: &Path,
    lobby_proof: &mut LobbyProofTracker,
) -> Result<ParsedFile> {
    parse_from_offset_with_tracker(file, 0, "", lobby_proof)
}

pub(super) fn parse_from_offset_with_tracker(
    file: &Path,
    start_offset: u64,
    initial_build: &str,
    lobby_proof: &mut LobbyProofTracker,
) -> Result<ParsedFile> {
    let mut f = File::open(file)?;
    let (effective_offset, effective_build) = if start_offset > 0 {
        let len = f.metadata()?.len();
        if start_offset <= len {
            // Confirm resume offset sits on a line boundary; otherwise restart from 0.
            let mut prev = [0u8; 1];
            let on_boundary = f.seek(SeekFrom::Start(start_offset - 1)).is_ok()
                && std::io::Read::read_exact(&mut f, &mut prev).is_ok()
                && prev[0] == b'\n';
            if on_boundary {
                (start_offset, initial_build.to_string())
            } else {
                f.seek(SeekFrom::Start(0))?;
                (0, String::new())
            }
        } else {
            f.seek(SeekFrom::Start(0))?;
            (0, String::new())
        }
    } else {
        (0, initial_build.to_string())
    };
    let reader = BufReader::with_capacity(256 * 1024, f);
    parse_reader_from(reader, file, effective_offset, effective_build, lobby_proof)
}

#[cfg(test)]
pub(crate) fn parse_str(log: &str) -> Vec<Stored> {
    let mut tracker = LobbyProofTracker::default();
    parse_reader_from(
        std::io::Cursor::new(log.as_bytes()),
        Path::new("test.txt"),
        0,
        String::new(),
        &mut tracker,
    )
    .unwrap()
    .rows
}

const MAX_LINE_BYTES: usize = 4 * 1024 * 1024;

/// Read a single `\n`-terminated line into `buf`, capping allocation at `MAX_LINE_BYTES`.
/// Returns `Ok(Some((bytes_read, truncated)))` for a complete line, or `Ok(None)` at EOF / incomplete trailing line.
fn read_bounded_line<R: BufRead>(
    reader: &mut R,
    buf: &mut Vec<u8>,
) -> std::io::Result<Option<(u64, bool)>> {
    buf.clear();
    let mut total: u64 = 0;
    let mut truncated = false;
    loop {
        let avail = reader.fill_buf()?;
        if avail.is_empty() {
            return Ok(None);
        }
        let (consume, found_nl) = match avail.iter().position(|&b| b == b'\n') {
            Some(pos) => (pos + 1, true),
            None => (avail.len(), false),
        };
        if !truncated {
            if buf.len().saturating_add(consume) <= MAX_LINE_BYTES {
                buf.extend_from_slice(&avail[..consume]);
            } else {
                truncated = true;
                buf.clear();
            }
        }
        reader.consume(consume);
        total += consume as u64;
        if found_nl {
            return Ok(Some((total, truncated)));
        }
    }
}

fn parse_reader_from<R: BufRead>(
    reader: R,
    file: &Path,
    start_offset: u64,
    initial_build: String,
    lobby_proof: &mut LobbyProofTracker,
) -> Result<ParsedFile> {
    let mut rows = vec![];
    let mut warnings = vec![];
    let (resume_offset, resume_build) =
        parse_reader_each_from(reader, file, start_offset, initial_build, |s| {
            let round_id = s.r.id.clone();
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| s.finish(lobby_proof))) {
                Ok(stored) => rows.push(stored),
                Err(payload) => warnings.push(format!(
                    "{}: skipped round {round_id} after unexpected error ({})",
                    file.display(),
                    panic_payload_text(payload)
                )),
            }
        })?;
    Ok(ParsedFile {
        rows,
        warnings,
        resume_offset,
        resume_build,
    })
}

fn parse_reader_each_from<R: BufRead>(
    mut reader: R,
    file: &Path,
    start_offset: u64,
    initial_build: String,
    mut on_segment: impl FnMut(Segment),
) -> Result<(u64, String)> {
    let mut bytes = Vec::new();
    let mut ranges = Vec::with_capacity(64);
    let mut offset: u64 = start_offset;
    let mut current: Option<Segment> = None;
    let mut build = initial_build;
    let mut resume_offset = start_offset;
    let mut resume_build = build.clone();

    let mut process_line = |line_bytes: &[u8], begin: u64, end: u64| {
        let Ok(line) = std::str::from_utf8(line_bytes) else {
            return;
        };
        let Some((date, body)) = line.trim_end().split_once("  ") else {
            return;
        };
        let kind = body.split_once(',').map_or(body, |(k, _)| k);
        if matches!(
            kind,
            "COMBAT_LOG_VERSION" | "ZONE_CHANGE" | "ARENA_MATCH_START"
        ) {
            if let Some(s) = current.take() {
                on_segment(s);
            }
            if kind == "COMBAT_LOG_VERSION" {
                build = body.split(',').nth(5).unwrap_or("").into();
            }
            if kind != "ARENA_MATCH_START" {
                resume_offset = end;
                resume_build = build.clone();
                return;
            }
            // Any earlier segment was finalized before this ARENA_MATCH_START line.
            resume_offset = begin;
            resume_build = build.clone();
            let Some(start) = stamp(date) else { return };
            let Some((map_id, bracket)) = parse_start_fields(body) else {
                return;
            };
            let r = Round {
                id: format!("{start}-{map_id}-{bracket}"),
                date: date.into(),
                bracket,
                map_id,
                map: DATA
                    .maps
                    .get(&map_id)
                    .cloned()
                    .unwrap_or_else(|| format!("Map {map_id}")),
                replay: Replay {
                    file: file.into(),
                    start: begin,
                    end,
                    build: build.clone(),
                },
                ..Default::default()
            };
            current = Some(Segment {
                start,
                r,
                ..Default::default()
            });
        } else if let Some(s) = current.as_mut() {
            s.line_with(date, body, end, &mut ranges);
            if s.r.has_end {
                on_segment(current.take().unwrap());
                resume_offset = end;
                resume_build = build.clone();
            }
        } else {
            // Outside any open arena segment: safe to advance resume cursor past this line.
            resume_offset = end;
            resume_build = build.clone();
        }
    };

    loop {
        // Fast zero-copy path: process all complete '\n'-terminated lines inside the current BufReader slice.
        let consumed = {
            let avail = reader.fill_buf()?;
            if avail.is_empty() {
                break;
            }
            let mut pos = 0;
            while let Some(rel) = avail[pos..].iter().position(|&b| b == b'\n') {
                let line_len = rel + 1;
                let begin = offset;
                offset += line_len as u64;
                if line_len <= MAX_LINE_BYTES {
                    process_line(&avail[pos..pos + line_len], begin, offset);
                }
                pos += line_len;
            }
            pos
        };
        if consumed > 0 {
            reader.consume(consumed);
            continue;
        }
        // Slow path: line spans a buffer boundary or exceeds BufReader capacity (enforce 4 MiB line cap).
        let Some((n, truncated)) = read_bounded_line(&mut reader, &mut bytes)? else {
            break;
        };
        let begin = offset;
        offset += n;
        if !truncated {
            process_line(&bytes, begin, offset);
        }
    }
    if let Some(s) = current {
        on_segment(s);
    }
    Ok((resume_offset, resume_build))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wave1_parser_events_extra_id_and_health_validation() {
        let log = "\
12/1/2026 01:00:00.000-8  COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7\r\n\
12/1/2026 01:00:00.000-8  ARENA_MATCH_START,1505,42,2v2,1\r\n\
12/1/2026 01:00:00.000-8  COMBATANT_INFO,Player-0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,254,[],(0),[]\r\n\
12/1/2026 01:00:00.000-8  COMBATANT_INFO,Player-1,1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,257,[],(0),[]\r\n\
12/1/2026 01:00:01.000-8  SPELL_DISPEL,Player-0,\"P0\",0x511,0,Player-1,\"P1\",0x548,0,19801,\"Tranquilizing Shot\",0x8,119611,\"Renewing Mist\",8,BUFF\r\n\
12/1/2026 01:00:02.000-8  SPELL_STOLEN,Player-1,\"P1\",0x548,0,Player-0,\"P0\",0x511,0,30449,\"Spellsteal\",0x40,212295,\"Nether Ward\",32,BUFF\r\n\
12/1/2026 01:00:03.000-8  SWING_MISSED,Player-1,\"P1\",0x548,0,Player-0,\"P0\",0x511,0,DODGE,nil\r\n\
12/1/2026 01:00:04.000-8  SWING_MISSED,Player-1,\"P1\",0x548,0,Player-0,\"P0\",0x511,0,ABSORB,1,5000,5000,nil\r\n\
12/1/2026 01:00:05.000-8  RANGE_MISSED,Player-0,\"P0\",0x511,0,Player-1,\"P1\",0x548,0,19434,\"Aimed Shot\",0x1,IMMUNE,nil\r\n\
12/1/2026 01:00:06.000-8  SPELL_PERIODIC_MISSED,Player-0,\"P0\",0x511,0,Player-1,\"P1\",0x548,0,146739,\"Corruption\",0x20,ABSORB,nil,6000,7000,nil,ST\r\n\
12/1/2026 01:00:07.000-8  SWING_DAMAGE,Player-0,\"P0\",0x511,0,Player-1,\"P1\",0x548,0,Player-0,0000000000000000,700000,1000000,0,0,0,0,0,0,0,0,0,0,-10.0,20.0,0,0.0,340,5000,5000,-1,1,0,0,0,nil,nil,nil\r\n\
12/1/2026 01:00:08.000-8  SPELL_DAMAGE,Player-0,\"P0\",0x511,0,Player-1,\"P1\",0x548,0,19434,\"Aimed Shot\",0x1,Player-1,0000000000000000,500000,1000000,0,0,0,0,0,0,0,0,0,0,-12.0,22.0,0,0.0,340,9000,9000,-1,1,0,0,0,nil,nil,nil\r\n\
12/1/2026 01:00:09.000-8  SPELL_CAST_SUCCESS,Player-0,\"P0\",0x511,0,Player-1,\"P1\",0x548,0,116858,\"Chaos Bolt\",0x4,Player-0,0000000000000000,1200000,1000000,0,0,0,0,0,0,0,0,0,0,-10.0,20.0,0,0.0,340\r\n\
12/1/2026 01:00:10.000-8  SPELL_CAST_SUCCESS,Player-1,\"P1\",0x548,0,Player-0,\"P0\",0x511,0,589,\"Shadow Word: Pain\",0x20,Player-1,0000000000000000,0,0,0,0,0,0,0,0,0,0,0,0,-12.0,22.0,0,0.0,340\r\n\
12/1/2026 01:00:11.000-8  SPELL_ABSORBED,Player-0,\"P0\",0x511,0,Player-1,\"P1\",0x548,0,146739,\"Corruption\",0x20,Player-1,\"P1\",0x548,0,414143,\"Shield\",0x8,6000,7000,nil\r\n\
12/1/2026 01:00:12.000-8  ARENA_MATCH_END,0,12,0,0\r\n";

        let mut seg = Segment::default();
        seg.r.bracket = "2v2".into();
        seg.start = stamp("12/1/2026 01:00:00.000-8").unwrap();
        for l in log.lines().skip(2) {
            let (d, b) = l.split_once("  ").unwrap();
            seg.line(d, b, 0);
        }

        let dispel = seg
            .events
            .iter()
            .find(|e| e.kind == EventKind::SpellDispel)
            .unwrap();
        assert_eq!(dispel.extra_id, 119611);
        assert_eq!(dispel.extra, "Renewing Mist");

        let stolen = seg
            .events
            .iter()
            .find(|e| e.kind == EventKind::SpellStolen)
            .unwrap();
        assert_eq!(stolen.extra_id, 212295);
        assert_eq!(stolen.extra, "Nether Ward");

        let swings: Vec<_> = seg
            .events
            .iter()
            .filter(|e| e.kind == EventKind::SwingMissed)
            .collect();
        assert_eq!(swings.len(), 2);
        assert_eq!(swings[0].extra, "DODGE");
        assert_eq!(swings[1].extra, "ABSORB");

        let range_m = seg
            .events
            .iter()
            .find(|e| e.kind == EventKind::RangeMissed)
            .unwrap();
        assert_eq!(range_m.extra, "IMMUNE");
        assert_eq!(range_m.school, 1);

        let per_m = seg
            .events
            .iter()
            .find(|e| e.kind == EventKind::SpellPeriodicMissed)
            .unwrap();
        assert_eq!(per_m.extra, "ABSORB");
        assert_eq!(per_m.school, 32);

        // SWING_DAMAGE assigns advanced health sample to the attacker (Player-0).
        let swing_dmg = seg
            .events
            .iter()
            .find(|e| e.kind == EventKind::SwingDamage)
            .unwrap();
        assert_eq!(seg.guids.resolve(swing_dmg.adv_unit), "Player-0");
        assert_eq!(swing_dmg.health, Some((700_000, 1_000_000)));

        // SPELL_DAMAGE assigns advanced health sample to the target (Player-1).
        let spell_dmg = seg
            .events
            .iter()
            .find(|e| e.kind == EventKind::SpellDamage)
            .unwrap();
        assert_eq!(seg.guids.resolve(spell_dmg.adv_unit), "Player-1");
        assert_eq!(spell_dmg.health, Some((500_000, 1_000_000)));

        // Invalid health (cur > max, and max == 0) must be rejected, while hex school stays intact.
        let casts: Vec<_> = seg
            .events
            .iter()
            .filter(|e| e.kind == EventKind::SpellCastSuccess)
            .collect();
        assert_eq!(casts.len(), 2);
        assert_eq!(casts[0].health, None, "cur > max must be rejected");
        assert_eq!(
            casts[0].school, 4,
            "SPELL_CAST_SUCCESS school must come from field 11"
        );
        assert_eq!(casts[1].health, None, "max == 0 must be rejected");
        assert_eq!(casts[1].school, 32);

        // Spell-sourced SPELL_ABSORBED (numeric u32 spell ID at field 9) is retained with damage: None
        // for `brst.whiff` contact tracking while keeping death-recap math unchanged.
        let abs = seg
            .events
            .iter()
            .find(|e| e.kind == EventKind::SpellAbsorbed)
            .expect("spell-sourced SPELL_ABSORBED must be retained");
        assert_eq!(abs.id, 146739);
        assert_eq!(abs.name, "Corruption");
        assert_eq!(abs.damage, None);
    }

    #[test]
    fn breakit_f3_line_cap_rejects_and_bounds_lines_over_4mib() {
        // Construct a syntactically valid ARENA_MATCH_START line padded past MAX_LINE_BYTES (4 MiB).
        let mut oversized = b"12/1/2026 01:00:00.000-8  ARENA_MATCH_START,1505,42,2v2,1,".to_vec();
        oversized.resize(MAX_LINE_BYTES + 128, b'X');
        oversized.push(b'\n');
        let second = b"12/1/2026 01:00:01.000-8  ZONE_CHANGE\n";

        let mut stream = oversized.clone();
        stream.extend_from_slice(second);
        let mut cursor = std::io::Cursor::new(stream.as_slice());
        let mut buf = Vec::new();

        // Direct read_bounded_line check: oversized line is flagged truncated, buffer stays bounded <= 4 MiB,
        // and consumed byte count stays exact so the next line reads cleanly.
        let first = read_bounded_line(&mut cursor, &mut buf).unwrap();
        assert_eq!(first, Some((oversized.len() as u64, true)));
        assert!(buf.is_empty());
        assert!(buf.capacity() <= MAX_LINE_BYTES);

        let next = read_bounded_line(&mut cursor, &mut buf).unwrap();
        assert_eq!(next, Some((second.len() as u64, false)));
        assert_eq!(buf.as_slice(), second);

        // End-to-end parse_reader_from check: reverting to unbounded read_until would parse the
        // oversized ARENA_MATCH_START and return 1 round, causing this assertion to fail.
        let mut tracker = LobbyProofTracker::default();
        let parsed = parse_reader_from(
            std::io::Cursor::new(oversized.as_slice()),
            Path::new("oversized.txt"),
            0,
            String::new(),
            &mut tracker,
        )
        .unwrap();
        assert!(
            parsed.rows.is_empty(),
            "oversized >4 MiB ARENA_MATCH_START line must be skipped by the 4 MiB line cap"
        );
    }

    #[test]
    fn fast_stamp_matches_chrono_reference_across_edge_cases() {
        fn chrono_stamp(date: &str) -> Option<i64> {
            let end = date.find('.')? + 4;
            let t =
                chrono::NaiveDateTime::parse_from_str(date.get(..end)?, "%m/%d/%Y %H:%M:%S%.3f")
                    .ok()?;
            let offset = date.get(end..)?.parse::<i64>().unwrap_or(0);
            let offset_ms = offset.checked_mul(3_600_000)?;
            t.and_utc().timestamp_millis().checked_sub(offset_ms)
        }

        let cases = [
            // Standard WoW timestamps (single & double digit month/day/time, positive/negative/zero/missing tz)
            "12/14/2026 16:19:45.676-8",
            "1/1/2026 00:00:00.000-8",
            "01/05/2026 1:2:3.004+0",
            "9/9/1999 23:59:59.999+14",
            "12/31/1969 23:59:59.999+0",
            "1/1/1970 00:00:00.000",
            "1/1/1970 00:00:00.000-12",
            "6/15/2026 12:30:45.123garbage",
            // Leap-year and century boundaries
            "2/29/2024 12:00:00.000-8",
            "2/29/2000 00:00:00.000+0",
            "2/29/2026 12:00:00.000-8",
            "2/29/1900 12:00:00.000-8",
            "2/28/2026 23:59:59.999-8",
            "4/31/2026 10:00:00.000-8",
            "12/32/2026 10:00:00.000-8",
            // Invalid dates, times, milliseconds, and extreme timezone offsets
            "0/10/2026 01:00:00.000-8",
            "13/10/2026 01:00:00.000-8",
            "12/0/2026 01:00:00.000-8",
            "12/1/2026 24:00:00.000-8",
            "12/1/2026 01:60:00.000-8",
            "12/1/2026 01:00:61.000-8",
            "12/1/2026 01:00:00.0-8",
            "12/1/2026 01:00:00.00-8",
            "12/1/2026 01:00:00-8",
            "NO_TIMESTAMP_AT_ALL",
            "",
            "12/1/2026 01:00:00.00099999999999999999",
            "12/1/2026 01:00:00.000-99999999999999999",
            "12/1/2026 01:00:00.00099999999999999999999999",
        ];

        for c in cases {
            assert_eq!(
                stamp(c),
                chrono_stamp(c),
                "fast stamp() diverged from chrono on input {c:?}"
            );
        }
        // Strict 4-digit year check: reject 2-digit years rather than parsing as 0026 AD.
        assert_eq!(stamp("12/1/26 01:00:00.000-8"), None);
    }

    #[test]
    fn gv10_fractional_utc_offsets_bounds_and_garbage_fallback() {
        let base_utc = stamp("12/14/2026 16:19:45.676+0").expect("utc+0");
        let plus_5 = stamp("12/14/2026 16:19:45.676+5").expect("utc+5");
        let plus_5_5 = stamp("12/14/2026 16:19:45.676+5.5").expect("utc+5.5");
        let minus_3_5 = stamp("12/14/2026 16:19:45.676-3.5").expect("utc-3.5");
        let plus_9_5 = stamp("12/14/2026 16:19:45.676+9.5").expect("utc+9.5");
        let plus_14_0 = stamp("12/14/2026 16:19:45.676+14.0").expect("utc+14.0");
        let minus_14_0 = stamp("12/14/2026 16:19:45.676-14.0").expect("utc-14.0");

        // +5.5 is 30 minutes ahead of +5, so its UTC epoch ms is 1_800_000 ms earlier.
        assert_eq!(plus_5 - plus_5_5, 1_800_000);
        assert_eq!(base_utc - plus_5_5, 19_800_000);
        assert_eq!(minus_3_5 - base_utc, 12_600_000);
        assert_eq!(base_utc - plus_9_5, 34_200_000);
        assert_eq!(base_utc - plus_14_0, 50_400_000);
        assert_eq!(minus_14_0 - base_utc, 50_400_000);

        // Out-of-range fractional UTC offsets (> ±14.0 h) are rejected.
        assert_eq!(stamp("12/14/2026 16:19:45.676+15.5"), None);
        assert_eq!(stamp("12/14/2026 16:19:45.676-15.5"), None);
        assert_eq!(stamp("12/14/2026 16:19:45.676+14.25"), None);

        // Existing 0-offset fallback for non-numeric trailing suffixes is preserved.
        assert_eq!(stamp("12/14/2026 16:19:45.676garbage"), Some(base_utc));
    }

    #[test]
    fn split_csv_ranges_matches_char_splitter() {
        let cases = [
            "",
            "SINGLE",
            "a,b,c,",
            "SPELL_CAST_SUCCESS,Player-0,\"Aimed, Shot\",0x511,\"Üñî,çødé\"",
            "SPELL_CAST_SUCCESS,Player-0,\"Unclosed Quote,0x511,0",
        ];
        let mut ranges = Vec::new();
        for body in cases {
            let mut quoted = false;
            let expected: Vec<&str> = body
                .split(|c| {
                    if c == '"' {
                        quoted = !quoted;
                    }
                    c == ',' && !quoted
                })
                .collect();
            split_csv_ranges(body, &mut ranges, usize::MAX);
            let actual: Vec<&str> = ranges.iter().map(|&(s, e)| &body[s..e]).collect();
            assert_eq!(actual, expected, "split_csv_ranges diverged on {body:?}");
        }
    }

    #[test]
    fn p1_7_round_panic_is_isolated_and_other_rounds_survive() {
        let log = "\
12/1/2026 01:00:00.000-8  COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7\r\n\
12/1/2026 01:00:01.000-8  ARENA_MATCH_START,1505,42,3v3,1\r\n\
12/1/2026 01:01:00.000-8  ARENA_MATCH_END,0,59,0,0\r\n\
12/1/2026 01:02:00.000-8  ARENA_MATCH_START,1911,42,3v3,1\r\n\
12/1/2026 01:03:00.000-8  ARENA_MATCH_END,0,60,0,0\r\n\
12/1/2026 01:04:00.000-8  ARENA_MATCH_START,2167,42,3v3,1\r\n\
12/1/2026 01:05:00.000-8  ARENA_MATCH_END,0,60,0,0\r\n";

        struct PanicGuard;
        impl Drop for PanicGuard {
            fn drop(&mut self) {
                TEST_PANIC_MAP_ID.with(|c| c.set(None));
            }
        }
        let _guard = PanicGuard;
        TEST_PANIC_MAP_ID.with(|c| c.set(Some(1911)));

        let mut tracker = LobbyProofTracker::default();
        let parsed = parse_reader_from(
            std::io::Cursor::new(log.as_bytes()),
            Path::new("panic-test.txt"),
            0,
            String::new(),
            &mut tracker,
        )
        .unwrap();
        assert_eq!(
            parsed.rows.len(),
            2,
            "rounds 1 and 3 must survive round 2 panic"
        );
        assert_eq!(parsed.rows[0].round.map_id, 1505);
        assert_eq!(parsed.rows[1].round.map_id, 2167);
        assert_eq!(parsed.warnings.len(), 1);
        assert!(parsed.warnings[0].contains("skipped round"));
        assert!(parsed.warnings[0].contains("injected round finish panic"));
    }

    #[test]
    fn p1_9_and_p2_5_shuffle_sixth_round_no_death_and_post_death_skip() {
        let mut log = String::from(
            "12/1/2026 01:00:00.000-8  COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7\r\n",
        );
        // Round 1: deciding death at 10s, followed by noisy post-death casts, then prep aura 32727
        log += "12/1/2026 01:00:01.000-8  ARENA_MATCH_START,1505,42,Rated Solo Shuffle,1\r\n";
        for (i, spec_id) in [254, 260, 264, 264, 103, 267].iter().enumerate() {
            let team = u8::from(i >= 3);
            log += &format!(
                "12/1/2026 01:00:01.000-8  COMBATANT_INFO,Player-{i},{team},{}{spec_id},[],(),[]\r\n",
                "0,".repeat(22)
            );
        }
        log += "12/1/2026 01:00:02.000-8  SPELL_CAST_SUCCESS,Player-0,\"P0\",0x511,0,Player-3,\"P3\",0x548,0,19434,\"Aimed Shot\",1\r\n";
        log += "12/1/2026 01:00:11.000-8  UNIT_DIED,0,nil,0,0,Player-3,\"P3\",0x548,0,0\r\n";
        log += "12/1/2026 01:00:13.000-8  SPELL_CAST_SUCCESS,Player-0,\"P0\",0x511,0,Player-4,\"P4\",0x548,0,19434,\"Aimed Shot\",1\r\n";
        log += "12/1/2026 01:00:15.000-8  SPELL_AURA_APPLIED,Player-0,\"P0\",0x511,0,Player-0,\"P0\",0x511,0,32727,\"Arena Preparation\",1,BUFF\r\n";
        // Round 2 (acting as final Shuffle round ending via ARENA_MATCH_END with NO death)
        log += "12/1/2026 01:01:00.000-8  ARENA_MATCH_START,1505,42,Rated Solo Shuffle,1\r\n";
        for (i, spec_id) in [254, 260, 264, 264, 103, 267].iter().enumerate() {
            let team = u8::from(i >= 3);
            log += &format!(
                "12/1/2026 01:01:00.000-8  COMBATANT_INFO,Player-{i},{team},{}{spec_id},[],(),[]\r\n",
                "0,".repeat(22)
            );
        }
        log += "12/1/2026 01:01:02.000-8  SPELL_CAST_SUCCESS,Player-0,\"P0\",0x511,0,Player-3,\"P3\",0x548,0,19434,\"Aimed Shot\",1\r\n";
        log += "12/1/2026 01:01:20.000-8  ARENA_MATCH_END,0,80,0,0\r\n";

        let mut segs = Vec::new();
        parse_reader_each_from(
            std::io::Cursor::new(log.as_bytes()),
            Path::new("shuffle.txt"),
            0,
            String::new(),
            |s| segs.push(s),
        )
        .unwrap();
        assert_eq!(segs.len(), 2);
        // P2-5: Post-death cast at +12s (01:00:13) was skipped, while prep and replay.end were kept.
        assert!(
            segs[0].prep,
            "prep aura 32727 after death must still be recognized"
        );
        assert!(
            segs[0].events.iter().all(|e| e.at <= 10_000),
            "post-death Shuffle events must not be stored"
        );
        let mut tracker = LobbyProofTracker::default();
        let r1 = segs.remove(0).finish(&mut tracker).round;
        assert!(r1.complete);
        assert_eq!(r1.result, Outcome::Win);
        assert_eq!(r1.duration_ms, 10_000);
        assert!(r1.replay.end > r1.replay.start);

        // P1-9: Final Shuffle round ending with ARENA_MATCH_END and no death has complete == true, has_end == true, result == Unknown.
        let r2 = segs.remove(0).finish(&mut tracker).round;
        assert!(r2.has_end);
        assert!(
            r2.complete,
            "Shuffle round with has_end must be marked complete"
        );
        assert_eq!(r2.result, Outcome::Unknown);
    }

    #[test]
    #[ignore]
    fn bench_stage2_hotspots() {
        use std::time::Instant;

        fn median_ms(mut samples: Vec<f64>) -> f64 {
            samples.sort_by(|a, b| a.total_cmp(b));
            samples[samples.len() / 2]
        }

        fn parse_only(path: &Path) -> Vec<Segment> {
            let reader = BufReader::with_capacity(256 * 1024, File::open(path).unwrap());
            let mut segs = Vec::new();
            parse_reader_each_from(reader, path, 0, String::new(), |s| segs.push(s)).unwrap();
            segs
        }

        let runs: usize = std::env::var("STAGE2_BENCH_RUNS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(7);

        for (label, var) in [
            ("FixtureA", "STAGE2_BENCH_FIXTURE_A"),
            ("FixtureB", "STAGE2_BENCH_FIXTURE_B"),
        ] {
            let Ok(p) = std::env::var(var) else { continue };
            let path = PathBuf::from(&p);
            let bytes = std::fs::metadata(&path).unwrap().len() as f64;
            let mb = bytes / 1_000_000.0;

            // Warmup (loads DATA / LazyLock tables & OS page cache)
            let warm_segs = parse_only(&path);
            let seg_count = warm_segs.len();
            let ev_count: usize = warm_segs.iter().map(|s| s.events.len()).sum();
            for s in &warm_segs {
                let _ = ledger::build(s);
            }
            let mut warm_tracker = LobbyProofTracker::default();
            for s in warm_segs {
                let _ = s.finish(&mut warm_tracker);
            }
            let db_dir = std::env::temp_dir().join(format!(
                "stage2-pvp-benchdb-{}-{}",
                label,
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&db_dir);
            std::fs::create_dir_all(&db_dir).unwrap();
            {
                let db = db_dir.join("warm.sqlite");
                let _ = crate::import_to_db(&path, &db).unwrap();
                let _ = std::fs::remove_file(&db);
            }

            let mut t_parse_only = Vec::with_capacity(runs);
            let mut t_ledger = Vec::with_capacity(runs);
            let mut t_analyze = Vec::with_capacity(runs);
            let mut t_parse_full = Vec::with_capacity(runs);
            let mut t_import_db = Vec::with_capacity(runs);

            for i in 0..runs {
                let t0 = Instant::now();
                let segs = parse_only(&path);
                let dt_parse = t0.elapsed().as_secs_f64() * 1000.0;
                t_parse_only.push(dt_parse);

                let t1 = Instant::now();
                let mut total_ctrl = 0usize;
                for s in &segs {
                    let l = ledger::build(s);
                    total_ctrl += l.control_intervals.len();
                }
                let dt_ledger = t1.elapsed().as_secs_f64() * 1000.0;
                std::hint::black_box(total_ctrl);
                t_ledger.push(dt_ledger);

                let t2 = Instant::now();
                let mut total_findings = 0usize;
                let mut tracker = LobbyProofTracker::default();
                for s in segs {
                    let st = s.finish(&mut tracker);
                    total_findings += st.round.findings.len();
                }
                let dt_analyze = t2.elapsed().as_secs_f64() * 1000.0;
                std::hint::black_box(total_findings);
                t_analyze.push(dt_analyze);

                let t3 = Instant::now();
                let mut full_tracker = LobbyProofTracker::default();
                let parsed = parse_with_tracker(&path, &mut full_tracker).unwrap();
                let dt_full = t3.elapsed().as_secs_f64() * 1000.0;
                std::hint::black_box(parsed.rows.len());
                t_parse_full.push(dt_full);

                let db = db_dir.join(format!("run-{i}.sqlite"));
                let _ = std::fs::remove_file(&db);
                let t4 = Instant::now();
                let sum = crate::import_to_db(&path, &db).unwrap();
                let dt_db = t4.elapsed().as_secs_f64() * 1000.0;
                std::hint::black_box(sum.files);
                t_import_db.push(dt_db);
                let _ = std::fs::remove_file(&db);
            }

            let _ = std::fs::remove_dir_all(&db_dir);

            let m_po = median_ms(t_parse_only);
            let m_lb = median_ms(t_ledger);
            let m_an = median_ms(t_analyze);
            let m_pf = median_ms(t_parse_full);
            let m_db = median_ms(t_import_db);

            println!(
                "{label} ({mb:.2} MB, {seg_count} segs, {ev_count} events, median of {runs} runs):"
            );
            println!(
                "  parse_only    : {m_po:7.2} ms  ({:7.1} MB/s)",
                mb / (m_po / 1000.0)
            );
            println!(
                "  ledger::build : {m_lb:7.2} ms  ({:7.1} MB/s)",
                mb / (m_lb / 1000.0)
            );
            println!(
                "  analyze(fin)  : {m_an:7.2} ms  ({:7.1} MB/s)",
                mb / (m_an / 1000.0)
            );
            println!(
                "  parse+analyze : {m_pf:7.2} ms  ({:7.1} MB/s)",
                mb / (m_pf / 1000.0)
            );
            println!(
                "  import_to_db  : {m_db:7.2} ms  ({:7.1} MB/s)",
                mb / (m_db / 1000.0)
            );
        }
    }

    #[test]
    fn f6_spell_summon_zero_guid_guard_and_gs_proc_heal_retention() {
        let mut seg = Segment {
            start: stamp("12/27/2026 11:00:00.000-8").unwrap(),
            ..Default::default()
        };
        seg.line(
            "12/27/2026 11:00:00.000-8",
            "COMBATANT_INFO,Player-0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,257,[],(0),[]",
            100,
        );
        // Zero-GUID SPELL_SUMMON must NOT insert NO_UNIT into seg.owners.
        seg.line(
            "12/27/2026 11:00:01.000-8",
            "SPELL_SUMMON,Player-0,\"Healer\",0x511,0x0,0000000000000000,nil,0x80000000,0x80000000,123,\"Summon\",0x2",
            200,
        );
        assert!(
            !seg.owners.contains_key(&NO_UNIT),
            "zero-GUID SPELL_SUMMON must never map NO_UNIT in owners"
        );
        // Real summoned creature GUID still maps to its player owner.
        seg.line(
            "12/27/2026 11:00:02.000-8",
            "SPELL_SUMMON,Player-0,\"Healer\",0x511,0x0,Creature-0-1-2-3-4-5,\"Psyfiend\",0x2111,0x0,211522,\"Psyfiend\",0x20",
            300,
        );
        let pet_uid = seg.guids.get("Creature-0-1-2-3-4-5").expect("pet interned");
        assert_eq!(seg.owners.get(&pet_uid), seg.guids.get("Player-0").as_ref());

        // SPELL_HEAL for 48153 (Guardian Spirit proc) is retained; routine SPELL_HEAL (2061) is skipped.
        seg.line(
            "12/27/2026 11:00:03.000-8",
            "SPELL_HEAL,Player-0,\"Healer\",0x511,0x0,Player-0,\"Healer\",0x511,0x0,2061,\"Flash Heal\",0x2,0000000000000000,0000000000000000,0,0,0,0,0,0,0,0,0,0,0,0,0.0,0.0,0,0,0,50000,50000,0,0,nil",
            400,
        );
        seg.line(
            "12/27/2026 11:00:04.000-8",
            "SPELL_HEAL,Player-0,\"Healer\",0x511,0x0,Player-0,\"Healer\",0x511,0x0,48153,\"Guardian Spirit\",0x2,0000000000000000,0000000000000000,0,0,0,0,0,0,0,0,0,0,0,0,0.0,0.0,0,0,0,250000,250000,0,0,nil",
            500,
        );
        assert!(
            seg.events.iter().all(|e| e.id != 2061),
            "routine SPELL_HEAL 2061 must not be retained as an event"
        );
        assert!(
            seg.events
                .iter()
                .any(|e| e.kind == EventKind::SpellHeal && e.id == 48153 && e.at == 4_000),
            "Guardian Spirit proc SPELL_HEAL 48153 must be retained"
        );
    }
}
