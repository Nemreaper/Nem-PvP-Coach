//! App state: the four tabs, focused coordinators, and lifecycle.
use crate::{
    Args,
    coordinators::{
        ExportCoordinator, LoggerState, RoundSliceKey, SourceAvailability, TimelineLoader,
        TimelineState, ViewCaches,
    },
    matches_view::{ROW_H, SHUFFLE_ROW_H},
    model,
    paths::{self, CalibrationStore, CalibrationVerdict, ImpactFilter, LogModes, Settings},
    theme::install,
    updater::Updater,
    util::{
        bracket_name, date_parts, day_heading, is_shuffle, round_counts, round_outcome,
        short_label, unused_share,
    },
    worker::{self, Cmd, Msg, Worker},
};
use eframe::egui;
use engine::{Match, Outcome, Report, Round};
use std::{
    collections::{BTreeSet, HashMap},
    path::PathBuf,
    rc::Rc,
    sync::{Arc, atomic::AtomicBool},
    time::Instant,
};

/// No click or key for this long means a new result may open by itself.
const BUSY_S: f64 = 20.0;

/// UI wrapper over `engine::Report` holding `Arc<Match>` so Review and exports never deep-clone.
#[derive(Default)]
pub struct UiReport {
    pub matches: Vec<Arc<Match>>,
    pub records: engine::Records,
    pub typed_warnings: Vec<engine::ReportWarning>,
    pub older_shown_rounds: usize,
    pub older_hidden_rounds: usize,
}

impl From<Report> for UiReport {
    fn from(r: Report) -> Self {
        Self {
            matches: r.matches.into_iter().map(Arc::new).collect(),
            records: r.records,
            typed_warnings: r.typed_warnings,
            older_shown_rounds: r.older_shown_rounds,
            older_hidden_rounds: r.older_hidden_rounds,
        }
    }
}

#[derive(PartialEq, Clone, Copy, Debug)]
pub enum Page {
    Matches,
    Review,
    Trends,
    Settings,
}

#[derive(PartialEq, Clone, Copy)]
pub enum ReviewTab {
    Mistakes,
    Deaths,
    Cooldowns,
    Events,
}

#[derive(PartialEq, Clone, Copy)]
pub enum TrendTab {
    Repeats,
    Matchups,
    Maps,
    Charts,
}

/// The left rail of the Matches tab.
#[derive(PartialEq, Eq, Clone)]
pub enum Shelf {
    All,
    Bracket(String),
    Starred,
}

#[derive(PartialEq)]
pub enum Folder {
    Unknown,
    Missing,
    Ok,
}

/// The moment being inspected on the Review tab.
#[derive(Clone)]
pub struct Focus {
    pub round: usize,
    pub at_ms: u32,
    /// The finding clicked, when it was one. Several can share a second.
    pub pick: Option<String>,
    /// Stable `(at_ms, rule, text)` identity for anchored verdict-strip resolution across
    /// local dismissals and legacy death-group re-projection (MN-N4, G1-D2).
    pub pick_identity: Option<(u32, String, String)>,
    /// Active timeline step-moment identity (`F1`), distinguishing duplicate-timestamp moments.
    pub moment_identity: Option<crate::timeline::MomentIdentity>,
    pub since: f64,
}

/// A result that arrived while the window was open.
pub struct News {
    pub match_id: String,
    pub round: usize,
    pub text: String,
    /// The window switched to it by itself.
    pub opened: bool,
    pub since: f64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ToastKind {
    Info,
    Success,
    Warning,
}

#[derive(Clone, Debug)]
pub struct Toast {
    pub text: String,
    pub since: f64,
    pub duration: f64,
    pub kind: ToastKind,
    pub reveal_path: Option<PathBuf>,
}

impl Toast {
    pub fn info(text: impl Into<String>, since: f64) -> Self {
        Self {
            text: text.into(),
            since,
            duration: 6.0,
            kind: ToastKind::Info,
            reveal_path: None,
        }
    }

    pub fn export_success(text: impl Into<String>, since: f64, path: PathBuf) -> Self {
        Self {
            text: text.into(),
            since,
            duration: 8.0,
            kind: ToastKind::Success,
            reveal_path: Some(path),
        }
    }

    pub fn export_warning(text: impl Into<String>, since: f64) -> Self {
        Self {
            text: text.into(),
            since,
            duration: 8.0,
            kind: ToastKind::Warning,
            reveal_path: None,
        }
    }
}

pub struct Filters {
    pub shelf: Shelf,
    pub spec: Option<String>,
    pub map: Option<String>,
    pub result: Option<Outcome>,
    pub mistakes_only: bool,
    pub oldest_first: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct MatchesCacheKey {
    pub report_gen: u64,
    pub filter_gen: u64,
    pub matches_len: usize,
    pub first_id: Option<String>,
    pub last_id: Option<String>,
    pub log_modes: LogModes,
    pub shelf: Shelf,
    pub spec: Option<String>,
    pub map: Option<String>,
    pub result: Option<Outcome>,
    pub mistakes_only: bool,
    pub oldest_first: bool,
    pub starred: Vec<String>,
}

pub(crate) enum MatchListItem {
    DayHeader {
        y: f32,
        height: f32,
        heading: String,
        summary: String,
    },
    MatchRow {
        y: f32,
        height: f32,
        row_h: f32,
        match_idx: usize,
        shuffle: bool,
        mistake_count: usize,
    },
}

impl MatchListItem {
    pub(crate) fn y(&self) -> f32 {
        match self {
            MatchListItem::DayHeader { y, .. } | MatchListItem::MatchRow { y, .. } => *y,
        }
    }

