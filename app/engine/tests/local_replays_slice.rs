use engine::{
    Bracket, Match, Round, Spec,
    local_replays::{
        LocalReplay, MAX_SIDECAR_BYTES, ReplayCategory, ReplayIndex, ReplayTimelineSegment,
        RoundReplayCoverage, forward_seek_ms, inverse_map_video_ms, match_replay_for_match,
        round_coverage, scan_dir,
    },
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

fn temp_dir(tag: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "nem_pvp_coach_local_replays_{tag}_{}_{id}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp replay dir");
    dir
}

struct TempDirGuard(PathBuf);
impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write_pair(dir: &Path, stem: &str, json: &str) -> PathBuf {
    let mp4 = dir.join(format!("{stem}.mp4"));
    let sidecar = dir.join(format!("{stem}.json"));
    fs::write(&mp4, b"fake-mp4-header").expect("write mp4");
    fs::write(&sidecar, json).expect("write json");
    mp4
}

fn make_round(date: &str, bracket: Bracket, map_id: u32, duration_ms: u32, spec_id: u32) -> Round {
    Round {
        id: format!("{date}-{map_id}"),
        date: date.to_string(),
        bracket,
        map_id,
        duration_ms,
        own: Spec {
            id: spec_id,
            class: "Priest".into(),
            name: "Discipline".into(),
        },
        ..Round::default()
    }
}

fn make_match(bracket: Bracket, rounds: Vec<Round>, duration_ms: u32, spec_id: u32) -> Match {
    let date = rounds.first().map(|r| r.date.clone()).unwrap_or_default();
    Match {
        id: format!("m-{date}"),
        date,
        bracket,
        own: Spec {
            id: spec_id,
            class: "Priest".into(),
            name: "Discipline".into(),
        },
        duration_ms,
        rounds,
        ..Match::default()
    }
}

fn mugambala_6_rounds() -> Vec<Round> {
    vec![
        make_round(
            "12/14/2026 16:19:45.676-8",
            Bracket::Shuffle,
            1911,
            120_000,
            256,
        ),
        make_round(
            "12/14/2026 16:22:35.013-8",
            Bracket::Shuffle,
            1911,
            110_000,
            256,
        ),
        make_round(
            "12/14/2026 16:25:11.101-8",
            Bracket::Shuffle,
            1911,
            90_000,
            256,
        ),
        make_round(
            "12/14/2026 16:27:13.450-8",
            Bracket::Shuffle,
            1911,
            105_000,
            256,
        ),
        make_round(
            "12/14/2026 16:29:52.450-8",
            Bracket::Shuffle,
            1911,
            95_000,
            256,
        ),
        make_round(
            "12/14/2026 16:32:19.159-8",
            Bracket::Shuffle,
            1911,
            73_000,
            256,
        ),
    ]
}

#[test]
fn gv1_live_mugambala_six_round_solo_shuffle() {
    let dir = TempDirGuard(temp_dir("gv1"));
    write_pair(
        &dir.0,
        "2026-12-14_16-19-45_-_Solo_Shuffle",
        r#"{
            "category": "Solo Shuffle",
            "flavour": "Retail",
            "start": 1797293985000,
            "duration": 830.0,
            "overrun": 3,
            "zoneID": 1911,
            "zoneName": "Mugambala",
            "player": { "_specID": 256 },
            "soloShuffleTimeline": [
                { "round": 1, "timestamp": 0, "result": true },
                { "round": 2, "timestamp": 170, "result": false },
                { "round": 3, "timestamp": 326, "result": true },
                { "round": 4, "timestamp": 448, "result": false },
                { "round": 5, "timestamp": 607, "result": true },
                { "round": 6, "timestamp": 754, "result": true }
            ]
        }"#,
    );

    let index = scan_dir(&dir.0).expect("scan gv1");
    assert_eq!(index.diagnostics.indexed, 1);
    assert_eq!(index.diagnostics.total_skipped(), 0);

    let rounds = mugambala_6_rounds();
    let m = make_match(Bracket::Shuffle, rounds.clone(), 593_000, 256);
    let matched = match_replay_for_match(&index, &m).expect("should match Mugambala shuffle");

    let expected_bases = [676, 170_013, 326_101, 448_450, 607_450, 754_159];
    for (i, expected_base) in expected_bases.into_iter().enumerate() {
        assert_eq!(
            matched.round_coverage[i],
            RoundReplayCoverage::Covered {
                round_base_ms: expected_base
            },
            "round {} coverage mismatch",
            i + 1
        );
    }

    // Forward seek R4 at_ms = 42_000, sync_offset = 0, lead_in = 3 -> 487_450 ms.
    assert_eq!(
        forward_seek_ms(448_450, 42_000, 0, 3, true, matched.replay.duration_s),
        487_450
    );
    // Forward seek R4 at_ms = 42_000, sync_offset = 1_500, lead_in = 3 -> 488_950 ms.
    assert_eq!(
        forward_seek_ms(448_450, 42_000, 1_500, 3, true, matched.replay.duration_s),
        488_950
    );
    // Forward seek R1 at_ms = 1_000, sync_offset = 0, lead_in = 3 -> 0 ms (clamped).
    assert_eq!(
        forward_seek_ms(676, 1_000, 0, 3, true, matched.replay.duration_s),
        0
    );
    // Inverse mapping video_pos_ms = 490_000, sync_offset = 0 -> Some((3, 41_550)).
    assert_eq!(
        inverse_map_video_ms(&matched.replay, &rounds, 490_000, 0),
        Some((3, 41_550))
    );
}

