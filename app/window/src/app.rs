//! App state: the four tabs, focused coordinators, and lifecycle.
#[cfg(test)]
use crate::replay_bridge::{LiveVideoState, ProcessLauncher, ResolvedBackend};
use crate::{
    Args,
    coordinators::{
        ExportCoordinator, LoggerState, NativePruneCompletion, RecorderCoordinator,
        RecordingStorageStats, ReplayCoordinator, ReplayPlayerConfig, RoundSliceKey,
        SourceAvailability, TimelineLoader, TimelineState, ViewCaches,
    },
    matches_view::{ROW_H, SHUFFLE_ROW_H},
    model,
    mpv_installer::{self, MpvInstallStatus},
    paths::{
        self, CalibrationStore, CalibrationVerdict, ImpactFilter, LogModes, RecordingAudioMode,
        RecordingModeFilter, RecordingPreset, ReplayPlayerKind, Settings,
    },
    recorder::{RecorderConfig, RecorderStatus},
    replay_bridge::{
        self, LaunchOutcome, LoopAction, LoopWindow, PlayMode, ReplayLaunchError, ReplaySpeed,
    },
    theme::install,
    updater::Updater,
    util::{
        bracket_name, date_parts, day_heading, is_shuffle, round_counts, round_outcome,
        short_label, unused_share,
    },
    worker::{self, Cmd, Msg, Worker},
};
use eframe::egui;
use engine::{
    Match, Outcome, Report, Round,
    local_replays::{
        MISTAKE_LOOP_POST_ROLL_SECS, MatchedReplay, MistakeTimeKind, MomentVideoRef,
        MomentVideoStatus, OutsideReason, ReplaySource, RoundReplayCoverage,
    },
};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, atomic::AtomicBool},
    time::Instant,
};

/// No click or key for this long means a new result may open by itself.
const BUSY_S: f64 = 20.0;

/// Last watched or inspected mistake anchor used by explicit "Mistake is here" calibration (`B4`, `F1`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WatchedVideoAnchor {
    pub match_id: String,
    pub round: usize,
    /// Round-relative timestamp (`0` for `RoundSpan` `cd.unused`, never `r.duration_ms`).
    pub round_at_ms: u32,
    pub video_path: PathBuf,
}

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

#[derive(PartialEq, Eq, Clone, Copy, Debug, Default)]
pub enum SettingsTab {
    #[default]
    Capture,
    Replays,
    Rules,
    Data,
}

impl SettingsTab {
    pub fn from_arg(name: &str) -> Self {
        match name {
            "replays" => Self::Replays,
            "rules" => Self::Rules,
            "data" => Self::Data,
            _ => Self::Capture,
        }
    }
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
    pub has_replay: bool,
    pub oldest_first: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct MatchesCacheKey {
    pub report_gen: u64,
    pub filter_gen: u64,
    pub replay_gen: u64,
    pub matches_len: usize,
    pub first_id: Option<String>,
    pub last_id: Option<String>,
    pub log_modes: LogModes,
    pub shelf: Shelf,
    pub spec: Option<String>,
    pub map: Option<String>,
    pub result: Option<Outcome>,
    pub mistakes_only: bool,
    pub has_replay: bool,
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
    pub replays_dir: Option<PathBuf>,
    pub(crate) replays_dir_cli_override: bool,
    pub recording_enabled: bool,
    pub recording_dir: Option<PathBuf>,
    pub(crate) legacy_recording_dir: Option<PathBuf>,
    pub(crate) recording_dir_cli_override: bool,
    pub recording_preset: RecordingPreset,
    pub recording_audio_mode: RecordingAudioMode,
    pub recording_max_duration_mins: u16,
    pub recording_storage_cap_gb: u32,
    pub recording_modes: RecordingModeFilter,
    pub pinned_replays: BTreeSet<String>,
    /// UI toggle for expanding Card 1 ("Built-In Recording") in Settings -> Local Replays while OFF.
    pub recording_card_expanded: bool,
    /// Draft text buffer for custom storage cap GB input in Settings -> Local Replays.
    pub recording_cap_custom_draft: String,
    pub replay_player: ReplayPlayerKind,
    pub replay_custom_exe: Option<String>,
    /// Raw un-trimmed text-edit buffer for Custom player executable path while editing (`F4`).
    pub replay_custom_exe_draft: String,
    pub replay_custom_args: String,
    pub replay_lead_in_secs: u8,
    pub replay_default_offset_ms: i32,
    pub replay_follow_video: bool,
    pub replay_loop_mistake: bool,
    pub replay_speed: ReplaySpeed,
    pub replay_offsets: BTreeMap<String, i32>,
    pub last_watched_anchor: Option<WatchedVideoAnchor>,
    pub(crate) last_observed_video_round: Option<(PathBuf, usize)>,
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
    pub(crate) replays: ReplayCoordinator,
    pub(crate) recorder: RecorderCoordinator,
    pub(crate) last_storage_replay_gen: u64,
    #[cfg(test)]
    pub(crate) recording_cap_bytes_override_for_test: Option<u64>,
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
    /// One-shot flag to open the Review `Sync ▾` popover on render (used by `--open-sync`).
    pub open_sync_popover: bool,
    /// Active category sub-tab inside Settings (`--page settings --tab replays` selects `Replays` on frame 1).
    pub settings_tab: SettingsTab,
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
    pub(crate) brand_icon: egui::TextureHandle,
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
        if args.shot.is_some() {
            // Avoid capturing egui Popup/Area fade-in transitions mid-opacity during `--shot`.
            cc.egui_ctx.global_style_mut(|s| s.animation_time = 0.0);
        }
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
        let replays_dir_cli_override = args.replays.is_some();
        let replays_dir = args
            .replays
            .clone()
            .or_else(|| settings.replays_dir.clone())
            .or_else(|| {
                if args.no_detect {
                    None
                } else {
                    paths::detect_warcraft_recorder_replays_dir()
                }
            });
        let recording_enabled = settings.recording_enabled;
        let recording_dir_cli_override = args.recording_dir.is_some();
        let recording_dir = resolve_native_recording_dir(
            args.recording_dir.clone(),
            settings.recording_dir.clone(),
            args.no_detect,
        );
        let legacy_recording_dir = resolve_legacy_native_recording_dir(
            args.recording_dir.as_deref(),
            settings.recording_dir.as_deref(),
            args.no_detect,
        );
        let recording_preset = settings.recording_preset;
        let recording_audio_mode = settings.recording_audio_mode;
        let recording_max_duration_mins =
            paths::clamp_recording_max_duration_mins(settings.recording_max_duration_mins);
        let recording_storage_cap_gb =
            paths::clamp_recording_storage_cap_gb(settings.recording_storage_cap_gb);
        let recording_modes = settings.recording_modes;
        let pinned_replays = settings.pinned_replays.clone();
        let replay_player = settings.replay_player;
        let replay_custom_exe = settings.replay_custom_exe.clone();
        let replay_custom_exe_draft = replay_custom_exe.clone().unwrap_or_default();
        let replay_custom_args = settings.replay_custom_args.clone();
        let replay_lead_in_secs = paths::clamp_replay_lead_in(settings.replay_lead_in_secs);
        let replay_default_offset_ms =
            paths::clamp_replay_offset_ms(settings.replay_default_offset_ms);
        let replay_follow_video = settings.replay_follow_video;
        let replay_loop_mistake = settings.replay_loop_mistake;
        let replay_speed = settings.replay_speed;
        let replay_offsets = settings.replay_offsets.clone();
        // P2-2: Move startup SQLite load off the UI thread; the worker sends Msg::InitialReport first.
        let worker = worker::spawn(
            cc.egui_ctx.clone(),
            &data,
            logs.clone(),
            args.shot.is_none(),
        );
        let timelines = TimelineLoader::spawn(cc.egui_ctx.clone());
        let mut replays = ReplayCoordinator::spawn(
            cc.egui_ctx.clone(),
            recording_dir.clone(),
            replays_dir.clone(),
            data.clone(),
            args.shot.is_none(),
            replay_player,
            replay_custom_exe.clone(),
        );
        if legacy_recording_dir.is_some() {
            replays.set_native_and_legacy_dirs(recording_dir.clone(), legacy_recording_dir.clone());
        }
        let initial_rec_cfg = RecorderConfig {
            enabled: recording_enabled,
            recording_dir: recording_dir.clone(),
            preset: recording_preset,
            audio_mode: recording_audio_mode,
            max_duration_mins: recording_max_duration_mins,
            modes: recording_modes,
        };
        let mut recorder = RecorderCoordinator::spawn(
            cc.egui_ctx.clone(),
            data.clone(),
            initial_rec_cfg,
            logs.clone(),
            u64::from(recording_storage_cap_gb) * 1024 * 1024 * 1024,
            !cfg!(test) && args.shot.is_none(),
        );
        if args.shot.is_some() && args.shot_rec {
            recorder.set_shot_rec_preview();
        }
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
        let brand_icon = cc.egui_ctx.load_texture(
            "nem_pvp_coach_brand_icon",
            egui::ColorImage::from_rgba_unmultiplied(
                [
                    crate::WINDOW_ICON_SIZE as usize,
                    crate::WINDOW_ICON_SIZE as usize,
                ],
                crate::WINDOW_ICON_RGBA,
            ),
            egui::TextureOptions::LINEAR,
        );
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
                has_replay: false,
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
            replays_dir,
            replays_dir_cli_override,
            recording_enabled,
            recording_dir,
            legacy_recording_dir,
            recording_dir_cli_override,
            recording_preset,
            recording_audio_mode,
            recording_max_duration_mins,
            recording_storage_cap_gb,
            recording_modes,
            pinned_replays,
            recording_card_expanded: recording_enabled,
            recording_cap_custom_draft: recording_storage_cap_gb.to_string(),
            replay_player,
            replay_custom_exe,
            replay_custom_exe_draft,
            replay_custom_args,
            replay_lead_in_secs,
            replay_default_offset_ms,
            replay_follow_video,
            replay_loop_mistake,
            replay_speed,
            replay_offsets,
            last_watched_anchor: None,
            last_observed_video_round: None,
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
            replays,
            recorder,
            last_storage_replay_gen: u64::MAX,
            #[cfg(test)]
            recording_cap_bytes_override_for_test: None,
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
            open_sync_popover: args.open_sync,
            settings_tab: if args.page.as_deref() == Some("settings") {
                args.tab
                    .as_deref()
                    .map(SettingsTab::from_arg)
                    .unwrap_or(SettingsTab::Capture)
            } else {
                SettingsTab::Capture
            },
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
            brand_icon,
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
            self.last_watched_anchor = None;
            self.tab = ReviewTab::Mistakes;
            self.scroll_list = true;
            self.clear_replay_loop_if_connected();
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
        self.set_round_manual(round);
        self.page = Page::Review;
    }

