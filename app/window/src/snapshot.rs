//! What the arena looked like at one moment, read from the round's own lines of the
//! combat log. The log is only ever opened for reading. The engine has no query for this
//! yet, so the window reads the byte range the engine recorded for the round.
use engine::{Round, Spec};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, HashMap},
    fs::File,
    io::{Read, Seek, SeekFrom},
    sync::LazyLock,
};

/// Spec names and aura lists, shared with the engine.
#[derive(Deserialize)]
struct Catalog {
    specs: BTreeMap<u32, [String; 2]>,
    control: Vec<u32>,
    immune: Vec<u32>,
}
static CATALOG: LazyLock<Catalog> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../engine/catalog-v1.json")).expect("catalog")
});

/// Casts this far around the selected moment are listed.
pub const AROUND_MS: u32 = 3000;
/// No round is longer than this. A larger range means the file changed.
const MAX_BYTES: u64 = 256 << 20;

struct Aura {
    on: usize,
    id: u32,
    name: String,
    from: u32,
    to: Option<u32>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Verb {
    Started,
    Finished,
    Cast,
    Kicked,
    Landed,
}

struct Event {
    at: u32,
    who: usize,
    target: Option<usize>,
    verb: Verb,
    id: u32,
    spell: String,
}

struct Player {
    spec: Spec,
    team: u32,
}

/// One round's log lines, ready to be asked about any moment.
#[derive(Default)]
pub struct Timelines {
    players: Vec<Player>,
    me: Option<usize>,
    health: Vec<(u32, usize, f32)>,
    deaths: Vec<(u32, usize)>,
    auras: Vec<Aura>,
    events: Vec<Event>,
}

pub struct Unit {
    pub spec: Spec,
    pub you: bool,
    pub ally: bool,
    /// 0.0 to 1.0, from the last advanced-logging sample before the moment.
    pub health: Option<f32>,
    pub dead: bool,
    /// Crowd control or immunity, with the time left when the log shows its end.
    pub aura: Option<(String, Option<u32>)>,
}

pub struct Row {
    /// Milliseconds relative to the selected moment.
    pub offset: i64,
    pub who: Spec,
    pub you: bool,
    pub verb: Verb,
    pub spell: String,
    pub id: u32,
    pub target: Option<(Spec, bool)>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Readiness {
    Ready,
    /// Milliseconds left, by the base cooldown.
    Wait(u32),
}

fn fields(body: &str) -> Vec<&str> {
    let mut quoted = false;
    body.split(|c| {
        if c == '"' {
            quoted = !quoted;
        }
        c == ',' && !quoted
    })
    .collect()
}

/// Milliseconds since midnight of `12/3/2026 17:30:12.528-8`.
fn of_day(date: &str) -> Option<u32> {
    let t = date.split(' ').nth(1)?;
    let (hms, rest) = t.split_once('.')?;
    let mut p = hms.split(':').map(|v| v.parse::<u32>().ok());
    let (h, m, s) = (p.next()??, p.next()??, p.next()??);
    let ms: u32 = rest.get(..3)?.parse().ok()?;
    Some((h * 3600 + m * 60 + s) * 1000 + ms)
}

fn mine(flags: &str) -> bool {
    u32::from_str_radix(flags.trim_start_matches("0x"), 16).is_ok_and(|v| v & 0x401 == 0x401)
}

fn spec_of(id: u32) -> Spec {
    match CATALOG.specs.get(&id) {
        Some([class, name]) => Spec {
            id,
            class: class.clone(),
            name: name.clone(),
        },
        None => Spec {
            id: 0,
            class: "Unknown".into(),
            name: "Unknown".into(),
        },
    }
}

impl Timelines {
    pub fn read(r: &Round) -> Result<Self, String> {
        let gone = || {
            let path = std::path::Path::new(&r.replay.file);
            format!(
                "No snapshot: the combat log for this round was deleted, moved or replaced. Your findings are saved. Put {} back in {} to see it.",
                path.file_name().unwrap_or_default().to_string_lossy(),
                path.parent().unwrap_or(path).display()
            )
        };
        let (start, end) = (r.replay.start, r.replay.end);
        if end <= start || end - start > MAX_BYTES {
            return Err(gone());
        }
        let mut file = File::open(&r.replay.file).map_err(|_| gone())?;
        file.seek(SeekFrom::Start(start)).map_err(|_| gone())?;
        let mut bytes = vec![];
        file.take(end - start)
            .read_to_end(&mut bytes)
            .map_err(|_| gone())?;
        let text = String::from_utf8_lossy(&bytes);
        let first = text.lines().next().unwrap_or("");
        // The file must still hold the same round at the same place.
        if !first.contains("ARENA_MATCH_START") || !first.starts_with(&r.date) {
            return Err(gone());
        }
        Ok(Self::parse(&text))
    }

