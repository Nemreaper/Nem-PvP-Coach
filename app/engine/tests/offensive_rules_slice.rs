//! Ticket 03 slice tests: Offensive rules completion (`offensive-001`..`006`),
//! spell-sourced `SPELL_ABSORBED`, 21-row `WHIFF_OFFENSIVES`, fail-closed overlap &
//! hostile-only contact (`B2`), T02 `GroundingTotem` consumption (`B3`), `brst.mitigated`,
//! `brst.evade` vs `brst.parry`, `brst.sealed`, `brst.bounce`, and `G1` reachability guards.
use engine::{MistakeImpact, Side, import, round_mistakes};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

static SEQ: AtomicU64 = AtomicU64::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("nem-t03-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn import_log(tag: &str, log: &str) -> engine::Round {
    let dir = temp_dir(tag);
    let log_path = dir.join("WoWCombatLog-t03.txt");
    let db = dir.join("coach.sqlite");
    fs::write(&log_path, log).unwrap();
    let rep = import(&log_path, &db).unwrap();
    assert_eq!(
        rep.matches.len(),
        1,
        "fixture {tag} must import 1 match; warnings={:?}",
        rep.warnings
    );
    let r = rep.matches[0].rounds[0].clone();
    let _ = fs::remove_dir_all(&dir);
    r
}

fn header_2v2(specs: [(u32, u32); 4]) -> String {
    let mut s = String::from(
        "12/14/2026 16:00:00.000-8  COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7,PROJECT_ID,1\r\n\
         12/14/2026 16:00:00.000-8  ARENA_MATCH_START,1911,42,2v2,1\r\n",
    );
    for (i, (team, spec_id)) in specs.iter().enumerate() {
        s.push_str(&format!(
            "12/14/2026 16:00:00.000-8  COMBATANT_INFO,Player-{i},{team},{}{spec_id},[],(0),[]\r\n",
            "0,".repeat(22)
        ));
    }
    s
}

fn header_3v3(map_id: u32, specs: [(u32, u32); 6]) -> String {
    let mut s = format!(
        "12/14/2026 16:00:00.000-8  COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7,PROJECT_ID,1\r\n\
         12/14/2026 16:00:00.000-8  ARENA_MATCH_START,{map_id},42,3v3,1\r\n"
    );
    for (i, (team, spec_id)) in specs.iter().enumerate() {
        s.push_str(&format!(
            "12/14/2026 16:00:00.000-8  COMBATANT_INFO,Player-{i},{team},{}{spec_id},[],(0),[]\r\n",
            "0,".repeat(22)
        ));
    }
    s
}

/// G1 reachability helper: asserts that the fixture with `contact_lines` produces 0 `brst.whiff`,
/// AND that removing `contact_lines` from the identical header/POV/duration fixture causes
/// `brst.whiff` to fire (proving the negative fixture actually exercised the detector!).
fn assert_connected_negative_with_reachability(
    tag: &str,
    map_id: u32,
    specs: [(u32, u32); 6],
    cast_line: &str,
    contact_lines: &str,
) {
    let build = |extra: &str| {
        let mut s = header_3v3(map_id, specs);
        s.push_str(cast_line);
        s.push_str(extra);
        s.push_str("12/14/2026 16:01:00.000-8  ARENA_MATCH_END,0,60,1900,1900\r\n");
        s
    };
    let r_conn = import_log(&format!("{tag}-conn"), &build(contact_lines));
    let conn_whiffs: Vec<_> = round_mistakes(&r_conn, false)
        .into_iter()
        .filter(|m| m.rule_slug == "brst.whiff")
        .collect();
    assert!(
        conn_whiffs.is_empty(),
        "{tag}: connected real-log fixture must emit 0 brst.whiff, got {conn_whiffs:?}"
    );
    let r_bare = import_log(&format!("{tag}-reach"), &build(""));
    let bare_whiffs: Vec<_> = round_mistakes(&r_bare, false)
        .into_iter()
        .filter(|m| m.rule_slug == "brst.whiff")
        .collect();
    assert_eq!(
        bare_whiffs.len(),
        1,
        "G1 reachability failed for {tag}: removing contact lines must emit 1 brst.whiff, got {bare_whiffs:?}"
    );
}

