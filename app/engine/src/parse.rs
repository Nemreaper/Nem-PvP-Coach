use super::*;
use chrono::NaiveDateTime;
use std::{
    fs::File,
    hash::{Hash, Hasher},
    io::{BufRead, BufReader},
};
#[derive(Default)]
pub(super) struct Player {
    pub team: u32,
    pub spec: u32,
    pub entries: Vec<u32>,
    pub pvp: Vec<u32>,
    pub gear: Vec<u32>,
}
#[derive(Default)]
pub(super) struct Event {
    pub at: u32,
    pub kind: String,
    pub src: String,
    pub dst: String,
    pub id: u32,
    pub name: String,
    pub extra_id: u32,
    pub extra: String,
    pub damage: Option<u64>,
    pub school: u32,
    pub player_death: bool,
    pub overkill: u64,
    pub position: Option<(String, f32, f32)>,
    pub health: Option<(String, u32, u32)>,
}
#[derive(Default)]
pub(super) struct Segment {
    pub r: Round,
    pub players: BTreeMap<String, Player>,
    pub owners: BTreeMap<String, String>,
    pub me: String,
    pub events: Vec<Event>,
    pub death: Option<(u32, String, u32)>,
    pub own_death: Option<u32>,
    start: i64,
    winner: Option<u32>,
    mmr: Option<[u32; 2]>,
    prep: bool,
}
#[derive(Serialize, Deserialize)]
pub(super) struct Stored {
    pub start: i64,
    pub roster: u64,
    pub round: Round,
}
pub(crate) fn stamp(date: &str) -> Option<i64> {
    let end = date.find('.')? + 4;
    let t = NaiveDateTime::parse_from_str(date.get(..end)?, "%m/%d/%Y %H:%M:%S%.3f").ok()?;
    let offset = date.get(end..)?.parse::<i64>().unwrap_or(0);
    Some(t.and_utc().timestamp_millis() - offset * 3600000)
}
fn numbers(s: &str) -> Vec<u32> {
    s.split(',')
        .filter_map(|v| v.trim_matches(['(', ')']).parse().ok())
        .collect()
}
fn owned(flags: &str) -> bool {
    u32::from_str_radix(flags.trim_start_matches("0x"), 16).is_ok_and(|v| v & 0x401 == 0x401)
}
impl Segment {
    fn finish(mut self) -> Stored {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        if self.players.len() == 6 {
            for id in self.players.keys() {
                id.hash(&mut h)
            }
        }
        let roster = if self.players.len() == 6 {
            h.finish()
        } else {
            0
        };
        let shuffle = self.r.bracket == "Shuffle";
        if shuffle && let Some((at, _, _)) = &self.death {
            self.r.duration_ms = *at;
            self.events.retain(|e| e.at <= *at);
        }
        self.r.complete = if shuffle {
            self.death.is_some() || self.prep
        } else {
            self.r.has_end
        };
        self.r.rules = (RULE_VERSION, DATA_REVISION);
        self.r.reason = "No confirmed winner or local team.".into();
        if let Some(me) = self.players.get(&self.me) {
            self.r.own = spec(me.spec);
            for p in self.players.values() {
                if p.team == me.team {
                    self.r.allies.push(spec(p.spec))
                } else {
                    self.r.enemies.push(spec(p.spec))
                }
            }
            let mut winner = None;
            if !shuffle && self.winner.is_some() {
                winner = self.winner;
                self.r.reason = "Arena match end.".into();
                self.r.team_mmr = self
                    .mmr
                    .filter(|_| matches!(self.r.bracket.as_str(), "3v3" | "2v2"))
                    .map(|mut a| {
                        if me.team == 1 {
                            a.swap(0, 1)
                        }
                        a
                    });
            } else if shuffle && let Some((_, target, id)) = &self.death {
                winner = Some(1 - self.players[target].team);
                self.r.reason = if *id == 211319 {
                    "Spirit of Redemption (211319)."
                } else {
                    "First conscious player death."
                }
                .into();
            }
            self.r.result = match winner {
                Some(w) if w == me.team => Outcome::Win,
                Some(0 | 1) => Outcome::Loss,
                _ => Outcome::Unknown,
            };
            if shuffle {
                self.own_death = self.own_death.filter(|at| *at <= self.r.duration_ms);
            }
            analyze::run(&mut self);
        } else {
            self.r.complete = false;
            self.r.own = spec(0);
            self.r.reason =
                "Missing local COMBATANT_INFO or player identity. Check advanced combat logging."
                    .into();
        }
        Stored {
            round: self.r,
            start: self.start,
            roster,
        }
    }
    fn line(&mut self, date: &str, body: &str, end: u64) {
        // Only quoted spell names may contain commas in the event prefix.
        let mut quoted = false;
        let f: Vec<_> = body
            .split(|c| {
                if c == '"' {
                    quoted = !quoted;
                }
                c == ',' && !quoted
            })
            .collect();
        let get = |i| f.get(i).copied().unwrap_or("");
        let kind = get(0);
        if self.prep && kind != "ARENA_MATCH_END" {
            return;
        }
        let Some(time) = stamp(date) else { return };
        let Ok(at) = u32::try_from(time - self.start) else {
            return;
        };
        self.r.replay.end = end;
        if kind == "ARENA_MATCH_END" {
            self.r.has_end = true;
            if self.r.bracket != "Shuffle" {
                self.winner = get(1).parse().ok();
                self.r.duration_ms = get(2)
                    .parse::<u32>()
                    .ok()
                    .and_then(|d| d.checked_mul(1000))
                    .unwrap_or(at);
                if let (Ok(a), Ok(b)) = (get(3).parse(), get(4).parse())
                    && a > 0
                    && b > 0
                {
                    self.mmr = Some([a, b]);
                }
            }
            return;
        }
        self.r.duration_ms = at;
        if kind == "COMBATANT_INFO" {
            let (Ok(team @ 0..=1), Ok(spec)) = (get(2).parse::<u32>(), get(25).parse()) else {
                return;
            };
            let (tree, pvp) = body
                .split_once('[')
                .and_then(|(_, x)| x.split_once("],"))
                .unwrap_or_default();
            let entries = tree
                .split("),")
                .filter_map(|s| {
                    let v = numbers(s);
                    (v.len() == 3 && v[2] > 0).then(|| v[1])
                })
                .collect();
            // Item rows start with (item ID, item level, (enchants...)).
            let gear = pvp
                .split_once("[(")
                .map(|(_, items)| {
                    items
                        .split("),(")
                        .filter_map(|row| {
                            let mut cols = row.splitn(3, ',');
                            let item = cols.next()?.parse().ok()?;
                            cols.next()?.parse::<u32>().ok()?;
                            cols.next()?.starts_with('(').then_some(item)
                        })
                        .collect()
                })
                .unwrap_or_default();
            self.players.insert(
                get(1).into(),
                Player {
                    gear,
                    team,
                    spec,
                    entries,
                    pvp: numbers(pvp.split("),").next().unwrap_or("")),
                },
            );
            return;
        }
        if f.len() < 10 {
            return;
        }
        let (src, dst) = (get(1), get(5));
        for (id, flags) in [(src, get(3)), (dst, get(7))] {
            if id.starts_with("Player-") && owned(flags) {
                self.me = id.into()
            }
        }
        let id = get(9).parse().unwrap_or(0);
        if kind == "SPELL_AURA_APPLIED" && id == 32727 && self.r.bracket == "Shuffle" && at > 1000 {
            self.prep = true;
            return;
        }
        let player_death = self.players.contains_key(dst)
            && ((kind == "UNIT_DIED" && get(9) == "0")
                || (kind == "SPELL_AURA_APPLIED" && id == 211319));
        if player_death {
            if dst == self.me {
                self.own_death.get_or_insert(at);
            }
            self.death.get_or_insert((at, dst.into(), id));
        }
        let swing = kind == "SWING_DAMAGE";
        let swing_missed = kind == "SWING_MISSED";
        let base = if swing { 9 } else { 12 };
        if kind == "SPELL_SUMMON" && self.players.contains_key(src) {
            self.owners.insert(dst.into(), src.into());
        }
        if kind != "SPELL_ABSORBED"
            && (get(base).starts_with("Creature-") || get(base).starts_with("Pet-"))
            && self.players.contains_key(get(base + 1))
        {
            self.owners.insert(get(base).into(), get(base + 1).into());
        }
        let damage = if matches!(
            kind,
            "SWING_DAMAGE"
                | "SPELL_DAMAGE"
                | "SPELL_PERIODIC_DAMAGE"
                | "RANGE_DAMAGE"
                | "DAMAGE_SHIELD"
                | "DAMAGE_SPLIT"
        ) {
            get(if f.len() >= base + 29 {
                base + 19
            } else {
                base
            })
            .parse()
            .ok()
        } else {
            None
        };
        let has_adv_unit = kind != "SPELL_ABSORBED" && get(base).starts_with("Player-");
        let position = if has_adv_unit {
            get(base + 14)
                .parse()
                .ok()
                .zip(get(base + 15).parse().ok())
                .map(|(x, y)| (get(base).into(), x, y))
        } else {
            None
        };
        let health = if has_adv_unit {
            get(base + 2)
                .parse::<u32>()
                .ok()
                .zip(get(base + 3).parse::<u32>().ok())
                .filter(|&(cur, max)| max > 0 && cur <= max)
                .map(|(cur, max)| (get(base).into(), cur, max))
        } else {
            None
        };
        if damage.is_none()
            && position.is_none()
            && health.is_none()
            && !matches!(
                kind,
                "SPELL_CAST_SUCCESS"
                    | "SPELL_CAST_START"
                    | "SPELL_CAST_FAILED"
                    | "SPELL_INTERRUPT"
                    | "SPELL_DISPEL"
                    | "SPELL_STOLEN"
                    | "SPELL_MISSED"
                    | "SWING_MISSED"
                    | "RANGE_MISSED"
                    | "SPELL_PERIODIC_MISSED"
                    | "SPELL_AURA_APPLIED"
                    | "SPELL_AURA_REFRESH"
                    | "SPELL_AURA_REMOVED"
                    | "SPELL_AURA_BROKEN"
                    | "SPELL_AURA_BROKEN_SPELL"
                    | "UNIT_DIED"
            )
        {
            return;
        }
        let has_extra_spell = matches!(
            kind,
            "SPELL_INTERRUPT" | "SPELL_DISPEL" | "SPELL_STOLEN" | "SPELL_AURA_BROKEN_SPELL"
        );
        let extra_id = if has_extra_spell {
            get(12).parse().unwrap_or(0)
        } else {
            0
        };
        let extra = if swing_missed {
            get(9)
        } else if has_extra_spell {
            get(13)
        } else {
            get(12)
        }
        .trim_matches('"')
        .into();
        let school = if swing || swing_missed {
            1
        } else if damage.is_some() {
            let s = get(if f.len() >= base + 29 {
                base + 22
            } else {
                base + 3
            });
            s.parse().unwrap_or_else(|_| {
                u32::from_str_radix(get(11).trim_start_matches("0x"), 16).unwrap_or(0)
            })
        } else {
            let raw = get(11);
            if let Some(hex) = raw.strip_prefix("0x").or_else(|| raw.strip_prefix("0X")) {
                u32::from_str_radix(hex, 16).unwrap_or(0)
            } else {
                raw.parse().unwrap_or(0)
            }
        };
        self.events.push(Event {
            at,
            kind: kind.into(),
            src: src.into(),
            dst: dst.into(),
            id: if swing || swing_missed { 0 } else { id },
            name: if swing || swing_missed {
                "Melee".into()
            } else {
                get(10).trim_matches('"').into()
            },
            extra_id,
            extra,
            position,
            health,
            damage,
            player_death,
            school,
            overkill: if damage.is_some() {
                get(if f.len() >= base + 29 {
                    base + 21
                } else {
                    base + 2
                })
                .parse()
                .unwrap_or(0)
            } else {
                0
            },
        });
    }
}
pub(super) fn parse(file: &Path) -> Result<Vec<Stored>> {
    let reader = BufReader::with_capacity(256 * 1024, File::open(file)?);
    parse_reader(reader, file)
}