    fn parse(text: &str) -> Self {
        let mut t = Self::default();
        let mut ids: HashMap<&str, usize> = HashMap::new();
        let mut casting: HashMap<(usize, u32), ()> = HashMap::new();
        let mut open: HashMap<(usize, u32), usize> = HashMap::new();
        let mut zero = None;
        for line in text.lines() {
            let Some((date, body)) = line.split_once("  ") else {
                continue;
            };
            let Some(clock) = of_day(date) else { continue };
            let zero = *zero.get_or_insert(clock);
            // A round may run over midnight.
            let at = (clock + 86_400_000 - zero) % 86_400_000;
            let f = fields(body);
            let get = |i: usize| f.get(i).copied().unwrap_or("");
            let kind = get(0);
            if kind == "COMBATANT_INFO" {
                if let (Ok(team), Ok(spec)) = (get(2).parse(), get(25).parse()) {
                    ids.entry(get(1)).or_insert_with(|| {
                        t.players.push(Player {
                            spec: spec_of(spec),
                            team,
                        });
                        t.players.len() - 1
                    });
                }
                continue;
            }
            if f.len() < 10 {
                continue;
            }
            let src = ids.get(get(1)).copied();
            let dst = ids.get(get(5)).copied();
            if src.is_some() && mine(get(3)) {
                t.me = src;
            }
            if dst.is_some() && mine(get(7)) {
                t.me = dst;
            }
            // Advanced logging: the unit described, then its current and maximum health.
            let base = if kind.starts_with("SWING") { 9 } else { 12 };
            if f.len() >= base + 17
                && let Some(&who) = ids.get(get(base))
                && let (Ok(cur), Ok(max)) =
                    (get(base + 2).parse::<f64>(), get(base + 3).parse::<f64>())
                && max > 0.0
            {
                t.health.push((at, who, (cur / max).clamp(0.0, 1.0) as f32));
            }
            if kind == "UNIT_DIED" && get(9) == "0" {
                if let Some(who) = dst {
                    t.deaths.push((at, who));
                }
                continue;
            }
            let id: u32 = get(9).parse().unwrap_or(0);
            let name = || get(10).trim_matches('"').to_string();
            let tracked = CATALOG.control.contains(&id) || CATALOG.immune.contains(&id);
            match kind {
                "SPELL_AURA_APPLIED" | "SPELL_AURA_REFRESH" if tracked => {
                    let Some(on) = dst else { continue };
                    if let Some(i) = open.get(&(on, id)) {
                        t.auras[*i].to = Some(at);
                    }
                    open.insert((on, id), t.auras.len());
                    t.auras.push(Aura {
                        on,
                        id,
                        name: name(),
                        from: at,
                        to: None,
                    });
                    if kind == "SPELL_AURA_APPLIED"
                        && CATALOG.control.contains(&id)
                        && let Some(who) = src
                    {
                        t.events.push(Event {
                            at,
                            who,
                            target: dst,
                            verb: Verb::Landed,
                            id,
                            spell: name(),
                        });
                    }
                }
                "SPELL_AURA_REMOVED" | "SPELL_AURA_BROKEN" | "SPELL_AURA_BROKEN_SPELL"
                    if tracked =>
                {
                    if let Some(on) = dst
                        && let Some(i) = open.remove(&(on, id))
                    {
                        t.auras[i].to = Some(at);
                    }
                }
                "SPELL_CAST_START" | "SPELL_CAST_SUCCESS" => {
                    let Some(who) = src else { continue };
                    let verb = if kind == "SPELL_CAST_START" {
                        casting.insert((who, id), ());
                        Verb::Started
                    } else if casting.remove(&(who, id)).is_some() {
                        Verb::Finished
                    } else {
                        Verb::Cast
                    };
                    t.events.push(Event {
                        at,
                        who,
                        target: dst.filter(|d| *d != who),
                        verb,
                        id,
                        spell: name(),
                    });
                }
                "SPELL_INTERRUPT" => {
                    let Some(who) = src else { continue };
                    t.events.push(Event {
                        at,
                        who,
                        target: dst,
                        verb: Verb::Kicked,
                        id,
                        spell: get(13).trim_matches('"').to_string(),
                    });
                }
                _ => {}
            }
        }
        t
    }