#[test]
fn t03_eight_real_log_connected_negatives_with_g1_reachability_and_dark_harvest_self_aura_positive()
{
    let specs_std = [(0, 259), (0, 256), (0, 64), (1, 254), (1, 264), (1, 70)];

    // 1. Deathmark (Archive-WoWCombatLog-120626_050237.txt L647282-L647288, L648461->L648805 +1_948 ms SPELL_ABSORBED)
    assert_connected_negative_with_reachability(
        "deathmark",
        1504,
        specs_std,
        "12/14/2026 16:00:18.005-8  SPELL_CAST_SUCCESS,Player-0,\"Rogue\",0x511,0,Player-3,\"Enemy\",0x548,0,360194,\"Deathmark\",0x1\r\n",
        "12/14/2026 16:00:19.953-8  SPELL_ABSORBED,Player-0,\"Rogue\",0x511,0,Player-3,\"Enemy\",0x548,0,360194,\"Deathmark\",0x1,Player-4,\"Healer\",0x548,0,17,\"Power Word: Shield\",0x2,5000,5000,nil\r\n",
    );

    // 2. Explosive Shot (WoWCombatLog-121426_161844.txt L12419-L12425, L14265->L14526 +3_126 ms SPELL_PERIODIC_DAMAGE)
    assert_connected_negative_with_reachability(
        "explosive-shot",
        1911,
        [(0, 254), (0, 256), (0, 64), (1, 70), (1, 264), (1, 261)],
        "12/14/2026 16:00:20.000-8  SPELL_CAST_SUCCESS,Player-0,\"Hunter\",0x511,0,Player-3,\"Enemy\",0x548,0,212431,\"Explosive Shot\",0x4\r\n",
        "12/14/2026 16:00:23.126-8  SPELL_PERIODIC_DAMAGE,Player-0,\"Hunter\",0x511,0,Player-3,\"Enemy\",0x548,0,212431,\"Explosive Shot\",0x4,Player-3,0000000000000000,900000,1000000,0,0,0,0,0,0,0,0,0,0,0.0,0.0,0,0.0,344,12000,12000,-1,4,0,0,0,nil,nil,nil\r\n",
    );

    // 3. Wake of Ashes (Archive-WoWCombatLog-120526_045323.txt L16664-L16670, L17663->L17666-17667 nil-target cone SPELL_ABSORBED +14 ms)
    assert_connected_negative_with_reachability(
        "wake-of-ashes",
        1505,
        [(0, 70), (0, 256), (0, 64), (1, 254), (1, 264), (1, 261)],
        "12/14/2026 16:00:20.037-8  SPELL_CAST_SUCCESS,Player-0,\"Ret\",0x511,0,0000000000000000,nil,0x80000000,0,255937,\"Wake of Ashes\",0x6\r\n",
        "12/14/2026 16:00:20.051-8  SPELL_ABSORBED,Player-0,\"Ret\",0x511,0,Player-3,\"Enemy\",0x548,0,255937,\"Wake of Ashes\",0x6,Player-4,\"Healer\",0x548,0,17,\"Power Word: Shield\",0x2,8000,8000,nil\r\n",
    );

    // 4. Glacial Spike (Archive-WoWCombatLog-120526_045323.txt L16664-L16670, L21318->L21369-21370 child 228600 absorb/damage +459 ms)
    assert_connected_negative_with_reachability(
        "glacial-spike",
        1505,
        [(0, 64), (0, 256), (0, 70), (1, 254), (1, 264), (1, 261)],
        "12/14/2026 16:00:20.830-8  SPELL_CAST_SUCCESS,Player-0,\"Mage\",0x511,0,Player-3,\"Enemy\",0x548,0,199786,\"Glacial Spike\",0x10\r\n",
        "12/14/2026 16:00:21.289-8  SPELL_ABSORBED,Player-0,\"Mage\",0x511,0,Player-3,\"Enemy\",0x548,0,228600,\"Glacial Spike\",0x10,Player-4,\"Healer\",0x548,0,17,\"Power Word: Shield\",0x2,9000,9000,nil\r\n",
    );

    // 5a. Feral Frenzy damage (Archive-WoWCombatLog-120326_172911.txt L61-L67, L1074->L1091 child 274838)
    assert_connected_negative_with_reachability(
        "feral-frenzy-dmg",
        1505,
        [(0, 103), (0, 256), (0, 70), (1, 254), (1, 264), (1, 261)],
        "12/14/2026 16:00:20.000-8  SPELL_CAST_SUCCESS,Player-0,\"Feral\",0x511,0,Player-3,\"Enemy\",0x548,0,274837,\"Feral Frenzy\",0x1\r\n",
        "12/14/2026 16:00:20.300-8  SPELL_DAMAGE,Player-0,\"Feral\",0x511,0,Player-3,\"Enemy\",0x548,0,274838,\"Feral Frenzy\",0x1,Player-3,0000000000000000,900000,1000000,0,0,0,0,0,0,0,0,0,0,0.0,0.0,0,0.0,344,10000,10000,-1,1,0,0,0,nil,nil,nil\r\n",
    );
    // 5b. Feral Frenzy hostile aura-only negative (G1)
    assert_connected_negative_with_reachability(
        "feral-frenzy-aura",
        1505,
        [(0, 103), (0, 256), (0, 70), (1, 254), (1, 264), (1, 261)],
        "12/14/2026 16:00:20.000-8  SPELL_CAST_SUCCESS,Player-0,\"Feral\",0x511,0,Player-3,\"Enemy\",0x548,0,274837,\"Feral Frenzy\",0x1\r\n",
        "12/14/2026 16:00:20.050-8  SPELL_AURA_APPLIED,Player-0,\"Feral\",0x511,0,Player-3,\"Enemy\",0x548,0,274838,\"Feral Frenzy\",0x1,DEBUFF\r\n",
    );

    // 6. Dark Harvest hostile 1257065 connection (WoWCombatLog-121426_161844.txt L101-L107, L5270->L5272-5274)
    assert_connected_negative_with_reachability(
        "dark-harvest-hostile",
        1911,
        [(0, 265), (0, 256), (0, 70), (1, 254), (1, 264), (1, 261)],
        "12/14/2026 16:00:20.340-8  SPELL_CAST_SUCCESS,Player-0,\"Lock\",0x511,0,0000000000000000,nil,0x80000000,0,1257052,\"Dark Harvest\",0x24\r\n",
        "12/14/2026 16:00:20.340-8  SPELL_DAMAGE,Player-0,\"Lock\",0x511,0,Player-3,\"Enemy\",0x548,0,1257065,\"Dark Harvest\",0x24,Player-3,0000000000000000,900000,1000000,0,0,0,0,0,0,0,0,0,0,0.0,0.0,0,0.0,344,15000,15000,-1,36,0,0,0,nil,nil,nil\r\n",
    );

    // 6b. B2 Dark Harvest self-aura-only POSITIVE test: self-aura 1257052 at -1 ms (L5269) with NO hostile contact MUST fire brst.whiff!
    let mut dh_self = header_3v3(
        1911,
        [(0, 265), (0, 256), (0, 70), (1, 254), (1, 264), (1, 261)],
    );
    dh_self.push_str(concat!(
        "12/14/2026 16:00:20.339-8  SPELL_AURA_APPLIED,Player-0,\"Lock\",0x511,0,Player-0,\"Lock\",0x511,0,1257052,\"Dark Harvest\",0x24,BUFF\r\n",
        "12/14/2026 16:00:20.340-8  SPELL_CAST_SUCCESS,Player-0,\"Lock\",0x511,0,0000000000000000,nil,0x80000000,0,1257052,\"Dark Harvest\",0x24\r\n",
        "12/14/2026 16:01:00.000-8  ARENA_MATCH_END,0,60,1900,1900\r\n",
    ));
    let r_dh = import_log("dark-harvest-self-only", &dh_self);
    let dh_whiffs: Vec<_> = round_mistakes(&r_dh, false)
        .into_iter()
        .filter(|m| m.rule_slug == "brst.whiff")
        .collect();
    assert_eq!(
        dh_whiffs.len(),
        1,
        "B2: Dark Harvest self-aura (src -> src) must NOT count as hostile contact; brst.whiff must fire"
    );
    assert_eq!(
        dh_whiffs[0].target, None,
        "nil-target cone must set target = None"
    );

    // 7. Fire Breath (Archive-WoWCombatLog-120526_045323.txt L16664-L16670, L17314->L17318-17320 nil-target cone child 357209)
    assert_connected_negative_with_reachability(
        "fire-breath",
        1505,
        [(0, 1467), (0, 256), (0, 70), (1, 254), (1, 264), (1, 261)],
        "12/14/2026 16:00:20.208-8  SPELL_CAST_SUCCESS,Player-0,\"Evoker\",0x511,0,0000000000000000,nil,0x80000000,0,357208,\"Fire Breath\",0x4\r\n",
        "12/14/2026 16:00:20.208-8  SPELL_AURA_APPLIED,Player-0,\"Evoker\",0x511,0,Player-3,\"Enemy\",0x548,0,357209,\"Fire Breath\",0x4,DEBUFF\r\n",
    );

    // 8. The Hunt 1246167 (WoWCombatLog-122626_063028.txt L81143-L81149, L81353->L81362-81366 child 1246168/370970)
    assert_connected_negative_with_reachability(
        "the-hunt",
        1911,
        [(0, 577), (0, 256), (0, 70), (1, 254), (1, 264), (1, 261)],
        "12/14/2026 16:00:10.087-8  SPELL_CAST_SUCCESS,Player-0,\"DH\",0x511,0,Player-3,\"Enemy\",0x548,0,1246167,\"The Hunt\",0x6a\r\n",
        "12/14/2026 16:00:10.442-8  SPELL_AURA_APPLIED,Player-0,\"DH\",0x511,0,Player-3,\"Enemy\",0x548,0,1246168,\"The Hunt\",0x6a,DEBUFF\r\n",
    );
}

