use engine::*;
use std::{
    fs,
    path::{Path, PathBuf},
};
struct Fixture(PathBuf);
impl Fixture {
    fn new(name: &str) -> Self {
        let p = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../target")
            .join(format!("test-{name}-{}", std::process::id()));
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }
    fn file(&self) -> PathBuf {
        self.0.join("WoWCombatLog.txt")
    }
    fn db(&self) -> PathBuf {
        self.0.join("test.sqlite")
    }
    fn report(&self) -> Report {
        import(&self.0, self.db()).unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap()
    }
}
fn line(t: u32, body: &str) -> String {
    format!("12/1/2026 01:{:02}:{:02}.000-8  {body}\r\n", t / 60, t % 60)
}
fn roster(t: u32, mode: &str) -> String {
    let mut log = line(t, &format!("ARENA_MATCH_START,1505,42,{mode},1"));
    for i in 0..6 {
        let team = i % 2;
        let spec = if team == 0 { 254 } else { 257 };
        log += &line(
            t,
            &format!(
                "COMBATANT_INFO,Player-{i},{team},{}{spec},[(102402,126466,1)],(0,213691),[]",
                "0,".repeat(22)
            ),
        );
    }
    log + &line(
        t + 1,
        "SPELL_CAST_SUCCESS,Player-0,\"TestSelf\",0x511,0,Player-1,\"TestOther\",0x548,0,147362,\"Counter Shot\",1",
    )
}
const HEADER: &str = "COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7";
#[test]
fn growing_duplicates_and_persistence() {
    let f = Fixture::new("growth");
    let mut log = line(0, HEADER) + &line(1, HEADER) + &roster(2, "2v2");
    log += &line(
        3,
        "SPELL_INTERRUPT,Player-0,\"TestSelf\",0x511,0,Player-1,\"TestOther\",0x548,0,147362,\"Counter Shot\",1,5782,\"Fear\",1",
    );
    log += &line(42, "ARENA_MATCH_END,0,40,2000,1990");
    fs::write(f.file(), &log[..log.len() - 3]).unwrap();
    assert!(!f.report().matches[0].complete);
    fs::write(f.file(), &log).unwrap();
    fs::copy(f.file(), f.0.join("Archive-WoWCombatLog-copy.txt")).unwrap();
    let a = f.report();
    assert_eq!(a.matches.len(), 1);
    let r = &a.matches[0].rounds[0];
    assert_eq!(r.result, Outcome::Win);
    assert!(r.kicks[0].landed);
    assert_eq!(r.team_mmr, Some([2000, 1990]));
    assert_eq!(r.replay.end, log.len() as u64);
    assert!(!String::from_utf8_lossy(&fs::read(f.db()).unwrap()).contains("TestOther"));
    fs::remove_file(f.file()).unwrap();
    fs::remove_file(f.0.join("Archive-WoWCombatLog-copy.txt")).unwrap();
    assert_eq!(f.report().records.overall.wins, 1);
}
#[test]
fn shuffle_feign_priest_prep_and_extra_deaths() {
    let f = Fixture::new("shuffle");
    let mut log = line(0, HEADER);
    for i in 0..6 {
        let t = 60 * i;
        log += &roster(t, "Rated Solo Shuffle");
        log += &line(t + 2, "UNIT_DIED,0,nil,0,0,Player-0,nil,0x511,0,1");
        log += &line(
            t + 3,
            "SPELL_AURA_APPLIED,Player-1,nil,0x548,0,Player-1,nil,0x548,0,211319,\"Spirit\",1,BUFF",
        );
        log += &line(t + 4, "UNIT_DIED,0,nil,0,0,Player-0,nil,0x511,0,0");
        log += &line(
            t + 8,
            "SPELL_AURA_APPLIED,Player-0,nil,0x511,0,Player-0,nil,0x511,0,32727,\"Prep\",1,BUFF",
        );
    }
    log += &line(310, "ARENA_MATCH_END,0,310,0,0");
    fs::write(f.file(), log).unwrap();
    let a = f.report();
    assert_eq!(a.matches.len(), 1);
    let m = &a.matches[0];
    assert_eq!(m.rounds.len(), 6);
    assert!(m.complete);
    assert_eq!(m.result, Outcome::Win);
    assert_eq!(a.records.enemy_class["Priest"].wins, 6);
    assert!(
        m.rounds
            .iter()
            .all(|r| r.duration_ms == 3000 && r.death.is_none() && r.reason.contains("211319"))
    );
}
#[test]
fn control_union_refresh_and_zone_cut() {
    let f = Fixture::new("cc");
    let mut log = line(0, HEADER) + &roster(0, "Skirmish");
    for (t, kind, id) in [
        (2, "APPLIED", 408),
        (3, "REFRESH", 408),
        (4, "APPLIED", 853),
        (5, "REMOVED", 408),
        (6, "REMOVED", 853),
    ] {
        log += &line(
            t,
            &format!(
                "SPELL_AURA_{kind},Player-1,nil,0x548,0,Player-0,nil,0x511,0,{id},\"Control\",1,DEBUFF"
            ),
        );
    }
    log += &line(
        6,
        "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-0,nil,0x511,0,336126,\"Medallion\",1",
    );
    log += &line(7, "ZONE_CHANGE,1,\"Elsewhere\",0");
    log += &line(9, "ARENA_MATCH_END,0,9,0,0");
    fs::write(f.file(), log).unwrap();
    let a = f.report();
    let r = &a.matches[0].rounds[0];
    assert_eq!(r.control_ms, 4000);
    assert_eq!(r.trinkets[0].removed, ["Control"]);
    assert!(!r.complete);
    assert_eq!(a.records.overall.unknown, 1);
}
#[test]
fn local_archives_if_present() {
    let Some(base) = std::env::var_os("NEM_PVP_LOCAL_ARCHIVES").map(PathBuf::from) else {
        return;
    };
    if !base.is_dir() {
        return;
    }
    let report = import(&base, ":memory:").unwrap();
    assert!(
        report.files > 0,
        "expected at least one combat log in {}",
        base.display()
    );
    for m in &report.matches {
        assert!(!m.rounds.is_empty());
        for r in &m.rounds {
            assert!(r.replay.end > r.replay.start);
            assert!(r.replay.file.is_file());
        }
    }
}