#[test]
fn gv2_single_round_3v3_and_signed_negative_round_base() {
    let dir = TempDirGuard(temp_dir("gv2"));
    // 1797290000000 ms UTC = 2026-12-14 23:13:20.000 UTC = 12/14/2026 15:13:20.000-8
    write_pair(
        &dir.0,
        "2026-12-14_15-13-20_-_3v3",
        r#"{
            "category": "3v3",
            "zoneID": 1505,
            "start": 1797290000000,
            "duration": 123.0,
            "overrun": 3
        }"#,
    );

    let index = scan_dir(&dir.0).expect("scan gv2");
    let r = make_round(
        "12/14/2026 15:13:20.450-8",
        Bracket::Arena3v3,
        1505,
        120_000,
        256,
    );
    let m = make_match(Bracket::Arena3v3, vec![r], 120_000, 256);

    let matched = match_replay_for_match(&index, &m).expect("should match 3v3");
    assert_eq!(
        matched.round_coverage[0],
        RoundReplayCoverage::Covered { round_base_ms: 450 }
    );
    // With lead-in (3 s) -> 27_450 ms.
    assert_eq!(forward_seek_ms(450, 30_000, 0, 3, true, 123.0), 27_450);
    // Direct scrub (apply_lead_in = false) -> 30_450 ms.
    assert_eq!(forward_seek_ms(450, 30_000, 0, 3, false, 123.0), 30_450);

    // Signed negative delta case: sidecar.start = 1797290002000, round start = 1797290000000.
    let late_sidecar = LocalReplay {
        video_path: PathBuf::from("late.mp4"),
        sidecar_path: PathBuf::from("late.json"),
        stem_key: "late".into(),
        category: ReplayCategory::Arena3v3,
        start_ms: 1_797_290_002_000,
        duration_s: 123.0,
        overrun_s: Some(3.0),
        zone_id: Some(1505),
        zone_name: None,
        player_spec_id: None,
        solo_shuffle_timeline: Vec::new(),
    };
    let early_round = make_round(
        "12/14/2026 15:13:20.000-8",
        Bracket::Arena3v3,
        1505,
        120_000,
        256,
    );
    assert_eq!(
        round_coverage(&late_sidecar, &early_round),
        RoundReplayCoverage::Covered {
            round_base_ms: -2_000
        }
    );
    assert_eq!(forward_seek_ms(-2_000, 10_000, 0, 0, true, 123.0), 8_000);
}

#[test]
fn gv3_partial_solo_shuffle_starting_at_round_2() {
    let dir = TempDirGuard(temp_dir("gv3"));
    write_pair(
        &dir.0,
        "2026-12-14_16-19-45_-_Partial_Shuffle",
        r#"{
            "category": "Solo Shuffle",
            "start": 1797293985000,
            "duration": 830.0,
            "overrun": 3,
            "zoneID": 1911,
            "soloShuffleTimeline": [
                { "round": 1, "timestamp": 0.0, "result": true },
                { "round": 2, "timestamp": 170.0, "result": false }
            ]
        }"#,
    );

    let index = scan_dir(&dir.0).expect("scan gv3");
    let rounds = mugambala_6_rounds()[1..].to_vec();
    let m = make_match(Bracket::Shuffle, rounds, 473_000, 256);
    let matched = match_replay_for_match(&index, &m).expect("should match via timeline anchor");
    assert_eq!(matched.anchor_delta_ms, 13);
    assert_eq!(
        matched.round_coverage[0],
        RoundReplayCoverage::Covered {
            round_base_ms: 170_013
        }
    );
}

