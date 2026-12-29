//! Compact persisted 4-track timeline summary (`RULE_VERSION >= 8`).
//!
//! Built from raw `Segment.events` + `Ledger` across the full round duration (`0..=duration_ms`),
//! independent of `analyze.rs`'s first-death clamp so multi-death Battleground and Blitz rounds
//! retain every death, offensive burst, defensive press, CC/DR window, and HP trajectory.

use super::*;
use classes::{SpellCategory, SpellDef};
use parse::{Event, EventKind, NO_UNIT, Segment, UnitId};

const MERGE_WINDOW_MS: u32 = 1_500;
const CAST_FALLBACK_OFFENSE_MS: u32 = 10_000;
const CAST_DEDUP_MS: u32 = 250;
const HP_MIN_DELTA_PCT: u8 = 3;
const HP_MIN_DT_MS: u32 = 2_000;
const HP_DEATH_WINDOW_MS: u32 = 5_000;
const MAX_HP_POINTS: usize = 600;
const GOOD_TRADE_PRE_MS: u32 = 1_500;
const GOOD_TRADE_POST_MS: u32 = 8_000;
const GOOD_TRADE_SURVIVE_MS: u32 = 5_000;
const GOOD_TRADE_BURST_COLLAPSE_MS: u32 = 2_500;
const GOOD_TRADE_MAJOR_CD_MS: u32 = 30_000;
const GOOD_TRADE_TRINKET_CC_TOL_MS: u32 = 100;
const MAX_GOOD_TRADES: usize = 6;

/// Kind of player defensive marker persisted on Track 2.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TimelineDefensiveKind {
    #[default]
    Defense,
    Trinket,
}

/// Enemy offensive cooldown band persisted for Track 1.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TimelineBand {
    pub start_ms: u32,
    pub end_ms: u32,
    pub spell_id: u32,
    pub spell_name: String,
    pub caster_class: String,
    pub caster_spec_id: u32,
}

/// Owner defensive or trinket press persisted for Track 2.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TimelineDefensive {
    pub at_ms: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_ms: Option<u32>,
    pub spell_id: u32,
    pub spell_name: String,
    pub kind: TimelineDefensiveKind,
}

/// Crowd-control interval on owner or ally healer persisted for Track 3.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TimelineCc {
    pub start_ms: u32,
    pub end_ms: u32,
    pub spell_name: String,
    pub category: String,
    /// Diminishing-returns step applied (`0` = full `1/1`, `1` = half `1/2`, `2+` = quarter `1/4`).
    pub dr_step: u8,
    pub on_healer: bool,
    pub broken: bool,
}

/// Positive defensive trade detected when owner answers an enemy burst aimed at them and survives.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GoodTrade {
    pub at_ms: u32,
    pub reaction_ms: i32,
    pub defensive_spell: String,
    pub enemy_spells: Vec<String>,
}

/// Compact persisted 4-track timeline summary stored on `Round` at `RULE_VERSION >= 8`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TimelineSummary {
    pub owner_deaths: Vec<u32>,
    pub enemy_offensives: Vec<TimelineBand>,
    pub player_defensives: Vec<TimelineDefensive>,
    pub cc_windows: Vec<TimelineCc>,
    pub owner_hp_curve: Vec<(u32, u8)>,
    pub good_trades: Vec<GoodTrade>,
}

#[derive(Clone, Debug)]
struct RawOffense {
    caster: UnitId,
    spell_id: u32,
    spell_name: String,
    caster_class: String,
    caster_spec_id: u32,
    start_ms: u32,
    end_ms: u32,
    from_aura: bool,
}

/// Deduped enemy offensive window carrying internal `caster` identity for `GoodTrade` attribution.
#[derive(Clone, Debug)]
pub(crate) struct ResolvedEnemyOffense {
    pub caster: UnitId,
    pub band: TimelineBand,
}

/// Build the full-duration `TimelineSummary` for a round from raw `Segment.events` and `Ledger`.
pub(crate) fn build(s: &Segment, ledger: &ledger::Ledger) -> TimelineSummary {
    let owner_deaths = collect_owner_deaths(s);
    let enemy_offenses = collect_enemy_offenses(s);
    let player_defensives = collect_player_defensives(s, ledger);
    let cc_windows = collect_cc_windows(s, ledger);
    let owner_hp_curve = ledger
        .health_samples
        .get(&s.me)
        .map(|samples| downsample_hp_curve(samples, &owner_deaths))
        .unwrap_or_default();
    let good_trades = detect_good_trades(
        s,
        ledger,
        &enemy_offenses,
        &player_defensives,
        &owner_deaths,
    );

    TimelineSummary {
        owner_deaths,
        enemy_offensives: enemy_offenses.into_iter().map(|o| o.band).collect(),
        player_defensives,
        cc_windows,
        owner_hp_curve,
        good_trades,
    }
}

/// Collect every real owner death across the full round strictly via `e.player_death && e.dst == s.me`.
/// This excludes Hunter Feign Death (`UNIT_DIED` with `unconsciousOnDeath = 1`) and includes
/// Holy Priest Spirit of Redemption (`211319`).
fn collect_owner_deaths(s: &Segment) -> Vec<u32> {
    let mut deaths: Vec<u32> = s
        .events
        .iter()
        .filter(|e| e.player_death && e.dst == s.me)
        .map(|e| e.at)
        .collect();
    deaths.sort_unstable();
    deaths.dedup();
    deaths
}

fn cap_to_round(end_ms: u32, duration_ms: u32, start_ms: u32) -> u32 {
    if duration_ms > 0 {
        end_ms.min(duration_ms).max(start_ms)
    } else {
        end_ms.max(start_ms)
    }
}