#[test]
fn r4_only_shuffle_scores_from_death() {
    for mode in ["3v3", "2v2", "Skirmish", "Rated Solo Shuffle"] {
        let f = Fixture::new("cut-death");
        let log = line(0, HEADER)
            + &roster(0, mode)
            + &line(20, "UNIT_DIED,0,nil,0,0,Player-1,nil,0x548,0,0");
        fs::write(f.file(), log).unwrap();
        let a = f.report();
        let r = &a.matches[0].rounds[0];
        if mode.contains("Shuffle") {
            assert_eq!(r.result, Outcome::Win);
        } else {
            assert!(!r.complete);
            assert_eq!(r.result, Outcome::Unknown);
            assert_eq!(a.matches[0].result, Outcome::Unknown);
        }
    }
}

#[test]
fn r5_missing_combatants_and_unsupported_versions_warn_on_reload() {
    let f = Fixture::new("warning");
    let log = line(0, HEADER)
        + &line(0, "ARENA_MATCH_START,1505,42,3v3,1")
        + &line(5, "ARENA_MATCH_END,1,5,0,0")
        + &line(6, &HEADER.replace("12.1.7", "12.1.8"))
        + &roster(7, "3v3")
        + &line(105, "ARENA_MATCH_END,1,98,0,0");
    fs::write(f.file(), log).unwrap();
    for report in [f.report(), load(f.db()).unwrap()] {
        assert!(!report.matches[0].complete);
        assert_eq!(report.matches[0].result, Outcome::Unknown);
        assert!(report.warnings.iter().any(|w| w.contains("COMBATANT_INFO")));
        assert!(report.warnings.iter().any(|w| w.contains("12.1.8")));
        let r = &report.matches[1].rounds[0];
        assert!(r.complete);
        assert!(r.cooldowns.iter().all(|c| c.ready_unused_ms.is_none()));
        assert!(r.findings.iter().all(|f| !f.fact.starts_with("No Scatter")));
    }
}