    pub(crate) fn height(&self) -> f32 {
        match self {
            MatchListItem::DayHeader { height, .. } | MatchListItem::MatchRow { height, .. } => {
                *height
            }
        }
    }
}

pub(crate) struct MatchesCache {
    pub key: MatchesCacheKey,
    pub shelf_items: Vec<(Shelf, String, usize)>,
    pub spec_record: engine::Score,
    pub spec_record_title: String,
    pub specs: Vec<String>,
    pub maps: Vec<String>,
    pub visible: Vec<usize>,
    pub items: Vec<MatchListItem>,
    pub total_height: f32,
    pub recomputes: u64,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct TrendsCacheKey {
    pub report_gen: u64,
    pub filter_gen: u64,
    pub matches_len: usize,
    pub first_id: Option<String>,
    pub last_id: Option<String>,
    pub log_modes: LogModes,
    pub spec: Option<String>,
    pub bracket: Option<String>,
    pub window: engine::TimeWindow,
    pub now_bucket: i64,
}

pub(crate) struct TrendsCache {
    pub key: TrendsCacheKey,
    pub specs: Vec<String>,
    pub filtered_indices: Vec<usize>,
    pub records: engine::Records,
    pub insights: engine::Insights,
    pub unused_points: Vec<(usize, f64, String)>,
    pub cc_points: Vec<(usize, f64, String)>,
    pub recomputes: u64,
}

pub struct App {
    pub data: PathBuf,
    pub(crate) cli_data_dir: Option<PathBuf>,
    pub report: UiReport,
    pub sel: Option<usize>,
    pub round: usize,
    pub page: Page,
    pub tab: ReviewTab,
    pub cd_filter: &'static str,
    /// Show all casts in the ±3 s window instead of the prioritized subset.
    pub all_casts: bool,
    /// Last `(round_id, at_ms, all_casts)` scrolled to center the focused cast row.
    pub(crate) casts_scroll_key: Option<(String, u32, bool)>,
    /// Match navigation order carried into Review when opened from Trends.
    pub(crate) review_list: Option<Vec<usize>>,
    /// Show other players' death findings too.
    pub lobby: bool,
    pub focus: Option<Focus>,
    pub filters: Filters,
    pub starred: Vec<String>,
    pub calibration: CalibrationStore,
    /// Rule slugs muted locally by the player (persisted in `Settings.muted_rules`).
    pub muted_rules: Vec<String>,
    /// Persisted Review impact filter (`All` or `CriticalHigh`).
    pub review_impact_filter: ImpactFilter,
    /// Local toggle showing dismissed (`NotFair`) owner mistakes dimmed in Review.
    pub show_dismissed: bool,
    /// Monotonic generation counter bumped on every `muted_rules` or `calibration` mutation.
    pub filter_gen: u64,
    pub rec_spec: Option<String>,
    pub rec_bracket: Option<String>,
    pub rec_window: engine::TimeWindow,
    pub trend_tab: TrendTab,
    pub matchup_by_spec: bool,
    pub show_low: bool,
    pub logs: Option<PathBuf>,
    pub(crate) logger: LoggerState,
    pub folder: Folder,
    pub log_files: usize,
    pub importing: Option<(usize, usize)>,
    pub status: String,
    pub error: Option<String>,
    pub settings_notice: Option<String>,
    pub settings_read_failed: bool,
    pub(crate) pending_reset: bool,
    pub(crate) reset_failed: bool,
    pub confirm_reset: bool,
    /// Match whose "not every round logged" strip was closed.
    pub(crate) strip_closed: Option<String>,
    pub(crate) timelines: TimelineLoader,
    pub(crate) exports: ExportCoordinator,
    pub(crate) caches: ViewCaches,
    pub(crate) zoom: Option<f32>,
    /// Independent timeline expand/collapse state (seeded by `--timeline-expanded`).
    pub timeline_expanded: bool,
    /// Independent horizontal timeline zoom (`1.0..=8.0`), completely separate from whole-UI `App.zoom`.
    pub timeline_zoom: f32,
    /// Horizontal timeline pan start in ms, reset whenever `timeline_pan_round_id` changes.
    pub timeline_pan_start_ms: u32,
    /// Round ID associated with `timeline_pan_start_ms` (`MT-N6`).
    pub timeline_pan_round_id: Option<String>,
    pub(crate) worker: Worker,
    pub updater: Updater,
    pub(crate) scroll_list: bool,
    pub(crate) started: Instant,
    pub(crate) first_frame: bool,
    pub(crate) load_ms: f64,
    pub(crate) db_loaded: bool,
    pub(crate) worker_seen: bool,
    pub(crate) shot: Option<Shot>,
    pub(crate) frames: u32,
    pub(crate) toast: Option<Toast>,
    pub(crate) pending_args: Option<Args>,
    pub(crate) manual_refresh: bool,
    /// When the owner last clicked or pressed a key.
    pub(crate) last_input: f64,
    pub(crate) news: Option<News>,
}

pub(crate) struct Shot {
    pub(crate) path: PathBuf,
    pub(crate) requested: bool,
    pub(crate) done: Arc<AtomicBool>,
}

impl App {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        args: Args,
        data: PathBuf,
        started: Instant,
    ) -> Self {
        install(&cc.egui_ctx);
        let (mut settings, mut settings_notice, settings_read_failed) =
            match Settings::load_with_notice(&data) {
                Ok((s, notice)) => (s, notice, false),
                Err(e) => (Settings::default(), Some(e), true),
            };
        let logs = args
            .logs
            .clone()
            .or_else(|| settings.logs_dir.clone())
            .or_else(|| {
                if args.no_detect {
                    None
                } else {
                    paths::detect_logs()
                }
            });
        let mut settings_dirty = false;
        if !settings_read_failed
            && args.logs.is_none()
            && settings.logs_dir.is_none()
            && logs.is_some()
        {
            settings.logs_dir = logs.clone();
            settings_dirty = true;
        }
        let addons_dir = settings
            .addons_dir
            .clone()
            .or_else(|| {
                if args.no_detect {
                    None
                } else {
                    paths::detect_addons()
                }
            })
            .or_else(|| logs.as_deref().and_then(paths::addons_from_logs));
        if !settings_read_failed
            && !args.no_detect
            && settings.addons_dir.is_none()
            && addons_dir.is_some()
        {
            settings.addons_dir = addons_dir.clone();
            settings_dirty = true;
        }
        if settings_dirty && let Err(e) = settings.save(&data) {
            settings_notice = match settings_notice {
                Some(prev) => Some(format!("{prev}\n{e}")),
                None => Some(e),
            };
        }
        let logger_skipped = settings.logger_skipped;
        let log_modes = settings.log_modes;
        let logger = LoggerState::new(addons_dir, logger_skipped, log_modes);
        // P2-2: Move startup SQLite load off the UI thread; the worker sends Msg::InitialReport first.
        let worker = worker::spawn(
            cc.egui_ctx.clone(),
            &data,
            logs.clone(),
            args.shot.is_none(),
        );
        let timelines = TimelineLoader::spawn(cc.egui_ctx.clone());
        let exports = ExportCoordinator::new();
        let updater = Updater::spawn(cc.egui_ctx.clone(), !cfg!(test) && args.shot.is_none());
        let (calibration, calibration_notice) = match CalibrationStore::load_with_notice(&data) {
            Ok((c, notice)) => (c, notice),
            Err(e) => (
                CalibrationStore {
                    entries: Vec::new(),
                    read_failed: true,
                },
                Some(e),
            ),
        };
        let settings_notice = match (settings_notice, calibration_notice) {
            (Some(a), Some(b)) => Some(format!("{a}\n{b}")),
            (a, b) => a.or(b),
        };
        let mut app = Self {
            data,
            cli_data_dir: args.data_dir.clone(),
            sel: None,
            round: 0,
            page: Page::Matches,
            tab: ReviewTab::Mistakes,
            cd_filter: "all",
            all_casts: false,
            casts_scroll_key: None,
            review_list: None,
            lobby: args.lobby,
            focus: None,
            filters: Filters {
                shelf: Shelf::All,
                spec: None,
                map: None,
                result: None,
                mistakes_only: false,
                oldest_first: false,
            },
            starred: settings.starred,
            calibration,
            muted_rules: {
                let mut m = settings.muted_rules;
                m.sort();
                m.dedup();
                m
            },
            review_impact_filter: settings.review_impact_filter,
            show_dismissed: false,
            filter_gen: 0,
            rec_spec: None,
            rec_bracket: None,
            rec_window: engine::TimeWindow::All,
            trend_tab: TrendTab::Repeats,
            matchup_by_spec: true,
            show_low: false,
            folder: if logs.is_some() {
                Folder::Unknown
            } else {
                Folder::Missing
            },
            logs,
            logger,
            log_files: 0,
            importing: None,
            status: String::new(),
            error: None,
            settings_notice,
            settings_read_failed,
            pending_reset: false,
            reset_failed: false,
            confirm_reset: false,
            strip_closed: None,
            timelines,
            exports,
            caches: ViewCaches::default(),
            zoom: args.zoom,
            timeline_expanded: args.timeline_expanded,
            timeline_zoom: args
                .timeline_zoom
                .filter(|z| z.is_finite())
                .unwrap_or(1.0)
                .clamp(1.0, 8.0),
            timeline_pan_start_ms: 0,
            timeline_pan_round_id: None,
            worker,
            updater,
            scroll_list: true,
            started,
            first_frame: true,
            load_ms: 0.0,
            db_loaded: false,
            worker_seen: false,
            shot: args.shot.clone().map(|path| Shot {
                path,
                requested: false,
                done: Arc::new(AtomicBool::new(false)),
            }),
            frames: 0,
            toast: None,
            pending_args: None,
            manual_refresh: false,
            last_input: f64::NEG_INFINITY,
            news: None,
            report: UiReport::default(),
        };
        app.sel = app.visible().first().copied();
        app.reset_specs();
        if let Some(s) = &args.spec {
            let s = (s != "all").then(|| s.clone());
            app.filters.spec = s.clone();
            app.rec_spec = s;
        }
        app.pending_args = Some(args);
        app.apply_args();
        app
    }

