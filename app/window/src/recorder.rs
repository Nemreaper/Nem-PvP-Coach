//! Cross-platform built-in gameplay recording pipeline (`ADR-0007`).
//!
//! Defines mockable capture/window/disk traits, the non-locking `"rec-trigger"` combat-log
//! watcher, the Arena / Solo Shuffle recording lifecycle state machine, and multi-instance-safe
//! orphan `.part` cleanup. Windows WGC + Media Foundation + WASAPI lives in `recorder_win.rs`.

use crate::paths::{RecordingAudioMode, RecordingModeFilter, RecordingPreset};
use engine::{
    Bracket,
    local_replays::{
        NATIVE_ANCHOR_FRAME0_QPC, NATIVE_SIDECAR_SCHEMA_VERSION, NATIVE_SIDECAR_SOURCE,
        NativeSidecar, NativeSidecarDeath, NativeSidecarPlayer, NativeSidecarShuffleSegment,
        NativeSidecarVideo, ReplayCategory, write_native_sidecar,
    },
    parse_start_fields, stamp,
};
use std::{
    collections::HashMap,
    fmt, fs,
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// WoW Arena Preparation aura spell ID (`32727`).
pub const ARENA_PREP_SPELL_ID: u32 = 32727;
/// Maximum single combat-log line length buffered by `"rec-trigger"` (`4 MiB`).
pub const MAX_LOG_LINE_BYTES: usize = 4 * 1024 * 1024;
/// Default poll interval for `"rec-trigger"` when built-in recording is enabled (`250 ms`).
pub const DEFAULT_POLL_INTERVAL: Duration = Duration::from_millis(250);
/// Default prep-room abort timeout when gates never open (`180 s`).
pub const DEFAULT_PREP_TIMEOUT: Duration = Duration::from_secs(180);
/// Default combat-log idle timeout when no exit `ZONE_CHANGE` is written (`120 s`).
pub const DEFAULT_LOG_IDLE_TIMEOUT: Duration = Duration::from_secs(120);
/// Default overrun tail after `ARENA_MATCH_END` (`3.0 s`).
pub const DEFAULT_OVERRUN_DURATION: Duration = Duration::from_secs(3);
/// Grace period after `Wow.exe` PID exits before finalizing/aborting (`5 s`).
pub const DEFAULT_PID_EXIT_GRACE: Duration = Duration::from_secs(5);
/// Minimum free disk space required on the recording volume (`2 GiB`).
pub const DEFAULT_MIN_FREE_DISK_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// Free disk check cadence while a recording is active.
const ACTIVE_DISK_CHECK_INTERVAL: Duration = Duration::from_secs(5);

/// Hardware / software / platform capture capability advertised by the active backend.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CaptureCapability {
    Hardware { adapter: String },
    SoftwareFallback { reason: String },
    UnsupportedPlatform(String),
}

impl CaptureCapability {
    pub fn is_supported(&self) -> bool {
        !matches!(self, Self::UnsupportedPlatform(_))
    }

    pub fn badge_label(&self) -> &'static str {
        match self {
            Self::Hardware { .. } => "Hardware H.264",
            Self::SoftwareFallback { .. } => "Software fallback",
            Self::UnsupportedPlatform(_) => "Windows only on macOS",
        }
    }
}

/// Error returned by a capture backend or session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CaptureError(pub String);

impl fmt::Display for CaptureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for CaptureError {}

/// Discovered `Wow.exe` capture target window (plus fallback monitor handle).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TargetWindow {
    pub hwnd: isize,
    pub pid: u32,
    pub title: String,
    pub fallback_monitor: isize,
}

/// Configuration passed into `CaptureBackend::start`.
#[derive(Clone, Debug)]
pub struct CaptureConfig {
    pub output_part_path: PathBuf,
    pub preset: RecordingPreset,
    pub audio_mode: RecordingAudioMode,
    pub target_window: Option<TargetWindow>,
}

/// Health status polled on an active capture session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CaptureHealth {
    Healthy,
    Failed(String),
}

/// Finalized capture metadata returned by `CaptureSession::stop`.
#[derive(Clone, Debug, PartialEq)]
pub struct CaptureResult {
    pub frame0_utc_ms: i64,
    pub duration_s: f64,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub encoder: String,
    pub audio: String,
}

/// Optional warning/diagnostic sink passed to `CaptureBackend::start`.
#[derive(Clone, Default)]
pub struct CaptureSink {
    warnings: Option<Sender<String>>,
}

impl CaptureSink {
    pub fn new(warnings: Sender<String>) -> Self {
        Self {
            warnings: Some(warnings),
        }
    }

    pub fn emit_warning(&self, msg: impl Into<String>) {
        if let Some(tx) = &self.warnings {
            let _ = tx.send(msg.into());
        }
    }
}

/// Cross-platform capture backend seam (`ADR-0007`).
pub trait CaptureBackend: Send + Sync {
    fn capability(&self) -> CaptureCapability;
    fn start(
        &self,
        config: CaptureConfig,
        sink: CaptureSink,
    ) -> Result<Box<dyn CaptureSession>, CaptureError>;
}

/// Active capture session returned by `CaptureBackend::start`.
pub trait CaptureSession: Send {
    fn poll_health(&mut self) -> CaptureHealth;
    fn stop(self: Box<Self>) -> Result<CaptureResult, CaptureError>;
    fn abort(self: Box<Self>);
}

/// Cross-platform WoW window & process liveness discovery seam.
pub trait WindowFinder: Send + Sync {
    fn find_wow_window(&self) -> Option<TargetWindow>;
    fn is_pid_alive(&self, pid: u32) -> bool;
}

/// Cross-platform recording volume free-space probe seam.
pub trait DiskSpaceProbe: Send + Sync {
    fn free_bytes(&self, path: &Path) -> Option<u64>;
}

/// Stub backend used on non-Windows targets (`ADR-0007`).
#[cfg(not(windows))]
pub struct UnsupportedCaptureBackend;

#[cfg(not(windows))]
impl CaptureBackend for UnsupportedCaptureBackend {
    fn capability(&self) -> CaptureCapability {
        CaptureCapability::UnsupportedPlatform(
            "Built-in recording currently supports Windows. macOS ScreenCaptureKit support is planned; WarcraftRecorder folder import works on macOS today."
                .to_string(),
        )
    }

    fn start(
        &self,
        _config: CaptureConfig,
        _sink: CaptureSink,
    ) -> Result<Box<dyn CaptureSession>, CaptureError> {
        Err(CaptureError(
            "Built-in recording is not supported on this platform.".to_string(),
        ))
    }
}

/// Fallback window finder for non-Windows platforms.
#[cfg(not(windows))]
pub struct NullWindowFinder;

#[cfg(not(windows))]
impl WindowFinder for NullWindowFinder {
    fn find_wow_window(&self) -> Option<TargetWindow> {
        None
    }

    fn is_pid_alive(&self, pid: u32) -> bool {
        pid == std::process::id()
    }
}

/// Fallback disk space probe when platform APIs are unavailable.
#[cfg(not(windows))]
pub struct NullDiskSpaceProbe;

#[cfg(not(windows))]
impl DiskSpaceProbe for NullDiskSpaceProbe {
    fn free_bytes(&self, _path: &Path) -> Option<u64> {
        None
    }
}

/// Construct the platform capture backend (`WinNativeCaptureBackend` on Windows, `UnsupportedPlatform` on macOS).
pub fn platform_capture_backend() -> Arc<dyn CaptureBackend> {
    #[cfg(windows)]
    {
        Arc::new(crate::recorder_win::WinNativeCaptureBackend)
    }
    #[cfg(not(windows))]
    {
        Arc::new(UnsupportedCaptureBackend)
    }
}

/// Construct the platform WoW window finder.
pub fn platform_window_finder() -> Arc<dyn WindowFinder> {
    #[cfg(windows)]
    {
        Arc::new(crate::recorder_win::WinWindowFinder)
    }
    #[cfg(not(windows))]
    {
        Arc::new(NullWindowFinder)
    }
}

/// Construct the platform free disk space probe.
pub fn platform_disk_space_probe() -> Arc<dyn DiskSpaceProbe> {
    #[cfg(windows)]
    {
        Arc::new(crate::recorder_win::WinDiskSpaceProbe)
    }
    #[cfg(not(windows))]
    {
        Arc::new(NullDiskSpaceProbe)
    }
}

/// Runtime recording settings forwarded to the `"rec-trigger"` worker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecorderConfig {
    pub enabled: bool,
    pub recording_dir: Option<PathBuf>,
    pub preset: RecordingPreset,
    pub audio_mode: RecordingAudioMode,
    pub max_duration_mins: u16,
    pub modes: RecordingModeFilter,
}

impl Default for RecorderConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            recording_dir: None,
            preset: RecordingPreset::P1080Fps60,
            audio_mode: RecordingAudioMode::GameOnly,
            max_duration_mins: 30,
            modes: RecordingModeFilter::default(),
        }
    }
}

/// Injectable timeout and threshold parameters for deterministic testing.
#[derive(Clone, Copy, Debug)]
pub struct RecorderTiming {
    pub poll_interval: Duration,
    pub prep_timeout: Duration,
    pub log_idle_timeout: Duration,
    pub overrun_duration: Duration,
    pub pid_exit_grace: Duration,
    pub min_free_disk_bytes: u64,
}

impl Default for RecorderTiming {
    fn default() -> Self {
        Self {
            poll_interval: DEFAULT_POLL_INTERVAL,
            prep_timeout: DEFAULT_PREP_TIMEOUT,
            log_idle_timeout: DEFAULT_LOG_IDLE_TIMEOUT,
            overrun_duration: DEFAULT_OVERRUN_DURATION,
            pid_exit_grace: DEFAULT_PID_EXIT_GRACE,
            min_free_disk_bytes: DEFAULT_MIN_FREE_DISK_BYTES,
        }
    }
}