#[test]
fn gv3b_late_started_solo_shuffle_recording_starts_at_round_2() {
    let dir = TempDirGuard(temp_dir("gv3b"));
    write_pair(
        &dir.0,
        "2026-12-14_16-22-35_-_Late_Shuffle",
        r#"{
            "category": "Solo Shuffle",
            "zoneID": 1911,
            "start": 1797294155000,
            "duration": 660.0,
            "overrun": 3
        }"#,
    );

    let index = scan_dir(&dir.0).expect("scan gv3b");
    let rounds = mugambala_6_rounds();
    let m = make_match(Bracket::Shuffle, rounds, 593_000, 256);
    let matched = match_replay_for_match(&index, &m).expect("should match via R2");
    assert_eq!(matched.anchor_delta_ms, 13);
    assert_eq!(
        matched.round_coverage[0],
        RoundReplayCoverage::OutsideRecording
    );
    assert_eq!(
        matched.round_coverage[1],
        RoundReplayCoverage::Covered { round_base_ms: 13 }
    );
    assert_eq!(
        matched.round_coverage[2],
        RoundReplayCoverage::Covered {
            round_base_ms: 156_101
        }
    );
    assert_eq!(
        forward_seek_ms(156_101, 20_000, 0, 3, true, matched.replay.duration_s),
        173_101
    );
}

