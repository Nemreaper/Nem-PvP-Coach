//! Background import and log watcher. Log files are only ever opened for reading,
//! with Windows' default share mode, so WoW can keep writing and deleting them.
use crate::paths::list_logs;
use eframe::egui;
use engine::Report;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    time::{Duration, Instant},
};

pub enum Cmd {
    Refresh,
    SetLogs(PathBuf),
    /// Forget the saved results and read every log again.
    Reset,
}

pub enum Msg {
    Progress {
        done: usize,
        total: usize,
    },
    Report {
        report: Box<Report>,
        changed: Vec<String>,
        auto: bool,
        files: usize,
    },
    Idle {
        files: usize,
    },
    /// Database and manifest were deleted; a fresh sync follows.
    ResetCleared,
    NoFolder,
    Error(String),
}

pub struct Worker {
    pub tx: Sender<Cmd>,
    pub rx: Receiver<Msg>,
}

#[derive(Default, Serialize, Deserialize)]
struct Manifest {
    rule: i32,
    #[serde(default)]
    data: u32,
    files: BTreeMap<String, (u64, u64)>,
}

struct Watch {
    /// Scanned up to here, always just after a complete line.
    at: u64,
    /// File size at the last look.
    seen: u64,
    changed: Instant,
    /// Since when a death or preparation aura has waited for an import.
    pending: Option<Instant>,
    /// Whether the scanner is currently between ARENA_MATCH_START and ARENA_MATCH_END.
    in_arena: bool,
}

/// The parts of a round that make a later import news: finished, ended, result.
pub type Sig = (bool, bool, engine::Outcome);

pub fn signature(r: &engine::Round) -> Sig {
    (r.complete, r.has_end, r.result)
}

/// Every wait has a fixed upper limit. A match end or round start is imported on the
/// next poll. A death or preparation aura waits for a quiet log, but never longer than
/// `MAX_WAIT`. A failed import is tried again after `RETRY`.
const POLL: Duration = Duration::from_millis(1500);
const QUIET: Duration = Duration::from_secs(4);
const MAX_WAIT: Duration = Duration::from_secs(8);
const RETRY: Duration = Duration::from_secs(5);
/// How far behind the end a new watch starts, to include a line still being written.
const TAIL: u64 = 4096;

struct State {
    ctx: egui::Context,
    out: Sender<Msg>,
    db: PathBuf,
    manifest_path: PathBuf,
    manifest: Manifest,
    logs: Option<PathBuf>,
    known: HashMap<String, Sig>,
    watch: HashMap<PathBuf, Watch>,
    retry: Option<Instant>,
    #[cfg(test)]
    db_loads: usize,
}

pub fn spawn(
    ctx: egui::Context,
    data: &Path,
    logs: Option<PathBuf>,
    known: HashMap<String, Sig>,
    watch: bool,
) -> Worker {
    let (tx, cmd_rx) = channel();
    let (out, rx) = channel();
    let db = data.join("coach.sqlite");
    let manifest_path = data.join("imported-files.json");
    let mut manifest: Manifest = std::fs::read_to_string(&manifest_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    let current = (engine::RULE_VERSION, engine::DATA_REVISION);
    if (manifest.rule, manifest.data) != current || !db.exists() {
        manifest = Manifest {
            rule: current.0,
            data: current.1,
            files: BTreeMap::new(),
        };
    }
    let mut st = State {
        ctx,
        out,
        db,
        manifest_path,
        manifest,
        logs,
        known,
        watch: HashMap::new(),
        retry: None,
        #[cfg(test)]
        db_loads: 0,
    };
    std::thread::Builder::new()
        .name("import".into())
        .spawn(move || {
            // Watch first, then import, so nothing written during an import is missed.
            st.reset_watch();
            st.sync(false);
            loop {
                match cmd_rx.recv_timeout(POLL) {
                    Ok(Cmd::Refresh) => {
                        st.reset_watch();
                        st.sync(false);
                    }
                    Ok(Cmd::SetLogs(p)) => {
                        st.logs = Some(p);
                        st.reset_watch();
                        st.sync(false);
                    }
                    Ok(Cmd::Reset) => st.reset(),
                    Err(RecvTimeoutError::Timeout) => {
                        if watch {
                            st.tick()
                        }
                    }
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
        })
        .expect("start import thread");
    Worker { tx, rx }
}

fn panic_payload_message(payload: Box<dyn std::any::Any + Send>) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "unexpected panic".to_string()
    }
}

fn import_file_isolated<F>(path: &Path, f: F) -> Result<engine::ImportSummary, String>
where
    F: FnOnce() -> engine::Result<engine::ImportSummary>,
{
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(Ok(summary)) if summary.files == 0 => Err(format!(
            "Could not read {name}: {}",
            summary
                .warnings
                .last()
                .map(|w| w.trim_start_matches(&format!("{}: ", path.display())))
                .unwrap_or_default()
        )),
        Ok(Ok(summary)) => Ok(summary),
        Ok(Err(e)) => Err(format!("Could not import {name}: {e}")),
        Err(payload) => Err(format!(
            "Importer panicked while reading {name}: {}",
            panic_payload_message(payload)
        )),
    }
}

