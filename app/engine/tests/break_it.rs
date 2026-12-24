//! Stage 1 Break-It integration tests for `engine` covering:
//! - Category 1: Combat log parsing edge cases, malformed/corrupt/truncated/huge logs
//! - Category 2: Persisted SQLite corruption and extreme/malformed stored rows
//! - Category 3: Filesystem & path edge cases (missing dirs, Unicode, spaces, deep nesting)
//! - Category 7: Repeated imports and idempotency

use engine::{Outcome, RULE_VERSION, import, import_to_db, load};
use rusqlite::{Connection, params};
use std::{
    fs,
    io::Write,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

static SEQ: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "nem-pvp-breakit-engine-{tag}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn valid_2v2_log(hour: u32, build: &str, with_end: bool) -> String {
    let mut s = format!(
        "12/1/2026 {hour:02}:00:00.000-8  COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,{build}\r\n\
         12/1/2026 {hour:02}:00:01.000-8  ARENA_MATCH_START,1505,42,2v2,1\r\n\
         12/1/2026 {hour:02}:00:01.000-8  COMBATANT_INFO,Player-0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,254,[],(0),[]\r\n\
         12/1/2026 {hour:02}:00:01.000-8  COMBATANT_INFO,Player-1,1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,257,[],(0),[]\r\n\
         12/1/2026 {hour:02}:00:05.000-8  SPELL_CAST_SUCCESS,Player-0,\"P0\",0x511,0,Player-1,\"P1\",0x548,0,147362,\"Counter Shot\",0x1\r\n\
         12/1/2026 {hour:02}:00:05.010-8  SPELL_INTERRUPT,Player-0,\"P0\",0x511,0,Player-1,\"P1\",0x548,0,147362,\"Counter Shot\",0x1,2061,\"Flash Heal\",2\r\n"
    );
    if with_end {
        s.push_str(&format!(
            "12/1/2026 {hour:02}:00:40.000-8  ARENA_MATCH_END,0,39,1800,1790\r\n"
        ));
    }
    s
}

#[test]
fn cat1_empty_zero_byte_and_corrupt_binary_logs() {
    let tmp = TempDir::new("cat1-empty-bin");
    let db = tmp.path().join("coach.sqlite");

    // 0-byte log file
    let empty_log = tmp.path().join("WoWCombatLog-empty.txt");
    fs::write(&empty_log, b"").unwrap();
    let r = import(&empty_log, &db).unwrap();
    assert_eq!(r.files, 1);
    assert!(r.matches.is_empty());

    // Random/corrupt binary bytes with embedded NULs and invalid UTF-8 sequences
    let bin_log = tmp.path().join("WoWCombatLog-binary.txt");
    let mut garbage = Vec::with_capacity(8192);
    for i in 0..8192u32 {
        garbage.push(((i * 37 + 13) % 256) as u8);
    }
    fs::write(&bin_log, &garbage).unwrap();
    let r = import(&bin_log, &db).unwrap();
    assert_eq!(r.files, 1);
    assert!(r.matches.is_empty());
}

#[test]
fn cat1_invalid_utf8_and_truncated_mid_utf8_and_mid_line() {
    let tmp = TempDir::new("cat1-utf8-trunc");
    let db = tmp.path().join("coach.sqlite");
    let log_path = tmp.path().join("WoWCombatLog-utf8.txt");

    // Valid match followed by invalid UTF-8 line, then truncated mid-UTF-8 line without newline.
    let mut bytes = valid_2v2_log(1, "12.1.7", true).into_bytes();
    bytes.extend_from_slice(b"12/1/2026 01:05:00.000-8  ARENA_MATCH_START,1505,42,2v2,1\r\n");
    // Line with broken UTF-8 in player name (should be skipped without aborting the match)
    bytes.extend_from_slice(
        b"12/1/2026 01:05:02.000-8  SPELL_CAST_SUCCESS,Player-0,\"Bad\xFF\xFE\",0x511,0,Player-1,\"P1\",0x548,0,1,\"x\",1\r\n",
    );
    // Truncated mid-UTF-8 sequence at EOF (no trailing \n)
    bytes.extend_from_slice(b"12/1/2026 01:05:10.000-8  SPELL_CAST_SUCCESS,Player-0,\"\xE2\x82");
    fs::write(&log_path, &bytes).unwrap();

    let report = import(&log_path, &db).unwrap();
    assert_eq!(report.files, 1);
    assert_eq!(report.matches.len(), 2);
    assert!(report.matches[0].complete);
    assert!(!report.matches[1].complete);
    assert!(!report.matches[1].rounds[0].has_end);
}

