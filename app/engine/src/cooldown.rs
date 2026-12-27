//! Pure serial-recharge cooldown simulator shared by round analysis, death review,
//! execution slips, and replay snapshots.
use crate::replay::Readiness;
use std::collections::VecDeque;

/// Chronological cooldown event consumed by `CooldownTimeline`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CooldownEvent {
    Use(u32),
    Reset(u32),
    /// Dynamic cooldown reduction (e.g. Guardian Angel reducing remaining GS cooldown to 60 s).
    ReduceTo {
        at_ms: u32,
        remaining_ms: u32,
    },
}

impl CooldownEvent {
    #[inline]
    pub const fn at_ms(self) -> u32 {
        match self {
            Self::Use(t) | Self::Reset(t) | Self::ReduceTo { at_ms: t, .. } => t,
        }
    }

    #[inline]
    const fn sort_order(self) -> u8 {
        match self {
            Self::Use(_) => 0,
            Self::Reset(_) => 1,
            Self::ReduceTo { .. } => 2,
        }
    }
}

/// Single source of truth for WoW's serial-recharge multi-charge cooldown state machine.
/// Handles zero-cooldown / zero-charge guards, reset spells (e.g. Cold Snap), early-reset
/// evidence without accumulating impossible recharge debt, and saturating millisecond math.
#[derive(Clone, Debug)]
pub struct CooldownTimeline {
    cd_ms: u32,
    charges: u32,
    events: Vec<CooldownEvent>,
}

impl CooldownTimeline {
    /// Build a timeline from chronological cast timestamps.
    pub fn from_uses(cd_ms: u32, charges: u32, times: &[u32]) -> Self {
        Self {
            cd_ms,
            charges,
            events: times.iter().copied().map(CooldownEvent::Use).collect(),
        }
    }

    /// Build a timeline from `Use`, `Reset`, and `ReduceTo` events (sorted chronologically).
    pub fn from_events(cd_ms: u32, charges: u32, mut events: Vec<CooldownEvent>) -> Self {
        events.sort_by_key(|ev| (ev.at_ms(), ev.sort_order()));
        Self {
            cd_ms,
            charges,
            events,
        }
    }

    /// Charge readiness at `at_ms`: `Readiness::Ready` if at least one charge is available,
    /// otherwise `Readiness::Wait(ms)` until the next charge finishes recharging.
    pub fn readiness_at(&self, at_ms: u32) -> Readiness {
        if self.cd_ms == 0 || self.charges == 0 {
            return Readiness::Ready;
        }
        let max = self.charges as usize;
        let mut pending = VecDeque::<u32>::new();
        for &ev in &self.events {
            let t = ev.at_ms();
            if t > at_ms {
                break;
            }
            match ev {
                CooldownEvent::Reset(_) => pending.clear(),
                CooldownEvent::ReduceTo {
                    at_ms: t,
                    remaining_ms,
                } => {
                    while pending.front().is_some_and(|&v| v <= t) {
                        pending.pop_front();
                    }
                    let cap = t.saturating_add(remaining_ms);
                    if let Some(front) = pending.front_mut() {
                        *front = (*front).min(cap);
                    }
                }
                CooldownEvent::Use(_) => {
                    while pending.front().is_some_and(|&v| v <= t) {
                        pending.pop_front();
                    }
                    if pending.len() >= max {
                        pending.pop_front();
                    }
                    let next_done = pending
                        .back()
                        .copied()
                        .unwrap_or(t)
                        .saturating_add(self.cd_ms);
                    pending.push_back(next_done);
                }
            }
        }
        while pending.front().is_some_and(|&v| v <= at_ms) {
            pending.pop_front();
        }
        if pending.len() >= max {
            Readiness::Wait(pending[0].saturating_sub(at_ms))
        } else {
            Readiness::Ready
        }
    }

    /// True when at least one charge is available at `at_ms`.
    pub fn is_ready_at(&self, at_ms: u32) -> bool {
        matches!(self.readiness_at(at_ms), Readiness::Ready)
    }

    /// Death-review readiness check: returns `false` if any use or reset occurred at or after
    /// `at_ms - reaction_ms` (including casts logged between the lethal hit and `UNIT_DIED`,
    /// where the player pressed the defensive right as they died), otherwise checks whether at
    /// least one charge was ready by `at_ms - reaction_ms`.
    pub fn is_ready_with_reaction(&self, at_ms: u32, reaction_ms: u32) -> bool {
        let cutoff = at_ms.saturating_sub(reaction_ms);
        if self.events.iter().any(|ev| {
            matches!(ev, CooldownEvent::Use(_) | CooldownEvent::Reset(_)) && ev.at_ms() >= cutoff
        }) {
            return false;
        }
        self.is_ready_at(cutoff)
    }