#[test]
fn t03_b2_adversarial_overlap_and_prior_dot_lingering_plus_escapes_grounding_and_omitted_rows() {
    let specs = [(0, 254), (0, 256), (0, 267), (1, 64), (1, 264), (1, 261)];

    // Adversarial Test 1 (B2): Overlapping Black Arrow pair (WoWCombatLog-121426_161844.txt L23031,23075,23171,23178,23211)
    // Cast 1 at 10.000 s applies DoT 468572; Cast 2 at 11.391 s (overlapping window!) gets an old periodic tick at +46 ms
    // and whiffs its direct hit -> BOTH casts in the overlapping cluster must be suppressed (0 brst.whiff).
    // Then non-overlapping Cast 3 at 15.000 s gets ONLY a bare periodic tick from the ALREADY-ACTIVE 468572 DoT
    // -> prior-DoT periodic guard MUST ignore that old tick and fire 1 brst.whiff on Cast 3!
    let mut ov1 = header_3v3(1911, specs);
    ov1.push_str(concat!(
        "12/14/2026 16:00:10.000-8  SPELL_CAST_SUCCESS,Player-0,\"Hunter\",0x511,0,Player-3,\"Mage\",0x548,0,466930,\"Black Arrow\",0x20\r\n",
        "12/14/2026 16:00:10.450-8  SPELL_AURA_APPLIED,Player-0,\"Hunter\",0x511,0,Player-3,\"Mage\",0x548,0,468572,\"Black Arrow\",0x20,DEBUFF\r\n",
        // Overlapping cast 2 (+1_391 ms, within 1_500 + 50 ms) with only old tick at +46 ms -> both suppressed!
        "12/14/2026 16:00:11.391-8  SPELL_CAST_SUCCESS,Player-0,\"Hunter\",0x511,0,Player-3,\"Mage\",0x548,0,466930,\"Black Arrow\",0x20\r\n",
        "12/14/2026 16:00:11.437-8  SPELL_PERIODIC_DAMAGE,Player-0,\"Hunter\",0x511,0,Player-3,\"Mage\",0x548,0,468572,\"Black Arrow\",0x20,Player-3,0000000000000000,900000,1000000,0,0,0,0,0,0,0,0,0,0,0.0,0.0,0,0.0,344,5000,5000,-1,32,0,0,0,nil,nil,nil\r\n",
        // Non-overlapping cast 3 at 15.000 s while old 468572 DoT is still active; bare periodic tick at 15.200 s MUST NOT mask cast 3's whiff!
        "12/14/2026 16:00:15.000-8  SPELL_CAST_SUCCESS,Player-0,\"Hunter\",0x511,0,Player-3,\"Mage\",0x548,0,466930,\"Black Arrow\",0x20\r\n",
        "12/14/2026 16:00:15.200-8  SPELL_PERIODIC_DAMAGE,Player-0,\"Hunter\",0x511,0,Player-3,\"Mage\",0x548,0,468572,\"Black Arrow\",0x20,Player-3,0000000000000000,900000,1000000,0,0,0,0,0,0,0,0,0,0,0.0,0.0,0,0.0,344,5000,5000,-1,32,0,0,0,nil,nil,nil\r\n",
        "12/14/2026 16:00:40.000-8  ARENA_MATCH_END,0,40,1900,1900\r\n",
    ));
    let r_ov1 = import_log("b2-ov1", &ov1);
    let w1: Vec<_> = round_mistakes(&r_ov1, false)
        .into_iter()
        .filter(|m| m.rule_slug == "brst.whiff")
        .collect();
    assert_eq!(
        w1.len(),
        1,
        "B2: overlapping pair suppressed; non-overlapping cast 3 with only prior-DoT tick must whiff; got {w1:?}"
    );
    assert_eq!(w1[0].at_ms, 15_000);

    // Adversarial Test 2 (B2): Overlapping earlier whiff followed by cast 2's hit -> BOTH suppressed
    // so cast 1 cannot steal cast 2's hit and falsely blame cast 2!
    let mut ov2 = header_3v3(1911, specs);
    ov2.push_str(concat!(
        "12/14/2026 16:00:10.000-8  SPELL_CAST_SUCCESS,Player-0,\"Hunter\",0x511,0,Player-3,\"Mage\",0x548,0,19434,\"Aimed Shot\",0x1\r\n",
        "12/14/2026 16:00:11.000-8  SPELL_CAST_SUCCESS,Player-0,\"Hunter\",0x511,0,Player-3,\"Mage\",0x548,0,19434,\"Aimed Shot\",0x1\r\n",
        "12/14/2026 16:00:11.200-8  SPELL_DAMAGE,Player-0,\"Hunter\",0x511,0,Player-3,\"Mage\",0x548,0,19434,\"Aimed Shot\",0x1,Player-3,0000000000000000,900000,1000000,0,0,0,0,0,0,0,0,0,0,0.0,0.0,0,0.0,344,50000,50000,-1,1,0,0,0,nil,nil,nil\r\n",
        "12/14/2026 16:00:40.000-8  ARENA_MATCH_END,0,40,1900,1900\r\n",
    ));
    let r_ov2 = import_log("b2-ov2", &ov2);
    assert!(
        round_mistakes(&r_ov2, false)
            .iter()
            .all(|m| m.rule_slug != "brst.whiff"),
        "B2: overlapping earlier whiff + cast 2 hit must suppress both casts (0 false blame on cast 2)"
    );

    // Isolated non-tail Greater Invisibility (110960), Vanish (1856), and omitted Sundering (197214) / Warbreaker (262161).
    let mut esc = header_3v3(1505, specs);
    esc.push_str(concat!(
        // Non-tail Aimed Shot at 10.0 s + Greater Invisibility 110960 at +95 ms (G1: target alive, round ends at 60 s) -> suppressed!
        "12/14/2026 16:00:10.000-8  SPELL_CAST_SUCCESS,Player-0,\"Hunter\",0x511,0,Player-3,\"Mage\",0x548,0,19434,\"Aimed Shot\",0x1\r\n",
        "12/14/2026 16:00:10.095-8  SPELL_CAST_SUCCESS,Player-3,\"Mage\",0x548,0,0000000000000000,nil,0x80000000,0,110960,\"Greater Invisibility\",0x40\r\n",
        // Non-tail Black Arrow at 20.0 s + Vanish 1856 at +162 ms -> suppressed!
        "12/14/2026 16:00:20.000-8  SPELL_CAST_SUCCESS,Player-0,\"Hunter\",0x511,0,Player-5,\"Rogue\",0x548,0,466930,\"Black Arrow\",0x20\r\n",
        "12/14/2026 16:00:20.162-8  SPELL_CAST_SUCCESS,Player-5,\"Rogue\",0x548,0,0000000000000000,nil,0x80000000,0,1856,\"Vanish\",0x1\r\n",
        // Omitted rows Sundering (197214) & Warbreaker (262161) with zero contact -> NEVER fire!
        "12/14/2026 16:00:25.000-8  SPELL_CAST_SUCCESS,Player-0,\"Hunter\",0x511,0,0000000000000000,nil,0x80000000,0,197214,\"Sundering\",0x5\r\n",
        "12/14/2026 16:00:28.000-8  SPELL_CAST_SUCCESS,Player-0,\"Hunter\",0x511,0,0000000000000000,nil,0x80000000,0,262161,\"Warbreaker\",0x1\r\n",
        // Clean positive targeted Aimed Shot whiff at 35.0 s -> fires 1 brst.whiff with target!
        "12/14/2026 16:00:35.000-8  SPELL_CAST_SUCCESS,Player-0,\"Hunter\",0x511,0,Player-3,\"Mage\",0x548,0,19434,\"Aimed Shot\",0x1\r\n",
        "12/14/2026 16:01:00.000-8  ARENA_MATCH_END,0,60,1900,1900\r\n",
    ));
    let r_esc = import_log("esc-and-pos", &esc);
    let w_esc: Vec<_> = round_mistakes(&r_esc, false)
        .into_iter()
        .filter(|m| m.rule_slug == "brst.whiff")
        .collect();
    assert_eq!(
        w_esc.len(),
        1,
        "only clean Aimed Shot whiff at 35s should fire; got {w_esc:?}"
    );
    assert_eq!(w_esc[0].at_ms, 35_000);
    assert_eq!(w_esc[0].short_tag, "WHIFFED");
    assert_eq!(w_esc[0].target.as_ref().map(|p| p.side), Some(Side::Enemy));

    // B3: Mid-flight Chaos Bolt + enemy Grounding Totem summon at +528 ms via T02 seam (Archive-WoWCombatLog-120326_172911.txt:16108->16153)
    let mut cb = header_3v3(
        1505,
        [(0, 267), (0, 103), (0, 256), (1, 254), (1, 260), (1, 264)],
    );
    cb.push_str(concat!(
        "12/14/2026 16:00:20.242-8  SPELL_CAST_SUCCESS,Player-0,\"Lock\",0x511,0,Player-3,\"Hunter\",0x548,0,116858,\"Chaos Bolt\",0x7c\r\n",
        "12/14/2026 16:00:20.770-8  SPELL_SUMMON,Player-5,\"Shaman\",0x548,0,Creature-0-3018-1505-2726-5925-000012185F,\"Grounding Totem\",0xa28,0,204336,\"Grounding Totem\",0x8\r\n",
        "12/14/2026 16:01:00.000-8  ARENA_MATCH_END,0,60,1900,1900\r\n",
    ));
    let r_cb = import_log("cb-grounding", &cb);
    assert!(
        round_mistakes(&r_cb, false)
            .iter()
            .all(|m| m.rule_slug != "brst.whiff"),
        "B3: mid-flight Chaos Bolt during opposing GroundingTotem summon must be conservatively suppressed"
    );
}