#[test]
fn r6_control_variants_exclude_sleet_slow() {
    let f = Fixture::new("variants");
    let mut log = line(0, HEADER) + &roster(0, "3v3");
    for (i, id) in [
        317898, 207167, 1234195, 203337, 81261, 391622, 277784, 460392, 309328,
    ]
    .iter()
    .enumerate()
    {
        for (offset, action) in [(0, "APPLIED"), (1, "REMOVED")] {
            log += &line(
                2 + i as u32 * 2 + offset,
                &format!(
                    "SPELL_AURA_{action},Player-1,nil,0x548,0,Player-0,nil,0x511,0,{id},\"Control\",1,DEBUFF"
                ),
            );
        }
    }
    fs::write(f.file(), log).unwrap();
    let a = f.report();
    assert_eq!(a.matches[0].rounds[0].control_ms, 8000);
}

#[test]
fn r2_stop_both_cooldown_metrics_at_death() {
    let f = Fixture::new("death-time");
    let log = line(0, HEADER)
        + &roster(0, "3v3")
        + &line(
            2,
            "SPELL_DAMAGE,Player-1,nil,0x548,0,Player-0,nil,0x511,0,1,\"Hit\",1,500,500,-1",
        )
        + &line(80, "UNIT_DIED,0,nil,0,0,Player-0,nil,0x511,0,0")
        + &line(98, "ARENA_MATCH_END,1,98,0,0");
    fs::write(f.file(), log).unwrap();
    let a = f.report();
    let r = &a.matches[0].rounds[0];
    assert_eq!(r.duration_ms, 98000);
    assert_eq!(r.active_ms, 78000);
    let c = r.cooldowns.iter().find(|c| c.id == 213691).unwrap();
    assert_eq!(
        (c.longest_unused_ms, c.ready_unused_ms),
        (78000, Some(78000))
    );
}