    /// Both spec selectors open on Marksmanship Hunter when it has been played.
    pub(crate) fn reset_specs(&mut self) {
        self.filters.spec = self.default_spec();
        self.rec_spec = self.default_spec();
    }

    pub fn current(&self) -> Option<&Arc<Match>> {
        self.sel.and_then(|i| self.report.matches.get(i))
    }

    pub fn select(&mut self, i: usize) {
        if self.sel != Some(i) {
            self.sel = Some(i);
            self.round = 0;
            self.focus = None;
            self.tab = ReviewTab::Mistakes;
            self.scroll_list = true;
        }
    }

    /// Select a match and show it on the Review tab.
    pub fn open(&mut self, i: usize) {
        self.select(i);
        self.page = Page::Review;
    }

    /// Select a match and exact round on the Review tab.
    pub fn open_round(&mut self, i: usize, round: usize) {
        self.select(i);
        self.set_round(round);
        self.page = Page::Review;
    }

    /// Jump directly to a round reference (from an insight card or repeat mistake).
    pub fn open_ref(&mut self, r: &engine::RoundRef, tab: ReviewTab) {
        let Some(idx) = self.report.matches.iter().position(|m| m.id == r.match_id) else {
            return;
        };
        self.select(idx);
        self.set_round(r.round);
        self.tab = tab;
        if let Some(at_ms) = r.at_ms {
            self.set_focus(r.round, at_ms, 0.0);
        }
        self.page = Page::Review;
    }

    pub fn default_spec(&self) -> Option<String> {
        self.report
            .records
            .own_spec
            .contains_key("Marksmanship Hunter")
            .then(|| "Marksmanship Hunter".to_string())
    }

    pub fn set_round(&mut self, round: usize) {
        if self.round != round {
            self.round = round;
            self.focus = None;
        }
    }

    pub fn set_focus(&mut self, round: usize, at_ms: u32, now: f64) {
        self.round = round;
        self.focus = Some(Focus {
            round,
            at_ms,
            pick: None,
            pick_identity: None,
            moment_identity: None,
            since: now,
        });
    }

    /// Synchronize timeline pan state to `round_id` (`MT-N6`), resetting pan to `0` when
    /// switching rounds, and return the clamped visible `[start_ms, end_ms]` span.
    pub fn sync_timeline_pan(&mut self, round_id: &str, duration_ms: u32) -> (u32, u32) {
        let dur = duration_ms.max(1);
        if self.timeline_pan_round_id.as_deref() != Some(round_id) {
            self.timeline_pan_start_ms = 0;
            self.timeline_pan_round_id = Some(round_id.to_string());
        }
        if !self.timeline_zoom.is_finite() {
            self.timeline_zoom = 1.0;
        }
        self.timeline_zoom = self.timeline_zoom.clamp(1.0, 8.0);
        let span = ((dur as f32) / self.timeline_zoom)
            .round()
            .clamp(1.0, dur as f32) as u32;
        let max_start = dur.saturating_sub(span);
        self.timeline_pan_start_ms = self.timeline_pan_start_ms.min(max_start);
        (
            self.timeline_pan_start_ms,
            self.timeline_pan_start_ms.saturating_add(span).min(dur),
        )
    }

    /// Center `timeline_pan_start_ms` on `at_ms` when zoomed and `at_ms` lies outside the viewport.
    pub fn ensure_timeline_visible(&mut self, round_id: &str, duration_ms: u32, at_ms: u32) {
        let dur = duration_ms.max(1);
        let (start, end) = self.sync_timeline_pan(round_id, dur);
        if at_ms >= start && at_ms <= end {
            return;
        }
        let span = end.saturating_sub(start).max(1);
        let max_start = dur.saturating_sub(span);
        self.timeline_pan_start_ms = at_ms.saturating_sub(span / 2).min(max_start);
    }

    /// Saved v5 rounds currently shown with older rules while waiting for source logs to recompute.
    pub fn older_shown_rounds(&self) -> usize {
        if !self.worker_seen || self.importing.is_some() {
            return 0;
        }
        self.report.older_shown_rounds
    }

    /// Saved rounds from an older rule version whose logs have not been read again.
    /// Zero while the logs are still being read.
    pub fn stale_rounds(&self) -> usize {
        if !self.worker_seen || self.importing.is_some() {
            return 0;
        }
        self.report.older_shown_rounds + self.report.older_hidden_rounds
    }

    /// What to do about them.
    pub fn stale_text(&self, n: usize) -> String {
        let into = self
            .logs
            .as_ref()
            .map_or("your WoW Logs folder".into(), |l| l.display().to_string());
        let shown = self.older_shown_rounds();
        if shown > 0 && shown == n {
            let (rounds, are) = if n == 1 {
                ("round", "is")
            } else {
                ("rounds", "are")
            };
            return format!(
                "{n} saved {rounds} from an older version {are} shown with older rules and excluded from new trends. Copy the original WoWCombatLog files into {into}, then press Refresh to update them. Subfolders are searched."
            );
        }
        let (rounds, need) = if n == 1 {
            ("round", "needs its")
        } else {
            ("rounds", "need their")
        };
        format!(
            "{n} saved {rounds} from an older version {need} original combat logs before they can be shown. Nothing was deleted. Find the WoWCombatLog files from those matches (look in archive or backup folders), copy them into {into}, then press Refresh. Subfolders are searched."
        )
    }

    /// Look at one finding, not just its second.
    pub fn pick_finding(&mut self, round: usize, m: &crate::model::Mistake, now: f64) {
        self.set_focus(round, m.at_ms, now);
        if let Some(f) = &mut self.focus {
            f.pick = Some(m.key());
            f.pick_identity = Some(m.identity());
        }
    }

    /// Build the active engine `MistakeFilter` from local `muted_rules` and full `calibration`.
    pub fn mistake_filter(&self) -> engine::MistakeFilter {
        self.calibration.to_mistake_filter(&self.muted_rules)
    }