#[cfg(test)]
pub(crate) fn parse_str(log: &str) -> Vec<Stored> {
    parse_reader(std::io::Cursor::new(log.as_bytes()), Path::new("test.txt")).unwrap()
}

fn parse_reader<R: BufRead>(mut reader: R, file: &Path) -> Result<Vec<Stored>> {
    let mut bytes = Vec::new();
    let mut offset = 0;
    let mut current: Option<Segment> = None;
    let mut out = vec![];
    let mut build = String::new();
    loop {
        bytes.clear();
        let n = reader.read_until(b'\n', &mut bytes)?;
        if n == 0 || !bytes.ends_with(b"\n") {
            break;
        }
        let begin = offset;
        offset += n as u64;
        let Ok(line) = std::str::from_utf8(&bytes) else {
            continue;
        };
        let Some((date, body)) = line.trim_end().split_once("  ") else {
            continue;
        };
        let kind = body.split(',').next().unwrap_or("");
        if matches!(
            kind,
            "COMBAT_LOG_VERSION" | "ZONE_CHANGE" | "ARENA_MATCH_START"
        ) {
            if let Some(s) = current.take() {
                out.push(s.finish())
            }
            if kind == "COMBAT_LOG_VERSION" {
                build = body.split(',').nth(5).unwrap_or("").into()
            }
            if kind != "ARENA_MATCH_START" {
                continue;
            }
            let Some(start) = stamp(date) else { continue };
            let mut f = body.split(',');
            let Ok(map_id) = f.nth(1).unwrap_or("").parse() else {
                continue;
            };
            let label = f.nth(1).unwrap_or("").trim_matches('"');
            let bracket = match label {
                "Rated Solo Shuffle" | "Solo Shuffle" => "Shuffle",
                "3v3" | "2v2" if f.next() != Some("0") => label,
                "Skirmish" | "2v2" | "3v3" | "Arena Skirmish" => "Skirmish",
                "Battleground Blitz" | "Rated Battleground Blitz" | "Blitz" => "Blitz",
                "Rated Battleground" | "Rated Battlegrounds" | "Rated BG" | "RBG" => "RBG",
                "Unrated Battleground"
                | "Unrated Battlegrounds"
                | "Unrated BG"
                | "Battleground"
                | "Random Battleground"
                | "Epic Battleground"
                | "BG" => "Unrated BG",
                _ => continue,
            };
            let r = Round {
                id: format!("{start}-{map_id}-{bracket}"),
                date: date.into(),
                bracket: bracket.into(),
                map_id,
                map: DATA
                    .maps
                    .get(&map_id)
                    .cloned()
                    .unwrap_or_else(|| format!("Map {map_id}")),
                replay: Replay {
                    file: file.into(),
                    start: begin,
                    end: offset,
                    build: build.clone(),
                },
                ..Default::default()
            };
            current = Some(Segment {
                start,
                r,
                ..Default::default()
            });
        } else if let Some(s) = current.as_mut() {
            s.line(date, body, offset);
            if s.r.has_end {
                out.push(current.take().unwrap().finish())
            }
        }
    }
    if let Some(s) = current {
        out.push(s.finish())
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wave1_parser_events_extra_id_and_health_validation() {
        let log = "\
12/1/2026 01:00:00.000-8  COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7\r\n\
12/1/2026 01:00:00.000-8  ARENA_MATCH_START,1505,42,2v2,1\r\n\
12/1/2026 01:00:00.000-8  COMBATANT_INFO,Player-0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,254,[],(0),[]\r\n\
12/1/2026 01:00:00.000-8  COMBATANT_INFO,Player-1,1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,257,[],(0),[]\r\n\
12/1/2026 01:00:01.000-8  SPELL_DISPEL,Player-0,\"P0\",0x511,0,Player-1,\"P1\",0x548,0,19801,\"Tranquilizing Shot\",0x8,119611,\"Renewing Mist\",8,BUFF\r\n\
12/1/2026 01:00:02.000-8  SPELL_STOLEN,Player-1,\"P1\",0x548,0,Player-0,\"P0\",0x511,0,30449,\"Spellsteal\",0x40,212295,\"Nether Ward\",32,BUFF\r\n\
12/1/2026 01:00:03.000-8  SWING_MISSED,Player-1,\"P1\",0x548,0,Player-0,\"P0\",0x511,0,DODGE,nil\r\n\
12/1/2026 01:00:04.000-8  SWING_MISSED,Player-1,\"P1\",0x548,0,Player-0,\"P0\",0x511,0,ABSORB,1,5000,5000,nil\r\n\
12/1/2026 01:00:05.000-8  RANGE_MISSED,Player-0,\"P0\",0x511,0,Player-1,\"P1\",0x548,0,19434,\"Aimed Shot\",0x1,IMMUNE,nil\r\n\
12/1/2026 01:00:06.000-8  SPELL_PERIODIC_MISSED,Player-0,\"P0\",0x511,0,Player-1,\"P1\",0x548,0,146739,\"Corruption\",0x20,ABSORB,nil,6000,7000,nil,ST\r\n\
12/1/2026 01:00:07.000-8  SWING_DAMAGE,Player-0,\"P0\",0x511,0,Player-1,\"P1\",0x548,0,Player-0,0000000000000000,700000,1000000,0,0,0,0,0,0,0,0,0,0,-10.0,20.0,0,0.0,340,5000,5000,-1,1,0,0,0,nil,nil,nil\r\n\
12/1/2026 01:00:08.000-8  SPELL_DAMAGE,Player-0,\"P0\",0x511,0,Player-1,\"P1\",0x548,0,19434,\"Aimed Shot\",0x1,Player-1,0000000000000000,500000,1000000,0,0,0,0,0,0,0,0,0,0,-12.0,22.0,0,0.0,340,9000,9000,-1,1,0,0,0,nil,nil,nil\r\n\
12/1/2026 01:00:09.000-8  SPELL_CAST_SUCCESS,Player-0,\"P0\",0x511,0,Player-1,\"P1\",0x548,0,116858,\"Chaos Bolt\",0x4,Player-0,0000000000000000,1200000,1000000,0,0,0,0,0,0,0,0,0,0,-10.0,20.0,0,0.0,340\r\n\
12/1/2026 01:00:10.000-8  SPELL_CAST_SUCCESS,Player-1,\"P1\",0x548,0,Player-0,\"P0\",0x511,0,589,\"Shadow Word: Pain\",0x20,Player-1,0000000000000000,0,0,0,0,0,0,0,0,0,0,0,0,-12.0,22.0,0,0.0,340\r\n\
12/1/2026 01:00:11.000-8  SPELL_ABSORBED,Player-0,\"P0\",0x511,0,Player-1,\"P1\",0x548,0,146739,\"Corruption\",0x20,Player-1,\"P1\",0x548,0,414143,\"Shield\",0x8,6000,7000,nil\r\n\
12/1/2026 01:00:12.000-8  ARENA_MATCH_END,0,12,0,0\r\n";

        let mut seg = Segment::default();
        seg.r.bracket = "2v2".into();
        seg.start = stamp("12/1/2026 01:00:00.000-8").unwrap();
        for l in log.lines().skip(2) {
            let (d, b) = l.split_once("  ").unwrap();
            seg.line(d, b, 0);
        }

        let dispel = seg.events.iter().find(|e| e.kind == "SPELL_DISPEL").unwrap();
        assert_eq!(dispel.extra_id, 119611);
        assert_eq!(dispel.extra, "Renewing Mist");

        let stolen = seg.events.iter().find(|e| e.kind == "SPELL_STOLEN").unwrap();
        assert_eq!(stolen.extra_id, 212295);
        assert_eq!(stolen.extra, "Nether Ward");

        let swings: Vec<_> = seg
            .events
            .iter()
            .filter(|e| e.kind == "SWING_MISSED")
            .collect();
        assert_eq!(swings.len(), 2);
        assert_eq!(swings[0].extra, "DODGE");
        assert_eq!(swings[1].extra, "ABSORB");

        let range_m = seg.events.iter().find(|e| e.kind == "RANGE_MISSED").unwrap();
        assert_eq!(range_m.extra, "IMMUNE");
        assert_eq!(range_m.school, 1);

        let per_m = seg
            .events
            .iter()
            .find(|e| e.kind == "SPELL_PERIODIC_MISSED")
            .unwrap();
        assert_eq!(per_m.extra, "ABSORB");
        assert_eq!(per_m.school, 32);

        // SWING_DAMAGE assigns advanced health sample to the attacker (Player-0).
        let swing_dmg = seg.events.iter().find(|e| e.kind == "SWING_DAMAGE").unwrap();
        assert_eq!(
            swing_dmg.health,
            Some(("Player-0".into(), 700_000, 1_000_000))
        );

        // SPELL_DAMAGE assigns advanced health sample to the target (Player-1).
        let spell_dmg = seg.events.iter().find(|e| e.kind == "SPELL_DAMAGE").unwrap();
        assert_eq!(
            spell_dmg.health,
            Some(("Player-1".into(), 500_000, 1_000_000))
        );

        // Invalid health (cur > max, and max == 0) must be rejected, while hex school stays intact.
        let casts: Vec<_> = seg
            .events
            .iter()
            .filter(|e| e.kind == "SPELL_CAST_SUCCESS")
            .collect();
        assert_eq!(casts.len(), 2);
        assert_eq!(casts[0].health, None, "cur > max must be rejected");
        assert_eq!(casts[0].school, 4, "SPELL_CAST_SUCCESS school must come from field 11");
        assert_eq!(casts[1].health, None, "max == 0 must be rejected");
        assert_eq!(casts[1].school, 32);

        // SPELL_ABSORBED stays excluded in Wave 1.
        assert!(seg.events.iter().all(|e| e.kind != "SPELL_ABSORBED"));
    }
}
