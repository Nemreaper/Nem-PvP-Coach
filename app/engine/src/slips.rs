//! Wave 1 high-precision owner execution slips (v6.0):
//! - `ctl.walled`  — single-target control cast into a DR-immune target
//! - `ctl.wakeup`  — owner broke a teammate's breakable non-root control early
//! - `brst.sealed` — major targeted offensive cooldown cast into an active immunity
//! - `brst.bounce` — whitelisted hard-cast spell reflected into an active reflection aura
use super::*;
use classes::SpellCategory;
use ledger::{DrCategory, Ledger, dr_meta, resolve_owner};
use parse::Segment;

const BREAK_MIN_REMAINING_MS: u32 = 2_000;
const BREAK_REACTION_GRACE_MS: u32 = 250;
const BREAK_KILL_GRACE_MS: u32 = 3_000;
const BREAK_FOCUS_WINDOW_MS: u32 = 3_000;
const IMMUNITY_MIN_UP_MS: u32 = 750;
const REFLECT_MIN_UP_MS: u32 = 500;
const OFFENSE_MIN_CD_MS: u32 = 30_000;

/// Canonical human-readable title for each structured Nem slip slug.
pub fn slip_title(rule: &str) -> Option<&'static str> {
    match rule {
        "ctl.walled" => Some("Control on a walled target"),
        "ctl.wakeup" => Some("Woke a partner's target"),
        "brst.sealed" => Some("Big button on a sealed target"),
        "brst.bounce" => Some("Your cast came back"),
        _ => None,
    }
}

/// Curated whitelist of intentional hard-cast spells eligible for `brst.bounce`.
/// Automatic procs, passive cleaves, DoT ticks, and pet auto-casts are excluded.
const REFLECT_HARDCASTS: &[u32] = &[
    // Warlock
    116858, // Chaos Bolt
    6353,   // Soul Fire
    5782,   // Fear
    118699, // Fear (aura/cast variant)
    48181,  // Haunt
    316099, // Unstable Affliction
    // Mage (Polymorph + variants, hard-cast nukes)
    118, 61305, 28271, 161354, 161353, 126819, 277787, 61721, 28272, 277792, 391622, 460392,
    383121, 61780, 161355, 161372,
    199786, // Glacial Spike
    11366,  // Pyroblast
    133,    // Fireball
    116,    // Frostbolt
    30451,  // Arcane Blast
    205021, // Ray of Frost
    // Druid
    33786,  // Cyclone
    339,    // Entangling Roots
    194153, // Starfire
    190984, // Wrath
    // Shaman (Hex + variants, hard-cast nukes)
    51514, 210873, 211004, 211010, 211015, 269352, 277778, 277784, 309328,
    51505,  // Lava Burst
    117014, // Elemental Blast
    188196, // Lightning Bolt
    // Priest
    605,    // Mind Control
    8092,   // Mind Blast
    375901, // Mindgames
    34914,  // Vampiric Touch
    263165, // Void Torrent
    // Paladin
    20066,  // Repentance
    10326,  // Turn Evil
    // Evoker
    360806, // Sleep Walk
    361469, // Living Flame
    // Demon Hunter
    370965, // The Hunt
    1246168, // The Hunt (12.1.7)
];

fn is_reflect_hardcast(spell_id: u32) -> bool {
    REFLECT_HARDCASTS.contains(&spell_id)
}

fn is_enemy_player(s: &Segment, guid: &str, owner_team: u32) -> bool {
    s.players.get(guid).is_some_and(|p| p.team != owner_team)
}

pub(crate) fn detect(s: &Segment, ledger: &Ledger) -> Vec<Slip> {
    if s.r.replay.build != SUPPORTED_BUILD {
        return Vec::new();
    }
    let Some(me) = s.players.get(&s.me) else {
        return Vec::new();
    };
    let owner_team = me.team;
    let mut slips = Vec::new();

    detect_walled(s, ledger, owner_team, &mut slips);
    detect_wakeup(s, ledger, owner_team, &mut slips);
    detect_sealed(s, ledger, owner_team, &mut slips);
    detect_bounce(s, ledger, owner_team, &mut slips);

    slips.sort_by_key(|sl| (sl.at_ms, sl.spell_id));
    slips
}