/// Commands accepted by the `"rec-trigger"` worker thread.
#[derive(Clone, Debug)]
pub enum RecorderCmd {
    UpdateConfig(RecorderConfig),
    SetLogsDir(Option<PathBuf>),
    Shutdown,
}

/// Snapshot of the built-in recorder's live state surfaced to the UI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecorderStatus {
    Disabled,
    Idle {
        capability: CaptureCapability,
    },
    ArmedPrep {
        started_at: Instant,
        map_id: Option<u32>,
    },
    Recording {
        started_at: Instant,
        bracket: Bracket,
        map_id: u32,
        round_count: u32,
        encoder: String,
    },
    Overrun {
        started_at: Instant,
        bracket: Bracket,
        map_id: u32,
        round_count: u32,
    },
    Finalizing,
    Error(String),
}

impl RecorderStatus {
    /// True while a capture session is actively armed, recording, or in post-match overrun.
    pub fn is_active(&self) -> bool {
        matches!(
            self,
            Self::ArmedPrep { .. } | Self::Recording { .. } | Self::Overrun { .. }
        )
    }

    /// Elapsed capture time when actively recording or armed.
    pub fn elapsed(&self, now: Instant) -> Option<Duration> {
        match self {
            Self::ArmedPrep { started_at, .. }
            | Self::Recording { started_at, .. }
            | Self::Overrun { started_at, .. } => Some(now.saturating_duration_since(*started_at)),
            _ => None,
        }
    }
}

/// Events emitted from the `"rec-trigger"` worker back to `App`.
#[derive(Clone, Debug, PartialEq)]
pub enum RecorderEvent {
    StatusChanged(RecorderStatus),
    RecordingFinished {
        video_path: PathBuf,
        sidecar_path: PathBuf,
        truncated_by_safety_cap: bool,
        duration_s: f64,
    },
    Warning(String),
    Error(String),
}

/// Remove stale `.recording-*-<pid>.mp4.part` files left by crashed sessions while preserving
/// any `.part` file whose embedded PID is still running on this host (`G10`).
///
/// Strictly ignores finalized `.mp4`, `.json`, and WarcraftRecorder files.
pub fn cleanup_orphan_part_files(dir: &Path, is_pid_alive: impl Fn(u32) -> bool) -> usize {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    let my_pid = std::process::id();
    let mut removed = 0usize;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some(pid) = parse_part_file_pid(name) else {
            continue;
        };
        if pid == my_pid || is_pid_alive(pid) {
            continue;
        }
        if fs::remove_file(&path).is_ok() {
            removed += 1;
        }
    }
    removed
}

fn parse_part_file_pid(name: &str) -> Option<u32> {
    let inner = name
        .strip_prefix(".recording-")?
        .strip_suffix(".mp4.part")?;
    let (_, pid_str) = inner.rsplit_once('-')?;
    pid_str.parse::<u32>().ok()
}

struct ActiveCapture {
    session: Box<dyn CaptureSession>,
    part_path: PathBuf,
    output_dir: PathBuf,
    started_at: Instant,
    last_log_activity: Instant,
    last_disk_check: Instant,
    wow_pid: Option<u32>,
    wow_missing_since: Option<Instant>,
    warning_rx: Receiver<String>,
}

struct RecordingMeta {
    bracket: Bracket,
    map_id: u32,
    zone_name: Option<String>,
    match_start_ms: Option<i64>,
    round_count: u32,
    shuffle_round_starts_ms: Vec<i64>,
    deaths_raw: Vec<(i64, Option<u32>, Option<bool>)>,
    owner_guid: Option<String>,
    owner_spec_id: Option<u32>,
    player_specs: HashMap<String, u32>,
}

enum EngineState {
    Disabled,
    Idle,
    ArmedPrep {
        capture: ActiveCapture,
        map_id: Option<u32>,
        zone_name: Option<String>,
        owner_guid: Option<String>,
    },
    Recording {
        capture: ActiveCapture,
        meta: RecordingMeta,
    },
    Overrun {
        capture: ActiveCapture,
        meta: RecordingMeta,
        stop_at: Instant,
    },
    Error(String),
}

/// Pure, testable recording lifecycle state machine driven by combat-log lines and `Instant` ticks.
pub struct RecorderEngine {
    backend: Arc<dyn CaptureBackend>,
    window_finder: Arc<dyn WindowFinder>,
    disk_probe: Arc<dyn DiskSpaceProbe>,
    timing: RecorderTiming,
    config: RecorderConfig,
    capability: CaptureCapability,
    state: EngineState,
    last_zone_id: Option<u32>,
    last_zone_name: Option<String>,
    owner_guid_hint: Option<String>,
    events: Vec<RecorderEvent>,
}

impl RecorderEngine {
    pub fn new(
        backend: Arc<dyn CaptureBackend>,
        window_finder: Arc<dyn WindowFinder>,
        disk_probe: Arc<dyn DiskSpaceProbe>,
        timing: RecorderTiming,
        config: RecorderConfig,
    ) -> Self {
        let capability = backend.capability();
        let initial_state = if config.enabled {
            EngineState::Idle
        } else {
            EngineState::Disabled
        };
        let mut engine = Self {
            backend,
            window_finder,
            disk_probe,
            timing,
            config,
            capability,
            state: initial_state,
            last_zone_id: None,
            last_zone_name: None,
            owner_guid_hint: None,
            events: Vec::new(),
        };
        engine.emit_status();
        engine
    }

    pub fn is_enabled(&self) -> bool {
        self.config.enabled
    }

    pub fn timing(&self) -> RecorderTiming {
        self.timing
    }

    pub fn status(&self) -> RecorderStatus {
        match &self.state {
            EngineState::Disabled => RecorderStatus::Disabled,
            EngineState::Idle => RecorderStatus::Idle {
                capability: self.capability.clone(),
            },
            EngineState::ArmedPrep {
                capture, map_id, ..
            } => RecorderStatus::ArmedPrep {
                started_at: capture.started_at,
                map_id: *map_id,
            },
            EngineState::Recording { capture, meta } => RecorderStatus::Recording {
                started_at: capture.started_at,
                bracket: meta.bracket.clone(),
                map_id: meta.map_id,
                round_count: meta.round_count,
                encoder: match &self.capability {
                    CaptureCapability::Hardware { .. } => "hardware".to_string(),
                    CaptureCapability::SoftwareFallback { .. } => "software".to_string(),
                    CaptureCapability::UnsupportedPlatform(_) => "unsupported".to_string(),
                },
            },
            EngineState::Overrun { capture, meta, .. } => RecorderStatus::Overrun {
                started_at: capture.started_at,
                bracket: meta.bracket.clone(),
                map_id: meta.map_id,
                round_count: meta.round_count,
            },
            EngineState::Error(msg) => RecorderStatus::Error(msg.clone()),
        }
    }

    pub fn drain_events(&mut self) -> Vec<RecorderEvent> {
        std::mem::take(&mut self.events)
    }

    fn emit_status(&mut self) {
        let status = self.status();
        self.events.push(RecorderEvent::StatusChanged(status));
    }

    pub fn update_config(&mut self, config: RecorderConfig, now: Instant) {
        let was_enabled = self.config.enabled;
        let now_enabled = config.enabled;
        self.config = config;

        if was_enabled && !now_enabled {
            self.stop_active_for_disable_or_shutdown(now);
            self.state = EngineState::Disabled;
            self.emit_status();
        } else if !was_enabled && now_enabled {
            if let Some(dir) = self.config.recording_dir.as_deref() {
                let wf = &self.window_finder;
                let _ = cleanup_orphan_part_files(dir, |pid| wf.is_pid_alive(pid));
            }
            self.state = EngineState::Idle;
            self.emit_status();
        }
    }

    pub fn shutdown(&mut self, now: Instant) {
        self.stop_active_for_disable_or_shutdown(now);
        self.state = EngineState::Disabled;
        self.emit_status();
    }

    fn stop_active_for_disable_or_shutdown(&mut self, _now: Instant) {
        let prev = std::mem::replace(&mut self.state, EngineState::Idle);
        match prev {
            EngineState::ArmedPrep { capture, .. } => {
                Self::abort_capture(capture);
            }
            EngineState::Recording { capture, meta }
            | EngineState::Overrun { capture, meta, .. } => {
                self.finalize_capture(capture, meta, false);
            }
            EngineState::Disabled | EngineState::Idle | EngineState::Error(_) => {}
        }
    }

    /// Process a single completed line from `WoWCombatLog-*.txt`.
    pub fn process_line(&mut self, line: &str, now: Instant) {
        if !self.config.enabled {
            return;
        }
        let line = line.trim_end_matches(['\r', '\n']);
        if line.is_empty() {
            return;
        }

        // Refresh activity timestamp whenever any combat-log line arrives during an active session.
        self.touch_activity(now);

        let Some((date_str, body)) = line.split_once("  ") else {
            return;
        };
        let ts_ms = stamp(date_str);

        if body.starts_with("COMBAT_LOG_VERSION,") {
            self.handle_combat_log_version();
            return;
        }

        if body.starts_with("ZONE_CHANGE,") {
            self.handle_zone_change(body);
            return;
        }

        if body.starts_with("ARENA_MATCH_START,") {
            self.handle_arena_match_start(body, ts_ms, now);
            return;
        }

        if body.starts_with("ARENA_MATCH_END,") {
            self.handle_arena_match_end(now);
            return;
        }

        if body.starts_with("SPELL_AURA_APPLIED,") || body.starts_with("SPELL_AURA_REFRESH,") {
            self.handle_spell_aura(body, now);
            return;
        }

        if body.starts_with("COMBATANT_INFO,") {
            self.handle_combatant_info(body);
            return;
        }

        if body.starts_with("UNIT_DIED,") {
            self.handle_unit_died(body, ts_ms);
        }
    }

