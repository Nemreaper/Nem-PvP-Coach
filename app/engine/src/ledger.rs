//! Single-pass combat ledger: control intervals, 20 s diminishing-returns tracking,
//! immunity/reflection windows, and latest valid unit health samples.
use super::*;
use parse::Segment;

pub(crate) const DR_RESET_MS: u32 = 20_000;
pub(crate) const SCHOOL_PHYSICAL: u32 = 0x01;
pub(crate) const SCHOOL_MAGIC: u32 = 0x7E;
pub(crate) const SCHOOL_ALL: u32 = 0x7F;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum DrCategory {
    Stun,
    Incapacitate,
    Disorient,
    Root,
    Silence,
    Disarm,
}

impl DrCategory {
    pub(crate) const fn singular(self) -> &'static str {
        match self {
            Self::Stun => "stun",
            Self::Incapacitate => "incapacitate",
            Self::Disorient => "disorient",
            Self::Root => "root",
            Self::Silence => "silence",
            Self::Disarm => "disarm",
        }
    }

    pub(crate) const fn plural(self) -> &'static str {
        match self {
            Self::Stun => "stuns",
            Self::Incapacitate => "incapacitates",
            Self::Disorient => "disorients",
            Self::Root => "roots",
            Self::Silence => "silences",
            Self::Disarm => "disarms",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize)]
pub(crate) struct DrMeta {
    pub dr: DrCategory,
    pub max_ms: u32,
    pub aoe: bool,
    pub breakable: bool,
    pub seen_1217: bool,
}

pub(crate) fn dr_meta(spell_id: u32) -> Option<DrMeta> {
    DATA.dr_meta.get(&spell_id).copied()
}

#[derive(Clone, Copy, Debug)]
struct ProtectionDef {
    spell_id: u32,
    name: &'static str,
    /// Damage school mask blocked by this immunity (`0` if not a damage immunity).
    damage_school_mask: u32,
    /// Control school mask blocked by this aura (`0` if it does not block control).
    blocks_control_mask: u32,
    /// True for Spell Reflection / Nether Ward reflection auras.
    reflect: bool,
}