/// R4 (`ctl.walled`): owner cast a single-target control spell into a DR-immune enemy
/// when the `IMMUNE` miss event, the 20 s DR ledger, and the absence of immunity auras all agree.
fn detect_walled(s: &Segment, ledger: &Ledger, owner_team: u32, out: &mut Vec<Slip>) {
    let mut seen: BTreeSet<(u32, u32, &str)> = BTreeSet::new();
    for (ev_idx, e) in s.events.iter().enumerate() {
        if e.kind != "SPELL_MISSED" || e.extra != "IMMUNE" {
            continue;
        }
        if resolve_owner(s, &e.src) != s.me || !is_enemy_player(s, &e.dst, owner_team) {
            continue;
        }
        // Garrote - Silence (1330) is an automatic side effect of Assassination's rotational bleed.
        if e.id == 1330 {
            continue;
        }
        let Some(meta) = dr_meta(e.id) else {
            continue;
        };
        if !meta.seen_1217 || meta.aoe {
            continue;
        }
        let Some(&(step, contradicted)) = ledger.dr_at_immune.get(&ev_idx) else {
            continue;
        };
        if step < 2 || contradicted {
            continue;
        }
        if ledger.has_control_immunity(&e.dst, e.at, e.school) {
            continue;
        }
        if !seen.insert((e.at / 250, e.id, e.dst.as_str())) {
            continue;
        }
        let target = death::who(s, &e.dst);
        let target_label = target.spec.label();
        out.push(Slip {
            rule: "ctl.walled".into(),
            at_ms: e.at,
            impact: MistakeImpact::High,
            confidence: "High".into(),
            spell_id: e.id,
            target: Some(target),
            fact: format!(
                "{} did nothing. {target_label} had already taken two {}.",
                e.name,
                meta.dr.plural()
            ),
            tip: format!(
                "Wait for the 20 s {} reset before using {} on {target_label}.",
                meta.dr.singular(),
                e.name
            ),
        });
    }
}

/// R5 (`ctl.wakeup`): owner broke a teammate's breakable non-root control with >= 2 s left,
/// using a spell cast after the control landed, on a non-focus target that did not die within 3 s.
fn detect_wakeup(s: &Segment, ledger: &Ledger, owner_team: u32, out: &mut Vec<Slip>) {
    let mut seen: BTreeSet<(u32, u32, &str)> = BTreeSet::new();
    for b in &ledger.breaks {
        if b.breaker_owner != s.me
            || b.cc_caster == s.me
            || !is_enemy_player(s, &b.target, owner_team)
        {
            continue;
        }
        // Require the original control caster to be a friendly player (teammate).
        if s.players
            .get(&b.cc_caster)
            .is_none_or(|p| p.team != owner_team)
        {
            continue;
        }
        let Some(meta) = dr_meta(b.cc_spell_id) else {
            continue;
        };
        if !meta.seen_1217 || !meta.breakable || meta.dr == DrCategory::Root {
            continue;
        }
        let remaining_ms = b.cc_expected_end_ms.saturating_sub(b.at_ms);
        if remaining_ms < BREAK_MIN_REMAINING_MS {
            continue;
        }
        // Grace window for human reaction time and already-in-flight damage right after CC lands.
        if b.at_ms.saturating_sub(b.cc_start_ms) < BREAK_REACTION_GRACE_MS {
            continue;
        }
        // Suppress if the target died within 3 s of the break (securing a kill).
        let killed_soon = s.events.iter().any(|e| {
            e.player_death
                && e.dst == b.target
                && e.at >= b.at_ms
                && e.at.saturating_sub(b.at_ms) <= BREAK_KILL_GRACE_MS
        });
        if killed_soon {
            continue;
        }
        // Suppress periodic damage ticks (DoTs) or casts/auras started before the control landed.
        let is_periodic_tick = s.events.iter().any(|e| {
            e.kind == "SPELL_PERIODIC_DAMAGE"
                && resolve_owner(s, &e.src) == s.me
                && e.dst == b.target
                && e.id == b.breaker_spell_id
                && e.at.abs_diff(b.at_ms) <= 50
        });
        if is_periodic_tick {
            continue;
        }
        // Require the breaking spell itself (or melee swing) to have been actively cast/swung
        // after the reaction grace window, excluding earlier casts, in-flight hits, and passive procs.
        let actionable_after = b.cc_start_ms.saturating_add(BREAK_REACTION_GRACE_MS);
        let cast_after = if b.breaker_spell_id == 0 {
            s.events.iter().any(|e| {
                e.kind == "SWING_DAMAGE"
                    && resolve_owner(s, &e.src) == s.me
                    && e.dst == b.target
                    && e.at >= actionable_after
                    && e.at <= b.at_ms
            })
        } else {
            s.events.iter().any(|e| {
                e.cast()
                    && resolve_owner(s, &e.src) == s.me
                    && (e.id == b.breaker_spell_id
                        || (!b.breaker_spell_name.is_empty() && e.name == b.breaker_spell_name))
                    && e.at >= actionable_after
                    && e.at <= b.at_ms
            })
        };
        if !cast_after {
            continue;
        }
        // Suppress if the target was already the team's main damage focus in the prior 3 s.
        let focus_start = b.at_ms.saturating_sub(BREAK_FOCUS_WINDOW_MS);
        let mut dmg_by_enemy: BTreeMap<&str, u64> = BTreeMap::new();
        for e in &s.events {
            if e.at < focus_start || e.at >= b.at_ms {
                continue;
            }
            let Some(dmg) = e.damage else { continue };
            if dmg == 0 || !is_enemy_player(s, &e.dst, owner_team) {
                continue;
            }
            let src_owner = resolve_owner(s, &e.src);
            if s.players
                .get(src_owner)
                .is_some_and(|p| p.team == owner_team)
            {
                *dmg_by_enemy.entry(e.dst.as_str()).or_default() += dmg;
            }
        }
        let target_dmg = dmg_by_enemy.get(b.target.as_str()).copied().unwrap_or(0);
        let max_enemy_dmg = dmg_by_enemy.values().copied().max().unwrap_or(0);
        if target_dmg > 0 && target_dmg == max_enemy_dmg {
            continue;
        }
        if !seen.insert((b.cc_start_ms, b.cc_spell_id, b.target.as_str())) {
            continue;
        }
        let target = death::who(s, &b.target);
        let target_label = target.spec.label();
        let breaker = if b.breaker_spell_name.is_empty() {
            "attack"
        } else {
            b.breaker_spell_name.as_str()
        };
        out.push(Slip {
            rule: "ctl.wakeup".into(),
            at_ms: b.at_ms,
            impact: MistakeImpact::High,
            confidence: "High".into(),
            spell_id: b.breaker_spell_id,
            target: Some(target),
            fact: format!(
                "Your {breaker} ended {} on {target_label} with {:.1} s left.",
                b.cc_spell_name,
                f64::from(remaining_ms) / 1000.0
            ),
            tip: format!(
                "Watch for a teammate's {} on {target_label} before hitting them.",
                b.cc_spell_name
            ),
        });
    }
}