    /// Bump `filter_gen` and clear the active round mistake cache on any rule-mute or calibration change.
    pub fn bump_filter_gen(&mut self) {
        self.filter_gen = self.filter_gen.wrapping_add(1);
        self.caches.clear_mistakes();
    }

    /// Toggle a calibration verdict on a Review `Mistake`, anchoring selection and invalidating caches.
    pub fn toggle_calibration(
        &mut self,
        round_id: &str,
        m: &crate::model::Mistake,
        verdict: CalibrationVerdict,
        now: f64,
    ) {
        self.pick_finding(self.round, m, now);
        match self
            .calibration
            .toggle_mistake(&self.data, round_id, m, verdict)
        {
            Ok(_) => {
                if m.dismissed
                    && let Some(grouped) = &m.grouped_text
                    && let Some(f) = &mut self.focus
                {
                    let rule = m.rule.clone().unwrap_or_else(|| "other".into());
                    f.pick = Some(format!(
                        "{}|{}|{}",
                        m.at_ms,
                        m.who.as_deref().unwrap_or(""),
                        grouped
                    ));
                    f.pick_identity = Some((m.at_ms, rule, grouped.clone()));
                }
                self.bump_filter_gen();
            }
            Err(e) => self.settings_notice = Some(e),
        }
    }

    /// Update and persist the Review impact filter (`All` vs `Critical + High`).
    pub fn set_review_impact_filter(&mut self, filter: ImpactFilter) {
        if self.review_impact_filter == filter {
            return;
        }
        self.review_impact_filter = filter;
        let _ = self.update_settings(|s| {
            s.review_impact_filter = filter;
        });
    }

    /// Toggle one rule slug in `muted_rules`, persisting sorted/deduped and invalidating caches.
    pub fn toggle_muted_rule(&mut self, slug: &str) {
        let slug_owned = slug.to_string();
        if let Some(i) = self.muted_rules.iter().position(|x| x == &slug_owned) {
            self.muted_rules.remove(i);
        } else {
            self.muted_rules.push(slug_owned);
            self.muted_rules.sort();
            self.muted_rules.dedup();
        }
        let saved = self.muted_rules.clone();
        self.bump_filter_gen();
        let _ = self.update_settings(|s| {
            s.muted_rules = saved;
        });
    }

    /// Clear all muted rules, persisting and invalidating caches.
    pub fn reset_muted_rules(&mut self) {
        if self.muted_rules.is_empty() {
            return;
        }
        self.muted_rules.clear();
        self.bump_filter_gen();
        let _ = self.update_settings(|s| {
            s.muted_rules.clear();
        });
    }

    /// Whether a match passes the global 6-mode filter, rail, and filter row.
    pub fn passes(&self, m: &Match) -> bool {
        if !self.logger.log_modes.allows_bracket(&m.bracket) {
            return false;
        }
        let f = &self.filters;
        let shelf = match &f.shelf {
            Shelf::All => true,
            Shelf::Bracket(b) => m.bracket == *b,
            Shelf::Starred => self.starred.contains(&m.id),
        };
        let result = f.result.is_none_or(|want| outcome(m) == want);
        shelf
            && result
            && f.spec.as_ref().is_none_or(|s| &m.own.label() == s)
            && f.map.as_ref().is_none_or(|x| &m.map == x)
            && (!f.mistakes_only || crate::model::count_filtered(m, &self.mistake_filter()) > 0)
    }

    /// Indexes of the listed matches, in the order shown.
    pub fn visible(&self) -> Vec<usize> {
        let mut out: Vec<usize> = (0..self.report.matches.len())
            .filter(|&i| self.passes(&self.report.matches[i]))
            .collect();
        if !self.filters.oldest_first {
            out.reverse();
        }
        out
    }

    fn matches_cache_valid(&self) -> bool {
        let Some(cache) = &self.caches.matches else {
            return false;
        };
        let k = &cache.key;
        k.report_gen == self.caches.report_gen()
            && k.filter_gen == self.filter_gen
            && k.matches_len == self.report.matches.len()
            && k.first_id.as_deref() == self.report.matches.first().map(|m| m.id.as_str())
            && k.last_id.as_deref() == self.report.matches.last().map(|m| m.id.as_str())
            && k.log_modes == self.logger.log_modes
            && k.shelf == self.filters.shelf
            && k.spec == self.filters.spec
            && k.map == self.filters.map
            && k.result == self.filters.result
            && k.mistakes_only == self.filters.mistakes_only
            && k.oldest_first == self.filters.oldest_first
            && k.starred == self.starred
    }