    fn my_team(&self) -> u32 {
        self.me.map_or(0, |i| self.players[i].team)
    }

    /// All players, the owner's team first and the owner at its head.
    pub fn units(&self, at: u32) -> Vec<Unit> {
        let team = self.my_team();
        let mut order: Vec<usize> = (0..self.players.len()).collect();
        order.sort_by_key(|&i| (self.players[i].team != team, Some(i) != self.me, i));
        order
            .into_iter()
            .map(|i| {
                let dead = self.deaths.iter().any(|&(t, who)| who == i && t <= at);
                let health = self
                    .health
                    .iter()
                    .rev()
                    .find(|&&(t, who, _)| who == i && t <= at)
                    .map(|h| h.2);
                let active = self
                    .auras
                    .iter()
                    .filter(|a| a.on == i && a.from <= at && a.to.is_none_or(|to| to > at));
                // Control matters more than immunity, then the longer one.
                let aura = active
                    .max_by_key(|a| {
                        (
                            CATALOG.control.contains(&a.id),
                            a.to.unwrap_or(u32::MAX).saturating_sub(at),
                        )
                    })
                    .map(|a| (a.name.clone(), a.to.map(|to| to - at)));
                Unit {
                    spec: self.players[i].spec.clone(),
                    you: Some(i) == self.me,
                    ally: self.players[i].team == team,
                    health: if dead { Some(0.0) } else { health },
                    dead,
                    aura: if dead { None } else { aura },
                }
            })
            .collect()
    }

    /// Up to `max` casts around the moment: the owner's, kicks and control first.
    pub fn around(&self, at: u32, max: usize) -> Vec<Row> {
        let mut near: Vec<&Event> = self
            .events
            .iter()
            .filter(|e| e.at.abs_diff(at) <= AROUND_MS)
            .collect();
        let rank = |e: &Event| {
            if Some(e.who) == self.me && e.verb != Verb::Landed || e.verb == Verb::Kicked {
                0
            } else if e.verb == Verb::Landed {
                1
            } else if matches!(e.verb, Verb::Started | Verb::Finished) {
                2
            } else {
                3
            }
        };
        near.sort_by_key(|e| (rank(e), e.at.abs_diff(at)));
        near.truncate(max);
        near.sort_by_key(|e| e.at);
        let team = self.my_team();
        near.into_iter()
            .map(|e| Row {
                offset: i64::from(e.at) - i64::from(at),
                who: self.players[e.who].spec.clone(),
                you: Some(e.who) == self.me,
                verb: e.verb,
                spell: e.spell.clone(),
                id: e.id,
                target: e
                    .target
                    .map(|i| (self.players[i].spec.clone(), self.players[i].team == team)),
            })
            .collect()
    }