    /// All `[start_ms, end_ms]` intervals during which zero charges are available.
    /// A `Reset` event truncates an open busy interval at the reset timestamp.
    pub fn busy_windows(&self) -> Vec<(u32, u32)> {
        if self.cd_ms == 0 || self.charges == 0 {
            return Vec::new();
        }
        let max = self.charges as usize;
        let mut pending = VecDeque::<u32>::new();
        let mut busy: Vec<(u32, u32)> = Vec::new();
        for &ev in &self.events {
            match ev {
                CooldownEvent::Reset(t) => {
                    if let Some(last) = busy.last_mut()
                        && last.1 > t
                    {
                        last.1 = t;
                    }
                    pending.clear();
                }
                CooldownEvent::ReduceTo {
                    at_ms: t,
                    remaining_ms,
                } => {
                    while pending.front().is_some_and(|&v| v <= t) {
                        pending.pop_front();
                    }
                    let cap = t.saturating_add(remaining_ms);
                    if let Some(front) = pending.front_mut() {
                        *front = (*front).min(cap);
                        if let Some(last) = busy.last_mut()
                            && last.1 > *front
                        {
                            last.1 = *front;
                        }
                    }
                }
                CooldownEvent::Use(t) => {
                    while pending.front().is_some_and(|&v| v <= t) {
                        pending.pop_front();
                    }
                    if pending.len() >= max {
                        pending.pop_front();
                    }
                    let next_done = pending
                        .back()
                        .copied()
                        .unwrap_or(t)
                        .saturating_add(self.cd_ms);
                    pending.push_back(next_done);
                    if pending.len() >= max {
                        busy.push((t, pending[0]));
                    }
                }
            }
        }
        busy
    }

    /// Total milliseconds inside `[start_ms, end_ms]` with at least one charge ready,
    /// plus whether a charge is ready at `end_ms`.
    pub fn idle_ms(&self, start_ms: u32, end_ms: u32) -> (u32, bool) {
        if self.cd_ms == 0 || self.charges == 0 {
            return (end_ms.saturating_sub(start_ms), true);
        }
        let max = self.charges as usize;
        let mut pending = VecDeque::<u32>::new();
        let mut idle = 0u32;
        let mut last = 0u32;
        for ev in self
            .events
            .iter()
            .copied()
            .filter(|e| e.at_ms() <= end_ms)
            .chain(std::iter::once(CooldownEvent::Use(end_ms)))
        {
            let t = ev.at_ms();
            let ready = if pending.len() >= max {
                pending[0]
            } else {
                last
            };
            idle = idle.saturating_add(t.saturating_sub(start_ms.max(last).max(ready)));
            while pending.front().is_some_and(|&v| v <= t) {
                pending.pop_front();
            }
            if t == end_ms {
                break;
            }
            match ev {
                CooldownEvent::Reset(_) => pending.clear(),
                CooldownEvent::ReduceTo {
                    at_ms: t,
                    remaining_ms,
                } => {
                    let cap = t.saturating_add(remaining_ms);
                    if let Some(front) = pending.front_mut() {
                        *front = (*front).min(cap);
                    }
                }
                CooldownEvent::Use(_) => {
                    if pending.len() >= max {
                        pending.pop_front();
                    }
                    let next_done = pending
                        .back()
                        .copied()
                        .unwrap_or(t)
                        .saturating_add(self.cd_ms);
                    pending.push_back(next_done);
                }
            }
            last = t;
        }
        (idle, pending.len() < max)
    }

    /// Longest single contiguous ready-unused gap inside `[start_ms, end_ms]`, scored by
    /// `score_window(win_start, win_end)` (e.g. subtracting owner hard-control time).
    /// Returns `Some((best_score_ms, gap_end_ms))`.
    pub fn longest_ready_gap(
        &self,
        start_ms: u32,
        end_ms: u32,
        mut score_window: impl FnMut(u32, u32) -> u32,
    ) -> Option<(u32, u32)> {
        if end_ms <= start_ms || self.cd_ms == 0 || self.charges == 0 {
            return None;
        }
        let max = self.charges as usize;
        let mut pending = VecDeque::<u32>::new();
        let mut last = 0u32;
        let mut best: Option<(u32, u32)> = None;
        for ev in self
            .events
            .iter()
            .copied()
            .filter(|e| e.at_ms() <= end_ms)
            .chain(std::iter::once(CooldownEvent::Use(end_ms)))
        {
            let t = ev.at_ms();
            let ready_at = if pending.len() >= max {
                pending[0]
            } else {
                last
            };
            let win_start = start_ms.max(last).max(ready_at);
            if t > win_start {
                let net_ms = score_window(win_start, t);
                if best.is_none_or(|(b, _)| net_ms > b) {
                    best = Some((net_ms, t));
                }
            }
            while pending.front().is_some_and(|&v| v <= t) {
                pending.pop_front();
            }
            if t == end_ms {
                break;
            }
            match ev {
                CooldownEvent::Reset(_) => pending.clear(),
                CooldownEvent::ReduceTo {
                    at_ms: t,
                    remaining_ms,
                } => {
                    let cap = t.saturating_add(remaining_ms);
                    if let Some(front) = pending.front_mut() {
                        *front = (*front).min(cap);
                    }
                }
                CooldownEvent::Use(_) => {
                    if pending.len() >= max {
                        pending.pop_front();
                    }
                    let next_done = pending
                        .back()
                        .copied()
                        .unwrap_or(t)
                        .saturating_add(self.cd_ms);
                    pending.push_back(next_done);
                }
            }
            last = t;
        }
        best
    }
}
