//! Focused coordinators decomposed from `App`:
//! - `TimelineLoader`: background snapshot worker, LRU cache, failure tracking, and off-thread
//!   export source-log availability probing.
//! - `ExportCoordinator`: background `.zip` export channels, active export set, availability cache,
//!   and toast outcome translation.
//! - `LoggerState`: companion `NemPvPLogger` addon path, mode toggles, and install/update/remove state.
//! - `ViewCaches`: `report_gen` counter and cached view projections behind one `bump_report()` invariant.
#[cfg(test)]
use crate::replay_bridge::ProcessLauncher;
use crate::{
    app::{MatchesCache, Toast, TrendsCache},
    export::{self, ExportOutcome},
    logger_addon::{self, AddonStatus},
    model,
    mpv_installer::{self, InstalledMpvInfo, MpvInstallStatus, MpvInstallerWorker},
    paths::{LogModes, ReplayPlayerKind},
    recorder::{
        self, CaptureCapability, RecorderCmd, RecorderConfig, RecorderEvent, RecorderStatus,
        RecorderTiming, RecorderWorker,
    },
    replay_bridge::{
        self, LaunchOutcome, LiveVideoState, LoopAction, PlayMode, PlayerBridge, ReplayLaunchError,
        ReplaySpeed, ResolvedBackend,
    },
};
use eframe::egui;
use engine::{
    Match,
    local_replays::{
        DualScanResult, MatchedReplay, ReplayIndex, ReplayScanDiagnostics, ReplaySource,
    },
    replay::RoundSnapshot,
};
#[cfg(test)]
use std::sync::{Mutex, atomic::AtomicUsize};
use std::{
    collections::{BTreeSet, HashMap, VecDeque},
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant, SystemTime},
};

const TIMELINE_CACHE_CAP: usize = 8;

/// Cache key for round log slices: invalidated automatically if a round's file or byte bounds move.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct RoundSliceKey {
    pub round_id: String,
    pub file: PathBuf,
    pub start: u64,
    pub end: u64,
}

impl RoundSliceKey {
    pub(crate) fn from_round(r: &engine::Round) -> Self {
        Self {
            round_id: r.id.clone(),
            file: r.replay.file.clone(),
            start: r.replay.start,
            end: r.replay.end,
        }
    }
}

/// Asynchronous loading state for a round's `RoundSnapshot`.
#[derive(Clone)]
pub(crate) enum TimelineState {
    Loading,
    Ready(Result<Arc<RoundSnapshot>, String>),
}

/// Non-blocking availability status for a match's source combat log on disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SourceAvailability {
    Checking,
    Available,
    Missing,
}

enum TimelineReq {
    Snapshot {
        key: RoundSliceKey,
        date: String,
    },
    ProbeSource {
        match_id: String,
        keys: Vec<RoundSliceKey>,
        match_ref: Arc<Match>,
        logs_dir: Option<PathBuf>,
    },
}

enum TimelineRes {
    Snapshot {
        key: RoundSliceKey,
        result: Result<Arc<RoundSnapshot>, String>,
    },
    SourceAvail {
        match_id: String,
        keys: Vec<RoundSliceKey>,
        available: bool,
    },
}

/// Coordinator owning the background `"timeline"` worker thread, bounded LRU snapshot cache,
/// failure tracking, and off-thread export source-log availability probes.
pub(crate) struct TimelineLoader {
    cache: HashMap<RoundSliceKey, Arc<RoundSnapshot>>,
    order: VecDeque<RoundSliceKey>,
    failed: HashMap<RoundSliceKey, String>,
    inflight: Option<RoundSliceKey>,
    probe_inflight: Option<(String, Vec<RoundSliceKey>)>,
    req_tx: Option<mpsc::Sender<TimelineReq>>,
    res_rx: mpsc::Receiver<TimelineRes>,
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl TimelineLoader {
    pub(crate) fn spawn(ctx: egui::Context) -> Self {
        let (req_tx, req_rx) = mpsc::channel::<TimelineReq>();
        let (res_tx, res_rx) = mpsc::channel::<TimelineRes>();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_worker = Arc::clone(&stop);
        let handle = std::thread::Builder::new()
            .name("timeline".into())
            .spawn(move || {
                while !stop_worker.load(Ordering::Acquire)
                    && let Ok(first) = req_rx.recv()
                {
                    struct PendingProbe {
                        match_id: String,
                        keys: Vec<RoundSliceKey>,
                        match_ref: Arc<Match>,
                        logs_dir: Option<PathBuf>,
                    }
                    // Coalesce rapid scrubbing snapshots while never dropping source probes.
                    let mut latest_snap: Option<(RoundSliceKey, String)> = None;
                    let mut latest_probe: Option<PendingProbe> = None;
                    let mut ingest = |req: TimelineReq| match req {
                        TimelineReq::Snapshot { key, date } => {
                            latest_snap = Some((key, date));
                        }
                        TimelineReq::ProbeSource {
                            match_id,
                            keys,
                            match_ref,
                            logs_dir,
                        } => {
                            latest_probe = Some(PendingProbe {
                                match_id,
                                keys,
                                match_ref,
                                logs_dir,
                            });
                        }
                    };
                    ingest(first);
                    while let Ok(newer) = req_rx.try_recv() {
                        ingest(newer);
                    }
                    if stop_worker.load(Ordering::Acquire) {
                        break;
                    }
                    if let Some((key, date)) = latest_snap {
                        let result =
                            RoundSnapshot::open_slice(&key.file, key.start, key.end, &date)
                                .map(Arc::new)
                                .map_err(|e| e.to_string());
                        if res_tx.send(TimelineRes::Snapshot { key, result }).is_err() {
                            break;
                        }
                        ctx.request_repaint();
                    }
                    if stop_worker.load(Ordering::Acquire) {
                        break;
                    }
                    if let Some(PendingProbe {
                        match_id,
                        keys,
                        match_ref,
                        logs_dir,
                    }) = latest_probe
                    {
                        let available = engine::replay::quick_check_match_slice_with_logs(
                            &match_ref,
                            logs_dir.as_deref(),
                        );
                        if res_tx
                            .send(TimelineRes::SourceAvail {
                                match_id,
                                keys,
                                available,
                            })
                            .is_err()
                        {
                            break;
                        }
                        ctx.request_repaint();
                    }
                }
            })
            .ok();
        Self {
            cache: HashMap::new(),
            order: VecDeque::new(),
            failed: HashMap::new(),
            inflight: None,
            probe_inflight: None,
            req_tx: Some(req_tx),
            res_rx,
            stop,
            handle,
        }
    }

    pub(crate) fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.req_tx = None;
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }

    #[cfg(test)]
    pub(crate) fn is_running(&self) -> bool {
        self.req_tx.is_some()
    }

    /// Request or read a round's snapshot without blocking the UI thread.
    pub(crate) fn get_or_request(&mut self, r: &engine::Round) -> TimelineState {
        let key = RoundSliceKey::from_round(r);
        if let Some(t) = self.cache.get(&key) {
            return TimelineState::Ready(Ok(Arc::clone(t)));
        }
        if let Some(e) = self.failed.get(&key) {
            return TimelineState::Ready(Err(e.clone()));
        }
        if self.inflight.as_ref() != Some(&key) {
            if let Some(tx) = &self.req_tx {
                let _ = tx.send(TimelineReq::Snapshot {
                    key: key.clone(),
                    date: r.date.clone(),
                });
            }
            self.inflight = Some(key);
        }
        TimelineState::Loading
    }

    /// Schedule an off-thread `quick_check_match_slice_with_logs` probe if not already in flight.
    pub(crate) fn request_source_probe(
        &mut self,
        m: &Arc<Match>,
        keys: Vec<RoundSliceKey>,
        logs_dir: Option<PathBuf>,
    ) {
        let probe_key = (m.id.clone(), keys);
        if self.probe_inflight.as_ref() == Some(&probe_key) {
            return;
        }
        let (match_id, keys) = probe_key.clone();
        if let Some(tx) = &self.req_tx {
            let _ = tx.send(TimelineReq::ProbeSource {
                match_id,
                keys,
                match_ref: Arc::clone(m),
                logs_dir,
            });
        }
        self.probe_inflight = Some(probe_key);
    }

    /// Drain completed background snapshot loads and source-availability probes.
    pub(crate) fn poll(&mut self, exports: &mut ExportCoordinator) {
        while let Ok(msg) = self.res_rx.try_recv() {
            match msg {
                TimelineRes::Snapshot { key, result } => {
                    if self.inflight.as_ref() == Some(&key) {
                        self.inflight = None;
                    }
                    match result {
                        Ok(t) => {
                            self.failed.remove(&key);
                            if !self.cache.contains_key(&key) {
                                self.order.push_back(key.clone());
                                while self.order.len() > TIMELINE_CACHE_CAP {
                                    if let Some(evict) = self.order.pop_front() {
                                        self.cache.remove(&evict);
                                    }
                                }
                            }
                            self.cache.insert(key, t);
                        }
                        Err(e) => {
                            self.failed.insert(key, e);
                        }
                    }
                }
                TimelineRes::SourceAvail {
                    match_id,
                    keys,
                    available,
                } => {
                    if self
                        .probe_inflight
                        .as_ref()
                        .is_some_and(|(id, ks)| id == &match_id && ks == &keys)
                    {
                        self.probe_inflight = None;
                    }
                    exports.record_source_available(match_id, keys, available);
                }
            }
        }
    }

    pub(crate) fn clear_failed(&mut self) {
        self.failed.clear();
        self.probe_inflight = None;
    }

    pub(crate) fn clear_all(&mut self) {
        self.cache.clear();
        self.order.clear();
        self.failed.clear();
        self.inflight = None;
        self.probe_inflight = None;
    }

    pub(crate) fn is_idle(&self) -> bool {
        self.inflight.is_none()
    }

    #[cfg(test)]
    pub(crate) fn has_failed(&self) -> bool {
        !self.failed.is_empty()
    }
}