#[test]
fn cat1_malformed_extreme_timezone_offset_does_not_panic() {
    let tmp = TempDir::new("cat1-tz-overflow");
    let db = tmp.path().join("coach.sqlite");
    let log_path = tmp.path().join("WoWCombatLog-tz.txt");

    // Timezone offset that overflows `offset * 3600000` in i64
    let content = "\
12/1/2026 01:00:00.00099999999999999999  ARENA_MATCH_START,1505,42,2v2,1\r\n\
12/1/2026 01:00:01.000-8  ARENA_MATCH_START,1505,42,2v2,1\r\n\
12/1/2026 01:00:02.00099999999999999999  SPELL_CAST_SUCCESS,Player-0,\"P0\",0x511,0,Player-1,\"P1\",0x548,0,1,\"x\",1\r\n\
12/1/2026 01:00:03.000-99999999999999999  ARENA_MATCH_END,0,3,0,0\r\n\
12/1/2026 01:00:10.000-8  ARENA_MATCH_END,0,9,0,0\r\n";
    fs::write(&log_path, content).unwrap();

    let report = import(&log_path, &db).unwrap();
    assert_eq!(report.matches.len(), 1);
    assert!(report.matches[0].rounds[0].has_end);
}

#[test]
fn cat1_huge_multi_mb_log_and_huge_single_line_bounded_memory() {
    let tmp = TempDir::new("cat1-huge");
    let db = tmp.path().join("coach.sqlite");

    // 1) Multi-MB synthetic log (~6 MB) with valid matches at start and end.
    let big_log = tmp.path().join("WoWCombatLog-big.txt");
    {
        let mut f = fs::File::create(&big_log).unwrap();
        f.write_all(valid_2v2_log(1, "12.1.7", true).as_bytes())
            .unwrap();
        let filler = b"12/1/2026 01:10:00.000-8  SPELL_HEAL,Creature-0,\"NPC\",0x10a48,0,Creature-0,\"NPC\",0x10a48,0,1,\"Noise\",1,100,100,0,0,nil\r\n";
        for _ in 0..50_000 {
            f.write_all(filler).unwrap();
        }
        f.write_all(valid_2v2_log(2, "12.1.7", true).as_bytes())
            .unwrap();
    }
    let report = import(&big_log, &db).unwrap();
    assert_eq!(report.matches.len(), 2);

    // 2) Huge single line (10 MB without newline) followed by a valid match.
    // Must not OOM, hang, or corrupt byte offsets of the subsequent match.
    let huge_line_log = tmp.path().join("WoWCombatLog-hugeline.txt");
    {
        let mut f = fs::File::create(&huge_line_log).unwrap();
        let chunk = vec![b'A'; 1024 * 1024];
        for _ in 0..10 {
            f.write_all(&chunk).unwrap();
        }
        f.write_all(b"\r\n").unwrap();
        f.write_all(valid_2v2_log(3, "12.1.7", true).as_bytes())
            .unwrap();
    }
    let report2 = import(&huge_line_log, &db).unwrap();
    assert_eq!(report2.matches.len(), 3);
    let m3 = &report2.matches[2];
    assert!(m3.complete);
    assert_eq!(m3.result, Outcome::Win);
    // Verify recorded replay byte range actually points to ARENA_MATCH_START in the file.
    let raw = fs::read(&huge_line_log).unwrap();
    let r3 = &m3.rounds[0];
    let slice = &raw[r3.replay.start as usize..r3.replay.end as usize];
    assert!(
        std::str::from_utf8(slice)
            .unwrap()
            .contains("ARENA_MATCH_START,1505,42,2v2,1"),
        "replay offset after oversized line must stay aligned"
    );
}