/// R9 (`brst.sealed`): owner cast a targeted offensive cooldown (>= 30 s) into a target
/// protected by a school-matching damage immunity that had been up for >= 750 ms.
fn detect_sealed(s: &Segment, ledger: &Ledger, owner_team: u32, out: &mut Vec<Slip>) {
    let mut seen: BTreeSet<(u32, u32, &str)> = BTreeSet::new();
    for e in &s.events {
        if !e.cast() || resolve_owner(s, &e.src) != s.me {
            continue;
        }
        if !is_enemy_player(s, &e.dst, owner_team) {
            continue;
        }
        let Some(spell) = classes::find_spell_by_cast(e.id) else {
            continue;
        };
        if spell.category != SpellCategory::Offense || spell.cd_ms < OFFENSE_MIN_CD_MS {
            continue;
        }
        let Some(imm) = ledger.active_damage_immunity(&e.dst, e.at, e.school) else {
            continue;
        };
        let up_ms = e.at.saturating_sub(imm.start_ms);
        if up_ms < IMMUNITY_MIN_UP_MS {
            continue;
        }
        if !seen.insert((e.at / 250, spell.id, e.dst.as_str())) {
            continue;
        }
        let target = death::who(s, &e.dst);
        let target_label = target.spec.label();
        out.push(Slip {
            rule: "brst.sealed".into(),
            at_ms: e.at,
            impact: MistakeImpact::High,
            confidence: "High".into(),
            spell_id: spell.id,
            target: Some(target),
            fact: format!(
                "{} hit {} on {target_label}. The target had been in {} for {:.1} s.",
                spell.name,
                imm.name,
                imm.name,
                f64::from(up_ms) / 1000.0
            ),
            tip: format!("Hold {} until {} ends or swap targets.", spell.name, imm.name),
        });
    }
}