fn remove_if_exists(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

impl State {
    fn send(&self, m: Msg) {
        let _ = self.out.send(m);
        self.ctx.request_repaint();
    }

    fn reset(&mut self) {
        // Delete the import manifest BEFORE the database so a partial failure can never
        // delete `coach.sqlite` while leaving a stale `imported-files.json` behind.
        if let Err(e) = remove_if_exists(&self.manifest_path) {
            self.send(Msg::Error(format!(
                "Could not remove {}: {e}",
                self.manifest_path.display()
            )));
            return;
        }
        self.manifest.files.clear();
        if let Err(e) = remove_if_exists(&self.db) {
            self.send(Msg::Error(format!(
                "Could not remove {}: {e}",
                self.db.display()
            )));
            return;
        }
        self.known.clear();
        self.send(Msg::ResetCleared);
        self.reset_watch();
        self.sync(false);
    }

    /// Import every log whose size or date changed since the last import.
    fn sync(&mut self, auto: bool) {
        let Some(logs) = self.logs.clone().filter(|l| l.is_dir()) else {
            self.send(Msg::NoFolder);
            return;
        };
        let files = list_logs(&logs);
        let changed: Vec<_> = files
            .iter()
            .filter(|(p, size, modified)| {
                self.manifest.files.get(&p.to_string_lossy().to_string())
                    != Some(&(*size, *modified))
            })
            .cloned()
            .collect();
        if changed.is_empty() {
            self.send(Msg::Idle { files: files.len() });
            return;
        }
        let total = changed.len();
        let mut imported_any = false;
        let mut errors = vec![];
        for (i, (path, size, modified)) in changed.iter().enumerate() {
            self.send(Msg::Progress { done: i, total });
            let db = &self.db;
            match import_file_isolated(path, || engine::import_to_db(path, db)) {
                Ok(summary) => {
                    self.manifest
                        .files
                        .insert(path.to_string_lossy().to_string(), (*size, *modified));
                    errors.extend(summary.warnings);
                    imported_any = true;
                }
                Err(msg) => errors.push(msg),
            }
        }
        if let Ok(s) = serde_json::to_string(&self.manifest) {
            let _ = crate::logger_addon::write_atomic(&self.manifest_path, &s);
        }
        self.retry = (!errors.is_empty()).then(|| Instant::now() + RETRY);
        if !imported_any {
            self.send(Msg::Error(errors.join("\n")));
            return;
        }
        #[cfg(test)]
        {
            self.db_loads += 1;
        }
        let loaded = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            engine::load(&self.db)
        }));
        match loaded {
            Ok(Ok(mut report)) => {
                let mut fresh = vec![];
                for r in report.matches.iter().flat_map(|m| &m.rounds) {
                    let sig = signature(r);
                    if self.known.insert(r.id.clone(), sig) != Some(sig) {
                        fresh.push(r.id.clone());
                    }
                }
                report.warnings.extend(errors);
                report.files = files.len();
                self.send(Msg::Report {
                    report: Box::new(report),
                    changed: fresh,
                    auto,
                    files: files.len(),
                });
            }
            Ok(Err(e)) => {
                errors.push(format!("Could not read saved results: {e}"));
                self.send(Msg::Error(errors.join("\n")));
            }
            Err(payload) => {
                errors.push(format!(
                    "Importer panicked while reading saved results: {}",
                    panic_payload_message(payload)
                ));
                self.send(Msg::Error(errors.join("\n")));
            }
        }
    }

    fn reset_watch(&mut self) {
        self.watch.clear();
        if let Some(logs) = &self.logs {
            for (p, size, _) in list_logs(logs) {
                self.watch.insert(
                    p,
                    Watch {
                        at: size.saturating_sub(TAIL),
                        seen: size,
                        changed: Instant::now(),
                        pending: None,
                        in_arena: false,
                    },
                );
            }
        }
    }

    /// Look for new match ends, round starts, deaths and preparation auras, and import
    /// when one is due. A new log file counts as due after the same bounded wait.
    fn tick(&mut self) {
        let Some(logs) = self.logs.clone().filter(|l| l.is_dir()) else {
            return;
        };
        let now = Instant::now();
        let mut ready = self.retry.is_some_and(|t| now >= t);
        for (p, size, _) in list_logs(&logs) {
            let w = self.watch.entry(p.clone()).or_insert(Watch {
                at: 0,
                seen: 0,
                changed: now,
                pending: Some(now),
                in_arena: false,
            });
            if size < w.seen {
                w.at = 0;
                w.seen = 0;
                w.in_arena = false;
            }
            if size > w.seen {
                w.seen = size;
                w.changed = now;
                let found = scan(&p, w.at, size, w.in_arena);
                w.at = found.end;
                w.in_arena = found.in_arena;
                ready |= found.now;
                if found.later {
                    w.pending.get_or_insert(now);
                }
            }
            ready |= w.pending.is_some_and(|since| {
                now.duration_since(w.changed) >= QUIET || now.duration_since(since) >= MAX_WAIT
            });
        }
        if ready {
            // One import reads every changed file, so nothing is left waiting.
            for w in self.watch.values_mut() {
                w.pending = None;
            }
            self.retry = None;
            self.sync(true);
        }
    }
}