// Rule 3 fixtures use four anonymous players. Players 0 and 2 are allies.
fn arena(players: [(u32, &str); 4]) -> String {
    let mut log = line(0, HEADER) + &line(0, "ARENA_MATCH_START,1505,42,2v2,1");
    for (i, (spec, entries)) in players.iter().enumerate() {
        log += &line(
            0,
            &format!(
                "COMBATANT_INFO,Player-{i},{},{}{spec},[{entries}],(0),[]",
                i % 2,
                "0,".repeat(22)
            ),
        );
    }
    log + &line(
        1,
        "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-1,nil,0x548,0,99,\"Test\",1",
    )
}
fn hit(t: u32, dst: u32, school: u32) -> String {
    line(
        t,
        &format!(
            "SPELL_DAMAGE,Player-{},nil,0,0,Player-{dst},nil,0,0,123,\"Hit\",{school},100,100,-1,{school}",
            1 - dst % 2
        ),
    )
}
fn died(t: u32, dst: u32) -> String {
    line(t, &format!("UNIT_DIED,0,nil,0,0,Player-{dst},nil,0,0,0"))
}
fn kill(dst: u32, school: u32) -> String {
    hit(8, dst, school) + &hit(10, dst, school) + &died(10, dst)
}
fn cast(t: u32, who: u32, id: u32) -> String {
    line(
        t,
        &format!("SPELL_CAST_SUCCESS,Player-{who},nil,0,0,Player-{who},nil,0,0,{id},\"Save\",1"),
    )
}
fn aura(t: u32, who: u32, id: u32) -> String {
    line(
        t,
        &format!(
            "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-{who},nil,0,0,{id},\"Effect\",1,DEBUFF"
        ),
    )
}
fn review_log(name: &str, log: String) -> Round {
    let f = Fixture::new(name);
    fs::write(f.file(), log + &line(15, "ARENA_MATCH_END,0,15,0,0")).unwrap();
    let r = f.report().matches.remove(0).rounds.remove(0);
    let persisted = load(f.db()).unwrap();
    assert_eq!(
        persisted.matches[0].rounds[0].death_findings.len(),
        r.death_findings.len()
    );
    assert!(
        !serde_json::to_string(&r.death_findings)
            .unwrap()
            .contains("Player-")
    );
    r
}
#[test]
fn d1_immunity_leads_and_requires_relevant_damage() {
    let log = arena([
        (254, "(1,126488,1)"),
        (261, "(1,112585,1)"),
        (260, ""),
        (260, ""),
    ]);
    let r = review_log(
        "d1",
        log.clone() + &kill(0, 1) + &hit(11, 1, 4) + &hit(13, 1, 4) + &died(13, 1),
    );
    let lead = &r.death_findings[0];
    assert_eq!(lead.rule, DeathRule::D1);
    assert_eq!(lead.actor.side, Side::Owner);
    assert!(r.findings[0].fact.contains("Aspect of the Turtle"));
    assert!(
        r.death_findings
            .iter()
            .any(|d| d.actor.side == Side::Enemy && d.spell_id == 31224)
    );
    assert!(
        review_log("d1physical", log.clone() + &kill(1, 1))
            .death_findings
            .iter()
            .all(|d| d.rule != DeathRule::D1 && d.spell_id != 31224)
    );
    assert!(
        review_log(
            "d1periodic",
            log + &kill(0, 4).replace("SPELL_DAMAGE", "SPELL_PERIODIC_DAMAGE")
        )
        .death_findings
        .iter()
        .all(|d| d.rule != DeathRule::D1)
    );
}
#[test]
fn d2_requires_learned_and_ready_charge() {
    for (i, entries, count, expected) in [
        (0, "", 0, false),
        (1, "(1,126488,1)", 0, true),
        (2, "(1,126488,1)", 1, false),
        (3, "(1,126488,1),(2,126470,1)", 1, true),
        (4, "(1,126488,1),(2,126470,1)", 2, false),
    ] {
        let mut log =
            arena([(254, entries), (260, ""), (260, ""), (260, "")]) + &cast(2, 0, 186265);
        for n in 0..count {
            log += &cast(3 + n, 0, 264735);
        }
        let r = review_log(&format!("d2-{i}"), log + &kill(0, 4));
        assert_eq!(
            r.death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D2 && d.spell_id == 264735),
            expected
        );
        assert!(r.death_findings.iter().all(|d| d.rule != DeathRule::D1));
    }
}
#[test]
fn d3_external_checks_range_team_and_death() {
    let log = arena([
        (254, "(1,136686,1)"),
        (256, "(1,103713,1)"),
        (260, ""),
        (260, ""),
    ]);
    let pos = |actor: u32, x: u32| {
        line(
            9,
            &format!(
                "SPELL_CAST_SUCCESS,Player-{actor},nil,0,0,Player-{actor},nil,0,0,123,\"Sample\",1,Player-{actor},{}{x},1",
                "0,".repeat(13)
            ),
        )
    };
    for (idx, x, extra, expected) in [
        (0, 39, String::new(), true),
        (1, 45, String::new(), false),
        (2, 39, cast(4, 0, 53480), false),
        (3, 39, aura(4, 0, 408), true),
        (4, 39, died(6, 0), false),
        (5, 39, aura(5, 2, 33206), false),
    ] {
        let r = review_log(
            &format!("d3-{idx}"),
            log.clone()
                + &extra
                + &hit(8, 2, 4)
                + &pos(0, 1)
                + &pos(2, x)
                + &hit(10, 2, 4)
                + &died(10, 2),
        );
        let d3: Vec<_> = r
            .death_findings
            .iter()
            .filter(|d| d.rule == DeathRule::D3)
            .collect();
        assert_eq!(d3.len(), usize::from(expected));
        if expected {
            let f = d3[0];
            assert_eq!(f.actor.side, Side::Owner);
            assert_eq!(f.victim.side, Side::Ally);
            assert_eq!(f.rule, DeathRule::D3);
            assert_eq!(f.distance_yd, Some(38.));
        }
    }
    let r = review_log("enemy-external", log + &kill(3, 4));
    let enemy_d3 = r
        .death_findings
        .iter()
        .find(|d| d.rule == DeathRule::D3)
        .expect("enemy D3 external must fire");
    assert_eq!(enemy_d3.actor.side, Side::Enemy);
    assert_eq!(enemy_d3.finding.confidence, "Low");
}
#[test]
fn stun_blocks_turtle_but_not_stun_usable_external() {
    let log = arena([(254, ""), (260, ""), (256, "(1,103713,1)"), (260, "")])
        + &aura(6, 0, 408)
        + &aura(6, 2, 408);
    let r = review_log("cc-death", log + &kill(0, 1));
    assert_eq!(r.death_findings.len(), 1);
    let f = &r.death_findings[0];
    assert_eq!(f.spell_id, 33206);
    assert_eq!(f.actor.side, Side::Ally);
    assert!(
        !r.findings
            .iter()
            .any(|f| f.fact.contains("Turtle") || f.tip.contains("Turtle"))
    );
}
#[test]
fn replacements_lockouts_and_false_deaths() {
    let log = arena([
        (64, "(1,80181,1),(2,80141,1)"),
        (65, "(1,102604,1)"),
        (260, ""),
        (260, ""),
    ]);
    let r = review_log("ice-cold", log.clone() + &kill(0, 1));
    assert_eq!(r.death_findings.len(), 1);
    assert_eq!(r.death_findings[0].spell_id, 414658);
    assert!(
        review_log(
            "forbearance",
            log.clone() + &aura(6, 1, 25771) + &cast(7, 1, 498) + &kill(1, 1)
        )
        .death_findings
        .is_empty()
    );
    assert!(
        review_log("feign", log + &kill(0, 1).replace("0,0,0\r\n", "0,0,1\r\n"))
            .death_findings
            .is_empty()
    );
}