/// R10 (`brst.bounce`): owner's whitelisted hard-cast spell was reflected by a reflection aura
/// that had already been active for >= 500 ms.
fn detect_bounce(s: &Segment, ledger: &Ledger, owner_team: u32, out: &mut Vec<Slip>) {
    let mut seen: BTreeSet<(u32, u32, &str)> = BTreeSet::new();
    for e in &s.events {
        if !matches!(e.kind.as_str(), "SPELL_MISSED" | "RANGE_MISSED") || e.extra != "REFLECT" {
            continue;
        }
        if resolve_owner(s, &e.src) != s.me || !is_enemy_player(s, &e.dst, owner_team) {
            continue;
        }
        if !is_reflect_hardcast(e.id) {
            continue;
        }
        let Some(refl) = ledger.active_or_recent_reflect(&e.dst, e.at) else {
            continue;
        };
        let up_ms = e.at.saturating_sub(refl.start_ms);
        if up_ms < REFLECT_MIN_UP_MS {
            continue;
        }
        if !seen.insert((e.at / 250, e.id, e.dst.as_str())) {
            continue;
        }
        let target = death::who(s, &e.dst);
        let target_label = target.spec.label();
        out.push(Slip {
            rule: "brst.bounce".into(),
            at_ms: e.at,
            impact: MistakeImpact::High,
            confidence: "High".into(),
            spell_id: e.id,
            target: Some(target),
            fact: format!(
                "{} was up {:.1} s before {} landed on {target_label}.",
                refl.name,
                f64::from(up_ms) / 1000.0,
                e.name
            ),
            tip: format!(
                "Watch for {} on {target_label} before finishing {}.",
                refl.name, e.name
            ),
        });
    }
}

#[cfg(test)]
mod tests {
    use crate::classes::test_helpers::*;
    use crate::{actionable_mistakes, parse};

    fn missed(t_ms: u32, src: u32, dst: u32, id: u32, name: &str, school: u32, miss: &str) -> String {
        at_ms(
            t_ms,
            &format!(
                "SPELL_MISSED,Player-{src},nil,0,0,Player-{dst},nil,0,0,{id},\"{name}\",{school},{miss}"
            ),
        )
    }

    fn broken_spell(
        t_ms: u32,
        breaker: u32,
        victim: u32,
        cc_id: u32,
        cc_name: &str,
        break_id: u32,
        break_name: &str,
    ) -> String {
        at_ms(
            t_ms,
            &format!(
                "SPELL_AURA_BROKEN_SPELL,Player-{breaker},nil,0,0,Player-{victim},nil,0,0,{cc_id},\"{cc_name}\",64,{break_id},\"{break_name}\",1,DEBUFF"
            ),
        )
    }