/// Coordinator owning `.zip` export worker channels, active export de-duplication,
/// cached source-log availability, and export toast outcome translation.
pub(crate) struct ExportCoordinator {
    pub(crate) tx: mpsc::Sender<ExportOutcome>,
    rx: mpsc::Receiver<ExportOutcome>,
    active: BTreeSet<String>,
    source_cache: Option<((String, Vec<RoundSliceKey>), bool)>,
}

impl ExportCoordinator {
    pub(crate) fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            tx,
            rx,
            active: BTreeSet::new(),
            source_cache: None,
        }
    }

    pub(crate) fn invalidate_source_cache(&mut self) {
        self.source_cache = None;
    }

    pub(crate) fn has_active(&self) -> bool {
        !self.active.is_empty()
    }

    #[cfg(test)]
    pub(crate) fn insert_test_active(&mut self, match_id: &str) {
        self.active.insert(match_id.to_string());
    }

    #[cfg(test)]
    pub(crate) fn clear_test_active(&mut self) {
        self.active.clear();
    }

    pub(crate) fn cached_source_available(
        &self,
        match_id: &str,
        keys: &[RoundSliceKey],
    ) -> Option<bool> {
        self.source_cache
            .as_ref()
            .filter(|((id, cached_keys), _)| id == match_id && cached_keys.as_slice() == keys)
            .map(|(_, ok)| *ok)
    }

    pub(crate) fn record_source_available(
        &mut self,
        match_id: String,
        keys: Vec<RoundSliceKey>,
        ok: bool,
    ) {
        self.source_cache = Some(((match_id, keys), ok));
    }

    /// Launch a non-blocking single-match `.zip` export on a background thread.
    pub(crate) fn start_export(
        &mut self,
        m: Arc<Match>,
        data: PathBuf,
        logs_dir: Option<PathBuf>,
        ctx: egui::Context,
    ) {
        if !self.active.insert(m.id.clone()) {
            return;
        }
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let outcome = export::export_match_zip_with_logs(&m, &data, logs_dir.as_deref());
            let _ = tx.send(outcome);
            ctx.request_repaint();
        });
    }

    /// Drain completed export outcomes, updating availability cache and returning the latest toast.
    pub(crate) fn poll(&mut self, matches: &[Arc<Match>], now: f64) -> Option<Toast> {
        let mut latest_toast = None;
        while let Ok(outcome) = self.rx.try_recv() {
            match outcome {
                ExportOutcome::Exported {
                    match_id,
                    path,
                    file_name,
                    size_bytes,
                } => {
                    self.active.remove(&match_id);
                    if let Some(m) = matches.iter().find(|m| m.id == match_id) {
                        let keys = m.rounds.iter().map(RoundSliceKey::from_round).collect();
                        self.source_cache = Some(((match_id, keys), true));
                    } else {
                        self.source_cache = None;
                    }
                    let kb = export::format_kb(size_bytes);
                    latest_toast = Some(Toast::export_success(
                        format!(
                            "Exported {file_name} ({kb} KB) — contains raw combat logs (character/realm names & player IDs); share only in private tickets."
                        ),
                        now,
                        path,
                    ));
                }
                ExportOutcome::MissingLog { match_id } => {
                    self.active.remove(&match_id);
                    if let Some(m) = matches.iter().find(|m| m.id == match_id) {
                        let keys = m.rounds.iter().map(RoundSliceKey::from_round).collect();
                        self.source_cache = Some(((match_id, keys), false));
                    } else {
                        self.source_cache = None;
                    }
                    latest_toast = Some(Toast::export_warning(
                        "Can't export: original WoW combat log file was moved or deleted.",
                        now,
                    ));
                }
                ExportOutcome::Failed { match_id, message } => {
                    self.active.remove(&match_id);
                    latest_toast = Some(Toast::export_warning(
                        format!("Can't export: {message}"),
                        now,
                    ));
                }
            }
        }
        latest_toast
    }
}

/// Coordinator owning companion `NemPvPLogger` addon path, mode toggles, install status, and errors.
pub(crate) struct LoggerState {
    pub addons_dir: Option<PathBuf>,
    pub skipped: bool,
    pub log_modes: LogModes,
    pub status: AddonStatus,
    pub error: Option<String>,
    pub just_installed: bool,
}

impl LoggerState {
    pub(crate) fn new(addons_dir: Option<PathBuf>, skipped: bool, log_modes: LogModes) -> Self {
        let status = logger_addon::detect_status(addons_dir.as_deref(), skipped);
        Self {
            addons_dir,
            skipped,
            log_modes,
            status,
            error: None,
            just_installed: false,
        }
    }

    pub(crate) fn refresh_status(&mut self) {
        self.status = logger_addon::detect_status(self.addons_dir.as_deref(), self.skipped);
    }

    pub(crate) fn is_installed(&self) -> bool {
        matches!(
            self.status,
            AddonStatus::Installed { .. } | AddonStatus::UpdateAvailable { .. }
        )
    }

    pub(crate) fn install_or_update(&mut self, dir: &Path) -> Result<(), String> {
        match logger_addon::install_or_update(dir, self.log_modes) {
            Ok(_) => {
                self.error = None;
                self.skipped = false;
                self.just_installed = true;
                self.refresh_status();
                Ok(())
            }
            Err(e) => {
                self.error = Some(e.clone());
                Err(e)
            }
        }
    }

    pub(crate) fn remove(&mut self) -> Result<(), String> {
        let Some(dir) = self.addons_dir.clone() else {
            return Ok(());
        };
        match logger_addon::remove_addon(&dir) {
            Ok(()) => {
                self.error = None;
                self.just_installed = false;
                self.refresh_status();
                Ok(())
            }
            Err(e) => {
                self.error = Some(e.clone());
                Err(e)
            }
        }
    }

    pub(crate) fn mark_skipped(&mut self) {
        self.skipped = true;
        self.error = None;
        self.refresh_status();
    }

    /// Update mode toggles and rewrite `Config.lua` if the addon is installed.
    /// Returns `true` if `log_modes` actually changed.
    pub(crate) fn set_modes(&mut self, modes: LogModes) -> bool {
        if self.log_modes == modes {
            return false;
        }
        self.log_modes = modes;
        if self.is_installed()
            && let Some(dir) = self.addons_dir.as_deref()
            && let Err(e) = logger_addon::write_config(dir, modes)
        {
            self.error = Some(e);
        }
        true
    }
}

pub(crate) type MistakesCacheEntry = ((u64, u64, RoundSliceKey, bool), Rc<Vec<model::Mistake>>);

/// Coordinator owning `report_gen` and cached view projections behind one `bump_report()` invariant.
#[derive(Default)]
pub(crate) struct ViewCaches {
    report_gen: u64,
    pub(crate) mistakes: Option<MistakesCacheEntry>,
    pub(crate) matches: Option<Rc<MatchesCache>>,
    pub(crate) trends: Option<Rc<TrendsCache>>,
}

impl ViewCaches {
    pub(crate) fn report_gen(&self) -> u64 {
        self.report_gen
    }

    /// Single invalidation point whenever `App.report` changes.
    /// Increments `report_gen` (invalidating `matches` and `trends` keys while preserving
    /// their recompute counters) and clears the active round `mistakes` cache.
    pub(crate) fn bump_report(&mut self) {
        self.report_gen = self.report_gen.wrapping_add(1);
        self.mistakes = None;
    }

    pub(crate) fn clear_mistakes(&mut self) {
        self.mistakes = None;
    }

    pub(crate) fn cached_mistakes_with_dismissed(
        &mut self,
        r: &engine::Round,
        lobby: bool,
        filter_gen: u64,
        filter: &engine::MistakeFilter,
    ) -> Rc<Vec<model::Mistake>> {
        let key = (
            self.report_gen,
            filter_gen,
            RoundSliceKey::from_round(r),
            lobby,
        );
        if let Some((k, v)) = &self.mistakes
            && *k == key
        {
            return Rc::clone(v);
        }
        let v = Rc::new(model::mistakes_with_dismissed(r, lobby, filter));
        self.mistakes = Some((key, Rc::clone(&v)));
        v
    }

    #[cfg(test)]
    pub(crate) fn cached_mistakes(
        &mut self,
        r: &engine::Round,
        lobby: bool,
    ) -> Rc<Vec<model::Mistake>> {
        self.cached_mistakes_with_dismissed(r, lobby, 0, &engine::MistakeFilter::default())
    }
}

const REPLAY_MTIME_POLL_INTERVAL: Duration = Duration::from_secs(5);
const REPLAY_DRAG_SEEK_THROTTLE_S: f64 = 0.10;

/// Completed asynchronous native recording prune outcome delivered from the `"replays"` worker (`F4`).
#[derive(Clone, Debug)]
pub(crate) struct NativePruneCompletion {
    pub(crate) cap_bytes: u64,
    pub(crate) result: Result<engine::local_replays::PruneOutcome, String>,
    pub(crate) truncated_by_safety_cap: bool,
    pub(crate) announce_if_clean: bool,
}

struct PruneNativeJob {
    gen_id: u64,
    dirs: Vec<PathBuf>,
    cap_bytes: u64,
    pinned_stems: BTreeSet<String>,
    active_video: Option<PathBuf>,
    truncated_by_safety_cap: bool,
    announce_if_clean: bool,
}

enum ReplayWorkerReq {
    SetDirs {
        gen_id: u64,
        native_dir: Option<PathBuf>,
        legacy_native_dir: Option<PathBuf>,
        wr_dir: Option<PathBuf>,
    },
    Rescan {
        gen_id: u64,
    },
    ResolvePlayer {
        gen_id: u64,
        kind: ReplayPlayerKind,
        custom_exe: Option<String>,
    },
    PruneNative(PruneNativeJob),
}

