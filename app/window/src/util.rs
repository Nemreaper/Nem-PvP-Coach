//! Formatting and small derived numbers shared by the screens.
use engine::{Match, Outcome, Round, Spec};

pub fn clock(ms: u32) -> String {
    let s = ms / 1000;
    format!("{}:{:02}", s / 60, s % 60)
}

pub fn secs(ms: u32) -> String {
    format!("{}s", (ms + 500) / 1000)
}

pub fn secs1(ms: u32) -> String {
    format!("{:.1}s", ms as f64 / 1000.0)
}

/// `12/3/2026 17:30:12.528-8` -> (`Dec 3`, `2026`, `17:30`).
pub fn date_parts(date: &str) -> (String, String, String) {
    let (d, rest) = date.split_once(' ').unwrap_or((date, ""));
    let mut it = d.split('/');
    let (m, day, y) = (
        it.next().and_then(|v| v.parse::<usize>().ok()).unwrap_or(0),
        it.next().unwrap_or("?"),
        it.next().unwrap_or("?"),
    );
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let month = MONTHS.get(m.wrapping_sub(1)).copied().unwrap_or("?");
    let time = rest.get(..5).unwrap_or("").to_string();
    (format!("{month} {day}"), y.to_string(), time)
}

pub fn short_spec(name: &str) -> &str {
    match name {
        "Marksmanship" => "MM",
        "Beast Mastery" => "BM",
        "Survival" => "SV",
        "Restoration" => "Resto",
        "Destruction" => "Destro",
        "Affliction" => "Affli",
        "Demonology" => "Demo",
        "Assassination" => "Assa",
        "Subtlety" => "Sub",
        "Retribution" => "Ret",
        "Discipline" => "Disc",
        "Windwalker" => "WW",
        "Mistweaver" => "MW",
        "Brewmaster" => "Brew",
        "Protection" => "Prot",
        "Elemental" => "Ele",
        "Enhancement" => "Enh",
        "Devastation" => "Dev",
        "Preservation" => "Pres",
        "Augmentation" => "Aug",
        other => other,
    }
}

pub fn short_class(class: &str) -> &str {
    match class {
        "Death Knight" => "DK",
        "Demon Hunter" => "DH",
        other => other,
    }
}

/// `MM Hunter`, or `Unknown spec` when the log had no data for the player.
pub fn short_label(s: &Spec) -> String {
    if s.class == "Unknown" || s.id == 0 {
        "Unknown spec".into()
    } else {
        format!("{} {}", short_spec(&s.name), short_class(&s.class))
    }
}

/// The engine labels a missing spec as `Spec 0 Unknown`.
pub fn spec_name(label: &str) -> String {
    if label.ends_with(" Unknown") {
        "Unknown spec".into()
    } else {
        label.into()
    }
}

/// Class of a death recap key such as `Windwalker Monk · Touch of Death`.
pub fn class_of_source(key: &str) -> String {
    let who = key.split(" · ").next().unwrap_or("");
    for c in [
        "Death Knight",
        "Demon Hunter",
        "Hunter",
        "Rogue",
        "Shaman",
        "Druid",
        "Warlock",
        "Mage",
        "Monk",
        "Priest",
        "Paladin",
        "Warrior",
        "Evoker",
    ] {
        if who.ends_with(c) {
            return c.into();
        }
    }
    String::new()
}

pub fn round_counts(m: &Match) -> (usize, usize) {
    let w = m
        .rounds
        .iter()
        .filter(|r| r.complete && r.result == Outcome::Win)
        .count();
    let l = m
        .rounds
        .iter()
        .filter(|r| r.complete && r.result == Outcome::Loss)
        .count();
    (w, l)
}

pub fn is_shuffle(m: &Match) -> bool {
    m.bracket == "Shuffle"
}

/// Whether all 6 rounds of a Solo Shuffle were recorded, including a 6th round
/// that ended via `ARENA_MATCH_END` without a death.
pub fn shuffle_all_recorded(m: &Match) -> bool {
    is_shuffle(m) && m.rounds.len() == 6 && m.rounds.last().is_some_and(|r| r.has_end)
}

/// If a round came from a combat log whose WoW build is not in `engine::VERIFIED_BUILDS`,
/// return the build string (or `"unknown"` when a real log lacked a `BUILD_VERSION` header).
pub fn unverified_build(r: &Round) -> Option<&str> {
    if !r.replay.build.is_empty() {
        if engine::is_verified_build(&r.replay.build) {
            None
        } else {
            Some(r.replay.build.as_str())
        }
    } else if !r.replay.file.as_os_str().is_empty() {
        Some("unknown")
    } else {
        None
    }
}

pub fn round_outcome(r: &Round) -> Outcome {
    if r.complete {
        r.result
    } else {
        Outcome::Unknown
    }
}