    /// Periodic timer & health tick (called every `250 ms` by the worker or directly in tests).
    pub fn tick(&mut self, now: Instant) {
        if !self.config.enabled {
            return;
        }

        // Drain any non-fatal backend warnings (e.g. WASAPI fallback to System audio).
        let mut backend_warnings = Vec::new();
        match &mut self.state {
            EngineState::ArmedPrep { capture, .. }
            | EngineState::Recording { capture, .. }
            | EngineState::Overrun { capture, .. } => {
                while let Ok(w) = capture.warning_rx.try_recv() {
                    backend_warnings.push(w);
                }
            }
            _ => {}
        }
        for w in backend_warnings {
            self.events.push(RecorderEvent::Warning(w));
        }

        // Poll session health.
        let health = match &mut self.state {
            EngineState::ArmedPrep { capture, .. }
            | EngineState::Recording { capture, .. }
            | EngineState::Overrun { capture, .. } => Some(capture.session.poll_health()),
            _ => None,
        };
        if let Some(h) = health {
            match h {
                CaptureHealth::Healthy => {}
                CaptureHealth::Failed(msg) => {
                    let prev = std::mem::replace(&mut self.state, EngineState::Error(msg.clone()));
                    match prev {
                        EngineState::ArmedPrep { capture, .. }
                        | EngineState::Recording { capture, .. }
                        | EngineState::Overrun { capture, .. } => Self::abort_capture(capture),
                        _ => {}
                    }
                    self.events.push(RecorderEvent::Error(msg));
                    self.emit_status();
                    return;
                }
            }
        }

        // Evaluate state-specific deadlines, PID exit grace, and free-disk checks.
        enum Action {
            None,
            AbortPrep,
            Finalize {
                truncated_by_safety_cap: bool,
                warning: Option<String>,
            },
        }

        let action = match &mut self.state {
            EngineState::Overrun { stop_at, .. } => {
                if now >= *stop_at {
                    Action::Finalize {
                        truncated_by_safety_cap: false,
                        warning: None,
                    }
                } else {
                    Action::None
                }
            }
            EngineState::ArmedPrep { capture, .. } => {
                let prep_expired =
                    now.saturating_duration_since(capture.started_at) >= self.timing.prep_timeout;
                let idle_expired = now.saturating_duration_since(capture.last_log_activity)
                    >= self.timing.log_idle_timeout;
                let pid_exited = Self::check_pid_exited(
                    capture,
                    self.window_finder.as_ref(),
                    now,
                    self.timing.pid_exit_grace,
                );
                if prep_expired || idle_expired || pid_exited {
                    Action::AbortPrep
                } else {
                    Action::None
                }
            }
            EngineState::Recording { capture, .. } => {
                let max_dur = Duration::from_secs(u64::from(self.config.max_duration_mins) * 60);
                if now.saturating_duration_since(capture.started_at) >= max_dur {
                    Action::Finalize {
                        truncated_by_safety_cap: true,
                        warning: Some(format!(
                            "Recording stopped at {} min safety cap.",
                            self.config.max_duration_mins
                        )),
                    }
                } else if now.saturating_duration_since(capture.last_log_activity)
                    >= self.timing.log_idle_timeout
                    || Self::check_pid_exited(
                        capture,
                        self.window_finder.as_ref(),
                        now,
                        self.timing.pid_exit_grace,
                    )
                {
                    Action::Finalize {
                        truncated_by_safety_cap: false,
                        warning: None,
                    }
                } else if now.saturating_duration_since(capture.last_disk_check)
                    >= ACTIVE_DISK_CHECK_INTERVAL
                {
                    capture.last_disk_check = now;
                    if let Some(free) = self.disk_probe.free_bytes(&capture.output_dir)
                        && free < self.timing.min_free_disk_bytes
                    {
                        Action::Finalize {
                            truncated_by_safety_cap: false,
                            warning: Some(
                                "Recording finalized early: free disk space dropped below 2 GB."
                                    .to_string(),
                            ),
                        }
                    } else {
                        Action::None
                    }
                } else {
                    Action::None
                }
            }
            _ => Action::None,
        };

        match action {
            Action::None => {}
            Action::AbortPrep => {
                if let EngineState::ArmedPrep { capture, .. } =
                    std::mem::replace(&mut self.state, EngineState::Idle)
                {
                    Self::abort_capture(capture);
                }
                self.emit_status();
            }
            Action::Finalize {
                truncated_by_safety_cap,
                warning,
            } => {
                if let Some(w) = warning {
                    self.events.push(RecorderEvent::Warning(w));
                }
                let prev = std::mem::replace(&mut self.state, EngineState::Idle);
                match prev {
                    EngineState::Recording { capture, meta }
                    | EngineState::Overrun { capture, meta, .. } => {
                        self.finalize_capture(capture, meta, truncated_by_safety_cap);
                    }
                    _ => {}
                }
                self.emit_status();
            }
        }
    }

    fn check_pid_exited(
        capture: &mut ActiveCapture,
        window_finder: &dyn WindowFinder,
        now: Instant,
        grace: Duration,
    ) -> bool {
        let Some(pid) = capture.wow_pid else {
            return false;
        };
        if window_finder.is_pid_alive(pid) {
            capture.wow_missing_since = None;
            false
        } else {
            let since = *capture.wow_missing_since.get_or_insert(now);
            now.saturating_duration_since(since) > grace
        }
    }

    fn touch_activity(&mut self, now: Instant) {
        match &mut self.state {
            EngineState::ArmedPrep { capture, .. } | EngineState::Recording { capture, .. } => {
                capture.last_log_activity = now;
            }
            _ => {}
        }
    }

    fn handle_combat_log_version(&mut self) {
        let prev = std::mem::replace(&mut self.state, EngineState::Idle);
        match prev {
            EngineState::ArmedPrep { capture, .. } => {
                Self::abort_capture(capture);
                self.emit_status();
            }
            EngineState::Recording { capture, meta }
            | EngineState::Overrun { capture, meta, .. } => {
                self.finalize_capture(capture, meta, false);
                self.emit_status();
            }
            other => {
                self.state = other;
            }
        }
    }

    fn handle_zone_change(&mut self, body: &str) {
        let fields = split_csv(body, 4);
        let Some(map_id) = fields.get(1).and_then(|s| s.parse::<u32>().ok()) else {
            return;
        };
        let zone_name = fields
            .get(2)
            .map(|s| s.trim_matches('"').to_string())
            .filter(|s| !s.is_empty());
        self.last_zone_id = Some(map_id);
        self.last_zone_name = zone_name.clone();

        // G9: Strictly compare numeric `map_id` (never zone name strings).
        match &mut self.state {
            EngineState::ArmedPrep {
                map_id: armed_map_id,
                zone_name: armed_zone_name,
                ..
            } => {
                if armed_map_id.is_none() {
                    // First ZONE_CHANGE after 32727 binds the arena map ID.
                    *armed_map_id = Some(map_id);
                    *armed_zone_name = zone_name;
                    self.emit_status();
                } else if *armed_map_id != Some(map_id) {
                    if let EngineState::ArmedPrep { capture, .. } =
                        std::mem::replace(&mut self.state, EngineState::Idle)
                    {
                        Self::abort_capture(capture);
                    }
                    self.emit_status();
                }
            }
            EngineState::Recording { meta, .. } if meta.map_id > 0 && map_id != meta.map_id => {
                if let EngineState::Recording { capture, meta } =
                    std::mem::replace(&mut self.state, EngineState::Idle)
                {
                    self.finalize_capture(capture, meta, false);
                }
                self.emit_status();
            }
            _ => {}
        }
    }

    fn handle_spell_aura(&mut self, body: &str, now: Instant) {
        let fields = split_csv(body, 11);
        let Some(spell_id) = fields.get(9).and_then(|s| s.parse::<u32>().ok()) else {
            return;
        };
        // Track owner GUID from srcFlags (0x401 = PLAYER | AFFILIATION_MINE) or dstFlags.
        if let (Some(src_guid), Some(src_flags)) = (fields.get(1), fields.get(3))
            && is_owned_flag(src_flags)
            && !src_guid.is_empty()
        {
            self.owner_guid_hint = Some((*src_guid).to_string());
        } else if let (Some(dst_guid), Some(dst_flags)) = (fields.get(5), fields.get(7))
            && is_owned_flag(dst_flags)
            && !dst_guid.is_empty()
        {
            self.owner_guid_hint = Some((*dst_guid).to_string());
        }

        if spell_id != ARENA_PREP_SPELL_ID {
            return;
        }

        match &self.state {
            EngineState::Idle | EngineState::Error(_) => {
                if let Some(capture) = self.start_capture_session(now) {
                    self.state = EngineState::ArmedPrep {
                        capture,
                        map_id: None,
                        zone_name: None,
                        owner_guid: self.owner_guid_hint.clone(),
                    };
                    self.emit_status();
                }
            }
            // Between-round Solo Shuffle 32727 re-application: keep Recording continuously!
            EngineState::Recording { .. } | EngineState::ArmedPrep { .. } => {}
            EngineState::Overrun { .. } | EngineState::Disabled => {}
        }
    }