    /// The owner's ability at a moment, by its base cooldown and charges.
    pub fn readiness(&self, at: u32, id: u32, cd_ms: u32, charges: u32) -> Readiness {
        let max = charges.max(1);
        let (mut have, mut next) = (max, None::<u32>);
        let uses = self.events.iter().filter(|e| {
            Some(e.who) == self.me
                && e.id == id
                && e.at <= at
                && matches!(e.verb, Verb::Cast | Verb::Finished)
        });
        for e in uses {
            while let Some(t) = next.filter(|t| *t <= e.at) {
                have += 1;
                next = (have < max).then(|| t + cd_ms);
            }
            have = have.saturating_sub(1);
            next.get_or_insert(e.at + cd_ms);
        }
        while let Some(t) = next.filter(|t| *t <= at) {
            have += 1;
            next = (have < max).then(|| t + cd_ms);
        }
        match next {
            Some(t) if have == 0 => Readiness::Wait(t - at),
            _ => Readiness::Ready,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.players.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(ms: u32, body: &str) -> String {
        format!(
            "12/1/2026 01:00:{:02}.{:03}-8  {body}\r\n",
            ms / 1000,
            ms % 1000
        )
    }

    fn cast(ms: u32, kind: &str, src: u32, id: u32, hp: u32) -> String {
        let flags = if src == 0 { "0x511" } else { "0x548" };
        line(
            ms,
            &format!(
                "{kind},Player-{src},\"P{src}\",{flags},0,Player-{src},\"P{src}\",{flags},0,{id},\"S{id}\",0x1,Player-{src},0,{hp},100,0,0,0,0,0,0,0,0,0,0,0,0,0,0"
            ),
        )
    }

    #[test]
    fn health_control_casts_and_cooldowns_at_a_moment() {
        let mut log = line(0, "ARENA_MATCH_START,1505,42,3v3,1");
        for (i, spec) in [(0, 254), (1, 267)] {
            log += &line(
                0,
                &format!("COMBATANT_INFO,Player-{i},{i},{}{spec},[]", "0,".repeat(22)),
            );
        }
        log += &cast(1000, "SPELL_CAST_SUCCESS", 0, 147362, 90);
        log += &cast(5000, "SPELL_CAST_START", 1, 116858, 40);
        log += &line(
            6000,
            "SPELL_AURA_APPLIED,Player-1,\"P1\",0x548,0,Player-0,\"P0\",0x511,0,118699,\"Fear\",0x20,DEBUFF",
        );
        log += &line(
            9000,
            "SPELL_AURA_REMOVED,Player-1,\"P1\",0x548,0,Player-0,\"P0\",0x511,0,118699,\"Fear\",0x20,DEBUFF",
        );
        let t = Timelines::parse(&log);
        let units = t.units(7000);
        assert_eq!(units.len(), 2);
        assert!(units[0].you && units[0].spec.name == "Marksmanship");
        assert_eq!(units[0].health, Some(0.9));
        assert_eq!(units[0].aura, Some(("Fear".into(), Some(2000))));
        assert_eq!((units[1].ally, units[1].health), (false, Some(0.4)));
        let rows = t.around(6000, 8);
        let verbs: Vec<Verb> = rows.iter().map(|r| r.verb).collect();
        assert_eq!(verbs, [Verb::Started, Verb::Landed]);
        assert_eq!(rows[0].offset, -1000);
        assert_eq!(t.readiness(7000, 147362, 24000, 1), Readiness::Wait(18000));
        assert_eq!(t.readiness(26000, 147362, 24000, 1), Readiness::Ready);
        assert_eq!(t.readiness(7000, 147362, 24000, 2), Readiness::Ready);
    }
}