#[test]
fn cat1_legacy_future_missing_version_headers_and_unusual_formats() {
    let tmp = TempDir::new("cat1-versions-unusual");
    let db = tmp.path().join("coach.sqlite");
    let log_path = tmp.path().join("WoWCombatLog-unusual.txt");

    // Legacy build, future build, missing timestamps, quoted commas, unclosed quotes, out-of-order timestamps, missing end.
    let mut content = String::new();
    // Legacy version header
    content.push_str(&valid_2v2_log(1, "9.2.7", true));
    // Future version header
    content.push_str(&valid_2v2_log(2, "15.0.0", true));
    // Unusual format lines inside a match without ARENA_MATCH_END
    content.push_str(
        "NO_TIMESTAMP_AT_ALL  ARENA_MATCH_START,1505,42,2v2,1\r\n\
         12/1/2026 03:00:00.000-8  COMBAT_LOG_VERSION,99\r\n\
         12/1/2026 03:00:01.000-8  ARENA_MATCH_START,1505,42,2v2,1\r\n\
         12/1/2026 03:00:01.000-8  COMBATANT_INFO,Player-0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,254,[],(0),[]\r\n\
         12/1/2026 03:00:01.000-8  COMBATANT_INFO,Player-1,1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,257,[],(0),[]\r\n\
         12/1/2026 03:00:45.000-8  SPELL_CAST_SUCCESS,Player-0,\"P,0\",0x511,0,Player-1,\"P,1\",0x548,0,19434,\"Aimed, Shot\",0x1\r\n\
         12/1/2026 03:00:10.000-8  SPELL_CAST_SUCCESS,Player-0,\"Unclosed Quote,0x511,0,Player-1,\"P1\",0x548,0,19434,\"Aimed Shot\",0x1\r\n\
         12/1/2026 02:59:50.000-8  SPELL_CAST_SUCCESS,Player-0,\"P0\",0x511,0,Player-1,\"P1\",0x548,0,19434,\"Before Start\",0x1\r\n",
    );
    fs::write(&log_path, content).unwrap();

    let report = import(&log_path, &db).unwrap();
    assert_eq!(report.matches.len(), 3);
    // Warnings for unsupported legacy, future, and unknown builds.
    assert!(report.warnings.iter().any(|w| w.contains("9.2.7")));
    assert!(report.warnings.iter().any(|w| w.contains("15.0.0")));
    assert!(report.warnings.iter().any(|w| w.contains("unknown")));

    // Out-of-order earlier timestamp (03:00:10 after 03:00:45) must not shrink duration_ms!
    let m3 = &report.matches[2];
    assert!(
        m3.duration_ms >= 44_000,
        "out-of-order event shrunk duration_ms to {}",
        m3.duration_ms
    );
}

#[test]
fn cat2_corrupt_sqlite_db_and_extreme_stored_values() {
    let tmp = TempDir::new("cat2-sqlite");

    // 1) Corrupt SQLite file (random non-SQLite bytes)
    let corrupt_db = tmp.path().join("corrupt.sqlite");
    fs::write(&corrupt_db, b"NOT A SQLITE DATABASE FILE AT ALL!!!").unwrap();
    assert!(load(&corrupt_db).is_err(), "corrupt sqlite must return Err");
    let log = tmp.path().join("WoWCombatLog-01.txt");
    fs::write(&log, valid_2v2_log(1, "12.1.7", true)).unwrap();
    assert!(
        import(&log, &corrupt_db).is_err(),
        "import into corrupt sqlite must return Err"
    );

    // 2) Extreme stored numeric values (duration_ms = u32::MAX, start = i64::MAX - 10)
    // in two Shuffle rounds sharing a roster must not panic with integer overflow on load().
    let extreme_db = tmp.path().join("extreme.sqlite");
    let _ = import(&log, &extreme_db).unwrap();
    let c = Connection::open(&extreme_db).unwrap();
    let row_json: String = c
        .query_row("SELECT data FROM rounds LIMIT 1", [], |r| r.get(0))
        .unwrap();
    let mut v1: serde_json::Value = serde_json::from_str(&row_json).unwrap();
    v1["start"] = serde_json::json!(i64::MAX - 10);
    v1["roster"] = serde_json::json!(12345u64);
    v1["round"]["id"] = serde_json::json!("extreme-1");
    v1["round"]["bracket"] = serde_json::json!("Shuffle");
    v1["round"]["duration_ms"] = serde_json::json!(u32::MAX);
    v1["round"]["has_end"] = serde_json::json!(false);

    let mut v2 = v1.clone();
    v2["start"] = serde_json::json!(i64::MAX - 5);
    v2["round"]["id"] = serde_json::json!("extreme-2");

    c.execute(
        "INSERT INTO rounds(id, version, quality, data) VALUES(?1, ?2, 1, ?3)",
        params!["extreme-1", RULE_VERSION, v1.to_string()],
    )
    .unwrap();
    c.execute(
        "INSERT INTO rounds(id, version, quality, data) VALUES(?1, ?2, 1, ?3)",
        params!["extreme-2", RULE_VERSION, v2.to_string()],
    )
    .unwrap();
    drop(c);

    let loaded = load(&extreme_db).unwrap();
    assert!(loaded.matches.len() >= 2);
}