    fn handle_arena_match_start(&mut self, body: &str, ts_ms: Option<i64>, now: Instant) {
        let Some((map_id, bracket)) = parse_start_fields(body) else {
            return;
        };

        let allowed = self.config.modes.allows_bracket(&bracket);
        if !allowed {
            let prev = std::mem::replace(&mut self.state, EngineState::Idle);
            match prev {
                EngineState::ArmedPrep { capture, .. } => {
                    Self::abort_capture(capture);
                    self.emit_status();
                }
                EngineState::Recording { capture, meta }
                | EngineState::Overrun { capture, meta, .. } => {
                    self.finalize_capture(capture, meta, false);
                    self.emit_status();
                }
                other => {
                    self.state = other;
                }
            }
            return;
        }

        // Check same-lobby Solo Shuffle continuation first.
        if let EngineState::Recording { meta, .. } = &mut self.state
            && meta.bracket.is_shuffle()
            && bracket.is_shuffle()
            && meta.map_id == map_id
        {
            meta.round_count += 1;
            if let Some(ms) = ts_ms {
                meta.shuffle_round_starts_ms.push(ms);
            }
            self.emit_status();
            return;
        }

        let prev = std::mem::replace(&mut self.state, EngineState::Idle);
        match prev {
            EngineState::ArmedPrep {
                capture,
                zone_name,
                owner_guid,
                ..
            } => {
                let mut shuffle_round_starts_ms = Vec::new();
                if bracket.is_shuffle()
                    && let Some(ms) = ts_ms
                {
                    shuffle_round_starts_ms.push(ms);
                }
                let meta = RecordingMeta {
                    bracket,
                    map_id,
                    zone_name: zone_name.or_else(|| self.last_zone_name.clone()),
                    match_start_ms: ts_ms,
                    round_count: 1,
                    shuffle_round_starts_ms,
                    deaths_raw: Vec::new(),
                    owner_guid: owner_guid.or_else(|| self.owner_guid_hint.clone()),
                    owner_spec_id: None,
                    player_specs: HashMap::new(),
                };
                self.state = EngineState::Recording { capture, meta };
                self.emit_status();
            }
            EngineState::Recording { capture, meta }
            | EngineState::Overrun { capture, meta, .. } => {
                // F1/G9: New-match rollover — finalize the previous match and start a fresh capture immediately.
                self.finalize_capture(capture, meta, false);
                self.start_direct_recording(map_id, bracket, ts_ms, now);
            }
            EngineState::Idle | EngineState::Error(_) => {
                self.start_direct_recording(map_id, bracket, ts_ms, now);
            }
            EngineState::Disabled => {
                self.state = EngineState::Disabled;
            }
        }
    }

    fn start_direct_recording(
        &mut self,
        map_id: u32,
        bracket: Bracket,
        ts_ms: Option<i64>,
        now: Instant,
    ) {
        if let Some(capture) = self.start_capture_session(now) {
            let mut shuffle_round_starts_ms = Vec::new();
            if bracket.is_shuffle()
                && let Some(ms) = ts_ms
            {
                shuffle_round_starts_ms.push(ms);
            }
            let meta = RecordingMeta {
                bracket,
                map_id,
                zone_name: self.last_zone_name.clone(),
                match_start_ms: ts_ms,
                round_count: 1,
                shuffle_round_starts_ms,
                deaths_raw: Vec::new(),
                owner_guid: self.owner_guid_hint.clone(),
                owner_spec_id: None,
                player_specs: HashMap::new(),
            };
            self.state = EngineState::Recording { capture, meta };
            self.emit_status();
        } else {
            self.state = EngineState::Idle;
            self.emit_status();
        }
    }

    fn handle_arena_match_end(&mut self, now: Instant) {
        let prev = std::mem::replace(&mut self.state, EngineState::Idle);
        match prev {
            EngineState::Recording { capture, meta } => {
                self.state = EngineState::Overrun {
                    capture,
                    meta,
                    stop_at: now + self.timing.overrun_duration,
                };
                self.emit_status();
            }
            EngineState::ArmedPrep { capture, .. } => {
                Self::abort_capture(capture);
                self.emit_status();
            }
            other => {
                self.state = other;
            }
        }
    }

    fn handle_combatant_info(&mut self, body: &str) {
        let EngineState::Recording { meta, .. } = &mut self.state else {
            return;
        };
        let fields = split_csv(body, 26);
        let Some(guid) = fields.get(1) else {
            return;
        };
        // COMBATANT_INFO field 24 is currentSpecId in Retail combat logs.
        let Some(spec_id) = fields
            .get(24)
            .and_then(|s| s.parse::<u32>().ok())
            .filter(|&s| s > 0)
        else {
            return;
        };
        meta.player_specs.insert((*guid).to_string(), spec_id);
        if meta.owner_guid.as_deref() == Some(*guid) {
            meta.owner_spec_id = Some(spec_id);
        }
    }

    fn handle_unit_died(&mut self, body: &str, ts_ms: Option<i64>) {
        let EngineState::Recording { meta, .. } = &mut self.state else {
            return;
        };
        let Some(ms) = ts_ms else {
            return;
        };
        let fields = split_csv(body, 9);
        let Some(dst_guid) = fields.get(5) else {
            return;
        };
        let Some(dst_flags_str) = fields.get(7) else {
            return;
        };
        let Ok(flags) = u32::from_str_radix(dst_flags_str.trim_start_matches("0x"), 16) else {
            return;
        };
        // Only track player units (COMBATLOG_OBJECT_TYPE_PLAYER = 0x0400).
        if flags & 0x0400 == 0 {
            return;
        }
        let friendly = Some(flags & 0x0010 != 0);
        let spec_id = meta.player_specs.get(*dst_guid).copied();
        meta.deaths_raw.push((ms, spec_id, friendly));
    }

    fn start_capture_session(&mut self, now: Instant) -> Option<ActiveCapture> {
        if !self.capability.is_supported() {
            let msg = match &self.capability {
                CaptureCapability::UnsupportedPlatform(s) => s.clone(),
                _ => "Capture backend is unavailable.".to_string(),
            };
            self.events.push(RecorderEvent::Warning(msg));
            return None;
        }

        let Some(output_dir) = self.config.recording_dir.clone() else {
            self.events.push(RecorderEvent::Warning(
                "Recording folder is not configured.".to_string(),
            ));
            return None;
        };

        if let Err(e) = fs::create_dir_all(&output_dir) {
            let msg = format!("Could not create recording folder: {e}");
            self.events.push(RecorderEvent::Error(msg));
            return None;
        }

        if let Some(free) = self.disk_probe.free_bytes(&output_dir)
            && free < self.timing.min_free_disk_bytes
        {
            self.events.push(RecorderEvent::Warning(
                "Skipping recording: less than 2 GB free space on recording volume.".to_string(),
            ));
            return None;
        }

        let target_window = self.window_finder.find_wow_window();
        let wow_pid = target_window.as_ref().map(|w| w.pid);

        static PART_SEQ: AtomicU64 = AtomicU64::new(1);
        let utc_ms = now_utc_ms();
        let seq = PART_SEQ.fetch_add(1, Ordering::Relaxed);
        let part_path = output_dir.join(format!(
            ".recording-{utc_ms}-{seq}-{}.mp4.part",
            std::process::id()
        ));

        let (warn_tx, warn_rx) = mpsc::channel();
        let cfg = CaptureConfig {
            output_part_path: part_path.clone(),
            preset: self.config.preset,
            audio_mode: self.config.audio_mode,
            target_window,
        };

        match self.backend.start(cfg, CaptureSink::new(warn_tx)) {
            Ok(session) => Some(ActiveCapture {
                session,
                part_path,
                output_dir,
                started_at: now,
                last_log_activity: now,
                last_disk_check: now,
                wow_pid,
                wow_missing_since: None,
                warning_rx: warn_rx,
            }),
            Err(e) => {
                let _ = fs::remove_file(&part_path);
                self.events
                    .push(RecorderEvent::Error(format!("Capture start failed: {e}")));
                None
            }
        }
    }

    fn abort_capture(capture: ActiveCapture) {
        capture.session.abort();
        let _ = fs::remove_file(&capture.part_path);
    }

