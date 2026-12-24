use super::*;
use parse::Stored;
use rusqlite::{Connection, params};
use std::borrow::Borrow;

#[cfg(test)]
thread_local! {
    static READ_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Result of writing one or more log files into SQLite without loading the full `Report`.
#[derive(Default, Clone, Debug)]
pub struct ImportSummary {
    pub files: usize,
    pub warnings: Vec<String>,
}
fn list(dir: &Path, files: &mut Vec<PathBuf>) -> Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        if ty.is_dir() {
            list(&entry.path(), files)?;
        } else if ty.is_file() {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if (name.starts_with("wowcombatlog") || name.starts_with("archive-wowcombatlog"))
                && name.ends_with(".txt")
            {
                files.push(entry.path())
            }
        }
    }
    Ok(())
}
fn connect(db: &Path) -> Result<Connection> {
    let c = Connection::open(db)?;
    c.execute_batch("CREATE TABLE IF NOT EXISTS rounds(id TEXT,version INTEGER,quality INTEGER,data TEXT,PRIMARY KEY(id,version))")?;
    Ok(c)
}
fn import_into(c: &mut Connection, root: &Path) -> Result<ImportSummary> {
    let mut files = vec![];
    let mut warnings = vec![];
    if root.is_file() {
        files.push(root.to_path_buf())
    } else if let Err(e) = list(root, &mut files) {
        warnings.push(e.to_string())
    }
    files.sort();
    let tx = c.transaction()?;
    let mut scanned = 0;
    for file in files {
        let rows = match parse::parse(&file) {
            Ok(v) => v,
            Err(e) => {
                warnings.push(format!("{}: {e}", file.display()));
                continue;
            }
        };
        scanned += 1;
        for s in rows {
            let r = &s.round;
            let quality = (i64::from(r.has_end) << 52)
                + (i64::from(r.complete) << 51)
                + (i64::from(r.own.id != 0) << 50)
                + (r.replay.end - r.replay.start) as i64;
            tx.execute(
                "INSERT INTO rounds VALUES(?1,?2,?3,?4) ON CONFLICT(id,version) DO UPDATE SET quality=excluded.quality,data=excluded.data WHERE excluded.quality>=rounds.quality",
                params![r.id, RULE_VERSION, quality, serde_json::to_string(&s)?],
            )?;
        }
    }
    tx.commit()?;
    Ok(ImportSummary {
        files: scanned,
        warnings,
    })
}

/// Parse and persist logs into the database without reading back the full `Report`.
/// Multi-file callers can write all changed logs first and perform a single `load` at the end.
pub fn import_to_db(logs: impl AsRef<Path>, db: impl AsRef<Path>) -> Result<ImportSummary> {
    let mut c = connect(db.as_ref())?;
    import_into(&mut c, logs.as_ref())
}

/// Refresh the database from a Logs tree or one file. Read errors appear in warnings.
pub fn import(logs: impl AsRef<Path>, db: impl AsRef<Path>) -> Result<Report> {
    let mut c = connect(db.as_ref())?;
    let summary = import_into(&mut c, logs.as_ref())?;
    let mut report = read(&c)?;
    report.files = summary.files;
    report.warnings.extend(summary.warnings);
    Ok(report)
}
/// Load previously imported matches without accessing the log files.
pub fn load(db: impl AsRef<Path>) -> Result<Report> {
    read(&connect(db.as_ref())?)
}
const MIN_FALLBACK_VERSION: i32 = 5;