#[test]
fn death_r1_shell_variant_consumes_cooldown() {
    let log = arena([(252, ""), (260, ""), (260, ""), (260, "")]);
    for (id, ready) in [(99, true), (48707, false), (410358, false)] {
        let r = review_log(
            &format!("ams-{id}"),
            log.clone() + &cast(3, 0, id) + &kill(0, 4),
        );
        assert_eq!(r.death_findings.iter().any(|f| f.spell_id == 48707), ready);
    }
}

#[test]
fn death_r1_hands_variant_consumes_personal_and_external_cooldown() {
    let log = arena([(70, "(1,102583,1)"), (260, ""), (260, ""), (260, "")]);
    for (victim, rule) in [(0, DeathRule::D2), (2, DeathRule::D3)] {
        for (id, ready) in [(99, true), (633, false), (471195, false)] {
            let r = review_log(
                &format!("hands-{id}-{victim}"),
                log.clone() + &cast(3, 0, id) + &kill(victim, 4),
            );
            assert_eq!(
                r.death_findings
                    .iter()
                    .any(|f| f.spell_id == 633 && f.rule == rule),
                ready
            );
        }
    }
}

#[test]
fn death_r2_final_survivor_and_inactive_loser() {
    let mut base = line(0, HEADER) + &roster(0, "3v3").replace(",257,[", ",254,[");
    base += &cast(2, 1, 99);
    let end = hit(10, 1, 1) + &hit(12, 1, 1) + &died(12, 1);
    for (label, extra, expected) in [
        ("first", String::new(), true),
        ("quiet", died(4, 3), false),
        ("active", died(4, 3) + &cast(9, 1, 99), true),
        (
            "last-active",
            died(4, 3) + &died(6, 5) + &cast(9, 1, 99),
            true,
        ),
        ("last-quiet", died(4, 3) + &died(6, 5), false),
    ] {
        let r = review_log(label, base.clone() + &extra + &end);
        for rule in [DeathRule::D1, DeathRule::D2] {
            assert_eq!(
                r.death_findings.iter().any(|f| f.rule == rule),
                expected,
                "{label} {rule:?}"
            );
        }
    }
}

#[test]
fn death_r3_stun_exceptions_disarm_and_silence() {
    let log = arena([(254, ""), (260, ""), (256, "(1,103713,1)"), (260, "")]);
    for cc in [117526, 255723, 305485, 200200, 236077, 15487] {
        let r = review_log(
            &format!("cc-{cc}"),
            log.clone() + &aura(6, 0, cc) + &aura(6, 2, cc) + &kill(0, 1),
        );
        assert_eq!(
            r.death_findings.iter().any(|f| f.spell_id == 186265),
            matches!(cc, 236077 | 15487)
        );
        assert_eq!(
            r.death_findings.iter().any(|f| f.spell_id == 33206),
            cc != 15487
        );
    }
    let arms = arena([(71, "(1,112121,1)"), (260, ""), (260, ""), (260, "")]);
    for cc in [233759, 207777, 236077] {
        assert!(
            review_log(
                &format!("weapon-{cc}"),
                arms.clone() + &aura(6, 0, cc) + &kill(0, 1)
            )
            .death_findings
            .is_empty()
        );
    }
}