#[test]
fn cat3_missing_dir_unicode_spaces_and_deep_paths() {
    let tmp = TempDir::new("cat3-paths");
    let db = tmp.path().join("coach.sqlite");

    // Non-existent logs dir -> warning, no panic
    let missing = tmp.path().join("does-not-exist");
    let r = import(&missing, &db).unwrap();
    assert_eq!(r.files, 0);
    assert!(!r.warnings.is_empty());

    // Unicode + spaces + special chars + deeply nested directory
    let deep = tmp
        .path()
        .join("Üñîçødé & Spâces (1)")
        .join("a")
        .join("b")
        .join("c")
        .join("Logs");
    fs::create_dir_all(&deep).unwrap();
    let log = deep.join("WoWCombatLog-日本語 (copy).txt");
    fs::write(&log, valid_2v2_log(4, "12.1.7", true)).unwrap();

    let r2 = import(tmp.path().join("Üñîçødé & Spâces (1)"), &db).unwrap();
    assert_eq!(r2.files, 1);
    assert_eq!(r2.matches.len(), 1);
    assert_eq!(r2.matches[0].result, Outcome::Win);
}

#[test]
fn cat7_repeated_imports_are_idempotent_and_prefer_higher_quality() {
    let tmp = TempDir::new("cat7-repeat");
    let db = tmp.path().join("coach.sqlite");
    let log_complete = tmp.path().join("WoWCombatLog-01.txt");
    let log_partial = tmp.path().join("WoWCombatLog-01-partial.txt");

    // 1) Import partial (no ARENA_MATCH_END) first.
    fs::write(&log_partial, valid_2v2_log(5, "12.1.7", false)).unwrap();
    let r_partial = import(&log_partial, &db).unwrap();
    assert_eq!(r_partial.matches.len(), 1);
    assert!(!r_partial.matches[0].complete);

    // 2) Import complete version of same match ID -> must upgrade cleanly without duplicating.
    fs::write(&log_complete, valid_2v2_log(5, "12.1.7", true)).unwrap();
    let r_full1 = import(&log_complete, &db).unwrap();
    assert_eq!(r_full1.matches.len(), 1);
    assert!(r_full1.matches[0].complete);
    assert_eq!(r_full1.records.overall.wins, 1);
    assert_eq!(r_full1.records.overall.n, 1);

    // 3) Re-import complete file 2 more times (3x total) via import_to_db + import -> strictly idempotent.
    import_to_db(&log_complete, &db).unwrap();
    let r_full3 = import(&log_complete, &db).unwrap();
    assert_eq!(r_full3.matches.len(), 1);
    assert_eq!(r_full3.records.overall.wins, 1);
    assert_eq!(r_full3.records.overall.n, 1);
    assert_eq!(r_full3.records.progress.len(), 1);
    assert_eq!(r_full3.records.progress[0].landed, 1);

    // 4) Re-importing the older/partial copy afterwards must NOT downgrade the complete match.
    let r_after_partial = import(&log_partial, &db).unwrap();
    assert_eq!(r_after_partial.matches.len(), 1);
    assert!(
        r_after_partial.matches[0].complete,
        "partial re-import must not overwrite higher-quality complete round"
    );
    assert_eq!(r_after_partial.records.overall.wins, 1);
}