#[test]
fn gv4_exclusions_counter_precedence_and_outside_recording() {
    let dir = TempDirGuard(temp_dir("gv4"));

    // 1. Missing sibling .mp4 (normal JSON) -> skipped_missing_mp4
    fs::write(
        dir.0.join("01_missing_mp4.json"),
        r#"{"category":"3v3","start":1797290000000,"duration":60}"#,
    )
    .unwrap();

    // 1b. Precedence: missing .mp4 AND malformed JSON -> skipped_missing_mp4 (step 1 before step 2)
    fs::write(
        dir.0.join("02_missing_mp4_bad_json.json"),
        "{not valid json",
    )
    .unwrap();

    // 2a. Oversized JSON (> 2 MiB) -> skipped_invalid
    fs::write(dir.0.join("03_oversized.mp4"), b"mp4").unwrap();
    let big = format!(
        r#"{{"category":"3v3","start":1797290000000,"duration":60,"pad":"{}"}}"#,
        "a".repeat((MAX_SIDECAR_BYTES as usize) + 64)
    );
    fs::write(dir.0.join("03_oversized.json"), big).unwrap();

    // 2b. Malformed JSON -> skipped_invalid
    write_pair(&dir.0, "04_malformed", "{broken");

    // 2c. Negative duration -> skipped_invalid (step 6)
    write_pair(
        &dir.0,
        "05_neg_duration",
        r#"{"category":"3v3","start":1797290000000,"duration":-1.0}"#,
    );

    // 2d. Missing duration -> skipped_invalid (step 6)
    write_pair(
        &dir.0,
        "06_missing_duration",
        r#"{"category":"3v3","start":1797290000000}"#,
    );

    // 3a. delete: true -> skipped_deleted
    write_pair(
        &dir.0,
        "07_deleted",
        r#"{"category":"3v3","start":1797290000000,"duration":60,"delete":true}"#,
    );

    // 3b. Precedence: delete: true AND missing start -> skipped_deleted (step 3 before step 5)
    write_pair(
        &dir.0,
        "08_deleted_no_start",
        r#"{"category":"3v3","duration":60,"delete":true}"#,
    );

    // 4a. category: "Clips" -> skipped_non_pvp_or_clip
    write_pair(
        &dir.0,
        "09_clip",
        r#"{"category":"Clips","start":1797290000000,"duration":15}"#,
    );

    // 4b. parentCategory present -> skipped_non_pvp_or_clip
    write_pair(
        &dir.0,
        "10_derived_clip",
        r#"{"category":"Solo Shuffle","parentCategory":"Solo Shuffle","start":1797290000000,"duration":15}"#,
    );

    // 4c. category: "Mythic+" -> skipped_non_pvp_or_clip
    write_pair(
        &dir.0,
        "11_mythic",
        r#"{"category":"Mythic+","start":1797290000000,"duration":1800}"#,
    );

    // 4d. flavour: "Classic" -> skipped_non_pvp_or_clip
    write_pair(
        &dir.0,
        "12_classic",
        r#"{"category":"3v3","flavour":"Classic","start":1797290000000,"duration":120}"#,
    );

    // 5a. missing start -> skipped_missing_start
    write_pair(
        &dir.0,
        "13_no_start",
        r#"{"category":"3v3","duration":120}"#,
    );

    // 5b. zero start -> skipped_missing_start
    write_pair(
        &dir.0,
        "14_zero_start",
        r#"{"category":"3v3","start":0,"duration":120}"#,
    );

    // Valid indexed recording (short duration for OutsideRecording check)
    write_pair(
        &dir.0,
        "15_valid",
        r#"{"category":"Solo Shuffle","start":1797293985000,"duration":100.0,"zoneID":1911}"#,
    );

    let index = scan_dir(&dir.0).expect("scan gv4");
    let d = &index.diagnostics;
    assert_eq!(d.indexed, 1);
    assert_eq!(d.skipped_missing_mp4, 2);
    assert_eq!(d.skipped_invalid, 4);
    assert_eq!(d.skipped_deleted, 2);
    assert_eq!(d.skipped_non_pvp_or_clip, 4);
    assert_eq!(d.skipped_missing_start, 2);
    assert_eq!(d.total_skipped(), 14);

    // Round whose r_start_ms - sidecar.start > video_dur_ms + 15_000 reports OutsideRecording.
    let valid_replay = &index.replays[0];
    let late_round = make_round(
        "12/14/2026 16:22:35.013-8",
        Bracket::Shuffle,
        1911,
        90_000,
        256,
    );
    assert_eq!(
        round_coverage(valid_replay, &late_round),
        RoundReplayCoverage::OutsideRecording
    );
    // Round whose r_start_ms - sidecar.start < -15_000 reports OutsideRecording.
    let too_early = make_round(
        "12/14/2026 16:19:20.000-8",
        Bracket::Shuffle,
        1911,
        90_000,
        256,
    );
    assert_eq!(
        round_coverage(valid_replay, &too_early),
        RoundReplayCoverage::OutsideRecording
    );
}

#[test]
fn gv5_battleground_prep_room_linking_and_mandatory_zone_id() {
    let dir = TempDirGuard(temp_dir("gv5"));
    // 1797310000000 ms UTC = 2026-12-15 04:46:40.000 UTC = 12/14/2026 20:46:40.000-8
    // +120_000 ms = 1797310120000 = 12/14/2026 20:48:40.000-8
    write_pair(
        &dir.0,
        "2026-12-14_20-46-40_-_BG_Blitz",
        r#"{
            "category": "Battlegrounds",
            "zoneID": 2106,
            "start": 1797310000000,
            "duration": 903.0,
            "overrun": 3,
            "combatants": []
        }"#,
    );

    let index = scan_dir(&dir.0).expect("scan gv5");
    for bracket in [Bracket::Blitz, Bracket::Rbg, Bracket::UnratedBg] {
        let r = make_round(
            "12/14/2026 20:48:40.000-8",
            bracket.clone(),
            2106,
            780_000,
            256,
        );
        let m = make_match(bracket, vec![r], 780_000, 256);
        let matched = match_replay_for_match(&index, &m).expect("BG should link");
        assert_eq!(
            matched.round_coverage[0],
            RoundReplayCoverage::Covered {
                round_base_ms: 120_000
            }
        );
        // N1: explicitly pass lead_in_secs = 0 and sync_offset_ms = 0 -> 165_000 ms (02:45).
        assert_eq!(
            forward_seek_ms(120_000, 45_000, 0, 0, true, matched.replay.duration_s),
            165_000
        );
    }

    // Reject missing zoneID, zero zoneID, or mismatched zoneID on Battlegrounds.
    let bad_dir = TempDirGuard(temp_dir("gv5_bad"));
    write_pair(
        &bad_dir.0,
        "bg_missing_zone",
        r#"{"category":"Battlegrounds","start":1797310000000,"duration":903.0,"combatants":[]}"#,
    );
    write_pair(
        &bad_dir.0,
        "bg_zero_zone",
        r#"{"category":"Battlegrounds","zoneID":0,"start":1797310000000,"duration":903.0,"combatants":[]}"#,
    );
    write_pair(
        &bad_dir.0,
        "bg_wrong_zone",
        r#"{"category":"Battlegrounds","zoneID":9999,"start":1797310000000,"duration":903.0,"combatants":[]}"#,
    );
    let bad_index = scan_dir(&bad_dir.0).expect("scan bad bg");
    assert_eq!(bad_index.diagnostics.indexed, 3);

    let bg_round = make_round(
        "12/14/2026 20:48:40.000-8",
        Bracket::Blitz,
        2106,
        780_000,
        256,
    );
    let bg_match = make_match(Bracket::Blitz, vec![bg_round], 780_000, 256);
    assert!(match_replay_for_match(&bad_index, &bg_match).is_none());

    // Also reject when match.rounds[0].map_id == 0 for Battlegrounds.
    let zero_map_round = make_round("12/14/2026 20:48:40.000-8", Bracket::Blitz, 0, 780_000, 256);
    let zero_map_match = make_match(Bracket::Blitz, vec![zero_map_round], 780_000, 256);
    assert!(match_replay_for_match(&index, &zero_map_match).is_none());
}