#[test]
fn death_r4_unsupported_build_explains_missing_checks() {
    let f = Fixture::new("death-version");
    let log = arena([(254, ""), (260, ""), (260, ""), (260, "")]).replace("12.1.7", "12.1.8")
        + &kill(0, 1)
        + &line(15, "ARENA_MATCH_END,1,15,0,0");
    fs::write(f.file(), log).unwrap();
    for report in [f.report(), load(f.db()).unwrap()] {
        assert!(report.matches[0].rounds[0].death_findings.is_empty());
        assert!(
            report
                .warnings
                .iter()
                .any(|w| w.contains("12.1.8") && w.contains("D1–D3 death findings require 12.1.7"))
        );
    }
}

#[test]
fn death_r5_queen_requires_pvp_talent_and_replaces_kings() {
    let base = arena([(66, "(1,102456,1)"), (260, ""), (260, ""), (260, "")]);
    let selected = base.replacen("],(0),[]", "],(0,228049),[]", 1);
    for (name, log, expected) in [
        ("absent", base.clone(), false),
        ("learned", selected.clone(), true),
        ("spent", selected.clone() + &cast(4, 0, 228049), false),
    ] {
        let r = review_log(&format!("queen-{name}"), log + &kill(2, 1));
        assert_eq!(
            r.death_findings
                .iter()
                .any(|f| f.rule == DeathRule::D3 && f.spell_id == 228049),
            expected
        );
    }
    let r = review_log("queen-replaces", selected + &kill(0, 1));
    assert!(r.death_findings.iter().all(|f| f.spell_id != 86659));
}

fn at_ms(t: u32, body: &str) -> String {
    line(t / 1000, body).replacen(".000-8", &format!(".{:03}-8", t % 1000), 1)
}

#[test]
fn f3_mugambala_round_two_keeps_damage_and_drops_unusable_advice() {
    // Times relative to 16:22:35.013. All four Secret Technique hits
    // occurred in Cheap Shot, which ended 252 ms before death.
    let mut log = arena([(254, "(1,136676,1)"), (261, ""), (260, ""), (260, "")])
        .replace("2v2", "Rated Solo Shuffle");
    log += &at_ms(
        115988,
        "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-0,nil,0x511,0,1833,\"Cheap Shot\",1,DEBUFF",
    );
    for (t, id, n, school) in [
        (118049, 280720, 60778, 1),
        (118512, 282449, 59666, 32),
        (118568, 1269560, 136131, 32),
        (118609, 282449, 67480, 32),
    ] {
        log += &at_ms(
            t,
            &format!(
                "SPELL_DAMAGE,Player-1,nil,0,0,Player-0,nil,0x511,0,{id},\"Secret Technique\",{school},{n},{n},-1,{school}"
            ),
        );
    }
    log += &at_ms(
        119990,
        "SPELL_AURA_REMOVED,Player-1,nil,0,0,Player-0,nil,0x511,0,1833,\"Cheap Shot\",1,DEBUFF",
    );
    log += &at_ms(
        120210,
        "SPELL_DAMAGE,Player-1,nil,0,0,Player-0,nil,0x511,0,1,\"Final hit\",1,200,200,1,1",
    );
    log += &at_ms(120242, "UNIT_DIED,0,nil,0,0,Player-0,nil,0x511,0,0");
    let f = Fixture::new("mugambala-f3");
    fs::write(f.file(), log).unwrap();
    let r = f.report().matches.remove(0).rounds.remove(0);
    assert!(r.cooldowns.iter().any(|c| c.spell == "Camouflage"));
    assert_eq!(r.control_ms, 4002);
    assert!(r.death_findings.is_empty());
    assert!(r.death.unwrap().estimated_ready.is_empty());
    assert!(
        r.findings
            .iter()
            .any(|f| f.fact.contains("Secret Technique dealt 324055") && f.tip.is_empty())
    );
}