    pub(crate) fn ensure_matches_cache(&mut self) -> Rc<MatchesCache> {
        if self.matches_cache_valid() {
            return Rc::clone(self.caches.matches.as_ref().unwrap());
        }
        let recomputes = self.caches.matches.as_ref().map_or(0, |c| c.recomputes) + 1;
        let key = MatchesCacheKey {
            report_gen: self.caches.report_gen(),
            filter_gen: self.filter_gen,
            matches_len: self.report.matches.len(),
            first_id: self.report.matches.first().map(|m| m.id.clone()),
            last_id: self.report.matches.last().map(|m| m.id.clone()),
            log_modes: self.logger.log_modes,
            shelf: self.filters.shelf.clone(),
            spec: self.filters.spec.clone(),
            map: self.filters.map.clone(),
            result: self.filters.result,
            mistakes_only: self.filters.mistakes_only,
            oldest_first: self.filters.oldest_first,
            starred: self.starred.clone(),
        };

        let mut specs: Vec<String> = self.report.records.own_spec.keys().cloned().collect();
        specs.sort();

        let mut maps_set: BTreeSet<&str> = BTreeSet::new();
        let mut spec_refs: Vec<&Match> = Vec::new();
        let mut bracket_counts: HashMap<&str, usize> = HashMap::new();
        let mut starred_count = 0usize;

        for m in &self.report.matches {
            if !self.logger.log_modes.allows_bracket(&m.bracket) {
                continue;
            }
            maps_set.insert(m.map.as_str());
            if self
                .filters
                .spec
                .as_ref()
                .is_none_or(|s| m.own.label() == *s)
            {
                spec_refs.push(m.as_ref());
                *bracket_counts.entry(m.bracket.as_str()).or_insert(0) += 1;
                if self.starred.contains(&m.id) {
                    starred_count += 1;
                }
            }
        }
        let maps: Vec<String> = maps_set.into_iter().map(str::to_string).collect();

        let mut shelf_items = vec![(Shelf::All, "All Matches".to_string(), spec_refs.len())];
        for b in ["Shuffle", "3v3", "2v2"] {
            shelf_items.push((
                Shelf::Bracket(b.into()),
                bracket_name(b),
                bracket_counts.get(b).copied().unwrap_or(0),
            ));
        }
        let mut rest: Vec<&str> = bracket_counts
            .keys()
            .copied()
            .filter(|b| !["Shuffle", "3v3", "2v2"].contains(b))
            .collect();
        rest.sort_unstable();
        for b in rest {
            shelf_items.push((
                Shelf::Bracket(b.into()),
                bracket_name(b),
                bracket_counts.get(b).copied().unwrap_or(0),
            ));
        }
        shelf_items.push((Shelf::Starred, "Starred".into(), starred_count));

        let spec_record = engine::records(&spec_refs).overall;
        let spec_record_title = match spec_refs.first() {
            Some(m) if self.filters.spec.is_some() => format!("{} RECORD", short_label(&m.own)),
            _ => "RECORD".into(),
        };

        let filter = self.mistake_filter();
        let f = &self.filters;
        let mut shown_with_counts: Vec<(usize, usize)> = Vec::new();
        for (i, m) in self.report.matches.iter().enumerate() {
            if !self.logger.log_modes.allows_bracket(&m.bracket) {
                continue;
            }
            let shelf_ok = match &f.shelf {
                Shelf::All => true,
                Shelf::Bracket(b) => m.bracket == *b,
                Shelf::Starred => self.starred.contains(&m.id),
            };
            if !shelf_ok
                || f.result.is_some_and(|want| outcome(m) != want)
                || f.spec.as_ref().is_some_and(|s| m.own.label() != *s)
                || f.map.as_ref().is_some_and(|x| &m.map != x)
            {
                continue;
            }
            let n = model::count_filtered(m, &filter);
            if f.mistakes_only && n == 0 {
                continue;
            }
            shown_with_counts.push((i, n));
        }
        if !f.oldest_first {
            shown_with_counts.reverse();
        }
        let visible: Vec<usize> = shown_with_counts.iter().map(|&(i, _)| i).collect();

        // Precompute per-day match counts and scored W-L totals in O(N) without cloning Match.
        let mut day_totals: HashMap<&str, (usize, usize, usize)> = HashMap::new();
        for &(i, _) in &shown_with_counts {
            let m = &self.report.matches[i];
            let d = m.date.split(' ').next().unwrap_or("");
            let entry = day_totals.entry(d).or_insert((0, 0, 0));
            entry.0 += 1;
            for r in &m.rounds {
                if r.complete {
                    match r.result {
                        Outcome::Win => entry.1 += 1,
                        Outcome::Loss => entry.2 += 1,
                        _ => {}
                    }
                }
            }
        }

        let mut items = Vec::with_capacity(shown_with_counts.len() + day_totals.len());
        let mut last_day = "";
        let mut y = 0.0f32;
        for (i, mistake_count) in shown_with_counts {
            let m = &self.report.matches[i];
            let d = m.date.split(' ').next().unwrap_or("");
            if d != last_day {
                let (cnt, wins, losses) = day_totals.get(d).copied().unwrap_or((0, 0, 0));
                let s = if cnt == 1 { "match" } else { "matches" };
                let height = 36.0;
                items.push(MatchListItem::DayHeader {
                    y,
                    height,
                    heading: day_heading(&m.date),
                    summary: format!("{cnt} {s} · {wins}–{losses}"),
                });
                y += height;
                last_day = d;
            }
            let shuffle = is_shuffle(m);
            let row_h = if shuffle {
                SHUFFLE_ROW_H - 2.0
            } else {
                ROW_H - 2.0
            };
            let height = row_h + 9.0;
            items.push(MatchListItem::MatchRow {
                y,
                height,
                row_h,
                match_idx: i,
                shuffle,
                mistake_count,
            });
            y += height;
        }

        let cache = Rc::new(MatchesCache {
            key,
            shelf_items,
            spec_record,
            spec_record_title,
            specs,
            maps,
            visible,
            items,
            total_height: y,
            recomputes,
        });
        self.caches.matches = Some(Rc::clone(&cache));
        cache
    }

    fn trends_cache_valid(&self, now_bucket: i64) -> bool {
        let Some(cache) = &self.caches.trends else {
            return false;
        };
        let k = &cache.key;
        k.report_gen == self.caches.report_gen()
            && k.filter_gen == self.filter_gen
            && k.matches_len == self.report.matches.len()
            && k.first_id.as_deref() == self.report.matches.first().map(|m| m.id.as_str())
            && k.last_id.as_deref() == self.report.matches.last().map(|m| m.id.as_str())
            && k.log_modes == self.logger.log_modes
            && k.spec == self.rec_spec
            && k.bracket == self.rec_bracket
            && k.window == self.rec_window
            && k.now_bucket == now_bucket
    }

    pub(crate) fn ensure_trends_cache(&mut self, now_ms: i64) -> Rc<TrendsCache> {
        let now_bucket = match self.rec_window {
            engine::TimeWindow::All => 0,
            engine::TimeWindow::Last7Days => now_ms / 60_000,
        };
        if self.trends_cache_valid(now_bucket) {
            return Rc::clone(self.caches.trends.as_ref().unwrap());
        }
        let recomputes = self.caches.trends.as_ref().map_or(0, |c| c.recomputes) + 1;
        let key = TrendsCacheKey {
            report_gen: self.caches.report_gen(),
            filter_gen: self.filter_gen,
            matches_len: self.report.matches.len(),
            first_id: self.report.matches.first().map(|m| m.id.clone()),
            last_id: self.report.matches.last().map(|m| m.id.clone()),
            log_modes: self.logger.log_modes,
            spec: self.rec_spec.clone(),
            bracket: self.rec_bracket.clone(),
            window: self.rec_window,
            now_bucket,
        };

        let mut specs: Vec<String> = self.report.records.own_spec.keys().cloned().collect();
        specs.sort();

        let allowed_refs: Vec<&Match> = self
            .report
            .matches
            .iter()
            .filter(|m| !m.bracket.is_bg() && self.logger.log_modes.allows_bracket(&m.bracket))
            .map(|m| m.as_ref())
            .collect();
        let filtered: Vec<(usize, &Match)> = engine::filter_matches(
            &self.report.matches,
            self.rec_spec.as_deref(),
            self.rec_bracket.as_deref(),
            self.rec_window,
            now_ms,
        )
        .into_iter()
        .filter(|(_, m)| !m.bracket.is_bg() && self.logger.log_modes.allows_bracket(&m.bracket))
        .collect();
        let filtered_indices: Vec<usize> = filtered.iter().map(|(i, _)| *i).collect();
        let filtered_refs: Vec<&Match> = filtered.iter().map(|(_, m)| *m).collect();
        let records = engine::records(&filtered_refs);
        let filter = self.mistake_filter();
        let insights = engine::insights_filtered(
            &allowed_refs,
            self.rec_spec.as_deref(),
            self.rec_bracket.as_deref(),
            self.rec_window,
            now_ms,
            &filter,
        );

        let mut unused_points = Vec::with_capacity(filtered.len());
        let mut cc_points = Vec::with_capacity(filtered.len());
        for (index, m) in filtered {
            let (day, _, time) = date_parts(&m.date);
            let what = format!("{} · {day} {time}", m.map);
            let mut sum = 0.0f64;
            let mut cnt = 0usize;
            for r in m.rounds.iter().filter(|r| engine::is_current_rules(r)) {
                if let Some((share, _)) = unused_share(r) {
                    sum += share;
                    cnt += 1;
                }
            }
            if cnt > 0 {
                let v = sum / cnt as f64;
                unused_points.push((
                    index,
                    v,
                    format!("{what}\n{v:.0}% of the time ready and unused"),
                ));
            }
            let dur: u64 = m
                .rounds
                .iter()
                .filter(|r| engine::is_current_rules(r))
                .map(|r| u64::from(r.duration_ms))
                .sum();
            if dur > 0 {
                let taken: u64 = m
                    .rounds
                    .iter()
                    .filter(|r| engine::is_current_rules(r))
                    .map(|r| u64::from(r.control_ms))
                    .sum();
                let v = 100.0 * taken as f64 / dur as f64;
                cc_points.push((
                    index,
                    v,
                    format!("{what}\n{v:.0}% of the match in crowd control"),
                ));
            }
        }

        let cache = Rc::new(TrendsCache {
            key,
            specs,
            filtered_indices,
            records,
            insights,
            unused_points,
            cc_points,
            recomputes,
        });
        self.caches.trends = Some(Rc::clone(&cache));
        cache
    }

