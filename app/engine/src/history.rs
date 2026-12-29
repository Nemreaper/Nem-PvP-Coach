use super::*;
use parse::Stored;
use rusqlite::{Connection, params};
use std::{borrow::Borrow, collections::HashMap};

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

/// Result of an incremental single-file import into SQLite and `HistoryCache`.
#[derive(Default, Clone, Debug)]
pub struct IncrementalImport {
    pub files: usize,
    pub warnings: Vec<String>,
    pub resume_offset: u64,
    pub resume_build: String,
    pub upserted_ids: Vec<String>,
}

/// In-memory cache of decoded rounds kept in the background worker so live imports only
/// replace upserted round IDs instead of re-reading and re-decoding the entire SQLite DB.
#[derive(Default)]
pub struct HistoryCache {
    rows: HashMap<String, (i32, i64, Stored)>,
    skipped: usize,
    hidden_ids: BTreeSet<String>,
}

fn round_quality(r: &Round) -> i64 {
    (i64::from(r.has_end) << 52)
        + (i64::from(r.complete) << 51)
        + (i64::from(r.own.id != 0) << 50)
        + (r.replay.end - r.replay.start) as i64
}

impl HistoryCache {
    /// Load all readable rounds from `db` once into memory.
    pub fn load(db: impl AsRef<Path>) -> Result<Self> {
        let c = connect(db.as_ref())?;
        Self::load_conn(&c)
    }

    fn load_conn(c: &Connection) -> Result<Self> {
        #[cfg(test)]
        READ_CALLS.with(|n| n.set(n.get() + 1));
        let mut query = c.prepare(
            "SELECT version, quality, data FROM rounds r \
             WHERE version = (SELECT max(version) FROM rounds \
                              WHERE id = r.id AND version BETWEEN ?1 AND ?2)",
        )?;
        let mut rows = HashMap::new();
        let mut skipped = 0usize;
        for row in query.query_map(params![MIN_FALLBACK_VERSION, RULE_VERSION], |r| {
            Ok((
                r.get::<_, i32>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
            ))
        })? {
            match row.ok().and_then(|(ver, qual, s)| {
                serde_json::from_str::<Stored>(&s)
                    .ok()
                    .map(|st| (ver, qual, st))
            }) {
                Some((ver, qual, mut stored)) => {
                    if stored.round.rules.0 == 0 {
                        stored.round.rules = (ver, 0);
                    } else if stored.round.rules.0 != ver {
                        stored.round.rules.0 = ver;
                    }
                    rows.insert(stored.round.id.clone(), (ver, qual, stored));
                }
                None => skipped += 1,
            }
        }
        let mut hidden_q = c.prepare(
            "SELECT DISTINCT id FROM rounds \
             WHERE id NOT IN (SELECT id FROM rounds WHERE version BETWEEN ?1 AND ?2)",
        )?;
        let mut hidden_ids = BTreeSet::new();
        for id in hidden_q
            .query_map(params![MIN_FALLBACK_VERSION, RULE_VERSION], |r| {
                r.get::<_, String>(0)
            })?
            .flatten()
        {
            hidden_ids.insert(id);
        }
        Ok(Self {
            rows,
            skipped,
            hidden_ids,
        })
    }