enum ReplayWorkerRes {
    Scanned {
        gen_id: u64,
        result: DualScanResult,
    },
    Cleared {
        gen_id: u64,
    },
    PlayerResolved {
        gen_id: u64,
        result: Result<ResolvedBackend, ReplayLaunchError>,
    },
    PrunedNative {
        gen_id: u64,
        completion: NativePruneCompletion,
    },
}

/// Cached disk usage summary for native `Nem-PvP-Coach` recordings (`ADR-0007`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecordingStorageStats {
    pub total_bytes: u64,
    pub pinned_bytes: u64,
    pub unpinned_bytes: u64,
    pub cap_bytes: u64,
    pub native_count: usize,
    pub pinned_count: usize,
    pub cap_exceeded_by_pinned: bool,
}

fn dir_modified_time(dir: &Path) -> Option<SystemTime> {
    std::fs::metadata(dir).ok().and_then(|m| m.modified().ok())
}

struct PendingLaunch {
    kind: ReplayPlayerKind,
    custom_exe: Option<String>,
    custom_args: String,
    video_path: PathBuf,
    target_ms: u64,
    play_mode: PlayMode,
    loop_action: LoopAction,
    speed: Option<ReplaySpeed>,
}

/// Off-UI-thread coordinator for dual-root Local Replay indexing (native recordings + read-only
/// WarcraftRecorder), dual-root mtime refresh, match-to-sidecar linking, and process-isolated
/// external player control (`ADR-0004`/`ADR-0005`/`ADR-0007`/`ADR-0008`).
pub(crate) struct ReplayCoordinator {
    native_dir: Option<PathBuf>,
    legacy_native_dir: Option<PathBuf>,
    wr_dir: Option<PathBuf>,
    index: Arc<ReplayIndex>,
    matched: HashMap<String, MatchedReplay>,
    diagnostics: ReplayScanDiagnostics,
    native_error: Option<String>,
    wr_error: Option<String>,
    index_gen: u64,
    replay_gen: u64,
    matched_index_gen: u64,
    matched_report_gen: u64,
    next_scan_gen: u64,
    pending_scan_gen: u64,
    completed_scan_gen: u64,
    player_kind: ReplayPlayerKind,
    player_custom_exe: Option<String>,
    cached_backend: Option<Result<ResolvedBackend, ReplayLaunchError>>,
    next_player_gen: u64,
    pending_player_gen: u64,
    completed_player_gen: u64,
    next_prune_gen: u64,
    pending_prune_gen: u64,
    completed_prune_gen: u64,
    pending_prune_completions: Vec<NativePruneCompletion>,
    pending_launch: Option<PendingLaunch>,
    req_tx: Option<mpsc::Sender<ReplayWorkerReq>>,
    res_rx: mpsc::Receiver<ReplayWorkerRes>,
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
    bridge: PlayerBridge,
    live_video_state: Option<LiveVideoState>,
    last_drag_seek_at: Option<f64>,
    #[cfg(test)]
    player_resolve_count: Arc<AtomicUsize>,
    #[cfg(test)]
    player_resolve_threads: Arc<Mutex<Vec<std::thread::ThreadId>>>,
    #[cfg(test)]
    prune_threads: Arc<Mutex<Vec<std::thread::ThreadId>>>,
    #[cfg(test)]
    test_backend_override: Option<Result<ResolvedBackend, ReplayLaunchError>>,
    #[cfg(test)]
    test_live_state_override: bool,
}

/// Player selection parameters passed to `ReplayCoordinator::launch_or_seek`.
pub(crate) struct ReplayPlayerConfig<'a> {
    pub kind: ReplayPlayerKind,
    pub custom_exe: Option<&'a str>,
    pub custom_args: &'a str,
}

impl ReplayCoordinator {
    pub(crate) fn spawn(
        ctx: egui::Context,
        native_dir: Option<PathBuf>,
        wr_dir: Option<PathBuf>,
        data_dir: PathBuf,
        watch_mtime: bool,
        player_kind: ReplayPlayerKind,
        player_custom_exe: Option<String>,
    ) -> Self {
        let (req_tx, req_rx) = mpsc::channel::<ReplayWorkerReq>();
        let (res_tx, res_rx) = mpsc::channel::<ReplayWorkerRes>();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_worker = Arc::clone(&stop);
        let ctx_worker = ctx.clone();
        #[cfg(test)]
        let player_resolve_count = Arc::new(AtomicUsize::new(0));
        #[cfg(test)]
        let resolve_count_worker = Arc::clone(&player_resolve_count);
        #[cfg(test)]
        let player_resolve_threads = Arc::new(Mutex::new(Vec::new()));
        #[cfg(test)]
        let resolve_threads_worker = Arc::clone(&player_resolve_threads);
        #[cfg(test)]
        let prune_threads = Arc::new(Mutex::new(Vec::new()));
        #[cfg(test)]
        let prune_threads_worker = Arc::clone(&prune_threads);

        let handle =
            std::thread::Builder::new()
                .name("replays".into())
                .spawn(move || {
                    let mut active_native: Option<PathBuf> = None;
                    let mut active_legacy_native: Option<PathBuf> = None;
                    let mut active_wr: Option<PathBuf> = None;
                    let mut last_mtimes: (
                        Option<SystemTime>,
                        Option<SystemTime>,
                        Option<SystemTime>,
                    ) = (None, None, None);
                    let mut last_check = Instant::now();
                    let mut auto_gen: u64 = 0;

                    type PendingDirsSet = (u64, Option<PathBuf>, Option<PathBuf>, Option<PathBuf>);
                    while !stop_worker.load(Ordering::Acquire) {
                        let mut pending_set: Option<PendingDirsSet> = None;
                        let mut pending_rescan: Option<u64> = None;
                        let mut pending_player: Option<(u64, ReplayPlayerKind, Option<String>)> =
                            None;
                        let mut pending_prunes: Vec<PruneNativeJob> = Vec::new();
                        let mut ingest = |req: ReplayWorkerReq| match req {
                            ReplayWorkerReq::SetDirs {
                                gen_id,
                                native_dir,
                                legacy_native_dir,
                                wr_dir,
                            } => {
                                pending_set = Some((gen_id, native_dir, legacy_native_dir, wr_dir));
                                pending_rescan = None;
                            }
                            ReplayWorkerReq::Rescan { gen_id } => {
                                if let Some((ref mut g, _, _, _)) = pending_set {
                                    *g = (*g).max(gen_id);
                                } else {
                                    pending_rescan = Some(gen_id);
                                }
                            }
                            ReplayWorkerReq::ResolvePlayer {
                                gen_id,
                                kind,
                                custom_exe,
                            } => {
                                pending_player = Some((gen_id, kind, custom_exe));
                            }
                            ReplayWorkerReq::PruneNative(job) => {
                                pending_prunes.push(job);
                            }
                        };

                        match req_rx.recv_timeout(Duration::from_millis(200)) {
                            Ok(first) => {
                                ingest(first);
                                while let Ok(next) = req_rx.try_recv() {
                                    ingest(next);
                                }
                            }
                            Err(mpsc::RecvTimeoutError::Timeout) => {}
                            Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        }

                        if stop_worker.load(Ordering::Acquire) {
                            break;
                        }

                        if let Some((gen_id, kind, custom_exe)) = pending_player {
                            #[cfg(test)]
                            {
                                resolve_count_worker.fetch_add(1, Ordering::AcqRel);
                                resolve_threads_worker
                                    .lock()
                                    .unwrap()
                                    .push(std::thread::current().id());
                            }
                            let result = replay_bridge::resolve_player_backend_with_data_dir(
                                kind,
                                custom_exe.as_deref(),
                                &data_dir,
                            );
                            if res_tx
                                .send(ReplayWorkerRes::PlayerResolved { gen_id, result })
                                .is_err()
                            {
                                break;
                            }
                            ctx_worker.request_repaint();
                        }

                        if stop_worker.load(Ordering::Acquire) {
                            break;
                        }

                        // F4: Execute queued native FIFO prune requests off the UI thread BEFORE any
                        // coalesced scan so the subsequent scan observes post-prune disk state.
                        for job in pending_prunes {
                            #[cfg(test)]
                            {
                                prune_threads_worker
                                    .lock()
                                    .unwrap()
                                    .push(std::thread::current().id());
                            }
                            let dir_refs: Vec<&Path> =
                                job.dirs.iter().map(PathBuf::as_path).collect();
                            let prune_res =
                                match engine::local_replays::prune_native_recordings_in_dirs(
                                    &dir_refs,
                                    job.cap_bytes,
                                    &job.pinned_stems,
                                    job.active_video.as_deref(),
                                ) {
                                    Ok(o) => Ok(o),
                                    // C2: Treat NotFound as zero usage before first recording creates folder.
                                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                                        Ok(engine::local_replays::PruneOutcome::default())
                                    }
                                    Err(e) => Err(e.to_string()),
                                };
                            let completion = NativePruneCompletion {
                                cap_bytes: job.cap_bytes,
                                result: prune_res,
                                truncated_by_safety_cap: job.truncated_by_safety_cap,
                                announce_if_clean: job.announce_if_clean,
                            };
                            if res_tx
                                .send(ReplayWorkerRes::PrunedNative {
                                    gen_id: job.gen_id,
                                    completion,
                                })
                                .is_err()
                            {
                                stop_worker.store(true, Ordering::Release);
                                break;
                            }
                            ctx_worker.request_repaint();
                        }

                        if stop_worker.load(Ordering::Acquire) {
                            break;
                        }

                        let scan_current =
                            |native: Option<&Path>, legacy: Option<&Path>, wr: Option<&Path>| {
                                let mut native_roots: Vec<&Path> = Vec::with_capacity(2);
                                if let Some(d) = native {
                                    native_roots.push(d);
                                }
                                if let Some(d) = legacy {
                                    native_roots.push(d);
                                }
                                engine::local_replays::scan_dirs_multi(&native_roots, wr)
                            };

                        if let Some((gen_id, new_native, new_legacy, new_wr)) = pending_set {
                            active_native = new_native;
                            active_legacy_native = new_legacy;
                            active_wr = new_wr;
                            last_check = Instant::now();
                            if active_native.is_none()
                                && active_legacy_native.is_none()
                                && active_wr.is_none()
                            {
                                last_mtimes = (None, None, None);
                                if res_tx.send(ReplayWorkerRes::Cleared { gen_id }).is_err() {
                                    break;
                                }
                                ctx_worker.request_repaint();
                            } else {
                                last_mtimes = (
                                    active_native.as_deref().and_then(dir_modified_time),
                                    active_legacy_native.as_deref().and_then(dir_modified_time),
                                    active_wr.as_deref().and_then(dir_modified_time),
                                );
                                let result = scan_current(
                                    active_native.as_deref(),
                                    active_legacy_native.as_deref(),
                                    active_wr.as_deref(),
                                );
                                if res_tx
                                    .send(ReplayWorkerRes::Scanned { gen_id, result })
                                    .is_err()
                                {
                                    break;
                                }
                                ctx_worker.request_repaint();
                            }
                            continue;
                        }

                        if let Some(gen_id) = pending_rescan {
                            last_check = Instant::now();
                            if active_native.is_none()
                                && active_legacy_native.is_none()
                                && active_wr.is_none()
                            {
                                if res_tx.send(ReplayWorkerRes::Cleared { gen_id }).is_err() {
                                    break;
                                }
                            } else {
                                last_mtimes = (
                                    active_native.as_deref().and_then(dir_modified_time),
                                    active_legacy_native.as_deref().and_then(dir_modified_time),
                                    active_wr.as_deref().and_then(dir_modified_time),
                                );
                                let result = scan_current(
                                    active_native.as_deref(),
                                    active_legacy_native.as_deref(),
                                    active_wr.as_deref(),
                                );
                                if res_tx
                                    .send(ReplayWorkerRes::Scanned { gen_id, result })
                                    .is_err()
                                {
                                    break;
                                }
                                ctx_worker.request_repaint();
                            }
                            continue;
                        }

                        if watch_mtime
                            && last_check.elapsed() >= REPLAY_MTIME_POLL_INTERVAL
                            && (active_native.is_some()
                                || active_legacy_native.is_some()
                                || active_wr.is_some())
                        {
                            last_check = Instant::now();
                            let cur_mtimes = (
                                active_native.as_deref().and_then(dir_modified_time),
                                active_legacy_native.as_deref().and_then(dir_modified_time),
                                active_wr.as_deref().and_then(dir_modified_time),
                            );
                            if cur_mtimes != last_mtimes {
                                last_mtimes = cur_mtimes;
                                let result = scan_current(
                                    active_native.as_deref(),
                                    active_legacy_native.as_deref(),
                                    active_wr.as_deref(),
                                );
                                auto_gen = auto_gen.wrapping_add(1);
                                if res_tx
                                    .send(ReplayWorkerRes::Scanned { gen_id: 0, result })
                                    .is_err()
                                {
                                    break;
                                }
                                ctx_worker.request_repaint();
                            }
                        }
                    }
                })
                .ok();