fn read(c: &Connection) -> Result<Report> {
    #[cfg(test)]
    READ_CALLS.with(|n| n.set(n.get() + 1));
    let mut query = c.prepare(
        "SELECT version, data FROM rounds r \
         WHERE version = (SELECT max(version) FROM rounds \
                          WHERE id = r.id AND version BETWEEN ?1 AND ?2)",
    )?;
    let mut rows = vec![];
    let mut skipped = 0usize;
    let mut older_shown = 0usize;
    for row in query.query_map(params![MIN_FALLBACK_VERSION, RULE_VERSION], |r| {
        Ok((r.get::<_, i32>(0)?, r.get::<_, String>(1)?))
    })? {
        match row
            .ok()
            .and_then(|(ver, s)| serde_json::from_str::<Stored>(&s).ok().map(|st| (ver, st)))
        {
            Some((ver, mut stored)) => {
                if stored.round.rules.0 == 0 {
                    stored.round.rules = (ver, 0);
                } else if stored.round.rules.0 != ver {
                    stored.round.rules.0 = ver;
                }
                if ver < RULE_VERSION {
                    older_shown += 1;
                }
                rows.push(stored);
            }
            None => skipped += 1,
        }
    }
    rows.sort_by_key(|r| r.start);
    let mut matches: Vec<Match> = vec![];
    let mut previous = (0, 0);
    for s in rows {
        let mut r = s.round;
        crate::analyze::mark_situational(&mut r);
        let join = r.bracket == "Shuffle"
            && s.roster != 0
            && s.roster == previous.0
            && s.start.saturating_sub(previous.1) < 300000
            && matches.last().is_some_and(|m| {
                m.bracket == r.bracket
                    && m.rounds.len() < 6
                    && m.rounds[0].map_id == r.map_id
                    && !m.rounds.last().unwrap().has_end
            });
        previous = (s.roster, s.start.saturating_add(i64::from(r.duration_ms)));
        if !join {
            matches.push(Match {
                id: r.id.clone(),
                date: r.date.clone(),
                bracket: r.bracket.clone(),
                map: r.map.clone(),
                own: r.own.clone(),
                ..Default::default()
            });
        }
        let m = matches.last_mut().unwrap();
        m.duration_ms = m.duration_ms.saturating_add(r.duration_ms);
        m.rounds.push(r);
    }
    for m in &mut matches {
        let first = &m.rounds[0];
        if m.bracket == "Shuffle" {
            m.complete = m.rounds.len() == 6
                && m.rounds.last().unwrap().has_end
                && m.rounds
                    .iter()
                    .all(|r| matches!(r.result, Outcome::Win | Outcome::Loss));
            let wins = m.rounds.iter().filter(|r| r.result == Outcome::Win).count();
            m.reason = format!("{} of 6 rounds recorded, {wins} won.", m.rounds.len());
            if m.complete {
                m.result = match wins.cmp(&3) {
                    std::cmp::Ordering::Equal => Outcome::Draw,
                    std::cmp::Ordering::Less => Outcome::Loss,
                    _ => Outcome::Win,
                };
            }
        } else {
            m.complete = first.complete;
            m.result = first.result;
            m.reason = first.reason.clone();
        }
        for (i, r) in m.rounds.iter_mut().enumerate() {
            for d in &mut r.death_findings {
                d.finding.round = i + 1;
            }
            for f in &r.findings {
                let mut f = f.clone();
                f.round = i + 1;
                m.findings.push(f);
            }
        }
        m.findings.sort_by_key(|f| {
            (
                m.rounds[f.round - 1]
                    .death_findings
                    .iter()
                    .find(|d| d.actor.side == Side::Owner && d.finding.fact == f.fact)
                    .map_or(3, |d| d.rule as u8),
                !f.fact.contains("Precognition"),
                !f.fact.contains("damage"),
                !f.fact.starts_with("No "),
            )
        });
        m.findings.truncate(3);
    }
    let records = records(&matches);
    let mut warnings = vec![];
    if skipped > 0 {
        let word = if skipped == 1 { "row" } else { "rows" };
        warnings.push(format!("Skipped {skipped} unreadable database {word}."));
    }
    for r in matches.iter().flat_map(|m| &m.rounds) {
        if r.own.id == 0 {
            warnings.push(format!("{} {} lacks local COMBATANT_INFO or player identity. Check advanced combat logging.",r.date,r.map));
        }
        let mut disabled = vec![];
        if r.replay.build != SUPPORTED_BUILD {
            disabled.push(format!(
                "Cooldown readiness and possible kicks require {SUPPORTED_BUILD}"
            ));
        }
        if r.replay.build != death::supported_build() {
            disabled.push(format!(
                "D1–D3 death findings require {}",
                death::supported_build()
            ));
        }
        if !disabled.is_empty() {
            let build = if r.replay.build.is_empty() {
                "unknown"
            } else {
                &r.replay.build
            };
            warnings.push(format!(
                "{} {} uses unsupported build {build}. {}.",
                r.date,
                r.map,
                disabled.join(". ")
            ));
        }
    }
    if older_shown > 0 {
        warnings.push(format!(
            "{older_shown} older rounds are shown with older rules and need source logs to recompute."
        ));
    }
    let hidden: i64 = c.query_row(
        "SELECT count(DISTINCT id) FROM rounds \
         WHERE id NOT IN (SELECT id FROM rounds WHERE version BETWEEN ?1 AND ?2)",
        params![MIN_FALLBACK_VERSION, RULE_VERSION],
        |r| r.get(0),
    )?;
    if hidden > 0 {
        warnings.push(format!(
            "{hidden} older rounds need source logs to recompute."
        ));
    }
    Ok(Report {
        matches,
        records,
        warnings,
        ..Default::default()
    })
}
impl Score {
    fn add(&mut self, o: Outcome) {
        match o {
            Outcome::Win => self.wins += 1,
            Outcome::Loss => self.losses += 1,
            Outcome::Draw => self.draws += 1,
            Outcome::Unknown => self.unknown += 1,
        }
        self.n = self.wins + self.losses + self.draws;
        self.small_sample = self.n < 5;
        self.win_pct = (self.n >= 10).then(|| 100. * self.wins as f64 / self.n as f64);
    }
}
impl Records {
    /// Eligible enemy classes ordered from best to worst, including ties.
    pub fn ranked_classes(&self) -> Vec<(&str, &Score)> {
        let mut rows: Vec<_> = self
            .enemy_class
            .iter()
            .filter(|(_, s)| s.n >= 5)
            .map(|(k, s)| (k.as_str(), s))
            .collect();
        rows.sort_by(|(_, a), (_, b)| (b.wins * a.n).cmp(&(a.wins * b.n)));
        rows
    }
}
fn add_map_score(map: &mut BTreeMap<String, Score>, key: &str, o: Outcome) {
    if let Some(s) = map.get_mut(key) {
        s.add(o);
    } else {
        map.entry(key.to_string()).or_default().add(o);
    }
}