    #[test]
    fn ctl_walled_fires_on_third_stun_and_respects_immunities_aoe_and_reset() {
        let base = arena([(261, "", ""), (257, "", ""), (64, "", ""), (71, "", "")]);
        // Two stuns landed (Kidney + Cheap Shot), then 3rd single-target stun IMMUNE -> fires.
        let third_stun = base.clone()
            + &at_ms(2000, "SPELL_AURA_APPLIED,Player-0,nil,0,0,Player-1,nil,0,0,408,\"Kidney Shot\",1,DEBUFF")
            + &at_ms(7000, "SPELL_AURA_REMOVED,Player-0,nil,0,0,Player-1,nil,0,0,408,\"Kidney Shot\",1,DEBUFF")
            + &at_ms(8000, "SPELL_AURA_APPLIED,Player-0,nil,0,0,Player-1,nil,0,0,1833,\"Cheap Shot\",1,DEBUFF")
            + &at_ms(10000, "SPELL_AURA_REMOVED,Player-0,nil,0,0,Player-1,nil,0,0,1833,\"Cheap Shot\",1,DEBUFF")
            + &missed(12000, 0, 1, 1833, "Cheap Shot", 1, "IMMUNE")
            + &end_match(20, 0);
        let r = run_round(&third_stun);
        assert_eq!(r.slips.len(), 1);
        assert_eq!(r.slips[0].rule, "ctl.walled");
        assert!(r.slips[0].fact.contains("Cheap Shot did nothing"));

        // Silent when target has Precognition (377362) or Phase Shift (408558).
        for imm_id in [377362u32, 408558] {
            let log = base.clone()
                + &at_ms(2000, "SPELL_AURA_APPLIED,Player-0,nil,0,0,Player-1,nil,0,0,408,\"Kidney Shot\",1,DEBUFF")
                + &at_ms(7000, "SPELL_AURA_REMOVED,Player-0,nil,0,0,Player-1,nil,0,0,408,\"Kidney Shot\",1,DEBUFF")
                + &at_ms(8000, "SPELL_AURA_APPLIED,Player-0,nil,0,0,Player-1,nil,0,0,1833,\"Cheap Shot\",1,DEBUFF")
                + &at_ms(10000, "SPELL_AURA_REMOVED,Player-0,nil,0,0,Player-1,nil,0,0,1833,\"Cheap Shot\",1,DEBUFF")
                + &at_ms(11500, &format!("SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-1,nil,0,0,{imm_id},\"Imm\",1,BUFF"))
                + &missed(12000, 0, 1, 1833, "Cheap Shot", 1, "IMMUNE")
                + &end_match(20, 0);
            assert!(run_round(&log).slips.is_empty(), "immunity {imm_id} must suppress ctl.walled");
        }

        // Silent on AoE stun (Leg Sweep 119381).
        let aoe = base.clone()
            + &at_ms(2000, "SPELL_AURA_APPLIED,Player-0,nil,0,0,Player-1,nil,0,0,408,\"Kidney Shot\",1,DEBUFF")
            + &at_ms(7000, "SPELL_AURA_REMOVED,Player-0,nil,0,0,Player-1,nil,0,0,408,\"Kidney Shot\",1,DEBUFF")
            + &at_ms(8000, "SPELL_AURA_APPLIED,Player-0,nil,0,0,Player-1,nil,0,0,1833,\"Cheap Shot\",1,DEBUFF")
            + &at_ms(10000, "SPELL_AURA_REMOVED,Player-0,nil,0,0,Player-1,nil,0,0,1833,\"Cheap Shot\",1,DEBUFF")
            + &missed(12000, 0, 1, 119381, "Leg Sweep", 1, "IMMUNE")
            + &end_match(20, 0);
        assert!(run_round(&aoe).slips.is_empty());

        // Silent when ledger is NOT immune (only 1 stun landed).
        let not_immune = base
            + &at_ms(2000, "SPELL_AURA_APPLIED,Player-0,nil,0,0,Player-1,nil,0,0,408,\"Kidney Shot\",1,DEBUFF")
            + &at_ms(7000, "SPELL_AURA_REMOVED,Player-0,nil,0,0,Player-1,nil,0,0,408,\"Kidney Shot\",1,DEBUFF")
            + &missed(8000, 0, 1, 1833, "Cheap Shot", 1, "IMMUNE")
            + &end_match(20, 0);
        assert!(run_round(&not_immune).slips.is_empty());
    }