        let on_ipc_event: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            ctx.request_repaint();
        });

        let mut coord = Self {
            native_dir: None,
            legacy_native_dir: None,
            wr_dir: None,
            index: Arc::new(ReplayIndex::default()),
            matched: HashMap::new(),
            diagnostics: ReplayScanDiagnostics::default(),
            native_error: None,
            wr_error: None,
            index_gen: 0,
            replay_gen: 0,
            matched_index_gen: u64::MAX,
            matched_report_gen: u64::MAX,
            next_scan_gen: 0,
            pending_scan_gen: 0,
            completed_scan_gen: 0,
            player_kind,
            player_custom_exe: player_custom_exe.clone(),
            cached_backend: None,
            next_player_gen: 0,
            pending_player_gen: 0,
            completed_player_gen: 0,
            next_prune_gen: 0,
            pending_prune_gen: 0,
            completed_prune_gen: 0,
            pending_prune_completions: Vec::new(),
            pending_launch: None,
            req_tx: Some(req_tx),
            res_rx,
            stop,
            handle,
            bridge: PlayerBridge::new(on_ipc_event),
            live_video_state: None,
            last_drag_seek_at: None,
            #[cfg(test)]
            player_resolve_count,
            #[cfg(test)]
            player_resolve_threads,
            #[cfg(test)]
            prune_threads,
            #[cfg(test)]
            test_backend_override: None,
            #[cfg(test)]
            test_live_state_override: false,
        };
        coord.request_resolve_player(player_kind, player_custom_exe);
        if native_dir.is_some() || wr_dir.is_some() {
            coord.set_dirs(native_dir, wr_dir);
        }
        coord
    }

    /// Schedule off-UI-thread player backend detection / validation on the `"replays"` worker.
    pub(crate) fn request_resolve_player(
        &mut self,
        kind: ReplayPlayerKind,
        custom_exe: Option<String>,
    ) {
        self.player_kind = kind;
        self.player_custom_exe = custom_exe.clone();
        self.next_player_gen = self.next_player_gen.wrapping_add(1).max(1);
        let gen_id = self.next_player_gen;
        self.pending_player_gen = gen_id;
        if let Some(tx) = &self.req_tx {
            let _ = tx.send(ReplayWorkerReq::ResolvePlayer {
                gen_id,
                kind,
                custom_exe,
            });
        }
    }

    /// Refresh player backend detection immediately after a managed `mpv` install or uninstall.
    pub(crate) fn refresh_player_after_install(&mut self) {
        self.request_resolve_player(self.player_kind, self.player_custom_exe.clone());
    }

    /// Stop any active `mpv` IPC session (called before uninstalling managed `mpv`).
    pub(crate) fn stop_mpv_session(&mut self) {
        self.bridge.shutdown();
        self.live_video_state = None;
    }

    pub(crate) fn set_dirs(&mut self, native_dir: Option<PathBuf>, wr_dir: Option<PathBuf>) {
        let legacy = self.legacy_native_dir.clone();
        self.set_dirs_with_legacy(native_dir, legacy, wr_dir);
    }

    pub(crate) fn set_dirs_with_legacy(
        &mut self,
        native_dir: Option<PathBuf>,
        legacy_native_dir: Option<PathBuf>,
        wr_dir: Option<PathBuf>,
    ) {
        self.native_dir = native_dir.clone();
        self.legacy_native_dir = legacy_native_dir.clone();
        self.wr_dir = wr_dir.clone();
        self.next_scan_gen = self.next_scan_gen.wrapping_add(1).max(1);
        let gen_id = self.next_scan_gen;
        self.pending_scan_gen = gen_id;
        if native_dir.is_none() && legacy_native_dir.is_none() && wr_dir.is_none() {
            self.index = Arc::new(ReplayIndex::default());
            self.matched.clear();
            self.diagnostics = ReplayScanDiagnostics::default();
            self.native_error = None;
            self.wr_error = None;
            self.index_gen = self.index_gen.wrapping_add(1);
            self.replay_gen = self.replay_gen.wrapping_add(1);
            self.completed_scan_gen = gen_id;
        }
        if let Some(tx) = &self.req_tx {
            let _ = tx.send(ReplayWorkerReq::SetDirs {
                gen_id,
                native_dir,
                legacy_native_dir,
                wr_dir,
            });
        }
    }

    pub(crate) fn set_native_and_legacy_dirs(
        &mut self,
        native_dir: Option<PathBuf>,
        legacy_native_dir: Option<PathBuf>,
    ) {
        let wr_dir = self.wr_dir.clone();
        self.set_dirs_with_legacy(native_dir, legacy_native_dir, wr_dir);
    }

    pub(crate) fn set_dir(&mut self, wr_dir: Option<PathBuf>) {
        let native_dir = self.native_dir.clone();
        let legacy_native_dir = self.legacy_native_dir.clone();
        self.set_dirs_with_legacy(native_dir, legacy_native_dir, wr_dir);
    }

    pub(crate) fn request_rescan(&mut self) {
        self.request_resolve_player(self.player_kind, self.player_custom_exe.clone());
        if self.native_dir.is_none() && self.legacy_native_dir.is_none() && self.wr_dir.is_none() {
            return;
        }
        self.next_scan_gen = self.next_scan_gen.wrapping_add(1).max(1);
        let gen_id = self.next_scan_gen;
        self.pending_scan_gen = gen_id;
        if let Some(tx) = &self.req_tx {
            let _ = tx.send(ReplayWorkerReq::Rescan { gen_id });
        }
    }

    /// Schedule an off-UI-thread native FIFO storage-cap prune on the `"replays"` worker (`F4`).
    pub(crate) fn request_prune_native(
        &mut self,
        dirs: Vec<PathBuf>,
        cap_bytes: u64,
        pinned_stems: BTreeSet<String>,
        active_video: Option<PathBuf>,
        truncated_by_safety_cap: bool,
        announce_if_clean: bool,
    ) {
        self.next_prune_gen = self.next_prune_gen.wrapping_add(1).max(1);
        let gen_id = self.next_prune_gen;
        self.pending_prune_gen = gen_id;
        if let Some(tx) = &self.req_tx {
            let _ = tx.send(ReplayWorkerReq::PruneNative(PruneNativeJob {
                gen_id,
                dirs,
                cap_bytes,
                pinned_stems,
                active_video,
                truncated_by_safety_cap,
                announce_if_clean,
            }));
        }
    }

    /// Drain completed asynchronous native prune outcomes produced by the `"replays"` worker (`F4`).
    pub(crate) fn drain_prune_completions(&mut self) -> Vec<NativePruneCompletion> {
        std::mem::take(&mut self.pending_prune_completions)
    }

    pub(crate) fn is_scan_idle(&self) -> bool {
        self.completed_scan_gen >= self.pending_scan_gen
            && self.completed_player_gen >= self.pending_player_gen
            && self.completed_prune_gen >= self.pending_prune_gen
    }

    pub(crate) fn replay_gen(&self) -> u64 {
        self.replay_gen
    }

    pub(crate) fn diagnostics(&self) -> &ReplayScanDiagnostics {
        &self.diagnostics
    }

    pub(crate) fn native_error(&self) -> Option<&str> {
        self.native_error.as_deref()
    }

    pub(crate) fn wr_error(&self) -> Option<&str> {
        self.wr_error.as_deref()
    }

    pub(crate) fn matched_for(&self, match_id: &str) -> Option<&MatchedReplay> {
        self.matched.get(match_id)
    }

    /// Resolve the provenance (`ReplaySource`) of an indexed replay stem (`C4`).
    pub(crate) fn source_for_stem(&self, stem_key: &str) -> Option<ReplaySource> {
        let key = crate::paths::normalize_replay_stem_key(stem_key);
        self.index
            .replays
            .iter()
            .find(|r| r.stem_key == key)
            .map(|r| r.source)
    }

    /// Compute in-memory native storage usage stats from the latest indexed scan (zero UI-thread I/O).
    pub(crate) fn compute_native_storage_stats(
        &self,
        cap_bytes: u64,
        extra_pinned_stems: &BTreeSet<String>,
    ) -> RecordingStorageStats {
        let mut total_bytes = 0u64;
        let mut pinned_bytes = 0u64;
        let mut unpinned_bytes = 0u64;
        let mut native_count = 0usize;
        let mut pinned_count = 0usize;
        for r in &self.index.replays {
            if r.source != ReplaySource::NemPvPCoach {
                continue;
            }
            native_count += 1;
            total_bytes = total_bytes.saturating_add(r.file_size_bytes);
            if r.pinned || extra_pinned_stems.contains(&r.stem_key) {
                pinned_count += 1;
                pinned_bytes = pinned_bytes.saturating_add(r.file_size_bytes);
            } else {
                unpinned_bytes = unpinned_bytes.saturating_add(r.file_size_bytes);
            }
        }
        RecordingStorageStats {
            total_bytes,
            pinned_bytes,
            unpinned_bytes,
            cap_bytes,
            native_count,
            pinned_count,
            cap_exceeded_by_pinned: pinned_bytes > cap_bytes,
        }
    }

    /// Path of the video currently open in a live `mpv` IPC session (protects it during FIFO pruning).
    pub(crate) fn active_video_path(&self) -> Option<&Path> {
        self.live_video_state
            .as_ref()
            .filter(|s| s.connected)
            .map(|s| s.video_path.as_path())
    }

    pub(crate) fn is_mpv_connected(&self) -> bool {
        self.live_video_state.as_ref().is_some_and(|s| s.connected)
            || self.bridge.is_mpv_connected()
    }

    pub(crate) fn live_video_state(&self) -> Option<&LiveVideoState> {
        self.live_video_state.as_ref()
    }

    /// Read the cached player backend resolved on the background worker thread.
    /// Strictly in-memory: performs ZERO filesystem or `PATH` probing on the UI thread (`F3`).
    pub(crate) fn cached_backend(&self) -> Option<&Result<ResolvedBackend, ReplayLaunchError>> {
        #[cfg(test)]
        if let Some(over) = &self.test_backend_override {
            return Some(over);
        }
        self.cached_backend.as_ref()
    }

    #[cfg(test)]
    pub(crate) fn player_resolve_count_for_test(&self) -> usize {
        self.player_resolve_count.load(Ordering::Acquire)
    }

    #[cfg(test)]
    pub(crate) fn player_resolve_threads_for_test(&self) -> Vec<std::thread::ThreadId> {
        self.player_resolve_threads.lock().unwrap().clone()
    }

    #[cfg(test)]
    pub(crate) fn prune_threads_for_test(&self) -> Vec<std::thread::ThreadId> {
        self.prune_threads.lock().unwrap().clone()
    }

    /// Non-blocking poll draining background replay scans, rebuilding match links when either
    /// the replay index or `report_gen` changes, dispatching any queued launch once player
    /// resolution settles (`B2`), and draining `"mpv-ipc"` live playback status.
    pub(crate) fn poll(
        &mut self,
        matches: &[Arc<Match>],
        report_gen: u64,
        current_match: Option<&Arc<Match>>,
        offset_for_stem: impl Fn(&str) -> i32,
    ) -> Option<Result<LaunchOutcome, ReplayLaunchError>> {
        let mut index_changed = false;
        let mut player_updated = false;
        while let Ok(msg) = self.res_rx.try_recv() {
            match msg {
                ReplayWorkerRes::Scanned { gen_id, result } => {
                    if gen_id > 0 {
                        self.completed_scan_gen = self.completed_scan_gen.max(gen_id);
                    }
                    self.diagnostics = result.index.diagnostics.clone();
                    self.index = Arc::new(result.index);
                    self.native_error = result.native_error;
                    self.wr_error = result.wr_error;
                    self.index_gen = self.index_gen.wrapping_add(1);
                    index_changed = true;
                }
                ReplayWorkerRes::Cleared { gen_id } => {
                    if gen_id > 0 {
                        self.completed_scan_gen = self.completed_scan_gen.max(gen_id);
                    }
                    self.index = Arc::new(ReplayIndex::default());
                    self.diagnostics = ReplayScanDiagnostics::default();
                    self.native_error = None;
                    self.wr_error = None;
                    self.index_gen = self.index_gen.wrapping_add(1);
                    index_changed = true;
                }
                ReplayWorkerRes::PlayerResolved { gen_id, result } => {
                    self.completed_player_gen = self.completed_player_gen.max(gen_id);
                    if gen_id >= self.pending_player_gen {
                        self.cached_backend = Some(result);
                        player_updated = true;
                    }
                }
                ReplayWorkerRes::PrunedNative { gen_id, completion } => {
                    self.completed_prune_gen = self.completed_prune_gen.max(gen_id);
                    self.pending_prune_completions.push(completion);
                }
            }
        }

        let mut queued_launch_outcome = None;
        if player_updated
            && self.completed_player_gen >= self.pending_player_gen
            && let Some(pending) = self.pending_launch.take()
            && let Some(backend_res) = self.cached_backend().cloned()
        {
            queued_launch_outcome = Some(self.dispatch_with_backend(
                backend_res,
                pending.kind,
                pending.custom_exe.as_deref(),
                &pending.custom_args,
                &pending.video_path,
                pending.target_ms,
                pending.play_mode,
                pending.loop_action,
                pending.speed,
                false,
            ));
        }

        if index_changed
            || self.matched_index_gen != self.index_gen
            || self.matched_report_gen != report_gen
        {
            self.rebuild_matches(matches, report_gen);
        }

        let _ = self.bridge.poll_ipc();
        #[cfg(test)]
        let keep_test_live = self.test_live_state_override;
        #[cfg(not(test))]
        let keep_test_live = false;

        if !keep_test_live {
            self.live_video_state = self.bridge.live_video_state().cloned();
        }

        if let Some(live) = self.live_video_state.as_mut() {
            live.mapped_round = current_match
                .and_then(|m| self.matched.get(&m.id).map(|mr| (m, mr)))
                .filter(|(_, mr)| mr.replay.video_path == live.video_path)
                .and_then(|(m, mr)| {
                    let offset = offset_for_stem(&mr.replay.stem_key);
                    engine::local_replays::inverse_map_video_ms(
                        &mr.replay,
                        &m.rounds,
                        live.pos_ms as i64,
                        offset,
                    )
                });
        }
        queued_launch_outcome
    }

    fn rebuild_matches(&mut self, matches: &[Arc<Match>], report_gen: u64) {
        self.matched.clear();
        for m in matches {
            if let Some(mr) = engine::local_replays::match_replay_for_match(&self.index, m) {
                self.matched.insert(m.id.clone(), mr);
            }
        }
        self.diagnostics.matched = self.matched.len();
        self.matched_index_gen = self.index_gen;
        self.matched_report_gen = report_gen;
        self.replay_gen = self.replay_gen.wrapping_add(1);
    }

    #[allow(clippy::too_many_arguments)]
    fn dispatch_with_backend(
        &mut self,
        backend_res: Result<ResolvedBackend, ReplayLaunchError>,
        kind: ReplayPlayerKind,
        custom_exe: Option<&str>,
        custom_args: &str,
        video_path: &Path,
        target_ms: u64,
        play_mode: PlayMode,
        loop_action: LoopAction,
        speed: Option<ReplaySpeed>,
        requeue_on_unavailable: bool,
    ) -> Result<LaunchOutcome, ReplayLaunchError> {
        let backend = match backend_res {
            Ok(b) => b,
            Err(err) => {
                if requeue_on_unavailable {
                    self.request_resolve_player(kind, custom_exe.map(ToOwned::to_owned));
                }
                return Err(err);
            }
        };
        let res = self.bridge.launch_or_seek_with_options(
            &backend,
            video_path,
            target_ms,
            custom_args,
            play_mode,
            loop_action,
            speed,
        );
        if matches!(res, Err(ReplayLaunchError::SpawnFailed(_))) {
            self.request_resolve_player(kind, custom_exe.map(ToOwned::to_owned));
        }
        res
    }

    /// Compatibility wrapper delegating to `launch_or_seek_with_options` with
    /// `PlayMode::Preserve`, `LoopAction::Clear`, and `speed: None`.
    #[cfg(test)]
    pub(crate) fn launch_or_seek(
        &mut self,
        cfg: ReplayPlayerConfig<'_>,
        video_path: &Path,
        target_ms: u64,
        is_drag: bool,
        now: f64,
    ) -> Result<Option<LaunchOutcome>, ReplayLaunchError> {
        self.launch_or_seek_with_options(
            cfg,
            video_path,
            target_ms,
            PlayMode::Preserve,
            LoopAction::Clear,
            None,
            is_drag,
            now,
        )
    }

    /// Launch or seek `video_path` at `target_ms` with explicit `PlayMode`, atomic `LoopAction`,
    /// and optional `ReplaySpeed`, enforcing the `100 ms` (~10 Hz) drag-seek gate.
    /// Strictly non-blocking (`B2`): NEVER calls `resolve_player_backend` on the UI thread; if
    /// resolution is pending or uncached, queues `pending_launch` for dispatch in `poll()`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn launch_or_seek_with_options(
        &mut self,
        cfg: ReplayPlayerConfig<'_>,
        video_path: &Path,
        target_ms: u64,
        play_mode: PlayMode,
        loop_action: LoopAction,
        speed: Option<ReplaySpeed>,
        is_drag: bool,
        now: f64,
    ) -> Result<Option<LaunchOutcome>, ReplayLaunchError> {
        if is_drag {
            if self
                .last_drag_seek_at
                .is_some_and(|last| (now - last) < REPLAY_DRAG_SEEK_THROTTLE_S)
            {
                return Ok(None);
            }
            self.last_drag_seek_at = Some(now);
        } else {
            self.last_drag_seek_at = None;
        }

        #[cfg(test)]
        let has_test_override = self.test_backend_override.is_some();
        #[cfg(not(test))]
        let has_test_override = false;

        let cache_ready = has_test_override
            || (self.completed_player_gen >= self.pending_player_gen
                && self.cached_backend.is_some()
                && self.player_kind == cfg.kind
                && self.player_custom_exe.as_deref() == cfg.custom_exe);

        if !cache_ready {
            if self.completed_player_gen >= self.pending_player_gen
                || self.player_kind != cfg.kind
                || self.player_custom_exe.as_deref() != cfg.custom_exe
            {
                self.request_resolve_player(cfg.kind, cfg.custom_exe.map(ToOwned::to_owned));
            }
            self.pending_launch = Some(PendingLaunch {
                kind: cfg.kind,
                custom_exe: cfg.custom_exe.map(ToOwned::to_owned),
                custom_args: cfg.custom_args.to_string(),
                video_path: video_path.to_path_buf(),
                target_ms,
                play_mode,
                loop_action,
                speed,
            });
            return Ok(None);
        }

        self.pending_launch = None;
        let backend_res = self
            .cached_backend()
            .cloned()
            .expect("cache_ready guarantees cached_backend is Some");
        self.dispatch_with_backend(
            backend_res,
            cfg.kind,
            cfg.custom_exe,
            cfg.custom_args,
            video_path,
            target_ms,
            play_mode,
            loop_action,
            speed,
            true,
        )
        .map(Some)
    }

    pub(crate) fn toggle_pause(&mut self) -> bool {
        let toggled = self.bridge.toggle_pause();
        #[cfg(test)]
        if toggled && self.test_live_state_override {
            self.live_video_state = self.bridge.live_video_state().cloned();
        }
        toggled
    }

    pub(crate) fn set_loop(&mut self, action: LoopAction) -> bool {
        self.bridge.set_loop(action)
    }

    pub(crate) fn set_speed(&mut self, speed: ReplaySpeed) -> bool {
        self.bridge.set_speed(speed)
    }

    pub(crate) fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.req_tx = None;
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
        self.bridge.shutdown();
        self.live_video_state = None;
    }

    #[cfg(test)]
    pub(crate) fn set_launcher_for_test(&mut self, launcher: Arc<dyn ProcessLauncher>) {
        self.bridge.set_launcher_for_test(launcher);
    }

    #[cfg(test)]
    pub(crate) fn set_live_video_state_for_test(&mut self, state: Option<LiveVideoState>) {
        self.test_live_state_override = state.is_some();
        self.live_video_state = state.clone();
        self.bridge.set_live_video_state_for_test(state);
    }

    #[cfg(test)]
    pub(crate) fn set_resolved_backend_for_test(
        &mut self,
        backend: Option<Result<ResolvedBackend, ReplayLaunchError>>,
    ) {
        self.test_backend_override = backend;
    }

    #[cfg(test)]
    pub(crate) fn recorded_ipc_commands_for_test(&self) -> &[String] {
        self.bridge.recorded_ipc_commands()
    }
}