#[test]
fn korean_categories_and_deterministic_tie_breaks() {
    let dir = TempDirGuard(temp_dir("kr"));
    write_pair(
        &dir.0,
        "kr_skirmish",
        r#"{"category":"연습전투","start":1797290000000,"duration":90.0}"#,
    );
    write_pair(
        &dir.0,
        "kr_shuffle",
        r#"{"category":"1인전","start":1797290000000,"duration":600.0}"#,
    );
    write_pair(
        &dir.0,
        "kr_bg",
        r#"{"category":"전장","zoneID":2106,"start":1797290000000,"duration":900.0}"#,
    );
    let index = scan_dir(&dir.0).expect("scan korean");
    assert_eq!(index.diagnostics.indexed, 3);
    assert!(
        index
            .replays
            .iter()
            .any(|r| r.category == ReplayCategory::Skirmish)
    );
    assert!(
        index
            .replays
            .iter()
            .any(|r| r.category == ReplayCategory::SoloShuffle)
    );
    assert!(
        index
            .replays
            .iter()
            .any(|r| r.category == ReplayCategory::Battlegrounds)
    );

    // Deterministic tie-breaks: (1) spec match, (2) duration diff, (3) anchor delta, (4) path asc.
    let base = LocalReplay {
        video_path: PathBuf::from("b.mp4"),
        sidecar_path: PathBuf::from("b.json"),
        stem_key: "b".into(),
        category: ReplayCategory::Arena3v3,
        start_ms: 1_797_290_000_000,
        duration_s: 120.0,
        overrun_s: Some(3.0),
        zone_id: Some(1505),
        zone_name: None,
        player_spec_id: Some(999),
        solo_shuffle_timeline: Vec::<ReplayTimelineSegment>::new(),
    };
    let r = make_round(
        "12/14/2026 15:13:20.000-8",
        Bracket::Arena3v3,
        1505,
        120_000,
        256,
    );
    let m = make_match(Bracket::Arena3v3, vec![r], 120_000, 256);

    // 1) Spec match beats closer duration/delta.
    let mut spec_win = base.clone();
    spec_win.video_path = PathBuf::from("z_spec.mp4");
    spec_win.player_spec_id = Some(256);
    spec_win.duration_s = 135.0;
    spec_win.start_ms = 1_797_290_005_000;
    let idx1 = ReplayIndex {
        replays: vec![base.clone(), spec_win],
        ..Default::default()
    };
    assert_eq!(
        match_replay_for_match(&idx1, &m).unwrap().replay.video_path,
        PathBuf::from("z_spec.mp4")
    );

    // 2) Closer duration beats smaller anchor delta when spec matches equally.
    let mut dur_win = base.clone();
    dur_win.video_path = PathBuf::from("z_dur.mp4");
    dur_win.duration_s = 121.0;
    dur_win.start_ms = 1_797_290_004_000;
    let mut dur_lose = base.clone();
    dur_lose.video_path = PathBuf::from("a_far_dur.mp4");
    dur_lose.duration_s = 140.0;
    let idx2 = ReplayIndex {
        replays: vec![dur_lose, dur_win],
        ..Default::default()
    };
    assert_eq!(
        match_replay_for_match(&idx2, &m).unwrap().replay.video_path,
        PathBuf::from("z_dur.mp4")
    );

    // 3) Smaller |anchor_delta_ms| beats path when spec and duration tie.
    let mut delta_win = base.clone();
    delta_win.video_path = PathBuf::from("z_delta.mp4");
    delta_win.start_ms = 1_797_290_001_000;
    let mut delta_lose = base.clone();
    delta_lose.video_path = PathBuf::from("a_delta.mp4");
    delta_lose.start_ms = 1_797_290_005_000;
    let idx3 = ReplayIndex {
        replays: vec![delta_lose, delta_win],
        ..Default::default()
    };
    assert_eq!(
        match_replay_for_match(&idx3, &m).unwrap().replay.video_path,
        PathBuf::from("z_delta.mp4")
    );

    // 4) Lexicographically smallest path breaks complete ties.
    let mut path_a = base.clone();
    path_a.video_path = PathBuf::from("a_tie.mp4");
    let mut path_b = base;
    path_b.video_path = PathBuf::from("b_tie.mp4");
    let idx4 = ReplayIndex {
        replays: vec![path_b, path_a],
        ..Default::default()
    };
    assert_eq!(
        match_replay_for_match(&idx4, &m).unwrap().replay.video_path,
        PathBuf::from("a_tie.mp4")
    );

    // Bracket::Other never matches.
    let other_r = make_round(
        "12/14/2026 15:13:20.000-8",
        Bracket::Other("Custom".into()),
        1505,
        120_000,
        256,
    );
    let other_m = make_match(Bracket::Other("Custom".into()), vec![other_r], 120_000, 256);
    assert!(match_replay_for_match(&idx4, &other_m).is_none());
}