struct Found {
    /// Just after the last complete line that was looked at.
    end: u64,
    /// A match end or a round start.
    now: bool,
    /// A death inside an arena or an Arena Preparation aura.
    later: bool,
    /// Whether the scanner ended between ARENA_MATCH_START and ARENA_MATCH_END.
    in_arena: bool,
}

/// Look for markers in the complete lines of a byte range.
fn scan(path: &Path, from: u64, to: u64, in_arena: bool) -> Found {
    let mut found = Found {
        end: from,
        now: false,
        later: false,
        in_arena,
    };
    let Ok(mut f) = File::open(path) else {
        return found;
    };
    if f.seek(SeekFrom::Start(from)).is_err() {
        return found;
    }
    const MAX_SCAN_LINE_BYTES: usize = 4 * 1024 * 1024;
    let has = |hay: &[u8], needle: &[u8]| hay.windows(needle.len()).any(|w| w == needle);
    let mut left = to.saturating_sub(from);
    let mut buf = vec![0u8; 1 << 20];
    let mut carry: Vec<u8> = vec![];
    let mut skipping_oversized: u64 = 0;
    while left > 0 {
        let want = buf.len().min(left as usize);
        let Ok(n) = f.read(&mut buf[..want]) else {
            break;
        };
        if n == 0 {
            break;
        }
        left -= n as u64;
        let mut slice = &buf[..n];
        if skipping_oversized > 0 {
            if let Some(pos) = slice.iter().position(|&b| b == b'\n') {
                found.end += skipping_oversized + (pos as u64) + 1;
                skipping_oversized = 0;
                slice = &slice[pos + 1..];
            } else {
                skipping_oversized += slice.len() as u64;
                continue;
            }
        }
        carry.extend_from_slice(slice);
        let Some(cut) = carry.iter().rposition(|b| *b == b'\n').map(|i| i + 1) else {
            if carry.len() > MAX_SCAN_LINE_BYTES {
                skipping_oversized = carry.len() as u64;
                carry.clear();
            }
            continue;
        };
        let lines = &carry[..cut];
        for line in lines.split(|&b| b == b'\n') {
            if line.is_empty() || line.len() > MAX_SCAN_LINE_BYTES {
                continue;
            }
            if has(line, b"ARENA_MATCH_START") {
                found.now = true;
                found.in_arena = true;
            } else if has(line, b"ARENA_MATCH_END") {
                found.now = true;
                found.in_arena = false;
            } else if has(line, b",32727,") || (found.in_arena && has(line, b"UNIT_DIED")) {
                found.later = true;
            }
        }
        found.end += cut as u64;
        carry.drain(..cut);
    }
    found
}