impl Drop for ReplayCoordinator {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Summary of events drained from `RecorderCoordinator::poll`.
#[derive(Default)]
pub(crate) struct RecorderPollOutcome {
    pub(crate) finished_recordings: Vec<(PathBuf, PathBuf, bool, f64)>,
    pub(crate) warnings: Vec<String>,
    pub(crate) errors: Vec<String>,
    pub(crate) mpv_just_installed: Option<InstalledMpvInfo>,
}

/// Off-UI-thread coordinator owning the `"rec-trigger"` recording worker and managed `mpv v0.42.0`
/// sidecar installer (`ADR-0007`, `ADR-0008`).
pub(crate) struct RecorderCoordinator {
    ctx: egui::Context,
    data_dir: PathBuf,
    worker: Option<RecorderWorker>,
    status: RecorderStatus,
    capability: Option<CaptureCapability>,
    mpv_worker: Option<MpvInstallerWorker>,
    mpv_status: MpvInstallStatus,
    storage_stats: RecordingStorageStats,
    #[cfg(test)]
    test_status_override: Option<RecorderStatus>,
    #[cfg(test)]
    test_storage_override: Option<RecordingStorageStats>,
    #[cfg(test)]
    test_mpv_override: Option<MpvInstallStatus>,
    #[cfg(test)]
    test_finished_recordings: Vec<(PathBuf, PathBuf, bool, f64)>,
}

impl RecorderCoordinator {
    pub(crate) fn spawn(
        ctx: egui::Context,
        data_dir: PathBuf,
        initial_config: RecorderConfig,
        initial_logs_dir: Option<PathBuf>,
        cap_bytes: u64,
        spawn_live_worker: bool,
    ) -> Self {
        let initial_mpv = match mpv_installer::detect_installed_mpv(&data_dir) {
            Some(info) => MpvInstallStatus::Installed(info),
            None => MpvInstallStatus::Idle,
        };
        let initial_status = if initial_config.enabled {
            RecorderStatus::Idle {
                capability: CaptureCapability::Hardware {
                    adapter: "Detecting…".to_string(),
                },
            }
        } else {
            RecorderStatus::Disabled
        };

        let worker = if spawn_live_worker {
            let wake_ctx = ctx.clone();
            RecorderWorker::spawn(
                recorder::platform_capture_backend(),
                recorder::platform_window_finder(),
                recorder::platform_disk_space_probe(),
                RecorderTiming::default(),
                initial_config,
                initial_logs_dir,
                move || wake_ctx.request_repaint(),
            )
            .ok()
        } else {
            None
        };

        Self {
            ctx,
            data_dir,
            worker,
            status: initial_status,
            capability: None,
            mpv_worker: None,
            mpv_status: initial_mpv,
            storage_stats: RecordingStorageStats {
                cap_bytes,
                ..RecordingStorageStats::default()
            },
            #[cfg(test)]
            test_status_override: None,
            #[cfg(test)]
            test_storage_override: None,
            #[cfg(test)]
            test_mpv_override: None,
            #[cfg(test)]
            test_finished_recordings: Vec::new(),
        }
    }