    /// Clear cached failed/missing-log timeline snapshots so restored logs load on refresh.
    pub(crate) fn clear_failed_snapshot(&mut self) {
        self.timelines.clear_failed();
    }

    /// Clear all cached round snapshots and mistakes (used on Reset).
    pub(crate) fn clear_all_snapshots(&mut self) {
        self.timelines.clear_all();
        self.caches.clear_mistakes();
    }

    /// Drain completed background timeline loads and off-thread source-availability probes.
    pub(crate) fn poll_timelines(&mut self) {
        self.timelines.poll(&mut self.exports);
    }

    /// Cached unmuted mistakes list (including dismissed owner rows) for the active round, lobby toggle, and filter.
    pub(crate) fn cached_mistakes_with_dismissed(
        &mut self,
        r: &engine::Round,
    ) -> Rc<Vec<model::Mistake>> {
        let filter = self.mistake_filter();
        self.caches
            .cached_mistakes_with_dismissed(r, self.lobby, self.filter_gen, &filter)
    }

    #[cfg(test)]
    pub(crate) fn cached_mistakes(&mut self, r: &engine::Round) -> Rc<Vec<model::Mistake>> {
        self.cached_mistakes_with_dismissed(r)
    }

    /// Engine warnings in plain words, driven by typed `engine::ReportWarning`.
    pub fn notes(&self) -> Vec<String> {
        let mut out = vec![];
        for w in &self.report.typed_warnings {
            let s = match w {
                engine::ReportWarning::MissingCombatantInfo { date, map } => {
                    let (day, _, time) = date_parts(date);
                    format!(
                        "{day} {time} · {map}: your spec is missing from this log. Turn on Advanced Combat Logging in the game options under Network."
                    )
                }
                engine::ReportWarning::UnsupportedBuild { date, map, .. } => {
                    let (day, _, time) = date_parts(date);
                    format!(
                        "{day} {time} · {map}: recorded on a game version this coach does not know yet. Cooldown estimates and possible kicks are off for it."
                    )
                }
                engine::ReportWarning::OlderRulesShown { count } => format!(
                    "{count} older results are shown with older rules until their log files are read again."
                ),
                engine::ReportWarning::OlderRulesHidden { count } => format!(
                    "{count} older results need their log files to be read again with the current rules."
                ),
                engine::ReportWarning::SkippedRows { count } => {
                    let word = if *count == 1 { "row" } else { "rows" };
                    format!("Skipped {count} unreadable database {word}.")
                }
                engine::ReportWarning::SourceError { message } => message.clone(),
            };
            if !out.contains(&s) {
                out.push(s);
            }
        }
        out
    }

    pub fn choose_folder(&mut self) {
        if self.updater.install_in_progress() {
            return;
        }
        if let Some(p) = rfd::FileDialog::new()
            .set_title("Choose your World of Warcraft folder")
            .pick_folder()
        {
            let logs = crate::paths::normalize_choice(&p);
            let _ = self.update_settings(|s| {
                s.logs_dir = Some(logs.clone());
            });
            self.logs = Some(logs.clone());
            self.folder = Folder::Unknown;
            self.error = None;
            self.pending_reset = false;
            self.reset_failed = false;
            self.worker_seen = false;
            self.exports.invalidate_source_cache();
            self.timelines.clear_failed();
            let _ = self.worker.send(Cmd::SetLogs(logs));
        }
    }

    pub fn refresh(&mut self) {
        if self.updater.install_in_progress() {
            return;
        }
        self.status = "Checking for new matches…".into();
        self.manual_refresh = true;
        self.pending_reset = false;
        self.reset_failed = false;
        self.exports.invalidate_source_cache();
        self.clear_failed_snapshot();
        let _ = self.worker.send(Cmd::Refresh);
    }

    /// Forget the saved results and build them again from the logs that still exist.
    /// Keeps existing saved results visible until the worker confirms deletion succeeded.
    pub fn reset_database(&mut self) {
        if self.updater.install_in_progress() {
            return;
        }
        self.status = "Resetting saved results…".into();
        self.error = None;
        self.pending_reset = true;
        self.reset_failed = false;
        let _ = self.worker.send(Cmd::Reset);
    }

    pub fn self_update_config(&self) -> crate::self_update::SelfUpdateConfig {
        crate::updater::pvp_coach_self_update_config(
            self.data.clone(),
            self.cli_data_dir.as_deref(),
        )
    }

    /// Returns a plain reason when in-place self-update installation must wait (D3 safety guard).
    pub fn install_block_reason(&self) -> Option<&'static str> {
        if self.updater.install_in_progress() {
            return Some("Update install is already in progress.");
        }
        if self.importing.is_some() || self.pending_reset || self.worker.is_busy() {
            return Some("Wait for combat log import to finish before installing.");
        }
        if self.exports.has_active() {
            return Some("Wait for match export to finish before installing.");
        }
        None
    }

    pub(crate) fn release_background_workers(&mut self) {
        self.worker.shutdown();
        self.timelines.shutdown();
        self.updater.shutdown_check_worker();
    }

    pub(crate) fn restart_background_workers(&mut self, ctx: &egui::Context) {
        // Previous workers were joined in `release_background_workers`, guaranteeing zero
        // concurrent `coach.sqlite` writers if swap or relaunch fails and recovers.
        self.worker = worker::spawn(
            ctx.clone(),
            &self.data,
            self.logs.clone(),
            self.shot.is_none(),
        );
        self.timelines = TimelineLoader::spawn(ctx.clone());
        self.updater.restart_check_worker();
    }

    /// Executes Close & Install Now synchronously on the UI thread in locked order:
    /// guard + latch -> release & join import/timeline/updater workers -> re-hash + swap + spawn -> close.
    pub fn apply_update_now(&mut self, ctx: &egui::Context) -> bool {
        let config = self.self_update_config();
        let platform = crate::self_update::TargetPlatform::current();
        let pid = std::process::id();
        let cwd = std::env::current_dir().ok();
        self.apply_update_with(ctx, |_app, staged| {
            let files = crate::self_update::RealFileOps;
            let extractor = crate::self_update::RealExtractor;
            let launcher = crate::self_update::RealLauncher;
            crate::self_update::apply_staged_update_with(
                &config,
                platform,
                staged,
                pid,
                cwd.as_deref(),
                crate::self_update::RetryPolicy::production_swap(),
                &files,
                &extractor,
                &launcher,
            )
        })
    }