/// Made-up log lines for the tests.
#[cfg(test)]
pub(crate) mod testlog {
    pub fn line(sec: u32, body: &str) -> String {
        format!(
            "12/1/2026 01:{:02}:{:02}.000-8  {body}\r\n",
            sec / 60,
            sec % 60
        )
    }

    /// One made-up Shuffle round: start, six combatants, then (later) a death.
    pub fn round_start(sec: u32, n: usize) -> String {
        let allies = [[1, 2], [1, 3], [2, 4], [3, 5], [4, 5], [1, 5]][n];
        let mut log = line(sec, "ARENA_MATCH_START,1505,42,Rated Solo Shuffle,1");
        for (i, spec) in [254, 260, 264, 264, 103, 267].iter().enumerate() {
            let team = u8::from(i != 0 && !allies.contains(&i));
            log += &line(
                sec,
                &format!(
                    "COMBATANT_INFO,Player-{i},{team},{}{spec},[(102402,126466,1)],(0,213691),[]",
                    "0,".repeat(22)
                ),
            );
        }
        // The local player is recognised from an event with their own unit flags.
        log + &line(
            sec,
            "SPELL_CAST_SUCCESS,Player-0,\"P0\",0x511,0,0000,nil,0,0,1,\"x\",1",
        )
    }