    /// Incrementally parse `file` from `from_offset` / `initial_build`, upsert the resulting
    /// rounds into SQLite, and update only those round IDs in this cache.
    pub fn import_file(
        &mut self,
        db: impl AsRef<Path>,
        file: impl AsRef<Path>,
        from_offset: u64,
        initial_build: &str,
    ) -> Result<IncrementalImport> {
        let mut c = connect(db.as_ref())?;
        let seeds: Vec<parse::LobbyRoundSeed> = self
            .rows
            .values()
            .map(|(_, _, st)| parse::LobbyRoundSeed::from_stored(st))
            .collect();
        let mut lobby_proof = parse::LobbyProofTracker::from_seeds(seeds);
        let parsed = parse::parse_from_offset_with_tracker(
            file.as_ref(),
            from_offset,
            initial_build,
            &mut lobby_proof,
        )?;
        let tx = c.transaction()?;
        let mut staged: Vec<(String, i64, Stored)> = Vec::with_capacity(parsed.rows.len());
        for s in parsed.rows {
            let quality = round_quality(&s.round);
            let id = s.round.id.clone();
            tx.execute(
                "INSERT INTO rounds VALUES(?1,?2,?3,?4) ON CONFLICT(id,version) DO UPDATE SET quality=excluded.quality,data=excluded.data WHERE excluded.quality>=rounds.quality",
                params![id, RULE_VERSION, quality, serde_json::to_string(&s)?],
            )?;
            staged.push((id, quality, s));
        }
        tx.commit()?;
        let mut upserted_ids = Vec::with_capacity(staged.len());
        for (id, quality, s) in staged {
            let replace = match self.rows.get(&id) {
                None => true,
                Some(&(prev_ver, prev_qual, _)) => {
                    RULE_VERSION > prev_ver || (RULE_VERSION == prev_ver && quality >= prev_qual)
                }
            };
            if replace {
                self.rows.insert(id.clone(), (RULE_VERSION, quality, s));
                self.hidden_ids.remove(&id);
                upserted_ids.push(id);
            }
        }
        Ok(IncrementalImport {
            files: 1,
            warnings: parsed.warnings,
            resume_offset: parsed.resume_offset,
            resume_build: parsed.resume_build,
            upserted_ids,
        })
    }

    /// Assemble a fresh `Report` directly from cached decoded rounds without touching SQLite.
    pub fn build_report(&self, files: usize, extra_warnings: &[String]) -> Report {
        let mut rows: Vec<Stored> = Vec::with_capacity(self.rows.len());
        let mut older_shown = 0usize;
        for (ver, _, st) in self.rows.values() {
            if *ver < RULE_VERSION {
                older_shown += 1;
            }
            rows.push(st.clone());
        }
        let mut report = assemble_report(
            rows,
            self.skipped,
            older_shown,
            self.hidden_ids.len() as i64,
        );
        report.files = files;
        for w in extra_warnings {
            report.warnings.push(w.clone());
            report
                .typed_warnings
                .push(ReportWarning::SourceError { message: w.clone() });
        }
        report
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}
/// Canonical maximum subdirectory recursion depth when discovering WoW combat logs.
/// Matches `window` safety cap while still reaching deeply nested `Logs` directories (up to 4 levels).
pub const MAX_COMBAT_LOG_DEPTH: usize = 4;

/// Metadata for a discovered WoW combat log file (`WoWCombatLog*.txt` / `Archive-WoWCombatLog*.txt`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CombatLogFile {
    pub path: PathBuf,
    pub size: u64,
    pub modified_secs: u64,
}

/// True when `name` matches a World of Warcraft combat log filename.
pub fn is_combat_log_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    (lower.starts_with("wowcombatlog") || lower.starts_with("archive-wowcombatlog"))
        && lower.ends_with(".txt")
}

