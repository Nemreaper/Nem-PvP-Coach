//! End-to-end CLI JSON wire compatibility and workspace release-gate checks.
use std::process::Command;

#[test]
fn cli_import_and_load_preserve_warnings_and_typed_wire_contract() {
    let dir = std::env::temp_dir().join(format!("mc-cli-wire-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let logs = dir.join("Logs");
    std::fs::create_dir_all(&logs).unwrap();
    let db = dir.join("coach.sqlite");

    // Unsupported build (12.2.0) triggers an additive typed_warning while keeping legacy warnings[].
    let log_text = concat!(
        "12/14/2026 01:00:00.000-8  COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.2.0\r\n",
        "12/14/2026 01:00:10.000-8  ARENA_MATCH_START,1505,42,3v3,1\r\n",
        "12/14/2026 01:00:10.000-8  COMBATANT_INFO,Player-0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,254,[(102402,126466,1)],(0,213691),[]\r\n",
        "12/14/2026 01:00:10.000-8  COMBATANT_INFO,Player-1,1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,256,[],[],[]\r\n",
        "12/14/2026 01:00:15.000-8  SPELL_CAST_SUCCESS,Player-0,\"Self\",0x511,0,Player-1,\"Enemy\",0x548,0,147362,\"Counter Shot\",1\r\n",
        "12/14/2026 01:01:00.000-8  ARENA_MATCH_END,0,50,1800,1790\r\n",
    );
    std::fs::write(logs.join("WoWCombatLog.txt"), log_text).unwrap();

    let bin = env!("CARGO_BIN_EXE_cli");

    // 1. Run CLI import mode.
    let import_out = Command::new(bin)
        .arg(&logs)
        .arg(&db)
        .output()
        .expect("run cli import");
    assert!(
        import_out.status.success(),
        "cli import failed: {}",
        String::from_utf8_lossy(&import_out.stderr)
    );
    let json: serde_json::Value =
        serde_json::from_slice(&import_out.stdout).expect("cli stdout must be valid JSON");

    // PC-N3: existing string `warnings` field remains populated alongside additive `typed_warnings`.
    let warnings = json["warnings"]
        .as_array()
        .expect("warnings array must stay present in CLI JSON");
    assert!(
        warnings
            .iter()
            .any(|w| w.as_str().is_some_and(|s| s.contains("12.2.0"))),
        "legacy warnings[] must retain unsupported-build string: {warnings:?}"
    );
    let typed_warnings = json["typed_warnings"]
        .as_array()
        .expect("typed_warnings array must be present in CLI JSON");
    assert!(
        !typed_warnings.is_empty(),
        "typed_warnings must carry structured unsupported-build entry"
    );
    assert_eq!(json["matches"][0]["bracket"], "3v3");

    // Wire JSON must deserialize cleanly back into `engine::Report`.
    let parsed: engine::Report =
        serde_json::from_value(json).expect("CLI JSON must round-trip into engine::Report");
    assert_eq!(parsed.matches.len(), 1);
    assert_eq!(parsed.matches[0].bracket, engine::Bracket::Arena3v3);
    assert!(parsed.typed_warnings.iter().any(|w| matches!(
        w,
        engine::ReportWarning::UnsupportedBuild { build, .. } if build == "12.2.0"
    )));

    // 2. Run CLI `--load` mode against the populated SQLite DB.
    let load_out = Command::new(bin)
        .arg("--load")
        .arg(&db)
        .output()
        .expect("run cli --load");
    assert!(
        load_out.status.success(),
        "cli --load failed: {}",
        String::from_utf8_lossy(&load_out.stderr)
    );
    let loaded: engine::Report =
        serde_json::from_slice(&load_out.stdout).expect("cli --load output must parse as Report");
    assert_eq!(loaded.matches.len(), 1);
    assert_eq!(loaded.warnings.len(), parsed.warnings.len());
    assert_eq!(loaded.typed_warnings.len(), parsed.typed_warnings.len());
    assert_eq!(
        loaded.matches[0].rounds[0].rules,
        (engine::RULE_VERSION, engine::DATA_REVISION)
    );
    // Verify additive Kick.target_participant round-trips cleanly across CLI JSON wire.
    assert!(
        loaded.matches[0].rounds[0].kicks[0]
            .target_participant
            .is_some(),
        "roster kick must populate additive target_participant in CLI JSON wire"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn churn_guard_legacy_spells_catalog_remains_present() {
    let manifest_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let spells_v1 = manifest_dir
        .join("..")
        .join("engine")
        .join("spells-v1.json");
    assert!(
        spells_v1.is_file(),
        "unrelated legacy app/engine/spells-v1.json must remain untouched"
    );
}