pub fn fmt_k(v: u64) -> String {
    if v >= 1_000_000 {
        format!("{:.2}M", v as f64 / 1e6)
    } else if v >= 1000 {
        format!("{:.1}k", v as f64 / 1e3)
    } else {
        v.to_string()
    }
}

fn kick_kind(reason: &str) -> (String, String) {
    if let Some(i) = reason.find("late by ") {
        let ms: String = reason[i + 8..]
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        let what = reason
            .find("after ")
            .map(|j| {
                reason[j + 6..]
                    .split(" completed")
                    .next()
                    .unwrap_or("")
                    .to_string()
            })
            .unwrap_or_default();
        (format!("LATE {ms}ms"), format!("Late {ms}ms after {what}"))
    } else if reason.starts_with("Immune") {
        ("IMMUNE".into(), "Target was immune".into())
    } else if reason.starts_with("A teammate") {
        ("TEAMMATE FIRST".into(), "A teammate kicked first".into())
    } else if let Some(j) = reason.find(" started ") {
        (
            "NO INTERRUPT".into(),
            format!("No interrupt on {}", &reason[..j]),
        )
    } else if let Some(j) = reason.find("after ") {
        let what = reason[j + 6..].split(" began").next().unwrap_or("");
        ("NO INTERRUPT".into(), format!("No interrupt on {what}"))
    } else if reason.starts_with("No cast recorded") {
        ("NO CAST".into(), "No enemy cast in the prior 5 s".into())
    } else {
        ("NO INTERRUPT".into(), "No interrupt logged".into())
    }
}

/// Short tag for a kick that did not land, from the engine's reason.
pub fn kick_tag(reason: &str, precog: bool) -> String {
    let mut t = kick_kind(reason).0;
    if precog {
        t.push_str(" · PRECOG");
    }
    t
}

/// What a landed kick stopped, from `Interrupted Chaos Bolt.`.
pub fn kicked_spell(reason: &str) -> String {
    reason
        .strip_prefix("Interrupted ")
        .unwrap_or(reason)
        .trim_end_matches('.')
        .to_string()
}

/// Short text for a kick that did not land.
pub fn kick_short(reason: &str, precog: bool) -> String {
    let mut s = kick_kind(reason).1;
    if precog {
        s.push_str(" → Precognition");
    }
    s
}

/// Major offense and control cooldowns (30 s or longer): the share of active time they
/// sat ready, in percent, and the summed ready time in ms. Defensives are not mistakes.
pub fn unused_share(r: &Round) -> Option<(f64, u64)> {
    let times: Vec<u64> = r
        .cooldowns
        .iter()
        .filter(|c| {
            !c.situational
                && c.cd_ms >= 30_000
                && matches!(c.category.as_str(), "offense" | "control")
        })
        .filter_map(|c| c.ready_unused_ms.map(u64::from))
        .collect();
    if times.is_empty() || r.active_ms == 0 {
        return None;
    }
    let total: u64 = times.iter().sum();
    let share = 100.0 * total as f64 / (times.len() as f64 * f64::from(r.active_ms));
    Some((share.min(100.0), total))
}

/// `WEDNESDAY · DEC 9` for a log date.
pub fn day_heading(date: &str) -> String {
    let (day, year, _) = date_parts(date);
    let d = date.split(' ').next().unwrap_or("");
    let week = chrono::NaiveDate::parse_from_str(d, "%m/%d/%Y")
        .map(|x| x.format("%A").to_string())
        .unwrap_or(year);
    format!("{week} · {day}").to_uppercase()
}

pub fn bracket_name(b: &str) -> String {
    match b {
        "Shuffle" => "Solo Shuffle".into(),
        "3v3" | "2v2" => format!("{b} Arena"),
        other => other.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn formats() {
        assert_eq!(clock(100_431), "1:40");
        assert_eq!(
            date_parts("12/3/2026 17:30:12.528-8"),
            ("Dec 3".into(), "2026".into(), "17:30".into())
        );
        assert_eq!(
            kick_tag(
                "The kick was late by 63 ms after Chaos Bolt completed. The target gained Precognition.",
                true
            ),
            "LATE 63ms · PRECOG"
        );
        assert_eq!(
            kick_short(
                "The kick was late by 63 ms after Chaos Bolt completed.",
                true
            ),
            "Late 63ms after Chaos Bolt → Precognition"
        );
        assert_eq!(kicked_spell("Interrupted Healing Wave."), "Healing Wave");
        assert_eq!(class_of_source("Windwalker Monk · Touch of Death"), "Monk");
        assert_eq!(
            class_of_source("Unholy Death Knight · Melee"),
            "Death Knight"
        );
        assert_eq!(fmt_k(268_751), "268.8k");
    }
}