    pub(crate) fn apply_update_with<F>(&mut self, ctx: &egui::Context, apply_fn: F) -> bool
    where
        F: FnOnce(
            &Self,
            &crate::self_update::StagedUpdate,
        ) -> Result<(), crate::self_update::SelfUpdateError>,
    {
        if self.install_block_reason().is_some() {
            return false;
        }
        let Some((info, staged)) = self.updater.begin_install() else {
            return false;
        };
        self.release_background_workers();
        match apply_fn(self, &staged) {
            Ok(()) => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                true
            }
            Err(err) => {
                self.restart_background_workers(ctx);
                self.updater.finish_install_error(info, err);
                false
            }
        }
    }

    /// Tell the owner about a match or round that was finished or changed, whether or not
    /// it was already listed. Returns false when there is nothing of that kind.
    fn announce(&mut self, changed: &[String], viewed: Option<&str>, now: f64) -> bool {
        let finished = |r: &Round| r.complete || r.has_end;
        let matches = &self.report.matches;
        let Some((i, round)) = matches.iter().enumerate().rev().find_map(|(i, m)| {
            m.rounds
                .iter()
                .rposition(|r| finished(r) && changed.contains(&r.id))
                .map(|round| (i, round))
        }) else {
            return false;
        };
        // An older match must never be shown as if it were the latest result.
        let latest = matches.iter().rposition(|m| m.rounds.iter().any(finished));
        let m = &matches[i];
        if latest != Some(i) {
            let (day, _, time) = date_parts(&m.date);
            self.toast = Some(Toast::info(
                format!("Older match updated: {} · {day} {time}", m.map),
                now,
            ));
            return true;
        }
        let news = News {
            match_id: m.id.clone(),
            round,
            text: news_text(m, round),
            opened: now - self.last_input >= BUSY_S,
            since: now,
        };
        if news.opened {
            self.open(i);
            self.round = round;
        } else if viewed == Some(news.match_id.as_str()) {
            self.focus = None;
        }
        self.toast = None;
        self.news = Some(news);
        true
    }

    pub(crate) fn poll(&mut self, now: f64) {
        self.updater.poll();
        if self.updater.install_in_progress() {
            return;
        }
        if let Some(toast) = self.exports.poll(&self.report.matches, now) {
            self.toast = Some(toast);
        }
        self.poll_timelines();
        loop {
            match self.worker.rx.try_recv() {
                Ok(msg) => match msg {
                    Msg::InitialReport { report, load_ms } => {
                        self.db_loaded = true;
                        self.load_ms = load_ms;
                        if report.matches.is_empty() && !self.report.matches.is_empty() {
                            continue;
                        }
                        let prev = self.current().map(|m| m.id.clone());
                        let had_default = self.filters.spec == self.default_spec()
                            && self.rec_spec == self.default_spec();
                        self.report = (*report).into();
                        self.caches.bump_report();
                        self.sel = prev
                            .as_ref()
                            .and_then(|id| self.report.matches.iter().position(|m| &m.id == id))
                            .or_else(|| self.visible().first().copied());
                        if had_default {
                            self.reset_specs();
                        }
                        self.exports.invalidate_source_cache();
                        self.apply_args();
                    }
                    Msg::Progress { done, total } => {
                        self.db_loaded = true;
                        self.worker_seen = true;
                        self.importing = Some((done, total));
                        self.folder = Folder::Ok;
                    }
                    Msg::Report {
                        report,
                        changed,
                        auto,
                        files,
                    } => {
                        self.db_loaded = true;
                        self.worker_seen = true;
                        let first = self.report.matches.is_empty() && !auto && !self.manual_refresh;
                        let prev = self.current().map(|m| m.id.clone());
                        let had_default = self.filters.spec == self.default_spec()
                            && self.rec_spec == self.default_spec();
                        self.report = (*report).into();
                        self.caches.bump_report();
                        self.log_files = files;
                        self.folder = Folder::Ok;
                        self.importing = None;
                        self.error = None;
                        self.pending_reset = false;
                        self.reset_failed = false;
                        let n = self.report.matches.len();
                        self.sel = prev
                            .as_ref()
                            .and_then(|id| self.report.matches.iter().position(|m| &m.id == id))
                            .or(n.checked_sub(1));
                        if had_default {
                            self.reset_specs();
                        }
                        self.clear_failed_snapshot();
                        self.exports.invalidate_source_cache();
                        self.status = watching(files);
                        let told = !first && self.announce(&changed, prev.as_deref(), now);
                        if !told && self.manual_refresh {
                            self.toast = Some(Toast::info("No new matches", now));
                        }
                        self.manual_refresh = false;
                        self.apply_args();
                    }
                    Msg::Idle { files } => {
                        self.db_loaded = true;
                        self.worker_seen = true;
                        self.folder = Folder::Ok;
                        self.log_files = files;
                        self.importing = None;
                        self.exports.invalidate_source_cache();
                        self.clear_failed_snapshot();
                        self.status = watching(files);
                        if self.manual_refresh {
                            self.toast = Some(Toast::info("No new matches", now));
                        }
                        self.manual_refresh = false;
                    }
                    Msg::ResetCleared => {
                        self.db_loaded = true;
                        self.worker_seen = true;
                        self.report = Default::default();
                        self.caches.bump_report();
                        self.sel = None;
                        self.clear_all_snapshots();
                        self.exports.invalidate_source_cache();
                        self.news = None;
                        self.pending_reset = false;
                        self.reset_failed = false;
                        self.error = None;
                    }
                    Msg::NoFolder => {
                        self.db_loaded = true;
                        self.worker_seen = true;
                        self.folder = Folder::Missing;
                        self.importing = None;
                        self.pending_reset = false;
                        self.status = "No WoW folder chosen".into();
                        self.manual_refresh = false;
                    }
                    Msg::Error(e) => {
                        self.db_loaded = true;
                        self.worker_seen = true;
                        self.error = Some(e);
                        self.importing = None;
                        if self.pending_reset {
                            self.pending_reset = false;
                            self.reset_failed = true;
                        }
                        self.status = "Import failed".into();
                        self.manual_refresh = false;
                    }
                },
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.db_loaded = true;
                    self.worker_seen = true;
                    self.importing = None;
                    self.manual_refresh = false;
                    if self.error.is_none() {
                        self.error = Some(
                            "The background log importer stopped unexpectedly. Restart the app to resume watching logs."
                                .into(),
                        );
                    }
                    self.status = "Import thread stopped".into();
                    break;
                }
            }
        }
    }

    /// Safely read, update, and atomically persist `settings.json`.
    /// Aborts without overwriting if `settings.json` cannot be read or saved, surfacing a notice.
    pub(crate) fn update_settings(
        &mut self,
        f: impl FnOnce(&mut Settings),
    ) -> Result<Settings, String> {
        match Settings::update(&self.data, f) {
            Ok(updated) => {
                self.settings_read_failed = false;
                Ok(updated)
            }
            Err(e) => {
                if Settings::load(&self.data).is_err() {
                    self.settings_read_failed = true;
                }
                self.settings_notice = Some(e.clone());
                Err(e)
            }
        }
    }

    pub fn toggle_star(&mut self, id: &str) {
        let id_owned = id.to_string();
        if let Ok(updated) = self.update_settings(|s| {
            if let Some(i) = s.starred.iter().position(|x| x == &id_owned) {
                s.starred.remove(i);
            } else {
                s.starred.push(id_owned);
            }
        }) {
            self.starred = updated.starred;
        }
    }

    #[cfg(test)]
    pub fn refresh_logger_status(&mut self) {
        self.logger.refresh_status();
    }

    pub fn choose_addons_folder(&mut self) -> bool {
        if let Some(p) = rfd::FileDialog::new()
            .set_title("Choose your World of Warcraft folder")
            .pick_folder()
        {
            let addons = paths::normalize_addons_choice(&p);
            let _ = self.update_settings(|s| {
                s.addons_dir = Some(addons.clone());
            });
            self.logger.addons_dir = Some(addons);
            self.logger.error = None;
            self.logger.refresh_status();
            return true;
        }
        false
    }

    pub fn install_or_update_logger(&mut self, now: f64) {
        if self.logger.addons_dir.is_none() && !self.choose_addons_folder() {
            return;
        }
        let Some(dir) = self.logger.addons_dir.clone() else {
            return;
        };
        if self.logger.install_or_update(&dir).is_ok() {
            let modes = self.logger.log_modes;
            let _ = self.update_settings(|s| {
                s.addons_dir = Some(dir);
                s.logger_skipped = false;
                s.log_modes = modes;
            });
            self.toast = Some(Toast::info(
                "Installed. Type /reload if WoW is already open.",
                now,
            ));
        }
    }

    pub fn skip_logger(&mut self) {
        self.logger.mark_skipped();
        let _ = self.update_settings(|s| {
            s.logger_skipped = true;
        });
    }

    pub fn remove_logger(&mut self) {
        let _ = self.logger.remove();
    }

    pub fn set_log_modes(&mut self, modes: LogModes) {
        if !self.logger.set_modes(modes) {
            return;
        }
        let _ = self.update_settings(|s| {
            s.log_modes = modes;
        });
        if let Some(i) = self.sel
            && let Some(m) = self.report.matches.get(i)
            && !self.logger.log_modes.allows_bracket(&m.bracket)
        {
            self.sel = self.visible().first().copied();
            self.round = 0;
            self.focus = None;
        }
    }

    /// Request or read the round's log snapshot without blocking the UI thread.
    pub(crate) fn timelines(&mut self, r: &engine::Round) -> TimelineState {
        self.timelines.get_or_request(r)
    }

    /// Non-blocking check for whether `m`'s source combat log is still present on disk.
    /// Returns cached availability immediately or schedules an off-thread probe via
    /// `TimelineLoader` (never performs filesystem I/O on the UI thread).
    pub(crate) fn source_log_availability(&mut self, m: &Arc<Match>) -> SourceAvailability {
        let keys: Vec<RoundSliceKey> = m.rounds.iter().map(RoundSliceKey::from_round).collect();
        if let Some(ok) = self.exports.cached_source_available(&m.id, &keys) {
            return if ok {
                SourceAvailability::Available
            } else {
                SourceAvailability::Missing
            };
        }
        self.timelines
            .request_source_probe(m, keys, self.logs.clone());
        SourceAvailability::Checking
    }

    /// Launch a non-blocking single-match `.zip` export on a background thread.
    pub fn export_match(&mut self, m: Arc<Match>, ctx: egui::Context) {
        if self.updater.install_in_progress() {
            return;
        }
        self.exports
            .start_export(m, self.data.clone(), self.logs.clone(), ctx);
    }
}

