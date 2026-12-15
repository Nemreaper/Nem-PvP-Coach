use engine::{DEFAULT_LOGS, Result};
fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let logs = args.next().unwrap_or(DEFAULT_LOGS.into());
    let db = args.next().unwrap_or("coach.sqlite".into());
    let now = std::time::Instant::now();
    let mut report = if logs == "--load" {
        engine::load(db)?
    } else {
        engine::import(logs, db)?
    };
    eprintln!(
        "{} files, {} matches in {:.3} s",
        report.files,
        report.matches.len(),
        now.elapsed().as_secs_f64()
    );
    if args.next().as_deref() == Some("--sample") {
        let other = report
            .matches
            .iter()
            .find(|m| m.rounds.iter().any(|r| r.death.is_some()))
            .cloned();
        report.matches.truncate(1);
        if let Some(m) = other
            && report.matches[0].id != m.id
        {
            report.matches.push(m)
        }
    }
    serde_json::to_writer_pretty(std::io::stdout().lock(), &report)?;
    Ok(())
}