#[test]
fn t03_mitigated_evade_vs_parry_sealed_and_bounce_with_cast_start_and_fresh_hp_guards() {
    // Synthetic-only suite for brst.mitigated, brst.evade vs brst.parry, brst.sealed, brst.bounce.
    let mut log = header_3v3(
        1505,
        [(0, 267), (0, 261), (0, 256), (1, 258), (1, 71), (1, 261)],
    );
    log.push_str(concat!(
        // 1. brst.mitigated: Dispersion (47585) up at 10.0 s; Chaos Bolt starts at 11.0 s (+1.0 s >= 750 ms), finishes at 12.5 s -> FIRES!
        "12/14/2026 16:00:10.000-8  SPELL_AURA_APPLIED,Player-3,\"SPriest\",0x548,0,Player-3,\"SPriest\",0x548,0,47585,\"Dispersion\",32,BUFF\r\n",
        "12/14/2026 16:00:11.000-8  SPELL_CAST_START,Player-0,\"Lock\",0x511,0,0000000000000000,nil,0x80000000,0,116858,\"Chaos Bolt\",0x7c\r\n",
        "12/14/2026 16:00:12.500-8  SPELL_CAST_SUCCESS,Player-0,\"Lock\",0x511,0,Player-3,\"SPriest\",0x548,0,116858,\"Chaos Bolt\",0x7c\r\n",
        "12/14/2026 16:00:12.700-8  SPELL_DAMAGE,Player-0,\"Lock\",0x511,0,Player-3,\"SPriest\",0x548,0,116858,\"Chaos Bolt\",0x7c,Player-3,0000000000000000,700000,1000000,0,0,0,0,0,0,0,0,0,0,0.0,0.0,0,0.0,344,10000,10000,-1,124,0,0,0,nil,nil,nil\r\n",
        "12/14/2026 16:00:16.000-8  SPELL_AURA_REMOVED,Player-3,\"SPriest\",0x548,0,Player-3,\"SPriest\",0x548,0,47585,\"Dispersion\",32,BUFF\r\n",
        // 2. brst.mitigated fresh-HP execute guard: fresh 15% HP sample -> SUPPRESSED!
        "12/14/2026 16:00:20.000-8  SPELL_AURA_APPLIED,Player-3,\"SPriest\",0x548,0,Player-3,\"SPriest\",0x548,0,33206,\"Pain Suppression\",2,BUFF\r\n",
        "12/14/2026 16:00:21.500-8  SPELL_DAMAGE,Player-0,\"Lock\",0x511,0,Player-3,\"SPriest\",0x548,0,29722,\"Incinerate\",4,Player-3,0000000000000000,150000,1000000,0,0,0,0,0,0,0,0,0,0,0.0,0.0,0,0.0,344,5000,5000,-1,4,0,0,0,nil,nil,nil\r\n",
        "12/14/2026 16:00:22.000-8  SPELL_CAST_SUCCESS,Player-0,\"Lock\",0x511,0,Player-3,\"SPriest\",0x548,0,116858,\"Chaos Bolt\",0x7c\r\n",
        "12/14/2026 16:00:22.100-8  SPELL_DAMAGE,Player-0,\"Lock\",0x511,0,Player-3,\"SPriest\",0x548,0,116858,\"Chaos Bolt\",0x7c,Player-3,0000000000000000,140000,1000000,0,0,0,0,0,0,0,0,0,0,0.0,0.0,0,0.0,344,5000,5000,-1,124,0,0,0,nil,nil,nil\r\n",
        "12/14/2026 16:00:26.000-8  SPELL_AURA_REMOVED,Player-3,\"SPriest\",0x548,0,Player-3,\"SPriest\",0x548,0,33206,\"Pain Suppression\",2,BUFF\r\n",
        // 3. brst.bounce with 12.1.7 Unstable Affliction (1259790) started >= 500 ms after Spell Reflection (23920) -> FIRES!
        "12/14/2026 16:00:30.000-8  SPELL_AURA_APPLIED,Player-4,\"Arms\",0x548,0,Player-4,\"Arms\",0x548,0,23920,\"Spell Reflection\",1,BUFF\r\n",
        "12/14/2026 16:00:30.600-8  SPELL_CAST_START,Player-0,\"Lock\",0x511,0,0000000000000000,nil,0x80000000,0,1259790,\"Unstable Affliction\",32\r\n",
        "12/14/2026 16:00:31.800-8  SPELL_MISSED,Player-0,\"Lock\",0x511,0,Player-4,\"Arms\",0x548,0,1259790,\"Unstable Affliction\",32,REFLECT,nil\r\n",
        "12/14/2026 16:00:34.000-8  SPELL_AURA_REMOVED,Player-4,\"Arms\",0x548,0,Player-4,\"Arms\",0x548,0,23920,\"Spell Reflection\",1,BUFF\r\n",
        // 4. brst.evade (DODGE into Evasion 5277, ranged Aimed Shot 19434 x2) vs brst.parry (PARRY into Die by the Sword 118038, melee 328082 x2; ranged PARRY ignored)
        "12/14/2026 16:00:40.000-8  SPELL_AURA_APPLIED,Player-5,\"Rogue\",0x548,0,Player-5,\"Rogue\",0x548,0,5277,\"Evasion\",1,BUFF\r\n",
        "12/14/2026 16:00:41.000-8  RANGE_MISSED,Player-0,\"Lock\",0x511,0,Player-5,\"Rogue\",0x548,0,19434,\"Aimed Shot\",1,DODGE,nil\r\n",
        "12/14/2026 16:00:42.000-8  RANGE_MISSED,Player-0,\"Lock\",0x511,0,Player-5,\"Rogue\",0x548,0,19434,\"Aimed Shot\",1,DODGE,nil\r\n",
        "12/14/2026 16:00:46.000-8  SPELL_AURA_REMOVED,Player-5,\"Rogue\",0x548,0,Player-5,\"Rogue\",0x548,0,5277,\"Evasion\",1,BUFF\r\n",
        "12/14/2026 16:00:50.000-8  SPELL_AURA_APPLIED,Player-4,\"Arms\",0x548,0,Player-4,\"Arms\",0x548,0,118038,\"Die by the Sword\",1,BUFF\r\n",
        "12/14/2026 16:00:51.000-8  SPELL_MISSED,Player-0,\"Lock\",0x511,0,Player-4,\"Arms\",0x548,0,328082,\"Eviscerate\",1,PARRY,nil\r\n",
        "12/14/2026 16:00:52.000-8  SPELL_MISSED,Player-0,\"Lock\",0x511,0,Player-4,\"Arms\",0x548,0,1269209,\"Backstab\",1,PARRY,nil\r\n",
        "12/14/2026 16:00:56.000-8  SPELL_AURA_REMOVED,Player-4,\"Arms\",0x548,0,Player-4,\"Arms\",0x548,0,118038,\"Die by the Sword\",1,BUFF\r\n",
        // 5. brst.sealed: High-impact Chaos Bolt started >= 750 ms into Cloak of Shadows (31224) -> FIRES!
        "12/14/2026 16:01:00.000-8  SPELL_AURA_APPLIED,Player-5,\"Rogue\",0x548,0,Player-5,\"Rogue\",0x548,0,31224,\"Cloak of Shadows\",1,BUFF\r\n",
        "12/14/2026 16:01:01.000-8  SPELL_CAST_START,Player-0,\"Lock\",0x511,0,0000000000000000,nil,0x80000000,0,116858,\"Chaos Bolt\",0x7c\r\n",
        "12/14/2026 16:01:02.500-8  SPELL_CAST_SUCCESS,Player-0,\"Lock\",0x511,0,Player-5,\"Rogue\",0x548,0,116858,\"Chaos Bolt\",0x7c\r\n",
        "12/14/2026 16:01:02.600-8  SPELL_MISSED,Player-0,\"Lock\",0x511,0,Player-5,\"Rogue\",0x548,0,116858,\"Chaos Bolt\",0x7c,IMMUNE,nil\r\n",
        "12/14/2026 16:01:05.000-8  SPELL_AURA_REMOVED,Player-5,\"Rogue\",0x548,0,Player-5,\"Rogue\",0x548,0,31224,\"Cloak of Shadows\",1,BUFF\r\n",
        "12/14/2026 16:01:15.000-8  ARENA_MATCH_END,0,75,1900,1900\r\n",
    ));
    let r = import_log("off-all", &log);
    let ms = round_mistakes(&r, false);

    let mitigated: Vec<_> = ms
        .iter()
        .filter(|m| m.rule_slug == "brst.mitigated")
        .collect();
    assert_eq!(
        mitigated.len(),
        1,
        "Dispersion fires, <20% fresh HP Pain Supp suppressed; got {mitigated:?}"
    );
    assert_eq!(mitigated[0].impact, MistakeImpact::High);
    assert_eq!(mitigated[0].short_tag, "INTO DR");
    assert_eq!(
        mitigated[0].tip,
        "Dispersion was already active on Shadow Priest -> hold Chaos Bolt until Dispersion ends or swap pressure."
    );

    let bounce: Vec<_> = ms.iter().filter(|m| m.rule_slug == "brst.bounce").collect();
    assert_eq!(bounce.len(), 1, "12.1.7 UA 1259790 reflect must fire");
    assert_eq!(bounce[0].spell.as_deref(), Some("Unstable Affliction"));

    let evade: Vec<_> = ms.iter().filter(|m| m.rule_slug == "brst.evade").collect();
    assert_eq!(evade.len(), 1, "Evasion DODGE must fire brst.evade");
    assert_eq!(evade[0].short_tag, "DODGED");
    assert!(
        evade[0]
            .tip
            .contains("Evasion was active on Subtlety Rogue")
    );

    let parry: Vec<_> = ms.iter().filter(|m| m.rule_slug == "brst.parry").collect();
    assert_eq!(
        parry.len(),
        1,
        "Die by the Sword PARRY must fire brst.parry"
    );
    assert_eq!(parry[0].short_tag, "PARRIED");
    assert_eq!(
        parry[0].tip,
        "Die by the Sword was active on Arms Warrior -> reposition behind Arms Warrior, swap targets, or wait out Die by the Sword."
    );

    let sealed: Vec<_> = ms.iter().filter(|m| m.rule_slug == "brst.sealed").collect();
    assert_eq!(
        sealed.len(),
        1,
        "HIGH_IMPACT_NUKES Chaos Bolt into Cloak must fire brst.sealed"
    );
}