fn watching(files: usize) -> String {
    let s = if files == 1 { "" } else { "s" };
    format!("Watching · {files} log{s} read")
}

fn news_text(m: &Match, round: usize) -> String {
    let word = |o| match o {
        Outcome::Win => "WIN",
        Outcome::Loss => "LOSS",
        Outcome::Draw => "DRAW",
        Outcome::Unknown => "no result",
    };
    let (w, l) = round_counts(m);
    let (_, _, time) = date_parts(&m.rounds[round].date);
    let what = if !is_shuffle(m) {
        format!("{} {}", m.bracket, word(m.result))
    } else if m.complete {
        format!("Shuffle {} {w}–{l}", word(m.result))
    } else {
        let o = word(round_outcome(&m.rounds[round]));
        format!("Shuffle round {} {o}, {w}–{l} so far", round + 1)
    };
    format!("New result: {what} · {} · {time}", m.map)
}

/// A match's result: the lobby for a finished Shuffle, the first round's for a partial one.
pub fn outcome(m: &Match) -> Outcome {
    if !is_shuffle(m) || m.complete {
        return m.result;
    }
    match round_counts(m) {
        (w, l) if w > l => Outcome::Win,
        (w, l) if l > w => Outcome::Loss,
        (0, 0) => Outcome::Unknown,
        _ => Outcome::Draw,
    }
}

// Command-line selection is applied once data is present (used for screenshots).
impl App {
    pub(crate) fn apply_args(&mut self) {
        let Some(args) = self.pending_args.clone() else {
            return;
        };
        if self.report.matches.is_empty() {
            if let Some(p) = &args.page {
                self.page = page_named(p);
            }
            return;
        }
        if let Some(s) = &args.spec {
            let s = (s != "all").then(|| s.clone());
            self.filters.spec = s.clone();
            self.rec_spec = s;
        }
        if let Some(q) = &args.select {
            let q = q.to_lowercase();
            match self.report.matches.iter().position(|m| {
                format!("{} {} {} {}", m.date, m.map, m.bracket, m.id)
                    .to_lowercase()
                    .contains(&q)
            }) {
                Some(i) => self.open(i),
                None => return,
            }
        }
        if let Some(p) = &args.page {
            self.page = page_named(p);
        }
        if let Some(r) = args.round {
            self.round = r.saturating_sub(1);
        }
        self.tab = match args.tab.as_deref() {
            Some("deaths") => ReviewTab::Deaths,
            Some("cooldowns") => ReviewTab::Cooldowns,
            Some("events") => ReviewTab::Events,
            _ => ReviewTab::Mistakes,
        };
        if let Some(t) = args.trend_tab.as_deref() {
            self.trend_tab = match t {
                "matchups" => TrendTab::Matchups,
                "maps" => TrendTab::Maps,
                "charts" => TrendTab::Charts,
                _ => TrendTab::Repeats,
            };
        }
        if let Some(w) = args.window.as_deref() {
            self.rec_window = match w {
                "7d" | "7days" => engine::TimeWindow::Last7Days,
                _ => engine::TimeWindow::All,
            };
        }
        if let Some(n) = args.focus {
            let filter = self.mistake_filter();
            if let Some(r) = self.current().and_then(|m| m.rounds.get(self.round))
                && let Some(x) =
                    crate::model::mistakes_filtered(r, self.lobby, &filter).get(n.saturating_sub(1))
            {
                let x = x.clone();
                self.pick_finding(self.round, &x, 0.0);
            }
        }
        self.pending_args = None;
    }
}

fn page_named(name: &str) -> Page {
    match name {
        "review" => Page::Review,
        "trends" => Page::Trends,
        "settings" => Page::Settings,
        _ => Page::Matches,
    }
}