    pub fn death(sec: u32, n: usize, win: bool) -> String {
        let allies = [[1, 2], [1, 3], [2, 4], [3, 5], [4, 5], [1, 5]][n];
        let dead = if win {
            (1..6).find(|i| !allies.contains(i)).unwrap()
        } else {
            0
        };
        let flags = if dead == 0 { "0x511" } else { "0x548" };
        line(
            sec,
            &format!("UNIT_DIED,0,nil,0,0,Player-{dead},\"P{dead}\",{flags},0,0"),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::testlog::{death, line, round_start};
    use super::*;
    use std::io::Write;
    use std::sync::mpsc::Receiver;
    #[test]
    fn scan_finds_markers_without_locking() {
        let p = std::env::temp_dir().join(format!("mc-scan-{}.txt", std::process::id()));
        std::fs::write(
            &p,
            "a,b\r\n12/1/2026 01:00:00.000-8  ARENA_MATCH_END,0,40,0,0\r\n",
        )
        .unwrap();
        let held = File::open(&p).unwrap();
        let len = std::fs::metadata(&p).unwrap().len();
        let all = scan(&p, 0, len, false);
        assert!(all.now && !all.later && all.end == len);
        // An unfinished line is left for the next look.
        let cut = scan(&p, 0, len - 3, false);
        assert!(!cut.now && cut.end == 5);
        // The file stays writable and deletable while we hold it open.
        std::fs::OpenOptions::new().append(true).open(&p).unwrap();
        drop(held);
        std::fs::remove_file(&p).unwrap();
    }

    #[test]
    fn p10_unit_died_only_sets_later_between_arena_markers() {
        let p = std::env::temp_dir().join(format!("mc-scan-p10-{}.txt", std::process::id()));
        // Outside arena (before start and after end): UNIT_DIED must leave `later == false`.
        let outside = line(1, "UNIT_DIED,0,nil,0,0,Creature-0,\"Mob\",0x10a48,0,0");
        std::fs::write(&p, &outside).unwrap();
        let len = std::fs::metadata(&p).unwrap().len();
        let f_out = scan(&p, 0, len, false);
        assert!(!f_out.later, "UNIT_DIED outside arena must not set later");
        assert!(!f_out.in_arena);

        // Start arena -> inside arena -> UNIT_DIED sets `later == true`.
        let inside = line(10, "ARENA_MATCH_START,1505,42,3v3,1")
            + &line(20, "UNIT_DIED,0,nil,0,0,Player-1,\"P1\",0x548,0,0");
        std::fs::write(&p, &inside).unwrap();
        let len2 = std::fs::metadata(&p).unwrap().len();
        let f_in = scan(&p, 0, len2, false);
        assert!(f_in.now && f_in.later && f_in.in_arena);

        // Incremental scan continuing while `in_arena == true` sees UNIT_DIED as due.
        let death_only = line(30, "UNIT_DIED,0,nil,0,0,Player-2,\"P2\",0x548,0,0");
        std::fs::write(&p, &death_only).unwrap();
        let len3 = std::fs::metadata(&p).unwrap().len();
        let f_inc = scan(&p, 0, len3, true);
        assert!(f_inc.later && f_inc.in_arena);

        // After ARENA_MATCH_END, subsequent UNIT_DIED outside arena leaves `later == false`.
        let after_end = line(40, "ARENA_MATCH_END,0,30,0,0")
            + &line(50, "UNIT_DIED,0,nil,0,0,Creature-0,\"Mob\",0x10a48,0,0");
        std::fs::write(&p, &after_end).unwrap();
        let len4 = std::fs::metadata(&p).unwrap().len();
        let f_after = scan(&p, 0, len4, true);
        assert!(f_after.now && !f_after.later && !f_after.in_arena);

        std::fs::remove_file(&p).unwrap();
    }

    #[test]
    fn p8_worker_multi_file_sync_performs_one_db_load() {
        let dir = std::env::temp_dir().join(format!("mc-worker-p8-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let logs = dir.join("Logs");
        std::fs::create_dir_all(&logs).unwrap();
        for h in 1..=3u32 {
            let body = format!(
                "12/1/2026 {h:02}:00:00.000-8  COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7\r\n\
                 12/1/2026 {h:02}:00:01.000-8  ARENA_MATCH_START,1505,42,3v3,1\r\n\
                 12/1/2026 {h:02}:01:00.000-8  ARENA_MATCH_END,0,59,0,0\r\n"
            );
            std::fs::write(logs.join(format!("WoWCombatLog-{h:02}.txt")), body).unwrap();
        }

        let (mut st, rx) = state(&dir);
        st.sync(false);
        assert_eq!(
            st.db_loads, 1,
            "sync across 3 changed files must perform exactly one DB load"
        );
        let reports = drain(&rx);
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].1.matches.len(), 3);
        assert!(st.manifest_path.is_file());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn p9_import_file_isolated_catches_panics_per_file() {
        let bad_path = Path::new("WoWCombatLog-bad.txt");
        let err = import_file_isolated(bad_path, || panic!("simulated parser bug"))
            .expect_err("panic must be captured as Err");
        assert!(err.contains("WoWCombatLog-bad.txt"));
        assert!(err.contains("simulated parser bug"));

        let good_path = Path::new("WoWCombatLog-good.txt");
        let ok = import_file_isolated(good_path, || {
            Ok(engine::ImportSummary {
                files: 1,
                warnings: vec![],
            })
        })
        .expect("subsequent file must still succeed");
        assert_eq!(ok.files, 1);
    }

    #[cfg(windows)]
    #[test]
    fn p14_reset_reports_remove_file_error_when_db_is_locked() {
        use std::os::windows::fs::OpenOptionsExt;

        let dir = std::env::temp_dir().join(format!("mc-worker-p14-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let logs = dir.join("Logs");
        std::fs::create_dir_all(&logs).unwrap();

        let (mut st, rx) = state(&dir);
        std::fs::write(&st.db, b"locked-db").unwrap();
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(&st.db)
            .unwrap();

        st.reset();
        let err_msg = rx
            .try_iter()
            .find_map(|m| match m {
                Msg::Error(e) => Some(e),
                _ => None,
            })
            .expect("locked database on Reset must emit Msg::Error");
        assert!(
            err_msg.contains("Could not remove"),
            "unexpected reset error: {err_msg}"
        );

        drop(lock);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn n1_reset_deletes_manifest_before_db_and_recovers_on_retry() {
        use std::os::windows::fs::OpenOptionsExt;

        let dir = std::env::temp_dir().join(format!("mc-worker-n1-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let logs = dir.join("Logs");
        std::fs::create_dir_all(&logs).unwrap();
        let body = "12/1/2026 01:00:00.000-8  COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7\r\n\
                    12/1/2026 01:00:01.000-8  ARENA_MATCH_START,1505,42,3v3,1\r\n\
                    12/1/2026 01:01:00.000-8  ARENA_MATCH_END,0,59,0,0\r\n";
        std::fs::write(logs.join("WoWCombatLog-01.txt"), body).unwrap();

        let (mut st, rx) = state(&dir);
        st.sync(false);
        assert_eq!(drain(&rx).len(), 1);
        assert!(st.db.is_file() && st.manifest_path.is_file());

        // 1. If manifest removal fails, DB must remain intact on disk (no orphaned manifest).
        let manifest_lock = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(&st.manifest_path)
            .unwrap();
        st.reset();
        let err1 = rx
            .try_iter()
            .find_map(|m| match m {
                Msg::Error(e) => Some(e),
                _ => None,
            })
            .expect("locked manifest on Reset must emit Msg::Error");
        assert!(err1.contains("imported-files.json"), "{err1}");
        assert!(st.db.is_file(), "DB must not be deleted when manifest delete fails");
        drop(manifest_lock);

        // 2. If DB removal fails after manifest removal, manifest is already gone & cleared
        // in memory while DB stays intact.
        let db_lock = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(&st.db)
            .unwrap();
        st.reset();
        let err2 = rx
            .try_iter()
            .find_map(|m| match m {
                Msg::Error(e) => Some(e),
                _ => None,
            })
            .expect("locked DB on Reset must emit Msg::Error");
        assert!(err2.contains("coach.sqlite"), "{err2}");
        assert!(!st.manifest_path.exists(), "manifest must be deleted before DB");
        assert!(st.manifest.files.is_empty());
        assert!(st.db.is_file());
        drop(db_lock);

        // 3. Once unlocked, retrying Reset clears DB, emits ResetCleared, and re-imports logs.
        st.reset();
        let msgs: Vec<Msg> = rx.try_iter().collect();
        assert!(
            msgs.iter().any(|m| matches!(m, Msg::ResetCleared)),
            "successful Reset must emit Msg::ResetCleared"
        );
        let report = msgs
            .into_iter()
            .find_map(|m| match m {
                Msg::Report { report, .. } => Some(report),
                _ => None,
            })
            .expect("successful Reset must re-import logs");
        assert_eq!(report.matches.len(), 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    fn state(dir: &Path) -> (State, Receiver<Msg>) {
        let (out, rx) = channel();
        let st = State {
            ctx: egui::Context::default(),
            out,
            db: dir.join("coach.sqlite"),
            manifest_path: dir.join("imported-files.json"),
            manifest: Manifest::default(),
            logs: Some(dir.join("Logs")),
            known: HashMap::new(),
            watch: HashMap::new(),
            retry: None,
            db_loads: 0,
        };
        (st, rx)
    }

    /// Rounds found changed and complete in the reports so far.
    fn drain(rx: &Receiver<Msg>) -> Vec<(Vec<String>, Box<Report>)> {
        rx.try_iter()
            .filter_map(|m| match m {
                Msg::Report {
                    changed, report, ..
                } => Some((changed, report)),
                _ => None,
            })
            .collect()
    }

    /// A six-round Shuffle and then a 3v3, written while the app is open, with a line
    /// added every second the whole time. The clock is real, so this takes a while.
    #[test]
    fn a_growing_log_is_imported_without_waiting_for_quiet() {
        let dir = std::env::temp_dir().join(format!("mc-grow-{}", std::process::id()));
        let logs = dir.join("Logs");
        std::fs::create_dir_all(&logs).unwrap();
        let path = logs.join("WoWCombatLog.txt");
        std::fs::write(
            &path,
            line(
                0,
                "COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7",
            ),
        )
        .unwrap();
        let (mut st, rx) = state(&dir);
        st.reset_watch();
        let mut log = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        // Append, then keep writing once a second and polling until a report arrives.
        let mut put = |st: &mut State, at: u32, text: String, limit: u32| {
            log.write_all(text.as_bytes()).unwrap();
            for waited in 0..=limit {
                st.tick();
                let got = drain(&rx);
                if let Some(last) = got.into_iter().last() {
                    return (waited, last);
                }
                std::thread::sleep(Duration::from_secs(1));
                log.write_all(
                    line(
                        at + waited + 1,
                        "SPELL_CAST_SUCCESS,Player-1,\"P1\",0x512,0,0000,nil,0,0,1,\"x\",1",
                    )
                    .as_bytes(),
                )
                .unwrap();
            }
            panic!("no report within {limit} s of writing");
        };
        let wins = [true, false, true, true, false, true];
        for (n, &win) in wins.iter().enumerate().take(5) {
            let t = 100 * n as u32;
            put(&mut st, t, round_start(t, n), 0);
            // A death waits for quiet, which never comes here: the upper limit applies.
            let (waited, _) = put(
                &mut st,
                t + 60,
                death(t + 60, n, win),
                MAX_WAIT.as_secs() as u32 + 1,
            );
            assert!(waited >= 7, "{waited}");
        }
        // Part of round six is seen first: no result for it yet.
        let (_, (_, partial)) = put(&mut st, 500, round_start(500, 5), 0);
        let m = partial.matches.last().unwrap();
        assert_eq!((m.rounds.len(), m.complete), (6, false));
        assert!(!m.rounds[5].complete);
        let sixth = m.rounds[5].id.clone();
        // Its death and the match end arrive, and a 3v3 starts directly after.
        let end = death(560, 5, wins[5])
            + &line(570, "ARENA_MATCH_END,0,300,0,0")
            + &line(571, "ARENA_MATCH_START,1505,42,3v3,1");
        let (waited, (changed, report)) = put(&mut st, 571, end, 0);
        assert_eq!(waited, 0);
        assert!(changed.contains(&sixth), "the finished round is news");
        assert_eq!(report.matches.len(), 2);
        let shuffle = &report.matches[0];
        assert!(shuffle.complete);
        assert_eq!(shuffle.result, engine::Outcome::Win);
        let (waited, (changed, report)) =
            put(&mut st, 700, line(700, "ARENA_MATCH_END,0,100,0,0"), 0);
        let arena = &report.matches[1];
        assert_eq!(
            (waited, arena.bracket.as_str(), arena.rounds[0].has_end),
            (0, "3v3", true)
        );
        assert_eq!(changed, std::slice::from_ref(&arena.id));
        drop(log);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn breakit_cat1_cat2_cat7_scan_huge_line_corrupt_manifest_and_repeated_sync() {
        let dir = std::env::temp_dir().join(format!("mc-breakit-worker-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let logs = dir.join("Logs");
        std::fs::create_dir_all(&logs).unwrap();

        // 1) scan() on a 6 MB single line with no newline followed by ARENA_MATCH_END must not hang or OOM
        let huge_path = logs.join("WoWCombatLog-huge.txt");
        {
            let mut f = std::fs::File::create(&huge_path).unwrap();
            let chunk = vec![b'X'; 1024 * 1024];
            for _ in 0..6 {
                f.write_all(&chunk).unwrap();
            }
            f.write_all(b"\r\n12/1/2026 01:00:00.000-8  ARENA_MATCH_END,0,40,0,0\r\n")
                .unwrap();
        }
        let len = std::fs::metadata(&huge_path).unwrap().len();
        let found = scan(&huge_path, 0, len, true);
        assert!(found.now && !found.in_arena && found.end == len);
        std::fs::remove_file(&huge_path).unwrap();

        // 2) Corrupt / truncated imported-files.json & repeated 3x sync -> idempotent, zero duplicates
        let log_path = logs.join("WoWCombatLog-01.txt");
        let body = "12/1/2026 01:00:00.000-8  COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7\r\n\
                    12/1/2026 01:00:01.000-8  ARENA_MATCH_START,1505,42,3v3,1\r\n\
                    12/1/2026 01:01:00.000-8  ARENA_MATCH_END,0,59,0,0\r\n";
        std::fs::write(&log_path, body).unwrap();
        std::fs::write(dir.join("imported-files.json"), b"{truncated manifest").unwrap();

        let (mut st, rx) = state(&dir);
        st.sync(false);
        let r1 = drain(&rx);
        assert_eq!(r1.len(), 1);
        assert_eq!(r1[0].1.matches.len(), 1);

        // Second sync with unchanged file -> Idle (no re-import)
        st.sync(false);
        assert!(rx.try_iter().any(|m| matches!(m, Msg::Idle { files: 1 })));

        // Third sync after wiping manifest -> re-imports same file idempotently, still 1 match
        st.manifest.files.clear();
        st.sync(false);
        let r3 = drain(&rx);
        assert_eq!(r3.len(), 1);
        assert_eq!(r3[0].1.matches.len(), 1);

        // 3) Corrupt coach.sqlite during sync -> surfaces Msg::Error cleanly without panicking
        std::fs::write(&st.db, b"CORRUPT SQLITE BYTES").unwrap();
        st.manifest.files.clear();
        st.sync(false);
        assert!(
            rx.try_iter().any(|m| matches!(m, Msg::Error(_))),
            "corrupt sqlite must emit Msg::Error"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn breakit_f3_scan_enforces_4mib_line_cap_and_preserves_subsequent_markers() {
        let p = std::env::temp_dir().join(format!("mc-scan-f3-cap-{}.txt", std::process::id()));
        let _ = std::fs::remove_file(&p);

        // Single line > 4 MiB ending with ARENA_MATCH_END: with the 4 MiB cap enforced,
        // scan() must skip this oversized line (leaving in_arena=true, now=false) while
        // advancing found.end accurately to EOF. Reverting to unbounded carry matches
        // ARENA_MATCH_END and fails this assertion.
        {
            let mut f = std::fs::File::create(&p).unwrap();
            let chunk = vec![b'X'; 1024 * 1024];
            for _ in 0..5 {
                f.write_all(&chunk).unwrap();
            }
            f.write_all(b"  ARENA_MATCH_END,0,40,0,0\r\n").unwrap();
        }
        let len1 = std::fs::metadata(&p).unwrap().len();
        let found1 = scan(&p, 0, len1, true);
        assert!(
            !found1.now && found1.in_arena && found1.end == len1,
            "oversized >4 MiB line must be skipped by scan() cap, got now={} in_arena={} end={}/{len1}",
            found1.now,
            found1.in_arena,
            found1.end
        );

        // A normal-sized marker line immediately after the oversized line must still be detected.
        {
            let mut f = std::fs::OpenOptions::new().append(true).open(&p).unwrap();
            f.write_all(b"12/1/2026 01:00:00.000-8  ARENA_MATCH_END,0,40,0,0\r\n")
                .unwrap();
        }
        let len2 = std::fs::metadata(&p).unwrap().len();
        let found2 = scan(&p, 0, len2, true);
        assert!(found2.now && !found2.in_arena && found2.end == len2);

        let _ = std::fs::remove_file(&p);
    }
}