/// Recompute records after filtering matches. Shuffle scoring uses individual rounds.
/// Accepts owned slices (`&[Match]`) or borrowed reference slices (`&[&Match]`).
pub fn records<M: Borrow<Match>>(matches: &[M]) -> Records {
    let mut a = Records::default();
    let mut enemy_classes: BTreeSet<&str> = BTreeSet::new();
    let mut enemy_specs: BTreeSet<String> = BTreeSet::new();
    for m in matches {
        let m = m.borrow();
        let mut p = Point {
            id: m.id.clone(),
            duration_ms: m.duration_ms,
            ..Default::default()
        };
        for r in &m.rounds {
            let o = if r.complete {
                r.result
            } else {
                Outcome::Unknown
            };
            a.overall.add(o);
            add_map_score(&mut a.bracket, &r.bracket, o);
            add_map_score(&mut a.map, &r.map, o);
            let own_label = r.own.label();
            add_map_score(&mut a.own_spec, &own_label, o);
            enemy_classes.clear();
            enemy_specs.clear();
            for s in &r.enemies {
                enemy_classes.insert(s.class.as_str());
                enemy_specs.insert(s.label());
            }
            for k in &enemy_classes {
                add_map_score(&mut a.enemy_class, k, o);
            }
            for k in &enemy_specs {
                add_map_score(&mut a.enemy_spec, k, o);
            }
            p.landed += r.kicks.iter().filter(|k| k.landed).count();
            p.attempts += r.kicks.len();
            p.control_ms += r.control_ms;
            for t in r.cooldowns.iter().filter_map(|c| c.ready_unused_ms) {
                *p.ready_unused_ms.get_or_insert(0) += u64::from(t);
            }
        }
        a.progress.push(p);
    }
    a
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sample_gates() {
        let mut score = Score::default();
        for n in 1..=10 {
            score.add(Outcome::Win);
            assert_eq!(score.n, n);
            assert_eq!(score.small_sample, n < 5);
            assert_eq!(score.win_pct.is_some(), n >= 10);
        }
        score.add(Outcome::Unknown);
        assert_eq!(score.n, 10);
    }

    fn sample_log(hour: u32) -> String {
        format!(
            "12/1/2026 {hour:02}:00:00.000-8  COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7\r\n\
             12/1/2026 {hour:02}:00:01.000-8  ARENA_MATCH_START,1505,42,3v3,1\r\n\
             12/1/2026 {hour:02}:01:00.000-8  ARENA_MATCH_END,0,59,0,0\r\n"
        )
    }

    #[test]
    fn p2_corrupt_row_is_skipped_in_load_and_import_with_warning() {
        let dir = std::env::temp_dir().join(format!("nem-p2-corrupt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("coach.sqlite");
        let log1 = dir.join("WoWCombatLog-01.txt");
        let log2 = dir.join("WoWCombatLog-02.txt");
        let log3 = dir.join("WoWCombatLog-03.txt");
        std::fs::write(&log1, sample_log(1)).unwrap();
        std::fs::write(&log2, sample_log(2)).unwrap();
        std::fs::write(&log3, sample_log(3)).unwrap();

        let initial = import(&dir, &db).unwrap();
        assert_eq!(initial.matches.len(), 3);
        let victim_id = initial.matches[1].id.clone();

        // Truncate one stored JSON payload directly in SQLite.
        let c = Connection::open(&db).unwrap();
        c.execute(
            "UPDATE rounds SET data = substr(data, 1, 24) WHERE id = ?1 AND version = ?2",
            params![victim_id, RULE_VERSION],
        )
        .unwrap();
        drop(c);

        // `load` must preserve the other 2 valid rounds and emit a skipped-row warning.
        let loaded = load(&db).unwrap();
        assert_eq!(loaded.matches.len(), 2);
        assert!(
            loaded
                .warnings
                .iter()
                .any(|w| w.contains("Skipped 1 unreadable database row")),
            "expected skipped-row warning from load, got {:?}",
            loaded.warnings
        );

        // `import` of another log must also preserve all valid rounds and emit the skipped-row warning.
        let log4 = dir.join("WoWCombatLog-04.txt");
        std::fs::write(&log4, sample_log(4)).unwrap();
        let after_import = import(&log4, &db).unwrap();
        assert_eq!(after_import.matches.len(), 3);
        assert!(
            after_import
                .warnings
                .iter()
                .any(|w| w.contains("Skipped 1 unreadable database row")),
            "expected skipped-row warning from import, got {:?}",
            after_import.warnings
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn p8_multi_file_import_to_db_performs_one_read_at_end() {
        let dir = std::env::temp_dir().join(format!("nem-p8-batch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("coach.sqlite");
        let files: Vec<PathBuf> = (1..=4)
            .map(|h| {
                let p = dir.join(format!("WoWCombatLog-{h:02}.txt"));
                std::fs::write(&p, sample_log(h)).unwrap();
                p
            })
            .collect();

        let before = READ_CALLS.with(std::cell::Cell::get);
        for p in &files {
            let summary = import_to_db(p, &db).unwrap();
            assert_eq!(summary.files, 1);
        }
        let after_writes = READ_CALLS.with(std::cell::Cell::get);
        assert_eq!(
            after_writes, before,
            "import_to_db must not perform full DB reads"
        );

        let report = load(&db).unwrap();
        let after_load = READ_CALLS.with(std::cell::Cell::get);
        assert_eq!(
            after_load - before,
            1,
            "multi-file write + final load must perform exactly one read"
        );
        assert_eq!(report.matches.len(), 4);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn v6_migration_preserves_v5_rows_prefers_v6_and_hides_v2() {
        let dir = std::env::temp_dir().join(format!("nem-v6-mig-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("coach.sqlite");

        // Import 3 logs at current RULE_VERSION (6).
        for h in 1..=3 {
            let p = dir.join(format!("WoWCombatLog-{h:02}.txt"));
            std::fs::write(&p, sample_log(h)).unwrap();
        }
        let initial = import(&dir, &db).unwrap();
        assert_eq!(initial.matches.len(), 3);
        let id_v5_only = initial.matches[0].id.clone();
        let id_both = initial.matches[1].id.clone();
        let id_v2_only = initial.matches[2].id.clone();

        // Simulate deleted logs + mixed DB versions:
        // - id_v5_only: only a version 5 row (with legacy pre-v6 JSON lacking `rules`)
        // - id_both: both version 5 and version 6 rows (v6 must win)
        // - id_v2_only: only a version 2 row (must stay hidden and warn)
        for h in 1..=3 {
            let _ = std::fs::remove_file(dir.join(format!("WoWCombatLog-{h:02}.txt")));
        }
        let c = Connection::open(&db).unwrap();
        // Strip `"rules":[6,3],` from v5 row JSON to emulate real pre-v6 rows.
        let v5_data: String = c
            .query_row(
                "SELECT data FROM rounds WHERE id = ?1 AND version = ?2",
                params![id_v5_only, RULE_VERSION],
                |r| r.get(0),
            )
            .unwrap();
        let legacy_json = v5_data.replace(&format!("\"rules\":[{RULE_VERSION},{DATA_REVISION}],"), "");
        c.execute(
            "UPDATE rounds SET version = 5, data = ?1 WHERE id = ?2 AND version = ?3",
            params![legacy_json, id_v5_only, RULE_VERSION],
        )
        .unwrap();

        let both_data: String = c
            .query_row(
                "SELECT data FROM rounds WHERE id = ?1 AND version = ?2",
                params![id_both, RULE_VERSION],
                |r| r.get(0),
            )
            .unwrap();
        c.execute(
            "INSERT INTO rounds(id, version, quality, data) VALUES(?1, 5, 1, ?2)",
            params![
                id_both,
                both_data.replace(&format!("\"rules\":[{RULE_VERSION},{DATA_REVISION}],"), "")
            ],
        )
        .unwrap();

        c.execute(
            "UPDATE rounds SET version = 2 WHERE id = ?1 AND version = ?2",
            params![id_v2_only, RULE_VERSION],
        )
        .unwrap();
        drop(c);

        let loaded = load(&db).unwrap();
        assert_eq!(
            loaded.matches.len(),
            2,
            "v5-only and v6 rounds stay visible while v2-only stays hidden"
        );
        let r_v5 = loaded
            .matches
            .iter()
            .find(|m| m.id == id_v5_only)
            .expect("v5-only round must remain visible after deleted log");
        assert_eq!(r_v5.rounds[0].rules, (5, 0));

        let r_v6 = loaded
            .matches
            .iter()
            .find(|m| m.id == id_both)
            .expect("round with both v5 and v6 must remain visible");
        assert_eq!(
            r_v6.rounds[0].rules,
            (RULE_VERSION, DATA_REVISION),
            "v6 row must win over v5 row"
        );
        assert!(
            loaded.matches.iter().all(|m| m.id != id_v2_only),
            "v2-only round must stay hidden"
        );
        assert!(
            loaded
                .warnings
                .iter()
                .any(|w| w.contains("1 older rounds are shown with older rules")),
            "expected v5 shown-with-older-rules warning: {:?}",
            loaded.warnings
        );
        assert!(
            loaded
                .warnings
                .iter()
                .any(|w| w.contains("1 older rounds need source logs to recompute.")),
            "expected hidden v2 warning: {:?}",
            loaded.warnings
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