    fn finalize_capture(
        &mut self,
        capture: ActiveCapture,
        meta: RecordingMeta,
        truncated_by_safety_cap: bool,
    ) {
        self.events
            .push(RecorderEvent::StatusChanged(RecorderStatus::Finalizing));

        let result = match capture.session.stop() {
            Ok(r) => r,
            Err(e) => {
                let _ = fs::remove_file(&capture.part_path);
                self.events.push(RecorderEvent::Error(format!(
                    "Failed to finalize recording: {e}"
                )));
                return;
            }
        };

        let category = ReplayCategory::from_bracket(&meta.bracket)
            .unwrap_or(ReplayCategory::Arena3v3)
            .as_wire_str()
            .to_string();

        let (video_path, sidecar_path) =
            unique_recording_paths(&capture.output_dir, result.frame0_utc_ms, &category);

        if let Err(e) = fs::rename(&capture.part_path, &video_path) {
            let _ = fs::remove_file(&capture.part_path);
            self.events.push(RecorderEvent::Error(format!(
                "Could not move finalized recording into place: {e}"
            )));
            return;
        }

        let first_round_offset_s = meta
            .match_start_ms
            .map(|m| ((m - result.frame0_utc_ms).max(0) as f64) / 1_000.0);

        let solo_shuffle_timeline: Vec<NativeSidecarShuffleSegment> = meta
            .shuffle_round_starts_ms
            .iter()
            .enumerate()
            .map(|(idx, &r_ms)| NativeSidecarShuffleSegment {
                round: (idx + 1) as u32,
                timestamp: ((r_ms - result.frame0_utc_ms).max(0) as f64) / 1_000.0,
                result: None,
                duration: None,
            })
            .collect();

        let deaths: Vec<NativeSidecarDeath> = meta
            .deaths_raw
            .into_iter()
            .map(|(d_ms, spec_id, friendly)| NativeSidecarDeath {
                timestamp: ((d_ms - result.frame0_utc_ms).max(0) as f64) / 1_000.0,
                spec_id,
                friendly,
            })
            .collect();

        let sidecar = NativeSidecar {
            category,
            flavour: "Retail".to_string(),
            zone_id: (meta.map_id > 0).then_some(meta.map_id),
            zone_name: meta.zone_name,
            start: result.frame0_utc_ms,
            duration: result.duration_s.max(0.0),
            overrun: self.timing.overrun_duration.as_secs_f64(),
            player: meta
                .owner_spec_id
                .map(|spec_id| NativeSidecarPlayer { spec_id }),
            solo_shuffle_timeline,
            deaths,
            source: NATIVE_SIDECAR_SOURCE.to_string(),
            schema_version: NATIVE_SIDECAR_SCHEMA_VERSION,
            frame0_utc_ms: result.frame0_utc_ms,
            match_start_utc_ms: meta.match_start_ms,
            first_round_offset_s,
            anchor_method: NATIVE_ANCHOR_FRAME0_QPC.to_string(),
            video: NativeSidecarVideo {
                width: result.width,
                height: result.height,
                fps: result.fps,
                codec: "h264".to_string(),
                encoder: result.encoder,
                audio: result.audio,
            },
            pinned: false,
            truncated_by_safety_cap,
        };

        if let Err(e) = write_native_sidecar(&sidecar_path, &sidecar) {
            self.events.push(RecorderEvent::Error(format!(
                "Recording saved, but sidecar metadata write failed: {e}"
            )));
            return;
        }

        self.events.push(RecorderEvent::RecordingFinished {
            video_path,
            sidecar_path,
            truncated_by_safety_cap,
            duration_s: result.duration_s.max(0.0),
        });
    }
}

/// Incremental non-locking tailer for active `WoWCombatLog-*.txt` files.
struct LogTailer {
    logs_dir: Option<PathBuf>,
    active_file: Option<PathBuf>,
    cursor: u64,
    initialized: bool,
}

impl LogTailer {
    fn new(logs_dir: Option<PathBuf>) -> Self {
        Self {
            logs_dir,
            active_file: None,
            cursor: 0,
            initialized: false,
        }
    }

    fn set_logs_dir(&mut self, logs_dir: Option<PathBuf>) {
        self.logs_dir = logs_dir;
        self.active_file = None;
        self.cursor = 0;
        self.initialized = false;
    }

    /// Poll for newly appended complete lines (enforcing `MAX_LOG_LINE_BYTES` per line).
    fn poll_lines(&mut self) -> Vec<String> {
        let Some(dir) = self.logs_dir.as_deref() else {
            return Vec::new();
        };
        let Some(newest) = find_newest_active_log(dir) else {
            self.initialized = true;
            return Vec::new();
        };

        if self.active_file.as_ref() != Some(&newest) {
            let file_len = fs::metadata(&newest).map(|m| m.len()).unwrap_or(0);
            // On initial startup / SetLogsDir, start at current EOF so old history is never replayed.
            // On live rotation to a brand-new log file while already watching, start from byte 0.
            self.cursor = if !self.initialized { file_len } else { 0 };
            self.active_file = Some(newest.clone());
            self.initialized = true;
            if self.cursor == file_len {
                return Vec::new();
            }
        }

        read_new_lines_capped(&newest, &mut self.cursor)
    }
}

fn find_newest_active_log(dir: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    let mut best: Option<(SystemTime, PathBuf)> = None;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        // Watch active WoWCombatLog*.txt only (skip Archive-WoWCombatLog*).
        if !name.starts_with("WoWCombatLog") || !name.ends_with(".txt") {
            continue;
        }
        let mtime = entry
            .metadata()
            .and_then(|m| m.modified())
            .unwrap_or(UNIX_EPOCH);
        if best
            .as_ref()
            .is_none_or(|(best_t, best_p)| (mtime, &path) > (*best_t, best_p))
        {
            best = Some((mtime, path));
        }
    }
    best.map(|(_, p)| p)
}

fn read_new_lines_capped(path: &Path, cursor: &mut u64) -> Vec<String> {
    let Ok(mut file) = fs::File::open(path) else {
        return Vec::new();
    };
    let Ok(meta) = file.metadata() else {
        return Vec::new();
    };
    let len = meta.len();
    if len < *cursor {
        *cursor = 0;
    }
    if len == *cursor {
        return Vec::new();
    }
    if file.seek(SeekFrom::Start(*cursor)).is_err() {
        return Vec::new();
    }

    let mut lines = Vec::new();
    let mut pending = Vec::new();
    let mut skipping_oversized = false;
    let mut consumed_bytes = 0u64;
    let mut line_start_offset = 0u64;
    let mut buf = [0u8; 64 * 1024];

    loop {
        let n = match file.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(_) => break,
        };
        for &b in &buf[..n] {
            consumed_bytes += 1;
            if b == b'\n' {
                if !skipping_oversized {
                    let s = String::from_utf8_lossy(&pending).into_owned();
                    lines.push(s);
                }
                pending.clear();
                skipping_oversized = false;
                line_start_offset = consumed_bytes;
            } else if !skipping_oversized {
                if pending.len() < MAX_LOG_LINE_BYTES {
                    pending.push(b);
                } else {
                    // Discard oversized line contents and skip until the next '\n'.
                    pending.clear();
                    skipping_oversized = true;
                }
            }
        }
    }

    // Only advance cursor through the last complete '\n' so partial lines are read cleanly next poll.
    *cursor += line_start_offset;
    lines
}

/// Handle to the dedicated `"rec-trigger"` worker thread.
pub struct RecorderWorker {
    cmd_tx: Sender<RecorderCmd>,
    event_rx: Receiver<RecorderEvent>,
    join: Option<JoinHandle<()>>,
}

impl RecorderWorker {
    pub fn spawn(
        backend: Arc<dyn CaptureBackend>,
        window_finder: Arc<dyn WindowFinder>,
        disk_probe: Arc<dyn DiskSpaceProbe>,
        timing: RecorderTiming,
        initial_config: RecorderConfig,
        initial_logs_dir: Option<PathBuf>,
        wake_ui: impl Fn() + Send + 'static,
    ) -> io::Result<Self> {
        let (cmd_tx, cmd_rx) = mpsc::channel::<RecorderCmd>();
        let (event_tx, event_rx) = mpsc::channel::<RecorderEvent>();

        let join = thread::Builder::new()
            .name("rec-trigger".to_string())
            .spawn(move || {
                if initial_config.enabled
                    && let Some(dir) = initial_config.recording_dir.as_deref()
                {
                    let _ = cleanup_orphan_part_files(dir, |pid| window_finder.is_pid_alive(pid));
                }

                let mut tailer = LogTailer::new(initial_logs_dir);
                let mut engine =
                    RecorderEngine::new(backend, window_finder, disk_probe, timing, initial_config);
                flush_events(&mut engine, &event_tx, &wake_ui);

                loop {
                    let cmd_res = if engine.is_enabled() {
                        cmd_rx.recv_timeout(engine.timing().poll_interval)
                    } else {
                        // Completely idle when disabled: zero polling, zero disk reads, zero CPU.
                        cmd_rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
                    };

                    let now = Instant::now();
                    match cmd_res {
                        Ok(RecorderCmd::UpdateConfig(cfg)) => {
                            let was_enabled = engine.is_enabled();
                            engine.update_config(cfg, now);
                            if !was_enabled && engine.is_enabled() {
                                // Reset tailer to EOF upon enabling so old history is not replayed.
                                let dir = tailer.logs_dir.clone();
                                tailer.set_logs_dir(dir);
                            }
                            flush_events(&mut engine, &event_tx, &wake_ui);
                        }
                        Ok(RecorderCmd::SetLogsDir(dir)) => {
                            tailer.set_logs_dir(dir);
                        }
                        Ok(RecorderCmd::Shutdown) | Err(RecvTimeoutError::Disconnected) => {
                            engine.shutdown(now);
                            flush_events(&mut engine, &event_tx, &wake_ui);
                            break;
                        }
                        Err(RecvTimeoutError::Timeout) => {
                            for line in tailer.poll_lines() {
                                engine.process_line(&line, now);
                            }
                            engine.tick(now);
                            flush_events(&mut engine, &event_tx, &wake_ui);
                        }
                    }
                }
            })?;

        Ok(Self {
            cmd_tx,
            event_rx,
            join: Some(join),
        })
    }

    pub fn send(&self, cmd: RecorderCmd) {
        let _ = self.cmd_tx.send(cmd);
    }

    pub fn try_recv_event(&self) -> Option<RecorderEvent> {
        self.event_rx.try_recv().ok()
    }