    #[test]
    fn ctl_wakeup_fires_strictly_on_teammate_breakable_non_root_non_focus_direct_hit() {
        let base = arena([(261, "", ""), (257, "", ""), (64, "", ""), (71, "", "")]);
        // Teammate (Player-2) Polymorphs Player-1 at 4s (6s max -> ends 10s).
        // Owner (Player-0) casts Eviscerate at 6.8s and breaks it with 3.2s left -> fires.
        let valid = base.clone()
            + &at_ms(4000, "SPELL_AURA_APPLIED,Player-2,nil,0,0,Player-1,nil,0,0,118,\"Polymorph\",64,DEBUFF")
            + &at_ms(6800, "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-1,nil,0,0,196819,\"Eviscerate\",1")
            + &broken_spell(6800, 0, 1, 118, "Polymorph", 196819, "Eviscerate")
            + &at_ms(6805, "SPELL_AURA_REMOVED,Player-2,nil,0,0,Player-1,nil,0,0,118,\"Polymorph\",64,DEBUFF")
            + &end_match(20, 0);
        let r = run_round(&valid);
        assert_eq!(r.slips.len(), 1);
        assert_eq!(r.slips[0].rule, "ctl.wakeup");
        assert!(r.slips[0].fact.contains("Eviscerate ended Polymorph"));
        assert!(r.slips[0].fact.contains("3.2 s left"));

        // Silent for owner's own control.
        let own_cc = base.clone()
            + &at_ms(4000, "SPELL_AURA_APPLIED,Player-0,nil,0,0,Player-1,nil,0,0,2094,\"Blind\",1,DEBUFF")
            + &at_ms(5000, "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-1,nil,0,0,196819,\"Eviscerate\",1")
            + &broken_spell(5000, 0, 1, 2094, "Blind", 196819, "Eviscerate")
            + &at_ms(5005, "SPELL_AURA_REMOVED,Player-0,nil,0,0,Player-1,nil,0,0,2094,\"Blind\",1,DEBUFF")
            + &end_match(20, 0);
        assert!(run_round(&own_cc).slips.is_empty());

        // Silent for earlier DoT tick (cast before CC landed + periodic damage).
        let dot = base.clone()
            + &at_ms(2000, "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-1,nil,0,0,1943,\"Rupture\",1")
            + &at_ms(4000, "SPELL_AURA_APPLIED,Player-2,nil,0,0,Player-1,nil,0,0,118,\"Polymorph\",64,DEBUFF")
            + &at_ms(5000, "SPELL_PERIODIC_DAMAGE,Player-0,nil,0x511,0,Player-1,nil,0,0,1943,\"Rupture\",1,500,500,-1,1")
            + &broken_spell(5000, 0, 1, 118, "Polymorph", 1943, "Rupture")
            + &at_ms(5005, "SPELL_AURA_REMOVED,Player-2,nil,0,0,Player-1,nil,0,0,118,\"Polymorph\",64,DEBUFF")
            + &end_match(20, 0);
        assert!(run_round(&dot).slips.is_empty());

        // Silent for roots (Frost Nova 122).
        let root = base.clone()
            + &at_ms(4000, "SPELL_AURA_APPLIED,Player-2,nil,0,0,Player-1,nil,0,0,122,\"Frost Nova\",16,DEBUFF")
            + &at_ms(5000, "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-1,nil,0,0,196819,\"Eviscerate\",1")
            + &broken_spell(5000, 0, 1, 122, "Frost Nova", 196819, "Eviscerate")
            + &at_ms(5005, "SPELL_AURA_REMOVED,Player-2,nil,0,0,Player-1,nil,0,0,122,\"Frost Nova\",16,DEBUFF")
            + &end_match(20, 0);
        assert!(run_round(&root).slips.is_empty());

        // Silent for enemy breaker (Player-3 breaks Polymorph).
        let enemy_breaker = base.clone()
            + &at_ms(4000, "SPELL_AURA_APPLIED,Player-2,nil,0,0,Player-1,nil,0,0,118,\"Polymorph\",64,DEBUFF")
            + &broken_spell(5000, 3, 1, 118, "Polymorph", 12294, "Mortal Strike")
            + &at_ms(5005, "SPELL_AURA_REMOVED,Player-2,nil,0,0,Player-1,nil,0,0,118,\"Polymorph\",64,DEBUFF")
            + &end_match(20, 0);
        assert!(run_round(&enemy_breaker).slips.is_empty());

        // Silent when target was the team's focus damage target in the prior 3 s.
        let focus = base
            + &at_ms(3000, "SPELL_DAMAGE,Player-0,nil,0x511,0,Player-1,nil,0,0,196819,\"Eviscerate\",1,50000,50000,-1,1")
            + &at_ms(4000, "SPELL_AURA_APPLIED,Player-2,nil,0,0,Player-1,nil,0,0,118,\"Polymorph\",64,DEBUFF")
            + &at_ms(5000, "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-1,nil,0,0,196819,\"Eviscerate\",1")
            + &broken_spell(5000, 0, 1, 118, "Polymorph", 196819, "Eviscerate")
            + &at_ms(5005, "SPELL_AURA_REMOVED,Player-2,nil,0,0,Player-1,nil,0,0,118,\"Polymorph\",64,DEBUFF")
            + &end_match(20, 0);
        assert!(run_round(&focus).slips.is_empty());
    }

    #[test]
    fn ctl_wakeup_respects_250ms_reaction_grace_window() {
        let base = arena([(261, "", ""), (257, "", ""), (64, "", ""), (71, "", "")]);
        // Break at +150 ms (inside 250 ms reaction grace) must be ignored.
        let in_flight = base.clone()
            + &at_ms(4000, "SPELL_AURA_APPLIED,Player-2,nil,0,0,Player-1,nil,0,0,118,\"Polymorph\",64,DEBUFF")
            + &at_ms(4150, "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-1,nil,0,0,196819,\"Eviscerate\",1")
            + &broken_spell(4150, 0, 1, 118, "Polymorph", 196819, "Eviscerate")
            + &at_ms(4155, "SPELL_AURA_REMOVED,Player-2,nil,0,0,Player-1,nil,0,0,118,\"Polymorph\",64,DEBUFF")
            + &end_match(20, 0);
        assert!(
            run_round(&in_flight).slips.is_empty(),
            "break at +0.15 s must be suppressed by 250 ms reaction grace"
        );

        // Break at +700 ms (well past 250 ms reaction grace) must be flagged as ctl.wakeup.
        let late_break = base
            + &at_ms(4000, "SPELL_AURA_APPLIED,Player-2,nil,0,0,Player-1,nil,0,0,118,\"Polymorph\",64,DEBUFF")
            + &at_ms(4700, "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-1,nil,0,0,196819,\"Eviscerate\",1")
            + &broken_spell(4700, 0, 1, 118, "Polymorph", 196819, "Eviscerate")
            + &at_ms(4705, "SPELL_AURA_REMOVED,Player-2,nil,0,0,Player-1,nil,0,0,118,\"Polymorph\",64,DEBUFF")
            + &end_match(20, 0);
        let r = run_round(&late_break);
        assert_eq!(r.slips.len(), 1);
        assert_eq!(r.slips[0].rule, "ctl.wakeup");
        assert!(r.slips[0].fact.contains("Eviscerate ended Polymorph"));
    }

