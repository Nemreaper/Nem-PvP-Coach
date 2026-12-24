use super::*;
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
#[inline]
const fn is_leap_year(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

#[inline]
const fn days_in_month(y: i32, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(y) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

/// Days since 1970-01-01 (Howard Hinnant's civil-to-days formula; exact for proleptic Gregorian).
#[inline]
const fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = y as i64 - if m <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m = m as u64;
    let d = d as u64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64 - 719_468
}

#[inline]
fn parse_1_or_2_digits(b: &[u8], i: &mut usize) -> Option<u32> {
    let d0 = b.get(*i)?.wrapping_sub(b'0');
    if d0 > 9 {
        return None;
    }
    *i += 1;
    if let Some(&c1) = b.get(*i) {
        let d1 = c1.wrapping_sub(b'0');
        if d1 <= 9 {
            *i += 1;
            return Some(u32::from(d0) * 10 + u32::from(d1));
        }
    }
    Some(u32::from(d0))
}

#[inline]
fn parse_fixed_digits(b: &[u8], i: &mut usize, n: usize) -> Option<u32> {
    let slice = b.get(*i..*i + n)?;
    let mut val = 0u32;
    for &c in slice {
        let d = c.wrapping_sub(b'0');
        if d > 9 {
            return None;
        }
        val = val * 10 + u32::from(d);
    }
    *i += n;
    Some(val)
}

pub(crate) fn stamp(date: &str) -> Option<i64> {
    let b = date.as_bytes();
    let mut i = 0;
    let month = parse_1_or_2_digits(b, &mut i)?;
    if month == 0 || month > 12 || *b.get(i)? != b'/' {
        return None;
    }
    i += 1;
    let day = parse_1_or_2_digits(b, &mut i)?;
    if day == 0 || *b.get(i)? != b'/' {
        return None;
    }
    i += 1;
    let year = parse_fixed_digits(b, &mut i, 4)? as i32;
    if day > days_in_month(year, month) {
        return None;
    }
    if !b.get(i)?.is_ascii_whitespace() {
        return None;
    }
    while b.get(i).is_some_and(u8::is_ascii_whitespace) {
        i += 1;
    }
    let hour = parse_1_or_2_digits(b, &mut i)?;
    if hour > 23 || *b.get(i)? != b':' {
        return None;
    }
    i += 1;
    let min = parse_1_or_2_digits(b, &mut i)?;
    if min > 59 || *b.get(i)? != b':' {
        return None;
    }
    i += 1;
    let sec = parse_1_or_2_digits(b, &mut i)?;
    if sec > 59 || *b.get(i)? != b'.' {
        return None;
    }
    i += 1;
    let ms = parse_fixed_digits(b, &mut i, 3)?;
    let days = days_from_civil(year, month, day);
    let secs = days
        .checked_mul(86_400)?
        .checked_add(i64::from(hour) * 3_600 + i64::from(min) * 60 + i64::from(sec))?;
    let ts_ms = secs.checked_mul(1_000)?.checked_add(i64::from(ms))?;
    let rest = date.get(i..)?;
    let offset = if rest.is_empty() {
        0
    } else {
        rest.parse::<i64>().unwrap_or(0)
    };
    let offset_ms = offset.checked_mul(3_600_000)?;
    ts_ms.checked_sub(offset_ms)
}

/// Split `body` on unquoted ASCII commas into reusable `(start, end)` byte-range spans,
/// stopping after `max_fields` fields have been recorded (`usize::MAX` for all fields).
/// Safe on arbitrary UTF-8 because ASCII `"` (`0x22`) and `,` (`0x2C`) never appear inside multi-byte sequences.
#[inline]
fn split_csv_ranges(body: &str, out: &mut Vec<(usize, usize)>, max_fields: usize) {
    out.clear();
    let bytes = body.as_bytes();
    let mut quoted = false;
    let mut start = 0;
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'"' {
            quoted = !quoted;
        } else if b == b',' && !quoted {
            out.push((start, i));
            start = i + 1;
            if out.len() >= max_fields {
                return;
            }
        }
    }
    out.push((start, bytes.len()));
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
    #[cfg(test)]
    fn line(&mut self, date: &str, body: &str, end: u64) {
        let mut ranges = Vec::with_capacity(48);
        self.line_with(date, body, end, &mut ranges);
    }
    fn line_with(&mut self, date: &str, body: &str, end: u64, ranges: &mut Vec<(usize, usize)>) {
        let raw_kind = if !body.starts_with('"') {
            Some(body.split_once(',').map_or(body, |(k, _)| k))
        } else {
            None
        };
        if self.prep && raw_kind.is_some_and(|k| k != "ARENA_MATCH_END") {
            return;
        }
        let Some(time) = stamp(date) else { return };
        let Some(at) = time
            .checked_sub(self.start)
            .and_then(|d| u32::try_from(d).ok())
        else {
            return;
        };
        let is_absorbed = raw_kind == Some("SPELL_ABSORBED");
        // Only quoted spell names may contain commas in the event prefix.
        split_csv_ranges(body, ranges, if is_absorbed { 10 } else { usize::MAX });
        let get = |i: usize| -> &str {
            ranges
                .get(i)
                .map_or("", |&(s, e)| &body[s..e])
        };
        let kind = get(0);
        if self.prep && kind != "ARENA_MATCH_END" {
            return;
        }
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
        self.r.duration_ms = self.r.duration_ms.max(at);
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
        let field_count = ranges.len();
        if field_count < 10 {
            return;
        }
        let (src, dst) = (get(1), get(5));
        for (id, flags) in [(src, get(3)), (dst, get(7))] {
            if id != self.me && id.starts_with("Player-") && owned(flags) {
                self.me.clear();
                self.me.push_str(id);
            }
        }
        if kind == "SPELL_ABSORBED" {
            return;
        }
        let swing = kind == "SWING_DAMAGE";
        let swing_missed = kind == "SWING_MISSED";
        let id = if swing || swing_missed {
            0
        } else {
            get(9).parse().unwrap_or(0)
        };
        if kind == "SPELL_AURA_APPLIED" && id == 32727 && self.r.bracket == "Shuffle" && at > 1000 {
            self.prep = true;
            return;
        }
        let player_death = ((kind == "UNIT_DIED" && get(9) == "0")
            || (kind == "SPELL_AURA_APPLIED" && id == 211319))
            && self.players.contains_key(dst);
        if player_death {
            if dst == self.me {
                self.own_death.get_or_insert(at);
            }
            self.death.get_or_insert((at, dst.into(), id));
        }
        let base = if swing { 9 } else { 12 };
        if kind == "SPELL_SUMMON"
            && self.players.contains_key(src)
            && self.owners.get(dst).map(String::as_str) != Some(src)
        {
            self.owners.insert(dst.into(), src.into());
        }
        let adv_unit = get(base);
        if adv_unit.starts_with("Creature-") || adv_unit.starts_with("Pet-") {
            let adv_owner = get(base + 1);
            if self.players.contains_key(adv_owner)
                && self.owners.get(adv_unit).map(String::as_str) != Some(adv_owner)
            {
                self.owners.insert(adv_unit.into(), adv_owner.into());
            }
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
            get(if field_count >= base + 29 {
                base + 19
            } else {
                base
            })
            .parse()
            .ok()
        } else {
            None
        };
        let has_adv_unit = adv_unit.starts_with("Player-");
        let position = if has_adv_unit {
            get(base + 14)
                .parse()
                .ok()
                .zip(get(base + 15).parse().ok())
                .map(|(x, y)| (adv_unit.into(), x, y))
        } else {
            None
        };
        let health = if has_adv_unit {
            get(base + 2)
                .parse::<u32>()
                .ok()
                .zip(get(base + 3).parse::<u32>().ok())
                .filter(|&(cur, max)| max > 0 && cur <= max)
                .map(|(cur, max)| (adv_unit.into(), cur, max))
        } else {
            None
        };
        let is_core_kind = matches!(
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
        );
        if damage.is_none() && !is_core_kind {
            if position.is_some() || health.is_some() {
                self.events.push(Event {
                    at,
                    position,
                    health,
                    ..Default::default()
                });
            }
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
            get(9).trim_matches('"').into()
        } else if has_extra_spell {
            get(13).trim_matches('"').into()
        } else if matches!(
            kind,
            "SPELL_CAST_FAILED" | "SPELL_MISSED" | "RANGE_MISSED" | "SPELL_PERIODIC_MISSED"
        ) {
            get(12).trim_matches('"').into()
        } else {
            String::new()
        };
        let school = if swing || swing_missed {
            1
        } else if damage.is_some() {
            let s = get(if field_count >= base + 29 {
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
        let needs_name = damage.is_some()
            || matches!(
                kind,
                "SPELL_AURA_APPLIED"
                    | "SPELL_AURA_REFRESH"
                    | "SPELL_CAST_SUCCESS"
                    | "SPELL_CAST_START"
                    | "SPELL_DISPEL"
                    | "SPELL_MISSED"
                    | "RANGE_MISSED"
            );
        self.events.push(Event {
            at,
            kind: kind.into(),
            src: src.into(),
            dst: dst.into(),
            id,
            name: if !needs_name {
                String::new()
            } else if swing || swing_missed {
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
                get(if field_count >= base + 29 {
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

const MAX_LINE_BYTES: usize = 4 * 1024 * 1024;

/// Read a single `\n`-terminated line into `buf`, capping allocation at `MAX_LINE_BYTES`.
/// Returns `Ok(Some((bytes_read, truncated)))` for a complete line, or `Ok(None)` at EOF / incomplete trailing line.
fn read_bounded_line<R: BufRead>(reader: &mut R, buf: &mut Vec<u8>) -> std::io::Result<Option<(u64, bool)>> {
    buf.clear();
    let mut total: u64 = 0;
    let mut truncated = false;
    loop {
        let avail = reader.fill_buf()?;
        if avail.is_empty() {
            return Ok(None);
        }
        let (consume, found_nl) = match avail.iter().position(|&b| b == b'\n') {
            Some(pos) => (pos + 1, true),
            None => (avail.len(), false),
        };
        if !truncated {
            if buf.len().saturating_add(consume) <= MAX_LINE_BYTES {
                buf.extend_from_slice(&avail[..consume]);
            } else {
                truncated = true;
                buf.clear();
            }
        }
        reader.consume(consume);
        total += consume as u64;
        if found_nl {
            return Ok(Some((total, truncated)));
        }
    }
}

fn parse_reader<R: BufRead>(reader: R, file: &Path) -> Result<Vec<Stored>> {
    let mut out = vec![];
    parse_reader_each(reader, file, |s| out.push(s.finish()))?;
    Ok(out)
}

fn parse_reader_each<R: BufRead>(
    mut reader: R,
    file: &Path,
    mut on_segment: impl FnMut(Segment),
) -> Result<()> {
    let mut bytes = Vec::new();
    let mut ranges = Vec::with_capacity(64);
    let mut offset: u64 = 0;
    let mut current: Option<Segment> = None;
    let mut build = String::new();

    let mut process_line = |line_bytes: &[u8], begin: u64, end: u64| {
        let Ok(line) = std::str::from_utf8(line_bytes) else {
            return;
        };
        let Some((date, body)) = line.trim_end().split_once("  ") else {
            return;
        };
        let kind = body.split_once(',').map_or(body, |(k, _)| k);
        if matches!(
            kind,
            "COMBAT_LOG_VERSION" | "ZONE_CHANGE" | "ARENA_MATCH_START"
        ) {
            if let Some(s) = current.take() {
                on_segment(s);
            }
            if kind == "COMBAT_LOG_VERSION" {
                build = body.split(',').nth(5).unwrap_or("").into()
            }
            if kind != "ARENA_MATCH_START" {
                return;
            }
            let Some(start) = stamp(date) else { return };
            let mut f = body.split(',');
            let Ok(map_id) = f.nth(1).unwrap_or("").parse() else {
                return;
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
                _ => return,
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
                    end,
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
            s.line_with(date, body, end, &mut ranges);
            if s.r.has_end {
                on_segment(current.take().unwrap());
            }
        }
    };

    loop {
        // Fast zero-copy path: process all complete '\n'-terminated lines inside the current BufReader slice.
        let consumed = {
            let avail = reader.fill_buf()?;
            if avail.is_empty() {
                break;
            }
            let mut pos = 0;
            while let Some(rel) = avail[pos..].iter().position(|&b| b == b'\n') {
                let line_len = rel + 1;
                let begin = offset;
                offset += line_len as u64;
                if line_len <= MAX_LINE_BYTES {
                    process_line(&avail[pos..pos + line_len], begin, offset);
                }
                pos += line_len;
            }
            pos
        };
        if consumed > 0 {
            reader.consume(consumed);
            continue;
        }
        // Slow path: line spans a buffer boundary or exceeds BufReader capacity (enforce 4 MiB line cap).
        let Some((n, truncated)) = read_bounded_line(&mut reader, &mut bytes)? else {
            break;
        };
        let begin = offset;
        offset += n;
        if !truncated {
            process_line(&bytes, begin, offset);
        }
    }
    if let Some(s) = current {
        on_segment(s);
    }
    Ok(())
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

    #[test]
    fn breakit_f3_line_cap_rejects_and_bounds_lines_over_4mib() {
        // Construct a syntactically valid ARENA_MATCH_START line padded past MAX_LINE_BYTES (4 MiB).
        let mut oversized = b"12/1/2026 01:00:00.000-8  ARENA_MATCH_START,1505,42,2v2,1,".to_vec();
        oversized.resize(MAX_LINE_BYTES + 128, b'X');
        oversized.push(b'\n');
        let second = b"12/1/2026 01:00:01.000-8  ZONE_CHANGE\n";

        let mut stream = oversized.clone();
        stream.extend_from_slice(second);
        let mut cursor = std::io::Cursor::new(stream.as_slice());
        let mut buf = Vec::new();

        // Direct read_bounded_line check: oversized line is flagged truncated, buffer stays bounded <= 4 MiB,
        // and consumed byte count stays exact so the next line reads cleanly.
        let first = read_bounded_line(&mut cursor, &mut buf).unwrap();
        assert_eq!(first, Some((oversized.len() as u64, true)));
        assert!(buf.is_empty());
        assert!(buf.capacity() <= MAX_LINE_BYTES);

        let next = read_bounded_line(&mut cursor, &mut buf).unwrap();
        assert_eq!(next, Some((second.len() as u64, false)));
        assert_eq!(buf.as_slice(), second);

        // End-to-end parse_reader check: reverting to unbounded read_until would parse the
        // oversized ARENA_MATCH_START and return 1 round, causing this assertion to fail.
        let rounds = parse_reader(
            std::io::Cursor::new(oversized.as_slice()),
            Path::new("oversized.txt"),
        )
        .unwrap();
        assert!(
            rounds.is_empty(),
            "oversized >4 MiB ARENA_MATCH_START line must be skipped by the 4 MiB line cap"
        );
    }

    #[test]
    fn fast_stamp_matches_chrono_reference_across_edge_cases() {
        fn chrono_stamp(date: &str) -> Option<i64> {
            let end = date.find('.')? + 4;
            let t = chrono::NaiveDateTime::parse_from_str(
                date.get(..end)?,
                "%m/%d/%Y %H:%M:%S%.3f",
            )
            .ok()?;
            let offset = date.get(end..)?.parse::<i64>().unwrap_or(0);
            let offset_ms = offset.checked_mul(3_600_000)?;
            t.and_utc().timestamp_millis().checked_sub(offset_ms)
        }

        let cases = [
            // Standard WoW timestamps (single & double digit month/day/time, positive/negative/zero/missing tz)
            "12/14/2026 16:19:45.676-8",
            "1/1/2026 00:00:00.000-8",
            "01/05/2026 1:2:3.004+0",
            "9/9/1999 23:59:59.999+14",
            "12/31/1969 23:59:59.999+0",
            "1/1/1970 00:00:00.000",
            "1/1/1970 00:00:00.000-12",
            "6/15/2026 12:30:45.123garbage",
            // Leap-year and century boundaries
            "2/29/2024 12:00:00.000-8",
            "2/29/2000 00:00:00.000+0",
            "2/29/2026 12:00:00.000-8",
            "2/29/1900 12:00:00.000-8",
            "2/28/2026 23:59:59.999-8",
            "4/31/2026 10:00:00.000-8",
            "12/32/2026 10:00:00.000-8",
            // Invalid dates, times, milliseconds, and extreme timezone offsets
            "0/10/2026 01:00:00.000-8",
            "13/10/2026 01:00:00.000-8",
            "12/0/2026 01:00:00.000-8",
            "12/1/2026 24:00:00.000-8",
            "12/1/2026 01:60:00.000-8",
            "12/1/2026 01:00:61.000-8",
            "12/1/2026 01:00:00.0-8",
            "12/1/2026 01:00:00.00-8",
            "12/1/2026 01:00:00-8",
            "NO_TIMESTAMP_AT_ALL",
            "",
            "12/1/2026 01:00:00.00099999999999999999",
            "12/1/2026 01:00:00.000-99999999999999999",
            "12/1/2026 01:00:00.00099999999999999999999999",
        ];

        for c in cases {
            assert_eq!(
                stamp(c),
                chrono_stamp(c),
                "fast stamp() diverged from chrono on input {c:?}"
            );
        }
        // Strict 4-digit year check: reject 2-digit years rather than parsing as 0026 AD.
        assert_eq!(stamp("12/1/26 01:00:00.000-8"), None);
    }

    #[test]
    fn split_csv_ranges_matches_char_splitter() {
        let cases = [
            "",
            "SINGLE",
            "a,b,c,",
            "SPELL_CAST_SUCCESS,Player-0,\"Aimed, Shot\",0x511,\"Üñî,çødé\"",
            "SPELL_CAST_SUCCESS,Player-0,\"Unclosed Quote,0x511,0",
        ];
        let mut ranges = Vec::new();
        for body in cases {
            let mut quoted = false;
            let expected: Vec<&str> = body
                .split(|c| {
                    if c == '"' {
                        quoted = !quoted;
                    }
                    c == ',' && !quoted
                })
                .collect();
            split_csv_ranges(body, &mut ranges, usize::MAX);
            let actual: Vec<&str> = ranges.iter().map(|&(s, e)| &body[s..e]).collect();
            assert_eq!(actual, expected, "split_csv_ranges diverged on {body:?}");
        }
    }

    #[test]
    #[ignore]
    fn bench_stage2_hotspots() {
        use std::time::Instant;

        fn median_ms(mut samples: Vec<f64>) -> f64 {
            samples.sort_by(|a, b| a.total_cmp(b));
            samples[samples.len() / 2]
        }

        fn parse_only(path: &Path) -> Vec<Segment> {
            let reader = BufReader::with_capacity(256 * 1024, File::open(path).unwrap());
            let mut segs = Vec::new();
            parse_reader_each(reader, path, |s| segs.push(s)).unwrap();
            segs
        }

        let runs: usize = std::env::var("STAGE2_BENCH_RUNS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(7);

        for (label, var) in [
            ("FixtureA", "STAGE2_BENCH_FIXTURE_A"),
            ("FixtureB", "STAGE2_BENCH_FIXTURE_B"),
        ] {
            let Ok(p) = std::env::var(var) else { continue };
            let path = PathBuf::from(&p);
            let bytes = std::fs::metadata(&path).unwrap().len() as f64;
            let mb = bytes / 1_000_000.0;

            // Warmup (loads DATA / LazyLock tables & OS page cache)
            let warm_segs = parse_only(&path);
            let seg_count = warm_segs.len();
            let ev_count: usize = warm_segs.iter().map(|s| s.events.len()).sum();
            for s in &warm_segs {
                let _ = ledger::build(s);
            }
            for s in warm_segs {
                let _ = s.finish();
            }
            let db_dir = std::env::temp_dir().join(format!(
                "stage2-pvp-benchdb-{}-{}",
                label,
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&db_dir);
            std::fs::create_dir_all(&db_dir).unwrap();
            {
                let db = db_dir.join("warm.sqlite");
                let _ = crate::import_to_db(&path, &db).unwrap();
                let _ = std::fs::remove_file(&db);
            }

            let mut t_parse_only = Vec::with_capacity(runs);
            let mut t_ledger = Vec::with_capacity(runs);
            let mut t_analyze = Vec::with_capacity(runs);
            let mut t_parse_full = Vec::with_capacity(runs);
            let mut t_import_db = Vec::with_capacity(runs);

            for i in 0..runs {
                let t0 = Instant::now();
                let segs = parse_only(&path);
                let dt_parse = t0.elapsed().as_secs_f64() * 1000.0;
                t_parse_only.push(dt_parse);

                let t1 = Instant::now();
                let mut total_ctrl = 0usize;
                for s in &segs {
                    let l = ledger::build(s);
                    total_ctrl += l.control_intervals.len();
                }
                let dt_ledger = t1.elapsed().as_secs_f64() * 1000.0;
                std::hint::black_box(total_ctrl);
                t_ledger.push(dt_ledger);

                let t2 = Instant::now();
                let mut total_findings = 0usize;
                for s in segs {
                    let st = s.finish();
                    total_findings += st.round.findings.len();
                }
                let dt_analyze = t2.elapsed().as_secs_f64() * 1000.0;
                std::hint::black_box(total_findings);
                t_analyze.push(dt_analyze);

                let t3 = Instant::now();
                let rows = parse(&path).unwrap();
                let dt_full = t3.elapsed().as_secs_f64() * 1000.0;
                std::hint::black_box(rows.len());
                t_parse_full.push(dt_full);

                let db = db_dir.join(format!("run-{i}.sqlite"));
                let _ = std::fs::remove_file(&db);
                let t4 = Instant::now();
                let sum = crate::import_to_db(&path, &db).unwrap();
                let dt_db = t4.elapsed().as_secs_f64() * 1000.0;
                std::hint::black_box(sum.files);
                t_import_db.push(dt_db);
                let _ = std::fs::remove_file(&db);
            }

            let _ = std::fs::remove_dir_all(&db_dir);

            let m_po = median_ms(t_parse_only);
            let m_lb = median_ms(t_ledger);
            let m_an = median_ms(t_analyze);
            let m_pf = median_ms(t_parse_full);
            let m_db = median_ms(t_import_db);

            println!(
                "{label} ({mb:.2} MB, {seg_count} segs, {ev_count} events, median of {runs} runs):"
            );
            println!("  parse_only    : {m_po:7.2} ms  ({:7.1} MB/s)", mb / (m_po / 1000.0));
            println!("  ledger::build : {m_lb:7.2} ms  ({:7.1} MB/s)", mb / (m_lb / 1000.0));
            println!("  analyze(fin)  : {m_an:7.2} ms  ({:7.1} MB/s)", mb / (m_an / 1000.0));
            println!("  parse+analyze : {m_pf:7.2} ms  ({:7.1} MB/s)", mb / (m_pf / 1000.0));
            println!("  import_to_db  : {m_db:7.2} ms  ({:7.1} MB/s)", mb / (m_db / 1000.0));
        }
    }
}
