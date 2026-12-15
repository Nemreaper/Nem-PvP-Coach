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
                    Ok(Cmd::Reset) => {
                        let _ = std::fs::remove_file(&st.db);
                        let _ = std::fs::remove_file(&st.manifest_path);
                        st.manifest.files.clear();
                        st.known.clear();
                        st.reset_watch();
                        st.sync(false);
                    }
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

impl State {
    fn send(&self, m: Msg) {
        let _ = self.out.send(m);
        self.ctx.request_repaint();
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
        let mut last = None;
        let mut errors = vec![];
        for (i, (path, size, modified)) in changed.iter().enumerate() {
            self.send(Msg::Progress { done: i, total });
            match engine::import(path, &self.db) {
                // The engine reports an unreadable file as a warning; keep it for a retry.
                Ok(r) if r.files == 0 => errors.push(format!(
                    "Could not read {}: {}",
                    path.file_name().unwrap_or_default().to_string_lossy(),
                    r.warnings
                        .last()
                        .map(|w| w.trim_start_matches(&format!("{}: ", path.display())))
                        .unwrap_or_default()
                )),
                Ok(r) => {
                    self.manifest
                        .files
                        .insert(path.to_string_lossy().to_string(), (*size, *modified));
                    last = Some(r);
                }
                Err(e) => errors.push(format!(
                    "Could not import {}: {e}",
                    path.file_name().unwrap_or_default().to_string_lossy()
                )),
            }
        }
        if let Ok(s) = serde_json::to_string(&self.manifest) {
            let _ = std::fs::write(&self.manifest_path, s);
        }
        self.retry = (!errors.is_empty()).then(|| Instant::now() + RETRY);
        match last {
            Some(mut report) => {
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
            None => self.send(Msg::Error(errors.join("\n"))),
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
            });
            if size < w.seen {
                w.at = 0;
                w.seen = 0;
            }
            if size > w.seen {
                w.seen = size;
                w.changed = now;
                let found = scan(&p, w.at, size);
                w.at = found.end;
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
    /// A death or an Arena Preparation aura.
    later: bool,
}

/// Look for markers in the complete lines of a byte range.
fn scan(path: &Path, from: u64, to: u64) -> Found {
    let mut found = Found {
        end: from,
        now: false,
        later: false,
    };
    let Ok(mut f) = File::open(path) else {
        return found;
    };
    if f.seek(SeekFrom::Start(from)).is_err() {
        return found;
    }
    let has = |hay: &[u8], needle: &[u8]| hay.windows(needle.len()).any(|w| w == needle);
    let mut left = to.saturating_sub(from);
    let mut buf = vec![0u8; 1 << 20];
    let mut carry: Vec<u8> = vec![];
    while left > 0 {
        let want = buf.len().min(left as usize);
        let Ok(n) = f.read(&mut buf[..want]) else {
            break;
        };
        if n == 0 {
            break;
        }
        left -= n as u64;
        carry.extend_from_slice(&buf[..n]);
        let Some(cut) = carry.iter().rposition(|b| *b == b'\n').map(|i| i + 1) else {
            continue;
        };
        let lines = &carry[..cut];
        found.now |= has(lines, b"ARENA_MATCH_END") || has(lines, b"ARENA_MATCH_START");
        found.later |= has(lines, b"UNIT_DIED") || has(lines, b",32727,");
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
        let all = scan(&p, 0, len);
        assert!(all.now && !all.later && all.end == len);
        // An unfinished line is left for the next look.
        let cut = scan(&p, 0, len - 3);
        assert!(!cut.now && cut.end == 5);
        // The file stays writable and deletable while we hold it open.
        std::fs::OpenOptions::new().append(true).open(&p).unwrap();
        drop(held);
        std::fs::remove_file(&p).unwrap();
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
}