    #[test]
    fn brst_sealed_fires_at_750ms_silent_at_749ms_and_checks_school() {
        // Owner: Assassination Rogue (259) casting Deathmark (360194, 120 s CD, physical school 1)
        // or Destruction Warlock (267) casting Soul Fire (6353, 45 s CD, fire school 4).
        let rogue = arena([(259, "", ""), (64, "", ""), (256, "", ""), (261, "", "")]);
        let fire_750 = rogue.clone()
            + &at_ms(5000, "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-1,nil,0,0,45438,\"Ice Block\",16,BUFF")
            + &at_ms(5750, "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-1,nil,0,0,360194,\"Deathmark\",1")
            + &at_ms(10000, "SPELL_AURA_REMOVED,Player-1,nil,0,0,Player-1,nil,0,0,45438,\"Ice Block\",16,BUFF")
            + &end_match(20, 0);
        let r = run_round(&fire_750);
        assert_eq!(r.slips.len(), 1);
        assert_eq!(r.slips[0].rule, "brst.sealed");
        assert!(r.slips[0].fact.contains("Ice Block"));

        // Silent at 749 ms.
        let silent_749 = rogue.clone()
            + &at_ms(5000, "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-1,nil,0,0,45438,\"Ice Block\",16,BUFF")
            + &at_ms(5749, "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-1,nil,0,0,360194,\"Deathmark\",1")
            + &at_ms(10000, "SPELL_AURA_REMOVED,Player-1,nil,0,0,Player-1,nil,0,0,45438,\"Ice Block\",16,BUFF")
            + &end_match(20, 0);
        assert!(run_round(&silent_749).slips.is_empty());

        // Physical offensive cooldown (school 1) into Cloak of Shadows (31224, magic-only) is silent.
        let phys_into_cloak = rogue
            + &at_ms(5000, "SPELL_AURA_APPLIED,Player-3,nil,0,0,Player-3,nil,0,0,31224,\"Cloak of Shadows\",32,BUFF")
            + &at_ms(6000, "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-3,nil,0,0,360194,\"Deathmark\",1")
            + &at_ms(10000, "SPELL_AURA_REMOVED,Player-3,nil,0,0,Player-3,nil,0,0,31224,\"Cloak of Shadows\",32,BUFF")
            + &end_match(20, 0);
        assert!(run_round(&phys_into_cloak).slips.is_empty());
    }

    #[test]
    fn brst_bounce_fires_for_hardcast_and_ignores_automatic_effects() {
        let base = arena([(267, "", ""), (71, "", ""), (256, "", ""), (260, "", "")]);
        // Spell Reflection up for 900 ms (and removed 10 ms before REFLECT line, as in live logs).
        let reflected = base.clone()
            + &at_ms(5000, "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-1,nil,0,0,23920,\"Spell Reflection\",1,BUFF")
            + &at_ms(5890, "SPELL_AURA_REMOVED,Player-1,nil,0,0,Player-1,nil,0,0,23920,\"Spell Reflection\",1,BUFF")
            + &missed(5900, 0, 1, 116858, "Chaos Bolt", 4, "REFLECT")
            + &end_match(20, 0);
        let r = run_round(&reflected);
        assert_eq!(r.slips.len(), 1);
        assert_eq!(r.slips[0].rule, "brst.bounce");
        assert!(r.slips[0].fact.contains("Spell Reflection was up 0.9 s before Chaos Bolt landed"));

        // Automatic effect (Pestilence 327093, Chilled 205708) stays silent.
        let auto_effect = base.clone()
            + &at_ms(5000, "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-1,nil,0,0,23920,\"Spell Reflection\",1,BUFF")
            + &missed(6000, 0, 1, 327093, "Pestilence", 32, "REFLECT")
            + &missed(6100, 0, 1, 205708, "Chilled", 16, "REFLECT")
            + &at_ms(7000, "SPELL_AURA_REMOVED,Player-1,nil,0,0,Player-1,nil,0,0,23920,\"Spell Reflection\",1,BUFF")
            + &end_match(20, 0);
        assert!(run_round(&auto_effect).slips.is_empty());

        // Reflect up < 500 ms stays silent.
        let too_fast = base
            + &at_ms(5000, "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-1,nil,0,0,23920,\"Spell Reflection\",1,BUFF")
            + &missed(5499, 0, 1, 116858, "Chaos Bolt", 4, "REFLECT")
            + &end_match(20, 0);
        assert!(run_round(&too_fast).slips.is_empty());
    }