/// Canonical combat-log directory lister shared by `engine` and `window`.
/// Walks up to `MAX_COMBAT_LOG_DEPTH` subdirectory levels, queries live file metadata
/// (`fs::metadata` rather than `DirEntry::metadata` so Windows reports live sizes while WoW
/// still has the file open), and returns entries sorted by path.
pub fn list_combat_logs(dir: &Path) -> Result<Vec<CombatLogFile>> {
    fn walk(dir: &Path, out: &mut Vec<CombatLogFile>, depth: usize) -> Result<()> {
        let rd = match std::fs::read_dir(dir) {
            Ok(rd) => rd,
            Err(e) if depth == 0 => return Err(e.into()),
            Err(_) => return Ok(()),
        };
        for entry in rd.flatten() {
            let Ok(ty) = entry.file_type() else { continue };
            if ty.is_dir() && depth < MAX_COMBAT_LOG_DEPTH {
                walk(&entry.path(), out, depth + 1)?;
            } else if ty.is_file()
                && is_combat_log_name(&entry.file_name().to_string_lossy())
                && let Ok(md) = std::fs::metadata(entry.path())
            {
                let modified_secs = md
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_secs());
                out.push(CombatLogFile {
                    path: entry.path(),
                    size: md.len(),
                    modified_secs,
                });
            }
        }
        Ok(())
    }
    let mut files = Vec::new();
    walk(dir, &mut files, 0)?;
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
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
    } else {
        match list_combat_logs(root) {
            Ok(listed) => files.extend(listed.into_iter().map(|f| f.path)),
            Err(e) => warnings.push(e.to_string()),
        }
    }
    files.sort();
    let tx = c.transaction()?;
    let mut scanned = 0;
    let mut lobby_proof = parse::LobbyProofTracker::default();
    for file in files {
        let parsed = match parse::parse_with_tracker(&file, &mut lobby_proof) {
            Ok(v) => v,
            Err(e) => {
                warnings.push(format!("{}: {e}", file.display()));
                continue;
            }
        };
        warnings.extend(parsed.warnings);
        scanned += 1;
        for s in parsed.rows {
            let r = &s.round;
            let quality = round_quality(r);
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
    for w in summary.warnings {
        report
            .typed_warnings
            .push(ReportWarning::SourceError { message: w.clone() });
        report.warnings.push(w);
    }
    Ok(report)
}
/// Load previously imported matches without accessing the log files.
pub fn load(db: impl AsRef<Path>) -> Result<Report> {
    read(&connect(db.as_ref())?)
}
const MIN_FALLBACK_VERSION: i32 = 5;

fn read(c: &Connection) -> Result<Report> {
    let cache = HistoryCache::load_conn(c)?;
    Ok(cache.build_report(0, &[]))
}

fn assemble_report(
    mut rows: Vec<Stored>,
    skipped: usize,
    older_shown: usize,
    hidden: i64,
) -> Report {
    rows.sort_by_key(|r| r.start);
    let mut matches: Vec<Match> = vec![];
    let mut previous = (0, 0);
    for s in rows {
        let mut r = s.round;
        crate::analyze::mark_situational(&mut r);
        crate::analyze::normalize_legacy_round(&mut r);
        let join = r.bracket.is_shuffle()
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
        if m.bracket.is_shuffle() {
            let all_recorded = m.rounds.len() == 6 && m.rounds.last().is_some_and(|r| r.has_end);
            let all_decided = m
                .rounds
                .iter()
                .all(|r| matches!(r.result, Outcome::Win | Outcome::Loss));
            m.complete = all_recorded && all_decided;
            let wins = m.rounds.iter().filter(|r| r.result == Outcome::Win).count();
            let decided = m
                .rounds
                .iter()
                .filter(|r| matches!(r.result, Outcome::Win | Outcome::Loss))
                .count();
            m.reason = if all_recorded && !all_decided {
                format!("6 of 6 rounds recorded ({decided} decided, {wins} won).")
            } else {
                format!("{} of 6 rounds recorded, {wins} won.", m.rounds.len())
            };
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
            let round = &m.rounds[f.round - 1];
            let death_rank = round
                .death_findings
                .iter()
                .find(|d| d.actor.side == Side::Owner && d.finding.fact == f.fact)
                .map_or(3, |d| d.rule as u8);
            let kind = f.resolved_kind(round);
            let is_precog = matches!(kind, FindingKind::KickMiss { .. })
                && round
                    .kicks
                    .iter()
                    .any(|k| !k.landed && k.at_ms == f.at_ms && k.precognition);
            let is_damage = matches!(kind, FindingKind::DeathRecap { .. });
            let is_unused = matches!(kind, FindingKind::UnusedCooldown { .. });
            (death_rank, !is_precog, !is_damage, !is_unused)
        });
        m.findings.truncate(3);
    }
    let records = records(&matches);
    let mut warnings = vec![];
    let mut typed_warnings = vec![];
    if skipped > 0 {
        let word = if skipped == 1 { "row" } else { "rows" };
        warnings.push(format!("Skipped {skipped} unreadable database {word}."));
        typed_warnings.push(ReportWarning::SkippedRows { count: skipped });
    }
    let verified_list = VERIFIED_BUILDS.join(", ");
    for r in matches.iter().flat_map(|m| &m.rounds) {
        if r.own.id == 0 {
            warnings.push(format!("{} {} lacks local COMBATANT_INFO or player identity. Check advanced combat logging.",r.date,r.map));
            typed_warnings.push(ReportWarning::MissingCombatantInfo {
                date: r.date.clone(),
                map: r.map.clone(),
            });
        }
        let mut disabled = vec![];
        if !is_verified_build(&r.replay.build) {
            disabled.push(format!(
                "Cooldown readiness and possible kicks require {verified_list}"
            ));
        }
        if !death::is_supported_build(&r.replay.build) {
            disabled.push(format!("D1–D3 death findings require {verified_list}"));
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
            typed_warnings.push(ReportWarning::UnsupportedBuild {
                date: r.date.clone(),
                map: r.map.clone(),
                build: build.to_string(),
            });
        }
    }
    let older_hidden_rounds = usize::try_from(hidden).unwrap_or(0);
    if older_shown > 0 {
        warnings.push(format!(
            "{older_shown} older rounds are shown with older rules and need source logs to recompute."
        ));
        typed_warnings.push(ReportWarning::OlderRulesShown { count: older_shown });
    }
    if older_hidden_rounds > 0 {
        warnings.push(format!(
            "{older_hidden_rounds} older rounds need source logs to recompute."
        ));
        typed_warnings.push(ReportWarning::OlderRulesHidden {
            count: older_hidden_rounds,
        });
    }
    Report {
        matches,
        records,
        warnings,
        typed_warnings,
        older_shown_rounds: older_shown,
        older_hidden_rounds,
        ..Default::default()
    }
}
impl Score {
    pub(crate) fn add(&mut self, o: Outcome) {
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
            add_map_score(&mut a.bracket, r.bracket.as_str(), o);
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
        let legacy_json =
            v5_data.replace(&format!("\"rules\":[{RULE_VERSION},{DATA_REVISION}],"), "");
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

    #[test]
    fn p1_6_verified_build_table_distinguishes_verified_and_unverified() {
        assert!(is_verified_build("12.1.7"));
        assert!(!is_verified_build("12.2.0"));
        assert!(!is_verified_build("11.2.5"));
        assert!(!is_verified_build(""));
    }

    #[test]
    fn p1_9_six_round_shuffle_with_undecided_sixth_round_separates_recorded_from_decided() {
        let dir = std::env::temp_dir().join(format!("nem-p1-9-shf-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("coach.sqlite");
        let log_path = dir.join("WoWCombatLog-shf.txt");

        let mut log = String::from(
            "12/1/2026 01:00:00.000-8  COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7\r\n",
        );
        let allies = [[1, 2], [1, 3], [2, 4], [3, 5], [4, 5], [1, 5]];
        for (n, al) in allies.iter().enumerate() {
            let min = n + 1;
            log += &format!(
                "12/1/2026 01:{min:02}:00.000-8  ARENA_MATCH_START,1505,42,Rated Solo Shuffle,1\r\n"
            );
            for (i, spec_id) in [254, 260, 264, 264, 103, 267].iter().enumerate() {
                let team = u8::from(i != 0 && !al.contains(&i));
                log += &format!(
                    "12/1/2026 01:{min:02}:00.000-8  COMBATANT_INFO,Player-{i},{team},{}{spec_id},[],(),[]\r\n",
                    "0,".repeat(22)
                );
            }
            log += &format!(
                "12/1/2026 01:{min:02}:01.000-8  SPELL_CAST_SUCCESS,Player-0,\"P0\",0x511,0,0000,nil,0,0,1,\"x\",1\r\n"
            );
            if n < 5 {
                let enemy = (1..6).find(|i| !al.contains(i)).unwrap();
                log += &format!(
                    "12/1/2026 01:{min:02}:30.000-8  UNIT_DIED,0,nil,0,0,Player-{enemy},\"P{enemy}\",0x548,0,0\r\n"
                );
            } else {
                // 6th round ends via ARENA_MATCH_END without any player death.
                log += &format!("12/1/2026 01:{min:02}:30.000-8  ARENA_MATCH_END,0,360,0,0\r\n");
            }
        }
        std::fs::write(&log_path, &log).unwrap();
        let report = import(&log_path, &db).unwrap();
        assert_eq!(report.matches.len(), 1);
        let m = &report.matches[0];
        assert_eq!(m.rounds.len(), 6);
        assert!(m.rounds[5].has_end);
        assert!(m.rounds[5].complete);
        assert_eq!(m.rounds[5].result, Outcome::Unknown);
        assert!(
            !m.complete,
            "lobby outcome is undecided when 6th round has no death"
        );
        assert!(
            m.reason.contains("6 of 6 rounds recorded") && m.reason.contains("5 decided"),
            "reason must separate recorded vs decided: {}",
            m.reason
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn p2_1_and_p2_2_incremental_cache_matches_full_import_without_rereading_db() {
        let dir = std::env::temp_dir().join(format!("nem-p2-1-inc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let log_path = dir.join("WoWCombatLog-live.txt");
        let db_inc = dir.join("inc.sqlite");
        let db_full = dir.join("full.sqlite");

        let chunk1 = sample_log(1);
        let chunk2 = "12/1/2026 02:00:01.000-8  ARENA_MATCH_START,1505,42,3v3,1\r\n\
                      12/1/2026 02:00:10.000-8  SPELL_CAST_SUCCESS,Player-0,\"P0\",0x511,0,0000,nil,0,0,1,\"x\",1\r\n";
        let chunk3 = "12/1/2026 02:01:00.000-8  ARENA_MATCH_END,0,59,0,0\r\n";

        std::fs::write(&log_path, &chunk1).unwrap();
        let mut cache = HistoryCache::default();
        let before_reads = READ_CALLS.with(std::cell::Cell::get);

        let r1 = cache.import_file(&db_inc, &log_path, 0, "").unwrap();
        assert_eq!(r1.resume_offset, chunk1.len() as u64);
        assert_eq!(r1.resume_build, "12.1.7");

        // Append in-progress round 2: resume_offset must stay BEFORE round 2 start.
        let mut full_text = format!("{chunk1}{chunk2}");
        std::fs::write(&log_path, &full_text).unwrap();
        let r2 = cache
            .import_file(&db_inc, &log_path, r1.resume_offset, &r1.resume_build)
            .unwrap();
        assert_eq!(
            r2.resume_offset,
            chunk1.len() as u64,
            "open segment must not advance resume_offset past its start"
        );
        assert_eq!(cache.build_report(1, &[]).matches.len(), 2);

        // Append round 2 end: resume_offset advances to EOF and round 2 completes.
        full_text.push_str(chunk3);
        std::fs::write(&log_path, &full_text).unwrap();
        let r3 = cache
            .import_file(&db_inc, &log_path, r2.resume_offset, &r2.resume_build)
            .unwrap();
        assert_eq!(r3.resume_offset, full_text.len() as u64);
        assert_eq!(r3.resume_build, "12.1.7");

        // P2-2: zero SQLite full reads occurred during incremental updates.
        assert_eq!(
            READ_CALLS.with(std::cell::Cell::get),
            before_reads,
            "HistoryCache::import_file + build_report must not re-read SQLite"
        );

        let inc_report = cache.build_report(1, &[]);
        let full_report = import(&log_path, &db_full).unwrap();
        assert_eq!(
            serde_json::to_string(&inc_report.matches).unwrap(),
            serde_json::to_string(&full_report.matches).unwrap(),
            "incremental HistoryCache report must match full re-parse identically"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
