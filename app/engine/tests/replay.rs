use engine::replay::{
    Readiness, ReplayError, RoundSnapshot, Verb, extract_match_slice, quick_check_match_slice,
};
use engine::{Cooldown, Outcome};
use std::{
    fs,
    io::Cursor,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("nem-replay-{tag}-{}-{seq}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn line(ms: u32, body: &str) -> String {
    let secs = ms / 1000;
    let rem_ms = ms % 1000;
    let h = 1 + secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    format!("12/1/2026 {h:02}:{m:02}:{s:02}.{rem_ms:03}-8  {body}\r\n")
}

fn sec_line(sec: u32, body: &str) -> String {
    line(sec * 1000, body)
}

fn cast(ms: u32, kind: &str, src: u32, id: u32, hp: u32) -> String {
    let flags = if src == 0 { "0x511" } else { "0x548" };
    line(
        ms,
        &format!(
            "{kind},Player-{src},\"P{src}\",{flags},0,Player-{src},\"P{src}\",{flags},0,{id},\"S{id}\",0x1,Player-{src},0,{hp},100,0,0,0,0,0,0,0,0,0,0,0,0,0,0"
        ),
    )
}

fn shuffle_round_start(sec: u32, round_idx: usize) -> String {
    let allies = [[1, 2], [1, 3], [2, 4], [3, 5], [4, 5], [1, 5]][round_idx % 6];
    let mut s = sec_line(sec, "ARENA_MATCH_START,1505,42,Rated Solo Shuffle,1");
    for (i, spec) in [254, 260, 264, 264, 103, 267].iter().enumerate() {
        let team = u8::from(i != 0 && !allies.contains(&i));
        s += &sec_line(
            sec,
            &format!(
                "COMBATANT_INFO,Player-{i},{team},{}{spec},[],(),[]",
                "0,".repeat(22)
            ),
        );
    }
    s += &sec_line(
        sec + 1,
        "SPELL_CAST_SUCCESS,Player-0,\"P0\",0x511,0,0000,nil,0,0,1,\"x\",1",
    );
    s
}

fn shuffle_death(sec: u32, round_idx: usize, win: bool) -> String {
    let allies = [[1, 2], [1, 3], [2, 4], [3, 5], [4, 5], [1, 5]][round_idx % 6];
    let who = if win {
        (1..6).find(|i| !allies.contains(i)).unwrap()
    } else {
        0
    };
    let flags = if who == 0 { "0x511" } else { "0x548" };
    sec_line(
        sec,
        &format!("UNIT_DIED,0,nil,0,0,Player-{who},\"P{who}\",{flags},0,0"),
    )
}

#[test]
fn snapshot_health_control_casts_and_cooldowns_at_a_moment() {
    let mut log = line(0, "ARENA_MATCH_START,1505,42,3v3,1");
    for (i, spec) in [(0, 254), (1, 267)] {
        log += &line(
            0,
            &format!("COMBATANT_INFO,Player-{i},{i},{}{spec},[]", "0,".repeat(22)),
        );
    }
    log += &cast(1000, "SPELL_CAST_SUCCESS", 0, 147362, 90);
    log += &cast(5000, "SPELL_CAST_START", 1, 116858, 40);
    log += &line(
        6000,
        "SPELL_AURA_APPLIED,Player-1,\"P1\",0x548,0,Player-0,\"P0\",0x511,0,118699,\"Fear\",0x20,DEBUFF",
    );
    log += &line(
        9000,
        "SPELL_AURA_REMOVED,Player-1,\"P1\",0x548,0,Player-0,\"P0\",0x511,0,118699,\"Fear\",0x20,DEBUFF",
    );
    let snap = RoundSnapshot::from_reader(Cursor::new(log.as_bytes())).unwrap();
    let units = snap.units(7000);
    assert_eq!(units.len(), 2);
    assert!(units[0].you && units[0].spec.name == "Marksmanship");
    assert_eq!(units[0].health, Some(0.9));
    assert_eq!(units[0].aura, Some(("Fear".into(), Some(2000), false)));
    assert_eq!((units[1].ally, units[1].health), (false, Some(0.4)));
    let (rows, total) = snap.casts_around(6000, 8, None, None);
    assert_eq!(total, 2);
    let verbs: Vec<Verb> = rows.iter().map(|r| r.verb).collect();
    assert_eq!(verbs, [Verb::Started, Verb::Landed]);
    assert_eq!(rows[0].offset, -1000);
    assert_eq!(
        snap.readiness(7000, 147362, 24000, 1),
        Readiness::Wait(18000)
    );
    assert_eq!(snap.readiness(26000, 147362, 24000, 1), Readiness::Ready);
    assert_eq!(snap.readiness(7000, 147362, 24000, 2), Readiness::Ready);
    assert_eq!(snap.owner_hp_curve(), Some(&[(1000u32, 0.9f32)][..]));
    assert!(RoundSnapshot::default().owner_hp_curve().is_none());
}

#[test]
fn casts_around_pins_causal_enemy_cast_and_owner_kick_at_tight_row_limits() {
    let mut log = line(0, "ARENA_MATCH_START,1505,42,3v3,1");
    for (i, spec) in [(0, 254), (1, 267)] {
        log += &line(
            0,
            &format!("COMBATANT_INFO,Player-{i},{i},{}{spec},[]", "0,".repeat(22)),
        );
    }
    let named = |ms: u32, kind: &str, src: u32, id: u32, spell: &str| {
        let flags = if src == 0 { "0x511" } else { "0x548" };
        line(
            ms,
            &format!(
                "{kind},Player-{src},\"P{src}\",{flags},0,Player-{src},\"P{src}\",{flags},0,{id},\"{spell}\",0x1,Player-{src},0,90,100,0,0,0,0,0,0,0,0,0,0,0,0,0,0"
            ),
        )
    };
    log += &named(8870, "SPELL_CAST_SUCCESS", 0, 19434, "Aimed Shot");
    log += &named(8875, "SPELL_CAST_SUCCESS", 0, 185358, "Arcane Shot");
    log += &named(
        9750,
        "SPELL_CAST_SUCCESS",
        0,
        264735,
        "Survival of the Fittest",
    );
    log += &named(7500, "SPELL_CAST_START", 1, 116858, "Chaos Bolt");
    log += &named(9937, "SPELL_CAST_SUCCESS", 1, 116858, "Chaos Bolt");
    log += &named(10000, "SPELL_CAST_SUCCESS", 0, 147362, "Counter Shot");
    log += &line(
        10300,
        "SPELL_AURA_APPLIED,Player-1,\"P1\",0x548,0,Player-0,\"P0\",0x511,0,118699,\"Fear\",0x20,DEBUFF",
    );
    log += &line(
        12060,
        "SPELL_AURA_APPLIED,Player-1,\"P1\",0x548,0,Player-0,\"P0\",0x511,0,5211,\"Mighty Bash\",0x20,DEBUFF",
    );

    let snap = RoundSnapshot::from_reader(Cursor::new(log.as_bytes())).unwrap();
    let focus_text = "Counter Shot hit 63 ms after Chaos Bolt finished, giving Precognition.";

    let (rows2, total) = snap.casts_around(10000, 2, Some("Counter Shot"), Some(focus_text));
    assert_eq!(total, 8);
    let spells2: Vec<&str> = rows2.iter().map(|r| r.spell.as_str()).collect();
    assert_eq!(spells2, ["Chaos Bolt", "Counter Shot"]);

    let (rows6, _) = snap.casts_around(10000, 6, Some("Counter Shot"), Some(focus_text));
    let spells6: Vec<&str> = rows6.iter().map(|r| r.spell.as_str()).collect();
    assert!(spells6.contains(&"Chaos Bolt"), "{spells6:?}");
    assert!(spells6.contains(&"Counter Shot"), "{spells6:?}");
}

#[test]
fn mirror_specs_owner_target_and_immunity_flag_are_distinguished() {
    let mut log = line(0, "ARENA_MATCH_START,1505,42,3v3,1");
    for (i, team, spec) in [(0, 0, 254), (1, 0, 264), (2, 1, 264), (3, 1, 267)] {
        log += &line(
            0,
            &format!(
                "COMBATANT_INFO,Player-{i},{team},{}{spec},[]",
                "0,".repeat(22)
            ),
        );
    }
    log += &line(
        5000,
        "SPELL_AURA_APPLIED,Player-2,\"P2\",0x548,0,Player-1,\"P1\",0x512,0,305485,\"Lightning Lasso\",0x8,DEBUFF",
    );
    log += &line(
        5100,
        "SPELL_AURA_APPLIED,Player-3,\"P3\",0x548,0,Player-0,\"P0\",0x511,0,118699,\"Fear\",0x20,DEBUFF",
    );
    log += &line(
        5200,
        "SPELL_AURA_APPLIED,Player-3,\"P3\",0x548,0,Player-3,\"P3\",0x548,0,377362,\"Precognition\",0x1,BUFF",
    );
    let snap = RoundSnapshot::from_reader(Cursor::new(log.as_bytes())).unwrap();
    let (rows, _) = snap.casts_around(5100, 10, None, None);
    let lasso = rows.iter().find(|r| r.spell == "Lightning Lasso").unwrap();
    assert!(!lasso.ally && lasso.mirror);
    assert!(matches!(lasso.target, Some((_, true, false))));

    let fear = rows.iter().find(|r| r.spell == "Fear").unwrap();
    assert!(!fear.ally && !fear.mirror);
    assert!(matches!(fear.target, Some((_, true, true))));

    let units = snap.units(5300);
    let warlock = units.iter().find(|u| u.spec.id == 267).unwrap();
    assert_eq!(
        warlock.aura,
        Some(("Precognition".into(), None, true)),
        "Precognition must be flagged as immunity, not CC"
    );
}

#[test]
fn malformed_clock_and_extreme_cooldowns_do_not_panic() {
    let mut log = line(0, "ARENA_MATCH_START,1505,42,3v3,1");
    log += "12/1/2026 9999999:00:00.000-8  COMBATANT_INFO,Player-0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,254,[]\r\n";
    log += "12/1/2026 99:99:99.999-8  SPELL_CAST_SUCCESS,Player-0,\"P0\",0x511,0,Player-0,\"P0\",0x511,0,147362,\"Counter Shot\",0x1\r\n";
    log += &line(
        0,
        "COMBATANT_INFO,Player-0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,254,[]",
    );
    log += &cast(1000, "SPELL_CAST_SUCCESS", 0, 147362, 90);
    let snap = RoundSnapshot::from_reader(Cursor::new(log.as_bytes())).unwrap();
    assert!(!snap.is_empty());
    assert_eq!(snap.readiness(2000, 147362, 0, 1), Readiness::Ready);
    assert_eq!(
        snap.readiness(2000, 147362, u32::MAX, 1),
        Readiness::Wait(u32::MAX - 2000)
    );
}

#[test]
fn readiness_handles_persisted_cast_times_aliases_pet_casts_and_legacy_rows() {
    let mut log = line(0, "ARENA_MATCH_START,1505,42,3v3,1");
    log += &line(
        0,
        &format!("COMBATANT_INFO,Player-0,0,{}265,[]", "0,".repeat(22)),
    );
    log += &line(
        0,
        &format!("COMBATANT_INFO,Player-1,1,{}257,[]", "0,".repeat(22)),
    );
    log += &cast(500, "SPELL_CAST_SUCCESS", 0, 172, 100);
    log += &line(
        1000,
        "SPELL_SUMMON,Player-0,\"P0\",0x511,0,Pet-0-Felhunter,\"Felhunter\",0x1111,0,691,\"Summon Felhunter\",0x20",
    );
    log += &line(
        4000,
        "SPELL_CAST_SUCCESS,Pet-0-Felhunter,\"Felhunter\",0x1111,0,Player-1,\"P1\",0x548,0,19647,\"Spell Lock\",0x20",
    );
    log += &line(
        4050,
        "SPELL_CAST_SUCCESS,Player-0,\"P0\",0x511,0,Player-1,\"P1\",0x548,0,119910,\"Spell Lock\",0x20",
    );
    let snap = RoundSnapshot::from_reader(Cursor::new(log.as_bytes())).unwrap();

    let cd_new = Cooldown {
        id: 19647,
        spell: "Spell Lock".into(),
        uses: 1,
        cd_ms: 24_000,
        charges: 1,
        cast_times: vec![4000],
        ..Default::default()
    };
    assert_eq!(
        snap.cooldown_readiness(10_000, &cd_new),
        Readiness::Wait(18_000)
    );
    assert_eq!(snap.cooldown_readiness(28_000, &cd_new), Readiness::Ready);

    let cd_legacy = Cooldown {
        id: 19647,
        spell: "Spell Lock".into(),
        uses: 1,
        cd_ms: 24_000,
        charges: 2,
        cast_times: vec![],
        ..Default::default()
    };
    assert_eq!(
        snap.cooldown_readiness(10_000, &cd_legacy),
        Readiness::Ready
    );
    let cd_legacy_1chg = Cooldown {
        charges: 1,
        ..cd_legacy
    };
    assert_eq!(
        snap.cooldown_readiness(10_000, &cd_legacy_1chg),
        Readiness::Wait(18_000)
    );

    let mut alias_log = line(0, "ARENA_MATCH_START,1505,42,3v3,1");
    alias_log += &line(
        0,
        &format!("COMBATANT_INFO,Player-0,0,{}265,[]", "0,".repeat(22)),
    );
    alias_log += &cast(5000, "SPELL_CAST_SUCCESS", 0, 119910, 100);
    let snap_alias = RoundSnapshot::from_reader(Cursor::new(alias_log.as_bytes())).unwrap();
    assert_eq!(
        snap_alias.readiness(10_000, 19647, 24_000, 1),
        Readiness::Wait(19_000)
    );
}

#[test]
fn open_round_snapshot_from_disk_and_missing_file_error() {
    let dir = temp_dir("open-disk");
    let log_path = dir.join("WoWCombatLog.txt");
    let raw = sec_line(
        0,
        "COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7",
    ) + &shuffle_round_start(100, 0)
        + &shuffle_death(160, 0, true)
        + &sec_line(170, "ARENA_MATCH_END,0,60,0,0");
    fs::write(&log_path, raw).unwrap();
    let report = engine::import(&log_path, dir.join("coach.sqlite")).unwrap();
    let round = &report.matches[0].rounds[0];

    let snap = RoundSnapshot::open(round).expect("open valid snapshot");
    assert!(!snap.is_empty());
    assert_eq!(snap.units(10_000).len(), 6);

    fs::remove_file(&log_path).unwrap();
    let err = RoundSnapshot::open(round).expect_err("missing log must error");
    assert!(matches!(err, ReplayError::MissingSnapshot { .. }));
    assert!(err.to_string().contains("deleted, moved or replaced"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn extract_match_slice_isolates_shuffle_and_2v2_and_excludes_intervening_gap() {
    let dir = temp_dir("slice");
    let logs = dir.join("Logs");
    fs::create_dir_all(&logs).unwrap();

    let header = sec_line(
        0,
        "COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7",
    );
    let round1 = shuffle_round_start(100, 0) + &shuffle_death(160, 0, true);
    let intervening = sec_line(170, "ARENA_MATCH_START,1505,42,UnknownBracket,1")
        + &sec_line(
            175,
            "SPELL_CAST_SUCCESS,Player-99-99,\"InterveningMarker\",0x511,0x0,0000000000000000,nil,0x80000000,0x80000000,19434,\"SecretSpell\",0x1",
        )
        + &sec_line(180, "ARENA_MATCH_END,0,10,0,0");
    let round2 = shuffle_round_start(200, 1)
        + &shuffle_death(260, 1, false)
        + &sec_line(270, "ARENA_MATCH_END,0,170,0,0");
    let match_after = sec_line(3000, "ARENA_MATCH_START,1505,42,2v2,1")
        + &sec_line(
            3005,
            "SPELL_CAST_SUCCESS,Player-9-9,\"AfterPlayer\",0x511,0x0,0000000000000000,nil,0x80000000,0x80000000,19434,\"AfterMarker\",0x1",
        )
        + &sec_line(3050, "ARENA_MATCH_END,1,45,1900,1910");

    let full_log = format!("{header}{round1}{intervening}{round2}{match_after}");
    fs::write(logs.join("WoWCombatLog-test.txt"), &full_log).unwrap();

    let report = engine::import(&logs, dir.join("coach.sqlite")).unwrap();
    assert_eq!(report.matches.len(), 2);

    let shuffle = report
        .matches
        .iter()
        .find(|m| m.bracket == "Shuffle")
        .unwrap();
    assert!(quick_check_match_slice(shuffle));
    let extracted_shf = String::from_utf8(extract_match_slice(shuffle).unwrap()).unwrap();
    let shf_header = sec_line(
        100,
        "COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7",
    );
    assert_eq!(extracted_shf, format!("{shf_header}{round1}{round2}"));
    assert!(!extracted_shf.contains("InterveningMarker"));
    assert!(!extracted_shf.contains("AfterMarker"));

    let m2v2 = report.matches.iter().find(|m| m.bracket == "2v2").unwrap();
    assert!(quick_check_match_slice(m2v2));
    let extracted_2v2 = String::from_utf8(extract_match_slice(m2v2).unwrap()).unwrap();
    let v2_header = sec_line(
        3000,
        "COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7",
    );
    assert_eq!(extracted_2v2, format!("{v2_header}{match_after}"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn slice_validation_rejects_mutated_ends_malformed_shuffle_and_flipped_2v2_winner() {
    let dir = temp_dir("validation");
    let logs = dir.join("Logs");
    fs::create_dir_all(&logs).unwrap();
    let log_path = logs.join("WoWCombatLog-val.txt");

    let header = sec_line(
        0,
        "COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7",
    );

    // 1. Equal-length malformed Shuffle end payloads.
    let round1 = shuffle_round_start(40, 0) + &shuffle_death(100, 0, true);
    let round2_body = shuffle_round_start(200, 1) + &shuffle_death(260, 1, false);
    let orig_end = sec_line(270, "ARENA_MATCH_END,0,170,0,0");
    let original = format!("{header}{round1}{round2_body}{orig_end}");
    fs::write(&log_path, &original).unwrap();

    let report = engine::import(&logs, dir.join("coach-shf.sqlite")).unwrap();
    let shuffle = &report.matches[0];
    assert!(quick_check_match_slice(shuffle));
    assert!(extract_match_slice(shuffle).is_ok());

    for bad in [
        "ARENA_MATCH_END,,,,,,,,,,",
        "ARENA_MATCH_END, ,170,0,0",
        "ARENA_MATCH_END,9,170,0,0",
        "ARENA_MATCH_END,0,005,0,0",
        "ARENA_MATCH_END,0,170,0,x",
        "ARENA_MATCH_END,0,17,0,0,",
    ] {
        let mutated_end = sec_line(270, bad);
        assert_eq!(mutated_end.len(), orig_end.len());
        fs::write(
            &log_path,
            format!("{header}{round1}{round2_body}{mutated_end}"),
        )
        .unwrap();
        assert!(!quick_check_match_slice(shuffle), "should reject {bad}");
        let err = extract_match_slice(shuffle).expect_err("extract should reject mutated end");
        assert!(
            matches!(err, ReplayError::ValidationMismatch { .. }),
            "expected ValidationMismatch for {bad}, got {err:?}"
        );
        assert!(
            !err.to_string().contains("moved or deleted"),
            "non-missing validation error must not claim moved or deleted: {err}"
        );
    }

    // 2. Truncated mid-line (no trailing newline).
    let mut truncated = original.clone();
    truncated.pop();
    truncated.push('X');
    fs::write(&log_path, &truncated).unwrap();
    assert!(!quick_check_match_slice(shuffle));
    assert!(matches!(
        extract_match_slice(shuffle),
        Err(ReplayError::ValidationMismatch { .. })
    ));

    // 3. Equal-length flipped 2v2 winner & swapped MMR rejected; genuine wins/losses accepted.
    let mk_2v2 = |t: u32, own_team: u8, winner: u8, mmr0: u32, mmr1: u32| -> String {
        let mut s = sec_line(t, "ARENA_MATCH_START,1505,42,2v2,1");
        for i in 0..4u8 {
            let team = if i < 2 { own_team } else { 1 - own_team };
            let spec = if i == 0 { 254 } else { 260 };
            s += &sec_line(
                t,
                &format!(
                    "COMBATANT_INFO,Player-{i},{team},{}{spec},[],(),[]",
                    "0,".repeat(22)
                ),
            );
        }
        s += &sec_line(
            t + 1,
            "SPELL_CAST_SUCCESS,Player-0,\"Self\",0x511,0,Player-2,\"Foe\",0x548,0,19434,\"Aimed Shot\",1",
        );
        s += &sec_line(
            t + 10,
            &format!("ARENA_MATCH_END,{winner},10,{mmr0},{mmr1}"),
        );
        s
    };

    let win_log = format!("{header}{}", mk_2v2(10, 0, 0, 1800, 1810));
    fs::write(&log_path, &win_log).unwrap();
    let rep_2v2 = engine::import(&logs, dir.join("coach-2v2.sqlite")).unwrap();
    let m = &rep_2v2.matches[0];
    assert_eq!(m.result, Outcome::Win);
    assert!(extract_match_slice(m).is_ok());

    let flipped = win_log.replace(
        "ARENA_MATCH_END,0,10,1800,1810",
        "ARENA_MATCH_END,1,10,1800,1810",
    );
    fs::write(&log_path, &flipped).unwrap();
    assert!(matches!(
        extract_match_slice(m),
        Err(ReplayError::ValidationMismatch { .. })
    ));

    let swapped_mmr = win_log.replace(
        "ARENA_MATCH_END,0,10,1800,1810",
        "ARENA_MATCH_END,0,10,1810,1800",
    );
    fs::write(&log_path, &swapped_mmr).unwrap();
    assert!(matches!(
        extract_match_slice(m),
        Err(ReplayError::ValidationMismatch { .. })
    ));

    let multi_log = format!(
        "{header}{}{}{}{}",
        mk_2v2(10, 0, 0, 1800, 1810),
        mk_2v2(100, 0, 1, 1805, 1815),
        mk_2v2(200, 1, 1, 1820, 1830),
        mk_2v2(300, 1, 0, 1825, 1835).replace(",2v2,1", ",3v3,1"),
    );
    fs::write(&log_path, &multi_log).unwrap();
    let multi_rep = engine::import(&logs, dir.join("coach-multi.sqlite")).unwrap();
    assert_eq!(multi_rep.matches.len(), 4);
    for m in &multi_rep.matches {
        assert!(quick_check_match_slice(m));
        assert!(extract_match_slice(m).is_ok());
    }

    fs::remove_file(&log_path).unwrap();
    assert!(!quick_check_match_slice(&multi_rep.matches[0]));
    assert!(matches!(
        extract_match_slice(&multi_rep.matches[0]),
        Err(ReplayError::FileNotFound { .. })
    ));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn f3_f4_archive_fallback_shuffle_1s_skew_and_build_header_roundtrip() {
    let dir = temp_dir("f3-f4");
    let logs = dir.join("Logs");
    fs::create_dir_all(&logs).unwrap();
    let log_path = logs.join("WoWCombatLog-2026.txt");

    // Shuffle round lasting 60,000 ms whose server ARENA_MATCH_END reports duration_sec = 59 (1 s skew!).
    let header = sec_line(
        0,
        "COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7",
    );
    let round1 = shuffle_round_start(100, 0)
        + &shuffle_death(160, 0, true)
        + &sec_line(161, "ARENA_MATCH_END,0,59,0,0");
    fs::write(&log_path, format!("{header}{round1}")).unwrap();

    let report = engine::import(&logs, dir.join("coach.sqlite")).unwrap();
    assert_eq!(report.matches.len(), 1);
    let shuffle = &report.matches[0];
    assert_eq!(shuffle.rounds[0].duration_ms, 60_000);
    assert!(shuffle.rounds[0].has_end);

    // 1. 1-second server/client skew succeeds in both quick_check and extract_match_slice!
    assert!(
        quick_check_match_slice(shuffle),
        "Shuffle 1 s duration_sec skew must pass quick_check"
    );
    let extracted = extract_match_slice(shuffle).expect("Shuffle 1 s skew must extract cleanly");

    // 2. Rename original log to sibling `Archive-WoWCombatLog-2026.txt` -> fallback resolves seamlessly!
    let archived_path = logs.join("Archive-WoWCombatLog-2026.txt");
    fs::rename(&log_path, &archived_path).unwrap();
    assert!(
        quick_check_match_slice(shuffle),
        "Archive-<filename> fallback must pass quick_check"
    );
    let extracted_archived =
        extract_match_slice(shuffle).expect("Archive-<filename> fallback must extract cleanly");
    assert_eq!(extracted_archived, extracted);

    // 3. F4 round-trip: re-importing extracted slice preserves verified build with zero UnsupportedBuild warnings!
    let reimport_dir = dir.join("Reimport");
    fs::create_dir_all(&reimport_dir).unwrap();
    fs::write(reimport_dir.join("WoWCombatLog-exported.txt"), &extracted).unwrap();
    let reimported = engine::import(&reimport_dir, dir.join("reimport.sqlite")).unwrap();
    assert_eq!(reimported.matches.len(), 1);
    assert!(engine::is_verified_build(
        &reimported.matches[0].rounds[0].replay.build
    ));
    assert!(
        reimported
            .typed_warnings
            .iter()
            .all(|w| !matches!(w, engine::ReportWarning::UnsupportedBuild { .. })),
        "re-imported slice must have zero UnsupportedBuild warnings: {:?}",
        reimported.typed_warnings
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn f6_tail_jitter_100ms_boundary_and_logs_dir_fallback_search() {
    use engine::replay::{extract_match_slice_with_logs, quick_check_match_slice_with_logs};

    let dir = temp_dir("f6-jitter-logsdir");
    let orig_logs = dir.join("OriginalLogs");
    let moved_logs = dir.join("MovedLogs");
    fs::create_dir_all(&orig_logs).unwrap();
    fs::create_dir_all(&moved_logs).unwrap();

    let header = sec_line(
        0,
        "COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7",
    );
    // Incomplete 2v2 round lasting 10_000 ms (no ARENA_MATCH_END): final line at 10.000 s.
    let mut incomplete_2v2 = sec_line(10, "ARENA_MATCH_START,1505,42,2v2,1");
    for i in 0..4u8 {
        let team = if i < 2 { 0 } else { 1 };
        let spec = if i == 0 { 254 } else { 260 };
        incomplete_2v2 += &sec_line(
            10,
            &format!(
                "COMBATANT_INFO,Player-{i},{team},{}{spec},[],(0),[]",
                "0,".repeat(22)
            ),
        );
    }
    // Mid-round line at +10.000 s sets r.duration_ms = 10_000, followed by a tail line whose
    // timestamp we mutate to test exact 100 ms vs 101 ms jitter tolerance.
    incomplete_2v2 += &sec_line(
        20,
        "SPELL_CAST_SUCCESS,Player-0,\"Self\",0x511,0,Player-2,\"Foe\",0x548,0,19434,\"Aimed Shot\",1",
    );
    let tail_line = |ms_str: &str| {
        format!(
            "12/1/2026 01:00:{ms_str}-8  SPELL_CAST_SUCCESS,Player-0,\"Self\",0x511,0,Player-2,\"Foe\",0x548,0,19434,\"Aimed Shot\",1\r\n"
        )
    };
    let orig_path = orig_logs.join("WoWCombatLog-orig.txt");
    let orig_content = format!("{header}{incomplete_2v2}{}", tail_line("20.000"));
    fs::write(&orig_path, &orig_content).unwrap();

    let report = engine::import(&orig_logs, dir.join("coach.sqlite")).unwrap();
    assert_eq!(report.matches.len(), 1);
    let m = &report.matches[0];
    assert_eq!(m.rounds[0].duration_ms, 10_000);
    assert!(!m.rounds[0].has_end);

    // 1. F6 #6: Tail jitter == 100 ms (19.900 s vs 20.000 s) PASSES; 101 ms (19.899 s) REJECTED.
    let jitter_100 = format!("{header}{incomplete_2v2}{}", tail_line("19.900"));
    assert_eq!(jitter_100.len(), orig_content.len());
    fs::write(&orig_path, &jitter_100).unwrap();
    assert!(
        quick_check_match_slice(m),
        "100 ms tail jitter must pass quick_check"
    );
    assert!(
        extract_match_slice(m).is_ok(),
        "100 ms tail jitter must pass extract_match_slice"
    );

    let jitter_101 = format!("{header}{incomplete_2v2}{}", tail_line("19.899"));
    assert_eq!(jitter_101.len(), orig_content.len());
    fs::write(&orig_path, &jitter_101).unwrap();
    assert!(
        !quick_check_match_slice(m),
        "101 ms tail jitter must fail quick_check"
    );
    assert!(
        matches!(
            extract_match_slice(m),
            Err(ReplayError::ValidationMismatch { .. })
        ),
        "101 ms tail jitter must return ValidationMismatch"
    );

    // 2. F6 #7: Move log into a separate `logs_dir` under a different filename AND shifted byte offsets.
    //    Restore valid content first, move it, and delete original.
    let prefix_padding = sec_line(
        1,
        "SPELL_CAST_SUCCESS,Player-99,\"Noise\",0x511,0,0000000000000000,nil,0x80000000,0x80000000,99,\"Pad\",1",
    );
    let moved_path = moved_logs.join("WoWCombatLog-relocated.txt");
    fs::write(&moved_path, format!("{prefix_padding}{orig_content}")).unwrap();
    fs::remove_file(&orig_path).unwrap();

    // Without logs_dir, original path is gone and parent directory is empty -> FileNotFound.
    assert!(!quick_check_match_slice(m));
    assert!(matches!(
        extract_match_slice(m),
        Err(ReplayError::FileNotFound { .. })
    ));

    // With logs_dir pointing at MovedLogs, fallback scan locates the relocated log even with shifted offsets!
    assert!(
        quick_check_match_slice_with_logs(m, Some(&moved_logs)),
        "logs_dir fallback must find moved log in configured logs_dir"
    );
    let extracted = extract_match_slice_with_logs(m, Some(&moved_logs))
        .expect("logs_dir fallback must extract relocated round");
    let extracted_str = String::from_utf8(extracted).unwrap();
    assert!(extracted_str.contains("BUILD_VERSION,12.1.7"));
    assert!(extracted_str.contains("ARENA_MATCH_START,1505,42,2v2,1"));
    assert!(!extracted_str.contains("Noise"));

    let _ = fs::remove_dir_all(&dir);
}