    pub(crate) fn update_config(&mut self, cfg: RecorderConfig) {
        if !cfg.enabled {
            self.status = RecorderStatus::Disabled;
        }
        if let Some(w) = &self.worker {
            w.send(RecorderCmd::UpdateConfig(cfg));
        }
    }

    pub(crate) fn set_logs_dir(&mut self, logs: Option<PathBuf>) {
        if let Some(w) = &self.worker {
            w.send(RecorderCmd::SetLogsDir(logs));
        }
    }

    pub(crate) fn status(&self) -> &RecorderStatus {
        #[cfg(test)]
        if let Some(s) = &self.test_status_override {
            return s;
        }
        &self.status
    }

    pub(crate) fn capability(&self) -> Option<&CaptureCapability> {
        self.capability.as_ref()
    }

    pub(crate) fn storage_stats(&self) -> &RecordingStorageStats {
        #[cfg(test)]
        if let Some(s) = &self.test_storage_override {
            return s;
        }
        &self.storage_stats
    }

    pub(crate) fn set_storage_stats(&mut self, stats: RecordingStorageStats) {
        self.storage_stats = stats;
    }

    pub(crate) fn mpv_status(&self) -> &MpvInstallStatus {
        #[cfg(test)]
        if let Some(s) = &self.test_mpv_override {
            return s;
        }
        &self.mpv_status
    }

    pub(crate) fn start_mpv_install(&mut self) {
        if matches!(
            self.mpv_status,
            MpvInstallStatus::Downloading { .. } | MpvInstallStatus::Verifying
        ) {
            return;
        }
        if let Some(mut prev) = self.mpv_worker.take() {
            prev.cancel_and_join();
        }
        let wake_ctx = self.ctx.clone();
        match MpvInstallerWorker::spawn(self.data_dir.clone(), move || wake_ctx.request_repaint()) {
            Ok(w) => {
                self.mpv_worker = Some(w);
                self.mpv_status = MpvInstallStatus::Downloading {
                    downloaded_bytes: 0,
                    total_bytes: Some(mpv_installer::PINNED_MPV_SIZE_BYTES),
                };
            }
            Err(e) => {
                self.mpv_status = MpvInstallStatus::Error(e.to_string());
            }
        }
    }

    pub(crate) fn cancel_mpv_install(&mut self) {
        if let Some(w) = &self.mpv_worker {
            w.cancel();
        }
        self.mpv_status = MpvInstallStatus::Idle;
    }

    pub(crate) fn retry_mpv_install(&mut self) {
        self.mpv_status = MpvInstallStatus::Idle;
        self.start_mpv_install();
    }

    pub(crate) fn mark_mpv_uninstalled(&mut self) {
        if let Some(mut w) = self.mpv_worker.take() {
            w.cancel_and_join();
        }
        self.mpv_status = MpvInstallStatus::Idle;
    }