#[test]
fn f3_kick_timing_requires_a_free_window() {
    for cc in [0, 408, 118699, 118, 33786, 15487] {
        let mut log = arena([(254, ""), (260, ""), (260, ""), (260, "")]);
        if cc != 0 {
            log += &aura(24, 0, cc);
        }
        log += &line(
            25,
            "SPELL_CAST_START,Player-1,nil,0,0,Player-0,nil,0x511,0,5782,\"Fear\",32",
        );
        log += &line(
            27,
            "SPELL_CAST_SUCCESS,Player-1,nil,0,0,Player-0,nil,0x511,0,5782,\"Fear\",32",
        );
        if cc != 0 {
            log += &at_ms(
                27010,
                &format!(
                    "SPELL_AURA_REMOVED,Player-1,nil,0,0,Player-0,nil,0x511,0,{cc},\"Effect\",1,DEBUFF"
                ),
            );
        }
        log += &at_ms(
            27050,
            "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-1,nil,0,0,147362,\"Counter Shot\",1",
        );
        log += &line(30, "ARENA_MATCH_END,0,30,0,0");
        let f = Fixture::new(&format!("kick-cc-{cc}"));
        fs::write(f.file(), log).unwrap();
        let report = f.report();
        let finding = report.matches[0]
            .findings
            .iter()
            .find(|f| f.fact.contains("late by 50 ms"))
            .unwrap();
        assert_eq!(finding.tip.is_empty(), cc != 0);
    }
}

#[test]
fn death_r6_coverage_matches_review_and_catalog() {
    // The research folder is absent when the crate ships on its own.
    let research = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../research");
    if !research.is_dir() {
        return;
    }
    let coverage = fs::read_to_string(research.join("RULE-COVERAGE.md")).unwrap();
    let table: serde_json::Value = serde_json::from_str(include_str!("../death-v1.json")).unwrap();
    assert!(coverage.contains(&format!("Engine rule version {RULE_VERSION}")));
    assert!(coverage.contains(&format!(
        "Death findings require build `{}`",
        table["build"].as_str().unwrap()
    )));
    for n in 1..=7 {
        assert!(coverage.contains(&format!("**C{n}.**")));
    }
    for n in 1..=14 {
        let prefix = format!("| X{n} |");
        let row = coverage
            .lines()
            .find(|line| line.starts_with(&prefix))
            .unwrap();
        assert_eq!(row.contains("| Kept"), matches!(n, 1..=5 | 10));
    }
    for id in [410358, 471195, 228049] {
        assert!(coverage.contains(&id.to_string()));
        assert!(table["spells"].as_array().unwrap().iter().any(|s| {
            s["id"] == id
                || s["shared"]
                    .as_array()
                    .is_some_and(|ids| ids.iter().any(|v| v == id))
        }));
    }
}

#[test]
fn death_f1_hunter_still_casting_in_a_one_on_one() {
    let log = arena([(260, ""), (254, ""), (260, ""), (260, "")])
        + &died(3, 2)
        + &died(5, 3)
        + &hit(10, 1, 1)
        + &line(
            11,
            "SPELL_CAST_START,Player-1,nil,0,0,Player-0,nil,0,0,19434,Aimed Shot,1",
        )
        + &hit(12, 1, 1)
        + &died(12, 1);
    let r = review_log("last-hunter", log);
    assert!(
        r.death_findings.iter().any(|f| f.actor.side == Side::Enemy
            && f.rule == DeathRule::D1
            && f.spell_id == 186265)
    );
}

#[test]
fn parses_all_six_pvp_modes_and_skirmish() {
    let f = Fixture::new("all-six-modes");
    let cases = [
        ("2v2", "2v2"),
        ("3v3", "3v3"),
        ("Rated Solo Shuffle", "Shuffle"),
        ("Rated Battleground", "RBG"),
        ("Battleground Blitz", "Blitz"),
        ("Unrated Battleground", "Unrated BG"),
        ("Skirmish", "Skirmish"),
    ];
    let mut log = line(0, HEADER);
    for (idx, (raw_label, _)) in cases.iter().enumerate() {
        let t = (idx as u32) * 120 + 10;
        log += &roster(t, raw_label);
        log += &line(t + 30, "ARENA_MATCH_END,0,30,1800,1790");
    }
    fs::write(f.file(), log).unwrap();
    let report = f.report();
    let brackets: Vec<&str> = report.matches.iter().map(|m| m.bracket.as_str()).collect();
    for (_, expected) in cases {
        assert!(
            brackets.contains(&expected),
            "missing bracket {expected} in {brackets:?}"
        );
    }
    assert_eq!(report.matches.len(), cases.len());
}