/// Collect and deduplicate enemy offensive windows from full-duration `s.events`.
/// Collapses cast + aura pairs sharing `(caster, spell_id)` when overlapping or within `1_500 ms`;
/// aura span always wins over cast-only pulse.
pub(crate) fn collect_enemy_offenses(s: &Segment) -> Vec<ResolvedEnemyOffense> {
    let owner_team = s.players.get(&s.me).map_or(0, |p| p.team);
    let mut open_auras: BTreeMap<(UnitId, u32), (u32, &'static SpellDef, u32)> = BTreeMap::new();
    let mut raw: Vec<RawOffense> = Vec::new();

    for e in &s.events {
        let is_aura = matches!(
            e.kind,
            EventKind::SpellAuraApplied | EventKind::SpellAuraRemoved
        );
        if !is_aura && e.kind != EventKind::SpellCastSuccess {
            continue;
        }
        let src_owner = ledger::resolve_owner(s, e.src);
        if e.kind != EventKind::SpellCastSuccess && e.dst != src_owner {
            continue;
        }
        let Some(caster_p) = s.players.get(&src_owner) else {
            continue;
        };
        if caster_p.team == owner_team {
            continue;
        }
        let Some(spell) = classes::find_spell_by_cast(e.id) else {
            continue;
        };
        if spell.category != SpellCategory::Offense || spell.cd_ms < 30_000 || spell.situational {
            continue;
        }

        match e.kind {
            EventKind::SpellAuraApplied => {
                open_auras
                    .entry((src_owner, spell.id))
                    .or_insert((e.at, spell, caster_p.spec));
            }
            EventKind::SpellAuraRemoved => {
                if let Some((start_ms, sp, spec_id)) = open_auras.remove(&(src_owner, spell.id)) {
                    let caster_spec = classes::spec(spec_id);
                    raw.push(RawOffense {
                        caster: src_owner,
                        spell_id: sp.id,
                        spell_name: sp.name.to_string(),
                        caster_class: caster_spec.class,
                        caster_spec_id: spec_id,
                        start_ms,
                        end_ms: e.at.max(start_ms),
                        from_aura: true,
                    });
                }
            }
            EventKind::SpellCastSuccess => {
                let caster_spec = classes::spec(caster_p.spec);
                raw.push(RawOffense {
                    caster: src_owner,
                    spell_id: spell.id,
                    spell_name: spell.name.to_string(),
                    caster_class: caster_spec.class,
                    caster_spec_id: caster_p.spec,
                    start_ms: e.at,
                    end_ms: cap_to_round(
                        e.at.saturating_add(CAST_FALLBACK_OFFENSE_MS),
                        s.r.duration_ms,
                        e.at,
                    ),
                    from_aura: false,
                });
            }
            _ => {}
        }
    }

    for ((caster, _), (start_ms, sp, spec_id)) in open_auras {
        let caster_spec = classes::spec(spec_id);
        raw.push(RawOffense {
            caster,
            spell_id: sp.id,
            spell_name: sp.name.to_string(),
            caster_class: caster_spec.class,
            caster_spec_id: spec_id,
            start_ms,
            end_ms: cap_to_round(s.r.duration_ms, s.r.duration_ms, start_ms),
            from_aura: true,
        });
    }

    dedup_enemy_offenses(raw)
}

fn spans_overlap_or_near(a_start: u32, a_end: u32, b_start: u32, b_end: u32) -> bool {
    (a_start <= b_end && b_start <= a_end) || a_start.abs_diff(b_start) <= MERGE_WINDOW_MS
}

fn dedup_enemy_offenses(raw: Vec<RawOffense>) -> Vec<ResolvedEnemyOffense> {
    let mut by_key: BTreeMap<(UnitId, u32), Vec<RawOffense>> = BTreeMap::new();
    for item in raw {
        by_key
            .entry((item.caster, item.spell_id))
            .or_default()
            .push(item);
    }

    let mut out = Vec::new();
    for (_, mut items) in by_key {
        // Process chronologically; at identical start times inspect aura first.
        items.sort_by_key(|x| (x.start_ms, !x.from_aura, x.end_ms));
        let mut merged: Vec<RawOffense> = Vec::new();
        for item in items {
            if let Some(prev) = merged.last_mut()
                && spans_overlap_or_near(prev.start_ms, prev.end_ms, item.start_ms, item.end_ms)
            {
                match (prev.from_aura, item.from_aura) {
                    // Aura span wins over cast-only pulse.
                    (true, false) => {}
                    (false, true) => {
                        *prev = item;
                    }
                    // Same provenance: merge overlapping/near spans.
                    (true, true) | (false, false) => {
                        prev.start_ms = prev.start_ms.min(item.start_ms);
                        prev.end_ms = prev.end_ms.max(item.end_ms);
                    }
                }
            } else {
                merged.push(item);
            }
        }
        for m in merged {
            out.push(ResolvedEnemyOffense {
                caster: m.caster,
                band: TimelineBand {
                    start_ms: m.start_ms,
                    end_ms: m.end_ms,
                    spell_id: m.spell_id,
                    spell_name: m.spell_name,
                    caster_class: m.caster_class,
                    caster_spec_id: m.caster_spec_id,
                },
            });
        }
    }

    out.sort_by_key(|o| (o.band.start_ms, o.band.spell_id, o.band.end_ms));
    out
}

fn is_owner_self_cast(s: &Segment, e: &Event, include_pet_casts: bool) -> bool {
    let src_ok = e.src == s.me
        || (include_pet_casts && s.owners.get(&e.src).is_some_and(|&owner| owner == s.me));
    src_ok && (e.dst == s.me || e.dst == NO_UNIT)
}

fn collect_player_defensives(s: &Segment, ledger: &ledger::Ledger) -> Vec<TimelineDefensive> {
    // 1. Aura spans from owner SaveAuraWindow (`caster == owner && target == owner`).
    let mut auras: Vec<TimelineDefensive> = ledger
        .save_auras
        .iter()
        .filter(|w| w.caster == s.me && w.target == s.me)
        .map(|w| TimelineDefensive {
            at_ms: w.start_ms,
            end_ms: Some(w.end_ms.max(w.start_ms)),
            spell_id: w.save_id,
            spell_name: w.name.clone(),
            kind: TimelineDefensiveKind::Defense,
        })
        .collect();
    auras.sort_by_key(|d| (d.spell_id, d.at_ms));
    let mut deduped_auras: Vec<TimelineDefensive> = Vec::with_capacity(auras.len());
    for aura in auras {
        if let Some(prev) = deduped_auras.last_mut()
            && prev.spell_id == aura.spell_id
            && spans_overlap_or_near(
                prev.at_ms,
                prev.end_ms.unwrap_or(prev.at_ms),
                aura.at_ms,
                aura.end_ms.unwrap_or(aura.at_ms),
            )
        {
            prev.at_ms = prev.at_ms.min(aura.at_ms);
            prev.end_ms = Some(
                prev.end_ms
                    .unwrap_or(prev.at_ms)
                    .max(aura.end_ms.unwrap_or(aura.at_ms)),
            );
        } else {
            deduped_auras.push(aura);
        }
    }

    // 2. Owner defensive & trinket casts over the full round (not clamped to `own_death`).
    let mut defense_casts: Vec<(u32, u32, String)> = Vec::new();
    let mut trinket_casts: Vec<(u32, u32, String)> = Vec::new();
    for e in &s.events {
        if !e.cast() {
            continue;
        }
        if let Some(spell) = classes::find_spell_by_cast(e.id) {
            if !is_owner_self_cast(s, e, spell.include_pet_casts) {
                continue;
            }
            match spell.category {
                SpellCategory::Defense => {
                    defense_casts.push((e.at, spell.id, spell.name.to_string()));
                }
                SpellCategory::Trinket => {
                    trinket_casts.push((e.at, spell.id, spell.name.to_string()));
                }
                _ => {}
            }
        } else if is_owner_self_cast(s, e, false)
            && let Some(save) = classes::all_death_saves()
                .iter()
                .find(|sv| sv.id == e.id || sv.shared_cast_ids.contains(&e.id))
        {
            defense_casts.push((e.at, save.id, save.name.to_string()));
        }
    }

    // Dedup rapid alias/pet duplicate casts within 250 ms per spell_id.
    defense_casts.sort_by_key(|(at, id, _)| (*id, *at));
    let mut clean_defense_casts: Vec<(u32, u32, String)> = Vec::new();
    for item in defense_casts {
        if let Some(prev) = clean_defense_casts.last()
            && prev.1 == item.1
            && item.0.saturating_sub(prev.0) <= CAST_DEDUP_MS
        {
            continue;
        }
        clean_defense_casts.push(item);
    }

    // Dedup trinkets once per cast timestamp (and within 250 ms).
    trinket_casts.sort_by_key(|(at, id, _)| (*at, *id));
    let mut clean_trinkets: Vec<TimelineDefensive> = Vec::new();
    for (at_ms, spell_id, spell_name) in trinket_casts {
        if let Some(prev) = clean_trinkets.last()
            && at_ms.saturating_sub(prev.at_ms) <= CAST_DEDUP_MS
        {
            continue;
        }
        clean_trinkets.push(TimelineDefensive {
            at_ms,
            end_ms: None,
            spell_id,
            spell_name,
            kind: TimelineDefensiveKind::Trinket,
        });
    }

    // 3. Merge defense casts against aura spans: `(spell_id / save_id)` within `1_500 ms` — aura wins.
    let mut out = deduped_auras;
    for (at_ms, spell_id, spell_name) in clean_defense_casts {
        let covered_by_aura = out.iter().any(|aura| {
            let same_spell = aura.spell_id == spell_id
                || classes::find_spell_by_cast(spell_id).is_some_and(|sp| {
                    sp.matches_cast(aura.spell_id) || sp.matches_aura(aura.spell_id)
                })
                || classes::all_death_saves().iter().any(|sv| {
                    sv.id == aura.spell_id
                        && (sv.id == spell_id
                            || sv.shared_cast_ids.contains(&spell_id)
                            || sv.aura_ids.contains(&spell_id))
                });
            same_spell && aura.at_ms.abs_diff(at_ms) <= MERGE_WINDOW_MS
        });
        if !covered_by_aura {
            out.push(TimelineDefensive {
                at_ms,
                end_ms: None,
                spell_id,
                spell_name,
                kind: TimelineDefensiveKind::Defense,
            });
        }
    }
    out.extend(clean_trinkets);
    out.sort_by_key(|d| (d.at_ms, d.spell_id));
    out
}

fn collect_cc_windows(s: &Segment, ledger: &ledger::Ledger) -> Vec<TimelineCc> {
    let owner_team = s.players.get(&s.me).map_or(0, |p| p.team);
    let mut out = Vec::new();
    for ci in &ledger.control_intervals {
        let on_healer = if ci.target == s.me {
            false
        } else if let Some(p) = s.players.get(&ci.target)
            && p.team == owner_team
            && classes::is_healer_spec(p.spec)
        {
            true
        } else {
            continue;
        };
        out.push(TimelineCc {
            start_ms: ci.start_ms,
            end_ms: ci.end_ms.max(ci.start_ms),
            spell_name: ci.spell_name.clone(),
            category: ci.category.singular().to_string(),
            dr_step: ci.dr_step_applied,
            on_healer,
            broken: ci.broken_at.is_some(),
        });
    }
    out.sort_by_key(|c| (c.start_ms, c.end_ms));
    out
}

/// Downsample owner HP samples (`(at_ms, cur, max)`) to `<= 600` `(at_ms, pct)` points,
/// skipping `max == 0` and pinning the first sample, last sample, and the lowest HP sample
/// within `5_000 ms` before every timestamp in `owner_deaths`.
pub(crate) fn downsample_hp_curve(
    samples: &[(u32, u32, u32)],
    owner_deaths: &[u32],
) -> Vec<(u32, u8)> {
    let raw: Vec<(u32, u8)> = samples
        .iter()
        .filter(|&&(_, _, max)| max > 0)
        .map(|&(at, cur, max)| {
            let pct = ((u64::from(cur) * 100) / u64::from(max)).min(100) as u8;
            (at, pct)
        })
        .collect();
    if raw.is_empty() {
        return Vec::new();
    }

    let mut pinned = BTreeSet::new();
    pinned.insert(0);
    pinned.insert(raw.len() - 1);

    for &death_at in owner_deaths {
        let min_idx = raw
            .iter()
            .enumerate()
            .filter(|&(_, &(at, _))| {
                at <= death_at && death_at.saturating_sub(at) <= HP_DEATH_WINDOW_MS
            })
            .min_by_key(|&(_, &(at, pct))| (pct, at))
            .map(|(idx, _)| idx);
        if let Some(idx) = min_idx {
            pinned.insert(idx);
        }
    }

    let mut kept: Vec<(u32, u8, bool)> = Vec::new();
    for (idx, &(at, pct)) in raw.iter().enumerate() {
        let is_pinned = pinned.contains(&idx);
        let take = if is_pinned {
            true
        } else if let Some(&(last_at, last_pct, _)) = kept.last() {
            pct.abs_diff(last_pct) >= HP_MIN_DELTA_PCT || at.saturating_sub(last_at) >= HP_MIN_DT_MS
        } else {
            true
        };
        if take {
            kept.push((at, pct, is_pinned));
        }
    }

    if kept.len() <= MAX_HP_POINTS {
        return kept.into_iter().map(|(at, pct, _)| (at, pct)).collect();
    }

    let pinned_count = kept.iter().filter(|x| x.2).count();
    if pinned_count >= MAX_HP_POINTS {
        return kept
            .into_iter()
            .filter(|x| x.2)
            .take(MAX_HP_POINTS)
            .map(|(at, pct, _)| (at, pct))
            .collect();
    }

    let budget = MAX_HP_POINTS - pinned_count;
    let non_pinned_indices: Vec<usize> = kept
        .iter()
        .enumerate()
        .filter_map(|(i, x)| (!x.2).then_some(i))
        .collect();
    let mut chosen_non_pinned = BTreeSet::new();
    if budget > 0 && !non_pinned_indices.is_empty() {
        let n = non_pinned_indices.len();
        if budget >= n {
            chosen_non_pinned.extend(non_pinned_indices);
        } else {
            for k in 0..budget {
                let pos = (k * n) / budget;
                chosen_non_pinned.insert(non_pinned_indices[pos]);
            }
        }
    }

    kept.into_iter()
        .enumerate()
        .filter(|&(i, (_, _, is_pinned))| is_pinned || chosen_non_pinned.contains(&i))
        .map(|(_, (at, pct, _))| (at, pct))
        .collect()
}

/// True when `d` is an eligible major self-defensive (`cd_ms >= 30_000`, `SaveAuraWindow` with
/// `caster == owner && target == owner`, or a `Trinket` that broke CC on owner during `offense`).
fn defensive_qualifies_for_good_trade(
    s: &Segment,
    ledger: &ledger::Ledger,
    d: &TimelineDefensive,
    offense: &TimelineBand,
) -> bool {
    match d.kind {
        TimelineDefensiveKind::Defense => {
            let from_self_save_aura = d.end_ms.is_some()
                && ledger.save_auras.iter().any(|w| {
                    w.caster == s.me
                        && w.target == s.me
                        && w.save_id == d.spell_id
                        && w.start_ms.abs_diff(d.at_ms) <= MERGE_WINDOW_MS
                        && w.cd_ms >= GOOD_TRADE_MAJOR_CD_MS
                });
            if from_self_save_aura {
                return true;
            }
            let is_major_spell = classes::find_spell_by_cast(d.spell_id).is_some_and(|sp| {
                sp.category == SpellCategory::Defense && sp.cd_ms >= GOOD_TRADE_MAJOR_CD_MS
            }) || classes::all_death_saves()
                .iter()
                .any(|sv| sv.id == d.spell_id && sv.cd_ms >= GOOD_TRADE_MAJOR_CD_MS);
            if !is_major_spell {
                return false;
            }
            // Require explicit owner-as-caster AND owner-or-self target in `s.events`.
            s.events.iter().any(|e| {
                e.cast()
                    && e.src == s.me
                    && (e.dst == s.me || e.dst == NO_UNIT)
                    && e.at.abs_diff(d.at_ms) <= MERGE_WINDOW_MS
                    && (e.id == d.spell_id
                        || classes::find_spell_by_cast(e.id).is_some_and(|sp| sp.id == d.spell_id)
                        || classes::all_death_saves()
                            .iter()
                            .any(|sv| sv.id == d.spell_id && sv.shared_cast_ids.contains(&e.id)))
            })
        }
        TimelineDefensiveKind::Trinket => {
            let owner_self_cast = s.events.iter().any(|e| {
                e.cast()
                    && e.src == s.me
                    && (e.dst == s.me || e.dst == NO_UNIT)
                    && e.at == d.at_ms
                    && classes::find_spell_by_cast(e.id)
                        .is_some_and(|sp| sp.category == SpellCategory::Trinket)
            });
            if !owner_self_cast {
                return false;
            }
            // Must actually clear an owner CC that overlapped the enemy offensive window.
            let cleared_in_ledger = ledger.control_intervals.iter().any(|ci| {
                ci.target == s.me
                    && !ci.capped
                    && ci.end_ms.abs_diff(d.at_ms) <= GOOD_TRADE_TRINKET_CC_TOL_MS
                    && ci.start_ms <= offense.end_ms
                    && ci.end_ms >= offense.start_ms
            });
            let cleared_in_control = s.r.control.iter().any(|c| {
                let c_end = c.at_ms.saturating_add(c.duration_ms);
                !c.clipped
                    && c_end.abs_diff(d.at_ms) <= GOOD_TRADE_TRINKET_CC_TOL_MS
                    && c.at_ms <= offense.end_ms
                    && c_end >= offense.start_ms
            });
            cleared_in_ledger || cleared_in_control
        }
    }
}

/// Detect noise-free positive defensive trades (`MT-F3`, `MT-F4`, `MT-F5`).
///
/// Fires ONLY when:
/// 1. `is_verified_build(&s.r.replay.build)` is true.
/// 2. An enemy `OffenseWindow` `O` exists (`O.team != owner_team`, deduped).
/// 3. Owner is BOTH caster AND target of a major defensive (`cd_ms >= 30_000`),
///    self `SaveAuraWindow`, or CC-removing `Trinket` during `O`.
/// 4. `t_def in [O.start_ms - 1_500, min(O.start_ms + 8_000, O.end_ms)]`
///    (and pre-burst `t_def < O.start_ms` requires `end_ms > Some(O.start_ms)`).
/// 5. `O.caster` (or its owned pet/guardian) dealt `damage > 0` to `owner` during
///    `[O.start_ms, t_def + 5_000]` AND no timestamp in `owner_deaths` falls inside
///    `[t_def, t_def + 5_000]`.
fn detect_good_trades(
    s: &Segment,
    ledger: &ledger::Ledger,
    enemy_offenses: &[ResolvedEnemyOffense],
    player_defensives: &[TimelineDefensive],
    owner_deaths: &[u32],
) -> Vec<GoodTrade> {
    if !is_verified_build(&s.r.replay.build)
        || enemy_offenses.is_empty()
        || player_defensives.is_empty()
    {
        return Vec::new();
    }

    struct Candidate {
        burst_start_ms: u32,
        burst_end_ms: u32,
        def_at_ms: u32,
        defensive_spell: String,
        enemy_spell: String,
    }

    let mut candidates: Vec<Candidate> = Vec::new();

    for offense in enemy_offenses {
        let o = &offense.band;
        let min_t = o.start_ms.saturating_sub(GOOD_TRADE_PRE_MS);
        let max_t = o.start_ms.saturating_add(GOOD_TRADE_POST_MS).min(o.end_ms);
        if min_t > max_t {
            continue;
        }

        // Earliest qualifying defensive for this enemy burst wins.
        let mut best_def: Option<&TimelineDefensive> = None;
        for d in player_defensives {
            let t_def = d.at_ms;
            if t_def < min_t || t_def > max_t {
                continue;
            }
            if t_def < o.start_ms && d.end_ms.is_none_or(|end| end <= o.start_ms) {
                continue;
            }
            if !defensive_qualifies_for_good_trade(s, ledger, d, o) {
                continue;
            }
            let window_end = t_def.saturating_add(GOOD_TRADE_SURVIVE_MS);
            let died = owner_deaths
                .iter()
                .any(|&death_at| death_at >= t_def && death_at <= window_end);
            if died {
                continue;
            }
            let enemy_damaged_owner = s.events.iter().any(|e| {
                e.at >= o.start_ms
                    && e.at <= window_end
                    && e.dst == s.me
                    && e.damage.is_some_and(|dmg| dmg > 0)
                    && ledger::resolve_owner(s, e.src) == offense.caster
            });
            if !enemy_damaged_owner {
                continue;
            }
            if best_def.is_none_or(|prev| d.at_ms < prev.at_ms) {
                best_def = Some(d);
            }
        }

        if let Some(d) = best_def {
            candidates.push(Candidate {
                burst_start_ms: o.start_ms,
                burst_end_ms: o.end_ms,
                def_at_ms: d.at_ms,
                defensive_spell: d.spell_name.clone(),
                enemy_spell: o.spell_name.clone(),
            });
        }
    }

    if candidates.is_empty() {
        return Vec::new();
    }

    candidates.sort_by_key(|c| (c.burst_start_ms, c.def_at_ms));

    struct Cluster {
        burst_start_ms: u32,
        burst_end_ms: u32,
        def_at_ms: u32,
        defensive_spell: String,
        enemy_spells: Vec<String>,
    }

    let mut clusters: Vec<Cluster> = Vec::new();
    for c in candidates {
        let same_cluster = clusters.last().is_some_and(|prev| {
            let near_start =
                c.burst_start_ms.abs_diff(prev.burst_start_ms) <= GOOD_TRADE_BURST_COLLAPSE_MS;
            let same_press =
                c.def_at_ms == prev.def_at_ms && c.defensive_spell == prev.defensive_spell;
            near_start || same_press
        });
        if same_cluster {
            let prev = clusters.last_mut().unwrap();
            prev.burst_start_ms = prev.burst_start_ms.min(c.burst_start_ms);
            prev.burst_end_ms = prev.burst_end_ms.max(c.burst_end_ms);
            if c.def_at_ms < prev.def_at_ms {
                prev.def_at_ms = c.def_at_ms;
                prev.defensive_spell = c.defensive_spell;
            }
            if !prev.enemy_spells.contains(&c.enemy_spell) {
                prev.enemy_spells.push(c.enemy_spell);
            }
        } else {
            clusters.push(Cluster {
                burst_start_ms: c.burst_start_ms,
                burst_end_ms: c.burst_end_ms,
                def_at_ms: c.def_at_ms,
                defensive_spell: c.defensive_spell,
                enemy_spells: vec![c.enemy_spell],
            });
        }
    }

    let mut trades: Vec<GoodTrade> = clusters
        .into_iter()
        .map(|cl| GoodTrade {
            at_ms: cl.def_at_ms,
            reaction_ms: (i64::from(cl.def_at_ms) - i64::from(cl.burst_start_ms)) as i32,
            defensive_spell: cl.defensive_spell,
            enemy_spells: cl.enemy_spells,
        })
        .collect();
    trades.sort_by_key(|t| t.at_ms);
    trades.truncate(MAX_GOOD_TRADES);
    trades
}

#[cfg(test)]
mod tests {
    use super::*;
    use parse::Player;

    fn make_base_segment(duration_ms: u32, bracket: Bracket) -> (Segment, UnitId, UnitId, UnitId) {
        let mut s = Segment::default();
        s.r.duration_ms = duration_ms;
        s.r.bracket = bracket;
        s.r.replay.build = SUPPORTED_BUILD.to_string();
        let me = s.guids.intern("Player-1-0001");
        let ally_healer = s.guids.intern("Player-1-0002");
        let enemy = s.guids.intern("Player-1-0003");
        s.me = me;
        s.players.insert(
            me,
            Player {
                team: 0,
                spec: 71, // Arms Warrior
                ..Default::default()
            },
        );
        s.players.insert(
            ally_healer,
            Player {
                team: 0,
                spec: 65, // Holy Paladin (healer)
                ..Default::default()
            },
        );
        s.players.insert(
            enemy,
            Player {
                team: 1,
                spec: 70, // Retribution Paladin
                ..Default::default()
            },
        );
        (s, me, ally_healer, enemy)
    }

    #[test]
    fn rule_version_is_9_and_legacy_v7_round_deserializes_with_timeline_none() {
        assert_eq!(RULE_VERSION, 10);
        assert_eq!(DATA_REVISION, 5);
        let legacy_json = r#"{
            "id": "1764550800000-1505-3v3",
            "date": "2026-01-01",
            "bracket": "3v3",
            "map": "Nagrand Arena",
            "map_id": 1505,
            "duration_ms": 60000,
            "active_ms": 55000,
            "complete": true,
            "has_end": true,
            "result": "Win",
            "reason": "",
            "own": {"id": 71, "class": "Warrior", "name": "Arms"},
            "allies": [],
            "enemies": [],
            "team_mmr": null,
            "replay": {"file": "", "start": 0, "end": 0, "build": "12.1.7"},
            "kicks": [],
            "possible": [],
            "cooldowns": [],
            "control": [],
            "control_ms": 0,
            "trinkets": [],
            "death": null,
            "rules": [7, 5],
            "findings": []
        }"#;
        let round: Round = serde_json::from_str(legacy_json).expect("v7 round json parses");
        assert_eq!(round.rules, (7, 5));
        assert!(round.timeline.is_none());

        // Partial TimelineSummary JSON with missing fields succeeds via #[serde(default)].
        let partial: TimelineSummary = serde_json::from_str("{}").expect("empty summary defaults");
        assert!(partial.owner_deaths.is_empty());
        assert!(partial.enemy_offensives.is_empty());
        assert!(partial.player_defensives.is_empty());
        assert!(partial.cc_windows.is_empty());
        assert!(partial.owner_hp_curve.is_empty());
        assert!(partial.good_trades.is_empty());
    }

    #[test]
    fn feign_death_excluded_and_spirit_of_redemption_included_in_owner_deaths() {
        let (mut s, me, _, _) = make_base_segment(120_000, Bracket::Blitz);
        // Hunter Feign Death emits UNIT_DIED with player_death == false (`unconsciousOnDeath = 1`).
        s.events.push(Event {
            at: 20_000,
            kind: EventKind::UnitDied,
            dst: me,
            player_death: false,
            ..Default::default()
        });
        // Holy Priest Spirit of Redemption (211319) sets player_death == true.
        s.events.push(Event {
            at: 50_000,
            kind: EventKind::SpellAuraApplied,
            dst: me,
            id: 211319,
            name: "Spirit of Redemption".into(),
            player_death: true,
            ..Default::default()
        });
        // Real second death.
        s.events.push(Event {
            at: 95_000,
            kind: EventKind::UnitDied,
            dst: me,
            player_death: true,
            ..Default::default()
        });

        let ledger = ledger::build(&s);
        let summary = build(&s, &ledger);
        assert_eq!(
            summary.owner_deaths,
            vec![50_000, 95_000],
            "Feign Death must be excluded while real death and Spirit of Redemption are retained"
        );
    }

    #[test]
    fn enemy_offense_and_player_defensive_aura_wins_dedup_and_cast_only_end_none() {
        let (mut s, me, _, enemy) = make_base_segment(90_000, Bracket::Arena3v3);
        // Enemy Avenging Wrath (31884): cast at 10_000 (fallback 10s -> 20_000) + aura 10_050..30_050.
        // Aura span MUST win over the cast-only 10s pulse.
        s.events.push(Event {
            at: 10_000,
            kind: EventKind::SpellCastSuccess,
            src: enemy,
            dst: enemy,
            id: 31884,
            name: "Avenging Wrath".into(),
            ..Default::default()
        });
        s.events.push(Event {
            at: 10_050,
            kind: EventKind::SpellAuraApplied,
            src: enemy,
            dst: enemy,
            id: 31884,
            name: "Avenging Wrath".into(),
            ..Default::default()
        });
        s.events.push(Event {
            at: 30_050,
            kind: EventKind::SpellAuraRemoved,
            src: enemy,
            dst: enemy,
            id: 31884,
            name: "Avenging Wrath".into(),
            ..Default::default()
        });

        // Owner Die by the Sword (118038): cast at 12_000 + SaveAuraWindow 12_050..20_050 -> aura wins.
        s.events.push(Event {
            at: 12_000,
            kind: EventKind::SpellCastSuccess,
            src: me,
            dst: me,
            id: 118038,
            name: "Die by the Sword".into(),
            ..Default::default()
        });
        s.events.push(Event {
            at: 12_050,
            kind: EventKind::SpellAuraApplied,
            src: me,
            dst: me,
            id: 118038,
            name: "Die by the Sword".into(),
            ..Default::default()
        });
        s.events.push(Event {
            at: 20_050,
            kind: EventKind::SpellAuraRemoved,
            src: me,
            dst: me,
            id: 118038,
            name: "Die by the Sword".into(),
            ..Default::default()
        });

        // Owner Shadowmeld (58984): cast-only defensive with no aura -> end_ms: None.
        s.events.push(Event {
            at: 40_000,
            kind: EventKind::SpellCastSuccess,
            src: me,
            dst: NO_UNIT,
            id: 58984,
            name: "Shadowmeld".into(),
            ..Default::default()
        });

        // Owner Gladiator's Medallion (336126): duplicate cast at same timestamp -> single Trinket entry.
        s.events.push(Event {
            at: 50_000,
            kind: EventKind::SpellCastSuccess,
            src: me,
            dst: me,
            id: 336126,
            name: "Gladiator's Medallion".into(),
            ..Default::default()
        });
        s.events.push(Event {
            at: 50_000,
            kind: EventKind::SpellCastSuccess,
            src: me,
            dst: me,
            id: 336126,
            name: "Gladiator's Medallion".into(),
            ..Default::default()
        });

        let ledger = ledger::build(&s);
        let summary = build(&s, &ledger);

        assert_eq!(summary.enemy_offensives.len(), 1);
        assert_eq!(summary.enemy_offensives[0].spell_id, 31884);
        assert_eq!(summary.enemy_offensives[0].start_ms, 10_050);
        assert_eq!(summary.enemy_offensives[0].end_ms, 30_050);
        assert_eq!(summary.enemy_offensives[0].caster_class, "Paladin");
        assert_eq!(summary.enemy_offensives[0].caster_spec_id, 70);

        assert_eq!(summary.player_defensives.len(), 3);
        assert_eq!(summary.player_defensives[0].spell_id, 118038);
        assert_eq!(summary.player_defensives[0].at_ms, 12_050);
        assert_eq!(summary.player_defensives[0].end_ms, Some(20_050));
        assert_eq!(
            summary.player_defensives[0].kind,
            TimelineDefensiveKind::Defense
        );

        assert_eq!(summary.player_defensives[1].spell_id, 58984);
        assert_eq!(summary.player_defensives[1].at_ms, 40_000);
        assert_eq!(summary.player_defensives[1].end_ms, None);
        assert_eq!(
            summary.player_defensives[1].kind,
            TimelineDefensiveKind::Defense
        );

        assert_eq!(summary.player_defensives[2].spell_id, 336126);
        assert_eq!(summary.player_defensives[2].at_ms, 50_000);
        assert_eq!(summary.player_defensives[2].end_ms, None);
        assert_eq!(
            summary.player_defensives[2].kind,
            TimelineDefensiveKind::Trinket
        );
    }

    #[test]
    fn cc_windows_capture_owner_and_ally_healer_with_singular_category() {
        let (mut s, me, ally_healer, enemy) = make_base_segment(60_000, Bracket::Arena3v3);
        let ally_dps = s.guids.intern("Player-1-0004");
        s.players.insert(
            ally_dps,
            Player {
                team: 0,
                spec: 72, // Fury Warrior (not healer)
                ..Default::default()
            },
        );

        // Stun (Hammer of Justice 853) on owner.
        s.events.push(Event {
            at: 5_000,
            kind: EventKind::SpellAuraApplied,
            src: enemy,
            dst: me,
            id: 853,
            name: "Hammer of Justice".into(),
            ..Default::default()
        });
        s.events.push(Event {
            at: 10_000,
            kind: EventKind::SpellAuraRemoved,
            src: enemy,
            dst: me,
            id: 853,
            name: "Hammer of Justice".into(),
            ..Default::default()
        });

        // Polymorph (118) on ally healer (broken early).
        s.events.push(Event {
            at: 15_000,
            kind: EventKind::SpellAuraApplied,
            src: enemy,
            dst: ally_healer,
            id: 118,
            name: "Polymorph".into(),
            ..Default::default()
        });
        s.events.push(Event {
            at: 17_000,
            kind: EventKind::SpellAuraBroken,
            src: enemy,
            dst: ally_healer,
            id: 118,
            name: "Polymorph".into(),
            ..Default::default()
        });
        s.events.push(Event {
            at: 17_050,
            kind: EventKind::SpellAuraRemoved,
            src: enemy,
            dst: ally_healer,
            id: 118,
            name: "Polymorph".into(),
            ..Default::default()
        });

        // Stun on non-healer ally DPS must be excluded.
        s.events.push(Event {
            at: 25_000,
            kind: EventKind::SpellAuraApplied,
            src: enemy,
            dst: ally_dps,
            id: 853,
            name: "Hammer of Justice".into(),
            ..Default::default()
        });
        s.events.push(Event {
            at: 30_000,
            kind: EventKind::SpellAuraRemoved,
            src: enemy,
            dst: ally_dps,
            id: 853,
            name: "Hammer of Justice".into(),
            ..Default::default()
        });

        let ledger = ledger::build(&s);
        let summary = build(&s, &ledger);
        assert_eq!(summary.cc_windows.len(), 2);

        assert_eq!(summary.cc_windows[0].spell_name, "Hammer of Justice");
        assert_eq!(summary.cc_windows[0].category, "stun");
        assert_eq!(summary.cc_windows[0].dr_step, 0);
        assert!(!summary.cc_windows[0].on_healer);
        assert!(!summary.cc_windows[0].broken);

        assert_eq!(summary.cc_windows[1].spell_name, "Polymorph");
        assert_eq!(summary.cc_windows[1].category, "incapacitate");
        assert_eq!(summary.cc_windows[1].dr_step, 0);
        assert!(summary.cc_windows[1].on_healer);
        assert!(summary.cc_windows[1].broken);
    }

    #[test]
    fn two_death_bg_fixture_preserves_full_duration_deaths_and_pre_death_hp_minima_under_600_cap() {
        // 15-minute Battleground Blitz round with 1,800 HP samples (one every 500 ms)
        // and two owner deaths at 180_000 ms and 720_000 ms, plus post-death-1 events.
        let duration_ms = 900_000;
        let (mut s, me, _, enemy) = make_base_segment(duration_ms, Bracket::Blitz);
        s.own_death = Some(180_000);

        for step in 0..=1_800u32 {
            let at = step * 500;
            // Create alternating HP swings so > 600 samples survive the delta filter before decimation.
            let mut cur = if step % 2 == 0 { 900_000 } else { 750_000 };
            if at == 178_500 {
                cur = 40_000; // 4% minimum inside [175_000, 180_000]
            } else if at == 717_500 {
                cur = 20_000; // 2% minimum inside [715_000, 720_000]
            }
            s.events.push(Event {
                at,
                kind: EventKind::SpellDamage,
                src: enemy,
                dst: me,
                adv_unit: me,
                health: Some((cur, 1_000_000)),
                ..Default::default()
            });
        }
        // Invalid max == 0 sample must be skipped.
        s.events.push(Event {
            at: 50_000,
            kind: EventKind::SpellDamage,
            src: enemy,
            dst: me,
            adv_unit: me,
            health: Some((500, 0)),
            ..Default::default()
        });
        // Two real deaths across the BG.
        s.events.push(Event {
            at: 180_000,
            kind: EventKind::UnitDied,
            dst: me,
            player_death: true,
            ..Default::default()
        });
        s.events.push(Event {
            at: 720_000,
            kind: EventKind::UnitDied,
            dst: me,
            player_death: true,
            ..Default::default()
        });
        // Defensive cast AFTER death 1 (at 500_000 ms) must still be recorded on full-duration timeline.
        s.events.push(Event {
            at: 500_000,
            kind: EventKind::SpellCastSuccess,
            src: me,
            dst: me,
            id: 118038,
            name: "Die by the Sword".into(),
            ..Default::default()
        });
        s.events.sort_by_key(|e| e.at);

        analyze::run(&mut s);
        let summary =
            s.r.timeline
                .as_ref()
                .expect("analyze::run populates TimelineSummary");

        assert_eq!(summary.owner_deaths, vec![180_000, 720_000]);
        assert!(
            summary
                .player_defensives
                .iter()
                .any(|d| d.spell_id == 118038 && d.at_ms == 500_000),
            "post-death-1 defensive must be retained in full-duration BG timeline"
        );
        assert!(
            summary.owner_hp_curve.len() <= 600,
            "HP curve must stay <= 600 points, got {}",
            summary.owner_hp_curve.len()
        );
        assert_eq!(summary.owner_hp_curve.first(), Some(&(0, 90)));
        assert_eq!(summary.owner_hp_curve.last(), Some(&(900_000, 90)));
        assert!(
            summary.owner_hp_curve.contains(&(178_500, 4)),
            "pre-death-1 HP minimum (178_500, 4%) must survive decimation"
        );
        assert!(
            summary.owner_hp_curve.contains(&(717_500, 2)),
            "pre-death-2 HP minimum (717_500, 2%) must survive decimation"
        );
    }

    fn push_enemy_burst(
        s: &mut Segment,
        enemy: UnitId,
        spell_id: u32,
        name: &str,
        start_ms: u32,
        end_ms: u32,
    ) {
        s.events.push(Event {
            at: start_ms,
            kind: EventKind::SpellAuraApplied,
            src: enemy,
            dst: enemy,
            id: spell_id,
            name: name.into(),
            ..Default::default()
        });
        s.events.push(Event {
            at: end_ms,
            kind: EventKind::SpellAuraRemoved,
            src: enemy,
            dst: enemy,
            id: spell_id,
            name: name.into(),
            ..Default::default()
        });
    }

    fn push_self_defensive_aura(
        s: &mut Segment,
        me: UnitId,
        spell_id: u32,
        name: &str,
        start_ms: u32,
        end_ms: u32,
    ) {
        s.events.push(Event {
            at: start_ms,
            kind: EventKind::SpellCastSuccess,
            src: me,
            dst: me,
            id: spell_id,
            name: name.into(),
            ..Default::default()
        });
        s.events.push(Event {
            at: start_ms,
            kind: EventKind::SpellAuraApplied,
            src: me,
            dst: me,
            id: spell_id,
            name: name.into(),
            ..Default::default()
        });
        s.events.push(Event {
            at: end_ms,
            kind: EventKind::SpellAuraRemoved,
            src: me,
            dst: me,
            id: spell_id,
            name: name.into(),
            ..Default::default()
        });
    }

    #[test]
    fn good_trade_positive_match_and_pet_damage_attribution() {
        let (mut s, me, _, enemy) = make_base_segment(90_000, Bracket::Arena3v3);
        let pet = s.guids.intern("Pet-0-0001");
        s.owners.insert(pet, enemy);

        push_enemy_burst(&mut s, enemy, 31884, "Avenging Wrath", 20_000, 40_000);
        // Enemy's owned pet damages owner inside [O.start, t_def + 5000].
        s.events.push(Event {
            at: 21_000,
            kind: EventKind::SpellDamage,
            src: pet,
            dst: me,
            damage: Some(120_000),
            ..Default::default()
        });
        push_self_defensive_aura(&mut s, me, 118038, "Die by the Sword", 21_500, 29_500);
        s.events.sort_by_key(|e| e.at);

        analyze::run(&mut s);
        let trades = &s.r.timeline.as_ref().unwrap().good_trades;
        assert_eq!(trades.len(), 1);
        assert_eq!(trades[0].at_ms, 21_500);
        assert_eq!(trades[0].reaction_ms, 1_500);
        assert_eq!(trades[0].defensive_spell, "Die by the Sword");
        assert_eq!(trades[0].enemy_spells, vec!["Avenging Wrath".to_string()]);
    }

    #[test]
    fn good_trade_pre_burst_requires_aura_overlap_past_burst_start() {
        // Case 1: Pre-burst defensive aura overlaps O.start (19_000..27_000 vs O.start 20_000) -> PASS.
        let (mut s, me, _, enemy) = make_base_segment(90_000, Bracket::Arena3v3);
        push_enemy_burst(&mut s, enemy, 31884, "Avenging Wrath", 20_000, 40_000);
        s.events.push(Event {
            at: 20_500,
            kind: EventKind::SpellDamage,
            src: enemy,
            dst: me,
            damage: Some(80_000),
            ..Default::default()
        });
        push_self_defensive_aura(&mut s, me, 118038, "Die by the Sword", 19_000, 27_000);
        s.events.sort_by_key(|e| e.at);
        analyze::run(&mut s);
        let trades = &s.r.timeline.as_ref().unwrap().good_trades;
        assert_eq!(trades.len(), 1);
        assert_eq!(trades[0].at_ms, 19_000);
        assert_eq!(trades[0].reaction_ms, -1_000);

        // Case 2: Pre-burst cast-only defensive (end_ms: None) does NOT overlap O.start -> REJECT.
        let (mut s2, me2, _, enemy2) = make_base_segment(90_000, Bracket::Arena3v3);
        push_enemy_burst(&mut s2, enemy2, 31884, "Avenging Wrath", 20_000, 40_000);
        s2.events.push(Event {
            at: 20_500,
            kind: EventKind::SpellDamage,
            src: enemy2,
            dst: me2,
            damage: Some(80_000),
            ..Default::default()
        });
        s2.events.push(Event {
            at: 19_000,
            kind: EventKind::SpellCastSuccess,
            src: me2,
            dst: me2,
            id: 58984,
            name: "Shadowmeld".into(),
            ..Default::default()
        });
        s2.events.sort_by_key(|e| e.at);
        analyze::run(&mut s2);
        assert!(
            s2.r.timeline.as_ref().unwrap().good_trades.is_empty(),
            "pre-burst press without end_ms > O.start_ms must not emit GoodTrade"
        );
    }

    #[test]
    fn good_trade_rejects_late_press_outside_min_of_8s_and_burst_end() {
        // Case A: Long burst (20s), defensive pressed at +8_500 ms -> REJECT.
        let (mut s, me, _, enemy) = make_base_segment(90_000, Bracket::Arena3v3);
        push_enemy_burst(&mut s, enemy, 31884, "Avenging Wrath", 10_000, 30_000);
        s.events.push(Event {
            at: 11_000,
            kind: EventKind::SpellDamage,
            src: enemy,
            dst: me,
            damage: Some(90_000),
            ..Default::default()
        });
        push_self_defensive_aura(&mut s, me, 118038, "Die by the Sword", 18_500, 26_500);
        s.events.sort_by_key(|e| e.at);
        analyze::run(&mut s);
        assert!(s.r.timeline.as_ref().unwrap().good_trades.is_empty());

        // Case B: Short burst (4s: 10_000..14_000), defensive pressed at 15_000 (< +8s but > O.end) -> REJECT.
        let (mut s2, me2, _, enemy2) = make_base_segment(90_000, Bracket::Arena3v3);
        push_enemy_burst(&mut s2, enemy2, 31884, "Avenging Wrath", 10_000, 14_000);
        s2.events.push(Event {
            at: 11_000,
            kind: EventKind::SpellDamage,
            src: enemy2,
            dst: me2,
            damage: Some(90_000),
            ..Default::default()
        });
        push_self_defensive_aura(&mut s2, me2, 118038, "Die by the Sword", 15_000, 23_000);
        s2.events.sort_by_key(|e| e.at);
        analyze::run(&mut s2);
        assert!(s2.r.timeline.as_ref().unwrap().good_trades.is_empty());
    }

    #[test]
    fn good_trade_rejects_when_owner_dies_within_5s_including_second_bg_death() {
        let (mut s, me, _, enemy) = make_base_segment(300_000, Bracket::Blitz);
        // Death #1 at 50_000 (unrelated).
        s.events.push(Event {
            at: 50_000,
            kind: EventKind::UnitDied,
            dst: me,
            player_death: true,
            ..Default::default()
        });
        // Post-death-1 burst at 150_000, defensive at 151_000, Death #2 at 154_500 (within 5s) -> REJECT.
        push_enemy_burst(&mut s, enemy, 31884, "Avenging Wrath", 150_000, 170_000);
        s.events.push(Event {
            at: 150_500,
            kind: EventKind::SpellDamage,
            src: enemy,
            dst: me,
            damage: Some(150_000),
            ..Default::default()
        });
        push_self_defensive_aura(&mut s, me, 118038, "Die by the Sword", 151_000, 159_000);
        s.events.push(Event {
            at: 154_500,
            kind: EventKind::UnitDied,
            dst: me,
            player_death: true,
            ..Default::default()
        });
        s.events.sort_by_key(|e| e.at);
        analyze::run(&mut s);
        assert!(
            s.r.timeline.as_ref().unwrap().good_trades.is_empty(),
            "dying within 5 s of defensive press (even on BG death #2) must reject GoodTrade"
        );
    }

    #[test]
    fn good_trade_collapses_overlapping_bursts_within_2500ms_and_caps_at_6() {
        // Part 1: Two overlapping enemy bursts 1_500 ms apart collapse into 1 GoodTrade,
        // earliest defensive wins.
        let (mut s, me, _, enemy1) = make_base_segment(90_000, Bracket::Arena3v3);
        let enemy2 = s.guids.intern("Player-1-0009");
        s.players.insert(
            enemy2,
            Player {
                team: 1,
                spec: 71, // Arms Warrior
                ..Default::default()
            },
        );
        push_enemy_burst(&mut s, enemy1, 31884, "Avenging Wrath", 20_000, 40_000);
        push_enemy_burst(&mut s, enemy2, 107574, "Avatar", 21_500, 41_500);
        s.events.push(Event {
            at: 20_500,
            kind: EventKind::SpellDamage,
            src: enemy1,
            dst: me,
            damage: Some(100_000),
            ..Default::default()
        });
        s.events.push(Event {
            at: 21_800,
            kind: EventKind::SpellDamage,
            src: enemy2,
            dst: me,
            damage: Some(110_000),
            ..Default::default()
        });
        push_self_defensive_aura(&mut s, me, 118038, "Die by the Sword", 22_000, 30_000);
        s.events.push(Event {
            at: 23_000,
            kind: EventKind::SpellCastSuccess,
            src: me,
            dst: me,
            id: 58984,
            name: "Shadowmeld".into(),
            ..Default::default()
        });
        s.events.sort_by_key(|e| e.at);
        analyze::run(&mut s);
        let trades = &s.r.timeline.as_ref().unwrap().good_trades;
        assert_eq!(trades.len(), 1);
        assert_eq!(trades[0].at_ms, 22_000);
        assert_eq!(trades[0].reaction_ms, 2_000);
        assert_eq!(trades[0].defensive_spell, "Die by the Sword");
        assert_eq!(
            trades[0].enemy_spells,
            vec!["Avenging Wrath".to_string(), "Avatar".to_string()]
        );

        // Part 2: 8 distinct bursts across a long BG round cap strictly at 6 GoodTrades.
        let (mut bg, me_bg, _, enemy_bg) = make_base_segment(900_000, Bracket::Blitz);
        for i in 0..8u32 {
            let t = 30_000 + i * 100_000;
            push_enemy_burst(&mut bg, enemy_bg, 31884, "Avenging Wrath", t, t + 15_000);
            bg.events.push(Event {
                at: t + 500,
                kind: EventKind::SpellDamage,
                src: enemy_bg,
                dst: me_bg,
                damage: Some(75_000),
                ..Default::default()
            });
            push_self_defensive_aura(
                &mut bg,
                me_bg,
                118038,
                "Die by the Sword",
                t + 1_000,
                t + 9_000,
            );
        }
        bg.events.sort_by_key(|e| e.at);
        analyze::run(&mut bg);
        assert_eq!(
            bg.r.timeline.as_ref().unwrap().good_trades.len(),
            6,
            "GoodTrade list must be capped at 6 per round"
        );
    }

    #[test]
    fn good_trade_mt_f4_negative_enemy_bursting_ally_only() {
        let (mut s, me, ally_healer, enemy) = make_base_segment(90_000, Bracket::Arena3v3);
        push_enemy_burst(&mut s, enemy, 31884, "Avenging Wrath", 20_000, 40_000);
        // Enemy damages ally_healer ONLY — zero damage to owner.
        s.events.push(Event {
            at: 21_000,
            kind: EventKind::SpellDamage,
            src: enemy,
            dst: ally_healer,
            damage: Some(150_000),
            ..Default::default()
        });
        push_self_defensive_aura(&mut s, me, 118038, "Die by the Sword", 21_500, 29_500);
        s.events.sort_by_key(|e| e.at);
        analyze::run(&mut s);
        assert!(
            s.r.timeline.as_ref().unwrap().good_trades.is_empty(),
            "MT-F4: enemy bursting someone else must NOT trigger GoodTrade"
        );
    }

    #[test]
    fn good_trade_mt_f4_negative_owner_external_cast_on_ally() {
        let (mut s, me, ally_healer, enemy) = make_base_segment(90_000, Bracket::Arena3v3);
        s.players.get_mut(&me).unwrap().spec = 70; // Retribution Paladin
        push_enemy_burst(&mut s, enemy, 31884, "Avenging Wrath", 20_000, 40_000);
        s.events.push(Event {
            at: 20_500,
            kind: EventKind::SpellDamage,
            src: enemy,
            dst: me,
            damage: Some(100_000),
            ..Default::default()
        });
        // Owner casts Blessing of Protection (1022) ON ALLY (e.dst == ally_healer != me).
        s.events.push(Event {
            at: 21_000,
            kind: EventKind::SpellCastSuccess,
            src: me,
            dst: ally_healer,
            id: 1022,
            name: "Blessing of Protection".into(),
            ..Default::default()
        });
        s.events.push(Event {
            at: 21_000,
            kind: EventKind::SpellAuraApplied,
            src: me,
            dst: ally_healer,
            id: 1022,
            name: "Blessing of Protection".into(),
            ..Default::default()
        });
        s.events.push(Event {
            at: 31_000,
            kind: EventKind::SpellAuraRemoved,
            src: me,
            dst: ally_healer,
            id: 1022,
            name: "Blessing of Protection".into(),
            ..Default::default()
        });
        s.events.sort_by_key(|e| e.at);
        analyze::run(&mut s);
        assert!(
            s.r.timeline.as_ref().unwrap().good_trades.is_empty(),
            "MT-F4: owner external cast on ally must NOT trigger GoodTrade"
        );
    }

    #[test]
    fn good_trade_mt_f4_negative_ally_external_credited_to_owner() {
        let (mut s, me, ally_healer, enemy) = make_base_segment(90_000, Bracket::Arena3v3);
        push_enemy_burst(&mut s, enemy, 31884, "Avenging Wrath", 20_000, 40_000);
        s.events.push(Event {
            at: 20_500,
            kind: EventKind::SpellDamage,
            src: enemy,
            dst: me,
            damage: Some(100_000),
            ..Default::default()
        });
        // Ally healer casts Blessing of Protection (1022) ON OWNER (e.src == ally_healer != me).
        s.events.push(Event {
            at: 21_000,
            kind: EventKind::SpellCastSuccess,
            src: ally_healer,
            dst: me,
            id: 1022,
            name: "Blessing of Protection".into(),
            ..Default::default()
        });
        s.events.push(Event {
            at: 21_000,
            kind: EventKind::SpellAuraApplied,
            src: ally_healer,
            dst: me,
            id: 1022,
            name: "Blessing of Protection".into(),
            ..Default::default()
        });
        s.events.push(Event {
            at: 31_000,
            kind: EventKind::SpellAuraRemoved,
            src: ally_healer,
            dst: me,
            id: 1022,
            name: "Blessing of Protection".into(),
            ..Default::default()
        });
        s.events.sort_by_key(|e| e.at);
        analyze::run(&mut s);
        assert!(
            s.r.timeline.as_ref().unwrap().good_trades.is_empty(),
            "MT-F4: ally external cast on owner must NOT trigger GoodTrade"
        );
    }

    #[test]
    fn good_trade_mt_f4_negative_unverified_build() {
        let (mut s, me, _, enemy) = make_base_segment(90_000, Bracket::Arena3v3);
        s.r.replay.build = "12.9.9".into(); // Unverified build
        push_enemy_burst(&mut s, enemy, 31884, "Avenging Wrath", 20_000, 40_000);
        s.events.push(Event {
            at: 21_000,
            kind: EventKind::SpellDamage,
            src: enemy,
            dst: me,
            damage: Some(120_000),
            ..Default::default()
        });
        push_self_defensive_aura(&mut s, me, 118038, "Die by the Sword", 21_500, 29_500);
        s.events.sort_by_key(|e| e.at);
        analyze::run(&mut s);
        assert!(
            s.r.timeline.as_ref().unwrap().good_trades.is_empty(),
            "MT-F4: unverified build must NOT trigger GoodTrade"
        );
    }

    #[test]
    fn good_trade_trinket_requires_cc_removal_during_burst() {
        let (mut s, me, _, enemy) = make_base_segment(90_000, Bracket::Arena3v3);
        push_enemy_burst(&mut s, enemy, 31884, "Avenging Wrath", 20_000, 40_000);
        s.events.push(Event {
            at: 20_200,
            kind: EventKind::SpellAuraApplied,
            src: enemy,
            dst: me,
            id: 853,
            name: "Hammer of Justice".into(),
            ..Default::default()
        });
        s.events.push(Event {
            at: 21_000,
            kind: EventKind::SpellDamage,
            src: enemy,
            dst: me,
            damage: Some(100_000),
            ..Default::default()
        });
        s.events.push(Event {
            at: 21_200,
            kind: EventKind::SpellCastSuccess,
            src: me,
            dst: me,
            id: 336126,
            name: "Gladiator's Medallion".into(),
            ..Default::default()
        });
        s.events.push(Event {
            at: 21_210,
            kind: EventKind::SpellAuraRemoved,
            src: enemy,
            dst: me,
            id: 853,
            name: "Hammer of Justice".into(),
            ..Default::default()
        });
        s.events.sort_by_key(|e| e.at);
        analyze::run(&mut s);
        let trades = &s.r.timeline.as_ref().unwrap().good_trades;
        assert_eq!(trades.len(), 1);
        assert_eq!(trades[0].defensive_spell, "Gladiator's Medallion");
        assert_eq!(trades[0].at_ms, 21_200);
    }

    #[test]
    fn good_trade_trinket_without_cc_removal_does_not_trigger() {
        let (mut s, me, _, enemy) = make_base_segment(90_000, Bracket::Arena3v3);
        push_enemy_burst(&mut s, enemy, 31884, "Avenging Wrath", 20_000, 40_000);
        s.events.push(Event {
            at: 21_000,
            kind: EventKind::SpellDamage,
            src: enemy,
            dst: me,
            damage: Some(100_000),
            ..Default::default()
        });
        // Owner presses Gladiator's Medallion during enemy burst while NOT in CC -> must NOT emit GoodTrade.
        s.events.push(Event {
            at: 21_200,
            kind: EventKind::SpellCastSuccess,
            src: me,
            dst: me,
            id: 336126,
            name: "Gladiator's Medallion".into(),
            ..Default::default()
        });
        s.events.sort_by_key(|e| e.at);
        analyze::run(&mut s);
        assert!(
            s.r.timeline.as_ref().unwrap().good_trades.is_empty(),
            "F4: Trinket cast without removing CC during enemy burst must NOT trigger GoodTrade"
        );
    }

    #[test]
    fn f1_zero_guid_self_defensives_and_trinkets_populate_timeline_and_good_trade() {
        let log = [
            "12/27/2026 11:00:00.000-8  COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7",
            "12/27/2026 11:00:01.000-8  ARENA_MATCH_START,572,42,2v2,1",
            "12/27/2026 11:00:01.000-8  COMBATANT_INFO,Player-1-0001,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,257,[(1,134849,1),(2,103748,1),(3,103755,1)],(215982),[(270605,639,())]",
            "12/27/2026 11:00:01.000-8  COMBATANT_INFO,Player-1-0002,1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,70,[],(0),[]",
            // Identify local owner via flags 0x511 on a zero-GUID no-target self-cast (Fade).
            "12/27/2026 11:00:05.000-8  SPELL_CAST_SUCCESS,Player-1-0001,\"Healer-Realm\",0x511,0x0,0000000000000000,nil,0x80000000,0x80000000,586,\"Fade\",0x2",
            // Enemy pops Avenging Wrath and hits Owner; Owner answers with no-target Apotheosis + Spirit of Redemption + Medallion + Divine Hymn + Shadowmeld.
            "12/27/2026 11:00:20.000-8  SPELL_CAST_SUCCESS,Player-1-0002,\"Enemy-Realm\",0x548,0x0,0000000000000000,nil,0x80000000,0x80000000,31884,\"Avenging Wrath\",0x2",
            "12/27/2026 11:00:20.000-8  SPELL_AURA_APPLIED,Player-1-0002,\"Enemy-Realm\",0x548,0x0,Player-1-0002,\"Enemy-Realm\",0x548,0x0,31884,\"Avenging Wrath\",0x2,BUFF",
            "12/27/2026 11:00:20.500-8  SPELL_DAMAGE,Player-1-0002,\"Enemy-Realm\",0x548,0x0,Player-1-0001,\"Healer-Realm\",0x511,0x0,255937,\"Wake of Ashes\",0x2,Player-1-0001,0000000000000000,700000,1000000,0,0,0,0,0,0,0,0,0,0,0.0,0.0,0,0,0,200000,0,-1,2,0,0,0,nil,nil,nil",
            "12/27/2026 11:00:21.000-8  SPELL_CAST_SUCCESS,Player-1-0001,\"Healer-Realm\",0x511,0x0,0000000000000000,nil,0x80000000,0x80000000,200183,\"Apotheosis\",0x2",
            "12/27/2026 11:00:35.000-8  SPELL_AURA_REMOVED,Player-1-0002,\"Enemy-Realm\",0x548,0x0,Player-1-0002,\"Enemy-Realm\",0x548,0x0,31884,\"Avenging Wrath\",0x2,BUFF",
            "12/27/2026 11:00:40.000-8  SPELL_CAST_SUCCESS,Player-1-0001,\"Healer-Realm\",0x511,0x0,0000000000000000,nil,0x80000000,0x80000000,215769,\"Spirit of Redemption\",0x2",
            "12/27/2026 11:00:50.000-8  SPELL_CAST_SUCCESS,Player-1-0001,\"Healer-Realm\",0x511,0x0,0000000000000000,nil,0x80000000,0x80000000,64843,\"Divine Hymn\",0x2",
            "12/27/2026 11:00:55.000-8  SPELL_CAST_SUCCESS,Player-1-0001,\"Healer-Realm\",0x511,0x0,0000000000000000,nil,0x80000000,0x80000000,336126,\"Gladiator's Medallion\",0x1",
            "12/27/2026 11:01:00.000-8  SPELL_CAST_SUCCESS,Player-1-0001,\"Healer-Realm\",0x511,0x0,0000000000000000,nil,0x80000000,0x80000000,58984,\"Shadowmeld\",0x1",
            "12/27/2026 11:01:05.000-8  ARENA_MATCH_END,0,64,1800,1800",
            "",
        ]
        .join("\r\n");
        let rows = parse::parse_str(&log);
        assert_eq!(rows.len(), 1);
        let tl = rows[0].round.timeline.as_ref().expect("timeline summary");
        let ids: Vec<u32> = tl.player_defensives.iter().map(|d| d.spell_id).collect();
        for expected in [586u32, 200183, 215769, 64843, 336126, 58984] {
            assert!(
                ids.contains(&expected),
                "expected zero-GUID self-defensive/trinket {expected} in player_defensives: {ids:?}"
            );
        }
        assert!(
            tl.player_defensives
                .iter()
                .any(|d| d.spell_id == 336126 && d.kind == TimelineDefensiveKind::Trinket),
            "Medallion must be recorded as TimelineDefensiveKind::Trinket"
        );
        assert_eq!(
            tl.good_trades.len(),
            1,
            "Apotheosis zero-GUID cast into Avenging Wrath must emit GoodTrade: {:?}",
            tl.good_trades
        );
        assert_eq!(tl.good_trades[0].defensive_spell, "Apotheosis");
    }
}