#[test]
fn f4_and_f6_mitigated_750ms_lone_survivor_parry_whitelist_and_same_cast_dedup() {
    // 1. brst.mitigated exact 749 ms vs 750 ms boundary + F6 same-cast child-event dedup across 250 ms boundary.
    let mut mit_log = header_2v2([(0, 267), (0, 105), (1, 258), (1, 261)]);
    mit_log.push_str(concat!(
        "12/14/2026 16:00:05.000-8  SPELL_CAST_SUCCESS,Player-0,\"Lock\",0x511,0,Player-2,\"SP\",0x548,0,172,\"Corruption\",32\r\n",
        // Dispersion applied at 10.000 s -> 749 ms cast start (10.749 s) must NOT fire!
        "12/14/2026 16:00:10.000-8  SPELL_AURA_APPLIED,Player-2,\"SP\",0x548,0,Player-2,\"SP\",0x548,0,47585,\"Dispersion\",32,BUFF\r\n",
        "12/14/2026 16:00:10.749-8  SPELL_CAST_START,Player-0,\"Lock\",0x511,0,0000000000000000,nil,0x80000000,0,116858,\"Chaos Bolt\",124\r\n",
        "12/14/2026 16:00:12.000-8  SPELL_CAST_SUCCESS,Player-0,\"Lock\",0x511,0,Player-2,\"SP\",0x548,0,116858,\"Chaos Bolt\",124\r\n",
        "12/14/2026 16:00:16.000-8  SPELL_AURA_REMOVED,Player-2,\"SP\",0x548,0,Player-2,\"SP\",0x548,0,47585,\"Dispersion\",32,BUFF\r\n",
        // Second Dispersion at 25.000 s -> exact 750 ms cast start (25.750 s) MUST fire exactly 1 card!
        "12/14/2026 16:00:25.000-8  SPELL_AURA_APPLIED,Player-2,\"SP\",0x548,0,Player-2,\"SP\",0x548,0,47585,\"Dispersion\",32,BUFF\r\n",
        "12/14/2026 16:00:25.750-8  SPELL_CAST_START,Player-0,\"Lock\",0x511,0,0000000000000000,nil,0x80000000,0,116858,\"Chaos Bolt\",124\r\n",
        "12/14/2026 16:00:27.240-8  SPELL_CAST_SUCCESS,Player-0,\"Lock\",0x511,0,Player-2,\"SP\",0x548,0,116858,\"Chaos Bolt\",124\r\n",
        // Duplicate child/echo event straddling 250 ms bucket boundary (27.240 -> 27.260) from same cast -> deduped!
        "12/14/2026 16:00:27.260-8  SPELL_CAST_SUCCESS,Player-0,\"Lock\",0x511,0,Player-2,\"SP\",0x548,0,116858,\"Chaos Bolt\",124\r\n",
        "12/14/2026 16:00:31.000-8  SPELL_AURA_REMOVED,Player-2,\"SP\",0x548,0,Player-2,\"SP\",0x548,0,47585,\"Dispersion\",32,BUFF\r\n",
        "12/14/2026 16:00:50.000-8  ARENA_MATCH_END,0,50,1900,1900\r\n",
    ));
    let mits: Vec<_> = round_mistakes(&import_log("f4-mit-750", &mit_log), false)
        .into_iter()
        .filter(|m| m.rule_slug == "brst.mitigated")
        .collect();
    assert_eq!(
        mits.len(),
        1,
        "F4/F6: 749 ms suppressed, 750 ms fires once with same-cast dedup across 250 ms boundary: {mits:?}"
    );
    assert_eq!(mits[0].at_ms, 27_240);

    // 2. brst.mitigated lone-survivor guard (<= 1 living enemy -> 0 brst.mitigated).
    let mut lone_log = header_2v2([(0, 267), (0, 105), (1, 258), (1, 261)]);
    lone_log.push_str(concat!(
        "12/14/2026 16:00:05.000-8  UNIT_DIED,0,nil,0,0,Player-3,\"Rog\",0x548,0,0\r\n",
        "12/14/2026 16:00:10.000-8  SPELL_AURA_APPLIED,Player-2,\"SP\",0x548,0,Player-2,\"SP\",0x548,0,47585,\"Dispersion\",32,BUFF\r\n",
        "12/14/2026 16:00:11.500-8  SPELL_CAST_START,Player-0,\"Lock\",0x511,0,0000000000000000,nil,0x80000000,0,116858,\"Chaos Bolt\",124\r\n",
        "12/14/2026 16:00:13.000-8  SPELL_CAST_SUCCESS,Player-0,\"Lock\",0x511,0,Player-2,\"SP\",0x548,0,116858,\"Chaos Bolt\",124\r\n",
        "12/14/2026 16:00:16.000-8  SPELL_AURA_REMOVED,Player-2,\"SP\",0x548,0,Player-2,\"SP\",0x548,0,47585,\"Dispersion\",32,BUFF\r\n",
        "12/14/2026 16:00:45.000-8  ARENA_MATCH_END,0,45,1900,1900\r\n",
    ));
    assert!(
        round_mistakes(&import_log("f4-mit-lone", &lone_log), false)
            .iter()
            .all(|m| m.rule_slug != "brst.mitigated"),
        "F4: lone-survivor guard must suppress brst.mitigated when <= 1 enemy is alive"
    );

    // 3. F6 same-cast child-ID dedup (Secret Technique 280719 + child 282449 within 100 ms) vs
    //    genuinely separate casts (>= 1 s apart, both remain traceable).
    let mut child_log = header_2v2([(0, 261), (0, 256), (1, 71), (1, 264)]);
    child_log.push_str(concat!(
        "12/14/2026 16:00:10.000-8  SPELL_AURA_APPLIED,Player-3,\"Sham\",0x548,0,Player-3,\"Sham\",0x548,0,108271,\"Astral Shift\",8,BUFF\r\n",
        // Cast 1: parent 280719 + child 282449 20 ms later -> 1 card
        "12/14/2026 16:00:11.240-8  SPELL_CAST_SUCCESS,Player-0,\"Rog\",0x511,0,Player-3,\"Sham\",0x548,0,280719,\"Secret Technique\",1\r\n",
        "12/14/2026 16:00:11.260-8  SPELL_CAST_SUCCESS,Player-0,\"Rog\",0x511,0,Player-3,\"Sham\",0x548,0,282449,\"Secret Technique\",1\r\n",
        // Cast 2: genuinely separate Eviscerate 1.2 s later -> 2nd traceable card
        "12/14/2026 16:00:12.500-8  SPELL_CAST_SUCCESS,Player-0,\"Rog\",0x511,0,Player-3,\"Sham\",0x548,0,196819,\"Eviscerate\",1\r\n",
        "12/14/2026 16:00:22.000-8  SPELL_AURA_REMOVED,Player-3,\"Sham\",0x548,0,Player-3,\"Sham\",0x548,0,108271,\"Astral Shift\",8,BUFF\r\n",
        "12/14/2026 16:00:45.000-8  ARENA_MATCH_END,0,45,1900,1900\r\n",
    ));
    let child_mits: Vec<_> = round_mistakes(&import_log("f6-child-dedup", &child_log), false)
        .into_iter()
        .filter(|m| m.rule_slug == "brst.mitigated")
        .collect();
    assert_eq!(
        child_mits.len(),
        2,
        "F6: Secret Technique parent+child dedupes to 1 card while separate Eviscerate stays traceable: {child_mits:?}"
    );

    // 4. brst.parry spell whitelist guard: 2 PARRY misses from non-whitelisted spell IDs -> 0 brst.parry!
    let mut parry_wl_log = header_2v2([(0, 261), (0, 256), (1, 71), (1, 105)]);
    parry_wl_log.push_str(concat!(
        "12/14/2026 16:00:10.000-8  SPELL_AURA_APPLIED,Player-2,\"War\",0x548,0,Player-2,\"War\",0x548,0,118038,\"Die by the Sword\",1,BUFF\r\n",
        "12/14/2026 16:00:11.000-8  SPELL_MISSED,Player-0,\"Rog\",0x511,0,Player-2,\"War\",0x548,0,999999,\"Unlisted Filler\",1,PARRY,nil,ST\r\n",
        "12/14/2026 16:00:11.500-8  SPELL_MISSED,Player-0,\"Rog\",0x511,0,Player-2,\"War\",0x548,0,999998,\"Unlisted Filler 2\",1,PARRY,nil,ST\r\n",
        "12/14/2026 16:00:18.000-8  SPELL_AURA_REMOVED,Player-2,\"War\",0x548,0,Player-2,\"War\",0x548,0,118038,\"Die by the Sword\",1,BUFF\r\n",
        "12/14/2026 16:00:45.000-8  ARENA_MATCH_END,0,45,1900,1900\r\n",
    ));
    assert!(
        round_mistakes(&import_log("f4-parry-whitelist", &parry_wl_log), false)
            .iter()
            .all(|m| m.rule_slug != "brst.parry"),
        "F4: brst.parry spell whitelist guard must ignore non-whitelisted PARRY spells"
    );
}