#[test]
fn n2_extreme_1e300_sidecar_duration_never_overflows_or_panics() {
    let dir = TempDirGuard(temp_dir("n2_1e300"));
    write_pair(
        &dir.0,
        "huge_bg",
        r#"{"category":"Battlegrounds","zoneID":2106,"start":1797310000000,"duration":1e300,"combatants":[]}"#,
    );
    write_pair(
        &dir.0,
        "huge_shuffle",
        r#"{"category":"Solo Shuffle","zoneID":1911,"start":1797293985000,"duration":1e300,"soloShuffleTimeline":[{"round":1,"timestamp":1e300}]}"#,
    );

    let index = scan_dir(&dir.0).expect("scan 1e300");
    assert_eq!(index.diagnostics.indexed, 2);

    // BG linking, round_coverage, forward_seek_ms, and inverse_map_video_ms must not overflow.
    let bg_r = make_round(
        "12/14/2026 20:48:40.000-8",
        Bracket::Blitz,
        2106,
        780_000,
        256,
    );
    let bg_m = make_match(Bracket::Blitz, vec![bg_r.clone()], 780_000, 256);
    let matched_bg = match_replay_for_match(&index, &bg_m).expect("huge BG links without panic");
    assert_eq!(
        round_coverage(&matched_bg.replay, &bg_r),
        RoundReplayCoverage::Covered {
            round_base_ms: 120_000
        }
    );
    assert_eq!(
        forward_seek_ms(120_000, 45_000, 0, 0, true, matched_bg.replay.duration_s),
        165_000
    );
    assert_eq!(
        inverse_map_video_ms(&matched_bg.replay, &[bg_r], 165_000, 0),
        Some((0, 45_000))
    );

    // Shuffle with 1e300 duration & 1e300 timeline segment must not overflow either.
    let sh_r = make_round(
        "12/14/2026 16:19:45.676-8",
        Bracket::Shuffle,
        1911,
        120_000,
        256,
    );
    let sh_m = make_match(Bracket::Shuffle, vec![sh_r], 120_000, 256);
    let matched_sh = match_replay_for_match(&index, &sh_m).expect("huge shuffle links cleanly");
    assert_eq!(
        forward_seek_ms(676, 10_000, 0, 3, true, matched_sh.replay.duration_s),
        7_676
    );
}