    pub(crate) fn poll(&mut self) -> RecorderPollOutcome {
        let mut out = RecorderPollOutcome::default();

        if let Some(w) = &self.worker {
            while let Some(ev) = w.try_recv_event() {
                match ev {
                    RecorderEvent::StatusChanged(status) => {
                        if let RecorderStatus::Idle { ref capability } = status {
                            self.capability = Some(capability.clone());
                        }
                        self.status = status;
                    }
                    RecorderEvent::RecordingFinished {
                        video_path,
                        sidecar_path,
                        truncated_by_safety_cap,
                        duration_s,
                    } => {
                        out.finished_recordings.push((
                            video_path,
                            sidecar_path,
                            truncated_by_safety_cap,
                            duration_s,
                        ));
                    }
                    RecorderEvent::Warning(msg) => out.warnings.push(msg),
                    RecorderEvent::Error(msg) => out.errors.push(msg),
                }
            }
        }

        let mut mpv_disconnected = false;
        let mut mpv_finished = false;
        if let Some(w) = &self.mpv_worker {
            loop {
                match w.poll_status() {
                    Ok(st) => {
                        if let MpvInstallStatus::Installed(ref info) = st {
                            out.mpv_just_installed = Some(info.clone());
                        }
                        self.mpv_status = st;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        mpv_disconnected = true;
                        break;
                    }
                }
            }
            mpv_finished = w.is_finished();
        }
        if mpv_disconnected || mpv_finished {
            self.mpv_worker = None;
            if matches!(
                self.mpv_status,
                MpvInstallStatus::Downloading { .. } | MpvInstallStatus::Verifying
            ) {
                self.mpv_status = MpvInstallStatus::Error(
                    "mpv download stopped unexpectedly. Please retry.".to_string(),
                );
            }
        }

        #[cfg(test)]
        if !self.test_finished_recordings.is_empty() {
            out.finished_recordings
                .append(&mut self.test_finished_recordings);
        }

        out
    }

    pub(crate) fn set_shot_rec_preview(&mut self) {
        self.status = RecorderStatus::Recording {
            started_at: Instant::now()
                .checked_sub(Duration::from_secs(84))
                .unwrap_or_else(Instant::now),
            bracket: engine::Bracket::Shuffle,
            map_id: 1911,
            round_count: 2,
            encoder: "NVENC H.264".to_string(),
        };
    }

    pub(crate) fn shutdown(&mut self) {
        if let Some(mut w) = self.worker.take() {
            w.shutdown_and_join();
        }
        if let Some(mut m) = self.mpv_worker.take() {
            m.cancel_and_join();
        }
    }

    #[cfg(test)]
    pub(crate) fn set_status_for_test(&mut self, status: RecorderStatus) {
        self.test_status_override = Some(status);
    }

    #[cfg(test)]
    pub(crate) fn set_storage_stats_for_test(&mut self, stats: RecordingStorageStats) {
        self.test_storage_override = Some(stats);
    }

    #[cfg(test)]
    pub(crate) fn set_mpv_status_for_test(&mut self, status: MpvInstallStatus) {
        self.test_mpv_override = Some(status);
    }

    #[cfg(test)]
    pub(crate) fn push_finished_recording_for_test(
        &mut self,
        video_path: PathBuf,
        sidecar_path: PathBuf,
        truncated_by_safety_cap: bool,
        duration_s: f64,
    ) {
        self.test_finished_recordings.push((
            video_path,
            sidecar_path,
            truncated_by_safety_cap,
            duration_s,
        ));
    }
}

impl Drop for RecorderCoordinator {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn view_caches_bump_report_increments_generation_and_clears_mistakes() {
        let mut caches = ViewCaches::default();
        assert_eq!(caches.report_gen(), 0);
        let r = engine::Round {
            id: "r1".into(),
            ..Default::default()
        };
        let first = caches.cached_mistakes(&r, false);
        let second = caches.cached_mistakes(&r, false);
        assert!(Rc::ptr_eq(&first, &second), "same key must reuse cached Rc");

        caches.bump_report();
        assert_eq!(caches.report_gen(), 1);
        assert!(
            caches.mistakes.is_none(),
            "bump_report must clear mistakes cache"
        );
        let after = caches.cached_mistakes(&r, false);
        assert!(!Rc::ptr_eq(&first, &after), "new report_gen must recompute");
    }

