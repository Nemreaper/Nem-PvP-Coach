//! Ticket 02 slice tests: CC rules completion & overlap alignment (`cc-001`..`004`),
//! parser-retained `SPELL_SUMMON 204336` + `Ledger.grounding_totems` (`B3`),
//! Director `D1` reactive outplay, `C10` PB-AoE presence check, and `G1` reachability guards.
use engine::{MistakeImpact, Side, import, round_mistakes};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

static SEQ: AtomicU64 = AtomicU64::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("nem-t02-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

struct ImportedRound {
    round: engine::Round,
    dir: PathBuf,
}

impl std::ops::Deref for ImportedRound {
    type Target = engine::Round;
    fn deref(&self) -> &Self::Target {
        &self.round
    }
}

impl Drop for ImportedRound {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn import_log(tag: &str, log: &str) -> ImportedRound {
    let dir = temp_dir(tag);
    let log_path = dir.join("WoWCombatLog-t02.txt");
    let db = dir.join("coach.sqlite");
    fs::write(&log_path, log).unwrap();
    let rep = import(&log_path, &db).unwrap();
    assert_eq!(
        rep.matches.len(),
        1,
        "fixture {tag} must import exactly 1 match; warnings={:?}",
        rep.warnings
    );
    ImportedRound {
        round: rep.matches[0].rounds[0].clone(),
        dir,
    }
}

fn header_3v3(map_id: u32, specs: [(u32, u32); 6]) -> String {
    let mut s = format!(
        "12/5/2026 07:00:00.000-8  COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7,PROJECT_ID,1\r\n\
         12/5/2026 07:00:00.000-8  ARENA_MATCH_START,{map_id},42,3v3,1\r\n"
    );
    for (i, (team, spec_id)) in specs.iter().enumerate() {
        s.push_str(&format!(
            "12/5/2026 07:00:00.000-8  COMBATANT_INFO,Player-{i},{team},{}{spec_id},[],(0),[]\r\n",
            "0,".repeat(22)
        ));
    }
    s
}

#[test]
fn t02_real_log_grounding_totem_polymorph_immune_positive_and_reactive_d1_and_unique_binding() {
    // Sanitized real-log positive fixture from Archive-WoWCombatLog-120526_065035.txt:
    // start=L13126 (2167 3v3), ci=L13127-L13132, summon=L27400 (+138_353 ms),
    // Polymorph cast=L27554 & IMMUNE=L27555 (+140_396 ms, +2_043 ms after summon).
    // POV assigned to Fire Mage (Player-0, team 0, spec 63) per G1.
    let mut log = header_3v3(
        2167,
        [(0, 63), (0, 105), (0, 261), (1, 261), (1, 264), (1, 265)],
    );
    log.push_str(concat!(
        "12/5/2026 07:00:05.000-8  SPELL_CAST_SUCCESS,Player-0,\"Mage\",0x511,0,Player-4,\"Shaman\",0x548,0,133,\"Fireball\",4\r\n",
        // Proactive Grounding Totem (NPC 5925) summoned at 07:02:18.353; Polymorph + IMMUNE at +2,043 ms.
        "12/5/2026 07:02:18.353-8  SPELL_CAST_SUCCESS,Player-4,\"Shaman\",0x548,0,0000000000000000,nil,0x80000000,0,204336,\"Grounding Totem\",0x8\r\n",
        "12/5/2026 07:02:18.353-8  SPELL_SUMMON,Player-4,\"Shaman\",0x548,0,Creature-0-4216-2167-14034-5925-00001428E8,\"Grounding Totem\",0xa28,0,204336,\"Grounding Totem\",0x8\r\n",
        "12/5/2026 07:02:20.396-8  SPELL_CAST_SUCCESS,Player-0,\"Mage\",0x511,0,Creature-0-4216-2167-14034-5925-00001428E8,\"Grounding Totem\",0x12148,0,118,\"Polymorph\",0x40\r\n",
        "12/5/2026 07:02:20.396-8  SPELL_MISSED,Player-0,\"Mage\",0x511,0,Creature-0-4216-2167-14034-5925-00001428E8,\"Grounding Totem\",0x12148,0,118,\"Polymorph\",0x40,IMMUNE,nil,ST\r\n",
        // Guardrail D2: a second Polymorph cast 50 ms later with NO second tied miss must NOT reuse the consumed miss.
        "12/5/2026 07:02:20.446-8  SPELL_CAST_SUCCESS,Player-0,\"Mage\",0x511,0,Creature-0-4216-2167-14034-5925-00001428E8,\"Grounding Totem\",0x12148,0,118,\"Polymorph\",0x40\r\n",
        // Reactive (< 500 ms) Grounding Totem summon at 07:03:00.000; Polymorph + IMMUNE at +250 ms -> D1 Opportunity/Low!
        "12/5/2026 07:03:00.000-8  SPELL_SUMMON,Player-4,\"Shaman\",0x548,0,Creature-0-4216-2167-14034-5925-00001428E9,\"Grounding Totem\",0xa28,0,204336,\"Grounding Totem\",0x8\r\n",
        "12/5/2026 07:03:00.250-8  SPELL_CAST_SUCCESS,Player-0,\"Mage\",0x511,0,Creature-0-4216-2167-14034-5925-00001428E9,\"Grounding Totem\",0x12148,0,118,\"Polymorph\",0x40\r\n",
        "12/5/2026 07:03:00.250-8  SPELL_MISSED,Player-0,\"Mage\",0x511,0,Creature-0-4216-2167-14034-5925-00001428E9,\"Grounding Totem\",0x12148,0,118,\"Polymorph\",0x40,IMMUNE,nil,ST\r\n",
        // Totem destroyed early by UNIT_DIED at +400 ms; a miss at +600 ms must NOT match expired totem!
        "12/5/2026 07:03:30.000-8  SPELL_SUMMON,Player-4,\"Shaman\",0x548,0,Creature-0-4216-2167-14034-5925-00001428EA,\"Grounding Totem\",0xa28,0,204336,\"Grounding Totem\",0x8\r\n",
        "12/5/2026 07:03:30.400-8  UNIT_DIED,0,nil,0,0,Creature-0-4216-2167-14034-5925-00001428EA,\"Grounding Totem\",0xa28,0,0\r\n",
        "12/5/2026 07:03:30.600-8  SPELL_CAST_SUCCESS,Player-0,\"Mage\",0x511,0,Creature-0-4216-2167-14034-5925-00001428EA,\"Grounding Totem\",0x12148,0,118,\"Polymorph\",0x40\r\n",
        "12/5/2026 07:03:30.600-8  SPELL_MISSED,Player-0,\"Mage\",0x511,0,Creature-0-4216-2167-14034-5925-00001428EA,\"Grounding Totem\",0x12148,0,118,\"Polymorph\",0x40,IMMUNE,nil,ST\r\n",
        "12/5/2026 07:04:00.000-8  ARENA_MATCH_END,0,240,1900,1900\r\n",
    ));
    let r = import_log("grounding-pos", &log);
    let blocked: Vec<_> = round_mistakes(&r, false)
        .into_iter()
        .filter(|m| m.rule_slug == "ctl.blocked")
        .collect();
    assert_eq!(
        blocked.len(),
        2,
        "expected exactly 1 proactive + 1 reactive Grounding ctl.blocked (unique 1-to-1 miss binding + dead-totem close), got: {blocked:?}"
    );
    // 1. Real-log proactive (+2_043 ms)
    let p = &blocked[0];
    assert_eq!(p.impact, MistakeImpact::High);
    assert_eq!(p.confidence, "High");
    assert_eq!(p.short_tag, "CC BLOCKED");
    assert_eq!(p.spell.as_deref(), Some("Polymorph"));
    let tgt = p.target.as_ref().expect("Shaman counter source attributed");
    assert_eq!(tgt.side, Side::Enemy);
    assert_eq!(tgt.spec.id, 264);
    assert!(p.text.contains("intended target not logged"));
    // 2. Reactive D1 (+250 ms)
    let rx = &blocked[1];
    assert_eq!(rx.impact, MistakeImpact::Opportunity);
    assert_eq!(rx.confidence, "Low");
    assert_eq!(rx.short_tag, "CC COUNTERED");
    assert!(rx.text.contains("was countered by Grounding Totem"));
    assert!(rx.tip.contains("low confidence"));
}

#[test]
fn t02_real_log_grounding_negatives_landed_polymorph_landed_cyclone_and_unclassified_bare_fear() {
    // 1. Landed-after-totem Polymorph (sanitized Archive-WoWCombatLog-120626_050237.txt
    //    L715520-L715526, L718537-L718538, L718697, L718701). POV = Frost Mage (spec 64).
    let mut poly_log = header_3v3(
        2509,
        [(0, 64), (0, 259), (0, 105), (1, 254), (1, 259), (1, 264)],
    );
    poly_log.push_str(concat!(
        "12/5/2026 07:00:05.000-8  SPELL_CAST_SUCCESS,Player-0,\"Mage\",0x511,0,Player-5,\"Shaman\",0x548,0,116,\"Frostbolt\",16\r\n",
        "12/5/2026 07:00:53.929-8  SPELL_CAST_SUCCESS,Player-5,\"Shaman\",0x548,0,0000000000000000,nil,0x80000000,0,204336,\"Grounding Totem\",0x8\r\n",
        "12/5/2026 07:00:53.929-8  SPELL_SUMMON,Player-5,\"Shaman\",0x548,0,Creature-0-3887-2509-22393-5925-000015A2D2,\"Grounding Totem\",0xa28,0,204336,\"Grounding Totem\",0x8\r\n",
        "12/5/2026 07:00:55.827-8  SPELL_CAST_SUCCESS,Player-0,\"Mage\",0x511,0,Player-5,\"Shaman\",0x548,0,118,\"Polymorph\",0x40\r\n",
        "12/5/2026 07:00:55.827-8  SPELL_AURA_APPLIED,Player-0,\"Mage\",0x511,0,Player-5,\"Shaman\",0x548,0,118,\"Polymorph\",0x40,DEBUFF\r\n",
        "12/5/2026 07:01:20.000-8  ARENA_MATCH_END,0,80,1900,1900\r\n",
    ));
    let r_poly = import_log("landed-poly", &poly_log);
    assert!(
        round_mistakes(&r_poly, false)
            .iter()
            .all(|m| m.rule_slug != "ctl.blocked"),
        "landed Polymorph after Grounding summon must emit 0 ctl.blocked"
    );

    // 2. Landed-after-totem Cyclone (sanitized Archive-WoWCombatLog-120926_171509.txt
    //    L47-L53, L5696-L5697, L5853, L5856). POV = Balance Druid (spec 102, team 1).
    let mut cyc_log = header_3v3(
        2547,
        [(0, 64), (0, 264), (0, 254), (1, 258), (1, 102), (1, 257)],
    );
    cyc_log.push_str(concat!(
        "12/5/2026 07:00:05.000-8  SPELL_CAST_SUCCESS,Player-4,\"Druid\",0x511,0,Player-0,\"Mage\",0x548,0,190984,\"Wrath\",8\r\n",
        "12/5/2026 07:01:07.667-8  SPELL_CAST_SUCCESS,Player-1,\"Shaman\",0x548,0,0000000000000000,nil,0x80000000,0,204336,\"Grounding Totem\",0x8\r\n",
        "12/5/2026 07:01:07.667-8  SPELL_SUMMON,Player-1,\"Shaman\",0x548,0,Creature-0-3783-2547-263-5925-000019FD9D,\"Grounding Totem\",0xa28,0,204336,\"Grounding Totem\",0x8\r\n",
        "12/5/2026 07:01:08.643-8  SPELL_CAST_SUCCESS,Player-4,\"Druid\",0x511,0,Player-0,\"Mage\",0x548,0,33786,\"Cyclone\",0x8\r\n",
        "12/5/2026 07:01:08.644-8  SPELL_AURA_APPLIED,Player-4,\"Druid\",0x511,0,Player-0,\"Mage\",0x548,0,33786,\"Cyclone\",0x8,DEBUFF\r\n",
        "12/5/2026 07:01:30.000-8  ARENA_MATCH_END,1,90,1900,1900\r\n",
    ));
    let r_cyc = import_log("landed-cyc", &cyc_log);
    assert!(
        round_mistakes(&r_cyc, false)
            .iter()
            .all(|m| m.rule_slug != "ctl.blocked"),
        "landed Cyclone after Grounding summon must emit 0 ctl.blocked"
    );

    // 3. Unclassified bare Fear to totem without tied SPELL_MISSED (sanitized
    //    Archive-WoWCombatLog-120326_172911.txt L6748->L6843) + nearby-summon-only negative.
    //    POV = Destruction Warlock (spec 267, team 1).
    let mut fear_log = header_3v3(
        1505,
        [(0, 254), (0, 260), (0, 264), (1, 103), (1, 267), (1, 256)],
    );
    fear_log.push_str(concat!(
        "12/5/2026 07:00:05.000-8  SPELL_CAST_SUCCESS,Player-4,\"Lock\",0x511,0,Player-0,\"Hunter\",0x548,0,29722,\"Incinerate\",4\r\n",
        "12/5/2026 07:00:30.648-8  SPELL_SUMMON,Player-2,\"Shaman\",0x548,0,Creature-0-3018-1505-2726-5925-00009217F3,\"Grounding Totem\",0xa28,0,204336,\"Grounding Totem\",0x8\r\n",
        // Bare cast to totem with ZERO tied SPELL_MISSED -> unclassified (0 ctl.blocked)
        "12/5/2026 07:00:31.580-8  SPELL_CAST_SUCCESS,Player-4,\"Lock\",0x511,0,Creature-0-3018-1505-2726-5925-00009217F3,\"Grounding Totem\",0x2112,0,5782,\"Fear\",0x20\r\n",
        // Nearby summon alone while casting Fear at player with no miss -> 0 ctl.blocked
        "12/5/2026 07:00:32.000-8  SPELL_CAST_SUCCESS,Player-4,\"Lock\",0x511,0,Player-0,\"Hunter\",0x548,0,5782,\"Fear\",0x20\r\n",
        "12/5/2026 07:01:00.000-8  ARENA_MATCH_END,1,60,1900,1900\r\n",
    ));
    let r_fear = import_log("bare-fear", &fear_log);
    assert!(
        round_mistakes(&r_fear, false)
            .iter()
            .all(|m| m.rule_slug != "ctl.blocked"),
        "B3: bare Fear to totem without tied failure and nearby summon alone must emit 0 ctl.blocked"
    );
}

#[test]
fn t02_ctl_blocked_immunity_proactive_reactive_d1_and_pb_aoe_25yd_presence_vs_zoning() {
    // Synthetic-only coverage for immunity proactive/reactive D1 and PB-AoE C10 checks.
    let mut log = header_3v3(
        1505,
        [(0, 269), (0, 256), (0, 254), (1, 64), (1, 257), (1, 261)],
    );
    log.push_str(concat!(
        // Position samples: Owner at (0, 0), Enemy Mage at (10, 0) [within 25 yd].
        "12/5/2026 07:00:10.000-8  SPELL_CAST_SUCCESS,Player-0,\"Monk\",0x511,0,Player-3,\"Mage\",0x548,0,100780,\"Tiger Palm\",1,Player-0,0000000000000000,1000,1000,0,0,0,0,0,0,0,0,0,0,0.0,0.0,0,0.0,344\r\n",
        "12/5/2026 07:00:10.000-8  SPELL_CAST_SUCCESS,Player-3,\"Mage\",0x548,0,Player-0,\"Monk\",0x511,0,116,\"Frostbolt\",16,Player-3,0000000000000000,1000,1000,0,0,0,0,0,0,0,0,0,0,10.0,0.0,0,0.0,344\r\n",
        // 1. Proactive immunity (>= 500 ms): Ice Block applied at 10.0s, Paralysis IMMUNE at 10.8s (+800 ms) -> High/High CC BLOCKED
        "12/5/2026 07:00:10.000-8  SPELL_AURA_APPLIED,Player-3,\"Mage\",0x548,0,Player-3,\"Mage\",0x548,0,45438,\"Ice Block\",16,BUFF\r\n",
        "12/5/2026 07:00:10.800-8  SPELL_CAST_SUCCESS,Player-0,\"Monk\",0x511,0,Player-3,\"Mage\",0x548,0,115078,\"Paralysis\",1\r\n",
        "12/5/2026 07:00:10.800-8  SPELL_MISSED,Player-0,\"Monk\",0x511,0,Player-3,\"Mage\",0x548,0,115078,\"Paralysis\",1,IMMUNE,nil\r\n",
        "12/5/2026 07:00:14.000-8  SPELL_AURA_REMOVED,Player-3,\"Mage\",0x548,0,Player-3,\"Mage\",0x548,0,45438,\"Ice Block\",16,BUFF\r\n",
        // 2. Reactive D1 immunity (< 500 ms): Phase Shift 408558 applied at 20.0s, Paralysis IMMUNE at 20.2s (+200 ms) -> Opportunity/Low CC COUNTERED
        "12/5/2026 07:00:20.000-8  SPELL_AURA_APPLIED,Player-4,\"Priest\",0x548,0,Player-4,\"Priest\",0x548,0,408558,\"Phase Shift\",2,BUFF\r\n",
        "12/5/2026 07:00:20.200-8  SPELL_CAST_SUCCESS,Player-0,\"Monk\",0x511,0,Player-4,\"Priest\",0x548,0,115078,\"Paralysis\",1\r\n",
        "12/5/2026 07:00:20.200-8  SPELL_MISSED,Player-0,\"Monk\",0x511,0,Player-4,\"Priest\",0x548,0,115078,\"Paralysis\",1,IMMUNE,nil\r\n",
        "12/5/2026 07:00:21.000-8  SPELL_AURA_REMOVED,Player-4,\"Priest\",0x548,0,Player-4,\"Priest\",0x548,0,408558,\"Phase Shift\",2,BUFF\r\n",
        // 3. PB-AoE Leg Sweep (119381) at 30.0s with fresh positions within 25 yd (15 yd) & zero enemy outcomes -> Opportunity/Medium, target = None
        "12/5/2026 07:00:29.500-8  SPELL_CAST_SUCCESS,Player-0,\"Monk\",0x511,0,Player-3,\"Mage\",0x548,0,100780,\"Tiger Palm\",1,Player-0,0000000000000000,1000,1000,0,0,0,0,0,0,0,0,0,0,0.0,0.0,0,0.0,344\r\n",
        "12/5/2026 07:00:29.500-8  SPELL_CAST_SUCCESS,Player-3,\"Mage\",0x548,0,Player-0,\"Monk\",0x511,0,116,\"Frostbolt\",16,Player-3,0000000000000000,1000,1000,0,0,0,0,0,0,0,0,0,0,15.0,0.0,0,0.0,344\r\n",
        "12/5/2026 07:00:30.000-8  SPELL_CAST_SUCCESS,Player-0,\"Monk\",0x511,0,0000000000000000,nil,0x80000000,0,119381,\"Leg Sweep\",1\r\n",
        // 4. PB-AoE Leg Sweep at 45.0s with NO fresh positions (stale > 1.5 s) -> fail closed (0 emit)!
        "12/5/2026 07:00:45.000-8  SPELL_CAST_SUCCESS,Player-0,\"Monk\",0x511,0,0000000000000000,nil,0x80000000,0,119381,\"Leg Sweep\",1\r\n",
        // 5. Ground-targeted zoning CC (Freezing Trap 187650) with fresh positions -> excluded permanently!
        "12/5/2026 07:00:54.500-8  SPELL_CAST_SUCCESS,Player-0,\"Monk\",0x511,0,Player-3,\"Mage\",0x548,0,100780,\"Tiger Palm\",1,Player-0,0000000000000000,1000,1000,0,0,0,0,0,0,0,0,0,0,0.0,0.0,0,0.0,344\r\n",
        "12/5/2026 07:00:54.500-8  SPELL_CAST_SUCCESS,Player-3,\"Mage\",0x548,0,Player-0,\"Monk\",0x511,0,116,\"Frostbolt\",16,Player-3,0000000000000000,1000,1000,0,0,0,0,0,0,0,0,0,0,15.0,0.0,0,0.0,344\r\n",
        "12/5/2026 07:00:55.000-8  SPELL_CAST_SUCCESS,Player-0,\"Monk\",0x511,0,0000000000000000,nil,0x80000000,0,187650,\"Freezing Trap\",16\r\n",
        "12/5/2026 07:01:10.000-8  ARENA_MATCH_END,0,70,1900,1900\r\n",
    ));
    let r = import_log("blocked-arms", &log);
    let blocked: Vec<_> = round_mistakes(&r, false)
        .into_iter()
        .filter(|m| m.rule_slug == "ctl.blocked")
        .collect();
    assert_eq!(
        blocked.len(),
        2,
        "Only verified targeted CC immunity (proactive + reactive D1) emits; PB-AoE zero-contact and zoning stay suppressed: {blocked:?}"
    );
    assert_eq!(blocked[0].impact, MistakeImpact::High);
    assert_eq!(blocked[0].confidence, "High");
    assert_eq!(blocked[0].short_tag, "CC BLOCKED");
    assert!(
        blocked[0]
            .tip
            .contains("Ice Block was active on Frost Mage")
    );
    assert_eq!(blocked[1].impact, MistakeImpact::Opportunity);
    assert_eq!(blocked[1].confidence, "Low");
    assert_eq!(blocked[1].short_tag, "CC COUNTERED");
    assert_eq!(
        blocked[1].text,
        "Paralysis on Holy Priest was countered by Phase Shift."
    );
}

#[test]
fn t02_ctl_wakeup_real_log_scatter_shot_self_break_cleave_and_dot_suppression() {
    // Sanitized real-log Scatter Shot break fixture from Archive-WoWCombatLog-120526_065035.txt:
    // start=L50 (2373 3v3), ci=L51-L56, break=L8417 (WW Monk breaks Hunter's Scatter Shot with Fists of Fury).
    // POV = WW Monk (Player-4, team 0, spec 269).
    let mut log = header_3v3(
        2373,
        [(1, 63), (1, 105), (1, 261), (0, 105), (0, 269), (0, 254)],
    );
    log.push_str(concat!(
        // Establish focus on enemy Rogue (Player-2) so Mage (Player-0) is non-focus.
        "12/5/2026 07:00:08.000-8  SPELL_DAMAGE,Player-4,\"Monk\",0x511,0,Player-2,\"Rogue\",0x548,0,107428,\"Rising Sun Kick\",1,Player-2,0000000000000000,800000,1000000,0,0,0,0,0,0,0,0,0,0,0.0,0.0,0,0.0,344,50000,50000,-1,1,0,0,0,nil,nil,nil\r\n",
        // 1. Teammate Hunter casts Scatter Shot (213691, 4s) on Enemy Mage at 10.0s; Owner Monk casts Fists of Fury (113656) at 10.5s, breaks at 10.918s (L8417 pattern).
        "12/5/2026 07:00:10.000-8  SPELL_AURA_APPLIED,Player-5,\"AllyHunter\",0x512,0,Player-0,\"EnemyMage\",0x548,0,213691,\"Scatter Shot\",0x1,DEBUFF\r\n",
        "12/5/2026 07:00:10.500-8  SPELL_CAST_SUCCESS,Player-4,\"Monk\",0x511,0,Player-0,\"EnemyMage\",0x548,0,113656,\"Fists of Fury\",0x1\r\n",
        "12/5/2026 07:00:10.918-8  SPELL_AURA_BROKEN_SPELL,Player-4,\"Monk\",0x511,0,Player-0,\"EnemyMage\",0x548,0,213691,\"Scatter Shot\",0x1,117418,\"Fists of Fury\",1,DEBUFF\r\n",
        "12/5/2026 07:00:10.918-8  SPELL_AURA_REMOVED,Player-5,\"AllyHunter\",0x512,0,Player-0,\"EnemyMage\",0x548,0,213691,\"Scatter Shot\",0x1,DEBUFF\r\n",
        // 2. Owner self-break (Paralysis 115078 at 35.0s -> owner Tiger Palm cast at 35.5s -> breaks at 35.6s) -> High/High!
        "12/5/2026 07:00:35.000-8  SPELL_AURA_APPLIED,Player-4,\"Monk\",0x511,0,Player-1,\"EnemyDruid\",0x548,0,115078,\"Paralysis\",1,DEBUFF\r\n",
        "12/5/2026 07:00:35.500-8  SPELL_CAST_SUCCESS,Player-4,\"Monk\",0x511,0,Player-1,\"EnemyDruid\",0x548,0,100780,\"Tiger Palm\",1\r\n",
        "12/5/2026 07:00:35.600-8  SPELL_AURA_BROKEN_SPELL,Player-4,\"Monk\",0x511,0,Player-1,\"EnemyDruid\",0x548,0,115078,\"Paralysis\",1,100780,\"Tiger Palm\",1,DEBUFF\r\n",
        "12/5/2026 07:00:35.600-8  SPELL_AURA_REMOVED,Player-4,\"Monk\",0x511,0,Player-1,\"EnemyDruid\",0x548,0,115078,\"Paralysis\",1,DEBUFF\r\n",
        // 3. Synthetic active cleave/splash break (different child spell ID/name while owner actively cast in window) -> Opportunity/Low!
        "12/5/2026 07:01:00.000-8  SPELL_AURA_APPLIED,Player-5,\"AllyHunter\",0x512,0,Player-0,\"EnemyMage\",0x548,0,213691,\"Scatter Shot\",0x1,DEBUFF\r\n",
        "12/5/2026 07:01:00.400-8  SPELL_CAST_SUCCESS,Player-4,\"Monk\",0x511,0,Player-2,\"Rogue\",0x548,0,101546,\"Spinning Crane Kick\",1\r\n",
        "12/5/2026 07:01:00.600-8  SPELL_AURA_BROKEN_SPELL,Player-4,\"Monk\",0x511,0,Player-0,\"EnemyMage\",0x548,0,213691,\"Scatter Shot\",0x1,319190,\"Bleak Powder\",1,DEBUFF\r\n",
        "12/5/2026 07:01:00.600-8  SPELL_AURA_REMOVED,Player-5,\"AllyHunter\",0x512,0,Player-0,\"EnemyMage\",0x548,0,213691,\"Scatter Shot\",0x1,DEBUFF\r\n",
        // 4. Pre-CC DoT applied BEFORE CC start -> suppressed even when owner casts actively!
        "12/5/2026 07:01:25.000-8  SPELL_AURA_APPLIED,Player-4,\"Monk\",0x511,0,Player-1,\"EnemyDruid\",0x548,0,12654,\"Ignite\",4,DEBUFF\r\n",
        "12/5/2026 07:01:30.000-8  SPELL_AURA_APPLIED,Player-5,\"AllyHunter\",0x512,0,Player-1,\"EnemyDruid\",0x548,0,213691,\"Scatter Shot\",0x1,DEBUFF\r\n",
        "12/5/2026 07:01:30.500-8  SPELL_CAST_SUCCESS,Player-4,\"Monk\",0x511,0,Player-2,\"Rogue\",0x548,0,100780,\"Tiger Palm\",1\r\n",
        "12/5/2026 07:01:30.600-8  SPELL_AURA_BROKEN_SPELL,Player-4,\"Monk\",0x511,0,Player-1,\"EnemyDruid\",0x548,0,213691,\"Scatter Shot\",0x1,12654,\"Ignite\",4,DEBUFF\r\n",
        "12/5/2026 07:01:30.600-8  SPELL_AURA_REMOVED,Player-5,\"AllyHunter\",0x512,0,Player-1,\"EnemyDruid\",0x548,0,213691,\"Scatter Shot\",0x1,DEBUFF\r\n",
        "12/5/2026 07:01:45.000-8  ARENA_MATCH_END,0,105,1900,1900\r\n",
    ));
    let r = import_log("wakeup-all", &log);
    let wakeups: Vec<_> = round_mistakes(&r, false)
        .into_iter()
        .filter(|m| m.rule_slug == "ctl.wakeup")
        .collect();
    assert_eq!(
        wakeups.len(),
        3,
        "pre-CC DoT must be suppressed; got {wakeups:?}"
    );
    assert_eq!(wakeups[0].impact, MistakeImpact::High);
    assert_eq!(wakeups[0].confidence, "High");
    assert!(wakeups[0].text.contains("Fists of Fury"));
    assert_eq!(wakeups[1].impact, MistakeImpact::High);
    assert!(wakeups[1].tip.contains("broke your Paralysis"));
    assert_eq!(wakeups[2].impact, MistakeImpact::Opportunity);
    assert_eq!(wakeups[2].confidence, "Low");
    assert!(
        wakeups[2]
            .text
            .contains("Your splash/cleave hit (Bleak Powder) ended Scatter Shot")
    );
}

#[test]
fn t02_ctl_stacked_boundaries_1499_vs_1500_active_and_1500_vs_1501_remaining_in_2v2_and_3v3() {
    // Synthetic-only boundary checks for cc-004 (`>= 1_500 ms` active AND strictly `> 1_500 ms` remaining).
    // Hammer of Justice (853, stun max_ms = 6_000 ms). Natural end recorded explicitly to isolate exact ms.
    let run_case = |bracket: &str, active_ms: u32, rem_ms: u32| -> Vec<engine::RoundMistake> {
        let overlap_at = 10_000 + active_ms;
        let natural_end = overlap_at + rem_ms;
        let fmt_t = |ms: u32| format!("12/5/2026 07:00:{:02}.{:03}-8", ms / 1000, ms % 1000);
        let log = format!(
            "12/5/2026 07:00:00.000-8  COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7,PROJECT_ID,1\r\n\
             12/5/2026 07:00:00.000-8  ARENA_MATCH_START,1505,42,{bracket},1\r\n\
             12/5/2026 07:00:00.000-8  COMBATANT_INFO,Player-0,0,{}{},[],(0),[]\r\n\
             12/5/2026 07:00:00.000-8  COMBATANT_INFO,Player-1,0,{}{},[],(0),[]\r\n\
             12/5/2026 07:00:00.000-8  COMBATANT_INFO,Player-2,1,{}{},[],(0),[]\r\n\
             12/5/2026 07:00:00.000-8  COMBATANT_INFO,Player-3,1,{}{},[],(0),[]\r\n\
             {}  SPELL_CAST_SUCCESS,Player-0,\"Owner\",0x511,0,Player-2,\"Enemy\",0x548,0,99,\"Opener\",1\r\n\
             {}  SPELL_AURA_APPLIED,Player-1,\"Ally\",0x512,0,Player-2,\"Enemy\",0x548,0,853,\"Hammer of Justice\",2,DEBUFF\r\n\
             {}  SPELL_AURA_APPLIED,Player-0,\"Owner\",0x511,0,Player-2,\"Enemy\",0x548,0,1833,\"Cheap Shot\",1,DEBUFF\r\n\
             {}  SPELL_AURA_REMOVED,Player-1,\"Ally\",0x512,0,Player-2,\"Enemy\",0x548,0,853,\"Hammer of Justice\",2,DEBUFF\r\n\
             {}  SPELL_AURA_REMOVED,Player-0,\"Owner\",0x511,0,Player-2,\"Enemy\",0x548,0,1833,\"Cheap Shot\",1,DEBUFF\r\n\
             12/5/2026 07:00:50.000-8  ARENA_MATCH_END,0,50,1900,1900\r\n",
            "0,".repeat(22),
            261,
            "0,".repeat(22),
            70,
            "0,".repeat(22),
            64,
            "0,".repeat(22),
            256,
            fmt_t(5_000),
            fmt_t(10_000),
            fmt_t(overlap_at),
            fmt_t(natural_end),
            fmt_t(overlap_at + 3_000),
        );
        let r = import_log(&format!("stk-{bracket}-{active_ms}-{rem_ms}"), &log);
        round_mistakes(&r, false)
            .into_iter()
            .filter(|m| m.rule_slug == "ctl.stacked")
            .collect()
    };

    for bracket in ["2v2", "3v3"] {
        assert!(
            run_case(bracket, 1_499, 2_500).is_empty(),
            "{bracket}: active 1_499 ms (< 1_500) must NOT fire"
        );
        assert!(
            run_case(bracket, 1_500, 1_500).is_empty(),
            "{bracket}: remaining == 1_500 ms (not strictly > 1_500) must NOT fire"
        );
        let hit = run_case(bracket, 1_500, 1_501);
        assert_eq!(
            hit.len(),
            1,
            "{bracket}: active 1_500 ms AND remaining 1_501 ms MUST fire"
        );
        assert_eq!(hit[0].impact, MistakeImpact::High);
        assert_eq!(hit[0].spell.as_deref(), Some("Cheap Shot"));
    }
}

#[test]
fn f3_partial_aoe_cc_deferred_and_full_miss_preserved() {
    // B1 (Omit-PartialAoE): Windwalker Monk (269) casts Leg Sweep (119381):
    //   - Enemy 1 (Frost Mage, Player-3) & Enemy 2 (Disc Priest, Player-4) are STUNNED
    //   - Enemy 3 (Ret Paladin, Player-5) has Divine Shield (642) active -> SPELL_MISSED IMMUNE.
    // Partial-AoE-block coaching is deferred -> MUST emit 0 ctl.blocked cards (NEVER High full CC miss).
    let mut partial_log = header_3v3(
        2167,
        [(0, 269), (0, 71), (0, 105), (1, 64), (1, 256), (1, 70)],
    );
    partial_log.push_str(concat!(
        "12/5/2026 07:00:05.000-8  SPELL_CAST_SUCCESS,Player-0,\"Monk\",0x511,0,Player-3,\"Mage\",0x548,0,100780,\"Tiger Palm\",1\r\n",
        "12/5/2026 07:00:10.000-8  SPELL_AURA_APPLIED,Player-5,\"Pal\",0x548,0,Player-5,\"Pal\",0x548,0,642,\"Divine Shield\",2,BUFF\r\n",
        "12/5/2026 07:00:12.000-8  SPELL_CAST_SUCCESS,Player-0,\"Monk\",0x511,0,0000000000000000,nil,0x80000000,0,119381,\"Leg Sweep\",1\r\n",
        "12/5/2026 07:00:12.000-8  SPELL_AURA_APPLIED,Player-0,\"Monk\",0x511,0,Player-3,\"Mage\",0x548,0,119381,\"Leg Sweep\",1,DEBUFF\r\n",
        "12/5/2026 07:00:12.000-8  SPELL_AURA_APPLIED,Player-0,\"Monk\",0x511,0,Player-4,\"Priest\",0x548,0,119381,\"Leg Sweep\",1,DEBUFF\r\n",
        "12/5/2026 07:00:12.000-8  SPELL_MISSED,Player-0,\"Monk\",0x511,0,Player-5,\"Pal\",0x548,0,119381,\"Leg Sweep\",1,IMMUNE,nil,ST\r\n",
        "12/5/2026 07:00:15.000-8  SPELL_AURA_REMOVED,Player-0,\"Monk\",0x511,0,Player-3,\"Mage\",0x548,0,119381,\"Leg Sweep\",1,DEBUFF\r\n",
        "12/5/2026 07:00:15.000-8  SPELL_AURA_REMOVED,Player-0,\"Monk\",0x511,0,Player-4,\"Priest\",0x548,0,119381,\"Leg Sweep\",1,DEBUFF\r\n",
        "12/5/2026 07:00:18.000-8  SPELL_AURA_REMOVED,Player-5,\"Pal\",0x548,0,Player-5,\"Pal\",0x548,0,642,\"Divine Shield\",2,BUFF\r\n",
        "12/5/2026 07:00:45.000-8  ARENA_MATCH_END,0,45,1900,1900\r\n",
    ));
    let r_partial = import_log("f3-legsweep-partial", &partial_log);
    assert!(
        round_mistakes(&r_partial, false)
            .iter()
            .all(|m| m.rule_slug != "ctl.blocked"),
        "Omit-PartialAoE: B1 partial Leg Sweep must emit 0 ctl.blocked cards"
    );

    // Ambiguous partial (another enemy has SPELL_AURA_REMOVED without SPELL_AURA_APPLIED): suppressed.
    let mut ambig_log = header_3v3(
        2167,
        [(0, 269), (0, 71), (0, 105), (1, 64), (1, 256), (1, 70)],
    );
    ambig_log.push_str(concat!(
        "12/5/2026 07:00:05.000-8  SPELL_CAST_SUCCESS,Player-0,\"Monk\",0x511,0,Player-3,\"Mage\",0x548,0,100780,\"Tiger Palm\",1\r\n",
        "12/5/2026 07:00:10.000-8  SPELL_AURA_APPLIED,Player-5,\"Pal\",0x548,0,Player-5,\"Pal\",0x548,0,642,\"Divine Shield\",2,BUFF\r\n",
        "12/5/2026 07:00:12.000-8  SPELL_CAST_SUCCESS,Player-0,\"Monk\",0x511,0,0000000000000000,nil,0x80000000,0,119381,\"Leg Sweep\",1\r\n",
        "12/5/2026 07:00:12.000-8  SPELL_MISSED,Player-0,\"Monk\",0x511,0,Player-5,\"Pal\",0x548,0,119381,\"Leg Sweep\",1,IMMUNE,nil,ST\r\n",
        "12/5/2026 07:00:15.000-8  SPELL_AURA_REMOVED,Player-0,\"Monk\",0x511,0,Player-3,\"Mage\",0x548,0,119381,\"Leg Sweep\",1,DEBUFF\r\n",
        "12/5/2026 07:00:18.000-8  SPELL_AURA_REMOVED,Player-5,\"Pal\",0x548,0,Player-5,\"Pal\",0x548,0,642,\"Divine Shield\",2,BUFF\r\n",
        "12/5/2026 07:00:45.000-8  ARENA_MATCH_END,0,45,1900,1900\r\n",
    ));
    let r_ambig = import_log("f3-legsweep-ambig", &ambig_log);
    assert!(
        round_mistakes(&r_ambig, false)
            .iter()
            .all(|m| m.rule_slug != "ctl.blocked"),
        "ambiguous partial AoE (removal without applied) must be suppressed"
    );

    // Full-miss PB-AoE Leg Sweep into Divine Shield is deferred (0 ctl.blocked cards);
    // targeted Paralysis into Divine Shield remains High/High!
    let mut full_miss_log = header_3v3(
        2167,
        [(0, 269), (0, 71), (0, 105), (1, 64), (1, 256), (1, 70)],
    );
    full_miss_log.push_str(concat!(
        "12/5/2026 07:00:05.000-8  SPELL_CAST_SUCCESS,Player-0,\"Monk\",0x511,0,Player-3,\"Mage\",0x548,0,100780,\"Tiger Palm\",1\r\n",
        "12/5/2026 07:00:10.000-8  SPELL_AURA_APPLIED,Player-5,\"Pal\",0x548,0,Player-5,\"Pal\",0x548,0,642,\"Divine Shield\",2,BUFF\r\n",
        "12/5/2026 07:00:12.000-8  SPELL_CAST_SUCCESS,Player-0,\"Monk\",0x511,0,0000000000000000,nil,0x80000000,0,119381,\"Leg Sweep\",1\r\n",
        "12/5/2026 07:00:12.000-8  SPELL_MISSED,Player-0,\"Monk\",0x511,0,Player-5,\"Pal\",0x548,0,119381,\"Leg Sweep\",1,IMMUNE,nil,ST\r\n",
        "12/5/2026 07:00:18.000-8  SPELL_AURA_REMOVED,Player-5,\"Pal\",0x548,0,Player-5,\"Pal\",0x548,0,642,\"Divine Shield\",2,BUFF\r\n",
        "12/5/2026 07:00:45.000-8  ARENA_MATCH_END,0,45,1900,1900\r\n",
    ));
    let r_full = import_log("f3-legsweep-fullmiss", &full_miss_log);
    assert!(
        round_mistakes(&r_full, false)
            .iter()
            .all(|m| m.rule_slug != "ctl.blocked"),
        "PB-AoE immunity coaching (full and partial) is deferred"
    );

    let mut targeted_log = header_3v3(
        2167,
        [(0, 269), (0, 71), (0, 105), (1, 64), (1, 256), (1, 70)],
    );
    targeted_log.push_str(concat!(
        "12/5/2026 07:00:05.000-8  SPELL_CAST_SUCCESS,Player-0,\"Monk\",0x511,0,Player-3,\"Mage\",0x548,0,100780,\"Tiger Palm\",1\r\n",
        "12/5/2026 07:00:10.000-8  SPELL_AURA_APPLIED,Player-5,\"Pal\",0x548,0,Player-5,\"Pal\",0x548,0,642,\"Divine Shield\",2,BUFF\r\n",
        "12/5/2026 07:00:12.000-8  SPELL_CAST_SUCCESS,Player-0,\"Monk\",0x511,0,Player-5,\"Pal\",0x548,0,115078,\"Paralysis\",1\r\n",
        "12/5/2026 07:00:12.000-8  SPELL_MISSED,Player-0,\"Monk\",0x511,0,Player-5,\"Pal\",0x548,0,115078,\"Paralysis\",1,IMMUNE,nil,ST\r\n",
        "12/5/2026 07:00:18.000-8  SPELL_AURA_REMOVED,Player-5,\"Pal\",0x548,0,Player-5,\"Pal\",0x548,0,642,\"Divine Shield\",2,BUFF\r\n",
        "12/5/2026 07:00:45.000-8  ARENA_MATCH_END,0,45,1900,1900\r\n",
    ));
    let r_targ = import_log("f3-paralysis-targeted", &targeted_log);
    let ms_targ: Vec<_> = round_mistakes(&r_targ, false)
        .into_iter()
        .filter(|m| m.rule_slug == "ctl.blocked")
        .collect();
    assert_eq!(ms_targ.len(), 1);
    assert_eq!(ms_targ[0].impact, MistakeImpact::High);
    assert_eq!(ms_targ[0].confidence, "High");
}

#[test]
fn f4_grounding_four_guard_regressions_landed_guid_team_and_500ms_boundary() {
    // 1. Landed-on-player guard: even WITH a tied SPELL_MISSED on exact enemy NPC 5925 totem,
    //    if the same cast ALSO applied its CC aura to an enemy player -> 0 ctl.blocked!
    let mut landed_log = header_3v3(
        2167,
        [(0, 63), (0, 264), (0, 261), (1, 261), (1, 264), (1, 265)],
    );
    landed_log.push_str(concat!(
        "12/5/2026 07:00:05.000-8  SPELL_CAST_SUCCESS,Player-0,\"Mage\",0x511,0,Player-4,\"Shaman\",0x548,0,133,\"Fireball\",4\r\n",
        "12/5/2026 07:00:10.000-8  SPELL_SUMMON,Player-4,\"Shaman\",0x548,0,Creature-0-4216-2167-14034-5925-00001428F1,\"Grounding Totem\",0xa28,0,204336,\"Grounding Totem\",0x8\r\n",
        "12/5/2026 07:00:11.000-8  SPELL_CAST_SUCCESS,Player-0,\"Mage\",0x511,0,Creature-0-4216-2167-14034-5925-00001428F1,\"Grounding Totem\",0x12148,0,118,\"Polymorph\",0x40\r\n",
        "12/5/2026 07:00:11.000-8  SPELL_MISSED,Player-0,\"Mage\",0x511,0,Creature-0-4216-2167-14034-5925-00001428F1,\"Grounding Totem\",0x12148,0,118,\"Polymorph\",0x40,IMMUNE,nil,ST\r\n",
        "12/5/2026 07:00:11.010-8  SPELL_AURA_APPLIED,Player-0,\"Mage\",0x511,0,Player-5,\"Lock\",0x548,0,118,\"Polymorph\",0x40,DEBUFF\r\n",
        "12/5/2026 07:00:45.000-8  ARENA_MATCH_END,0,45,1900,1900\r\n",
    ));
    assert!(
        round_mistakes(&import_log("f4-grounding-landed", &landed_log), false)
            .iter()
            .all(|m| m.rule_slug != "ctl.blocked"),
        "F4: landed-on-player guard must suppress ctl.blocked even with tied totem miss"
    );

    // 2. Exact totem NPC 5925 GUID guard: active enemy NPC 5925 summon exists, but miss targets
    //    a different creature GUID (non-matching NPC 99999) -> 0 ctl.blocked!
    let mut wrong_guid_log = header_3v3(
        2167,
        [(0, 63), (0, 264), (0, 261), (1, 261), (1, 264), (1, 265)],
    );
    wrong_guid_log.push_str(concat!(
        "12/5/2026 07:00:05.000-8  SPELL_CAST_SUCCESS,Player-0,\"Mage\",0x511,0,Player-4,\"Shaman\",0x548,0,133,\"Fireball\",4\r\n",
        "12/5/2026 07:00:10.000-8  SPELL_SUMMON,Player-4,\"Shaman\",0x548,0,Creature-0-4216-2167-14034-5925-00001428F2,\"Grounding Totem\",0xa28,0,204336,\"Grounding Totem\",0x8\r\n",
        "12/5/2026 07:00:11.000-8  SPELL_CAST_SUCCESS,Player-0,\"Mage\",0x511,0,Creature-0-4216-2167-14034-99999-00001428F3,\"Other Totem\",0x12148,0,118,\"Polymorph\",0x40\r\n",
        "12/5/2026 07:00:11.000-8  SPELL_MISSED,Player-0,\"Mage\",0x511,0,Creature-0-4216-2167-14034-99999-00001428F3,\"Other Totem\",0x12148,0,118,\"Polymorph\",0x40,IMMUNE,nil,ST\r\n",
        "12/5/2026 07:00:45.000-8  ARENA_MATCH_END,0,45,1900,1900\r\n",
    ));
    assert!(
        round_mistakes(&import_log("f4-grounding-guid", &wrong_guid_log), false)
            .iter()
            .all(|m| m.rule_slug != "ctl.blocked"),
        "F4: exact totem GUID guard must reject miss targeting a different creature GUID"
    );

    // 3. Enemy-team guard: ALLY Shaman (Player-1, team 0) summons real Grounding Totem NPC 5925 -> 0 ctl.blocked!
    let mut ally_totem_log = header_3v3(
        2167,
        [(0, 63), (0, 264), (0, 261), (1, 261), (1, 105), (1, 265)],
    );
    ally_totem_log.push_str(concat!(
        "12/5/2026 07:00:05.000-8  SPELL_CAST_SUCCESS,Player-0,\"Mage\",0x511,0,Player-4,\"Druid\",0x548,0,133,\"Fireball\",4\r\n",
        "12/5/2026 07:00:10.000-8  SPELL_SUMMON,Player-1,\"AllySham\",0x512,0,Creature-0-4216-2167-14034-5925-00001428F4,\"Grounding Totem\",0xa28,0,204336,\"Grounding Totem\",0x8\r\n",
        "12/5/2026 07:00:11.000-8  SPELL_CAST_SUCCESS,Player-0,\"Mage\",0x511,0,Creature-0-4216-2167-14034-5925-00001428F4,\"Grounding Totem\",0x12148,0,118,\"Polymorph\",0x40\r\n",
        "12/5/2026 07:00:11.000-8  SPELL_MISSED,Player-0,\"Mage\",0x511,0,Creature-0-4216-2167-14034-5925-00001428F4,\"Grounding Totem\",0x12148,0,118,\"Polymorph\",0x40,IMMUNE,nil,ST\r\n",
        "12/5/2026 07:00:45.000-8  ARENA_MATCH_END,0,45,1900,1900\r\n",
    ));
    assert!(
        round_mistakes(&import_log("f4-grounding-team", &ally_totem_log), false)
            .iter()
            .all(|m| m.rule_slug != "ctl.blocked"),
        "F4: enemy-team guard must reject friendly Grounding Totem"
    );

    // 4. Exact 499 ms (reactive D1 Opportunity/Low) vs 500 ms (proactive High/High) boundary.
    let mut boundary_log = header_3v3(
        2167,
        [(0, 63), (0, 105), (0, 261), (1, 261), (1, 264), (1, 265)],
    );
    boundary_log.push_str(concat!(
        "12/5/2026 07:00:05.000-8  SPELL_CAST_SUCCESS,Player-0,\"Mage\",0x511,0,Player-4,\"Shaman\",0x548,0,133,\"Fireball\",4\r\n",
        "12/5/2026 07:00:10.000-8  SPELL_SUMMON,Player-4,\"Shaman\",0x548,0,Creature-0-4216-2167-14034-5925-00001428F5,\"Grounding Totem\",0xa28,0,204336,\"Grounding Totem\",0x8\r\n",
        "12/5/2026 07:00:10.499-8  SPELL_CAST_SUCCESS,Player-0,\"Mage\",0x511,0,Creature-0-4216-2167-14034-5925-00001428F5,\"Grounding Totem\",0x12148,0,118,\"Polymorph\",0x40\r\n",
        "12/5/2026 07:00:10.499-8  SPELL_MISSED,Player-0,\"Mage\",0x511,0,Creature-0-4216-2167-14034-5925-00001428F5,\"Grounding Totem\",0x12148,0,118,\"Polymorph\",0x40,IMMUNE,nil,ST\r\n",
        "12/5/2026 07:00:20.000-8  SPELL_SUMMON,Player-4,\"Shaman\",0x548,0,Creature-0-4216-2167-14034-5925-00001428F6,\"Grounding Totem\",0xa28,0,204336,\"Grounding Totem\",0x8\r\n",
        "12/5/2026 07:00:20.500-8  SPELL_CAST_SUCCESS,Player-0,\"Mage\",0x511,0,Creature-0-4216-2167-14034-5925-00001428F6,\"Grounding Totem\",0x12148,0,118,\"Polymorph\",0x40\r\n",
        "12/5/2026 07:00:20.500-8  SPELL_MISSED,Player-0,\"Mage\",0x511,0,Creature-0-4216-2167-14034-5925-00001428F6,\"Grounding Totem\",0x12148,0,118,\"Polymorph\",0x40,IMMUNE,nil,ST\r\n",
        "12/5/2026 07:00:45.000-8  ARENA_MATCH_END,0,45,1900,1900\r\n",
    ));
    let ms_b: Vec<_> = round_mistakes(&import_log("f4-grounding-500ms", &boundary_log), false)
        .into_iter()
        .filter(|m| m.rule_slug == "ctl.blocked")
        .collect();
    assert_eq!(ms_b.len(), 2);
    assert_eq!(
        ms_b[0].impact,
        MistakeImpact::Opportunity,
        "499 ms must be reactive Opportunity/Low"
    );
    assert_eq!(ms_b[0].confidence, "Low");
    assert_eq!(
        ms_b[1].impact,
        MistakeImpact::High,
        "500 ms must be proactive High/High"
    );
    assert_eq!(ms_b[1].confidence, "High");
}

#[test]
fn r3_deferred_partial_aoe_b8_r3_r3a_emit_zero_and_full_miss_stays_active() {
    let specs = [(0, 269), (0, 256), (0, 64), (1, 70), (1, 64), (1, 256)];

    // 1. Audit exact R3: One Leg Sweep cast at 10_000 ms, first immune at 10_001 ms,
    //    stun on third enemy at 10_399 ms, second immune at 10_402 ms -> 0 ctl.blocked cards!
    let mut r3_log = header_3v3(2167, specs);
    r3_log.push_str(concat!(
        "12/5/2026 07:00:05.000-8  SPELL_CAST_SUCCESS,Player-0,\"Monk\",0x511,0,Player-5,\"Priest\",0x548,0,100780,\"Tiger Palm\",1\r\n",
        "12/5/2026 07:00:08.000-8  SPELL_AURA_APPLIED,Player-3,\"Pal\",0x548,0,Player-3,\"Pal\",0x548,0,642,\"Divine Shield\",2,BUFF\r\n",
        "12/5/2026 07:00:08.000-8  SPELL_AURA_APPLIED,Player-4,\"Mage\",0x548,0,Player-4,\"Mage\",0x548,0,45438,\"Ice Block\",16,BUFF\r\n",
        "12/5/2026 07:00:10.000-8  SPELL_CAST_SUCCESS,Player-0,\"Monk\",0x511,0,0000000000000000,nil,0x80000000,0,119381,\"Leg Sweep\",1\r\n",
        "12/5/2026 07:00:10.001-8  SPELL_MISSED,Player-0,\"Monk\",0x511,0,Player-3,\"Pal\",0x548,0,119381,\"Leg Sweep\",1,IMMUNE,nil,ST\r\n",
        "12/5/2026 07:00:10.399-8  SPELL_AURA_APPLIED,Player-0,\"Monk\",0x511,0,Player-5,\"Priest\",0x548,0,119381,\"Leg Sweep\",1,DEBUFF\r\n",
        "12/5/2026 07:00:10.402-8  SPELL_MISSED,Player-0,\"Monk\",0x511,0,Player-4,\"Mage\",0x548,0,119381,\"Leg Sweep\",1,IMMUNE,nil,ST\r\n",
        "12/5/2026 07:00:13.399-8  SPELL_AURA_REMOVED,Player-0,\"Monk\",0x511,0,Player-5,\"Priest\",0x548,0,119381,\"Leg Sweep\",1,DEBUFF\r\n",
        "12/5/2026 07:00:45.000-8  ARENA_MATCH_END,0,45,1900,1900\r\n",
    ));
    assert!(
        round_mistakes(&import_log("r3-audit-10000-10001-10402", &r3_log), false)
            .iter()
            .all(|m| m.rule_slug != "ctl.blocked"),
        "Audit R3 (10_000 cast, 10_001 immune, 10_399 stun, 10_402 immune) must emit 0 ctl.blocked cards"
    );

    // 2. Audit exact R3a: Competing Leg Sweep casts at 10_000 ms and 10_020 ms, stun at 10_300 ms,
    //    immunes at 10_399 ms and 10_421 ms -> 0 ctl.blocked cards (zero fallback leak)!
    let mut r3a_log = header_3v3(2167, specs);
    r3a_log.push_str(concat!(
        "12/5/2026 07:00:05.000-8  SPELL_CAST_SUCCESS,Player-0,\"Monk\",0x511,0,Player-5,\"Priest\",0x548,0,100780,\"Tiger Palm\",1\r\n",
        "12/5/2026 07:00:08.000-8  SPELL_AURA_APPLIED,Player-3,\"Pal\",0x548,0,Player-3,\"Pal\",0x548,0,642,\"Divine Shield\",2,BUFF\r\n",
        "12/5/2026 07:00:08.000-8  SPELL_AURA_APPLIED,Player-4,\"Mage\",0x548,0,Player-4,\"Mage\",0x548,0,45438,\"Ice Block\",16,BUFF\r\n",
        "12/5/2026 07:00:10.000-8  SPELL_CAST_SUCCESS,Player-0,\"Monk\",0x511,0,0000000000000000,nil,0x80000000,0,119381,\"Leg Sweep\",1\r\n",
        "12/5/2026 07:00:10.020-8  SPELL_CAST_SUCCESS,Player-0,\"Monk\",0x511,0,0000000000000000,nil,0x80000000,0,119381,\"Leg Sweep\",1\r\n",
        "12/5/2026 07:00:10.300-8  SPELL_AURA_APPLIED,Player-0,\"Monk\",0x511,0,Player-5,\"Priest\",0x548,0,119381,\"Leg Sweep\",1,DEBUFF\r\n",
        "12/5/2026 07:00:10.399-8  SPELL_MISSED,Player-0,\"Monk\",0x511,0,Player-3,\"Pal\",0x548,0,119381,\"Leg Sweep\",1,IMMUNE,nil,ST\r\n",
        "12/5/2026 07:00:10.421-8  SPELL_MISSED,Player-0,\"Monk\",0x511,0,Player-4,\"Mage\",0x548,0,119381,\"Leg Sweep\",1,IMMUNE,nil,ST\r\n",
        "12/5/2026 07:00:13.300-8  SPELL_AURA_REMOVED,Player-0,\"Monk\",0x511,0,Player-5,\"Priest\",0x548,0,119381,\"Leg Sweep\",1,DEBUFF\r\n",
        "12/5/2026 07:00:45.000-8  ARENA_MATCH_END,0,45,1900,1900\r\n",
    ));
    assert!(
        round_mistakes(&import_log("r3a-audit-ambiguous-fallback", &r3a_log), false)
            .iter()
            .all(|m| m.rule_slug != "ctl.blocked"),
        "Audit R3a (competing casts + late immune fallback) must emit 0 ctl.blocked cards"
    );

    // 3. Earlier B8 (10_000 cast, 10_005 stun, 10_249 / 10_251 immunes) -> 0 ctl.blocked cards!
    let mut b8_exact_log = header_3v3(2167, specs);
    b8_exact_log.push_str(concat!(
        "12/5/2026 07:00:05.000-8  SPELL_CAST_SUCCESS,Player-0,\"Monk\",0x511,0,Player-5,\"Priest\",0x548,0,100780,\"Tiger Palm\",1\r\n",
        "12/5/2026 07:00:08.000-8  SPELL_AURA_APPLIED,Player-3,\"Pal\",0x548,0,Player-3,\"Pal\",0x548,0,642,\"Divine Shield\",2,BUFF\r\n",
        "12/5/2026 07:00:08.000-8  SPELL_AURA_APPLIED,Player-4,\"Mage\",0x548,0,Player-4,\"Mage\",0x548,0,45438,\"Ice Block\",16,BUFF\r\n",
        "12/5/2026 07:00:10.000-8  SPELL_CAST_SUCCESS,Player-0,\"Monk\",0x511,0,0000000000000000,nil,0x80000000,0,119381,\"Leg Sweep\",1\r\n",
        "12/5/2026 07:00:10.005-8  SPELL_AURA_APPLIED,Player-0,\"Monk\",0x511,0,Player-5,\"Priest\",0x548,0,119381,\"Leg Sweep\",1,DEBUFF\r\n",
        "12/5/2026 07:00:10.249-8  SPELL_MISSED,Player-0,\"Monk\",0x511,0,Player-3,\"Pal\",0x548,0,119381,\"Leg Sweep\",1,IMMUNE,nil,ST\r\n",
        "12/5/2026 07:00:10.251-8  SPELL_MISSED,Player-0,\"Monk\",0x511,0,Player-4,\"Mage\",0x548,0,119381,\"Leg Sweep\",1,IMMUNE,nil,ST\r\n",
        "12/5/2026 07:00:13.005-8  SPELL_AURA_REMOVED,Player-0,\"Monk\",0x511,0,Player-5,\"Priest\",0x548,0,119381,\"Leg Sweep\",1,DEBUFF\r\n",
        "12/5/2026 07:00:45.000-8  ARENA_MATCH_END,0,45,1900,1900\r\n",
    ));
    assert!(
        round_mistakes(&import_log("r3-b8-exact-10000", &b8_exact_log), false)
            .iter()
            .all(|m| m.rule_slug != "ctl.blocked"),
        "Omit-PartialAoE: B8 partial Leg Sweep must emit 0 ctl.blocked cards"
    );

    // 4. Genuine full-miss PB-AoE immunity is also deferred (0 ctl.blocked cards) while raw
    //    replay preserves the cast and Divine Shield aura; targeted Paralysis into Divine Shield
    //    remains covered at High/High!
    let mut full_aoe_log = header_3v3(2167, specs);
    full_aoe_log.push_str(concat!(
        "12/5/2026 07:00:05.000-8  SPELL_CAST_SUCCESS,Player-0,\"Monk\",0x511,0,Player-5,\"Priest\",0x548,0,100780,\"Tiger Palm\",1\r\n",
        "12/5/2026 07:00:08.000-8  SPELL_AURA_APPLIED,Player-3,\"Pal\",0x548,0,Player-3,\"Pal\",0x548,0,642,\"Divine Shield\",2,BUFF\r\n",
        "12/5/2026 07:00:10.000-8  SPELL_CAST_SUCCESS,Player-0,\"Monk\",0x511,0,0000000000000000,nil,0x80000000,0,119381,\"Leg Sweep\",1\r\n",
        "12/5/2026 07:00:10.010-8  SPELL_MISSED,Player-0,\"Monk\",0x511,0,Player-3,\"Pal\",0x548,0,119381,\"Leg Sweep\",1,IMMUNE,nil,ST\r\n",
        "12/5/2026 07:00:16.000-8  SPELL_AURA_REMOVED,Player-3,\"Pal\",0x548,0,Player-3,\"Pal\",0x548,0,642,\"Divine Shield\",2,BUFF\r\n",
        "12/5/2026 07:00:45.000-8  ARENA_MATCH_END,0,45,1900,1900\r\n",
    ));
    let r_full_aoe = import_log("r3-full-miss-aoe-deferred", &full_aoe_log);
    assert!(
        round_mistakes(&r_full_aoe, false)
            .iter()
            .all(|m| m.rule_slug != "ctl.blocked"),
        "PB-AoE immunity coaching is deferred (0 ctl.blocked cards)"
    );
    let snap = engine::replay::RoundSnapshot::open(&r_full_aoe).unwrap();
    let units = snap.units(10_010);
    assert!(
        units.iter().any(|u| {
            !u.ally
                && u.spec.name == "Retribution"
                && u.aura.as_ref().is_some_and(|a| a.0 == "Divine Shield")
        }),
        "Raw Replay / Arena State must still retain Divine Shield on Retribution Paladin"
    );
    let (casts, _) = snap.casts_around(10_010, 10, None, None);
    assert!(
        casts.iter().any(|c| c.you && c.spell == "Leg Sweep"),
        "Raw Replay must still retain the Leg Sweep cast"
    );
}

#[test]
fn rework7_pb_aoe_immunity_deferred_and_surviving_controls_active() {
    let specs = [(0, 269), (0, 256), (0, 64), (1, 70), (1, 64), (1, 256)];

    // 1. Fresh genuine PB-AoE immunity (Leg Sweep cast 10,000 ms, IMMUNE against Divine Shield
    //    Paladin at 10,249 ms) -> 0 ctl.blocked cards; raw replay keeps cast + Divine Shield.
    let mut pb_divine_log = header_3v3(2167, specs);
    pb_divine_log.push_str(concat!(
        "12/5/2026 07:00:05.000-8  SPELL_CAST_SUCCESS,Player-0,\"Monk\",0x511,0,Player-5,\"Priest\",0x548,0,100780,\"Tiger Palm\",1\r\n",
        "12/5/2026 07:00:08.000-8  SPELL_AURA_APPLIED,Player-3,\"Pal\",0x548,0,Player-3,\"Pal\",0x548,0,642,\"Divine Shield\",2,BUFF\r\n",
        "12/5/2026 07:00:10.000-8  SPELL_CAST_SUCCESS,Player-0,\"Monk\",0x511,0,0000000000000000,nil,0x80000000,0,119381,\"Leg Sweep\",1\r\n",
        "12/5/2026 07:00:10.249-8  SPELL_MISSED,Player-0,\"Monk\",0x511,0,Player-3,\"Pal\",0x548,0,119381,\"Leg Sweep\",1,IMMUNE,nil,ST\r\n",
        "12/5/2026 07:00:16.000-8  SPELL_AURA_REMOVED,Player-3,\"Pal\",0x548,0,Player-3,\"Pal\",0x548,0,642,\"Divine Shield\",2,BUFF\r\n",
        "12/5/2026 07:00:45.000-8  ARENA_MATCH_END,0,45,1900,1900\r\n",
    ));
    let r_pb_div = import_log("rework7-pb-aoe-divine", &pb_divine_log);
    assert!(r_pb_div.slips.iter().all(|s| s.rule != "ctl.blocked"));
    assert!(
        round_mistakes(&r_pb_div, false)
            .iter()
            .all(|m| m.rule_slug != "ctl.blocked")
    );

    // 2. Fresh Ice Block Mage PB-AoE immunity -> 0 ctl.blocked cards.
    let mut pb_ice_log = header_3v3(2167, specs);
    pb_ice_log.push_str(concat!(
        "12/5/2026 07:00:05.000-8  SPELL_CAST_SUCCESS,Player-0,\"Monk\",0x511,0,Player-5,\"Priest\",0x548,0,100780,\"Tiger Palm\",1\r\n",
        "12/5/2026 07:00:08.000-8  SPELL_AURA_APPLIED,Player-4,\"Mage\",0x548,0,Player-4,\"Mage\",0x548,0,45438,\"Ice Block\",16,BUFF\r\n",
        "12/5/2026 07:00:10.000-8  SPELL_CAST_SUCCESS,Player-0,\"Monk\",0x511,0,0000000000000000,nil,0x80000000,0,119381,\"Leg Sweep\",1\r\n",
        "12/5/2026 07:00:10.249-8  SPELL_MISSED,Player-0,\"Monk\",0x511,0,Player-4,\"Mage\",0x548,0,119381,\"Leg Sweep\",1,IMMUNE,nil,ST\r\n",
        "12/5/2026 07:00:16.000-8  SPELL_AURA_REMOVED,Player-4,\"Mage\",0x548,0,Player-4,\"Mage\",0x548,0,45438,\"Ice Block\",16,BUFF\r\n",
        "12/5/2026 07:00:45.000-8  ARENA_MATCH_END,0,45,1900,1900\r\n",
    ));
    let r_pb_ice = import_log("rework7-pb-aoe-iceblock", &pb_ice_log);
    assert!(r_pb_ice.slips.iter().all(|s| s.rule != "ctl.blocked"));
    assert!(
        round_mistakes(&r_pb_ice, false)
            .iter()
            .all(|m| m.rule_slug != "ctl.blocked")
    );

    // 3. Exact Audit Rework 8 boundary cases (30,000 ms Leg Sweep + fresh nearby enemy +
    //    SPELL_MISSED IMMUNE at 30,600 ms / 30,601 ms / 29,949 ms) + clean zero-contact -> ALL 0 cards!
    for (tag, imm_ts) in [
        ("rework8-boundary-30600", Some("07:00:30.600")),
        ("rework8-boundary-30601", Some("07:00:30.601")),
        ("rework8-boundary-29949", Some("07:00:29.949")),
        ("rework8-clean-zero-contact", None),
    ] {
        let mut b_log = header_3v3(2167, specs);
        b_log.push_str(concat!(
            "12/5/2026 07:00:28.000-8  SPELL_AURA_APPLIED,Player-3,\"Pal\",0x548,0,Player-3,\"Pal\",0x548,0,642,\"Divine Shield\",2,BUFF\r\n",
            "12/5/2026 07:00:29.500-8  SPELL_DAMAGE,Player-0,\"Monk\",0x511,0,Player-3,\"Pal\",0x548,0,100780,\"Tiger Palm\",1,Player-0,0000000000000000,90000,100000,0,0,0,0,0,0,0,0,0,0,10.0,10.0,2167,0.0,100,2000,2000,-1,1,0,0,0,nil,nil,nil,ST\r\n",
            "12/5/2026 07:00:29.500-8  SPELL_DAMAGE,Player-3,\"Pal\",0x548,0,Player-0,\"Monk\",0x511,0,35395,\"Crusader Strike\",1,Player-3,0000000000000000,90000,100000,0,0,0,0,0,0,0,0,0,0,14.0,10.0,2167,0.0,100,2000,2000,-1,1,0,0,0,nil,nil,nil,ST\r\n",
        ));
        if imm_ts == Some("07:00:29.949") {
            b_log.push_str("12/5/2026 07:00:29.949-8  SPELL_MISSED,Player-0,\"Monk\",0x511,0,Player-3,\"Pal\",0x548,0,119381,\"Leg Sweep\",1,IMMUNE,nil,ST\r\n");
        }
        b_log.push_str("12/5/2026 07:00:30.000-8  SPELL_CAST_SUCCESS,Player-0,\"Monk\",0x511,0,0000000000000000,nil,0x80000000,0,119381,\"Leg Sweep\",1\r\n");
        if let Some(ts) = imm_ts
            && ts != "07:00:29.949"
        {
            b_log.push_str(&format!(
                "12/5/2026 {ts}-8  SPELL_MISSED,Player-0,\"Monk\",0x511,0,Player-3,\"Pal\",0x548,0,119381,\"Leg Sweep\",1,IMMUNE,nil,ST\r\n"
            ));
        }
        b_log.push_str(concat!(
            "12/5/2026 07:00:36.000-8  SPELL_AURA_REMOVED,Player-3,\"Pal\",0x548,0,Player-3,\"Pal\",0x548,0,642,\"Divine Shield\",2,BUFF\r\n",
            "12/5/2026 07:00:50.000-8  ARENA_MATCH_END,0,50,1900,1900\r\n",
        ));
        let r_b = import_log(tag, &b_log);
        assert!(
            r_b.slips.iter().all(|s| s.rule != "ctl.blocked"),
            "{tag}: PB-AoE immunity/zero-contact must emit 0 ctl.blocked slips: {:?}",
            r_b.slips
        );
        assert!(
            round_mistakes(&r_b, false)
                .iter()
                .all(|m| m.rule_slug != "ctl.blocked"),
            "{tag}: PB-AoE immunity/zero-contact must emit 0 ctl.blocked mistakes"
        );
    }

    // 4. Surviving fresh positive controls:
    //    (a) Verified targeted CC immunity (Paralysis into Divine Shield) -> 1 High/High CC BLOCKED
    //    (b) Exact Grounding Totem (Polymorph into NPC 5925 Shaman totem) -> 1 High/High CC BLOCKED
    let mut targ_log = header_3v3(2167, specs);
    targ_log.push_str(concat!(
        "12/5/2026 07:00:08.000-8  SPELL_AURA_APPLIED,Player-3,\"Pal\",0x548,0,Player-3,\"Pal\",0x548,0,642,\"Divine Shield\",2,BUFF\r\n",
        "12/5/2026 07:00:10.000-8  SPELL_CAST_SUCCESS,Player-0,\"Monk\",0x511,0,Player-3,\"Pal\",0x548,0,115078,\"Paralysis\",1\r\n",
        "12/5/2026 07:00:10.050-8  SPELL_MISSED,Player-0,\"Monk\",0x511,0,Player-3,\"Pal\",0x548,0,115078,\"Paralysis\",1,IMMUNE,nil,ST\r\n",
        "12/5/2026 07:00:16.000-8  SPELL_AURA_REMOVED,Player-3,\"Pal\",0x548,0,Player-3,\"Pal\",0x548,0,642,\"Divine Shield\",2,BUFF\r\n",
        "12/5/2026 07:00:45.000-8  ARENA_MATCH_END,0,45,1900,1900\r\n",
    ));
    let ms_targ: Vec<_> = round_mistakes(&import_log("rework8-surv-targeted", &targ_log), false)
        .into_iter()
        .filter(|m| m.rule_slug == "ctl.blocked")
        .collect();
    assert_eq!(ms_targ.len(), 1);
    assert_eq!(ms_targ[0].spell.as_deref(), Some("Paralysis"));
    assert_eq!(ms_targ[0].impact, MistakeImpact::High);

    let mut grnd_log = header_3v3(
        2167,
        [(0, 63), (0, 105), (0, 261), (1, 70), (1, 264), (1, 256)],
    );
    grnd_log.push_str(concat!(
        "12/5/2026 07:00:10.000-8  SPELL_SUMMON,Player-4,\"Sham\",0x548,0,Creature-0-4216-2167-14034-5925-00001428AA,\"Grounding Totem\",0xa28,0,204336,\"Grounding Totem\",0x8\r\n",
        "12/5/2026 07:00:11.000-8  SPELL_CAST_SUCCESS,Player-0,\"Mage\",0x511,0,Creature-0-4216-2167-14034-5925-00001428AA,\"Grounding Totem\",0x12148,0,118,\"Polymorph\",0x40\r\n",
        "12/5/2026 07:00:11.000-8  SPELL_MISSED,Player-0,\"Mage\",0x511,0,Creature-0-4216-2167-14034-5925-00001428AA,\"Grounding Totem\",0x12148,0,118,\"Polymorph\",0x40,IMMUNE,nil,ST\r\n",
        "12/5/2026 07:00:45.000-8  ARENA_MATCH_END,0,45,1900,1900\r\n",
    ));
    let ms_grnd: Vec<_> = round_mistakes(&import_log("rework8-surv-grounding", &grnd_log), false)
        .into_iter()
        .filter(|m| m.rule_slug == "ctl.blocked")
        .collect();
    assert_eq!(ms_grnd.len(), 1);
    assert_eq!(ms_grnd[0].spell.as_deref(), Some("Polymorph"));
    assert_eq!(ms_grnd[0].impact, MistakeImpact::High);
}