    pub fn shutdown_and_join(&mut self) {
        let _ = self.cmd_tx.send(RecorderCmd::Shutdown);
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for RecorderWorker {
    fn drop(&mut self) {
        self.shutdown_and_join();
    }
}

fn flush_events(
    engine: &mut RecorderEngine,
    tx: &Sender<RecorderEvent>,
    wake_ui: &(impl Fn() + Send),
) {
    let drained = engine.drain_events();
    if drained.is_empty() {
        return;
    }
    for ev in drained {
        let _ = tx.send(ev);
    }
    wake_ui();
}

fn is_owned_flag(flags: &str) -> bool {
    u32::from_str_radix(flags.trim_start_matches("0x"), 16).is_ok_and(|v| v & 0x401 == 0x401)
}

fn split_csv(body: &str, max_fields: usize) -> Vec<&str> {
    let mut out = Vec::with_capacity(max_fields.min(32));
    let bytes = body.as_bytes();
    let mut quoted = false;
    let mut start = 0usize;
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'"' {
            quoted = !quoted;
        } else if b == b',' && !quoted {
            out.push(&body[start..i]);
            start = i + 1;
            if out.len() >= max_fields {
                return out;
            }
        }
    }
    out.push(&body[start..]);
    out
}

fn now_utc_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn unique_recording_paths(dir: &Path, frame0_utc_ms: i64, category: &str) -> (PathBuf, PathBuf) {
    let dt = chrono::DateTime::from_timestamp_millis(frame0_utc_ms)
        .map(|d| d.format("%Y-%m-%d_%H-%M-%S").to_string())
        .unwrap_or_else(|| format!("rec_{frame0_utc_ms}"));
    let slug: String = category
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let base_stem = format!("{dt}_{slug}");
    for suffix in 0u32..1000 {
        let stem = if suffix == 0 {
            base_stem.clone()
        } else {
            format!("{base_stem}_{suffix}")
        };
        let mp4 = dir.join(format!("{stem}.mp4"));
        let json = dir.join(format!("{stem}.json"));
        if !mp4.exists() && !json.exists() {
            return (mp4, json);
        }
    }
    let fallback = format!("{base_stem}_{}", std::process::id());
    (
        dir.join(format!("{fallback}.mp4")),
        dir.join(format!("{fallback}.json")),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        Mutex,
        atomic::{AtomicBool, AtomicUsize},
    };

    fn temp_dir(tag: &str) -> PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "nem_pvp_coach_recorder_{tag}_{}_{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    struct TempDirGuard(PathBuf);
    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    struct FakeBackendState {
        starts: AtomicUsize,
        stops: AtomicUsize,
        aborts: AtomicUsize,
        frame0_utc_ms: Mutex<i64>,
        duration_s: Mutex<f64>,
    }

    struct FakeBackend {
        state: Arc<FakeBackendState>,
    }

    impl FakeBackend {
        fn new(frame0_utc_ms: i64, duration_s: f64) -> (Arc<Self>, Arc<FakeBackendState>) {
            let state = Arc::new(FakeBackendState {
                starts: AtomicUsize::new(0),
                stops: AtomicUsize::new(0),
                aborts: AtomicUsize::new(0),
                frame0_utc_ms: Mutex::new(frame0_utc_ms),
                duration_s: Mutex::new(duration_s),
            });
            (
                Arc::new(Self {
                    state: Arc::clone(&state),
                }),
                state,
            )
        }
    }

    struct FakeSession {
        part_path: PathBuf,
        preset: RecordingPreset,
        audio_mode: RecordingAudioMode,
        state: Arc<FakeBackendState>,
    }

    impl CaptureSession for FakeSession {
        fn poll_health(&mut self) -> CaptureHealth {
            CaptureHealth::Healthy
        }

        fn stop(self: Box<Self>) -> Result<CaptureResult, CaptureError> {
            self.state.stops.fetch_add(1, Ordering::SeqCst);
            // Write dummy finalized bytes to the part file.
            fs::write(&self.part_path, b"fake-finalized-mp4")
                .map_err(|e| CaptureError(format!("write fake mp4 failed: {e}")))?;
            let (w, h) = self.preset.dimensions();
            Ok(CaptureResult {
                frame0_utc_ms: *self.state.frame0_utc_ms.lock().unwrap(),
                duration_s: *self.state.duration_s.lock().unwrap(),
                width: w,
                height: h,
                fps: self.preset.fps(),
                encoder: "hardware".to_string(),
                audio: self.audio_mode.wire_str().to_string(),
            })
        }

        fn abort(self: Box<Self>) {
            self.state.aborts.fetch_add(1, Ordering::SeqCst);
        }
    }

    impl CaptureBackend for FakeBackend {
        fn capability(&self) -> CaptureCapability {
            CaptureCapability::Hardware {
                adapter: "Fake RTX".to_string(),
            }
        }

        fn start(
            &self,
            config: CaptureConfig,
            _sink: CaptureSink,
        ) -> Result<Box<dyn CaptureSession>, CaptureError> {
            self.state.starts.fetch_add(1, Ordering::SeqCst);
            fs::write(&config.output_part_path, b"fake-part")
                .map_err(|e| CaptureError(format!("create part failed: {e}")))?;
            Ok(Box::new(FakeSession {
                part_path: config.output_part_path,
                preset: config.preset,
                audio_mode: config.audio_mode,
                state: Arc::clone(&self.state),
            }))
        }
    }

    struct FakeWindowFinder {
        wow_pid: u32,
        alive: Arc<AtomicBool>,
    }

    impl WindowFinder for FakeWindowFinder {
        fn find_wow_window(&self) -> Option<TargetWindow> {
            Some(TargetWindow {
                hwnd: 1234,
                pid: self.wow_pid,
                title: "World of Warcraft".to_string(),
                fallback_monitor: 1,
            })
        }

        fn is_pid_alive(&self, pid: u32) -> bool {
            if pid == self.wow_pid {
                self.alive.load(Ordering::SeqCst)
            } else {
                false
            }
        }
    }

    struct FakeDiskProbe {
        free_bytes: Arc<AtomicU64>,
    }

    impl DiskSpaceProbe for FakeDiskProbe {
        fn free_bytes(&self, _path: &Path) -> Option<u64> {
            Some(self.free_bytes.load(Ordering::SeqCst))
        }
    }

    fn make_engine(
        dir: &Path,
        frame0_utc_ms: i64,
        duration_s: f64,
    ) -> (
        RecorderEngine,
        Arc<FakeBackendState>,
        Arc<AtomicBool>,
        Arc<AtomicU64>,
    ) {
        let (backend, bstate) = FakeBackend::new(frame0_utc_ms, duration_s);
        let wow_alive = Arc::new(AtomicBool::new(true));
        let wf = Arc::new(FakeWindowFinder {
            wow_pid: 4242,
            alive: Arc::clone(&wow_alive),
        });
        let free_disk = Arc::new(AtomicU64::new(50 * 1024 * 1024 * 1024));
        let dp = Arc::new(FakeDiskProbe {
            free_bytes: Arc::clone(&free_disk),
        });
        let cfg = RecorderConfig {
            enabled: true,
            recording_dir: Some(dir.to_path_buf()),
            ..RecorderConfig::default()
        };
        let eng = RecorderEngine::new(backend, wf, dp, RecorderTiming::default(), cfg);
        (eng, bstate, wow_alive, free_disk)
    }

    fn count_part_files(dir: &Path) -> usize {
        fs::read_dir(dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".part"))
            .count()
    }

    #[test]
    fn gv16_prep_arm_3v3_overrun_and_sidecar_round_trip() {
        let dir = TempDirGuard(temp_dir("gv16_3v3"));
        // frame0 = 1_798_000_000_000 (12/22/2026 20:26:40.000-8)
        let (mut eng, bstate, _, _) = make_engine(&dir.0, 1_798_000_000_000, 185.0);
        let t0 = Instant::now();
        let _ = eng.drain_events();

        // 1. 32727 arms ArmedPrep.
        eng.process_line(
            r#"12/22/2026 20:26:40.000-8  SPELL_AURA_APPLIED,Player-1,"Owner",0x511,0x0,Player-1,"Owner",0x511,0x0,32727,"Arena Preparation",0x1,BUFF"#,
            t0,
        );
        assert!(matches!(eng.status(), RecorderStatus::ArmedPrep { .. }));
        assert_eq!(count_part_files(&dir.0), 1);

        // 2. First ZONE_CHANGE binds arena map_id 1505.
        eng.process_line(
            r#"12/22/2026 20:26:41.000-8  ZONE_CHANGE,1505,"Nagrand Arena",0"#,
            t0 + Duration::from_secs(1),
        );
        assert!(matches!(
            eng.status(),
            RecorderStatus::ArmedPrep {
                map_id: Some(1505),
                ..
            }
        ));

        // 3. ARENA_MATCH_START 65 s later promotes to Recording.
        eng.process_line(
            r#"12/22/2026 20:27:45.000-8  ARENA_MATCH_START,1505,30,3v3,1"#,
            t0 + Duration::from_secs(65),
        );
        assert!(matches!(
            eng.status(),
            RecorderStatus::Recording {
                map_id: 1505,
                round_count: 1,
                ..
            }
        ));

        // 4. ARENA_MATCH_END enters Overrun for 3 s.
        eng.process_line(
            r#"12/22/2026 20:29:45.000-8  ARENA_MATCH_END,0,120,2100,2120"#,
            t0 + Duration::from_secs(185),
        );
        assert!(matches!(eng.status(), RecorderStatus::Overrun { .. }));

        // At +2 s overrun still active.
        eng.tick(t0 + Duration::from_secs(187));
        assert!(matches!(eng.status(), RecorderStatus::Overrun { .. }));

        // At +3 s overrun finalizes cleanly.
        eng.tick(t0 + Duration::from_secs(188));
        assert!(matches!(eng.status(), RecorderStatus::Idle { .. }));
        assert_eq!(bstate.stops.load(Ordering::SeqCst), 1);
        assert_eq!(count_part_files(&dir.0), 0);

        let events = eng.drain_events();
        let finished = events
            .iter()
            .find_map(|e| match e {
                RecorderEvent::RecordingFinished {
                    video_path,
                    sidecar_path,
                    truncated_by_safety_cap,
                    ..
                } => Some((video_path, sidecar_path, *truncated_by_safety_cap)),
                _ => None,
            })
            .expect("RecordingFinished emitted");
        assert!(finished.0.is_file());
        assert!(finished.1.is_file());
        assert!(!finished.2);

        // Verify engine::local_replays::scan_dir reads the finalized pair cleanly.
        let idx = engine::local_replays::scan_dir(&dir.0).expect("scan finalized recording");
        assert_eq!(idx.replays.len(), 1);
        assert_eq!(
            idx.replays[0].source,
            engine::local_replays::ReplaySource::NemPvPCoach
        );
        assert_eq!(idx.replays[0].start_ms, 1_798_000_000_000);
        assert_eq!(idx.replays[0].match_start_ms, Some(1_798_000_065_000));
    }

