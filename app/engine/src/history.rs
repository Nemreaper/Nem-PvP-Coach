use super::*;
use parse::Stored;
use rusqlite::{Connection, params};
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
/// Refresh the database from a Logs tree or one file. Read errors appear in warnings.
pub fn import(logs: impl AsRef<Path>, db: impl AsRef<Path>) -> Result<Report> {
    let mut c = connect(db.as_ref())?;
    let mut files = vec![];
    let mut warnings = vec![];
    let root = logs.as_ref();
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
            tx.execute("INSERT INTO rounds VALUES(?1,?2,?3,?4) ON CONFLICT(id,version) DO UPDATE SET quality=excluded.quality,data=excluded.data WHERE excluded.quality>=rounds.quality",params![r.id,RULE_VERSION,quality,serde_json::to_string(&s)?])?;
        }
    }
    tx.commit()?;
    let mut report = read(&c)?;
    report.files = scanned;
    report.warnings.extend(warnings);
    Ok(report)
}
/// Load previously imported matches without accessing the log files.
pub fn load(db: impl AsRef<Path>) -> Result<Report> {
    read(&connect(db.as_ref())?)
}
fn read(c: &Connection) -> Result<Report> {
    let mut query = c.prepare("SELECT data FROM rounds WHERE version=?1")?;
    let mut rows = vec![];
    for row in query.query_map([RULE_VERSION], |r| r.get::<_, String>(0))? {
        rows.push(serde_json::from_str::<Stored>(&row?)?)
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
            && s.start - previous.1 < 300000
            && matches.last().is_some_and(|m| {
                m.bracket == r.bracket
                    && m.rounds.len() < 6
                    && m.rounds[0].map_id == r.map_id
                    && !m.rounds.last().unwrap().has_end
            });
        previous = (s.roster, s.start + i64::from(r.duration_ms));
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
        m.duration_ms += r.duration_ms;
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
    let stale:i64=c.query_row("SELECT count(DISTINCT id) FROM rounds WHERE id NOT IN (SELECT id FROM rounds WHERE version=?1)",[RULE_VERSION],|r|r.get(0))?;
    if stale > 0 {
        warnings.push(format!(
            "{stale} older rounds need source logs to recompute."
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
/// Recompute records after filtering matches. Shuffle scoring uses individual rounds.
pub fn records(matches: &[Match]) -> Records {
    let mut a = Records::default();
    for m in matches {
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
            a.bracket.entry(r.bracket.clone()).or_default().add(o);
            a.map.entry(r.map.clone()).or_default().add(o);
            a.own_spec.entry(r.own.label()).or_default().add(o);
            for k in r
                .enemies
                .iter()
                .map(|s| s.class.clone())
                .collect::<BTreeSet<_>>()
            {
                a.enemy_class.entry(k).or_default().add(o)
            }
            for k in r.enemies.iter().map(Spec::label).collect::<BTreeSet<_>>() {
                a.enemy_spec.entry(k).or_default().add(o)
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
}