const PROTECTIONS: &[ProtectionDef] = &[
    ProtectionDef {
        spell_id: 642,
        name: "Divine Shield",
        damage_school_mask: SCHOOL_ALL,
        blocks_control_mask: SCHOOL_ALL,
        reflect: false,
    },
    ProtectionDef {
        spell_id: 45438,
        name: "Ice Block",
        damage_school_mask: SCHOOL_ALL,
        blocks_control_mask: SCHOOL_ALL,
        reflect: false,
    },
    ProtectionDef {
        spell_id: 186265,
        name: "Aspect of the Turtle",
        damage_school_mask: SCHOOL_ALL,
        blocks_control_mask: SCHOOL_ALL,
        reflect: false,
    },
    ProtectionDef {
        spell_id: 31224,
        name: "Cloak of Shadows",
        damage_school_mask: SCHOOL_MAGIC,
        blocks_control_mask: SCHOOL_MAGIC,
        reflect: false,
    },
    ProtectionDef {
        spell_id: 196555,
        name: "Netherwalk",
        damage_school_mask: SCHOOL_ALL,
        blocks_control_mask: SCHOOL_ALL,
        reflect: false,
    },
    ProtectionDef {
        spell_id: 378441,
        name: "Time Stop",
        damage_school_mask: SCHOOL_ALL,
        blocks_control_mask: SCHOOL_ALL,
        reflect: false,
    },
    ProtectionDef {
        spell_id: 1022,
        name: "Blessing of Protection",
        damage_school_mask: SCHOOL_PHYSICAL,
        blocks_control_mask: SCHOOL_PHYSICAL,
        reflect: false,
    },
    ProtectionDef {
        spell_id: 204018,
        name: "Blessing of Spellwarding",
        damage_school_mask: SCHOOL_MAGIC,
        blocks_control_mask: SCHOOL_MAGIC,
        reflect: false,
    },
    ProtectionDef {
        spell_id: 377362,
        name: "Precognition",
        damage_school_mask: 0,
        blocks_control_mask: SCHOOL_ALL,
        reflect: false,
    },
    ProtectionDef {
        spell_id: 408558,
        name: "Phase Shift",
        damage_school_mask: SCHOOL_ALL,
        blocks_control_mask: SCHOOL_ALL,
        reflect: false,
    },
    ProtectionDef {
        spell_id: 33786,
        name: "Cyclone",
        damage_school_mask: SCHOOL_ALL,
        blocks_control_mask: SCHOOL_ALL,
        reflect: false,
    },
    ProtectionDef {
        spell_id: 228049,
        name: "Guardian of the Forgotten Queen",
        damage_school_mask: SCHOOL_ALL,
        blocks_control_mask: SCHOOL_ALL,
        reflect: false,
    },
    ProtectionDef {
        spell_id: 228050,
        name: "Guardian of the Forgotten Queen",
        damage_school_mask: SCHOOL_ALL,
        blocks_control_mask: SCHOOL_ALL,
        reflect: false,
    },
    ProtectionDef {
        spell_id: 203337,
        name: "Diamond Ice",
        damage_school_mask: SCHOOL_ALL,
        blocks_control_mask: SCHOOL_ALL,
        reflect: false,
    },
    ProtectionDef {
        spell_id: 23920,
        name: "Spell Reflection",
        damage_school_mask: 0,
        blocks_control_mask: SCHOOL_MAGIC,
        reflect: true,
    },
    ProtectionDef {
        spell_id: 213915,
        name: "Mass Spell Reflection",
        damage_school_mask: 0,
        blocks_control_mask: SCHOOL_MAGIC,
        reflect: true,
    },
    ProtectionDef {
        spell_id: 353084,
        name: "Spell Reflection",
        damage_school_mask: 0,
        blocks_control_mask: SCHOOL_MAGIC,
        reflect: true,
    },
    ProtectionDef {
        spell_id: 212295,
        name: "Nether Ward",
        damage_school_mask: 0,
        blocks_control_mask: SCHOOL_MAGIC,
        reflect: true,
    },
    // Control-only immunities (suppress DR-immune false positives, not damage immunities).
    ProtectionDef {
        spell_id: 227847,
        name: "Bladestorm",
        damage_school_mask: 0,
        blocks_control_mask: SCHOOL_ALL,
        reflect: false,
    },
    ProtectionDef {
        spell_id: 46924,
        name: "Bladestorm",
        damage_school_mask: 0,
        blocks_control_mask: SCHOOL_ALL,
        reflect: false,
    },
    ProtectionDef {
        spell_id: 48707,
        name: "Anti-Magic Shell",
        damage_school_mask: 0,
        blocks_control_mask: SCHOOL_MAGIC,
        reflect: false,
    },
    ProtectionDef {
        spell_id: 410358,
        name: "Anti-Magic Shell",
        damage_school_mask: 0,
        blocks_control_mask: SCHOOL_MAGIC,
        reflect: false,
    },
    ProtectionDef {
        spell_id: 213610,
        name: "Holy Ward",
        damage_school_mask: 0,
        blocks_control_mask: SCHOOL_ALL,
        reflect: false,
    },
    ProtectionDef {
        spell_id: 378464,
        name: "Nullifying Shroud",
        damage_school_mask: 0,
        blocks_control_mask: SCHOOL_ALL,
        reflect: false,
    },
    ProtectionDef {
        spell_id: 49039,
        name: "Lichborne",
        damage_school_mask: 0,
        blocks_control_mask: SCHOOL_MAGIC,
        reflect: false,
    },
    ProtectionDef {
        spell_id: 18499,
        name: "Berserker Rage",
        damage_school_mask: 0,
        blocks_control_mask: SCHOOL_ALL,
        reflect: false,
    },
    ProtectionDef {
        spell_id: 1044,
        name: "Blessing of Freedom",
        damage_school_mask: 0,
        blocks_control_mask: SCHOOL_ALL,
        reflect: false,
    },
];

