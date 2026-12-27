//! Focused coordinators decomposed from `App`:
//! - `TimelineLoader`: background snapshot worker, LRU cache, failure tracking, and off-thread
//!   export source-log availability probing.
//! - `ExportCoordinator`: background `.zip` export channels, active export set, availability cache,
//!   and toast outcome translation.
//! - `LoggerState`: companion `NemPvPLogger` addon path, mode toggles, and install/update/remove state.
//! - `ViewCaches`: `report_gen` counter and cached view projections behind one `bump_report()` invariant.
use crate::{
    app::{MatchesCache, Toast, TrendsCache},
    export::{self, ExportOutcome},
    logger_addon::{self, AddonStatus},
    model,
    paths::LogModes,
};
use eframe::egui;
use engine::{Match, replay::RoundSnapshot};
use std::{
    collections::{BTreeSet, HashMap, VecDeque},
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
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
}