    #[test]
    fn more_than_three_slips_are_all_counted_while_cards_cap_at_three() {
        let mut log = arena([(261, "", ""), (257, "", ""), (64, "", ""), (71, "", "")])
            + &at_ms(2000, "SPELL_AURA_APPLIED,Player-0,nil,0,0,Player-1,nil,0,0,408,\"Kidney Shot\",1,DEBUFF")
            + &at_ms(7000, "SPELL_AURA_REMOVED,Player-0,nil,0,0,Player-1,nil,0,0,408,\"Kidney Shot\",1,DEBUFF")
            + &at_ms(8000, "SPELL_AURA_APPLIED,Player-0,nil,0,0,Player-1,nil,0,0,1833,\"Cheap Shot\",1,DEBUFF")
            + &at_ms(10000, "SPELL_AURA_REMOVED,Player-0,nil,0,0,Player-1,nil,0,0,1833,\"Cheap Shot\",1,DEBUFF");
        for i in 0..4u32 {
            log += &missed(11000 + i * 1000, 0, 1, 1833, "Cheap Shot", 1, "IMMUNE");
        }
        log += &end_match(20, 0);
        let r = run_round(&log);
        assert_eq!(r.slips.len(), 4, "slips must never be truncated");
        assert!(r.findings.len() <= 3, "finding cards stay capped at 3");
        assert_eq!(
            actionable_mistakes(&r).len(),
            4,
            "all 4 slips must enter actionable_mistakes without double-counting"
        );
    }

    #[test]
    fn new_shuffle_round_resets_dr_ledger_cleanly() {
        let mut log = line(0, HEADER);
        // Round 1: two stuns on Player-1 -> immune.
        log += &line(0, "ARENA_MATCH_START,1505,42,Rated Solo Shuffle,1");
        for i in 0..4 {
            log += &line(
                0,
                &format!(
                    "COMBATANT_INFO,Player-{i},{},{}261,[],(0),[]",
                    i % 2,
                    "0,".repeat(22)
                ),
            );
        }
        log += &line(1, "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-1,nil,0x548,0,99,\"Test\",1");
        log += &at_ms(2000, "SPELL_AURA_APPLIED,Player-0,nil,0,0,Player-1,nil,0,0,408,\"Kidney Shot\",1,DEBUFF");
        log += &at_ms(7000, "SPELL_AURA_REMOVED,Player-0,nil,0,0,Player-1,nil,0,0,408,\"Kidney Shot\",1,DEBUFF");
        log += &at_ms(8000, "SPELL_AURA_APPLIED,Player-0,nil,0,0,Player-1,nil,0,0,1833,\"Cheap Shot\",1,DEBUFF");
        log += &at_ms(10000, "SPELL_AURA_REMOVED,Player-0,nil,0,0,Player-1,nil,0,0,1833,\"Cheap Shot\",1,DEBUFF");
        log += &line(11, "UNIT_DIED,0,nil,0,0,Player-1,nil,0x548,0,0");

        // Round 2 starts 1 second later: DR ledger must start empty (IMMUNE without prior stuns stays silent).
        log += &line(12, "ARENA_MATCH_START,1505,42,Rated Solo Shuffle,1");
        for i in 0..4 {
            log += &line(
                12,
                &format!(
                    "COMBATANT_INFO,Player-{i},{},{}261,[],(0),[]",
                    i % 2,
                    "0,".repeat(22)
                ),
            );
        }
        log += &line(13, "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-1,nil,0x548,0,99,\"Test\",1");
        log += &missed(14000, 0, 1, 1833, "Cheap Shot", 1, "IMMUNE");
        log += &line(16, "UNIT_DIED,0,nil,0,0,Player-1,nil,0x548,0,0");

        let rounds = parse::parse_str(&log);
        assert_eq!(rounds.len(), 2);
        assert!(rounds[1].round.slips.is_empty(), "new Shuffle round must start with empty DR state");
    }
}