    #[test]
    fn timeline_loader_probes_source_availability_off_thread_and_populates_export_cache() {
        use crate::worker::testlog::{death, line, round_start};
        let dir = std::env::temp_dir().join(format!("mc-coord-probe-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let logs = dir.join("Logs");
        std::fs::create_dir_all(&logs).unwrap();
        let log_path = logs.join("WoWCombatLog.txt");
        let log_text = line(
            0,
            "COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7",
        ) + &round_start(10, 0)
            + &death(60, 0, true)
            + &line(70, "ARENA_MATCH_END,0,60,0,0");
        std::fs::write(&log_path, &log_text).unwrap();
        let report = engine::import(&logs, dir.join("coach.sqlite")).unwrap();
        let m = Arc::new(report.matches[0].clone());
        let keys: Vec<RoundSliceKey> = m.rounds.iter().map(RoundSliceKey::from_round).collect();

        let ctx = egui::Context::default();
        let mut loader = TimelineLoader::spawn(ctx);
        let mut exports = ExportCoordinator::new();

        assert_eq!(exports.cached_source_available(&m.id, &keys), None);
        loader.request_source_probe(&m, keys.clone(), Some(logs.clone()));

        let start = std::time::Instant::now();
        while exports.cached_source_available(&m.id, &keys).is_none() {
            loader.poll(&mut exports);
            assert!(start.elapsed() < std::time::Duration::from_secs(5));
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(exports.cached_source_available(&m.id, &keys), Some(true));

        // Invalidating cache and deleting log probes to false off-thread.
        std::fs::remove_file(&log_path).unwrap();
        exports.invalidate_source_cache();
        loader.clear_failed();
        loader.request_source_probe(&m, keys.clone(), Some(logs.clone()));
        let start = std::time::Instant::now();
        while exports.cached_source_available(&m.id, &keys).is_none() {
            loader.poll(&mut exports);
            assert!(start.elapsed() < std::time::Duration::from_secs(5));
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(exports.cached_source_available(&m.id, &keys), Some(false));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn logger_state_transitions_install_modes_skip_and_remove() {
        let dir = std::env::temp_dir().join(format!("mc-coord-logger-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let addons = dir.join("_retail_").join("Interface").join("AddOns");
        std::fs::create_dir_all(&addons).unwrap();

        let mut logger = LoggerState::new(Some(addons.clone()), false, LogModes::default());
        assert_eq!(logger.status, AddonStatus::NotInstalled);
        assert!(!logger.is_installed());

        logger.mark_skipped();
        assert_eq!(logger.status, AddonStatus::Skipped);

        logger.install_or_update(&addons).unwrap();
        assert!(logger.is_installed());
        assert!(logger.just_installed);
        assert!(!logger.skipped);

        let mut custom = logger.log_modes;
        custom.unrated_bg = true;
        assert!(logger.set_modes(custom));
        assert!(!logger.set_modes(custom), "unchanged modes return false");

        logger.remove().unwrap();
        assert_eq!(logger.status, AddonStatus::NotInstalled);
        assert!(!logger.just_installed);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn replay_coordinator_scans_off_thread_throttles_drag_and_exposes_test_seams() {
        use crate::replay_bridge::MockProcessLauncher;

        let dir = std::env::temp_dir().join(format!("mc-coord-replays-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mp4 = dir.join("2026-12-14_15-13-20_-_3v3.mp4");
        let sidecar = dir.join("2026-12-14_15-13-20_-_3v3.json");
        std::fs::write(&mp4, b"fake-mp4").unwrap();
        std::fs::write(
            &sidecar,
            r#"{"category":"3v3","zoneID":1505,"start":1797290000000,"duration":123.0,"overrun":3}"#,
        )
        .unwrap();

        let m = Arc::new(Match {
            id: "m-3v3-coord".into(),
            date: "12/14/2026 15:13:20.450-8".into(),
            bracket: engine::Bracket::Arena3v3,
            map: "Nagrand Arena".into(),
            duration_ms: 120_000,
            complete: true,
            rounds: vec![engine::Round {
                id: "r1".into(),
                date: "12/14/2026 15:13:20.450-8".into(),
                bracket: engine::Bracket::Arena3v3,
                map_id: 1505,
                duration_ms: 120_000,
                ..Default::default()
            }],
            ..Default::default()
        });
        let matches = vec![Arc::clone(&m)];

        let ctx = egui::Context::default();
        let mut coord = ReplayCoordinator::spawn(
            ctx,
            None,
            Some(dir.clone()),
            dir.clone(),
            false,
            ReplayPlayerKind::Auto,
            None,
        );
        let launcher = Arc::new(MockProcessLauncher::new());
        coord.set_launcher_for_test(launcher.clone());
        coord.set_resolved_backend_for_test(Some(Ok(ResolvedBackend::Mpv(PathBuf::from(
            "mpv.exe",
        )))));

        // Wait for background scan completion.
        let start = Instant::now();
        while !coord.is_scan_idle() {
            coord.poll(&matches, 1, Some(&m), |_| 0);
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(5));
        }
        coord.poll(&matches, 1, Some(&m), |_| 0);
        assert_eq!(coord.diagnostics().indexed, 1);
        assert_eq!(coord.diagnostics().matched, 1);
        assert!(coord.matched_for("m-3v3-coord").is_some());

        // Drag-seek throttling: 1st drag at t=1.0 launches, 2nd at t=1.05 throttles,
        // 3rd at t=1.12 fires, release (!is_drag) at t=1.14 fires immediately.
        let cfg = || ReplayPlayerConfig {
            kind: ReplayPlayerKind::Auto,
            custom_exe: None,
            custom_args: "",
        };
        let r1 = coord
            .launch_or_seek(cfg(), &mp4, 10_000, true, 1.00)
            .unwrap();
        assert!(r1.is_some());
        let r2 = coord
            .launch_or_seek(cfg(), &mp4, 15_000, true, 1.05)
            .unwrap();
        assert!(r2.is_none(), "drag seek within 100 ms must throttle");
        let r3 = coord
            .launch_or_seek(cfg(), &mp4, 20_000, true, 1.12)
            .unwrap();
        assert!(r3.is_some());
        let r4 = coord
            .launch_or_seek(cfg(), &mp4, 25_000, false, 1.14)
            .unwrap();
        assert!(r4.is_some(), "drag release must fire immediately");
        assert_eq!(
            launcher.calls().len(),
            1,
            "mpv spawns once then seeks over IPC"
        );
        // Each live seek via launch_or_seek emits seek + atomic LoopAction::Clear (ab-loop-a/b = "no") -> 3 cmds x 2 seeks = 6.
        assert_eq!(coord.recorded_ipc_commands_for_test().len(), 6);

        // N2: Exercise set_live_video_state_for_test seam and inverse round mapping.
        coord.set_live_video_state_for_test(Some(LiveVideoState {
            video_path: mp4.clone(),
            pos_ms: 30_450,
            paused: false,
            connected: true,
            mapped_round: None,
            updated_at: Instant::now(),
        }));
        coord.poll(&matches, 1, Some(&m), |_| 0);
        assert_eq!(
            coord.live_video_state().and_then(|s| s.mapped_round),
            Some((0, 30_000))
        );
        assert!(coord.toggle_pause());
        assert_eq!(coord.live_video_state().map(|s| s.paused), Some(true));

        coord.shutdown();
        assert_eq!(launcher.termination_count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn f3_cached_player_resolution_runs_off_thread_and_refreshes_on_pref_rescan_and_failure() {
        use crate::replay_bridge::MockProcessLauncher;

        let dir = std::env::temp_dir().join(format!("mc-coord-f3-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mp4 = dir.join("match.mp4");
        std::fs::write(&mp4, b"fake-mp4").unwrap();

        let ctx = egui::Context::default();
        let mut coord = ReplayCoordinator::spawn(
            ctx,
            None,
            None,
            dir.clone(),
            false,
            ReplayPlayerKind::OsDefault,
            None,
        );
        let launcher = Arc::new(MockProcessLauncher::new());
        coord.set_launcher_for_test(launcher.clone());

        let wait_idle = |c: &mut ReplayCoordinator| {
            let start = Instant::now();
            while !c.is_scan_idle() {
                c.poll(&[], 0, None, |_| 0);
                assert!(start.elapsed() < Duration::from_secs(5));
                std::thread::sleep(Duration::from_millis(5));
            }
            c.poll(&[], 0, None, |_| 0);
        };

        // 1. Initial startup resolution runs once on the background worker.
        wait_idle(&mut coord);
        assert_eq!(coord.player_resolve_count_for_test(), 1);
        assert_eq!(
            coord.cached_backend(),
            Some(&Ok(ResolvedBackend::OsDefault))
        );

        // 2. Repeated UI queries read in-memory cache ONLY (zero filesystem/PATH probes).
        for _ in 0..100 {
            assert_eq!(
                coord.cached_backend(),
                Some(&Ok(ResolvedBackend::OsDefault))
            );
        }
        assert_eq!(
            coord.player_resolve_count_for_test(),
            1,
            "F3: cached_backend() must never re-probe PATH on repeated UI reads"
        );

        // 3. Preference change refreshes off-thread once.
        coord.request_resolve_player(
            ReplayPlayerKind::Custom,
            Some(r"C:\bad\script.bat".to_string()),
        );
        wait_idle(&mut coord);
        assert_eq!(coord.player_resolve_count_for_test(), 2);
        assert!(matches!(
            coord.cached_backend(),
            Some(Err(ReplayLaunchError::UnsafeShellScript(_)))
        ));

        // 4. Explicit Rescan refreshes off-thread once.
        coord.request_rescan();
        wait_idle(&mut coord);
        assert_eq!(coord.player_resolve_count_for_test(), 3);

        // 5. Launch failure triggers background player refresh.
        coord.request_resolve_player(ReplayPlayerKind::OsDefault, None);
        wait_idle(&mut coord);
        assert_eq!(coord.player_resolve_count_for_test(), 4);
        launcher.set_fail_with(Some("simulated spawn failure".into()));
        let err = coord.launch_or_seek(
            ReplayPlayerConfig {
                kind: ReplayPlayerKind::OsDefault,
                custom_exe: None,
                custom_args: "",
            },
            &mp4,
            5_000,
            false,
            1.0,
        );
        assert!(matches!(err, Err(ReplayLaunchError::SpawnFailed(_))));
        wait_idle(&mut coord);
        assert_eq!(
            coord.player_resolve_count_for_test(),
            5,
            "F3: launch failure must trigger background player re-resolution"
        );

        coord.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn b2_launch_while_resolve_pending_never_resolves_on_ui_thread_and_dispatches_in_poll() {
        use crate::replay_bridge::MockProcessLauncher;

        let ui_thread = std::thread::current().id();
        let dir = std::env::temp_dir().join(format!("mc-coord-b2-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mp4 = dir.join("queued.mp4");
        std::fs::write(&mp4, b"fake-mp4").unwrap();

        let ctx = egui::Context::default();
        let mut coord = ReplayCoordinator::spawn(
            ctx,
            None,
            None,
            dir.clone(),
            false,
            ReplayPlayerKind::OsDefault,
            None,
        );
        let launcher = Arc::new(MockProcessLauncher::new());
        coord.set_launcher_for_test(launcher.clone());

        // Trigger a fresh pending resolve right before launching (simulating Watch/V right
        // after startup, Rescan, or preference change).
        coord.request_resolve_player(ReplayPlayerKind::OsDefault, None);
        let count_before_ui_call = coord.player_resolve_count_for_test();

        // Call launch_or_seek on the UI thread while resolution is pending:
        // must queue immediately with Ok(None) and NEVER run resolve_player_backend on UI thread.
        let immediate = coord
            .launch_or_seek(
                ReplayPlayerConfig {
                    kind: ReplayPlayerKind::OsDefault,
                    custom_exe: None,
                    custom_args: "",
                },
                &mp4,
                12_345,
                false,
                1.0,
            )
            .unwrap();
        assert!(
            immediate.is_none(),
            "B2: launch while resolve pending must queue instead of blocking UI thread"
        );
        assert!(
            launcher.calls().is_empty(),
            "B2: launch must wait until PlayerResolved arrives in poll()"
        );

        // Supersede queued launch with a newer target while still pending -> latest wins.
        let superseded = coord
            .launch_or_seek(
                ReplayPlayerConfig {
                    kind: ReplayPlayerKind::OsDefault,
                    custom_exe: None,
                    custom_args: "",
                },
                &mp4,
                54_321,
                false,
                1.1,
            )
            .unwrap();
        assert!(superseded.is_none());

        // Poll until the background worker delivers PlayerResolved and dispatches the queued launch.
        let start = Instant::now();
        let mut dispatched = None;
        while dispatched.is_none() {
            if let Some(res) = coord.poll(&[], 0, None, |_| 0) {
                dispatched = Some(res);
                break;
            }
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "B2: queued launch did not dispatch after PlayerResolved"
            );
            std::thread::sleep(Duration::from_millis(5));
        }

        assert_eq!(
            dispatched,
            Some(Ok(LaunchOutcome::OpenedWithoutSeek { target_ms: 54_321 })),
            "B2: latest queued launch must dispatch once PlayerResolved settles"
        );
        assert_eq!(launcher.calls().len(), 1);
        assert!(coord.player_resolve_count_for_test() >= count_before_ui_call);
        let threads = coord.player_resolve_threads_for_test();
        assert!(!threads.is_empty());
        assert!(
            threads.iter().all(|&tid| tid != ui_thread),
            "B2: ZERO resolve_player_backend invocations may occur on the UI thread"
        );

        coord.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn recorder_coordinator_transitions_disconnected_mpv_worker_to_error_with_retry() {
        let dir = std::env::temp_dir().join(format!(
            "nem_pvp_coach_mpv_disconnect_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let mut coord = RecorderCoordinator::spawn(
            egui::Context::default(),
            dir.clone(),
            RecorderConfig::default(),
            None,
            50 * 1024 * 1024 * 1024,
            false,
        );

        // Simulate a worker that exited abruptly without sending any terminal Installed/Idle/Error status
        // while the coordinator was in Downloading (0.0 / 27.4 MB).
        let (tx, rx) = std::sync::mpsc::channel::<MpvInstallStatus>();
        drop(tx);
        let finished_thread = std::thread::spawn(|| {});
        let _ = finished_thread.join();

        coord.mpv_worker = Some(MpvInstallerWorker::from_parts_for_test(rx, None));
        coord.mpv_status = MpvInstallStatus::Downloading {
            downloaded_bytes: 0,
            total_bytes: Some(mpv_installer::PINNED_MPV_SIZE_BYTES),
        };

        let _ = coord.poll();

        assert!(
            coord.mpv_worker.is_none(),
            "disconnected mpv worker handle must be cleared"
        );
        match coord.mpv_status() {
            MpvInstallStatus::Error(msg) => {
                assert!(
                    msg.contains("retry") || msg.contains("Retry"),
                    "disconnect error must direct user to retry, got: {msg}"
                );
            }
            other => {
                panic!("disconnected worker must transition Downloading -> Error, got: {other:?}")
            }
        }

        // Also verify Verifying -> Error on unexpected disconnect.
        let (tx2, rx2) = std::sync::mpsc::channel::<MpvInstallStatus>();
        drop(tx2);
        coord.mpv_worker = Some(MpvInstallerWorker::from_parts_for_test(rx2, None));
        coord.mpv_status = MpvInstallStatus::Verifying;
        let _ = coord.poll();
        assert!(
            matches!(coord.mpv_status(), MpvInstallStatus::Error(_)),
            "disconnected worker during Verifying must transition to Error, got: {:?}",
            coord.mpv_status()
        );

        coord.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
