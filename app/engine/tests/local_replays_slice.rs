use engine::{
    Bracket, Death, Match, Round, Spec,
    local_replays::{
        LocalReplay, MAX_SIDECAR_BYTES, MISTAKE_LOOP_POST_ROLL_SECS, MistakeTimeKind,
        MomentVideoStatus, OutsideReason, ReplayCategory, ReplayDeathMarker, ReplayIndex,
        ReplayTimelineSegment, RoundReplayCoverage, SyncWarning, forward_seek_ms,
        inverse_map_video_ms, match_replay_for_match, probe_mp4_duration_ms, resolve_moment_video,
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
        container_duration_ms: None,
        overrun_s: Some(3.0),
        zone_id: Some(1505),
        zone_name: None,
        player_spec_id: None,
        solo_shuffle_timeline: Vec::new(),
        deaths: Vec::new(),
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
        RoundReplayCoverage::OutsideRecording(OutsideReason::BeforeRecording)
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

    // Round whose r_start_ms - sidecar.start > effective_duration_ms reports OutsideRecording(AfterRecording).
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
        RoundReplayCoverage::OutsideRecording(OutsideReason::AfterRecording)
    );
    // Round whose r_start_ms - sidecar.start < -15_000 reports OutsideRecording(BeforeRecording).
    let too_early = make_round(
        "12/14/2026 16:19:20.000-8",
        Bracket::Shuffle,
        1911,
        90_000,
        256,
    );
    assert_eq!(
        round_coverage(valid_replay, &too_early),
        RoundReplayCoverage::OutsideRecording(OutsideReason::BeforeRecording)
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
        container_duration_ms: None,
        overrun_s: Some(3.0),
        zone_id: Some(1505),
        zone_name: None,
        player_spec_id: Some(999),
        solo_shuffle_timeline: Vec::<ReplayTimelineSegment>::new(),
        deaths: Vec::new(),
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

fn mp4_box(fourcc: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let size = (8 + payload.len()) as u32;
    let mut out = Vec::with_capacity(8 + payload.len());
    out.extend_from_slice(&size.to_be_bytes());
    out.extend_from_slice(fourcc);
    out.extend_from_slice(payload);
    out
}

fn mp4_box_ext64(fourcc: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let largesize = (16 + payload.len()) as u64;
    let mut out = Vec::with_capacity(16 + payload.len());
    out.extend_from_slice(&1u32.to_be_bytes());
    out.extend_from_slice(fourcc);
    out.extend_from_slice(&largesize.to_be_bytes());
    out.extend_from_slice(payload);
    out
}

fn mp4_box_eof(fourcc: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + payload.len());
    out.extend_from_slice(&0u32.to_be_bytes());
    out.extend_from_slice(fourcc);
    out.extend_from_slice(payload);
    out
}

fn mvhd_v0_payload(timescale: u32, duration: u32) -> Vec<u8> {
    let mut p = vec![0u8; 100];
    p[0] = 0; // version 0
    p[12..16].copy_from_slice(&timescale.to_be_bytes());
    p[16..20].copy_from_slice(&duration.to_be_bytes());
    p
}

fn mvhd_v1_payload(timescale: u32, duration: u64) -> Vec<u8> {
    let mut p = vec![0u8; 112];
    p[0] = 1; // version 1
    p[20..24].copy_from_slice(&timescale.to_be_bytes());
    p[24..32].copy_from_slice(&duration.to_be_bytes());
    p
}

fn minimal_ftyp() -> Vec<u8> {
    let mut payload = Vec::new();
    payload.extend_from_slice(b"isom");
    payload.extend_from_slice(&512u32.to_be_bytes());
    payload.extend_from_slice(b"isomiso2avc1mp41");
    mp4_box(b"ftyp", &payload)
}

#[test]
fn gv7_hardened_mp4_duration_probe_v0_v1_bounds_and_malformed() {
    let dir = TempDirGuard(temp_dir("gv7_mp4"));

    // 1. Minimal ftyp + moov/mvhd v0 (timescale=1000, duration=123_450) -> Some(123_450)
    let mut f_v0 = minimal_ftyp();
    let mvhd_v0 = mp4_box(b"mvhd", &mvhd_v0_payload(1_000, 123_450));
    f_v0.extend_from_slice(&mp4_box(b"moov", &mvhd_v0));
    let p_v0 = dir.0.join("v0.mp4");
    fs::write(&p_v0, &f_v0).unwrap();
    assert_eq!(probe_mp4_duration_ms(&p_v0), Some(123_450));

    // 2. Non-faststart layout (moov at end after mdat) with mvhd v1 (timescale=600, duration=72_000) -> Some(120_000)
    let mut f_v1 = minimal_ftyp();
    f_v1.extend_from_slice(&mp4_box(b"mdat", &[0xAB; 256]));
    let mvhd_v1 = mp4_box(b"mvhd", &mvhd_v1_payload(600, 72_000));
    f_v1.extend_from_slice(&mp4_box(b"moov", &mvhd_v1));
    let p_v1 = dir.0.join("v1_moov_end.mp4");
    fs::write(&p_v1, &f_v1).unwrap();
    assert_eq!(probe_mp4_duration_ms(&p_v1), Some(120_000));

    // 3. size == 0 (moov extending to EOF) -> Some(...)
    let mut f_eof = minimal_ftyp();
    f_eof.extend_from_slice(&mp4_box_eof(b"moov", &mvhd_v0));
    let p_eof = dir.0.join("size_zero_eof.mp4");
    fs::write(&p_eof, &f_eof).unwrap();
    assert_eq!(probe_mp4_duration_ms(&p_eof), Some(123_450));

    // 4. Valid size == 1 (64-bit extended box size on both mdat and moov) -> Some(...)
    let mut f_ext = minimal_ftyp();
    f_ext.extend_from_slice(&mp4_box_ext64(b"mdat", &[0x55; 32]));
    f_ext.extend_from_slice(&mp4_box_ext64(b"moov", &mvhd_v1));
    let p_ext = dir.0.join("size_one_ext64.mp4");
    fs::write(&p_ext, &f_ext).unwrap();
    assert_eq!(probe_mp4_duration_ms(&p_ext), Some(120_000));

    // 5. Invalid box header sizes 2..=7 -> None
    for bad_size in 2u32..=7 {
        let mut bad = Vec::new();
        bad.extend_from_slice(&bad_size.to_be_bytes());
        bad.extend_from_slice(b"free");
        bad.extend_from_slice(&mp4_box(b"moov", &mvhd_v0));
        let p = dir.0.join(format!("bad_size_{bad_size}.mp4"));
        fs::write(&p, &bad).unwrap();
        assert_eq!(
            probe_mp4_duration_ms(&p),
            None,
            "invalid box size {bad_size} must return None"
        );
    }

    // 6. size == 1 with largesize < 16 -> None
    let mut bad_ext = minimal_ftyp();
    bad_ext.extend_from_slice(&1u32.to_be_bytes());
    bad_ext.extend_from_slice(b"free");
    bad_ext.extend_from_slice(&12u64.to_be_bytes());
    bad_ext.extend_from_slice(&mp4_box(b"moov", &mvhd_v0));
    let p_bad_ext = dir.0.join("bad_largesize.mp4");
    fs::write(&p_bad_ext, &bad_ext).unwrap();
    assert_eq!(probe_mp4_duration_ms(&p_bad_ext), None);

    // 7. timescale == 0 -> None
    let mut f_zero_ts = minimal_ftyp();
    let mvhd_zero_ts = mp4_box(b"mvhd", &mvhd_v0_payload(0, 123_450));
    f_zero_ts.extend_from_slice(&mp4_box(b"moov", &mvhd_zero_ts));
    let p_zero_ts = dir.0.join("zero_timescale.mp4");
    fs::write(&p_zero_ts, &f_zero_ts).unwrap();
    assert_eq!(probe_mp4_duration_ms(&p_zero_ts), None);

    // 8. Truncated moov (declared moov size exceeds EOF, and truncated mvhd) -> None
    let mut f_trunc_moov = minimal_ftyp();
    f_trunc_moov.extend_from_slice(&500u32.to_be_bytes());
    f_trunc_moov.extend_from_slice(b"moov");
    f_trunc_moov.extend_from_slice(&mvhd_v0[..16]);
    let p_trunc_moov = dir.0.join("truncated_moov.mp4");
    fs::write(&p_trunc_moov, &f_trunc_moov).unwrap();
    assert_eq!(probe_mp4_duration_ms(&p_trunc_moov), None);

    let mut f_trunc_mvhd = minimal_ftyp();
    let short_mvhd = mp4_box(b"mvhd", &[0u8; 12]); // < 20 bytes required for v0
    f_trunc_mvhd.extend_from_slice(&mp4_box(b"moov", &short_mvhd));
    let p_trunc_mvhd = dir.0.join("truncated_mvhd.mp4");
    fs::write(&p_trunc_mvhd, &f_trunc_mvhd).unwrap();
    assert_eq!(probe_mp4_duration_ms(&p_trunc_mvhd), None);

    // 9. All-ones indeterminate duration (u32::MAX in v0, u64::MAX in v1) -> None
    let mut f_indet_v0 = minimal_ftyp();
    f_indet_v0.extend_from_slice(&mp4_box(
        b"moov",
        &mp4_box(b"mvhd", &mvhd_v0_payload(1_000, u32::MAX)),
    ));
    let p_indet_v0 = dir.0.join("indet_v0.mp4");
    fs::write(&p_indet_v0, &f_indet_v0).unwrap();
    assert_eq!(probe_mp4_duration_ms(&p_indet_v0), None);

    let mut f_indet_v1 = minimal_ftyp();
    f_indet_v1.extend_from_slice(&mp4_box(
        b"moov",
        &mp4_box(b"mvhd", &mvhd_v1_payload(1_000, u64::MAX)),
    ));
    let p_indet_v1 = dir.0.join("indet_v1.mp4");
    fs::write(&p_indet_v1, &f_indet_v1).unwrap();
    assert_eq!(probe_mp4_duration_ms(&p_indet_v1), None);

    // 10. u128 overflow-safe math & implausible > 24 h (> 86_400_000 ms) rejected
    let mut f_24h_ok = minimal_ftyp();
    f_24h_ok.extend_from_slice(&mp4_box(
        b"moov",
        &mp4_box(b"mvhd", &mvhd_v1_payload(1_000, 86_400_000)),
    ));
    let p_24h_ok = dir.0.join("exact_24h.mp4");
    fs::write(&p_24h_ok, &f_24h_ok).unwrap();
    assert_eq!(probe_mp4_duration_ms(&p_24h_ok), Some(86_400_000));

    let mut f_over_24h = minimal_ftyp();
    f_over_24h.extend_from_slice(&mp4_box(
        b"moov",
        &mp4_box(b"mvhd", &mvhd_v1_payload(1_000, 86_400_001)),
    ));
    let p_over_24h = dir.0.join("over_24h.mp4");
    fs::write(&p_over_24h, &f_over_24h).unwrap();
    assert_eq!(probe_mp4_duration_ms(&p_over_24h), None);

    let mut f_u64_overflow = minimal_ftyp();
    f_u64_overflow.extend_from_slice(&mp4_box(
        b"moov",
        &mp4_box(b"mvhd", &mvhd_v1_payload(1, u64::MAX - 1)),
    ));
    let p_u64_overflow = dir.0.join("u64_overflow.mp4");
    fs::write(&p_u64_overflow, &f_u64_overflow).unwrap();
    assert_eq!(probe_mp4_duration_ms(&p_u64_overflow), None);

    // 11. Oversized > 4 MiB moov with valid mvhd in its first 4 MiB prefix -> Some(...)
    let mut moov_big_payload = Vec::with_capacity(4 * 1024 * 1024 + 65_536);
    moov_big_payload.extend_from_slice(&mvhd_v0);
    let free_pad_len = 4 * 1024 * 1024 + 32_768;
    let free_hdr = ((8 + free_pad_len) as u32).to_be_bytes();
    moov_big_payload.extend_from_slice(&free_hdr);
    moov_big_payload.extend_from_slice(b"free");
    moov_big_payload.resize(moov_big_payload.len() + free_pad_len, 0);
    let mut f_big_moov = minimal_ftyp();
    f_big_moov.extend_from_slice(&mp4_box(b"moov", &moov_big_payload));
    let p_big_moov = dir.0.join("big_moov.mp4");
    fs::write(&p_big_moov, &f_big_moov).unwrap();
    assert_eq!(probe_mp4_duration_ms(&p_big_moov), Some(123_450));

    // 12. 64 top-level box scan cap: moov after 64 free boxes -> None
    let mut f_65_boxes = Vec::new();
    for _ in 0..64 {
        f_65_boxes.extend_from_slice(&mp4_box(b"free", &[]));
    }
    f_65_boxes.extend_from_slice(&mp4_box(b"moov", &mvhd_v0));
    let p_65_boxes = dir.0.join("too_many_boxes.mp4");
    fs::write(&p_65_boxes, &f_65_boxes).unwrap();
    assert_eq!(probe_mp4_duration_ms(&p_65_boxes), None);

    // 13. Non-MP4 stub bytes -> None
    let p_stub = dir.0.join("stub.mp4");
    fs::write(&p_stub, b"fake-mp4").unwrap();
    assert_eq!(probe_mp4_duration_ms(&p_stub), None);
}

#[test]
fn gv8_directional_round_coverage_removes_tail_slack_and_preserves_head_overlap() {
    let replay = LocalReplay {
        video_path: PathBuf::from("shuffle.mp4"),
        sidecar_path: PathBuf::from("shuffle.json"),
        stem_key: "shuffle".into(),
        category: ReplayCategory::SoloShuffle,
        start_ms: 1_797_293_985_000, // 12/14/2026 16:19:45.000-8
        duration_s: 100.0,
        container_duration_ms: None,
        overrun_s: Some(3.0),
        zone_id: Some(1911),
        zone_name: Some("Mugambala".into()),
        player_spec_id: Some(256),
        solo_shuffle_timeline: Vec::new(),
        deaths: Vec::<ReplayDeathMarker>::new(),
    };

    // Round starting 10_000 ms AFTER effective_duration_ms (100_000 ms) -> AfterRecording
    // (previously false-positively Covered due to +15_000 ms tail slack).
    let tail_round = make_round(
        "12/14/2026 16:21:35.000-8", // +110_000 ms from start_ms
        Bracket::Shuffle,
        1911,
        90_000,
        256,
    );
    assert_eq!(
        round_coverage(&replay, &tail_round),
        RoundReplayCoverage::OutsideRecording(OutsideReason::AfterRecording)
    );

    // Round starting 170_000 ms BEFORE sidecar.start -> BeforeRecording.
    let early_round = make_round(
        "12/14/2026 16:16:55.000-8",
        Bracket::Shuffle,
        1911,
        90_000,
        256,
    );
    assert_eq!(
        round_coverage(&replay, &early_round),
        RoundReplayCoverage::OutsideRecording(OutsideReason::BeforeRecording)
    );

    // Round starting 5_000 ms before sidecar.start whose duration is only 3_000 ms (ends at -2_000 ms) -> BeforeRecording.
    let ended_before_start = make_round(
        "12/14/2026 16:19:40.000-8",
        Bracket::Shuffle,
        1911,
        3_000,
        256,
    );
    assert_eq!(
        round_coverage(&replay, &ended_before_start),
        RoundReplayCoverage::OutsideRecording(OutsideReason::BeforeRecording)
    );

    // GV2 signed negative round_base_ms = -2_000 on a 123 s round overlapping [0, dur] stays Covered.
    let overlapping_early = make_round(
        "12/14/2026 16:19:43.000-8",
        Bracket::Shuffle,
        1911,
        123_000,
        256,
    );
    assert_eq!(
        round_coverage(&replay, &overlapping_early),
        RoundReplayCoverage::Covered {
            round_base_ms: -2_000
        }
    );

    // Truncated container_duration_ms (50_000 ms < sidecar 100.0 s) governs effective_duration_ms.
    let mut truncated = replay;
    truncated.container_duration_ms = Some(50_000);
    assert_eq!(truncated.effective_duration_ms(), 50_000);
    let round_at_60s = make_round(
        "12/14/2026 16:20:45.000-8", // +60_000 ms
        Bracket::Shuffle,
        1911,
        30_000,
        256,
    );
    assert_eq!(
        round_coverage(&truncated, &round_at_60s),
        RoundReplayCoverage::OutsideRecording(OutsideReason::AfterRecording)
    );
}

#[test]
fn gv9_moment_video_ref_exact_time_actual_lead_in_death_window_and_span_anchors() {
    let replay = LocalReplay {
        video_path: PathBuf::from("mugambala.mp4"),
        sidecar_path: PathBuf::from("mugambala.json"),
        stem_key: "mugambala".into(),
        category: ReplayCategory::SoloShuffle,
        start_ms: 1_797_293_985_000,
        duration_s: 830.0,
        container_duration_ms: None,
        overrun_s: Some(3.0),
        zone_id: Some(1911),
        zone_name: Some("Mugambala".into()),
        player_spec_id: Some(256),
        solo_shuffle_timeline: Vec::new(),
        deaths: Vec::new(),
    };

    assert_eq!(MISTAKE_LOOP_POST_ROLL_SECS, 4);

    // 1. Point-in-time R4 at_ms=42_000, round_base_ms=448_450, lead_in=3, sync_offset=0, post_roll=4
    let r4_ref = resolve_moment_video(
        &replay,
        RoundReplayCoverage::Covered {
            round_base_ms: 448_450,
        },
        42_000,
        0,
        3,
        true,
        MistakeTimeKind::PointInTime,
        MISTAKE_LOOP_POST_ROLL_SECS,
    );
    assert_eq!(r4_ref.status, MomentVideoStatus::InRecording);
    assert_eq!(r4_ref.time_kind, MistakeTimeKind::PointInTime);
    assert_eq!(r4_ref.round_at_ms, 42_000);
    assert_eq!(r4_ref.exact_video_ms, Some(490_450));
    assert_eq!(r4_ref.watch_start_ms, 487_450);
    assert_eq!(r4_ref.applied_lead_in_ms, 3_000);
    assert_eq!(r4_ref.loop_end_ms, 494_450);
    assert_eq!(r4_ref.effective_duration_ms, 830_000);

    // 2. Early-round clamp R1 at_ms=1_000, round_base_ms=676, lead_in=3 -> applied_lead_in_ms=1_676 (not 3_000)
    let r1_early = resolve_moment_video(
        &replay,
        RoundReplayCoverage::Covered { round_base_ms: 676 },
        1_000,
        0,
        3,
        true,
        MistakeTimeKind::PointInTime,
        MISTAKE_LOOP_POST_ROLL_SECS,
    );
    assert_eq!(r1_early.status, MomentVideoStatus::InRecording);
    assert_eq!(r1_early.exact_video_ms, Some(1_676));
    assert_eq!(r1_early.watch_start_ms, 0);
    assert_eq!(r1_early.applied_lead_in_ms, 1_676);
    assert_eq!(r1_early.loop_end_ms, 5_676);

    // 3. ClampedToStart (-2_000 <= raw_exact < 0) vs BeforeRecordingStart (raw_exact < -2_000)
    let clamped_start = resolve_moment_video(
        &replay,
        RoundReplayCoverage::Covered {
            round_base_ms: -1_500,
        },
        0,
        0,
        3,
        true,
        MistakeTimeKind::PointInTime,
        MISTAKE_LOOP_POST_ROLL_SECS,
    );
    assert_eq!(
        clamped_start.status,
        MomentVideoStatus::ClampedToStart {
            shortfall_ms: 1_500
        }
    );
    assert_eq!(clamped_start.exact_video_ms, Some(0));
    assert_eq!(clamped_start.watch_start_ms, 0);
    assert_eq!(clamped_start.applied_lead_in_ms, 0);

    let before_start = resolve_moment_video(
        &replay,
        RoundReplayCoverage::Covered {
            round_base_ms: -2_500,
        },
        0,
        0,
        3,
        true,
        MistakeTimeKind::PointInTime,
        MISTAKE_LOOP_POST_ROLL_SECS,
    );
    assert_eq!(
        before_start.status,
        MomentVideoStatus::BeforeRecordingStart {
            shortfall_ms: 2_500
        }
    );
    assert_eq!(before_start.exact_video_ms, None);

    // 4. Late mistake past EOF on truncated recording (effective_duration_ms=120_000)
    let mut short_replay = replay.clone();
    short_replay.container_duration_ms = Some(120_000);
    let late_ref = resolve_moment_video(
        &short_replay,
        RoundReplayCoverage::Covered {
            round_base_ms: 100_000,
        },
        35_000,
        0,
        3,
        true,
        MistakeTimeKind::PointInTime,
        MISTAKE_LOOP_POST_ROLL_SECS,
    );
    assert_eq!(
        late_ref.status,
        MomentVideoStatus::AfterRecordingEnd {
            overshoot_ms: 15_000
        }
    );
    assert_eq!(late_ref.exact_video_ms, None);

    // 5. DeathWindow uses min 5 s lead-in when apply_lead_in=true (capped at 10 s), 0 when false
    let death_ref = resolve_moment_video(
        &replay,
        RoundReplayCoverage::Covered {
            round_base_ms: 10_000,
        },
        40_000,
        0,
        3,
        true,
        MistakeTimeKind::DeathWindow,
        MISTAKE_LOOP_POST_ROLL_SECS,
    );
    assert_eq!(death_ref.exact_video_ms, Some(50_000));
    assert_eq!(death_ref.watch_start_ms, 45_000);
    assert_eq!(death_ref.applied_lead_in_ms, 5_000);
    assert_eq!(death_ref.loop_end_ms, 54_000);

    // 6. RoundSpan (cd.unused) with at_ms=210_000 anchors to Gate Open (round_at_ms=0, applied_lead_in_ms=0)
    let span_ref = resolve_moment_video(
        &replay,
        RoundReplayCoverage::Covered {
            round_base_ms: 170_013,
        },
        210_000,
        0,
        3,
        true,
        MistakeTimeKind::RoundSpan,
        MISTAKE_LOOP_POST_ROLL_SECS,
    );
    assert_eq!(span_ref.status, MomentVideoStatus::InRecording);
    assert_eq!(span_ref.time_kind, MistakeTimeKind::RoundSpan);
    assert_eq!(span_ref.round_at_ms, 0);
    assert_eq!(span_ref.exact_video_ms, Some(170_013));
    assert_eq!(span_ref.watch_start_ms, 170_013);
    assert_eq!(span_ref.applied_lead_in_ms, 0);
    assert_eq!(span_ref.loop_end_ms, 174_013);

    // 7. WindowEnd (cd.shelf) uses configured lead-in
    let shelf_ref = resolve_moment_video(
        &replay,
        RoundReplayCoverage::Covered {
            round_base_ms: 10_000,
        },
        40_000,
        0,
        3,
        true,
        MistakeTimeKind::WindowEnd,
        MISTAKE_LOOP_POST_ROLL_SECS,
    );
    assert_eq!(shelf_ref.exact_video_ms, Some(50_000));
    assert_eq!(shelf_ref.watch_start_ms, 47_000);
    assert_eq!(shelf_ref.applied_lead_in_ms, 3_000);

    // 8. RoundOutside propagates OutsideReason and sets exact_video_ms = None
    let out_ref = resolve_moment_video(
        &replay,
        RoundReplayCoverage::OutsideRecording(OutsideReason::AfterRecording),
        20_000,
        0,
        3,
        true,
        MistakeTimeKind::PointInTime,
        MISTAKE_LOOP_POST_ROLL_SECS,
    );
    assert_eq!(
        out_ref.status,
        MomentVideoStatus::RoundOutside(OutsideReason::AfterRecording)
    );
    assert_eq!(out_ref.exact_video_ms, None);
}

#[test]
fn gv7_and_gv11_truncated_mp4_alignment_warnings_and_death_anchor_delta() {
    let dir = TempDirGuard(temp_dir("gv11_alignment"));

    // 1. Truncated container (120_000 ms real MP4) vs sidecar duration 830.0 s -> RecordingTruncated.
    let mut trunc_mp4 = minimal_ftyp();
    trunc_mp4.extend_from_slice(&mp4_box(
        b"moov",
        &mp4_box(b"mvhd", &mvhd_v0_payload(1_000, 120_000)),
    ));
    fs::write(dir.0.join("trunc_shuffle.mp4"), &trunc_mp4).unwrap();
    fs::write(
        dir.0.join("trunc_shuffle.json"),
        r#"{
            "category": "Solo Shuffle",
            "flavour": "Retail",
            "start": 1797293985000,
            "duration": 830.0,
            "overrun": 3,
            "zoneID": 1911,
            "player": { "_specID": 256 },
            "soloShuffleTimeline": [
                { "round": 1, "timestamp": 0, "result": true },
                { "round": 2, "timestamp": 178, "result": false }
            ]
        }"#,
    )
    .unwrap();

    let idx_trunc = scan_dir(&dir.0).expect("scan trunc");
    assert_eq!(idx_trunc.replays[0].container_duration_ms, Some(120_000));
    assert_eq!(idx_trunc.replays[0].effective_duration_ms(), 120_000);

    let rounds = mugambala_6_rounds();
    let m = make_match(Bracket::Shuffle, rounds.clone(), 593_000, 256);
    let matched_trunc = match_replay_for_match(&idx_trunc, &m).expect("match truncated shuffle");
    assert_eq!(matched_trunc.alignment.effective_duration_ms, 120_000);
    assert_eq!(matched_trunc.alignment.sidecar_duration_ms, 830_000);
    assert_eq!(matched_trunc.alignment.container_duration_ms, Some(120_000));
    assert_eq!(matched_trunc.alignment.duration_delta_ms, Some(-710_000));
    assert_eq!(
        matched_trunc.alignment.warning,
        Some(SyncWarning::RecordingTruncated)
    );
    // R1 starts at +676 ms (covered, zero silent offset shift); R2 starts at +170_013 ms (> 120_000 ms -> AfterRecording).
    assert_eq!(
        matched_trunc.round_coverage[0],
        RoundReplayCoverage::Covered { round_base_ms: 676 }
    );
    assert_eq!(
        matched_trunc.round_coverage[1],
        RoundReplayCoverage::OutsideRecording(OutsideReason::AfterRecording)
    );

    // 2. Solo Shuffle with soloShuffleTimeline R2 shifted +8.0 s relative to logged R2 -> TimelineSkewDetected.
    //    Also test Container +4_000 ms longer than sidecar simultaneously -> TimelineSkewDetected takes precedence over KeyframePreRollLikely.
    let dir_skew = TempDirGuard(temp_dir("gv11_skew"));
    let mut long_mp4 = minimal_ftyp();
    long_mp4.extend_from_slice(&mp4_box(
        b"moov",
        &mp4_box(b"mvhd", &mvhd_v0_payload(1_000, 834_000)),
    ));
    fs::write(dir_skew.0.join("skew_shuffle.mp4"), &long_mp4).unwrap();
    fs::write(
        dir_skew.0.join("skew_shuffle.json"),
        r#"{
            "category": "Solo Shuffle",
            "flavour": "Retail",
            "start": 1797293985000,
            "duration": 830.0,
            "overrun": 3,
            "zoneID": 1911,
            "player": { "_specID": 256 },
            "soloShuffleTimeline": [
                { "round": 1, "timestamp": 0.676, "result": true },
                { "round": 2, "timestamp": 178.013, "result": false },
                { "round": 3, "timestamp": 326.101, "result": true }
            ]
        }"#,
    )
    .unwrap();
    let idx_skew = scan_dir(&dir_skew.0).expect("scan skew");
    let matched_skew = match_replay_for_match(&idx_skew, &m).expect("match skew");
    assert_eq!(
        matched_skew.alignment.round_anchor_discrepancy_ms,
        Some(8_000)
    );
    assert_eq!(matched_skew.alignment.duration_delta_ms, Some(4_000));
    assert_eq!(
        matched_skew.alignment.warning,
        Some(SyncWarning::TimelineSkewDetected)
    );
    // ADR-0006: zero silent heuristic offset shift.
    assert_eq!(
        matched_skew.round_coverage[1],
        RoundReplayCoverage::Covered {
            round_base_ms: 170_013
        }
    );

    // 3. KeyframePreRollLikely when container is +4_000 ms longer than sidecar with no timeline skew.
    let dir_preroll = TempDirGuard(temp_dir("gv11_preroll"));
    fs::write(dir_preroll.0.join("preroll_shuffle.mp4"), &long_mp4).unwrap();
    fs::write(
        dir_preroll.0.join("preroll_shuffle.json"),
        r#"{
            "category": "Solo Shuffle",
            "flavour": "Retail",
            "start": 1797293985000,
            "duration": 830.0,
            "overrun": 3,
            "zoneID": 1911,
            "player": { "_specID": 256 }
        }"#,
    )
    .unwrap();
    let idx_pre = scan_dir(&dir_preroll.0).expect("scan preroll");
    let matched_pre = match_replay_for_match(&idx_pre, &m).expect("match preroll");
    assert_eq!(matched_pre.alignment.duration_delta_ms, Some(4_000));
    assert_eq!(
        matched_pre.alignment.warning,
        Some(SyncWarning::KeyframePreRollLikely)
    );

    // 4. Explicit death_anchor_delta_ms test: owner deaths paired within <= 15_000 ms preferring
    //    friendly == Some(true) && spec_id == Some(r.own.id) over closer enemy/teammate deaths.
    let dir_deaths = TempDirGuard(temp_dir("gv11_deaths"));
    write_pair(
        &dir_deaths.0,
        "deaths_shuffle",
        r#"{
            "category": "Solo Shuffle",
            "flavour": "Retail",
            "start": 1797293985000,
            "duration": 830.0,
            "overrun": 3,
            "zoneID": 1911,
            "player": { "_specID": 256 },
            "deaths": [
                { "name": "EnemyDisc", "specId": 256, "timestamp": 50.800, "friendly": false },
                { "name": "OwnerDisc", "specId": 256, "timestamp": 52.676, "friendly": true },
                { "name": "FriendlyWar", "specId": 71, "timestamp": 210.100, "friendly": true },
                { "name": "OwnerDisc", "specId": 256, "timestamp": 214.013, "friendly": true },
                { "name": "OwnerDisc", "specId": 256, "timestamp": 384.101, "friendly": true }
            ]
        }"#,
    );
    let idx_deaths = scan_dir(&dir_deaths.0).expect("scan deaths");
    let mut death_rounds = mugambala_6_rounds();
    // R1: round_base_ms = 676, owner dies at 50_000 -> log_death_ms = 50_676; owner sidecar death at 52_676 -> delta = +2_000
    //     (enemy with same spec 256 at 50_800 is closer at +124 ms, must NOT beat friendly owner match).
    death_rounds[0].death = Some(Death {
        at_ms: 50_000,
        ..Death::default()
    });
    // R2: round_base_ms = 170_013, owner dies at 40_000 -> log_death_ms = 210_013; owner sidecar death at 214_013 -> delta = +4_000
    //     (teammate spec 71 at 210_100 is closer, must NOT beat owner spec 256 match).
    death_rounds[1].death = Some(Death {
        at_ms: 40_000,
        ..Death::default()
    });
    // R3: round_base_ms = 326_101, owner dies at 50_000 -> log_death_ms = 376_101; owner sidecar death at 384_101 -> delta = +8_000.
    death_rounds[2].death = Some(Death {
        at_ms: 50_000,
        ..Death::default()
    });
    // Median of [+2_000, +4_000, +8_000] = +4_000 ms (<= 5_000 -> no skew warning).
    let m_deaths = make_match(Bracket::Shuffle, death_rounds.clone(), 593_000, 256);
    let matched_deaths = match_replay_for_match(&idx_deaths, &m_deaths).expect("match deaths");
    assert_eq!(matched_deaths.alignment.death_anchor_delta_ms, Some(4_000));
    assert_eq!(matched_deaths.alignment.warning, None);

    // If only R3 has an owner death (delta = +8_000 ms > 5_000 ms) -> TimelineSkewDetected.
    death_rounds[0].death = None;
    death_rounds[1].death = None;
    let m_skew_death = make_match(Bracket::Shuffle, death_rounds, 593_000, 256);
    let matched_skew_death =
        match_replay_for_match(&idx_deaths, &m_skew_death).expect("match skew death");
    assert_eq!(
        matched_skew_death.alignment.death_anchor_delta_ms,
        Some(8_000)
    );
    assert_eq!(
        matched_skew_death.alignment.warning,
        Some(SyncWarning::TimelineSkewDetected)
    );
}

#[test]
fn gv10_fractional_utc_offset_round_links_to_sidecar() {
    let dir = TempDirGuard(temp_dir("gv10_link"));
    // 1797290000000 ms UTC = 2026-12-14 23:13:20.000 UTC
    // In UTC+5.5 (IST): 2026-12-15 04:43:20.000+5.5 -> exact delta = 0 ms.
    write_pair(
        &dir.0,
        "ist_3v3",
        r#"{
            "category": "3v3",
            "zoneID": 1505,
            "start": 1797290000000,
            "duration": 123.0
        }"#,
    );
    let idx = scan_dir(&dir.0).expect("scan ist");
    let r = make_round(
        "12/15/2026 04:43:20.450+5.5",
        Bracket::Arena3v3,
        1505,
        120_000,
        256,
    );
    let m = make_match(Bracket::Arena3v3, vec![r], 120_000, 256);
    let matched = match_replay_for_match(&idx, &m).expect("IST +5.5 round must link");
    assert_eq!(
        matched.round_coverage[0],
        RoundReplayCoverage::Covered { round_base_ms: 450 }
    );
}
