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
    cooldown::CooldownTimeline::from_events(cd, charges, timeline_events)
        .is_ready_with_reaction(at, REACTION)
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
        for (&actor, p) in &s.players {
            let external = actor != victim;
            if p.team != s.players[&victim].team
                || (external && (dead.contains(&actor) || protected))
            {
                continue;
            }
            let on_actor = effects.get(&actor).unwrap_or(&empty);
            for save in classes::all_death_saves() {
                let rule = save.rule;
                if (rule == DeathRule::D3) != external
                    || !save.known(p)
                    || !save.relevant(hit)
                    || (save.lock != 0 && on_target.contains(&save.lock))
                    || on_target.iter().any(|id| save.matches_aura(*id))
                    || on_actor.iter().any(|id| blocked(*id, save))
                    || !ready(save, p, events, actor, at)
                {
                    continue;
                }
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
                    ledger.distance_at(actor, target, at, POSITION_AGE)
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
                let fact = format!(
                    "{} was estimated ready for {subject} when {patient} died after {}.",
                    save.name, hit.name
                );
                let tip = if external && distance_yd.is_none() {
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
}
