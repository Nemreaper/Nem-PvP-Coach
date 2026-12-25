use engine::{MAX_COMBAT_LOG_DEPTH, is_combat_log_name, list_combat_logs};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("nem-loglist-{tag}-{}-{seq}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn canonical_combat_log_lister_enforces_depth_4_and_filters_names() {
    assert_eq!(MAX_COMBAT_LOG_DEPTH, 4);
    assert!(is_combat_log_name("WoWCombatLog-01.txt"));
    assert!(is_combat_log_name("Archive-WoWCombatLog-01.TXT"));
    assert!(!is_combat_log_name("Client.log"));
    assert!(!is_combat_log_name("WoWCombatLog-01.zip"));

    let root = temp_dir("depth");
    let d0 = root.join("WoWCombatLog-root.txt");
    let d4_dir = root.join("a").join("b").join("c").join("d");
    let d5_dir = d4_dir.join("e");
    fs::create_dir_all(&d5_dir).unwrap();
    let d4 = d4_dir.join("Archive-WoWCombatLog-d4.txt");
    let d5 = d5_dir.join("WoWCombatLog-d5.txt");
    let ignored = root.join("not-a-log.txt");

    fs::write(&d0, b"hello").unwrap();
    fs::write(&d4, b"world!!").unwrap();
    fs::write(&d5, b"too-deep").unwrap();
    fs::write(&ignored, b"ignore").unwrap();

    let listed = list_combat_logs(&root).unwrap();
    let paths: Vec<PathBuf> = listed.iter().map(|f| f.path.clone()).collect();
    assert_eq!(paths, vec![d0.clone(), d4.clone()]);
    assert_eq!(listed[0].size, 5);
    assert_eq!(listed[1].size, 7);

    // Missing root directory returns Err so callers can surface a warning.
    assert!(list_combat_logs(&root.join("missing")).is_err());

    let _ = fs::remove_dir_all(&root);
}