    #[test]
    fn gv16_c7_no_exit_zone_change_idle_timeout_flush_gap_and_180s_prep_timeout() {
        let dir = TempDirGuard(temp_dir("gv16_c7_timeouts"));
        let (mut eng, bstate, _, _) = make_engine(&dir.0, 1_798_000_000_000, 150.0);
        let t0 = Instant::now();

        // Part A (C7): 180 s prep timeout aborts ArmedPrep and deletes .part even with periodic activity.
        eng.process_line(
            r#"12/22/2026 20:26:40.000-8  SPELL_AURA_APPLIED,Player-1,"Owner",0x511,0x0,Player-1,"Owner",0x511,0x0,32727,"Arena Preparation",0x1,BUFF"#,
            t0,
        );
        assert!(matches!(eng.status(), RecorderStatus::ArmedPrep { .. }));
        // Keep sending periodic non-match log lines every 60 s so idle timeout (120 s) does NOT trigger.
        eng.process_line(
            r#"12/22/2026 20:27:40.000-8  SPELL_AURA_REFRESH,Player-1,"Owner",0x511,0x0,Player-1,"Owner",0x511,0x0,32727,"Arena Preparation",0x1,BUFF"#,
            t0 + Duration::from_secs(60),
        );
        eng.tick(t0 + Duration::from_secs(120));
        assert!(
            matches!(eng.status(), RecorderStatus::ArmedPrep { .. }),
            "must stay ArmedPrep before 180 s when activity keeps arriving"
        );
        eng.process_line(
            r#"12/22/2026 20:28:40.000-8  SPELL_AURA_REFRESH,Player-1,"Owner",0x511,0x0,Player-1,"Owner",0x511,0x0,32727,"Arena Preparation",0x1,BUFF"#,
            t0 + Duration::from_secs(120),
        );
        // At 180 s total prep time -> aborts and deletes .part!
        eng.tick(t0 + Duration::from_secs(180));
        assert!(matches!(eng.status(), RecorderStatus::Idle { .. }));
        assert_eq!(bstate.aborts.load(Ordering::SeqCst), 1);
        assert_eq!(count_part_files(&dir.0), 0);

        // Part B (C7 + F1): ArmedPrep with zero activity aborts at 120 s idle (and survives a 75 s flush gap).
        let t1 = t0 + Duration::from_secs(200);
        eng.process_line(
            r#"12/22/2026 20:30:00.000-8  SPELL_AURA_APPLIED,Player-1,"Owner",0x511,0x0,Player-1,"Owner",0x511,0x0,32727,"Arena Preparation",0x1,BUFF"#,
            t1,
        );
        // Real WoW prep-room flush gap (~72.3 s in live Mugambala log): 75 s must NOT abort!
        eng.tick(t1 + Duration::from_secs(75));
        assert!(matches!(eng.status(), RecorderStatus::ArmedPrep { .. }));
        eng.tick(t1 + Duration::from_secs(120));
        assert!(matches!(eng.status(), RecorderStatus::Idle { .. }));
        assert_eq!(bstate.aborts.load(Ordering::SeqCst), 2);
        assert_eq!(count_part_files(&dir.0), 0);

        // Part C (F1 + C7): No-exit-ZONE_CHANGE leaver test in Recording.
        // Survives a 75 s between-round quiet gap, then finalizes cleanly at 120 s idle into .mp4 + .json!
        let t2 = t1 + Duration::from_secs(150);
        let _ = eng.drain_events();
        eng.process_line(
            r#"12/22/2026 20:32:30.000-8  ARENA_MATCH_START,1911,42,Rated Solo Shuffle,0"#,
            t2,
        );
        assert!(matches!(eng.status(), RecorderStatus::Recording { .. }));
        // 75 s quiet gap -> stays Recording (real between-round / flush gap tolerance).
        eng.tick(t2 + Duration::from_secs(75));
        assert!(matches!(eng.status(), RecorderStatus::Recording { .. }));
        // 120 s quiet with ZERO exit ZONE_CHANGE -> finalizes cleanly (never discards played footage!).
        eng.tick(t2 + Duration::from_secs(120));
        assert!(matches!(eng.status(), RecorderStatus::Idle { .. }));
        assert_eq!(bstate.stops.load(Ordering::SeqCst), 1);
        assert!(eng.drain_events().iter().any(|e| matches!(
            e,
            RecorderEvent::RecordingFinished {
                truncated_by_safety_cap: false,
                ..
            }
        )));
    }