fn find_protection(spell_id: u32) -> Option<ProtectionDef> {
    PROTECTIONS.iter().copied().find(|p| p.spell_id == spell_id)
}

pub(crate) fn school_matches(mask: u32, school: u32) -> bool {
    if mask == 0 {
        return false;
    }
    if mask == SCHOOL_ALL {
        return true;
    }
    if mask == SCHOOL_MAGIC {
        return school & SCHOOL_MAGIC != 0 && school & SCHOOL_PHYSICAL == 0;
    }
    if mask == SCHOOL_PHYSICAL {
        return school == SCHOOL_PHYSICAL;
    }
    mask & school != 0
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub(crate) struct ControlInterval {
    pub target: String,
    pub caster: String,
    pub raw_src: String,
    pub spell_id: u32,
    pub spell_name: String,
    pub category: DrCategory,
    pub start_ms: u32,
    pub end_ms: u32,
    pub expected_end_ms: u32,
    pub dr_step_applied: u8,
    pub capped: bool,
    pub broken_at: Option<u32>,
    pub breaker_src: Option<String>,
    pub breaker_spell_id: Option<u32>,
    pub breaker_spell_name: Option<String>,
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub(crate) struct ProtectionWindow {
    pub target: String,
    pub spell_id: u32,
    pub name: String,
    pub start_ms: u32,
    pub end_ms: u32,
    pub damage_school_mask: u32,
    pub blocks_control_mask: u32,
    pub reflect: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct BreakRecord {
    pub at_ms: u32,
    pub target: String,
    pub cc_caster: String,
    pub cc_spell_id: u32,
    pub cc_spell_name: String,
    pub cc_start_ms: u32,
    pub cc_expected_end_ms: u32,
    pub breaker_owner: String,
    pub breaker_spell_id: u32,
    pub breaker_spell_name: String,
}

#[derive(Clone, Copy, Debug, Default)]
struct DrTracker {
    step: u8,
    last_end_ms: u32,
    active_count: u32,
    contradicted: bool,
}

#[derive(Clone, Debug)]
struct OpenControl {
    target: String,
    caster: String,
    raw_src: String,
    spell_id: u32,
    spell_name: String,
    category: DrCategory,
    start_ms: u32,
    expected_end_ms: u32,
    max_end_ms: u32,
    dr_step_applied: u8,
    broken_at: Option<u32>,
    breaker_src: Option<String>,
    breaker_spell_id: Option<u32>,
    breaker_spell_name: Option<String>,
}

#[derive(Default, Debug)]
pub(crate) struct Ledger {
    pub control_intervals: Vec<ControlInterval>,
    pub protections: Vec<ProtectionWindow>,
    pub health: BTreeMap<String, (u32, u32, u32)>,
    /// Event index -> `(dr_step_at_time, contradicted)` for `SPELL_MISSED` (`IMMUNE`) on control spells.
    pub dr_at_immune: BTreeMap<usize, (u8, bool)>,
    pub breaks: Vec<BreakRecord>,
    dr_final: BTreeMap<(String, DrCategory), DrTracker>,
}

pub(crate) fn resolve_owner<'a>(s: &'a Segment, guid: &'a str) -> &'a str {
    s.owners.get(guid).map_or(guid, String::as_str)
}

fn expire_open(
    open: &mut Vec<OpenControl>,
    closed: &mut Vec<ControlInterval>,
    dr: &mut BTreeMap<(String, DrCategory), DrTracker>,
    at: u32,
) {
    let mut i = 0;
    while i < open.len() {
        if open[i].max_end_ms <= at {
            let item = open.remove(i);
            let end_ms = item.max_end_ms;
            if let Some(st) = dr.get_mut(&(item.target.clone(), item.category)) {
                st.active_count = st.active_count.saturating_sub(1);
                st.last_end_ms = st.last_end_ms.max(end_ms);
            }
            closed.push(ControlInterval {
                target: item.target,
                caster: item.caster,
                raw_src: item.raw_src,
                spell_id: item.spell_id,
                spell_name: item.spell_name,
                category: item.category,
                start_ms: item.start_ms,
                end_ms,
                expected_end_ms: item.expected_end_ms,
                dr_step_applied: item.dr_step_applied,
                capped: true,
                broken_at: item.broken_at,
                breaker_src: item.breaker_src,
                breaker_spell_id: item.breaker_spell_id,
                breaker_spell_name: item.breaker_spell_name,
            });
        } else {
            i += 1;
        }
    }
}

fn refresh_reset(st: &mut DrTracker, at: u32) {
    if st.active_count == 0 && st.step > 0 && at.saturating_sub(st.last_end_ms) > DR_RESET_MS {
        st.step = 0;
        st.contradicted = false;
    }
}

pub(crate) fn build(s: &Segment) -> Ledger {
    let mut ledger = Ledger::default();
    let mut open_controls: Vec<OpenControl> = Vec::new();
    let mut dr: BTreeMap<(String, DrCategory), DrTracker> = BTreeMap::new();
    let mut open_protections: BTreeMap<(String, u32), (u32, ProtectionDef, String)> =
        BTreeMap::new();

    for (ev_idx, e) in s.events.iter().enumerate() {
        expire_open(&mut open_controls, &mut ledger.control_intervals, &mut dr, e.at);

        if let Some((unit, cur, max)) = &e.health
            && s.players.contains_key(unit)
        {
            ledger.health.insert(unit.clone(), (e.at, *cur, *max));
        }

        // Immunity / reflection windows on players.
        if s.players.contains_key(&e.dst)
            && let Some(pdef) = find_protection(e.id)
        {
            let key = (e.dst.clone(), e.id);
            if e.kind == "SPELL_AURA_APPLIED" {
                open_protections.entry(key).or_insert_with(|| {
                    let name = if e.name.is_empty() {
                        pdef.name.to_string()
                    } else {
                        e.name.clone()
                    };
                    (e.at, pdef, name)
                });
            } else if e.kind == "SPELL_AURA_REMOVED"
                && let Some((start_ms, def, name)) = open_protections.remove(&key)
            {
                ledger.protections.push(ProtectionWindow {
                    target: e.dst.clone(),
                    spell_id: def.spell_id,
                    name,
                    start_ms,
                    end_ms: e.at,
                    damage_school_mask: def.damage_school_mask,
                    blocks_control_mask: def.blocks_control_mask,
                    reflect: def.reflect,
                });
            }
        }

        if !s.players.contains_key(&e.dst) {
            continue;
        }
        let Some(meta) = dr_meta(e.id) else {
            continue;
        };

        match e.kind.as_str() {
            "SPELL_MISSED" if e.extra == "IMMUNE" => {
                let st = dr.entry((e.dst.clone(), meta.dr)).or_default();
                refresh_reset(st, e.at);
                ledger.dr_at_immune.insert(ev_idx, (st.step, st.contradicted));
            }
            "SPELL_AURA_APPLIED" => {
                let st = dr.entry((e.dst.clone(), meta.dr)).or_default();
                refresh_reset(st, e.at);
                let step_before = st.step;
                if step_before >= 2 {
                    // Contradiction: a control aura landed while the ledger expected immunity.
                    st.contradicted = true;
                } else {
                    st.step = (step_before + 1).min(2);
                }
                st.active_count += 1;
                let expected_dur = match step_before {
                    0 => meta.max_ms,
                    1 => meta.max_ms / 2,
                    _ => meta.max_ms / 4,
                };
                open_controls.push(OpenControl {
                    target: e.dst.clone(),
                    caster: resolve_owner(s, &e.src).to_string(),
                    raw_src: e.src.clone(),
                    spell_id: e.id,
                    spell_name: e.name.clone(),
                    category: meta.dr,
                    start_ms: e.at,
                    expected_end_ms: e.at.saturating_add(expected_dur),
                    max_end_ms: e.at.saturating_add(meta.max_ms),
                    dr_step_applied: step_before,
                    broken_at: None,
                    breaker_src: None,
                    breaker_spell_id: None,
                    breaker_spell_name: None,
                });
            }
            "SPELL_AURA_REFRESH" => {
                let st = dr.entry((e.dst.clone(), meta.dr)).or_default();
                refresh_reset(st, e.at);
                let step_before = st.step;
                if step_before >= 2 {
                    st.contradicted = true;
                } else {
                    st.step = (step_before + 1).min(2);
                }
                let expected_dur = match step_before {
                    0 => meta.max_ms,
                    1 => meta.max_ms / 2,
                    _ => meta.max_ms / 4,
                };
                if let Some(existing) = open_controls
                    .iter_mut()
                    .rev()
                    .find(|c| c.target == e.dst && c.spell_id == e.id)
                {
                    existing.expected_end_ms = e.at.saturating_add(expected_dur);
                    existing.max_end_ms = e.at.saturating_add(meta.max_ms);
                } else {
                    st.active_count += 1;
                    open_controls.push(OpenControl {
                        target: e.dst.clone(),
                        caster: resolve_owner(s, &e.src).to_string(),
                        raw_src: e.src.clone(),
                        spell_id: e.id,
                        spell_name: e.name.clone(),
                        category: meta.dr,
                        start_ms: e.at,
                        expected_end_ms: e.at.saturating_add(expected_dur),
                        max_end_ms: e.at.saturating_add(meta.max_ms),
                        dr_step_applied: step_before,
                        broken_at: None,
                        breaker_src: None,
                        breaker_spell_id: None,
                        breaker_spell_name: None,
                    });
                }
            }
            "SPELL_AURA_BROKEN_SPELL" | "SPELL_AURA_BROKEN" => {
                // Close on SPELL_AURA_REMOVED only; record break metadata on the open interval.
                if let Some(item) = open_controls
                    .iter_mut()
                    .rev()
                    .find(|c| c.target == e.dst && c.spell_id == e.id)
                {
                    let breaker_owner = resolve_owner(s, &e.src).to_string();
                    if item.broken_at.is_none() {
                        item.broken_at = Some(e.at);
                        item.breaker_src = Some(breaker_owner.clone());
                        if e.kind == "SPELL_AURA_BROKEN_SPELL" {
                            item.breaker_spell_id = Some(e.extra_id);
                            item.breaker_spell_name = Some(e.extra.clone());
                        }
                    }
                    if e.kind == "SPELL_AURA_BROKEN_SPELL" {
                        ledger.breaks.push(BreakRecord {
                            at_ms: e.at,
                            target: e.dst.clone(),
                            cc_caster: item.caster.clone(),
                            cc_spell_id: item.spell_id,
                            cc_spell_name: item.spell_name.clone(),
                            cc_start_ms: item.start_ms,
                            cc_expected_end_ms: item.expected_end_ms,
                            breaker_owner,
                            breaker_spell_id: e.extra_id,
                            breaker_spell_name: e.extra.clone(),
                        });
                    }
                }
            }
            "SPELL_AURA_REMOVED" => {
                let pos = open_controls
                    .iter()
                    .rposition(|c| c.target == e.dst && c.raw_src == e.src && c.spell_id == e.id)
                    .or_else(|| {
                        open_controls
                            .iter()
                            .rposition(|c| c.target == e.dst && c.spell_id == e.id)
                    });
                if let Some(idx) = pos {
                    let item = open_controls.remove(idx);
                    let capped = e.at > item.max_end_ms;
                    let end_ms = e.at.min(item.max_end_ms);
                    if let Some(st) = dr.get_mut(&(item.target.clone(), item.category)) {
                        st.active_count = st.active_count.saturating_sub(1);
                        st.last_end_ms = st.last_end_ms.max(end_ms);
                    }
                    ledger.control_intervals.push(ControlInterval {
                        target: item.target,
                        caster: item.caster,
                        raw_src: item.raw_src,
                        spell_id: item.spell_id,
                        spell_name: item.spell_name,
                        category: item.category,
                        start_ms: item.start_ms,
                        end_ms,
                        expected_end_ms: item.expected_end_ms,
                        dr_step_applied: item.dr_step_applied,
                        capped,
                        broken_at: item.broken_at,
                        breaker_src: item.breaker_src,
                        breaker_spell_id: item.breaker_spell_id,
                        breaker_spell_name: item.breaker_spell_name,
                    });
                }
            }
            _ => {}
        }
    }

    // Cap any control intervals still open at round end.
    for item in open_controls {
        let end_ms = item.max_end_ms.min(s.r.duration_ms);
        if let Some(st) = dr.get_mut(&(item.target.clone(), item.category)) {
            st.active_count = st.active_count.saturating_sub(1);
            st.last_end_ms = st.last_end_ms.max(end_ms);
        }
        ledger.control_intervals.push(ControlInterval {
            target: item.target,
            caster: item.caster,
            raw_src: item.raw_src,
            spell_id: item.spell_id,
            spell_name: item.spell_name,
            category: item.category,
            start_ms: item.start_ms,
            end_ms,
            expected_end_ms: item.expected_end_ms,
            dr_step_applied: item.dr_step_applied,
            capped: true,
            broken_at: item.broken_at,
            breaker_src: item.breaker_src,
            breaker_spell_id: item.breaker_spell_id,
            breaker_spell_name: item.breaker_spell_name,
        });
    }

    // Close any protection windows still open at round end.
    for ((target, _), (start_ms, def, name)) in open_protections {
        ledger.protections.push(ProtectionWindow {
            target,
            spell_id: def.spell_id,
            name,
            start_ms,
            end_ms: s.r.duration_ms,
            damage_school_mask: def.damage_school_mask,
            blocks_control_mask: def.blocks_control_mask,
            reflect: def.reflect,
        });
    }

    ledger.control_intervals.sort_by_key(|c| c.start_ms);
    ledger.protections.sort_by_key(|p| p.start_ms);
    ledger.dr_final = dr;
    ledger
}

impl Ledger {
    /// True if `target` had any active aura at `at_ms` that blocks control of `school`.
    pub(crate) fn has_control_immunity(&self, target: &str, at_ms: u32, school: u32) -> bool {
        self.protections.iter().any(|p| {
            p.target == target
                && p.start_ms <= at_ms
                && at_ms <= p.end_ms
                && school_matches(p.blocks_control_mask, school)
        })
    }

    /// Return the longest-active damage immunity on `target` at `at_ms` whose school blocks `school`.
    pub(crate) fn active_damage_immunity(
        &self,
        target: &str,
        at_ms: u32,
        school: u32,
    ) -> Option<&ProtectionWindow> {
        self.protections
            .iter()
            .filter(|p| {
                p.target == target
                    && p.start_ms <= at_ms
                    && at_ms <= p.end_ms
                    && school_matches(p.damage_school_mask, school)
            })
            .min_by_key(|p| p.start_ms)
    }

    /// Return an active or just-consumed (<= 100 ms) reflection aura on `target` at `at_ms`.
    pub(crate) fn active_or_recent_reflect(
        &self,
        target: &str,
        at_ms: u32,
    ) -> Option<&ProtectionWindow> {
        self.protections
            .iter()
            .filter(|p| {
                p.reflect
                    && p.target == target
                    && p.start_ms <= at_ms
                    && (at_ms <= p.end_ms || at_ms.saturating_sub(p.end_ms) <= 100)
            })
            .min_by_key(|p| p.start_ms)
    }

    #[cfg(test)]
    pub(crate) fn dr_step_at(&self, target: &str, cat: DrCategory, at_ms: u32) -> u8 {
        let Some(&st) = self.dr_final.get(&(target.to_string(), cat)) else {
            return 0;
        };
        if st.active_count == 0 && st.step > 0 && at_ms.saturating_sub(st.last_end_ms) > DR_RESET_MS
        {
            0
        } else {
            st.step
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::Event;

    fn make_segment(duration_ms: u32, events: Vec<Event>) -> Segment {
        let mut s = Segment::default();
        s.r.duration_ms = duration_ms;
        s.me = "Player-0".into();
        s.players.insert("Player-0".into(), parse::Player { team: 0, spec: 261, ..Default::default() });
        s.players.insert("Player-1".into(), parse::Player { team: 1, spec: 257, ..Default::default() });
        s.events = events;
        s
    }

    fn ev(at: u32, kind: &str, src: &str, dst: &str, id: u32, name: &str) -> Event {
        Event {
            at,
            kind: kind.into(),
            src: src.into(),
            dst: dst.into(),
            id,
            name: name.into(),
            school: 1,
            ..Default::default()
        }
    }

    #[test]
    fn dr_full_half_immune_and_20s_reset_boundary() {
        let mut immune_ev = ev(11_000, "SPELL_MISSED", "Player-0", "Player-1", 1833, "Cheap Shot");
        immune_ev.extra = "IMMUNE".into();
        let s = make_segment(
            40_000,
            vec![
                ev(1_000, "SPELL_AURA_APPLIED", "Player-0", "Player-1", 408, "Kidney Shot"),
                ev(6_000, "SPELL_AURA_REMOVED", "Player-0", "Player-1", 408, "Kidney Shot"),
                ev(7_000, "SPELL_AURA_APPLIED", "Player-0", "Player-1", 1833, "Cheap Shot"),
                ev(9_000, "SPELL_AURA_REMOVED", "Player-0", "Player-1", 1833, "Cheap Shot"),
                immune_ev,
            ],
        );
        let l = build(&s);
        assert_eq!(l.control_intervals.len(), 2);
        assert_eq!(l.control_intervals[0].dr_step_applied, 0);
        assert_eq!(l.control_intervals[1].dr_step_applied, 1);
        assert_eq!(l.dr_at_immune.get(&4), Some(&(2, false)));
        // Last stun ended at 9,000 ms: still immune at +19,999 ms (28,999), resets at +20,001 ms (29,001).
        assert_eq!(l.dr_step_at("Player-1", DrCategory::Stun, 28_999), 2);
        assert_eq!(l.dr_step_at("Player-1", DrCategory::Stun, 29_000), 2);
        assert_eq!(l.dr_step_at("Player-1", DrCategory::Stun, 29_001), 0);
    }

    #[test]
    fn missing_removal_is_capped_and_root_break_does_not_close_interval() {
        let mut root_break = ev(
            2_500,
            "SPELL_AURA_BROKEN_SPELL",
            "Player-0",
            "Player-1",
            122,
            "Frost Nova",
        );
        root_break.extra_id = 19434;
        root_break.extra = "Aimed Shot".into();
        let s = make_segment(
            20_000,
            vec![
                // Frost Nova (max 6000 ms) breaks at 2,500 ms but stays up until REMOVED at 4,000 ms.
                ev(2_000, "SPELL_AURA_APPLIED", "Player-0", "Player-1", 122, "Frost Nova"),
                root_break,
                ev(4_000, "SPELL_AURA_REMOVED", "Player-0", "Player-1", 122, "Frost Nova"),
                // Kidney Shot (max 5000 ms) never gets a REMOVED line; must cap at 15,000 ms.
                ev(10_000, "SPELL_AURA_APPLIED", "Player-0", "Player-1", 408, "Kidney Shot"),
            ],
        );
        let l = build(&s);
        let root = l.control_intervals.iter().find(|c| c.spell_id == 122).unwrap();
        assert_eq!(root.start_ms, 2_000);
        assert_eq!(root.broken_at, Some(2_500));
        assert_eq!(
            root.end_ms, 4_000,
            "BROKEN_SPELL must not close the control interval before REMOVED"
        );
        assert!(!root.capped);

        let ks = l.control_intervals.iter().find(|c| c.spell_id == 408).unwrap();
        assert_eq!(ks.start_ms, 10_000);
        assert_eq!(ks.end_ms, 15_000, "missing REMOVED must cap at max_ms");
        assert!(ks.capped);
    }
}
