//! Evidence for death review. No actor identifiers leave the current segment.
use super::*;
use classes::{DamageKind, DeathSave};
use parse::{Event, EventKind, Player, Segment, UnitId};

/// Highest severity first. D1 is immunity, D2 personal mitigation, D3 an ally save.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub enum DeathRule {
    D1,
    D2,
    D3,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub enum Side {
    Owner,
    Ally,
    Enemy,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Participant {
    pub side: Side,
    /// One-based index in Round.allies (owner included) or Round.enemies.
    pub slot: usize,
    pub spec: Spec,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeathFinding {
    pub rule: DeathRule,
    pub actor: Participant,
    pub victim: Participant,
    pub spell_id: u32,
    pub spell: String,
    pub lethal_source: String,
    /// Horizontal yards from the caster to the relevant target, if recently sampled.
    pub distance_yd: Option<f32>,
    pub finding: Finding,
}

const REACTION: u32 = 750;
const POST_CC_REACTION: u32 = 1_000;
const POSITION_AGE: u32 = 1500;

pub(crate) fn who(s: &Segment, id: UnitId) -> Participant {
    let p = &s.players[&id];
    let side = if id == s.me {
        Side::Owner
    } else if p.team == s.players[&s.me].team {
        Side::Ally
    } else {
        Side::Enemy
    };
    let my_guid = s.guids.resolve(id);
    let slot = 1 + s
        .players
        .iter()
        .filter(|&(&k, q)| q.team == p.team && s.guids.resolve(k) < my_guid)
        .count();
    Participant {
        side,
        slot,
        spec: spec(p.spec),
    }
}

/// Roster-guarded participant lookup returning `None` for missing, pet, or NPC unit IDs
/// instead of indexing `s.players` directly (B4).
pub(crate) fn who_opt(s: &Segment, id: UnitId) -> Option<Participant> {
    (id != parse::NO_UNIT && s.players.contains_key(&id)).then(|| who(s, id))
}

fn ready(save: &DeathSave, p: &Player, events: &[Event], actor: UnitId, at: u32) -> bool {
    let cd = if save.modifier != 0 && p.entries.contains(&save.modifier) {
        save.adjusted_ms
    } else {
        save.cd_ms
    };
    let charges = if save.second != 0 && p.entries.contains(&save.second) {
        2
    } else {
        1
    };
    let mut timeline_events = Vec::new();
    for e in events.iter().filter(|e| e.src == actor && e.cast()) {
        if save.reset != 0 && e.id == save.reset {
            timeline_events.push(cooldown::CooldownEvent::Reset(e.at));
        }
        if save.matches_cast(e.id) {
            timeline_events.push(cooldown::CooldownEvent::Use(e.at));
        }
    }
    timeline_events.extend(classes::extra_cooldown_events(save.id, p, events, actor));
    cooldown::CooldownTimeline::from_events(cd, charges, timeline_events)
        .is_ready_with_reaction(at, REACTION)
}

#[derive(Clone, Debug)]
struct ActorAuraSpan {
    id: u32,
    name: String,
    start_ms: u32,
    end_ms: u32,
}

fn actor_aura_spans(events: &[Event], actor: UnitId, at: u32) -> Vec<ActorAuraSpan> {
    let mut open: BTreeMap<(UnitId, u32), (u32, String)> = BTreeMap::new();
    let mut out = Vec::new();
    for e in events.iter().filter(|e| e.at <= at && e.dst == actor) {
        let key = (e.src, e.id);
        if e.apply() {
            open.entry(key).or_insert_with(|| (e.at, e.name.clone()));
        } else if e.remove()
            && let Some((start_ms, name)) = open.remove(&key)
        {
            out.push(ActorAuraSpan {
                id: e.id,
                name,
                start_ms,
                end_ms: e.at,
            });
        }
    }
    for ((_, id), (start_ms, name)) in open {
        out.push(ActorAuraSpan {
            id,
            name,
            start_ms,
            end_ms: at,
        });
    }
    out
}

struct CastableCcContext {
    active_stun: Option<String>,
    ended_blocker: Option<(String, u32)>,
}

/// Evaluate merged blocking-CC intervals for `actor` across the lethal pressure window
/// `[pressure_start, at]`. Returns `None` if `save` had no sufficient continuous castable
/// window, or `Some(CastableCcContext)` when castable.
fn castable_after_cc(
    spans: &[ActorAuraSpan],
    save: &DeathSave,
    pressure_start: u32,
    at: u32,
) -> Option<CastableCcContext> {
    let mut blocking: Vec<(u32, u32, &str)> = spans
        .iter()
        .filter(|sp| blocked(sp.id, save))
        .map(|sp| (sp.start_ms, sp.end_ms, sp.name.as_str()))
        .collect();
    blocking.sort_unstable_by_key(|&(s, e, _)| (s, e));

    let mut merged: Vec<(u32, u32, &str)> = Vec::with_capacity(blocking.len());
    for (s, e, name) in blocking {
        if let Some(prev) = merged.last_mut()
            && s <= prev.1
        {
            if e >= prev.1 {
                prev.1 = e;
                prev.2 = name;
            }
        } else {
            merged.push((s, e, name));
        }
    }

    // Any blocking CC still active at `at` or ending within REACTION of `at` blocks the save.
    let cutoff = at.saturating_sub(REACTION);
    if merged.iter().any(|&(_, end, _)| end > cutoff) {
        return None;
    }

    // Find the longest continuous unblocked stretch inside `[pressure_start, at]`.
    let mut cur = pressure_start;
    let mut best_stretch = 0u32;
    for &(bs, be, _) in &merged {
        if be <= pressure_start || bs >= at {
            continue;
        }
        let s = bs.max(pressure_start);
        let e = be.min(at);
        if s > cur {
            best_stretch = best_stretch.max(s - cur);
        }
        cur = cur.max(e);
    }
    if at > cur {
        best_stretch = best_stretch.max(at - cur);
    }
    if best_stretch < REACTION {
        return None;
    }

    // If a blocking CC ended during or immediately before the lethal pressure window,
    // require a continuous post-CC castable window of >= POST_CC_REACTION (1.0 s).
    let recent_blocker = merged
        .iter()
        .rev()
        .find(|&&(_, end, _)| end <= cutoff && end >= at.saturating_sub(5_000))
        .copied();
    if let Some((_, end, _)) = recent_blocker
        && end >= pressure_start.saturating_sub(REACTION)
        && at.saturating_sub(end) < POST_CC_REACTION
    {
        return None;
    }

    let active_stun = save
        .stunned
        .then(|| {
            spans
                .iter()
                .filter(|sp| {
                    classes::is_stun(sp.id)
                        && !blocked(sp.id, save)
                        && sp.start_ms <= at
                        && sp.end_ms >= cutoff
                })
                .max_by_key(|sp| (sp.end_ms, sp.start_ms))
                .map(|sp| sp.name.clone())
        })
        .flatten();

    let ended_blocker = recent_blocker
        .filter(|&(_, end, name)| !name.is_empty() && end < at)
        .map(|(_, end, name)| (name.to_string(), end));

    Some(CastableCcContext {
        active_stun,
        ended_blocker,
    })
}

// Include effects removed during the last reaction interval. Death cleanup can
// erase a stun from the log just before UNIT_DIED.
fn effects(events: &[Event], at: u32) -> BTreeMap<UnitId, BTreeSet<u32>> {
    let mut active = BTreeSet::new();
    for e in events.iter().filter(|e| e.at <= at) {
        let key = (e.dst, e.src, e.id);
        if e.apply() {
            active.insert(key);
        }
        if e.remove() && at - e.at > REACTION {
            active.remove(&key);
        }
    }
    let mut result = BTreeMap::new();
    for (dst, _, id) in active {
        result.entry(dst).or_insert_with(BTreeSet::new).insert(id);
    }
    result
}

pub(crate) fn blocked(id: u32, save: &DeathSave) -> bool {
    if classes::is_disarm(id) {
        return save.requires_weapon;
    }
    if classes::is_silence(id) {
        return !save.while_silenced;
    }
    if classes::is_incapacitated(id) {
        return true;
    }
    if !classes::is_control_aura(id) || classes::is_movement_only(id) {
        return false;
    }
    if save.stunned && classes::is_stun(id) {
        return false;
    }
    if save.while_feared && classes::is_fear(id) {
        return false;
    }
    if save.while_confused && classes::is_confuse(id) {
        return false;
    }
    true
}

pub(super) fn is_supported_build(build: &str) -> bool {
    is_verified_build(build)
}

// Some losing teams stop taking actions before every death is recorded.
// Do not infer a concession from silence alone or from the first casualty.
fn cleanup(s: &Segment, death: &Event, dead: &BTreeSet<UnitId>, events: &[Event]) -> bool {
    if s.r.bracket.is_shuffle() {
        return false;
    }
    let team = s.players[&death.dst].team;
    // The victim is already in dead. An earlier teammate death provides
    // context only. A lone player may still be actively fighting.
    if !dead
        .iter()
        .any(|&id| id != death.dst && s.players[&id].team == team)
    {
        return false;
    }
    let losing = matches!(
        (s.r.result, team == s.players[&s.me].team),
        (Outcome::Loss, true) | (Outcome::Win, false)
    );
    losing
        && death.at >= 10000
        && s.r.duration_ms.saturating_sub(death.at) <= 5000
        && !events.iter().rev().any(|e| {
            e.src == death.dst
                && (e.cast() || e.kind == EventKind::SpellCastStart)
                && death.at.saturating_sub(e.at) < 10000
        })
}

pub(super) fn review(s: &Segment, ledger: &ledger::Ledger) -> Vec<DeathFinding> {
    if !is_supported_build(&s.r.replay.build) || !s.r.complete || s.r.bracket.is_bg() {
        return vec![];
    }
    let mut rows = vec![];
    let mut dead = BTreeSet::new();
    for (index, death) in s.events.iter().enumerate().filter(|(_, e)| e.player_death) {
        let victim = death.dst;
        if !dead.insert(victim) {
            continue;
        }
        if s.r.bracket.is_shuffle() && dead.len() > 1 {
            break;
        }
        let events = &s.events[..index];
        if cleanup(s, death, &dead, events) {
            continue;
        }
        let mut hits = events.iter().rev().filter(|e| {
            e.dst == victim
                && e.damage.is_some_and(|n| n > 0)
                && e.at <= death.at
                && death.at - e.at <= 1000
        });
        let Some(hit) = hits
            .clone()
            .find(|e| e.overkill > 0)
            .or_else(|| hits.next())
        else {
            continue;
        };
        let at = hit.at;
        // A single unexplained spike does not establish a chance to react.
        let pressure: Vec<_> = events
            .iter()
            .filter(|e| {
                e.dst == victim
                    && e.damage.is_some_and(|n| n > 0)
                    && e.at <= at
                    && at - e.at <= 3000
            })
            .collect();
        if !pressure.iter().any(|e| at - e.at >= REACTION) {
            continue;
        }
        let effects = effects(events, at);
        let empty = BTreeSet::new();
        let on_target = effects.get(&victim).unwrap_or(&empty);
        if on_target.iter().any(|id| classes::is_untargetable(*id)) {
            continue;
        }
        let protected = on_target.iter().any(|id| {
            classes::all_death_saves()
                .iter()
                .any(|d| d.rule == DeathRule::D3 && d.matches_aura(*id) && d.relevant(hit))
        });
        let pressure_start = pressure.first().map_or(at, |e| e.at);
        for (&actor, p) in &s.players {
            let external = actor != victim;
            if p.team != s.players[&victim].team
                || (external && (dead.contains(&actor) || protected))
            {
                continue;
            }
            let actor_spans = actor_aura_spans(events, actor, at);
            for save in classes::all_death_saves() {
                let rule = save.rule;
                if (rule == DeathRule::D3) != external
                    || !save.known(p)
                    || !save.relevant(hit)
                    || (save.lock != 0 && on_target.contains(&save.lock))
                    || on_target.iter().any(|id| save.matches_aura(*id))
                    || !ready(save, p, events, actor, at)
                {
                    continue;
                }
                let Some(CastableCcContext {
                    active_stun,
                    ended_blocker,
                }) = castable_after_cc(&actor_spans, save, pressure_start, at)
                else {
                    continue;
                };
                if save.reduction > 0 {
                    let incoming: u64 = pressure
                        .iter()
                        .filter(|e| save.relevant(e))
                        .map(|e| e.damage.unwrap())
                        .sum();
                    if incoming.saturating_mul(save.reduction) <= hit.overkill.saturating_mul(100) {
                        continue;
                    }
                }
                let target = if save.kind == DamageKind::Redirect {
                    hit.src
                } else {
                    victim
                };
                let distance_yd = if save.range > 0 {
                    ledger.distance_at_with_cc_fallback(actor, target, at, POSITION_AGE)
                } else {
                    None
                };
                if distance_yd.is_some_and(|d| d > save.range as f32) {
                    continue;
                }
                let actor = who(s, actor);
                let victim = who(s, victim);
                let subject = if actor.side == Side::Owner {
                    "you".to_string()
                } else {
                    actor.spec.label()
                };
                let patient = if victim.side == Side::Owner {
                    "you".to_string()
                } else if external {
                    victim.spec.label()
                } else {
                    "they".into()
                };
                let confidence = if save.uncertain
                    || external
                    || save.range > 0 && distance_yd.is_none()
                    || hit.overkill == 0
                {
                    "Low"
                } else {
                    "Medium"
                };
                let stun_after_cc = active_stun
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .zip(ended_blocker.as_ref());
                let fact = if let Some((stun, (blocker, _))) = stun_after_cc {
                    format!(
                        "{} was estimated ready for {subject} when {patient} died after {} (castable while stunned in {stun} after {blocker} ended).",
                        save.name, hit.name
                    )
                } else {
                    format!(
                        "{} was estimated ready for {subject} when {patient} died after {}.",
                        save.name, hit.name
                    )
                };
                let los_suffix = if distance_yd.is_none() {
                    "Range and line of sight are unknown."
                } else {
                    "Line of sight is unknown."
                };
                let tip = if let Some((stun, (blocker, block_end))) = stun_after_cc {
                    let window_s = f64::from(at.saturating_sub(*block_end)) / 1000.0;
                    if external {
                        format!(
                            "{blocker} ended {window_s:.1} s before death; {} is castable while stunned in {stun} -> press {} on {patient} as soon as {blocker} drops. {los_suffix}",
                            save.name, save.name
                        )
                    } else {
                        format!(
                            "{blocker} ended {window_s:.1} s before death; {} is castable while stunned in {stun} -> press {} as soon as {blocker} drops.",
                            save.name, save.name
                        )
                    }
                } else if external && distance_yd.is_none() {
                    format!(
                        "{} was estimated ready before {} -> pre-position and trade {} before lethal pressure lands. Range and line of sight are unknown.",
                        save.name, hit.name, save.name
                    )
                } else if external {
                    format!(
                        "{} was estimated ready before {} -> press {} earlier on {patient} when enemy burst starts. Line of sight is unknown.",
                        save.name, hit.name, save.name
                    )
                } else {
                    format!(
                        "{} was estimated ready before the lethal {} hit -> press {} earlier when enemy burst or low health starts.",
                        save.name, hit.name, save.name
                    )
                };
                rows.push(DeathFinding {
                    rule,
                    actor,
                    victim,
                    spell_id: save.id,
                    spell: save.name.into(),
                    lethal_source: hit.name.clone(),
                    distance_yd,
                    finding: Finding {
                        round: 1,
                        at_ms: death.at,
                        fact,
                        tip,
                        confidence: confidence.into(),
                        kind: Some(FindingKind::DeathSave {
                            rule,
                            spell: save.name.into(),
                        }),
                    },
                });
            }
        }
    }
    rows.sort_by_key(|f| (f.actor.side, f.rule, f.finding.at_ms, f.actor.slot));
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_segment(bracket: &str, result: Outcome, duration_ms: u32) -> Segment {
        let mut s = Segment::default();
        s.r.bracket = bracket.into();
        s.r.result = result;
        s.r.duration_ms = duration_ms;
        s.r.complete = true;
        s.r.replay.build = "12.1.7".into();
        s
    }

    fn add_player(s: &mut Segment, guid: &str, team: u32, spec_id: u32, entries: &[u32]) -> UnitId {
        let id = s.guids.intern(guid);
        s.players.insert(
            id,
            Player {
                team,
                spec: spec_id,
                entries: entries.to_vec(),
                ..Default::default()
            },
        );
        id
    }

    fn dmg_ev(
        at: u32,
        src: UnitId,
        dst: UnitId,
        amount: u64,
        overkill: u64,
        school: u32,
        name: &str,
    ) -> Event {
        Event {
            at,
            kind: EventKind::SpellDamage,
            src,
            dst,
            name: name.into(),
            school,
            damage: Some(amount),
            overkill,
            ..Default::default()
        }
    }

    fn death_ev(at: u32, victim: UnitId) -> Event {
        Event {
            at,
            kind: EventKind::UnitDied,
            dst: victim,
            player_death: true,
            ..Default::default()
        }
    }

    fn aura_ev(at: u32, kind: EventKind, src: UnitId, dst: UnitId, id: u32) -> Event {
        Event {
            at,
            kind,
            src,
            dst,
            id,
            ..Default::default()
        }
    }

    fn pos_ev(at: u32, unit: UnitId, x: f32, y: f32) -> Event {
        Event {
            at,
            kind: EventKind::None,
            adv_unit: unit,
            position: Some((x, y)),
            ..Default::default()
        }
    }

    #[test]
    fn who_assigns_sides_and_guid_sorted_slots() {
        let mut s = make_segment("3v3", Outcome::Loss, 60_000);
        // Deliberately intern out of lexicographic order.
        let owner = add_player(&mut s, "Player-0000-0002", 0, 70, &[]);
        let ally_a = add_player(&mut s, "Player-0000-0001", 0, 256, &[]);
        let ally_c = add_player(&mut s, "Player-0000-0003", 0, 261, &[]);
        let enemy_b = add_player(&mut s, "Player-0000-0009", 1, 64, &[]);
        let enemy_a = add_player(&mut s, "Player-0000-0005", 1, 254, &[]);
        s.me = owner;

        assert_eq!(who(&s, ally_a).side, Side::Ally);
        assert_eq!(who(&s, ally_a).slot, 1);
        assert_eq!(who(&s, owner).side, Side::Owner);
        assert_eq!(who(&s, owner).slot, 2);
        assert_eq!(who(&s, ally_c).side, Side::Ally);
        assert_eq!(who(&s, ally_c).slot, 3);
        assert_eq!(who(&s, enemy_a).side, Side::Enemy);
        assert_eq!(who(&s, enemy_a).slot, 1);
        assert_eq!(who(&s, enemy_b).side, Side::Enemy);
        assert_eq!(who(&s, enemy_b).slot, 2);
    }

    #[test]
    fn blocked_checks_disarm_silence_incap_movement_stun_fear_and_confuse() {
        let mut save = DeathSave::DEFAULT;
        // Disarm (236077) only blocks saves requiring a weapon.
        assert!(!blocked(236077, &save));
        save.requires_weapon = true;
        assert!(blocked(236077, &save));

        // Silence (15487) blocks unless while_silenced is set.
        assert!(blocked(15487, &save));
        save.while_silenced = true;
        assert!(!blocked(15487, &save));

        // Movement-only root (122 Frost Nova) never blocks saves.
        assert!(!blocked(122, &save));

        // Incapacitated (33786 Cyclone) always blocks even when all CC bypass flags are set.
        let permissive = DeathSave {
            stunned: true,
            while_feared: true,
            while_confused: true,
            while_silenced: true,
            ..DeathSave::DEFAULT
        };
        assert!(blocked(33786, &permissive));

        // Stun (408), Fear (8122), Confuse (118 Polymorph) honor their flags.
        assert!(blocked(408, &DeathSave::DEFAULT));
        assert!(!blocked(408, &permissive));
        assert!(blocked(8122, &DeathSave::DEFAULT));
        assert!(!blocked(8122, &permissive));
        assert!(blocked(118, &DeathSave::DEFAULT));
        assert!(!blocked(118, &permissive));
    }

    #[test]
    fn review_gates_build_completion_reaction_window_and_untargetable() {
        let mut s = make_segment("3v3", Outcome::Loss, 30_000);
        let me = add_player(&mut s, "Player-A", 0, 70, &[]); // Ret Paladin (baseline Divine Shield)
        let enemy = add_player(&mut s, "Player-B", 1, 64, &[]);
        s.me = me;
        s.events = vec![
            dmg_ev(9_000, enemy, me, 50_000, 0, 0x10, "Frostbolt"),
            dmg_ev(10_000, enemy, me, 60_000, 5_000, 0x10, "Glacial Spike"),
            death_ev(10_100, me),
        ];

        // Baseline valid segment produces Divine Shield D1.
        let valid_ledger = ledger::build(&s);
        let valid = review(&s, &valid_ledger);
        assert!(
            valid
                .iter()
                .any(|f| f.spell_id == 642 && f.rule == DeathRule::D1)
        );

        // Unsupported build suppresses review.
        let mut bad_build = make_segment("3v3", Outcome::Loss, 30_000);
        bad_build.r.replay.build = "11.0.2".into();
        let bm = add_player(&mut bad_build, "Player-A", 0, 70, &[]);
        let be = add_player(&mut bad_build, "Player-B", 1, 64, &[]);
        bad_build.me = bm;
        bad_build.events = vec![
            dmg_ev(9_000, be, bm, 50_000, 0, 0x10, "Frostbolt"),
            dmg_ev(10_000, be, bm, 60_000, 5_000, 0x10, "Glacial Spike"),
            death_ev(10_100, bm),
        ];
        assert!(review(&bad_build, &ledger::build(&bad_build)).is_empty());

        // Incomplete round suppresses review.
        bad_build.r.replay.build = "12.1.7".into();
        bad_build.r.complete = false;
        assert!(review(&bad_build, &ledger::build(&bad_build)).is_empty());

        // Pressure lasting < REACTION (750 ms) suppresses review (single spike).
        bad_build.r.complete = true;
        bad_build.events = vec![
            dmg_ev(9_500, be, bm, 50_000, 0, 0x10, "Frostbolt"),
            dmg_ev(10_000, be, bm, 60_000, 5_000, 0x10, "Glacial Spike"),
            death_ev(10_100, bm),
        ];
        assert!(review(&bad_build, &ledger::build(&bad_build)).is_empty());

        // Untargetable aura (Cyclone 33786) on victim suppresses review.
        bad_build.events = vec![
            aura_ev(8_500, EventKind::SpellAuraApplied, be, bm, 33786),
            dmg_ev(9_000, be, bm, 50_000, 0, 0x10, "Frostbolt"),
            dmg_ev(10_000, be, bm, 60_000, 5_000, 0x10, "Glacial Spike"),
            death_ev(10_100, bm),
        ];
        assert!(review(&bad_build, &ledger::build(&bad_build)).is_empty());
    }

    #[test]
    fn review_personal_forbearance_lock_overkill_reduction_and_overkill_zero_confidence() {
        let mut s = make_segment("3v3", Outcome::Loss, 30_000);
        let me = add_player(&mut s, "Player-A", 0, 70, &[]); // Ret Paladin: Divine Shield (642, D1, lock 25771), Divine Protection (498, D2, reduction 35%)
        let enemy = add_player(&mut s, "Player-B", 1, 64, &[]);
        s.me = me;

        // 1. Overkill == 0 drops Divine Shield confidence to "Low".
        s.events = vec![
            dmg_ev(9_000, enemy, me, 50_000, 0, 0x10, "Frostbolt"),
            dmg_ev(10_000, enemy, me, 50_000, 0, 0x10, "Ice Lance"),
            death_ev(10_100, me),
        ];
        let rows = review(&s, &ledger::build(&s));
        let ds = rows
            .iter()
            .find(|f| f.spell_id == 642)
            .expect("Divine Shield");
        assert_eq!(ds.finding.confidence, "Low");

        // 2. Active Forbearance (25771) blocks Divine Shield; huge overkill suppresses 35% reduction Divine Protection.
        // incoming = 100_000, 100_000 * 35 = 3_500_000 <= overkill 40_000 * 100 = 4_000_000 -> D2 suppressed!
        s.events = vec![
            aura_ev(5_000, EventKind::SpellAuraApplied, me, me, 25771),
            dmg_ev(9_000, enemy, me, 50_000, 0, 0x10, "Frostbolt"),
            dmg_ev(10_000, enemy, me, 50_000, 40_000, 0x10, "Glacial Spike"),
            death_ev(10_100, me),
        ];
        let rows = review(&s, &ledger::build(&s));
        assert!(
            rows.iter().all(|f| f.spell_id != 642),
            "Forbearance locks DS"
        );
        assert!(
            rows.iter().all(|f| f.spell_id != 498),
            "Excessive overkill suppresses 35% reduction save"
        );

        // 3. Smaller overkill (10_000): 100_000 * 35 = 3_500_000 > 1_000_000 -> Divine Protection fires at Medium confidence.
        s.events[2].overkill = 10_000;
        let rows = review(&s, &ledger::build(&s));
        let dp = rows
            .iter()
            .find(|f| f.spell_id == 498)
            .expect("Divine Protection should fire");
        assert_eq!(dp.rule, DeathRule::D2);
        assert_eq!(dp.finding.confidence, "Medium");
    }

    #[test]
    fn review_d3_external_range_distance_dead_actor_and_protected_suppression() {
        let build_case = |extra: Vec<Event>| {
            let mut s = make_segment("3v3", Outcome::Loss, 30_000);
            let me = add_player(&mut s, "Player-1", 0, 260, &[]); // Outlaw Rogue (victim)
            let disc = add_player(&mut s, "Player-2", 0, 256, &[103713]); // Disc Priest w/ Pain Suppression (D3, range 40)
            let enemy = add_player(&mut s, "Player-3", 1, 64, &[]);
            s.me = me;
            s.events = extra;
            s.events.extend([
                dmg_ev(9_000, enemy, me, 50_000, 0, 0x10, "Frostbolt"),
                dmg_ev(10_000, enemy, me, 50_000, 5_000, 0x10, "Ice Lance"),
                death_ev(10_100, me),
            ]);
            s.events.sort_by_key(|e| e.at);
            (s, me, disc)
        };

        // 1. No positions: fires with distance_yd = None and "Range and line of sight are unknown."
        let (s, _, _) = build_case(vec![]);
        let rows = review(&s, &ledger::build(&s));
        let ps = rows
            .iter()
            .find(|f| f.spell_id == 33206 && f.rule == DeathRule::D3)
            .expect("D3 Pain Suppression without positions");
        assert_eq!(ps.distance_yd, None);
        assert_eq!(ps.finding.confidence, "Low");
        assert!(
            ps.finding
                .tip
                .contains("Range and line of sight are unknown.")
        );

        // 2. Within 40 yd (25 yd): fires with distance_yd = Some(25.0) and "Line of sight is unknown."
        let (mut s, me, disc) = build_case(vec![]);
        s.events.insert(0, pos_ev(9_500, me, 0.0, 0.0));
        s.events.insert(1, pos_ev(9_500, disc, 15.0, 20.0));
        let rows = review(&s, &ledger::build(&s));
        let ps = rows
            .iter()
            .find(|f| f.spell_id == 33206 && f.rule == DeathRule::D3)
            .expect("D3 Pain Suppression at 25 yd");
        assert!((ps.distance_yd.unwrap() - 25.0).abs() < 1e-4);
        assert!(ps.finding.tip.contains("Line of sight is unknown."));
        assert!(!ps.finding.tip.contains("Range and"));

        // 3. Out of range (50 yd > 40 yd): suppressed.
        let (mut s, me, disc) = build_case(vec![]);
        s.events.insert(0, pos_ev(9_500, me, 0.0, 0.0));
        s.events.insert(1, pos_ev(9_500, disc, 30.0, 40.0));
        assert!(
            review(&s, &ledger::build(&s))
                .iter()
                .all(|f| f.spell_id != 33206)
        );

        // 4. Dead ally actor: suppressed.
        let (mut s, _, disc) = build_case(vec![]);
        s.events.insert(0, death_ev(5_000, disc));
        assert!(
            review(&s, &ledger::build(&s))
                .iter()
                .all(|f| f.spell_id != 33206)
        );

        // 5. Victim already protected by D3 external (Power Word: Barrier aura 81782): suppresses other D3s.
        let (mut s, me, disc) = build_case(vec![]);
        s.events.insert(
            0,
            aura_ev(8_000, EventKind::SpellAuraApplied, disc, me, 81782),
        );
        assert!(
            review(&s, &ledger::build(&s))
                .iter()
                .all(|f| f.rule != DeathRule::D3)
        );
    }

    #[test]
    fn review_cleanup_suppresses_conceded_second_death_in_3v3_and_shuffle_stops_after_first() {
        // 1. 3v3 losing team: ally dies at 10s, owner stops acting for >= 10s and dies at 25s (within 5s of 28s end).
        let mut s = make_segment("3v3", Outcome::Loss, 28_000);
        let me = add_player(&mut s, "Player-1", 0, 70, &[]);
        let ally = add_player(&mut s, "Player-2", 0, 260, &[]);
        let enemy = add_player(&mut s, "Player-3", 1, 64, &[]);
        s.me = me;
        s.events = vec![
            death_ev(10_000, ally),
            dmg_ev(24_000, enemy, me, 50_000, 0, 0x10, "Frostbolt"),
            dmg_ev(25_000, enemy, me, 50_000, 5_000, 0x10, "Ice Lance"),
            death_ev(25_100, me),
        ];
        assert!(
            review(&s, &ledger::build(&s)).is_empty(),
            "conceded second death at end of 3v3 must be suppressed"
        );

        // If owner was actively casting within 10s before death, cleanup must NOT suppress.
        s.events.insert(
            1,
            Event {
                at: 20_000,
                kind: EventKind::SpellCastSuccess,
                src: me,
                id: 35395,
                ..Default::default()
            },
        );
        assert!(
            review(&s, &ledger::build(&s))
                .iter()
                .any(|f| f.spell_id == 642),
            "active player dying second must still be reviewed"
        );

        // 2. Solo Shuffle stops reviewing after the first death.
        let mut sh = make_segment("Shuffle", Outcome::Loss, 28_000);
        let me = add_player(&mut sh, "Player-1", 0, 70, &[]);
        let ally = add_player(&mut sh, "Player-2", 0, 260, &[]);
        let enemy = add_player(&mut sh, "Player-3", 1, 64, &[]);
        sh.me = me;
        sh.events = vec![
            death_ev(10_000, ally),
            dmg_ev(24_000, enemy, me, 50_000, 0, 0x10, "Frostbolt"),
            dmg_ev(25_000, enemy, me, 50_000, 5_000, 0x10, "Ice Lance"),
            death_ev(25_100, me),
        ];
        assert!(
            review(&sh, &ledger::build(&sh)).is_empty(),
            "Solo Shuffle must stop after the first death"
        );
    }

    #[test]
    fn f5_song_of_chiji_and_sleep_walk_confuse_classification_overlapping_cc_and_pre_cc_range() {
        // 1. Both 198909 (Song of Chi-Ji) and 360806 (Sleep Walk) are classified as confuses.
        assert!(classes::is_confuse(198909));
        assert!(classes::is_confuse(360806));
        let stun_only_save = DeathSave {
            stunned: true,
            ..DeathSave::DEFAULT
        };
        assert!(blocked(198909, &stun_only_save));
        assert!(blocked(360806, &stun_only_save));
        let confuse_ok = DeathSave {
            while_confused: true,
            ..DeathSave::DEFAULT
        };
        assert!(!blocked(198909, &confuse_ok));
        assert!(!blocked(360806, &confuse_ok));

        let named_aura =
            |at: u32, kind: EventKind, src: UnitId, dst: UnitId, id: u32, name: &str| Event {
                at,
                kind,
                src,
                dst,
                id,
                name: name.into(),
                ..Default::default()
            };

        // 2. Round-6 pattern: Paralysis -> Song of Chi-Ji (ends 17.0s) overlapping Leg Sweep (16.7s..19.5s).
        // 2.47 s stun-only window before death -> Guardian Spirit fires with stun-after-sleep UX copy
        // AND pre-CC healer position (at 6.7 s, 12.7 s before death!) recovers ~28 yd range!
        let mut s = make_segment("Shuffle", Outcome::Loss, 19_475);
        let me = add_player(&mut s, "Player-0", 0, 257, &[103774]); // Holy Priest w/ Guardian Spirit
        let ally = add_player(&mut s, "Player-1", 0, 269, &[]); // WW Monk
        let enemy = add_player(&mut s, "Player-2", 1, 270, &[]); // MW Monk
        s.me = me;
        s.events = vec![
            pos_ev(6_720, me, 0.0, 0.0),
            named_aura(
                8_385,
                EventKind::SpellAuraApplied,
                enemy,
                me,
                115078,
                "Paralysis",
            ),
            named_aura(
                10_973,
                EventKind::SpellAuraApplied,
                enemy,
                me,
                198909,
                "Song of Chi-Ji",
            ),
            named_aura(
                11_486,
                EventKind::SpellAuraRemoved,
                enemy,
                me,
                115078,
                "Paralysis",
            ),
            named_aura(
                16_692,
                EventKind::SpellAuraApplied,
                enemy,
                me,
                119381,
                "Leg Sweep",
            ),
            named_aura(
                17_009,
                EventKind::SpellAuraRemoved,
                enemy,
                me,
                198909,
                "Song of Chi-Ji",
            ),
            dmg_ev(
                17_008,
                enemy,
                ally,
                80_000,
                0,
                0x08,
                "Crackling Jade Lightning",
            ),
            pos_ev(19_200, ally, 28.0, 0.0),
            dmg_ev(
                19_475,
                enemy,
                ally,
                90_000,
                1_446,
                0x08,
                "Aspect of Harmony",
            ),
            death_ev(19_475, ally),
        ];
        s.events.sort_by_key(|e| e.at);
        let rows = review(&s, &ledger::build(&s));
        let gs = rows
            .iter()
            .find(|f| f.spell_id == 47788 && f.rule == DeathRule::D3)
            .expect("Guardian Spirit D3 should fire after 2.47 s stun-only window");
        assert!(
            gs.distance_yd.is_some_and(|d| (d - 28.0).abs() < 0.1),
            "pre-CC healer position fallback should recover 28 yd: {:?}",
            gs.distance_yd
        );
        assert!(
            gs.finding
                .fact
                .contains("castable while stunned in Leg Sweep after Song of Chi-Ji ended"),
            "unexpected fact: {}",
            gs.finding.fact
        );
        assert!(
            gs.finding
                .tip
                .contains("Song of Chi-Ji ended 2.5 s before death"),
            "unexpected tip: {}",
            gs.finding.tip
        );

        // 3. Same CC chain, but healer was 50 yd away before Paralysis -> pre-CC fallback proves out of range!
        s.events[0] = pos_ev(6_720, me, -25.0, 0.0); // distance to ally at (28, 0) = 53 yd > 40 yd
        assert!(
            review(&s, &ledger::build(&s))
                .iter()
                .all(|f| f.spell_id != 47788),
            "out-of-range pre-CC position must suppress D3"
        );

        // 4. Overlapping Song of Chi-Ji ending only 875 ms before death (< POST_CC_REACTION 1000 ms) -> suppressed!
        s.events[0] = pos_ev(6_720, me, 0.0, 0.0);
        for ev in &mut s.events {
            if ev.id == 198909 && ev.kind == EventKind::SpellAuraRemoved {
                ev.at = 18_600;
            }
        }
        s.events.sort_by_key(|e| e.at);
        assert!(
            review(&s, &ledger::build(&s))
                .iter()
                .all(|f| f.spell_id != 47788),
            "875 ms after blocking Song of Chi-Ji ended must suppress D3"
        );

        // 5. Overlapping Sleep Walk (360806) + Hammer of Justice (853): fires at 2.5 s post-sleep,
        // suppressed at 800 ms post-sleep.
        let mut sw = make_segment("Shuffle", Outcome::Loss, 20_000);
        let me2 = add_player(&mut sw, "Player-0", 0, 257, &[103774]);
        let ally2 = add_player(&mut sw, "Player-1", 0, 269, &[]);
        let enemy2 = add_player(&mut sw, "Player-2", 1, 1467, &[]);
        sw.me = me2;
        sw.events = vec![
            named_aura(
                11_000,
                EventKind::SpellAuraApplied,
                enemy2,
                me2,
                360806,
                "Sleep Walk",
            ),
            named_aura(
                16_500,
                EventKind::SpellAuraApplied,
                enemy2,
                me2,
                853,
                "Hammer of Justice",
            ),
            named_aura(
                17_000,
                EventKind::SpellAuraRemoved,
                enemy2,
                me2,
                360806,
                "Sleep Walk",
            ),
            dmg_ev(17_100, enemy2, ally2, 80_000, 0, 0x04, "Disintegrate"),
            dmg_ev(19_500, enemy2, ally2, 90_000, 5_000, 0x04, "Eternity Surge"),
            death_ev(19_500, ally2),
        ];
        sw.events.sort_by_key(|e| e.at);
        let sw_rows = review(&sw, &ledger::build(&sw));
        let sw_gs = sw_rows
            .iter()
            .find(|f| f.spell_id == 47788)
            .expect("Sleep Walk + HoJ with 2.5 s stun-only window should fire");
        assert!(
            sw_gs
                .finding
                .fact
                .contains("castable while stunned in Hammer of Justice after Sleep Walk ended"),
            "unexpected fact: {}",
            sw_gs.finding.fact
        );

        // Shorten post-Sleep Walk window to 800 ms -> suppressed.
        for ev in &mut sw.events {
            if ev.id == 360806 && ev.kind == EventKind::SpellAuraRemoved {
                ev.at = 18_700;
            }
        }
        sw.events.sort_by_key(|e| e.at);
        assert!(
            review(&sw, &ledger::build(&sw))
                .iter()
                .all(|f| f.spell_id != 47788),
            "800 ms after Sleep Walk ended must suppress D3"
        );
    }
}