    #[test]
    fn gv16_combat_log_version_new_match_rollover_numeric_zone_change_and_shuffle() {
        let dir = TempDirGuard(temp_dir("gv16_rollover_shuffle"));
        let (mut eng, bstate, _, _) = make_engine(&dir.0, 1_798_000_000_000, 650.0);
        let t0 = Instant::now();

        // 1. Solo Shuffle with 6 rounds + 5 between-round 32727 lines + player UNIT_DIED -> ONE continuous recording!
        eng.process_line(
            r#"12/22/2026 20:26:40.000-8  SPELL_AURA_APPLIED,Player-1,"Owner",0x511,0x0,Player-1,"Owner",0x511,0x0,32727,"Arena Preparation",0x1,BUFF"#,
            t0,
        );
        let round_times = [
            "12/22/2026 20:27:40.000-8",
            "12/22/2026 20:29:40.000-8",
            "12/22/2026 20:31:40.000-8",
            "12/22/2026 20:33:40.000-8",
            "12/22/2026 20:35:40.000-8",
            "12/22/2026 20:37:40.000-8",
        ];
        for (i, ts) in round_times.iter().enumerate() {
            let at = t0 + Duration::from_secs(60 + (i as u64) * 120);
            if i > 0 {
                eng.process_line(
                    &format!(
                        r#"{ts}  SPELL_AURA_APPLIED,Player-1,"Owner",0x511,0x0,Player-1,"Owner",0x511,0x0,32727,"Arena Preparation",0x1,BUFF"#
                    ),
                    at - Duration::from_secs(30),
                );
            }
            eng.process_line(
                &format!(r#"{ts}  ARENA_MATCH_START,1911,42,Rated Solo Shuffle,0"#),
                at,
            );
            // Same numeric map_id 1911 with a different zone name string must NOT stop Recording (G9)!
            eng.process_line(
                &format!(r#"{ts}  ZONE_CHANGE,1911,"Mugambala (Renamed)",0"#),
                at + Duration::from_secs(1),
            );
        }
        eng.process_line(
            r#"12/22/2026 20:38:10.000-8  UNIT_DIED,0000000000000000,nil,0x80000000,0x80000000,Player-1,"Owner",0x511,0x0,0"#,
            t0 + Duration::from_secs(700),
        );
        assert_eq!(bstate.starts.load(Ordering::SeqCst), 1);
        assert!(matches!(
            eng.status(),
            RecorderStatus::Recording {
                round_count: 6,
                map_id: 1911,
                ..
            }
        ));

        // 2. New-match ARENA_MATCH_START rollover (different map_id 1505 / 3v3) finalizes Shuffle AND starts new session immediately!
        let _ = eng.drain_events();
        eng.process_line(
            r#"12/22/2026 20:39:00.000-8  ARENA_MATCH_START,1505,30,3v3,1"#,
            t0 + Duration::from_secs(750),
        );
        assert_eq!(bstate.stops.load(Ordering::SeqCst), 1);
        assert_eq!(bstate.starts.load(Ordering::SeqCst), 2);
        assert!(matches!(
            eng.status(),
            RecorderStatus::Recording {
                map_id: 1505,
                round_count: 1,
                ..
            }
        ));

        // Verify the finalized Solo Shuffle sidecar has all 6 timeline segments and 1 death.
        let shuffle_sidecar = eng
            .drain_events()
            .into_iter()
            .find_map(|e| match e {
                RecorderEvent::RecordingFinished { sidecar_path, .. } => Some(sidecar_path),
                _ => None,
            })
            .expect("Shuffle finalized on rollover");
        let parsed: NativeSidecar =
            serde_json::from_str(&fs::read_to_string(shuffle_sidecar).unwrap()).unwrap();
        assert_eq!(parsed.category, "Solo Shuffle");
        assert_eq!(parsed.solo_shuffle_timeline.len(), 6);
        assert_eq!(parsed.solo_shuffle_timeline[0].round, 1);
        assert_eq!(parsed.solo_shuffle_timeline[5].round, 6);
        assert_eq!(parsed.deaths.len(), 1);
        assert_eq!(parsed.deaths[0].friendly, Some(true));

        // 3. Fresh COMBAT_LOG_VERSION finalizes active 3v3 Recording.
        eng.process_line(
            r#"12/22/2026 20:40:00.000-8  COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7,PROJECT_ID,1"#,
            t0 + Duration::from_secs(810),
        );
        assert!(matches!(eng.status(), RecorderStatus::Idle { .. }));
        assert_eq!(bstate.stops.load(Ordering::SeqCst), 2);

        // 4. Fresh COMBAT_LOG_VERSION aborts ArmedPrep and deletes .part.
        eng.process_line(
            r#"12/22/2026 20:41:00.000-8  SPELL_AURA_APPLIED,Player-1,"Owner",0x511,0x0,Player-1,"Owner",0x511,0x0,32727,"Arena Preparation",0x1,BUFF"#,
            t0 + Duration::from_secs(870),
        );
        assert!(matches!(eng.status(), RecorderStatus::ArmedPrep { .. }));
        eng.process_line(
            r#"12/22/2026 20:41:05.000-8  COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7,PROJECT_ID,1"#,
            t0 + Duration::from_secs(875),
        );
        assert!(matches!(eng.status(), RecorderStatus::Idle { .. }));
        assert_eq!(bstate.aborts.load(Ordering::SeqCst), 1);

        // 5. Numeric ZONE_CHANGE leaving active arena map_id aborts ArmedPrep & finalizes Recording.
        eng.process_line(
            r#"12/22/2026 20:42:00.000-8  SPELL_AURA_APPLIED,Player-1,"Owner",0x511,0x0,Player-1,"Owner",0x511,0x0,32727,"Arena Preparation",0x1,BUFF"#,
            t0 + Duration::from_secs(930),
        );
        eng.process_line(
            r#"12/22/2026 20:42:01.000-8  ZONE_CHANGE,1505,"Nagrand Arena",0"#,
            t0 + Duration::from_secs(931),
        );
        eng.process_line(
            r#"12/22/2026 20:42:10.000-8  ZONE_CHANGE,2552,"Dornogal",0"#,
            t0 + Duration::from_secs(940),
        );
        assert!(matches!(eng.status(), RecorderStatus::Idle { .. }));
        assert_eq!(bstate.aborts.load(Ordering::SeqCst), 2);

        // Disabled bracket (Blitz BG) aborts ArmedPrep.
        eng.process_line(
            r#"12/22/2026 20:43:00.000-8  SPELL_AURA_APPLIED,Player-1,"Owner",0x511,0x0,Player-1,"Owner",0x511,0x0,32727,"Arena Preparation",0x1,BUFF"#,
            t0 + Duration::from_secs(990),
        );
        eng.process_line(
            r#"12/22/2026 20:43:10.000-8  ARENA_MATCH_START,2106,0,Battleground Blitz,1"#,
            t0 + Duration::from_secs(1000),
        );
        assert!(matches!(eng.status(), RecorderStatus::Idle { .. }));
        assert_eq!(bstate.aborts.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn gv16_pid_exit_safety_cap_low_disk_and_multi_instance_part_cleanup() {
        let dir = TempDirGuard(temp_dir("gv16_safety"));
        let (mut eng, bstate, wow_alive, free_disk) =
            make_engine(&dir.0, 1_798_000_000_000, 1800.0);
        let t0 = Instant::now();

        // 1. Free disk < 2 GiB refuses start with warning.
        free_disk.store(1024 * 1024 * 1024, Ordering::SeqCst);
        let _ = eng.drain_events();
        eng.process_line(
            r#"12/22/2026 20:26:40.000-8  ARENA_MATCH_START,1505,30,3v3,1"#,
            t0,
        );
        assert!(matches!(eng.status(), RecorderStatus::Idle { .. }));
        assert_eq!(bstate.starts.load(Ordering::SeqCst), 0);
        assert!(
            eng.drain_events()
                .iter()
                .any(|e| matches!(e, RecorderEvent::Warning(m) if m.contains("2 GB")))
        );

        // Restore free disk -> start Recording and test safety max duration (30 min).
        free_disk.store(50 * 1024 * 1024 * 1024, Ordering::SeqCst);
        eng.process_line(
            r#"12/22/2026 20:26:40.000-8  ARENA_MATCH_START,1505,30,3v3,1"#,
            t0,
        );
        assert!(matches!(eng.status(), RecorderStatus::Recording { .. }));
        // Keep log activity fresh so idle timeout does not fire before safety cap.
        for min in 1..=29u64 {
            eng.process_line(
                r#"12/22/2026 20:27:00.000-8  SPELL_DAMAGE,Player-1,"Owner",0x511,0x0"#,
                t0 + Duration::from_secs(min * 60),
            );
        }
        let _ = eng.drain_events();
        eng.tick(t0 + Duration::from_secs(30 * 60));
        assert!(matches!(eng.status(), RecorderStatus::Idle { .. }));
        let cap_events = eng.drain_events();
        assert!(cap_events.iter().any(|e| matches!(
            e,
            RecorderEvent::RecordingFinished {
                truncated_by_safety_cap: true,
                ..
            }
        )));

        // 2. Wow.exe PID exited > 5 s finalizes Recording.
        let t1 = t0 + Duration::from_secs(2000);
        eng.process_line(
            r#"12/22/2026 20:59:00.000-8  ARENA_MATCH_START,1505,30,3v3,1"#,
            t1,
        );
        wow_alive.store(false, Ordering::SeqCst);
        eng.tick(t1 + Duration::from_secs(1)); // marks wow_missing_since
        assert!(matches!(eng.status(), RecorderStatus::Recording { .. }));
        eng.tick(t1 + Duration::from_secs(5)); // 4 s elapsed <= 5 s grace
        assert!(matches!(eng.status(), RecorderStatus::Recording { .. }));
        eng.tick(t1 + Duration::from_secs(7)); // 6 s > 5 s grace -> finalizes!
        assert!(matches!(eng.status(), RecorderStatus::Idle { .. }));
        assert_eq!(bstate.stops.load(Ordering::SeqCst), 2);

        // 3. Multi-instance startup orphan `.part` cleanup skips live sibling PID & finalized files.
        let dead_part = dir.0.join(".recording-1798000000000-1-999999.mp4.part");
        let live_sibling_part = dir.0.join(".recording-1798000000000-2-55555.mp4.part");
        let finalized_mp4 = dir.0.join("2026-12-22_20-00-00_3v3.mp4");
        fs::write(&dead_part, b"orphan").unwrap();
        fs::write(&live_sibling_part, b"live-sibling").unwrap();
        fs::write(&finalized_mp4, b"keep-me").unwrap();

        let removed = cleanup_orphan_part_files(&dir.0, |pid| pid == 55555);
        assert_eq!(removed, 1);
        assert!(!dead_part.exists());
        assert!(live_sibling_part.exists());
        assert!(finalized_mp4.exists());
    }

    #[test]
    fn gv16_worker_set_logs_dir_cursor_reset_4mib_guard_and_shutdown() {
        let rec_dir = TempDirGuard(temp_dir("gv16_worker_rec"));
        let logs_a = TempDirGuard(temp_dir("gv16_worker_logs_a"));
        let logs_b = TempDirGuard(temp_dir("gv16_worker_logs_b"));

        // Pre-populate logs_a with an OLD match that must NOT be replayed on startup!
        let log_a_path = logs_a.0.join("WoWCombatLog-122226_200000.txt");
        fs::write(
            &log_a_path,
            "12/22/2026 20:00:00.000-8  ARENA_MATCH_START,1505,30,3v3,1\n",
        )
        .unwrap();

        let (backend, bstate) = FakeBackend::new(1_798_000_000_000, 120.0);
        let wf = Arc::new(FakeWindowFinder {
            wow_pid: 1111,
            alive: Arc::new(AtomicBool::new(true)),
        });
        let dp = Arc::new(FakeDiskProbe {
            free_bytes: Arc::new(AtomicU64::new(50 * 1024 * 1024 * 1024)),
        });
        let timing = RecorderTiming {
            poll_interval: Duration::from_millis(20),
            overrun_duration: Duration::from_millis(50),
            ..RecorderTiming::default()
        };
        let cfg = RecorderConfig {
            enabled: true,
            recording_dir: Some(rec_dir.0.clone()),
            ..RecorderConfig::default()
        };

        let mut worker =
            RecorderWorker::spawn(backend, wf, dp, timing, cfg, Some(logs_a.0.clone()), || {})
                .expect("spawn rec-trigger worker");

        // Give worker a couple polls -> old history in logs_a must NOT trigger start!
        thread::sleep(Duration::from_millis(80));
        assert_eq!(bstate.starts.load(Ordering::SeqCst), 0);

        // Switch logs dir at runtime via SetLogsDir(logs_b), then write an oversized >4 MiB line
        // followed by a real ARENA_MATCH_START line!
        let log_b_path = logs_b.0.join("WoWCombatLog-122226_210000.txt");
        fs::write(&log_b_path, "").unwrap();
        worker.send(RecorderCmd::SetLogsDir(Some(logs_b.0.clone())));
        thread::sleep(Duration::from_millis(60));

        {
            use std::io::Write;
            let mut f = fs::OpenOptions::new()
                .append(true)
                .open(&log_b_path)
                .unwrap();
            // Oversized > 4 MiB line must be skipped cleanly without OOM or halting parsing.
            let huge = vec![b'X'; MAX_LOG_LINE_BYTES + 128];
            f.write_all(&huge).unwrap();
            f.write_all(b"\n12/22/2026 21:01:00.000-8  ARENA_MATCH_START,1505,30,3v3,1\n")
                .unwrap();
            f.flush().unwrap();
        }

        let deadline = Instant::now() + Duration::from_secs(2);
        while bstate.starts.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(
            bstate.starts.load(Ordering::SeqCst),
            1,
            "worker must pick up ARENA_MATCH_START in new logs_b dir after 4 MiB oversized line"
        );

        // Graceful shutdown finalizes active recording cleanly.
        worker.shutdown_and_join();
        assert_eq!(bstate.stops.load(Ordering::SeqCst), 1);
    }
}