#[test]
fn wave1_fear_usability_barkskin_dispersion_vs_blur() {
    // Barkskin (Druid 105) is usable during Fear (118699).
    let druid =
        arena([(105, ""), (267, ""), (260, ""), (260, "")]) + &aura(6, 0, 118699) + &kill(0, 4);
    let r_druid = review_log("fear-barkskin", druid);
    assert!(
        r_druid
            .death_findings
            .iter()
            .any(|d| d.spell_id == 22812 && d.rule == DeathRule::D2),
        "Barkskin must be flagged during Fear: {:?}",
        r_druid.death_findings
    );

    // Dispersion (Shadow Priest 258) is usable during Fear (118699).
    let priest =
        arena([(258, ""), (267, ""), (260, ""), (260, "")]) + &aura(6, 0, 118699) + &kill(0, 4);
    let r_priest = review_log("fear-dispersion", priest);
    assert!(
        r_priest
            .death_findings
            .iter()
            .any(|d| d.spell_id == 47585 && d.rule == DeathRule::D2),
        "Dispersion must be flagged during Fear: {:?}",
        r_priest.death_findings
    );

    // Blur (Havoc DH 577) is NOT usable during Fear (118699).
    let dh =
        arena([(577, ""), (267, ""), (260, ""), (260, "")]) + &aura(6, 0, 118699) + &kill(0, 4);
    let r_dh = review_log("fear-blur", dh);
    assert!(
        r_dh.death_findings.iter().all(|d| d.spell_id != 198589),
        "Blur must remain blocked during Fear: {:?}",
        r_dh.death_findings
    );

    // Sleep Walk (360806) and Song of Chi-Ji (198909) are fail-closed for Dispersion (47585).
    for (tag, cc_id) in [("sleep-walk", 360806u32), ("song-chiji", 198909)] {
        let log =
            arena([(258, ""), (1468, ""), (260, ""), (260, "")]) + &aura(6, 0, cc_id) + &kill(0, 4);
        let r = review_log(&format!("dispersion-{tag}"), log);
        assert!(
            r.death_findings.iter().all(|d| d.spell_id != 47585),
            "Dispersion must fail closed during {tag} ({cc_id}): {:?}",
            r.death_findings
        );
    }
}

#[test]
fn wave1_pvp_reduction_multipliers_gate_overkill() {
    // 200 total incoming damage in 3 s, 55 overkill:
    // - Survival of the Fittest at 25% -> 200 * 25 = 5000 <= 5500 (suppressed; old 30% would be 6000 > 5500).
    let hit_ok = |t: u32, dmg: u64, ok: i64| {
        line(
            t,
            &format!(
                "SPELL_DAMAGE,Player-1,nil,0,0,Player-0,nil,0,0,123,\"Hit\",4,{dmg},{dmg},{ok},4"
            ),
        )
    };
    let hunter = arena([(254, "(1,126488,1)"), (260, ""), (260, ""), (260, "")])
        + &cast(2, 0, 186265)
        + &hit_ok(8, 100, -1)
        + &hit_ok(10, 100, 55)
        + &died(10, 0);
    let r_hunter = review_log("pvp-sotf-25", hunter);
    assert!(
        r_hunter.death_findings.iter().all(|d| d.spell_id != 264735),
        "25% PvP SotF must be suppressed when 200*25 <= 55*100"
    );

    // Divine Protection at 35% -> 200 * 35 = 7000 > 5500 (fires; old 20% would be 4000 <= 5500).
    let pala = arena([(70, ""), (260, ""), (260, ""), (260, "")])
        + &cast(2, 0, 642)
        + &hit_ok(8, 100, -1)
        + &hit_ok(10, 100, 55)
        + &died(10, 0);
    let r_pala = review_log("pvp-dp-35", pala);
    assert!(
        r_pala.death_findings.iter().any(|d| d.spell_id == 498),
        "35% PvP Divine Protection must fire when 200*35 > 55*100"
    );
}