    /// Jump directly to a round reference (from an insight card or repeat mistake).
    pub fn open_ref(&mut self, r: &engine::RoundRef, tab: ReviewTab) {
        let Some(idx) = self.report.matches.iter().position(|m| m.id == r.match_id) else {
            return;
        };
        self.select(idx);
        self.set_round_manual(r.round);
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

    /// Change active round without emitting IPC commands (`R3`: called by passive `replay_follow_video`
    /// auto-follow so auto-follow emits zero IPC commands). Clears `last_watched_anchor`.
    pub fn set_round(&mut self, round: usize) {
        if self.round != round {
            self.round = round;
            self.focus = None;
            self.last_watched_anchor = None;
        }
    }

    /// Manual user-initiated round switch: updates round, clears `last_watched_anchor`, and clears
    /// any active `mpv` Mistake Loop Window (`F3`, `R3`).
    pub fn set_round_manual(&mut self, round: usize) {
        if self.round != round {
            self.set_round(round);
            self.clear_replay_loop_if_connected();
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
            && (!f.has_replay || self.replays.matched_for(&m.id).is_some())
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
            && k.replay_gen == self.replays.replay_gen()
            && k.matches_len == self.report.matches.len()
            && k.first_id.as_deref() == self.report.matches.first().map(|m| m.id.as_str())
            && k.last_id.as_deref() == self.report.matches.last().map(|m| m.id.as_str())
            && k.log_modes == self.logger.log_modes
            && k.shelf == self.filters.shelf
            && k.spec == self.filters.spec
            && k.map == self.filters.map
            && k.result == self.filters.result
            && k.mistakes_only == self.filters.mistakes_only
            && k.has_replay == self.filters.has_replay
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
            replay_gen: self.replays.replay_gen(),
            matches_len: self.report.matches.len(),
            first_id: self.report.matches.first().map(|m| m.id.clone()),
            last_id: self.report.matches.last().map(|m| m.id.clone()),
            log_modes: self.logger.log_modes,
            shelf: self.filters.shelf.clone(),
            spec: self.filters.spec.clone(),
            map: self.filters.map.clone(),
            result: self.filters.result,
            mistakes_only: self.filters.mistakes_only,
            has_replay: self.filters.has_replay,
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
                || (f.has_replay && self.replays.matched_for(&m.id).is_none())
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
            self.recorder.set_logs_dir(Some(logs.clone()));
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
        self.replays.request_rescan();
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
        if self.recorder_status().is_active()
            || matches!(
                self.recorder_status(),
                crate::recorder::RecorderStatus::Finalizing
            )
        {
            return Some("Recording active — finish match before installing.");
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
        self.recorder.shutdown();
        self.worker.shutdown();
        self.timelines.shutdown();
        self.replays.shutdown();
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
        self.replays = ReplayCoordinator::spawn(
            ctx.clone(),
            self.recording_dir.clone(),
            self.replays_dir.clone(),
            self.data.clone(),
            self.shot.is_none(),
            self.replay_player,
            self.replay_custom_exe.clone(),
        );
        self.recorder = RecorderCoordinator::spawn(
            ctx.clone(),
            self.data.clone(),
            self.current_recorder_config(),
            self.logs.clone(),
            self.recording_storage_cap_bytes(),
            !cfg!(test) && self.shot.is_none(),
        );
        self.updater.restart_check_worker();
    }

    /// Arms a 1-frame deferred in-place update install so `Installing…` visibly paints before the
    /// synchronous binary swap blocks the UI thread.
    pub fn request_install_update(&mut self, ctx: &egui::Context) -> bool {
        if self.install_block_reason().is_some() {
            return false;
        }
        if self.updater.arm_deferred_install() {
            ctx.request_repaint();
            true
        } else {
            false
        }
    }

    /// Executes a previously armed deferred install after `Installing…` has painted one frame.
    pub fn run_deferred_install(&mut self, ctx: &egui::Context) -> bool {
        let config = self.self_update_config();
        let platform = crate::self_update::TargetPlatform::current();
        let pid = std::process::id();
        let cwd = std::env::current_dir().ok();
        self.run_deferred_install_with(ctx, |_app, staged| {
            let files = crate::self_update::RealFileOps;
            let extractor = crate::self_update::RealExtractor;
            let launcher = crate::updater::DesktopLauncher;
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

    pub(crate) fn run_deferred_install_with<F>(&mut self, ctx: &egui::Context, apply_fn: F) -> bool
    where
        F: FnOnce(
            &Self,
            &crate::self_update::StagedUpdate,
        ) -> Result<(), crate::self_update::SelfUpdateError>,
    {
        let Some((info, staged)) = self.updater.take_deferred_install() else {
            return false;
        };
        self.execute_staged_install(ctx, info, staged, apply_fn)
    }

    #[cfg(test)]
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
        self.execute_staged_install(ctx, info, staged, apply_fn)
    }

    fn execute_staged_install<F>(
        &mut self,
        ctx: &egui::Context,
        info: crate::updater::ReleaseInfo,
        staged: crate::self_update::StagedUpdate,
        apply_fn: F,
    ) -> bool
    where
        F: FnOnce(
            &Self,
            &crate::self_update::StagedUpdate,
        ) -> Result<(), crate::self_update::SelfUpdateError>,
    {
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
        let current_match = self.current().cloned();
        let offsets = &self.replay_offsets;
        let default_offset = self.replay_default_offset_ms;
        let matched_source_is_native = current_match
            .as_ref()
            .and_then(|m| self.replays.matched_for(&m.id))
            .is_some_and(|mr| mr.replay.source == ReplaySource::NemPvPCoach);
        let queued_launch = self.replays.poll(
            &self.report.matches,
            self.caches.report_gen(),
            current_match.as_ref(),
            |stem| {
                let key = paths::normalize_replay_stem_key(stem);
                if let Some(&ms) = offsets.get(&key) {
                    return paths::clamp_replay_offset_ms(ms);
                }
                if matched_source_is_native {
                    0
                } else {
                    paths::clamp_replay_offset_ms(default_offset)
                }
            },
        );
        if let Some(res) = queued_launch {
            self.handle_replay_launch_result(res.map(Some), now);
        }
        if self.replays.replay_gen() != self.last_storage_replay_gen {
            self.refresh_cached_storage_stats();
        }
        for completion in self.replays.drain_prune_completions() {
            self.apply_prune_completion(completion, now);
        }
        let rec_out = self.recorder.poll();
        if let Some(info) = rec_out.mpv_just_installed {
            self.replays.refresh_player_after_install();
            self.toast = Some(Toast::info(
                format!("Installed mpv {} for live sync.", info.tag),
                now,
            ));
        }
        for warn in rec_out.warnings {
            self.toast = Some(Toast::export_warning(warn, now));
        }
        for err in rec_out.errors {
            self.toast = Some(Toast::export_warning(err, now));
        }
        for (_video_path, _sidecar_path, truncated_by_safety_cap, _duration_s) in
            rec_out.finished_recordings
        {
            self.replays.request_rescan();
            self.run_native_prune(now, truncated_by_safety_cap, false);
        }
        if self.replays.live_video_state().is_none_or(|s| !s.connected) {
            self.last_observed_video_round = None;
            self.last_watched_anchor = None;
        }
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

    // ---------------------------------------------------------------- local replays

    pub fn choose_replays_folder(&mut self) {
        if self.updater.install_in_progress() {
            return;
        }
        if let Some(p) = rfd::FileDialog::new()
            .set_title("Choose your WarcraftRecorder recordings folder")
            .pick_folder()
        {
            self.set_replays_folder(Some(p));
        }
    }

    pub fn set_replays_folder(&mut self, dir: Option<PathBuf>) {
        self.replays_dir = dir.clone();
        self.replays_dir_cli_override = false;
        let saved = dir.clone();
        let _ = self.update_settings(|s| {
            s.replays_dir = saved;
        });
        self.replays.set_dir(dir);
    }

    pub fn auto_detect_replays_folder(&mut self, now: f64) {
        match paths::detect_warcraft_recorder_replays_dir() {
            Some(dir) => {
                self.set_replays_folder(Some(dir));
                self.toast = Some(Toast::info("Detected WarcraftRecorder replay folder.", now));
            }
            None => {
                self.toast = Some(Toast::export_warning(
                    "Could not auto-detect a WarcraftRecorder replay folder.",
                    now,
                ));
            }
        }
    }

    pub fn clear_replays_folder(&mut self) {
        self.set_replays_folder(None);
    }

    pub fn rescan_replays(&mut self) {
        self.replays.request_rescan();
    }

    pub fn set_replay_player(&mut self, kind: ReplayPlayerKind) {
        if self.replay_player == kind {
            return;
        }
        self.replay_player = kind;
        self.replays
            .request_resolve_player(kind, self.replay_custom_exe.clone());
        let _ = self.update_settings(|s| {
            s.replay_player = kind;
        });
    }

    /// Update the raw un-trimmed Custom executable text buffer while typing (`F4`).
    /// Trims and persists only on focus loss (`commit_replay_custom_exe`) so spaces can be typed.
    pub fn set_replay_custom_exe_draft(&mut self, draft: String) {
        if self.replay_custom_exe_draft == draft {
            return;
        }
        self.replay_custom_exe_draft = draft.clone();
        self.replays
            .request_resolve_player(self.replay_player, Some(draft));
    }

    /// Trim and persist the Custom executable draft (called on text-edit focus loss).
    pub fn commit_replay_custom_exe(&mut self) {
        let draft = self.replay_custom_exe_draft.clone();
        self.set_replay_custom_exe(Some(draft));
    }

    pub fn set_replay_custom_exe(&mut self, exe: Option<String>) {
        let normalized = exe.and_then(|s| {
            let t = s.trim();
            (!t.is_empty()).then(|| t.to_string())
        });
        self.replay_custom_exe_draft = normalized.clone().unwrap_or_default();
        if self.replay_custom_exe == normalized {
            self.replays
                .request_resolve_player(self.replay_player, self.replay_custom_exe.clone());
            return;
        }
        self.replay_custom_exe = normalized.clone();
        self.replays
            .request_resolve_player(self.replay_player, self.replay_custom_exe.clone());
        let _ = self.update_settings(|s| {
            s.replay_custom_exe = normalized;
        });
    }

    pub fn set_replay_custom_args(&mut self, args: String) {
        if self.replay_custom_args == args {
            return;
        }
        self.replay_custom_args = args.clone();
        let _ = self.update_settings(|s| {
            s.replay_custom_args = args;
        });
    }

    pub fn set_replay_lead_in(&mut self, secs: u8) {
        let clamped = paths::clamp_replay_lead_in(secs);
        if self.replay_lead_in_secs == clamped {
            return;
        }
        self.replay_lead_in_secs = clamped;
        let _ = self.update_settings(|s| {
            s.replay_lead_in_secs = clamped;
        });
    }

    pub fn set_replay_default_offset_ms(&mut self, ms: i32) {
        let clamped = paths::clamp_replay_offset_ms(ms);
        if self.replay_default_offset_ms == clamped {
            return;
        }
        self.replay_default_offset_ms = clamped;
        let _ = self.update_settings(|s| {
            s.replay_default_offset_ms = clamped;
        });
    }

    pub fn set_replay_follow_video(&mut self, follow: bool) {
        if self.replay_follow_video == follow {
            return;
        }
        self.replay_follow_video = follow;
        let _ = self.update_settings(|s| {
            s.replay_follow_video = follow;
        });
    }

    /// Resolve the effective sync offset (ms) for a replay stem (`C4`: preserves signature and
    /// resolves `ReplaySource` internally so native recordings default strictly to `0 ms`).
    pub fn replay_offset_for_stem(&self, stem_key: &str) -> i32 {
        let key = paths::normalize_replay_stem_key(stem_key);
        if let Some(&ms) = self.replay_offsets.get(&key) {
            return paths::clamp_replay_offset_ms(ms);
        }
        match self.replays.source_for_stem(&key) {
            Some(ReplaySource::NemPvPCoach) => 0,
            _ => paths::clamp_replay_offset_ms(self.replay_default_offset_ms),
        }
    }

    /// Persist a per-replay sync offset with provenance-aware default removal (`F2`).
    pub fn set_replay_offset_for_source(
        &mut self,
        stem: &str,
        source: ReplaySource,
        offset_ms: i32,
    ) {
        let clamped = paths::clamp_replay_offset_ms(offset_ms);
        if let Ok(updated) = self.update_settings(|s| {
            s.set_replay_offset_for_source(stem, source, clamped);
        }) {
            self.replay_offsets = updated.replay_offsets;
        } else {
            let mut tmp = Settings {
                replay_default_offset_ms: self.replay_default_offset_ms,
                replay_offsets: self.replay_offsets.clone(),
                ..Settings::default()
            };
            tmp.set_replay_offset_for_source(stem, source, clamped);
            self.replay_offsets = tmp.replay_offsets;
        }
    }

    // ---------------------------------------------------------------- built-in recording & mpv

    fn current_recorder_config(&self) -> RecorderConfig {
        RecorderConfig {
            enabled: self.recording_enabled,
            recording_dir: self.recording_dir.clone(),
            preset: self.recording_preset,
            audio_mode: self.recording_audio_mode,
            max_duration_mins: self.recording_max_duration_mins,
            modes: self.recording_modes,
        }
    }

    fn recording_storage_cap_bytes(&self) -> u64 {
        #[cfg(test)]
        if let Some(bytes) = self.recording_cap_bytes_override_for_test {
            return bytes;
        }
        u64::from(self.recording_storage_cap_gb) * 1024 * 1024 * 1024
    }

    fn refresh_cached_storage_stats(&mut self) {
        let stats = self
            .replays
            .compute_native_storage_stats(self.recording_storage_cap_bytes(), &self.pinned_replays);
        self.recorder.set_storage_stats(stats);
        self.last_storage_replay_gen = self.replays.replay_gen();
    }

    /// Enqueue native FIFO storage-cap pruning on the background `"replays"` worker (`F4`).
    /// Never performs synchronous filesystem pruning on the UI thread.
    fn run_native_prune(
        &mut self,
        now: f64,
        truncated_by_safety_cap: bool,
        announce_if_clean: bool,
    ) {
        let cap_bytes = self.recording_storage_cap_bytes();
        let mut prune_dirs: Vec<PathBuf> = Vec::with_capacity(2);
        if let Some(dir) = self.recording_dir.clone() {
            prune_dirs.push(dir);
        }
        if let Some(legacy) = self.legacy_recording_dir.clone() {
            prune_dirs.push(legacy);
        }
        if prune_dirs.is_empty() {
            self.recorder.set_storage_stats(RecordingStorageStats {
                cap_bytes,
                ..RecordingStorageStats::default()
            });
            if announce_if_clean {
                self.toast = Some(Toast::info("No built-in recording folder configured.", now));
            }
            return;
        }
        let active_video = self.replays.active_video_path().map(PathBuf::from);
        self.replays.request_prune_native(
            prune_dirs,
            cap_bytes,
            self.pinned_replays.clone(),
            active_video,
            truncated_by_safety_cap,
            announce_if_clean,
        );
    }

    /// Apply an asynchronous native prune outcome drained from the `"replays"` worker (`F4`).
    fn apply_prune_completion(&mut self, completion: NativePruneCompletion, now: f64) {
        let outcome = match completion.result {
            Ok(o) => o,
            Err(e) => {
                self.toast = Some(Toast::export_warning(
                    format!("Could not prune native recordings: {e}"),
                    now,
                ));
                return;
            }
        };

        let mut stats = self
            .replays
            .compute_native_storage_stats(completion.cap_bytes, &self.pinned_replays);
        stats.total_bytes = outcome.bytes_after;
        stats.pinned_bytes = outcome.pinned_bytes;
        stats.unpinned_bytes = outcome.unpinned_bytes;
        stats.cap_bytes = completion.cap_bytes;
        stats.cap_exceeded_by_pinned = outcome.cap_exceeded_by_pinned;
        self.recorder.set_storage_stats(stats);

        if outcome.deleted_count > 0 {
            self.replays.request_rescan();
        }

        if completion.truncated_by_safety_cap {
            self.toast = Some(Toast::export_warning(
                format!(
                    "Recording stopped at {} min safety cap.",
                    self.recording_max_duration_mins
                ),
                now,
            ));
        } else if outcome.cap_exceeded_by_pinned {
            self.toast = Some(Toast::export_warning(
                "Storage cap exceeded by pinned or active recordings. Unpin older matches or raise the cap.",
                now,
            ));
        } else if outcome.deleted_count > 0 {
            let word = if outcome.deleted_count == 1 {
                "recording"
            } else {
                "recordings"
            };
            self.toast = Some(Toast::info(
                format!(
                    "Cleaned up {} older {word} to stay under the {} GB cap.",
                    outcome.deleted_count, self.recording_storage_cap_gb
                ),
                now,
            ));
        } else if completion.announce_if_clean {
            self.toast = Some(Toast::info(
                format!(
                    "Storage is within your {} GB cap; nothing pruned.",
                    self.recording_storage_cap_gb
                ),
                now,
            ));
        }
    }

    pub fn set_recording_enabled(&mut self, enabled: bool) {
        if self.recording_enabled == enabled {
            return;
        }
        self.recording_enabled = enabled;
        if enabled {
            self.recording_card_expanded = true;
        }
        let _ = self.update_settings(|s| {
            s.recording_enabled = enabled;
        });
        let cfg = self.current_recorder_config();
        self.recorder.update_config(cfg);
    }

    pub fn choose_recording_dir(&mut self) {
        if self.updater.install_in_progress() {
            return;
        }
        if let Some(p) = rfd::FileDialog::new()
            .set_title("Choose folder for built-in recordings")
            .pick_folder()
        {
            self.set_recording_dir(Some(p));
        }
    }

    pub fn set_recording_dir(&mut self, dir: Option<PathBuf>) {
        self.recording_dir_cli_override = false;
        let saved = dir.clone();
        let _ = self.update_settings(|s| {
            s.recording_dir = saved;
        });
        let legacy = resolve_legacy_native_recording_dir(None, dir.as_deref(), false);
        let effective = resolve_native_recording_dir(None, dir, false);
        self.recording_dir = effective.clone();
        self.legacy_recording_dir = legacy.clone();
        self.replays.set_native_and_legacy_dirs(effective, legacy);
        let cfg = self.current_recorder_config();
        self.recorder.update_config(cfg);
        self.refresh_cached_storage_stats();
    }

    pub fn set_recording_preset(&mut self, preset: RecordingPreset) {
        if self.recording_preset == preset {
            return;
        }
        self.recording_preset = preset;
        let _ = self.update_settings(|s| {
            s.recording_preset = preset;
        });
        let cfg = self.current_recorder_config();
        self.recorder.update_config(cfg);
    }

    pub fn set_recording_audio_mode(&mut self, mode: RecordingAudioMode) {
        if self.recording_audio_mode == mode {
            return;
        }
        self.recording_audio_mode = mode;
        let _ = self.update_settings(|s| {
            s.recording_audio_mode = mode;
        });
        let cfg = self.current_recorder_config();
        self.recorder.update_config(cfg);
    }

    pub fn set_recording_max_duration_mins(&mut self, mins: u16) {
        let clamped = paths::clamp_recording_max_duration_mins(mins);
        if self.recording_max_duration_mins == clamped {
            return;
        }
        self.recording_max_duration_mins = clamped;
        let _ = self.update_settings(|s| {
            s.recording_max_duration_mins = clamped;
        });
        let cfg = self.current_recorder_config();
        self.recorder.update_config(cfg);
    }

    pub fn set_recording_storage_cap_gb(&mut self, gb: u32) {
        let clamped = paths::clamp_recording_storage_cap_gb(gb);
        self.recording_cap_custom_draft = clamped.to_string();
        if self.recording_storage_cap_gb == clamped {
            return;
        }
        self.recording_storage_cap_gb = clamped;
        let _ = self.update_settings(|s| {
            s.recording_storage_cap_gb = clamped;
        });
        self.refresh_cached_storage_stats();
    }

    pub fn set_recording_modes(&mut self, modes: RecordingModeFilter) {
        if self.recording_modes == modes {
            return;
        }
        self.recording_modes = modes;
        let _ = self.update_settings(|s| {
            s.recording_modes = modes;
        });
        let cfg = self.current_recorder_config();
        self.recorder.update_config(cfg);
    }

    pub fn prune_recordings_now(&mut self, now: f64) {
        self.run_native_prune(now, false, true);
    }

    pub fn start_mpv_install(&mut self) {
        self.recorder.start_mpv_install();
    }

    pub fn cancel_mpv_install(&mut self) {
        self.recorder.cancel_mpv_install();
    }

    pub fn retry_mpv_install(&mut self) {
        self.recorder.retry_mpv_install();
    }

    pub fn uninstall_managed_mpv(&mut self, now: f64) {
        // Stop any active mpv IPC session before deleting `<data_dir>\players\mpv\`.
        self.replays.stop_mpv_session();
        self.last_observed_video_round = None;
        self.last_watched_anchor = None;
        match mpv_installer::uninstall_managed_mpv(&self.data) {
            Ok(()) => {
                self.recorder.mark_mpv_uninstalled();
                self.replays.refresh_player_after_install();
                self.toast = Some(Toast::info("Uninstalled managed mpv player.", now));
            }
            Err(e) => {
                self.toast = Some(Toast::export_warning(
                    format!("Could not uninstall managed mpv: {e}"),
                    now,
                ));
            }
        }
    }

    /// Toggle Keep/Pin on a native `Nem-PvP-Coach` recording without modifying `starred`.
    /// Updates both `settings.pinned_replays` and the native sidecar JSON atomically.
    /// Emits a calm non-error notice without disk writes if invoked on a WarcraftRecorder match.
    pub fn toggle_pin_replay(&mut self, match_id: &str, now: f64) {
        let Some(mr) = self.replays.matched_for(match_id).cloned() else {
            return;
        };
        if mr.replay.source != ReplaySource::NemPvPCoach {
            self.toast = Some(Toast::info(
                "WarcraftRecorder files are read-only and never auto-pruned.",
                now,
            ));
            return;
        }
        let stem = mr.replay.stem_key.clone();
        let next_pinned = !self.is_replay_pinned(match_id);
        if let Err(e) =
            engine::local_replays::set_native_sidecar_pinned(&mr.replay.sidecar_path, next_pinned)
        {
            self.toast = Some(Toast::export_warning(
                format!("Could not update recording pin state: {e}"),
                now,
            ));
            return;
        }
        if next_pinned {
            self.pinned_replays.insert(stem.clone());
        } else {
            self.pinned_replays.remove(&stem);
        }
        let pins = self.pinned_replays.clone();
        let _ = self.update_settings(|s| {
            s.pinned_replays = pins;
        });
        self.replays.request_rescan();
        self.refresh_cached_storage_stats();
        self.toast = Some(Toast::info(
            if next_pinned {
                "Pinned recording — protected from automatic cleanup."
            } else {
                "Unpinned recording."
            },
            now,
        ));
    }

    pub fn recorder_status(&self) -> &RecorderStatus {
        self.recorder.status()
    }

    pub fn recording_storage_stats(&self) -> &RecordingStorageStats {
        self.recorder.storage_stats()
    }

    pub fn mpv_installer_status(&self) -> &MpvInstallStatus {
        self.recorder.mpv_status()
    }

    pub fn is_replay_pinned(&self, match_id: &str) -> bool {
        let Some(mr) = self.replays.matched_for(match_id) else {
            return false;
        };
        if mr.replay.source != ReplaySource::NemPvPCoach {
            return false;
        }
        mr.replay.pinned || self.pinned_replays.contains(&mr.replay.stem_key)
    }

    #[cfg(test)]
    pub fn set_recorder_status_for_test(&mut self, status: RecorderStatus) {
        self.recorder.set_status_for_test(status);
    }

    #[cfg(test)]
    pub fn set_recording_storage_stats_for_test(&mut self, stats: RecordingStorageStats) {
        self.recorder.set_storage_stats_for_test(stats);
    }

    #[cfg(test)]
    pub fn set_mpv_installer_status_for_test(&mut self, status: MpvInstallStatus) {
        self.recorder.set_mpv_status_for_test(status);
    }

    pub fn current_matched_replay(&self) -> Option<&MatchedReplay> {
        let m = self.current()?;
        self.replays.matched_for(&m.id)
    }

    /// Unified Review active moment & mistake selection (`S10`, `F2b`, `G11`).
    /// Built directly on `model::resolve_anchored_selection` and `Mistake::time_kind()`,
    /// honoring `self.focus`, `self.review_impact_filter` (`CriticalHigh`), and `self.show_dismissed`.
    pub fn active_review_selection(
        &mut self,
        r: &Round,
    ) -> (u32, Option<crate::model::Mistake>, MistakeTimeKind) {
        let all_unmuted = self.cached_mistakes_with_dismissed(r);
        let visible_feed: Vec<crate::model::Mistake> = all_unmuted
            .iter()
            .filter(|m| {
                (self.show_dismissed || !m.dismissed)
                    && (self.review_impact_filter == ImpactFilter::All
                        || m.impact != crate::model::Impact::Opportunity)
            })
            .cloned()
            .collect();
        let active_for_stage: Vec<crate::model::Mistake> = all_unmuted
            .iter()
            .filter(|m| {
                !m.dismissed
                    && (self.review_impact_filter == ImpactFilter::All
                        || m.impact != crate::model::Impact::Opportunity)
            })
            .cloned()
            .collect();
        let default_list = if !visible_feed.is_empty() {
            &visible_feed
        } else {
            &active_for_stage
        };

        let at_ms = crate::review_view::moment(self, r, default_list);
        let focus_for_round = self.focus.as_ref().filter(|f| f.round == self.round);
        let pick = focus_for_round.and_then(|f| f.pick.as_deref());
        let pick_identity = focus_for_round.and_then(|f| f.pick_identity.as_ref());

        let mut selected = crate::model::resolve_anchored_selection(
            &all_unmuted,
            &visible_feed,
            pick,
            pick_identity,
            at_ms,
        )
        .cloned();
        if pick.is_none()
            && pick_identity.is_none()
            && self.review_impact_filter == ImpactFilter::CriticalHigh
            && selected
                .as_ref()
                .is_some_and(|m| m.impact == crate::model::Impact::Opportunity)
        {
            selected = None;
        }
        let time_kind = selected.as_ref().map_or(
            MistakeTimeKind::PointInTime,
            crate::model::Mistake::time_kind,
        );
        (at_ms, selected, time_kind)
    }

    /// Resolve a `MomentVideoRef` for `(at_ms, time_kind, apply_lead_in)` on the active match & round.
    pub fn resolve_current_moment_video(
        &self,
        at_ms: u32,
        time_kind: MistakeTimeKind,
        apply_lead_in: bool,
    ) -> Option<(String, usize, PathBuf, MomentVideoRef)> {
        let m = self.current()?;
        let mr = self.replays.matched_for(&m.id)?;
        let ri = self.round.min(m.rounds.len().saturating_sub(1));
        let coverage =
            mr.round_coverage
                .get(ri)
                .copied()
                .unwrap_or(RoundReplayCoverage::OutsideRecording(
                    OutsideReason::AfterRecording,
                ));
        let offset_ms = self.replay_offset_for_stem(&mr.replay.stem_key);
        let video_ref = engine::local_replays::resolve_moment_video(
            &mr.replay,
            coverage,
            at_ms,
            offset_ms,
            self.replay_lead_in_secs,
            apply_lead_in,
            time_kind,
            MISTAKE_LOOP_POST_ROLL_SECS,
        );
        Some((m.id.clone(), ri, mr.replay.video_path.clone(), video_ref))
    }

    fn compute_loop_action(&self, video_ref: &MomentVideoRef, loop_eligible: bool) -> LoopAction {
        if self.replay_loop_mistake
            && loop_eligible
            && video_ref.exact_video_ms.is_some()
            && video_ref.time_kind != MistakeTimeKind::RoundSpan
            && video_ref.loop_end_ms > video_ref.watch_start_ms
        {
            LoopAction::Arm(LoopWindow {
                start_ms: video_ref.watch_start_ms,
                end_ms: video_ref.loop_end_ms,
            })
        } else {
            LoopAction::Clear
        }
    }

    fn clear_replay_loop_if_connected(&mut self) {
        if self.replays.is_mpv_connected() {
            let _ = self.replays.set_loop(LoopAction::Clear);
        }
    }

    fn active_selection_loop_action(&mut self) -> LoopAction {
        if !self.replay_loop_mistake {
            return LoopAction::Clear;
        }
        let Some(m) = self.current().cloned() else {
            return LoopAction::Clear;
        };
        let ri = self.round.min(m.rounds.len().saturating_sub(1));
        let Some(r) = m.rounds.get(ri) else {
            return LoopAction::Clear;
        };
        let (at_ms, selected, time_kind) = self.active_review_selection(r);
        let loop_eligible = selected.is_some()
            || self
                .focus
                .as_ref()
                .is_some_and(|f| f.round == ri && f.moment_identity.is_some());
        if let Some((_, _, _, video_ref)) =
            self.resolve_current_moment_video(at_ms, time_kind, true)
        {
            self.compute_loop_action(&video_ref, loop_eligible)
        } else {
            LoopAction::Clear
        }
    }

    /// Whether the active Review selection represents an eligible mistake, death, or timeline key moment
    /// (never a free-scrubbed non-mistake second or raw Event row).
    pub(crate) fn is_active_selection_loop_eligible(
        &self,
        ri: usize,
        selected: Option<&model::Mistake>,
    ) -> bool {
        selected.is_some()
            || self
                .focus
                .as_ref()
                .is_some_and(|f| f.round == ri && f.moment_identity.is_some())
    }

    /// Explicitly watch a mistake or moment (`PlayMode::Play`, launches any configured player).
    /// Emits a clear warning toast without silent clamping when out of recording bounds.
    /// `loop_eligible` is true ONLY for mistake, death, or timeline key-moment targets (F1):
    /// non-mistake targets (Event rows, free-scrubbed `V` presses) neither arm `ab-loop-a/b`
    /// nor write `last_watched_anchor`.
    pub fn watch_mistake_at(
        &mut self,
        at_ms: u32,
        time_kind: MistakeTimeKind,
        loop_eligible: bool,
        now: f64,
    ) {
        let Some((match_id, ri, video_path, video_ref)) =
            self.resolve_current_moment_video(at_ms, time_kind, true)
        else {
            return;
        };
        match video_ref.status {
            MomentVideoStatus::RoundOutside(_) => {
                self.toast = Some(Toast::export_warning(
                    "This round falls outside the local recording.",
                    now,
                ));
                self.clear_replay_loop_if_connected();
                return;
            }
            MomentVideoStatus::BeforeRecordingStart { .. } => {
                self.toast = Some(Toast::export_warning(
                    "This moment occurred before the local recording started.",
                    now,
                ));
                self.clear_replay_loop_if_connected();
                return;
            }
            MomentVideoStatus::AfterRecordingEnd { .. } => {
                self.toast = Some(Toast::export_warning(
                    "This moment occurred past the end of the local recording.",
                    now,
                ));
                self.clear_replay_loop_if_connected();
                return;
            }
            MomentVideoStatus::InRecording | MomentVideoStatus::ClampedToStart { .. } => {}
        }

        if loop_eligible {
            self.last_watched_anchor = Some(WatchedVideoAnchor {
                match_id,
                round: ri,
                round_at_ms: video_ref.round_at_ms,
                video_path: video_path.clone(),
            });
        }
        let loop_action = self.compute_loop_action(&video_ref, loop_eligible);
        let speed = Some(self.replay_speed);
        self.dispatch_replay_seek(
            &video_path,
            video_ref.watch_start_ms,
            PlayMode::Play,
            loop_action,
            speed,
            false,
            now,
        );
    }

    /// Watch the currently active Review moment (`V` hotkey, unified with Review UI via `active_review_selection`).
    pub fn watch_active_moment(&mut self, now: f64) {
        let Some(m) = self.current().cloned() else {
            return;
        };
        let ri = self.round.min(m.rounds.len().saturating_sub(1));
        let Some(r) = m.rounds.get(ri) else {
            return;
        };
        let (at_ms, selected, time_kind) = self.active_review_selection(r);
        let loop_eligible = self.is_active_selection_loop_eligible(ri, selected.as_ref());
        self.watch_mistake_at(at_ms, time_kind, loop_eligible, now);
    }

    /// Inspect-seek live `mpv` through `MomentVideoRef` with `PlayMode::Preserve` (`G9`).
    /// Used by card body click, Death link, Event row, Timeline marker, Key Moment chip, `[`/`]`,
    /// and ruler scrub (`loop_eligible = false` on free ruler scrub clears loop without overwriting `last_watched_anchor`).
    pub fn inspect_replay_at(
        &mut self,
        at_ms: u32,
        time_kind: MistakeTimeKind,
        apply_lead_in: bool,
        loop_eligible: bool,
        is_drag: bool,
        now: f64,
    ) {
        if !self.replays.is_mpv_connected() {
            return;
        }
        let Some((match_id, ri, video_path, video_ref)) =
            self.resolve_current_moment_video(at_ms, time_kind, apply_lead_in)
        else {
            return;
        };
        if video_ref.exact_video_ms.is_none() {
            if !is_drag {
                self.clear_replay_loop_if_connected();
            }
            return;
        }
        if loop_eligible {
            self.last_watched_anchor = Some(WatchedVideoAnchor {
                match_id,
                round: ri,
                round_at_ms: video_ref.round_at_ms,
                video_path: video_path.clone(),
            });
        }
        let loop_action = self.compute_loop_action(&video_ref, loop_eligible);
        self.dispatch_replay_seek(
            &video_path,
            video_ref.watch_start_ms,
            PlayMode::Preserve,
            loop_action,
            None,
            is_drag,
            now,
        );
    }

    /// Jump to Round Gate Open (`0:00`, `apply_lead_in = false`, `PlayMode::Play`, `LoopAction::Clear`).
    /// Deliberately does NOT write `last_watched_anchor` (`B4`, `F1`).
    pub fn jump_to_gate_open(&mut self, now: f64) {
        let Some((_, _, video_path, video_ref)) =
            self.resolve_current_moment_video(0, MistakeTimeKind::PointInTime, false)
        else {
            return;
        };
        if video_ref.exact_video_ms.is_none() {
            self.toast = Some(Toast::export_warning(
                "Gate open falls outside the local recording.",
                now,
            ));
            self.clear_replay_loop_if_connected();
            return;
        }
        let speed = Some(self.replay_speed);
        self.dispatch_replay_seek(
            &video_path,
            video_ref.watch_start_ms,
            PlayMode::Play,
            LoopAction::Clear,
            speed,
            false,
            now,
        );
    }

    #[cfg(test)]
    pub fn launch_or_seek_replay(&mut self, apply_lead_in: bool, is_drag: bool, now: f64) {
        let Some(m) = self.current().cloned() else {
            return;
        };
        let ri = self.round.min(m.rounds.len().saturating_sub(1));
        let Some(r) = m.rounds.get(ri) else {
            return;
        };
        let (at_ms, _selected, time_kind) = self.active_review_selection(r);
        let Some((_, _, video_path, video_ref)) =
            self.resolve_current_moment_video(at_ms, time_kind, apply_lead_in)
        else {
            return;
        };
        if video_ref.exact_video_ms.is_none() {
            return;
        }
        let loop_action = self.compute_loop_action(&video_ref, true);
        self.dispatch_replay_seek(
            &video_path,
            video_ref.watch_start_ms,
            PlayMode::Play,
            loop_action,
            Some(self.replay_speed),
            is_drag,
            now,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn dispatch_replay_seek(
        &mut self,
        video_path: &std::path::Path,
        target_ms: u64,
        play_mode: PlayMode,
        loop_action: LoopAction,
        speed: Option<ReplaySpeed>,
        is_drag: bool,
        now: f64,
    ) {
        let kind = self.replay_player;
        let custom_exe = self.replay_custom_exe.clone();
        let custom_args = self.replay_custom_args.clone();
        let res = self.replays.launch_or_seek_with_options(
            ReplayPlayerConfig {
                kind,
                custom_exe: custom_exe.as_deref(),
                custom_args: &custom_args,
            },
            video_path,
            target_ms,
            play_mode,
            loop_action,
            speed,
            is_drag,
            now,
        );
        self.handle_replay_launch_result(res, now);
    }

    fn handle_replay_launch_result(
        &mut self,
        res: Result<Option<LaunchOutcome>, ReplayLaunchError>,
        now: f64,
    ) {
        match res {
            Ok(Some(LaunchOutcome::OpenedWithoutSeek { target_ms })) => {
                let ts = replay_bridge::format_mm_ss(target_ms);
                self.toast = Some(Toast::info(
                    format!("Opened replay in OS default player. Jump to {ts}."),
                    now,
                ));
            }
            Ok(
                Some(LaunchOutcome::LaunchedWithSeek { .. })
                | Some(LaunchOutcome::LiveSeeked { .. })
                | None,
            ) => {}
            Err(ReplayLaunchError::MissingFile(p)) => {
                self.toast = Some(Toast::export_warning(
                    ReplayLaunchError::MissingFile(p).to_string(),
                    now,
                ));
                self.replays.request_rescan();
            }
            Err(err) => {
                self.toast = Some(Toast::export_warning(err.to_string(), now));
            }
        }
    }

    pub fn toggle_replay_pause(&mut self) -> bool {
        self.replays.toggle_pause()
    }

    /// Persist playback speed preset (`0.5x`, `0.75x`, `1x`) and forward to live `mpv` IPC (`B3`).
    pub fn set_replay_speed(&mut self, speed: ReplaySpeed, _now: f64) {
        self.replay_speed = speed;
        let _ = self.update_settings(|s| {
            s.replay_speed = speed;
        });
        if self.replays.is_mpv_connected() {
            let _ = self.replays.set_speed(speed);
        }
    }

    /// Toggle Mistake Loop Window (`L` hotkey / button), persisting setting and immediately
    /// arming or clearing the active mistake loop over `mpv` IPC (`B2`).
    pub fn toggle_replay_loop(&mut self, _now: f64) {
        let next = !self.replay_loop_mistake;
        self.replay_loop_mistake = next;
        let _ = self.update_settings(|s| {
            s.replay_loop_mistake = next;
        });
        if self.replays.is_mpv_connected() {
            let action = if next {
                self.active_selection_loop_action()
            } else {
                LoopAction::Clear
            };
            let _ = self.replays.set_loop(action);
        }
    }

    fn persist_replay_offset(&mut self, stem: &str, offset_ms: i32) {
        let source = self
            .replays
            .source_for_stem(stem)
            .unwrap_or(ReplaySource::WarcraftRecorder);
        self.set_replay_offset_for_source(stem, source, offset_ms);
    }

    fn reseek_active_after_offset_change(&mut self, now: f64) {
        if !self.replays.is_mpv_connected() {
            return;
        }
        let Some(m) = self.current().cloned() else {
            return;
        };
        let ri = self.round.min(m.rounds.len().saturating_sub(1));
        let Some(r) = m.rounds.get(ri) else {
            return;
        };
        let (at_ms, selected, time_kind) = self.active_review_selection(r);
        let loop_eligible = self.is_active_selection_loop_eligible(ri, selected.as_ref());
        self.inspect_replay_at(at_ms, time_kind, true, loop_eligible, false, now);
    }

    /// Nudge per-replay sync offset (supports standard `±500 ms` and fine `±100 ms` steps),
    /// persisting and re-seeking live `mpv` with `PlayMode::Preserve` + recomputed `LoopAction`.
    pub fn nudge_replay_offset(&mut self, delta_ms: i32, now: f64) {
        let Some(stem) = self
            .current_matched_replay()
            .map(|mr| mr.replay.stem_key.clone())
        else {
            return;
        };
        let current = self.replay_offset_for_stem(&stem);
        let next = paths::clamp_replay_offset_ms(current.saturating_add(delta_ms));
        self.persist_replay_offset(&stem, next);
        self.reseek_active_after_offset_change(now);
    }

    /// Reset per-replay sync offset override back to that source's default (`0 ms` for native
    /// `NemPvPCoach` recordings, `replay_default_offset_ms` for WarcraftRecorder) and re-seek live
    /// `mpv` with `PlayMode::Preserve` + recomputed `LoopAction`.
    pub fn reset_replay_offset(&mut self, now: f64) {
        let Some((stem, source)) = self
            .current_matched_replay()
            .map(|mr| (mr.replay.stem_key.clone(), mr.replay.source))
        else {
            return;
        };
        let default_ms = match source {
            ReplaySource::NemPvPCoach => 0,
            ReplaySource::WarcraftRecorder => {
                paths::clamp_replay_offset_ms(self.replay_default_offset_ms)
            }
        };
        self.set_replay_offset_for_source(&stem, source, default_ms);
        self.reseek_active_after_offset_change(now);
    }

    /// Validate shared preconditions for both explicit calibration methods (`F1`, `G7`, `R1`):
    /// (a) `mpv` IPC connected, (b) `live.video_path == matched.replay.video_path`,
    /// (c) active round is `RoundReplayCoverage::Covered`, and
    /// (d) `live.paused == true || live.updated_at.elapsed() <= 500 ms`.
    fn validate_calibration_context(
        &self,
        now: f64,
    ) -> Result<(String, usize, PathBuf, String, i64, u64), Toast> {
        let Some(m) = self.current() else {
            return Err(Toast::export_warning("No active match selected.", now));
        };
        let Some(mr) = self.replays.matched_for(&m.id) else {
            return Err(Toast::export_warning(
                "No matched local replay for this match.",
                now,
            ));
        };
        let Some(live) = self.replays.live_video_state().filter(|s| s.connected) else {
            return Err(Toast::export_warning(
                "Connect mpv to calibrate replay sync.",
                now,
            ));
        };
        if live.video_path != mr.replay.video_path {
            return Err(Toast::export_warning(
                "mpv is playing a different video than the active match.",
                now,
            ));
        }
        let ri = self.round.min(m.rounds.len().saturating_sub(1));
        let Some(RoundReplayCoverage::Covered { round_base_ms }) =
            mr.round_coverage.get(ri).copied()
        else {
            return Err(Toast::export_warning(
                "Active round falls outside the local recording.",
                now,
            ));
        };
        if !live.paused && live.updated_at.elapsed() > std::time::Duration::from_millis(500) {
            return Err(Toast::export_warning(
                "Pause video or wait a moment for live position before calibrating.",
                now,
            ));
        }
        Ok((
            m.id.clone(),
            ri,
            mr.replay.video_path.clone(),
            mr.replay.stem_key.clone(),
            round_base_ms,
            live.pos_ms,
        ))
    }

    fn apply_calibrated_offset(
        &mut self,
        stem: &str,
        round_base_ms: i64,
        live_pos_ms: u64,
        anchor_round_at_ms: u32,
        now: f64,
    ) -> bool {
        let raw_offset = (live_pos_ms as i64)
            .saturating_sub(round_base_ms)
            .saturating_sub(i64::from(anchor_round_at_ms));
        if raw_offset.abs() > i64::from(paths::MAX_REPLAY_OFFSET_MS) {
            self.toast = Some(Toast::export_warning(
                "Calibration rejected: live video is more than 30 s from this moment. Confirm you paused on the right round.",
                now,
            ));
            return false;
        }
        // R4 / AC 4: Round to nearest 50 ms using round-half-toward-+infinity (`div_euclid`).
        let rounded = ((raw_offset + 25).div_euclid(50)) * 50;
        let clamped = paths::clamp_replay_offset_ms(rounded as i32);
        self.persist_replay_offset(stem, clamped);
        let secs = f64::from(clamped) / 1_000.0;
        let sign = if clamped > 0 { "+" } else { "" };
        self.toast = Some(Toast::info(
            format!("Calibrated replay sync to {sign}{secs:.2} s"),
            now,
        ));
        true
    }

    /// Explicit **"Gate is here"** calibration: always anchors to Round `0:00` (`F1`, `G7`, `R4`).
    pub fn calibrate_replay_gate_open(&mut self, now: f64) -> bool {
        let (_match_id, _ri, _video_path, stem, round_base_ms, live_pos_ms) =
            match self.validate_calibration_context(now) {
                Ok(v) => v,
                Err(toast) => {
                    self.toast = Some(toast);
                    return false;
                }
            };
        if !self.apply_calibrated_offset(&stem, round_base_ms, live_pos_ms, 0, now) {
            return false;
        }
        let action = self.active_selection_loop_action();
        if self.replays.is_mpv_connected() {
            let _ = self.replays.set_loop(action);
        }
        true
    }

    /// Explicit **"Mistake is here"** calibration: anchors to matching `last_watched_anchor.round_at_ms`,
    /// else active selected mistake's `MomentVideoRef.round_at_ms` (`0` for `RoundSpan`, never `r.duration_ms`).
    /// Warns without saving when no mistake is watched or selected (`F1`, `G7`, `R4`).
    pub fn calibrate_replay_from_mistake(&mut self, now: f64) -> bool {
        let (match_id, ri, video_path, stem, round_base_ms, live_pos_ms) =
            match self.validate_calibration_context(now) {
                Ok(v) => v,
                Err(toast) => {
                    self.toast = Some(toast);
                    return false;
                }
            };

        let anchor_from_watched = self
            .last_watched_anchor
            .as_ref()
            .filter(|a| a.match_id == match_id && a.round == ri && a.video_path == video_path)
            .map(|a| a.round_at_ms);

        let (anchor_round_at_ms, anchor_time_kind) = if let Some(at_ms) = anchor_from_watched {
            let tk = self
                .current()
                .cloned()
                .and_then(|m| m.rounds.get(ri).cloned())
                .map(|r| self.active_review_selection(&r))
                .and_then(|(_, sel, tk)| {
                    sel.filter(|m| {
                        let ref_at = if tk == MistakeTimeKind::RoundSpan {
                            0
                        } else {
                            m.at_ms
                        };
                        ref_at == at_ms
                    })
                    .map(|_| tk)
                })
                .unwrap_or(MistakeTimeKind::PointInTime);
            (at_ms, tk)
        } else {
            let Some(m) = self.current().cloned() else {
                return false;
            };
            let Some(r) = m.rounds.get(ri) else {
                return false;
            };
            let (at_ms, selected, time_kind) = self.active_review_selection(r);
            if selected.is_none() {
                self.toast = Some(Toast::export_warning(
                    "Select or watch a mistake before using Mistake is here.",
                    now,
                ));
                return false;
            }
            let effective_at_ms = if time_kind == MistakeTimeKind::RoundSpan {
                0
            } else {
                at_ms
            };
            (effective_at_ms, time_kind)
        };

        if !self.apply_calibrated_offset(&stem, round_base_ms, live_pos_ms, anchor_round_at_ms, now)
        {
            return false;
        }
        if self.replays.is_mpv_connected() {
            let action = if let Some((_, _, _, video_ref)) =
                self.resolve_current_moment_video(anchor_round_at_ms, anchor_time_kind, true)
            {
                self.compute_loop_action(&video_ref, true)
            } else {
                LoopAction::Clear
            };
            let _ = self.replays.set_loop(action);
        }
        true
    }

    pub fn copy_replay_timestamp(&mut self, ctx: &egui::Context, target_ms: u64, now: f64) {
        let ts = replay_bridge::format_mm_ss(target_ms);
        ctx.copy_text(ts.clone());
        self.toast = Some(Toast::info(format!("Copied timestamp {ts}"), now));
    }

    #[cfg(test)]
    pub fn set_launcher_for_test(&mut self, launcher: Arc<dyn ProcessLauncher>) {
        self.replays.set_launcher_for_test(launcher);
    }

    #[cfg(test)]
    pub fn set_live_video_state_for_test(&mut self, state: Option<LiveVideoState>) {
        if state.as_ref().is_none_or(|s| !s.connected) {
            self.last_watched_anchor = None;
        }
        self.replays.set_live_video_state_for_test(state);
    }

    #[cfg(test)]
    pub fn set_resolved_backend_for_test(
        &mut self,
        backend: Option<Result<ResolvedBackend, ReplayLaunchError>>,
    ) {
        self.replays.set_resolved_backend_for_test(backend);
    }

    #[cfg(test)]
    pub fn recorded_ipc_commands_for_test(&self) -> &[String] {
        self.replays.recorded_ipc_commands_for_test()
    }
}

pub(crate) const DEFAULT_RECORDINGS_FOLDER_NAME: &str = "Nem-PvP-Coach";
pub(crate) const LEGACY_RECORDINGS_FOLDER_NAME: &str = "Nem PvP Coach";

fn resolve_native_recording_dir_with(
    cli_dir: Option<PathBuf>,
    settings_dir: Option<PathBuf>,
    no_detect: bool,
    videos_base: Option<&Path>,
) -> Option<PathBuf> {
    if let Some(d) = cli_dir {
        return Some(d);
    }
    if let Some(d) = settings_dir {
        return Some(d);
    }
    if no_detect {
        return None;
    }
    videos_base.map(|v| v.join(DEFAULT_RECORDINGS_FOLDER_NAME))
}

fn resolve_legacy_native_recording_dir_with(
    cli_dir: Option<&Path>,
    settings_dir: Option<&Path>,
    no_detect: bool,
    videos_base: Option<&Path>,
) -> Option<PathBuf> {
    if cli_dir.is_some() || settings_dir.is_some() || no_detect {
        return None;
    }
    let legacy = videos_base?.join(LEGACY_RECORDINGS_FOLDER_NAME);
    legacy.is_dir().then_some(legacy)
}

fn resolve_native_recording_dir(
    cli_dir: Option<PathBuf>,
    settings_dir: Option<PathBuf>,
    no_detect: bool,
) -> Option<PathBuf> {
    resolve_native_recording_dir_with(
        cli_dir,
        settings_dir,
        no_detect || cfg!(test),
        default_videos_base_dir().as_deref(),
    )
}

fn resolve_legacy_native_recording_dir(
    cli_dir: Option<&Path>,
    settings_dir: Option<&Path>,
    no_detect: bool,
) -> Option<PathBuf> {
    resolve_legacy_native_recording_dir_with(
        cli_dir,
        settings_dir,
        no_detect || cfg!(test),
        default_videos_base_dir().as_deref(),
    )
}

fn default_videos_base_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        crate::recorder_win::videos_folder()
            .or_else(|| std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join("Videos")))
    }
    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Movies"))
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Videos"))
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
                if p == "settings"
                    && let Some(t) = args.tab.as_deref()
                {
                    self.settings_tab = SettingsTab::from_arg(t);
                }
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
            if p == "settings"
                && let Some(t) = args.tab.as_deref()
            {
                self.settings_tab = SettingsTab::from_arg(t);
            }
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

#[cfg(test)]
mod replay_lifecycle_tests {
    use super::*;
    use crate::replay_bridge::MockProcessLauncher;

    #[test]
    fn cli_replays_override_does_not_overwrite_settings_and_missing_mp4_triggers_rescan() {
        let base = std::env::temp_dir().join(format!("mc-app-replay-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let data = base.join("data");
        let saved_dir = base.join("saved_replays");
        let cli_dir = base.join("cli_replays");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::create_dir_all(&saved_dir).unwrap();
        std::fs::create_dir_all(&cli_dir).unwrap();

        let init = Settings {
            replays_dir: Some(saved_dir.clone()),
            ..Settings::default()
        };
        init.save(&data).unwrap();

        let mp4 = cli_dir.join("2026-12-14_15-13-20_-_3v3.mp4");
        let json = cli_dir.join("2026-12-14_15-13-20_-_3v3.json");
        std::fs::write(&mp4, b"fake-mp4").unwrap();
        std::fs::write(
            &json,
            r#"{"category":"3v3","zoneID":1505,"start":1797290000000,"duration":123.0,"overrun":3}"#,
        )
        .unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let args = Args {
            data_dir: Some(data.clone()),
            replays: Some(cli_dir.clone()),
            no_detect: true,
            ..Default::default()
        };
        let mut app = App::new(&cc, args, data.clone(), Instant::now());
        assert_eq!(app.replays_dir.as_deref(), Some(cli_dir.as_path()));
        assert!(app.replays_dir_cli_override);
        // Confirm settings.json was NOT overwritten by --replays.
        let persisted = Settings::load(&data).unwrap();
        assert_eq!(persisted.replays_dir.as_deref(), Some(saved_dir.as_path()));

        // Seed a matching 3v3 match and exercise App test seams (N2).
        let launcher = Arc::new(MockProcessLauncher::new());
        app.set_launcher_for_test(launcher.clone());
        app.set_resolved_backend_for_test(Some(Ok(ResolvedBackend::Mpv(PathBuf::from("mpv.exe")))));
        app.report.matches = vec![Arc::new(Match {
            id: "m-3v3-app".into(),
            date: "12/14/2026 15:13:20.450-8".into(),
            bracket: engine::Bracket::Arena3v3,
            map: "Nagrand Arena".into(),
            duration_ms: 120_000,
            complete: true,
            rounds: vec![Round {
                id: "r1".into(),
                date: "12/14/2026 15:13:20.450-8".into(),
                bracket: engine::Bracket::Arena3v3,
                map_id: 1505,
                duration_ms: 120_000,
                ..Default::default()
            }],
            ..Default::default()
        })];
        app.caches.bump_report();
        app.sel = Some(0);
        app.set_focus(0, 30_000, 1.0);

        let start = Instant::now();
        while !app.replays.is_scan_idle() {
            app.poll(1.0);
            assert!(start.elapsed() < std::time::Duration::from_secs(5));
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        app.poll(1.0);
        assert!(app.current_matched_replay().is_some());

        // Delete the .mp4 mid-session and launch -> warning toast + rescan without panic.
        std::fs::remove_file(&mp4).unwrap();
        app.launch_or_seek_replay(true, false, 2.0);
        assert_eq!(app.toast.as_ref().map(|t| t.kind), Some(ToastKind::Warning));
        let start2 = Instant::now();
        while !app.replays.is_scan_idle() {
            app.poll(2.1);
            assert!(start2.elapsed() < std::time::Duration::from_secs(5));
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        app.poll(2.1);
        assert!(app.current_matched_replay().is_none());

        // Exercise App::set_live_video_state_for_test seam directly (N2).
        app.set_live_video_state_for_test(Some(LiveVideoState {
            video_path: mp4,
            pos_ms: 5_000,
            paused: false,
            connected: true,
            mapped_round: Some((0, 4_550)),
            updated_at: Instant::now(),
        }));
        assert!(app.replays.is_mpv_connected());
        assert!(app.toggle_replay_pause());
        assert_eq!(app.recorded_ipc_commands_for_test().len(), 1);
        app.set_live_video_state_for_test(None);

        app.release_background_workers();
        let _ = std::fs::remove_dir_all(&base);
    }

    fn test_app(data: PathBuf, replays: Option<PathBuf>) -> App {
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx);
        let args = Args {
            data_dir: Some(data.clone()),
            replays,
            no_detect: true,
            ..Default::default()
        };
        App::new(&cc, args, data, Instant::now())
    }

    #[test]
    fn t03_unified_active_review_selection_parity_under_critical_high_and_show_dismissed() {
        use engine::local_replays::MistakeTimeKind;

        let base = std::env::temp_dir().join(format!("mc-app-t03-sel-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let data = base.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let mut app = test_app(data.clone(), None);

        let owner_p = engine::Participant {
            side: engine::Side::Owner,
            slot: 1,
            spec: engine::Spec {
                id: 256,
                class: "Priest".into(),
                name: "Discipline".into(),
            },
        };
        let enemy_mage = engine::Participant {
            side: engine::Side::Enemy,
            slot: 1,
            spec: engine::Spec {
                id: 64,
                class: "Mage".into(),
                name: "Frost".into(),
            },
        };
        let r = engine::Round {
            id: "r-t03-sel".into(),
            date: "12/14/2026 15:13:20.450-8".into(),
            bracket: engine::Bracket::Arena3v3,
            map_id: 1505,
            duration_ms: 120_000,
            kicks: vec![
                engine::Kick {
                    at_ms: 10_000,
                    spell: "Counter Shot".into(),
                    target: enemy_mage.spec.clone(),
                    target_participant: Some(enemy_mage.clone()),
                    landed: false,
                    reason: "Late by 40 ms after Polymorph completed.".into(),
                    precognition: false,
                    outcome: Some(engine::KickOutcome::Late {
                        spell: "Polymorph".into(),
                        late_ms: 40,
                    }),
                },
                engine::Kick {
                    at_ms: 40_000,
                    spell: "Counter Shot".into(),
                    target: enemy_mage.spec.clone(),
                    target_participant: Some(enemy_mage),
                    landed: false,
                    reason: "Late by 40 ms after Polymorph completed.".into(),
                    precognition: true,
                    outcome: Some(engine::KickOutcome::Late {
                        spell: "Polymorph".into(),
                        late_ms: 40,
                    }),
                },
            ],
            death_findings: vec![engine::DeathFinding {
                rule: engine::DeathRule::D2,
                actor: owner_p.clone(),
                victim: owner_p,
                spell_id: 33206,
                spell: "Pain Suppression".into(),
                lethal_source: "Chaos Bolt".into(),
                distance_yd: None,
                finding: engine::Finding {
                    round: 1,
                    at_ms: 85_000,
                    fact: "Pain Suppression ready when you died.".into(),
                    tip: "Press Pain Suppression earlier.".into(),
                    confidence: "High".into(),
                    ..Default::default()
                },
            }],
            all_findings: vec![engine::Finding {
                round: 1,
                at_ms: 120_000,
                kind: Some(engine::FindingKind::UnusedCooldown {
                    spell_id: 19236,
                    spell: "Desperate Prayer".into(),
                    seconds: 120,
                }),
                fact: "Desperate Prayer was never used in 120 s.".into(),
                tip: "Use Desperate Prayer.".into(),
                confidence: "High".into(),
            }],
            ..Default::default()
        };

        // Dismiss the Critical death.d2 mistake so it is hidden when show_dismissed == false.
        app.calibration.entries.push(paths::CalibrationEntry {
            round_id: r.id.clone(),
            at_ms: 85_000,
            rule: "death.d2".into(),
            fact: "Pain Suppression ready when you died.".into(),
            verdict: paths::CalibrationVerdict::NotFair,
        });
        app.filter_gen = app.filter_gen.wrapping_add(1);
        app.report.matches = vec![Arc::new(engine::Match {
            id: "m-t03-sel".into(),
            date: r.date.clone(),
            bracket: engine::Bracket::Arena3v3,
            duration_ms: 120_000,
            rounds: vec![r.clone()],
            ..Default::default()
        })];
        app.caches.bump_report();
        app.sel = Some(0);
        app.round = 0;

        // 1. CriticalHigh + show_dismissed=false + focus=None -> selects High kick.miss at 40_000.
        app.review_impact_filter = ImpactFilter::CriticalHigh;
        app.show_dismissed = false;
        app.focus = None;
        let (at1, sel1, kind1) = app.active_review_selection(&r);
        assert_eq!(at1, 40_000);
        assert_eq!(
            sel1.as_ref().and_then(|m| m.rule.as_deref()),
            Some("kick.miss")
        );
        assert_eq!(kind1, MistakeTimeKind::PointInTime);

        // 2. CriticalHigh + show_dismissed=true + focus=None -> selects dismissed Critical death.d2 at 85_000.
        app.show_dismissed = true;
        let (at2, sel2, kind2) = app.active_review_selection(&r);
        assert_eq!(at2, 85_000);
        assert_eq!(
            sel2.as_ref().and_then(|m| m.rule.as_deref()),
            Some("death.d2")
        );
        assert_eq!(kind2, MistakeTimeKind::DeathWindow);

        // 3. Round with ONLY an Opportunity cd.unused under CriticalHigh + focus=None -> no hidden mistake leaked.
        let r_opp_only = engine::Round {
            id: "r-t03-opp".into(),
            duration_ms: 120_000,
            all_findings: r.all_findings.clone(),
            ..Default::default()
        };
        app.show_dismissed = false;
        app.review_impact_filter = ImpactFilter::CriticalHigh;
        let (at3, sel3, kind3) = app.active_review_selection(&r_opp_only);
        assert_eq!(at3, 120_000);
        assert!(sel3.is_none());
        assert_eq!(kind3, MistakeTimeKind::PointInTime);

        // 4. Under ImpactFilter::All, cd.unused resolves to RoundSpan.
        app.review_impact_filter = ImpactFilter::All;
        let (at4, sel4, kind4) = app.active_review_selection(&r_opp_only);
        assert_eq!(at4, 120_000);
        assert_eq!(
            sel4.as_ref().and_then(|m| m.rule.as_deref()),
            Some("cd.unused")
        );
        assert_eq!(kind4, MistakeTimeKind::RoundSpan);

        app.release_background_workers();
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn t03_calibration_preconditions_anchors_freshness_out_of_range_and_r4_rounding() {
        use crate::replay_bridge::{MockProcessLauncher, stale_instant};
        use engine::local_replays::MistakeTimeKind;

        let base = std::env::temp_dir().join(format!("mc-app-t03-cal-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let data = base.join("data");
        let replays_dir = base.join("replays");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::create_dir_all(&replays_dir).unwrap();

        let mp4 = replays_dir.join("2026-12-14_15-13-20_-_3v3.mp4");
        let json = replays_dir.join("2026-12-14_15-13-20_-_3v3.json");
        std::fs::write(&mp4, b"fake-mp4").unwrap();
        // start = 1797290000000; R1 start = 12/14/2026 15:13:20.450-8 -> round_base_ms = 450
        // R2 start = +200_000 ms -> OutsideRecording(AfterRecording)
        std::fs::write(
            &json,
            r#"{"category":"3v3","zoneID":1505,"start":1797290000000,"duration":123.0,"overrun":3}"#,
        )
        .unwrap();

        let mut app = test_app(data.clone(), None);
        let launcher = Arc::new(MockProcessLauncher::new());
        app.set_launcher_for_test(launcher);
        app.set_resolved_backend_for_test(Some(Ok(ResolvedBackend::Mpv(PathBuf::from(
            "mock-mpv.exe",
        )))));
        app.set_replays_folder(Some(replays_dir));

        let r1 = engine::Round {
            id: "r1-cal".into(),
            date: "12/14/2026 15:13:20.450-8".into(),
            bracket: engine::Bracket::Arena3v3,
            map_id: 1505,
            duration_ms: 120_000,
            all_findings: vec![engine::Finding {
                round: 1,
                at_ms: 120_000,
                kind: Some(engine::FindingKind::UnusedCooldown {
                    spell_id: 19236,
                    spell: "Desperate Prayer".into(),
                    seconds: 120,
                }),
                fact: "Desperate Prayer was never used.".into(),
                tip: "Use it.".into(),
                confidence: "High".into(),
            }],
            ..Default::default()
        };
        let r2_outside = engine::Round {
            id: "r2-cal-out".into(),
            date: "12/14/2026 15:16:40.450-8".into(),
            bracket: engine::Bracket::Arena3v3,
            map_id: 1505,
            duration_ms: 60_000,
            ..Default::default()
        };
        let r_no_mistakes = engine::Round {
            id: "r-clean".into(),
            date: "12/14/2026 15:13:20.450-8".into(),
            bracket: engine::Bracket::Arena3v3,
            map_id: 1505,
            duration_ms: 120_000,
            ..Default::default()
        };
        app.report.matches = vec![
            Arc::new(engine::Match {
                id: "m-cal".into(),
                date: r1.date.clone(),
                bracket: engine::Bracket::Arena3v3,
                duration_ms: 120_000,
                rounds: vec![r1, r2_outside],
                ..Default::default()
            }),
            Arc::new(engine::Match {
                id: "m-clean".into(),
                date: r_no_mistakes.date.clone(),
                bracket: engine::Bracket::Arena3v3,
                duration_ms: 120_000,
                rounds: vec![r_no_mistakes],
                ..Default::default()
            }),
        ];
        app.caches.bump_report();
        app.sel = Some(0);
        app.round = 0;

        let start = Instant::now();
        while !app.replays.is_scan_idle() {
            app.poll(1.0);
            assert!(start.elapsed() < std::time::Duration::from_secs(5));
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        app.poll(1.0);
        assert!(app.current_matched_replay().is_some());
        let stem = "2026-12-14_15-13-20_-_3v3";

        // 1. Disconnected mpv -> BOTH calibration methods reject with warning toast and do NOT save.
        assert!(!app.calibrate_replay_gate_open(1.0));
        assert_eq!(app.toast.as_ref().map(|t| t.kind), Some(ToastKind::Warning));
        assert!(!app.calibrate_replay_from_mistake(1.0));
        assert_eq!(app.replay_offset_for_stem(stem), 0);

        // 2. Wrong video_path -> BOTH reject without saving.
        app.set_live_video_state_for_test(Some(LiveVideoState {
            video_path: PathBuf::from("other_match.mp4"),
            pos_ms: 2_000,
            paused: true,
            connected: true,
            mapped_round: None,
            updated_at: Instant::now(),
        }));
        assert!(!app.calibrate_replay_gate_open(1.1));
        assert_eq!(app.toast.as_ref().map(|t| t.kind), Some(ToastKind::Warning));
        assert!(!app.calibrate_replay_from_mistake(1.1));
        assert_eq!(app.replay_offset_for_stem(stem), 0);

        // 3. Uncovered round (R2 OutsideRecording) -> BOTH reject without saving.
        app.set_round(1);
        app.set_live_video_state_for_test(Some(LiveVideoState {
            video_path: mp4.clone(),
            pos_ms: 2_000,
            paused: true,
            connected: true,
            mapped_round: None,
            updated_at: Instant::now(),
        }));
        assert!(!app.calibrate_replay_gate_open(1.2));
        assert_eq!(app.toast.as_ref().map(|t| t.kind), Some(ToastKind::Warning));
        assert!(!app.calibrate_replay_from_mistake(1.2));
        assert_eq!(app.replay_offset_for_stem(stem), 0);
        app.set_round(0);

        // 4. Unpaused AND stale updated_at (> 500 ms) -> rejected with specific warning toast.
        app.set_live_video_state_for_test(Some(LiveVideoState {
            video_path: mp4.clone(),
            pos_ms: 2_000,
            paused: false,
            connected: true,
            mapped_round: Some((0, 1_550)),
            updated_at: stale_instant(),
        }));
        assert!(!app.calibrate_replay_gate_open(1.3));
        assert_eq!(app.toast.as_ref().map(|t| t.kind), Some(ToastKind::Warning));
        assert!(app.toast.as_ref().unwrap().text.contains("Pause video"));
        assert_eq!(app.replay_offset_for_stem(stem), 0);

        // 5. Out-of-range (> ±30 s) -> rejected without saving or overwriting existing offset.
        app.set_live_video_state_for_test(Some(LiveVideoState {
            video_path: mp4.clone(),
            pos_ms: 1_950, // raw_offset = 1950 - 450 = +1500
            paused: true,
            connected: true,
            mapped_round: Some((0, 1_500)),
            updated_at: stale_instant(), // paused=true allows stale updated_at
        }));
        assert!(app.calibrate_replay_gate_open(1.4));
        assert_eq!(app.replay_offset_for_stem(stem), 1_500);

        app.set_live_video_state_for_test(Some(LiveVideoState {
            video_path: mp4.clone(),
            pos_ms: 45_000, // raw_offset = 45000 - 450 = +44_550 > 30_000
            paused: true,
            connected: true,
            mapped_round: None,
            updated_at: Instant::now(),
        }));
        assert!(!app.calibrate_replay_gate_open(1.5));
        assert_eq!(app.toast.as_ref().map(|t| t.kind), Some(ToastKind::Warning));
        assert!(app.toast.as_ref().unwrap().text.contains("more than 30 s"));
        assert_eq!(
            app.replay_offset_for_stem(stem),
            1_500,
            "F1: out-of-range calibration must NOT overwrite saved offset"
        );

        // 6. R4 exact div_euclid rounding: ((raw_offset + 25).div_euclid(50)) * 50.
        // Anchor = mistake at round_at_ms = 20_000, round_base_ms = 450 -> expected video = 20_450.
        app.watch_mistake_at(20_000, MistakeTimeKind::PointInTime, true, 1.6);
        assert_eq!(
            app.last_watched_anchor.as_ref().map(|a| a.round_at_ms),
            Some(20_000)
        );
        // jump_to_gate_open must NOT overwrite last_watched_anchor!
        app.jump_to_gate_open(1.7);
        assert_eq!(
            app.last_watched_anchor.as_ref().map(|a| a.round_at_ms),
            Some(20_000),
            "jump_to_gate_open must NOT touch last_watched_anchor"
        );
        for (raw_delta, expected_rounded) in [
            (-1_430i64, -1_450i32),
            (-1_420, -1_400),
            (1_430, 1_450),
            (1_420, 1_400),
            (25, 50),
            (-25, 0),
        ] {
            let live_pos = (20_450i64 + raw_delta) as u64;
            app.set_live_video_state_for_test(Some(LiveVideoState {
                video_path: mp4.clone(),
                pos_ms: live_pos,
                paused: false,
                connected: true,
                mapped_round: Some((0, 20_000)),
                updated_at: Instant::now(), // fresh <= 500 ms allows unpaused calibration
            }));
            assert!(
                app.calibrate_replay_from_mistake(1.8),
                "calibration for raw_delta={raw_delta} must succeed"
            );
            assert_eq!(
                app.replay_offset_for_stem(stem),
                expected_rounded,
                "R4: raw_delta={raw_delta} must round to {expected_rounded}"
            );
        }

        // 7. cd.unused (RoundSpan) watched -> last_watched_anchor stores round_at_ms = 0 (never r.duration_ms),
        //    so calibrate_replay_from_mistake anchors to 0:00!
        app.watch_mistake_at(120_000, MistakeTimeKind::RoundSpan, true, 1.9);
        assert_eq!(
            app.last_watched_anchor.as_ref().map(|a| a.round_at_ms),
            Some(0)
        );
        app.set_live_video_state_for_test(Some(LiveVideoState {
            video_path: mp4.clone(),
            pos_ms: 1_250, // 1250 - 450 - 0 = +800
            paused: true,
            connected: true,
            mapped_round: Some((0, 800)),
            updated_at: Instant::now(),
        }));
        assert!(app.calibrate_replay_from_mistake(2.0));
        assert_eq!(app.replay_offset_for_stem(stem), 800);

        // 8. Clean match with no selected mistake and no last_watched_anchor -> Mistake is here warns & does not save,
        //    while Gate is here succeeds anchored to 0:00.
        app.select(1);
        assert!(
            app.last_watched_anchor.is_none(),
            "select() must clear last_watched_anchor"
        );
        app.set_live_video_state_for_test(Some(LiveVideoState {
            video_path: mp4.clone(),
            pos_ms: 1_450, // 1450 - 450 = +1000
            paused: true,
            connected: true,
            mapped_round: Some((0, 1_000)),
            updated_at: Instant::now(),
        }));
        assert!(!app.calibrate_replay_from_mistake(2.1));
        assert_eq!(app.toast.as_ref().map(|t| t.kind), Some(ToastKind::Warning));
        assert_eq!(app.replay_offset_for_stem(stem), 800);
        assert!(app.calibrate_replay_gate_open(2.2));
        assert_eq!(app.replay_offset_for_stem(stem), 1_000);

        // 9. mpv disconnect clears last_watched_anchor.
        app.watch_mistake_at(15_000, MistakeTimeKind::PointInTime, true, 2.3);
        assert!(app.last_watched_anchor.is_some());
        app.set_live_video_state_for_test(None);
        assert!(app.last_watched_anchor.is_none());

        app.release_background_workers();
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn t03_loop_invariant_speed_nudge_reset_and_r3_auto_follow_zero_ipc() {
        use crate::replay_bridge::MockProcessLauncher;
        use engine::local_replays::MistakeTimeKind;

        let base = std::env::temp_dir().join(format!("mc-app-t03-loop-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let data = base.join("data");
        let replays_dir = base.join("replays");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::create_dir_all(&replays_dir).unwrap();

        let mp4 = replays_dir.join("2026-12-14_15-13-20_-_3v3.mp4");
        let json = replays_dir.join("2026-12-14_15-13-20_-_3v3.json");
        std::fs::write(&mp4, b"fake-mp4").unwrap();
        std::fs::write(
            &json,
            r#"{"category":"3v3","zoneID":1505,"start":1797290000000,"duration":123.0,"overrun":3}"#,
        )
        .unwrap();

        let mut app = test_app(data.clone(), None);
        let launcher = Arc::new(MockProcessLauncher::new());
        app.set_launcher_for_test(launcher.clone());
        app.set_resolved_backend_for_test(Some(Ok(ResolvedBackend::Mpv(PathBuf::from(
            "mock-mpv.exe",
        )))));
        app.set_replays_folder(Some(replays_dir));

        let enemy_mage = engine::Participant {
            side: engine::Side::Enemy,
            slot: 1,
            spec: engine::Spec {
                id: 64,
                class: "Mage".into(),
                name: "Frost".into(),
            },
        };
        let r1 = engine::Round {
            id: "r1-loop".into(),
            date: "12/14/2026 15:13:20.450-8".into(),
            bracket: engine::Bracket::Arena3v3,
            map_id: 1505,
            duration_ms: 120_000,
            kicks: vec![engine::Kick {
                at_ms: 30_000,
                spell: "Counter Shot".into(),
                target: enemy_mage.spec.clone(),
                target_participant: Some(enemy_mage),
                landed: false,
                reason: "Late by 40 ms after Polymorph completed.".into(),
                precognition: false,
                outcome: Some(engine::KickOutcome::Late {
                    spell: "Polymorph".into(),
                    late_ms: 40,
                }),
            }],
            ..Default::default()
        };
        let r2 = engine::Round {
            id: "r2-loop".into(),
            date: "12/14/2026 15:14:20.450-8".into(),
            bracket: engine::Bracket::Arena3v3,
            map_id: 1505,
            duration_ms: 60_000,
            ..Default::default()
        };
        app.report.matches = vec![Arc::new(engine::Match {
            id: "m-loop".into(),
            date: r1.date.clone(),
            bracket: engine::Bracket::Arena3v3,
            duration_ms: 120_000,
            rounds: vec![r1, r2],
            ..Default::default()
        })];
        app.caches.bump_report();
        app.sel = Some(0);
        app.round = 0;

        let start = Instant::now();
        while !app.replays.is_scan_idle() {
            app.poll(1.0);
            assert!(start.elapsed() < std::time::Duration::from_secs(5));
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        app.poll(1.0);

        // Launch mpv by watching the active mistake (PlayMode::Play -> no --pause).
        app.watch_active_moment(1.0);
        assert_eq!(launcher.calls().len(), 1);
        assert!(!launcher.calls()[0].1.iter().any(|a| a == "--pause"));

        // Persist speed & forward to mpv IPC.
        let before_speed = app.recorded_ipc_commands_for_test().len();
        app.set_replay_speed(paths::ReplaySpeed::Half, 1.1);
        assert_eq!(
            Settings::load(&data).unwrap().replay_speed,
            paths::ReplaySpeed::Half
        );
        assert_eq!(
            &app.recorded_ipc_commands_for_test()[before_speed..],
            &["{\"command\":[\"set_property\",\"speed\",0.5]}\n"]
        );

        // Toggle loop ON -> persists replay_loop_mistake=true and immediately arms active mistake window!
        // round_base_ms=450, at_ms=30_000, lead_in=3 -> watch_start=27_450, exact=30_450, loop_end=34_450.
        let before_loop_on = app.recorded_ipc_commands_for_test().len();
        app.toggle_replay_loop(1.2);
        assert!(app.replay_loop_mistake);
        assert!(Settings::load(&data).unwrap().replay_loop_mistake);
        assert_eq!(
            &app.recorded_ipc_commands_for_test()[before_loop_on..],
            &[
                "{\"command\":[\"set_property\",\"ab-loop-a\",27.450]}\n",
                "{\"command\":[\"set_property\",\"ab-loop-b\",34.450]}\n",
            ]
        );

        // Inspect switch to RoundSpan (cd.unused) while looping -> Clear!
        let before_span = app.recorded_ipc_commands_for_test().len();
        app.inspect_replay_at(120_000, MistakeTimeKind::RoundSpan, true, true, false, 1.3);
        assert!(
            app.recorded_ipc_commands_for_test()[before_span..]
                .iter()
                .any(|c| c == "{\"command\":[\"set_property\",\"ab-loop-a\",\"no\"]}\n")
        );

        // Inspect switch back to PointInTime mistake at 30_000 -> Re-arms loop with PlayMode::Preserve!
        let before_pt = app.recorded_ipc_commands_for_test().len();
        app.inspect_replay_at(30_000, MistakeTimeKind::PointInTime, true, true, false, 1.4);
        let pt_cmds = &app.recorded_ipc_commands_for_test()[before_pt..];
        assert!(
            pt_cmds
                .iter()
                .any(|c| c == "{\"command\":[\"set_property\",\"ab-loop-a\",27.450]}\n")
        );
        assert!(!pt_cmds.iter().any(|c| c.contains("\"pause\",false")));

        // Fine nudge (+100 ms) while looping -> re-seeks & re-arms to 27.550..34.550!
        let before_nudge = app.recorded_ipc_commands_for_test().len();
        app.nudge_replay_offset(100, 1.5);
        assert_eq!(
            &app.recorded_ipc_commands_for_test()[before_nudge..],
            &[
                "{\"command\":[\"seek\",27.550,\"absolute\",\"exact\"]}\n",
                "{\"command\":[\"set_property\",\"ab-loop-a\",27.550]}\n",
                "{\"command\":[\"set_property\",\"ab-loop-b\",34.550]}\n",
            ]
        );

        // Calibrate while looping -> updates loop window to calibrated offset (+1000 -> 28.450..35.450)!
        app.set_live_video_state_for_test(Some(LiveVideoState {
            video_path: mp4.clone(),
            pos_ms: 31_450, // 31450 - 450 - 30000 = +1000
            paused: true,
            connected: true,
            mapped_round: Some((0, 30_000)),
            updated_at: Instant::now(),
        }));
        let before_cal = app.recorded_ipc_commands_for_test().len();
        assert!(app.calibrate_replay_from_mistake(1.6));
        assert_eq!(
            &app.recorded_ipc_commands_for_test()[before_cal..],
            &[
                "{\"command\":[\"set_property\",\"ab-loop-a\",28.450]}\n",
                "{\"command\":[\"set_property\",\"ab-loop-b\",35.450]}\n",
            ]
        );

        // Reset offset while looping -> restores default (0) & re-seeks/re-arms to 27.450..34.450!
        let before_reset = app.recorded_ipc_commands_for_test().len();
        app.reset_replay_offset(1.7);
        assert_eq!(app.replay_offset_for_stem("2026-12-14_15-13-20_-_3v3"), 0);
        assert_eq!(
            &app.recorded_ipc_commands_for_test()[before_reset..],
            &[
                "{\"command\":[\"seek\",27.450,\"absolute\",\"exact\"]}\n",
                "{\"command\":[\"set_property\",\"ab-loop-a\",27.450]}\n",
                "{\"command\":[\"set_property\",\"ab-loop-b\",34.450]}\n",
            ]
        );

        // Free ruler scrub (loop_eligible=false) -> Clear!
        let before_scrub = app.recorded_ipc_commands_for_test().len();
        app.inspect_replay_at(
            50_000,
            MistakeTimeKind::PointInTime,
            false,
            false,
            false,
            1.8,
        );
        assert!(
            app.recorded_ipc_commands_for_test()[before_scrub..]
                .iter()
                .any(|c| c == "{\"command\":[\"set_property\",\"ab-loop-a\",\"no\"]}\n")
        );

        // Gate-Open jump -> PlayMode::Play + Clear!
        let before_gate = app.recorded_ipc_commands_for_test().len();
        app.jump_to_gate_open(1.9);
        assert!(
            app.recorded_ipc_commands_for_test()[before_gate..]
                .iter()
                .any(|c| c == "{\"command\":[\"set_property\",\"pause\",false]}\n")
        );
        assert!(
            app.recorded_ipc_commands_for_test()[before_gate..]
                .iter()
                .any(|c| c == "{\"command\":[\"set_property\",\"ab-loop-a\",\"no\"]}\n")
        );

        // R3: Passive auto-follow calls App::set_round(1) -> MUST emit ZERO IPC commands!
        let before_passive = app.recorded_ipc_commands_for_test().len();
        app.set_round(1);
        assert_eq!(app.round, 1);
        assert_eq!(
            app.recorded_ipc_commands_for_test().len(),
            before_passive,
            "R3: App::set_round must NOT emit LoopAction::Clear because passive auto-follow calls it"
        );

        // Manual round switch via set_round_manual(0) -> emits LoopAction::Clear!
        let before_manual = app.recorded_ipc_commands_for_test().len();
        app.set_round_manual(0);
        assert_eq!(app.round, 0);
        assert_eq!(
            &app.recorded_ipc_commands_for_test()[before_manual..],
            &[
                "{\"command\":[\"set_property\",\"ab-loop-a\",\"no\"]}\n",
                "{\"command\":[\"set_property\",\"ab-loop-b\",\"no\"]}\n",
            ]
        );

        // Out-of-recording watch (AfterRecordingEnd: at_ms=140_000 on 123 s video) -> warning toast, no silent seek!
        let before_oob = app.recorded_ipc_commands_for_test().len();
        app.watch_mistake_at(140_000, MistakeTimeKind::PointInTime, true, 2.0);
        assert_eq!(app.toast.as_ref().map(|t| t.kind), Some(ToastKind::Warning));
        assert!(
            !app.recorded_ipc_commands_for_test()[before_oob..]
                .iter()
                .any(|c| c.contains("\"seek\"")),
            "AfterRecordingEnd must NOT silently clamp and seek"
        );

        app.release_background_workers();
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn f1_loop_eligible_guard_blocks_event_row_and_free_scrub_v_from_loop_or_anchor() {
        use crate::replay_bridge::MockProcessLauncher;

        let base =
            std::env::temp_dir().join(format!("mc-app-f1-loop-guard-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let data = base.join("data");
        let replays_dir = base.join("replays");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::create_dir_all(&replays_dir).unwrap();

        let mp4 = replays_dir.join("2026-12-14_15-13-20_-_3v3.mp4");
        let json = replays_dir.join("2026-12-14_15-13-20_-_3v3.json");
        std::fs::write(&mp4, b"fake-mp4").unwrap();
        std::fs::write(
            &json,
            r#"{"category":"3v3","zoneID":1505,"start":1797290000000,"duration":123.0,"overrun":3}"#,
        )
        .unwrap();

        let mut app = test_app(data.clone(), None);
        let launcher = Arc::new(MockProcessLauncher::new());
        app.set_launcher_for_test(launcher);
        app.set_resolved_backend_for_test(Some(Ok(ResolvedBackend::Mpv(PathBuf::from(
            "mock-mpv.exe",
        )))));
        app.set_replays_folder(Some(replays_dir));

        let enemy_mage = engine::Participant {
            side: engine::Side::Enemy,
            slot: 1,
            spec: engine::Spec {
                id: 64,
                class: "Mage".into(),
                name: "Frost".into(),
            },
        };
        let r1 = engine::Round {
            id: "r1-f1".into(),
            date: "12/14/2026 15:13:20.450-8".into(),
            bracket: engine::Bracket::Arena3v3,
            map_id: 1505,
            duration_ms: 120_000,
            kicks: vec![engine::Kick {
                at_ms: 40_000,
                spell: "Counter Shot".into(),
                target: enemy_mage.spec.clone(),
                target_participant: Some(enemy_mage),
                landed: false,
                reason: "Late by 40 ms after Polymorph completed.".into(),
                precognition: true,
                outcome: Some(engine::KickOutcome::Late {
                    spell: "Polymorph".into(),
                    late_ms: 40,
                }),
            }],
            ..Default::default()
        };
        app.report.matches = vec![Arc::new(engine::Match {
            id: "m-f1".into(),
            date: r1.date.clone(),
            bracket: engine::Bracket::Arena3v3,
            duration_ms: 120_000,
            rounds: vec![r1],
            ..Default::default()
        })];
        app.caches.bump_report();
        app.sel = Some(0);
        app.round = 0;

        let start = Instant::now();
        while !app.replays.is_scan_idle() {
            app.poll(1.0);
            assert!(start.elapsed() < std::time::Duration::from_secs(5));
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        app.poll(1.0);

        app.replay_loop_mistake = true;
        // 0. Fresh-launch Event-row watch (`loop_eligible = false`) before mpv is running:
        //    must NOT pass --ab-loop-a and must NOT write last_watched_anchor.
        app.set_focus(0, 45_000, 0.9);
        app.watch_mistake_at(45_000, MistakeTimeKind::PointInTime, false, 0.95);
        assert!(
            app.last_watched_anchor.is_none(),
            "F1: Fresh-launch Event-row watch must NOT write last_watched_anchor"
        );
        // Simulate connected live mpv session (now IPC recorder is active on the bridge).
        app.set_live_video_state_for_test(Some(LiveVideoState {
            video_path: mp4.clone(),
            pos_ms: 45_800,
            paused: true,
            connected: true,
            mapped_round: Some((0, 45_000)),
            updated_at: Instant::now(),
        }));

        // 1. Event-row Watch (`loop_eligible = false`) on a non-mistake timestamp (45_000 ms):
        //    must NOT arm ab-loop-a/b, must emit Clear, must NOT write last_watched_anchor,
        //    and "Mistake is here" must warn and save ZERO offset.
        app.set_focus(0, 45_000, 1.0);
        assert!(app.last_watched_anchor.is_none());
        let before_ev_watch = app.recorded_ipc_commands_for_test().len();
        app.watch_mistake_at(45_000, MistakeTimeKind::PointInTime, false, 1.1);
        let ev_watch_cmds = &app.recorded_ipc_commands_for_test()[before_ev_watch..];
        assert!(
            !ev_watch_cmds
                .iter()
                .any(|c| c.contains("\"ab-loop-a\"") && !c.contains("\"no\"")),
            "F1: Event-row watch must NOT arm numeric ab-loop-a: {ev_watch_cmds:?}"
        );
        assert!(
            ev_watch_cmds
                .iter()
                .any(|c| c == "{\"command\":[\"set_property\",\"ab-loop-a\",\"no\"]}\n"),
            "F1: Event-row watch must emit LoopAction::Clear: {ev_watch_cmds:?}"
        );
        assert!(
            app.last_watched_anchor.is_none(),
            "F1: Event-row watch must NOT write last_watched_anchor"
        );
        assert!(
            !app.calibrate_replay_from_mistake(1.2),
            "F1: Mistake is here must reject after non-mistake Event-row watch"
        );
        assert_eq!(app.replay_offset_for_stem("2026-12-14_15-13-20_-_3v3"), 0);

        // 2. Event-row Inspect (`loop_eligible = false`): same guard!
        let before_ev_insp = app.recorded_ipc_commands_for_test().len();
        app.inspect_replay_at(
            45_000,
            MistakeTimeKind::PointInTime,
            true,
            false,
            false,
            1.3,
        );
        let ev_insp_cmds = &app.recorded_ipc_commands_for_test()[before_ev_insp..];
        assert!(
            !ev_insp_cmds
                .iter()
                .any(|c| c.contains("\"ab-loop-a\"") && !c.contains("\"no\"")),
            "F1: Event-row inspect must NOT arm numeric ab-loop-a: {ev_insp_cmds:?}"
        );
        assert!(app.last_watched_anchor.is_none());

        // 3. Free-scrub V hotkey (`watch_active_moment` on non-mistake focus at 52_000 ms):
        //    must NOT arm loop, must emit Clear, must NOT write last_watched_anchor,
        //    and "Mistake is here" must reject without saving.
        app.set_focus(0, 52_000, 1.4);
        let before_v = app.recorded_ipc_commands_for_test().len();
        app.watch_active_moment(1.5);
        let v_cmds = &app.recorded_ipc_commands_for_test()[before_v..];
        assert!(
            !v_cmds
                .iter()
                .any(|c| c.contains("\"ab-loop-a\"") && !c.contains("\"no\"")),
            "F1: Free-scrub V hotkey must NOT arm numeric ab-loop-a: {v_cmds:?}"
        );
        assert!(
            v_cmds
                .iter()
                .any(|c| c == "{\"command\":[\"set_property\",\"ab-loop-a\",\"no\"]}\n"),
            "F1: Free-scrub V hotkey must emit LoopAction::Clear: {v_cmds:?}"
        );
        assert!(
            app.last_watched_anchor.is_none(),
            "F1: Free-scrub V hotkey must NOT write last_watched_anchor"
        );
        assert!(
            !app.calibrate_replay_from_mistake(1.6),
            "F1: Mistake is here must reject after free-scrub V hotkey"
        );
        assert_eq!(app.replay_offset_for_stem("2026-12-14_15-13-20_-_3v3"), 0);

        // 4. Positive path: selecting an actual mistake and pressing V arms loop AND writes anchor.
        app.focus = None; // Defaults to active mistake at 40_000 ms in Round 1.
        let before_pos = app.recorded_ipc_commands_for_test().len();
        app.watch_active_moment(1.7);
        let pos_cmds = &app.recorded_ipc_commands_for_test()[before_pos..];
        assert!(
            pos_cmds
                .iter()
                .any(|c| c.contains("\"ab-loop-a\"") && !c.contains("\"no\"")),
            "F1 positive: Mistake V hotkey MUST arm ab-loop-a: {pos_cmds:?}"
        );
        assert_eq!(
            app.last_watched_anchor.as_ref().map(|a| a.round_at_ms),
            Some(40_000),
            "F1 positive: Mistake V hotkey MUST write last_watched_anchor"
        );

        app.release_background_workers();
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn t05_dual_root_native_zero_ms_offsets_pin_keep_prune_not_found_and_mpv_uninstall() {
        use engine::local_replays::{
            NATIVE_ANCHOR_FRAME0_QPC, NATIVE_SIDECAR_SCHEMA_VERSION, NATIVE_SIDECAR_SOURCE,
            NativeSidecar, NativeSidecarPlayer, NativeSidecarVideo, write_native_sidecar,
        };

        let base = std::env::temp_dir().join(format!("mc-app-t05-int-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let data = base.join("data");
        let native_dir = base.join("native_recs");
        let wr_dir = base.join("wr_recs");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::create_dir_all(&native_dir).unwrap();
        std::fs::create_dir_all(&wr_dir).unwrap();

        // Non-zero WR global default offset (-1_500 ms).
        let init_settings = Settings {
            replay_default_offset_ms: -1_500,
            ..Settings::default()
        };
        init_settings.save(&data).unwrap();

        // Write 1 native 3v3 recording and 1 WR 2v2 recording.
        let native_mp4 = native_dir.join("2026-12-22_20-26-40_3v3.mp4");
        let native_json = native_dir.join("2026-12-22_20-26-40_3v3.json");
        std::fs::write(&native_mp4, vec![0xAA; 2_000]).unwrap();
        write_native_sidecar(
            &native_json,
            &NativeSidecar {
                category: "3v3".into(),
                flavour: "Retail".into(),
                zone_id: Some(1505),
                zone_name: Some("Nagrand Arena".into()),
                start: 1_798_000_000_000,
                duration: 185.0,
                overrun: 3.0,
                player: Some(NativeSidecarPlayer { spec_id: 256 }),
                solo_shuffle_timeline: Vec::new(),
                deaths: Vec::new(),
                source: NATIVE_SIDECAR_SOURCE.into(),
                schema_version: NATIVE_SIDECAR_SCHEMA_VERSION,
                frame0_utc_ms: 1_798_000_000_000,
                match_start_utc_ms: Some(1_798_000_065_000),
                first_round_offset_s: Some(65.0),
                anchor_method: NATIVE_ANCHOR_FRAME0_QPC.into(),
                video: NativeSidecarVideo {
                    width: 1920,
                    height: 1080,
                    fps: 60,
                    codec: "h264".into(),
                    encoder: "hardware".into(),
                    audio: "game".into(),
                },
                pinned: false,
                truncated_by_safety_cap: false,
            },
        )
        .unwrap();

        let wr_mp4 = wr_dir.join("2026-12-14_15-13-20_-_2v2.mp4");
        let wr_json = wr_dir.join("2026-12-14_15-13-20_-_2v2.json");
        std::fs::write(&wr_mp4, b"wr-mp4").unwrap();
        std::fs::write(
            &wr_json,
            r#"{"category":"2v2","zoneID":1505,"start":1797290000000,"duration":123.0,"overrun":3}"#,
        )
        .unwrap();

        // 1. In tests / --no-detect without --recording-dir, recording_dir MUST resolve to None (F3).
        let mut isolated = test_app(data.clone(), None);
        assert_eq!(isolated.recording_dir, None);
        isolated.release_background_workers();

        // 2. With --recording-dir CLI override, settings.json is NOT mutated.
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx);
        let args = Args {
            data_dir: Some(data.clone()),
            replays: Some(wr_dir.clone()),
            recording_dir: Some(native_dir.clone()),
            no_detect: true,
            ..Default::default()
        };
        let mut app = App::new(&cc, args, data.clone(), Instant::now());
        assert_eq!(app.recording_dir.as_deref(), Some(native_dir.as_path()));
        assert!(app.recording_dir_cli_override);
        assert_eq!(Settings::load(&data).unwrap().recording_dir, None);

        // Seed 1 native match + 1 WR match and wait for dual-root scan.
        let m_native = Arc::new(Match {
            id: "m-native-3v3".into(),
            date: "12/22/2026 20:27:45.100-8".into(),
            bracket: engine::Bracket::Arena3v3,
            map: "Nagrand Arena".into(),
            duration_ms: 117_000,
            complete: true,
            rounds: vec![Round {
                id: "r-native".into(),
                date: "12/22/2026 20:27:45.100-8".into(),
                bracket: engine::Bracket::Arena3v3,
                map_id: 1505,
                duration_ms: 117_000,
                ..Default::default()
            }],
            ..Default::default()
        });
        let m_wr = Arc::new(Match {
            id: "m-wr-2v2".into(),
            date: "12/14/2026 15:13:20.450-8".into(),
            bracket: engine::Bracket::Arena2v2,
            map: "Nagrand Arena".into(),
            duration_ms: 120_000,
            complete: true,
            rounds: vec![Round {
                id: "r-wr".into(),
                date: "12/14/2026 15:13:20.450-8".into(),
                bracket: engine::Bracket::Arena2v2,
                map_id: 1505,
                duration_ms: 120_000,
                ..Default::default()
            }],
            ..Default::default()
        });
        app.report.matches = vec![m_native, m_wr];
        app.caches.bump_report();
        app.sel = Some(0);

        let start = Instant::now();
        while !app.replays.is_scan_idle() {
            app.poll(1.0);
            assert!(start.elapsed() < std::time::Duration::from_secs(5));
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        app.poll(1.0);

        assert_eq!(
            app.replays
                .matched_for("m-native-3v3")
                .unwrap()
                .replay
                .source,
            ReplaySource::NemPvPCoach
        );
        assert_eq!(
            app.replays.matched_for("m-wr-2v2").unwrap().replay.source,
            ReplaySource::WarcraftRecorder
        );

        // 3. F2 + C4: Non-zero global default (-1_500 ms) -> native resolves & resets to 0 ms, WR to -1_500 ms!
        assert_eq!(app.replay_offset_for_stem("2026-12-22_20-26-40_3v3"), 0);
        assert_eq!(
            app.replay_offset_for_stem("2026-12-14_15-13-20_-_2v2"),
            -1_500
        );
        app.nudge_replay_offset(-500, 1.1);
        assert_eq!(app.replay_offset_for_stem("2026-12-22_20-26-40_3v3"), -500);
        app.reset_replay_offset(1.2);
        assert_eq!(app.replay_offset_for_stem("2026-12-22_20-26-40_3v3"), 0);
        assert!(
            !app.replay_offsets.contains_key("2026-12-22_20-26-40_3v3"),
            "resetting native offset back to 0 must clear override key"
        );

        // 4. Keep / Pin toggles both pinned_replays and native sidecar JSON without modifying starred.
        assert!(!app.is_replay_pinned("m-native-3v3"));
        assert!(app.starred.is_empty());
        app.toggle_pin_replay("m-native-3v3", 1.3);
        assert!(app.is_replay_pinned("m-native-3v3"));
        assert!(
            app.starred.is_empty(),
            "Keep/Pin must be separate from Match Star"
        );
        let disk_settings = Settings::load(&data).unwrap();
        assert!(
            disk_settings
                .pinned_replays
                .contains("2026-12-22_20-26-40_3v3")
        );
        let disk_sidecar: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&native_json).unwrap()).unwrap();
        assert_eq!(disk_sidecar["pinned"], serde_json::Value::Bool(true));

        // Invoking toggle_pin_replay on a WR match emits calm Info toast without writing WR sidecar.
        let wr_raw_before = std::fs::read_to_string(&wr_json).unwrap();
        app.toggle_pin_replay("m-wr-2v2", 1.4);
        assert!(!app.is_replay_pinned("m-wr-2v2"));
        assert_eq!(std::fs::read_to_string(&wr_json).unwrap(), wr_raw_before);
        assert_eq!(app.toast.as_ref().map(|t| t.kind), Some(ToastKind::Info));

        // 5. C2 + F4: prune_recordings_now executes off the UI thread and treats NotFound folder
        //    as zero usage cleanly without error toast.
        let pre_prune_wait = Instant::now();
        while !app.replays.is_scan_idle() {
            app.poll(1.45);
            assert!(pre_prune_wait.elapsed() < std::time::Duration::from_secs(5));
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let missing_native = base.join("does_not_exist_yet");
        app.recording_dir = Some(missing_native);
        app.prune_recordings_now(1.5);
        let ui_tid = std::thread::current().id();
        let prune_wait = Instant::now();
        while !app.replays.is_scan_idle() {
            app.poll(1.5);
            assert!(prune_wait.elapsed() < std::time::Duration::from_secs(5));
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        app.poll(1.5);
        let prune_tids = app.replays.prune_threads_for_test();
        assert!(
            !prune_tids.is_empty() && prune_tids.iter().all(|tid| *tid != ui_tid),
            "F4: prune_recordings_now must execute off the UI thread, got: {prune_tids:?}"
        );
        assert_eq!(app.recording_storage_stats().total_bytes, 0);
        assert_eq!(app.toast.as_ref().map(|t| t.kind), Some(ToastKind::Info));

        // 6. uninstall_managed_mpv stops active mpv session before deleting `<data_dir>/players/mpv`.
        let managed_dir = crate::mpv_installer::managed_mpv_dir(&data);
        std::fs::create_dir_all(&managed_dir).unwrap();
        std::fs::write(managed_dir.join("mpv.exe"), b"MZ-fake").unwrap();
        app.set_live_video_state_for_test(Some(LiveVideoState {
            video_path: native_mp4,
            pos_ms: 5_000,
            paused: false,
            connected: true,
            mapped_round: None,
            updated_at: Instant::now(),
        }));
        assert!(app.replays.is_mpv_connected());
        app.uninstall_managed_mpv(1.6);
        assert!(!app.replays.is_mpv_connected());
        assert!(!managed_dir.exists());

        // 7. Exercise Ticket 05 _for_test seams cleanly.
        app.set_recorder_status_for_test(RecorderStatus::ArmedPrep {
            started_at: Instant::now(),
            map_id: Some(1505),
        });
        assert!(app.recorder_status().is_active());
        app.set_recording_storage_stats_for_test(RecordingStorageStats {
            total_bytes: 1234,
            pinned_bytes: 234,
            unpinned_bytes: 1000,
            cap_bytes: 5000,
            native_count: 2,
            pinned_count: 1,
            cap_exceeded_by_pinned: false,
        });
        assert_eq!(app.recording_storage_stats().total_bytes, 1234);
        app.set_mpv_installer_status_for_test(MpvInstallStatus::Verifying);
        assert_eq!(app.mpv_installer_status(), &MpvInstallStatus::Verifying);

        app.release_background_workers();
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn f5_recording_finished_prunes_oldest_unpinned_native_recording_off_ui_thread() {
        use engine::local_replays::{
            NATIVE_ANCHOR_FRAME0_QPC, NATIVE_SIDECAR_SCHEMA_VERSION, NATIVE_SIDECAR_SOURCE,
            NativeSidecar, NativeSidecarPlayer, NativeSidecarVideo, write_native_sidecar,
        };

        let base = std::env::temp_dir().join(format!(
            "mc-app-f5-rec-finished-prune-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let data = base.join("data");
        let native_dir = base.join("native_recs");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::create_dir_all(&native_dir).unwrap();

        let write_rec = |stem: &str, start_ms: i64, mp4_bytes: usize, pinned: bool| {
            let mp4 = native_dir.join(format!("{stem}.mp4"));
            let json = native_dir.join(format!("{stem}.json"));
            std::fs::write(&mp4, vec![0xAB; mp4_bytes]).unwrap();
            write_native_sidecar(
                &json,
                &NativeSidecar {
                    category: "3v3".into(),
                    flavour: "Retail".into(),
                    zone_id: Some(1505),
                    zone_name: Some("Nagrand Arena".into()),
                    start: start_ms,
                    duration: 120.0,
                    overrun: 3.0,
                    player: Some(NativeSidecarPlayer { spec_id: 254 }),
                    solo_shuffle_timeline: Vec::new(),
                    deaths: Vec::new(),
                    source: NATIVE_SIDECAR_SOURCE.into(),
                    schema_version: NATIVE_SIDECAR_SCHEMA_VERSION,
                    frame0_utc_ms: start_ms,
                    match_start_utc_ms: Some(start_ms),
                    first_round_offset_s: Some(0.0),
                    anchor_method: NATIVE_ANCHOR_FRAME0_QPC.into(),
                    video: NativeSidecarVideo {
                        width: 1920,
                        height: 1080,
                        fps: 60,
                        codec: "h264".into(),
                        encoder: "hardware".into(),
                        audio: "game".into(),
                    },
                    pinned,
                    truncated_by_safety_cap: false,
                },
            )
            .unwrap();
            (mp4, json)
        };

        // 3 native recordings (~4.5 KB each incl. sidecar -> ~13.5 KB total).
        // Oldest is pinned (must survive), second-oldest is unpinned (must be pruned!),
        // newest is unpinned (must survive under the 10 KB cap).
        let (pinned_mp4, pinned_json) = write_rec(
            "2026-12-20_10-00-00_3v3_pinned",
            1_797_800_000_000,
            4_000,
            true,
        );
        let (oldest_unlocked_mp4, oldest_unlocked_json) = write_rec(
            "2026-12-21_10-00-00_3v3_old",
            1_797_890_000_000,
            4_000,
            false,
        );
        let (newest_mp4, newest_json) = write_rec(
            "2026-12-22_10-00-00_3v3_new",
            1_797_980_000_000,
            4_000,
            false,
        );

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx);
        let args = Args {
            data_dir: Some(data.clone()),
            recording_dir: Some(native_dir.clone()),
            no_detect: true,
            ..Default::default()
        };
        let mut app = App::new(&cc, args, data.clone(), Instant::now());
        // Cap allows 2 recordings (~9 KB) but not all 3 (~13.5 KB).
        app.recording_cap_bytes_override_for_test = Some(10_000);

        let wait_idle = |app: &mut App, now: f64| {
            let start = Instant::now();
            while !app.replays.is_scan_idle() {
                app.poll(now);
                assert!(start.elapsed() < std::time::Duration::from_secs(5));
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            app.poll(now);
        };
        wait_idle(&mut app, 1.0);

        // Deliver `RecordingFinished` through RecorderCoordinator -> App::poll -> background prune!
        let ui_tid = std::thread::current().id();
        app.recorder.push_finished_recording_for_test(
            newest_mp4.clone(),
            newest_json.clone(),
            false,
            120.0,
        );
        app.poll(2.0);
        wait_idle(&mut app, 2.1);
        // Drain any follow-up rescan triggered when deleted_count > 0.
        wait_idle(&mut app, 2.2);

        let prune_tids = app.replays.prune_threads_for_test();
        assert!(
            !prune_tids.is_empty() && prune_tids.iter().all(|tid| *tid != ui_tid),
            "F4/F5: RecordingFinished prune must execute on background worker thread, got {prune_tids:?}"
        );
        assert!(
            !oldest_unlocked_mp4.exists() && !oldest_unlocked_json.exists(),
            "F5: oldest unpinned native recording must be deleted when over cap"
        );
        assert!(
            pinned_mp4.exists() && pinned_json.exists(),
            "F5: pinned older native recording must survive cap prune"
        );
        assert!(
            newest_mp4.exists() && newest_json.exists(),
            "F5: newest native recording must survive cap prune"
        );
        assert!(
            app.recording_storage_stats().total_bytes <= 10_000,
            "F5: updated storage stats must reflect post-prune usage <= 10_000 B, got {}",
            app.recording_storage_stats().total_bytes
        );
        assert!(
            app.toast
                .as_ref()
                .is_some_and(|t| t.kind == ToastKind::Info
                    && t.text.contains("Cleaned up 1 older recording")),
            "F5: cleanup info toast expected, got {:?}",
            app.toast
        );

        app.release_background_workers();
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn f5_native_live_playhead_uses_zero_ms_default_when_wr_global_offset_is_nonzero() {
        use engine::local_replays::{
            NATIVE_ANCHOR_FRAME0_QPC, NATIVE_SIDECAR_SCHEMA_VERSION, NATIVE_SIDECAR_SOURCE,
            NativeSidecar, NativeSidecarPlayer, NativeSidecarVideo, write_native_sidecar,
        };

        let base =
            std::env::temp_dir().join(format!("mc-app-f5-native-playhead-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let data = base.join("data");
        let native_dir = base.join("native_recs");
        let wr_dir = base.join("wr_recs");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::create_dir_all(&native_dir).unwrap();
        std::fs::create_dir_all(&wr_dir).unwrap();

        // Set a large non-zero global WarcraftRecorder default offset (+2_500 ms).
        let init_settings = Settings {
            replay_default_offset_ms: 2_500,
            ..Settings::default()
        };
        init_settings.save(&data).unwrap();

        // Native 3v3 Nagrand Arena recording starting exactly at match gate (1_797_290_000_450 ms).
        let native_mp4 = native_dir.join("2026-12-14_15-13-20_3v3_native.mp4");
        let native_json = native_dir.join("2026-12-14_15-13-20_3v3_native.json");
        std::fs::write(&native_mp4, vec![0xAA; 1_024]).unwrap();
        write_native_sidecar(
            &native_json,
            &NativeSidecar {
                category: "3v3".into(),
                flavour: "Retail".into(),
                zone_id: Some(1505),
                zone_name: Some("Nagrand Arena".into()),
                start: 1_797_290_000_450,
                duration: 123.0,
                overrun: 3.0,
                player: Some(NativeSidecarPlayer { spec_id: 254 }),
                solo_shuffle_timeline: Vec::new(),
                deaths: Vec::new(),
                source: NATIVE_SIDECAR_SOURCE.into(),
                schema_version: NATIVE_SIDECAR_SCHEMA_VERSION,
                frame0_utc_ms: 1_797_290_000_450,
                match_start_utc_ms: Some(1_797_290_000_450),
                first_round_offset_s: Some(0.0),
                anchor_method: NATIVE_ANCHOR_FRAME0_QPC.into(),
                video: NativeSidecarVideo {
                    width: 1920,
                    height: 1080,
                    fps: 60,
                    codec: "h264".into(),
                    encoder: "hardware".into(),
                    audio: "game".into(),
                },
                pinned: false,
                truncated_by_safety_cap: false,
            },
        )
        .unwrap();

        // WarcraftRecorder 2v2 recording starting at 1_797_300_000_000 ms for direct contrast.
        let wr_mp4 = wr_dir.join("2026-12-14_18-00-00_-_2v2_wr.mp4");
        let wr_json = wr_dir.join("2026-12-14_18-00-00_-_2v2_wr.json");
        std::fs::write(&wr_mp4, b"wr-mp4").unwrap();
        std::fs::write(
            &wr_json,
            r#"{"category":"2v2","zoneID":1505,"start":1797300000000,"duration":123.0,"overrun":3}"#,
        )
        .unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx);
        let args = Args {
            data_dir: Some(data.clone()),
            recording_dir: Some(native_dir.clone()),
            replays: Some(wr_dir.clone()),
            no_detect: true,
            ..Default::default()
        };
        let mut app = App::new(&cc, args, data.clone(), Instant::now());
        assert_eq!(app.replay_default_offset_ms, 2_500);

        let m_native = Arc::new(Match {
            id: "m-native-playhead".into(),
            date: "12/14/2026 15:13:20.450-8".into(),
            bracket: engine::Bracket::Arena3v3,
            map: "Nagrand Arena".into(),
            duration_ms: 120_000,
            complete: true,
            rounds: vec![Round {
                id: "r-native-playhead".into(),
                date: "12/14/2026 15:13:20.450-8".into(),
                bracket: engine::Bracket::Arena3v3,
                map_id: 1505,
                duration_ms: 120_000,
                ..Default::default()
            }],
            ..Default::default()
        });
        let m_wr = Arc::new(Match {
            id: "m-wr-playhead".into(),
            date: "12/14/2026 18:00:00.000-8".into(),
            bracket: engine::Bracket::Arena2v2,
            map: "Nagrand Arena".into(),
            duration_ms: 120_000,
            complete: true,
            rounds: vec![Round {
                id: "r-wr-playhead".into(),
                date: "12/14/2026 18:00:00.000-8".into(),
                bracket: engine::Bracket::Arena2v2,
                map_id: 1505,
                duration_ms: 120_000,
                ..Default::default()
            }],
            ..Default::default()
        });
        app.report.matches = vec![m_native, m_wr];
        app.caches.bump_report();
        app.sel = Some(0);

        let start = Instant::now();
        while !app.replays.is_scan_idle() {
            app.poll(1.0);
            assert!(start.elapsed() < std::time::Duration::from_secs(5));
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        app.poll(1.0);

        // Poll native replay at pos_ms = 30_000: MUST map to (0, 30_000) using 0 ms default,
        // NOT (0, 27_500) from WarcraftRecorder's +2_500 ms global offset!
        app.set_live_video_state_for_test(Some(LiveVideoState {
            video_path: native_mp4,
            pos_ms: 30_000,
            paused: false,
            connected: true,
            mapped_round: None,
            updated_at: Instant::now(),
        }));
        app.poll(1.1);
        assert_eq!(
            app.replays.live_video_state().and_then(|s| s.mapped_round),
            Some((0, 30_000)),
            "F5: native replay live playhead must use 0 ms default, ignoring global WR +2500 ms offset"
        );

        // Switch to WarcraftRecorder match at pos_ms = 30_000: MUST apply global +2_500 ms -> (0, 27_500).
        app.sel = Some(1);
        app.set_live_video_state_for_test(Some(LiveVideoState {
            video_path: wr_mp4,
            pos_ms: 30_000,
            paused: false,
            connected: true,
            mapped_round: None,
            updated_at: Instant::now(),
        }));
        app.poll(1.2);
        assert_eq!(
            app.replays.live_video_state().and_then(|s| s.mapped_round),
            Some((0, 27_500)),
            "F5: WarcraftRecorder live playhead must still apply global +2500 ms offset"
        );

        app.release_background_workers();
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn v141_default_recordings_folder_resolution_new_custom_and_legacy_users() {
        let base =
            std::env::temp_dir().join(format!("mc-app-v141-rec-dir-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let videos_base = base.join("Videos");
        std::fs::create_dir_all(&videos_base).unwrap();

        // Scenario (a): New user gets `<OS Videos>\Nem-PvP-Coach` (with dashes) pre-filled
        // BEFORE the folder exists on disk / before first recording.
        let resolved_new = resolve_native_recording_dir_with(None, None, false, Some(&videos_base));
        assert_eq!(
            resolved_new,
            Some(videos_base.join(DEFAULT_RECORDINGS_FOLDER_NAME))
        );
        assert_eq!(
            resolved_new
                .as_ref()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str()),
            Some("Nem-PvP-Coach")
        );
        assert!(
            !videos_base.join("Nem-PvP-Coach").exists(),
            "resolved path is shown before first recording creates the folder"
        );
        assert_eq!(
            resolve_legacy_native_recording_dir_with(None, None, false, Some(&videos_base)),
            None
        );

        // Scenario (b): User with an explicit custom folder is NEVER overridden.
        let custom_dir = base.join("CustomRecordings");
        let resolved_custom = resolve_native_recording_dir_with(
            None,
            Some(custom_dir.clone()),
            false,
            Some(&videos_base),
        );
        assert_eq!(resolved_custom, Some(custom_dir.clone()));

        // Scenario (c): Existing v1.4.0 default user with legacy `<Videos>\Nem PvP Coach` folder
        // gets `<Videos>\Nem-PvP-Coach` as active default AND preserves legacy `<Videos>\Nem PvP Coach`
        // as a read/scan/cap-managed legacy native root (without moving or deleting it).
        let legacy_dir = videos_base.join(LEGACY_RECORDINGS_FOLDER_NAME);
        std::fs::create_dir_all(&legacy_dir).unwrap();
        assert_eq!(
            resolve_native_recording_dir_with(None, None, false, Some(&videos_base)),
            Some(videos_base.join("Nem-PvP-Coach"))
        );
        assert_eq!(
            resolve_legacy_native_recording_dir_with(None, None, false, Some(&videos_base)),
            Some(legacy_dir)
        );
        // Custom folder still suppresses legacy root so user choice stays isolated.
        assert_eq!(
            resolve_legacy_native_recording_dir_with(
                None,
                Some(&custom_dir),
                false,
                Some(&videos_base)
            ),
            None
        );
        // `--no-detect` suppresses both default and legacy roots.
        assert_eq!(
            resolve_native_recording_dir_with(None, None, true, Some(&videos_base)),
            None
        );
        assert_eq!(
            resolve_legacy_native_recording_dir_with(None, None, true, Some(&videos_base)),
            None
        );

        // OS Videos API resolution succeeds on host OS (SHGetKnownFolderPath FOLDERID_Videos on Windows).
        assert!(
            default_videos_base_dir().is_some(),
            "OS Videos base directory must resolve via platform API"
        );

        let _ = std::fs::remove_dir_all(&base);
    }
}
