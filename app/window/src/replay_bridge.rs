//! Process-isolated External Player Bridge (`ADR-0005`) for local WarcraftRecorder `.mp4` playback.
//!
//! Zero bundled decoders, zero GPL linking, zero new Cargo dependencies, and zero shell execution.
//! All `mpv` named-pipe / Unix-socket I/O runs exclusively on a dedicated background `"mpv-ipc"`
//! worker thread communicating through non-blocking channels.

use crate::paths::ReplayPlayerKind;
pub use crate::paths::ReplaySpeed;
use std::{
    fmt,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

#[cfg(test)]
use std::sync::Mutex;

/// Resolved external media player backend.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResolvedBackend {
    Mpv(PathBuf),
    Ffplay(PathBuf),
    Vlc(PathBuf),
    OsDefault,
    Custom(PathBuf),
}

impl ResolvedBackend {
    pub const fn pill_label(&self) -> &'static str {
        match self {
            Self::Mpv(_) => "mpv",
            Self::Ffplay(_) => "ffplay",
            Self::Vlc(_) => "VLC",
            Self::OsDefault => "OS Default",
            Self::Custom(_) => "Custom",
        }
    }

    pub const fn status_label(&self) -> &'static str {
        match self {
            Self::Mpv(_) => "Active: mpv (live sync)",
            Self::Ffplay(_) => "Active: ffplay",
            Self::Vlc(_) => "Active: VLC",
            Self::OsDefault => "Active: OS Default",
            Self::Custom(_) => "Active: Custom",
        }
    }
}

/// Errors returned when validating or launching an external replay player.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReplayLaunchError {
    MissingFile(PathBuf),
    UnsafeShellScript(PathBuf),
    MissingCustomExecutable,
    PlayerNotFound(&'static str),
    InvalidCustomArgs(String),
    SpawnFailed(String),
}

impl fmt::Display for ReplayLaunchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingFile(p) => write!(
                f,
                "Replay file not found on disk: {}. Rescanning replay folder.",
                p.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| p.to_string_lossy().into_owned())
            ),
            Self::UnsafeShellScript(_) => write!(
                f,
                "Custom player cannot be a .bat or .cmd script. Select the player .exe directly."
            ),
            Self::MissingCustomExecutable => write!(
                f,
                "Custom player executable not found. Update the path in Settings -> Local Replays."
            ),
            Self::PlayerNotFound(name) => write!(
                f,
                "{name} was not found on PATH or in standard install folders."
            ),
            Self::InvalidCustomArgs(msg) => write!(f, "Invalid custom player arguments: {msg}"),
            Self::SpawnFailed(msg) => write!(f, "Could not launch video player: {msg}"),
        }
    }
}

impl std::error::Error for ReplayLaunchError {}

/// Outcome of a launch or seek call through `PlayerBridge`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LaunchOutcome {
    LaunchedWithSeek {
        backend_label: &'static str,
        target_ms: u64,
    },
    LiveSeeked {
        target_ms: u64,
    },
    OpenedWithoutSeek {
        target_ms: u64,
    },
}

/// Playback pause policy for a replay launch or seek (`G5`, `G6`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayMode {
    /// Start or resume playback immediately from the seek target (Watch actions).
    Play,
    /// Preserve current pause/play state on live `mpv`, or launch paused on fresh start (inspect/scrub/nudge).
    Preserve,
}

/// Inclusive A-B loop range in video milliseconds for a Mistake Loop Window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoopWindow {
    pub start_ms: u64,
    pub end_ms: u64,
}

/// Atomic Mistake Loop Window action carried on every `mpv` seek/load (`F3`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoopAction {
    Arm(LoopWindow),
    Clear,
}

/// Return an `Instant` guaranteed to be older than 500 ms for stale/unpolled `LiveVideoState` (`R1`).
pub fn stale_instant() -> Instant {
    let now = Instant::now();
    now.checked_sub(Duration::from_secs(60))
        .or_else(|| now.checked_sub(Duration::from_secs(5)))
        .or_else(|| now.checked_sub(Duration::from_millis(1_000)))
        .unwrap_or(now)
}

/// Live playback state reported by an active `mpv` IPC session (or test stub).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveVideoState {
    pub video_path: PathBuf,
    pub pos_ms: u64,
    pub paused: bool,
    pub connected: bool,
    pub mapped_round: Option<(usize, u32)>,
    /// Timestamp stamped ONLY in the IPC worker on a successful `time-pos` reply (`R1`).
    pub updated_at: Instant,
}

/// Extra standard install locations searched in addition to `PATH`.
#[derive(Clone, Debug, Default)]
pub struct PlayerSearchPaths {
    /// Highest-priority managed `mpv` candidates checked BEFORE `PATH` (`ADR-0008`).
    pub mpv_preferred: Vec<PathBuf>,
    pub mpv: Vec<PathBuf>,
    pub ffplay: Vec<PathBuf>,
    pub vlc: Vec<PathBuf>,
}

impl PlayerSearchPaths {
    pub fn platform_defaults() -> Self {
        #[cfg(windows)]
        {
            let mut mpv = vec![PathBuf::from(r"C:\Program Files\mpv\mpv.exe")];
            let mut ffplay = Vec::new();
            let mut vlc = vec![
                PathBuf::from(r"C:\Program Files\VideoLAN\VLC\vlc.exe"),
                PathBuf::from(r"C:\Program Files (x86)\VideoLAN\VLC\vlc.exe"),
            ];
            if let Some(local) = std::env::var_os("LOCALAPPDATA") {
                let winget = PathBuf::from(local)
                    .join("Microsoft")
                    .join("WinGet")
                    .join("Links");
                mpv.push(winget.join("mpv.exe"));
                ffplay.push(winget.join("ffplay.exe"));
                vlc.push(winget.join("vlc.exe"));
            }
            Self {
                mpv_preferred: Vec::new(),
                mpv,
                ffplay,
                vlc,
            }
        }
        #[cfg(target_os = "macos")]
        {
            Self {
                mpv_preferred: Vec::new(),
                mpv: vec![
                    PathBuf::from("/Applications/mpv.app/Contents/MacOS/mpv"),
                    PathBuf::from("/opt/homebrew/bin/mpv"),
                    PathBuf::from("/usr/local/bin/mpv"),
                ],
                ffplay: vec![
                    PathBuf::from("/opt/homebrew/bin/ffplay"),
                    PathBuf::from("/usr/local/bin/ffplay"),
                ],
                vlc: vec![PathBuf::from("/Applications/VLC.app/Contents/MacOS/VLC")],
            }
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            Self::default()
        }
    }

    /// Platform search paths placing the managed `<data_dir>\players\mpv\mpv.exe` sidecar first
    /// ahead of `PATH`, `C:\Program Files\mpv\mpv.exe`, and WinGet links (`ADR-0008`).
    pub fn platform_defaults_with_data_dir(data_dir: &Path) -> Self {
        let mut paths = Self::platform_defaults();
        let managed = crate::mpv_installer::managed_mpv_exe_path(data_dir);
        paths.mpv_preferred.insert(0, managed.clone());
        paths.mpv.insert(0, managed);
        paths
    }
}

fn env_path_dirs() -> Vec<PathBuf> {
    std::env::var_os("PATH")
        .map(|v| std::env::split_paths(&v).collect())
        .unwrap_or_default()
}

fn find_executable_with_preferred(
    preferred: &[PathBuf],
    names: &[&str],
    path_dirs: &[PathBuf],
    extra: &[PathBuf],
) -> Option<PathBuf> {
    for candidate in preferred {
        if candidate.is_file() {
            return Some(candidate.clone());
        }
    }
    find_executable(names, path_dirs, extra)
}

fn find_executable(names: &[&str], path_dirs: &[PathBuf], extra: &[PathBuf]) -> Option<PathBuf> {
    for dir in path_dirs {
        for name in names {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    for candidate in extra {
        if candidate.is_file() {
            return Some(candidate.clone());
        }
    }
    None
}

fn is_unsafe_shell_script(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("bat") || e.eq_ignore_ascii_case("cmd"))
}

/// Validate a user-configured Custom player executable path without invoking any shell.
pub fn validate_custom_exe_with(
    custom_exe: Option<&str>,
    path_dirs: &[PathBuf],
) -> Result<PathBuf, ReplayLaunchError> {
    let trimmed = custom_exe.map(str::trim).unwrap_or("");
    if trimmed.is_empty() {
        return Err(ReplayLaunchError::MissingCustomExecutable);
    }
    let candidate = PathBuf::from(trimmed);
    if is_unsafe_shell_script(&candidate) {
        return Err(ReplayLaunchError::UnsafeShellScript(candidate));
    }
    if candidate.is_file() {
        return Ok(candidate);
    }
    // If bare executable name without path separators, search PATH safely.
    if candidate.components().count() == 1 {
        let mut names = vec![trimmed.to_string()];
        if cfg!(windows) && candidate.extension().is_none() {
            names.push(format!("{trimmed}.exe"));
        }
        for dir in path_dirs {
            for name in &names {
                let p = dir.join(name);
                if p.is_file() {
                    if is_unsafe_shell_script(&p) {
                        return Err(ReplayLaunchError::UnsafeShellScript(p));
                    }
                    return Ok(p);
                }
            }
        }
    }
    Err(ReplayLaunchError::MissingCustomExecutable)
}

/// Resolve the active video player backend using injectable search paths (for unit tests).
pub fn resolve_player_backend_with(
    kind: ReplayPlayerKind,
    custom_exe: Option<&str>,
    path_dirs: &[PathBuf],
    extra: &PlayerSearchPaths,
) -> Result<ResolvedBackend, ReplayLaunchError> {
    let mpv_names: &[&str] = if cfg!(windows) {
        &["mpv.exe", "mpv"]
    } else {
        &["mpv"]
    };
    let ffplay_names: &[&str] = if cfg!(windows) {
        &["ffplay.exe", "ffplay"]
    } else {
        &["ffplay"]
    };
    let vlc_names: &[&str] = if cfg!(windows) {
        &["vlc.exe", "vlc"]
    } else {
        &["vlc"]
    };

    match kind {
        ReplayPlayerKind::Auto => {
            if let Some(p) = find_executable_with_preferred(
                &extra.mpv_preferred,
                mpv_names,
                path_dirs,
                &extra.mpv,
            ) {
                Ok(ResolvedBackend::Mpv(p))
            } else if let Some(p) = find_executable(ffplay_names, path_dirs, &extra.ffplay) {
                Ok(ResolvedBackend::Ffplay(p))
            } else if let Some(p) = find_executable(vlc_names, path_dirs, &extra.vlc) {
                Ok(ResolvedBackend::Vlc(p))
            } else {
                Ok(ResolvedBackend::OsDefault)
            }
        }
        ReplayPlayerKind::Mpv => {
            find_executable_with_preferred(&extra.mpv_preferred, mpv_names, path_dirs, &extra.mpv)
                .map(ResolvedBackend::Mpv)
                .ok_or(ReplayLaunchError::PlayerNotFound("mpv"))
        }
        ReplayPlayerKind::Ffplay => find_executable(ffplay_names, path_dirs, &extra.ffplay)
            .map(ResolvedBackend::Ffplay)
            .ok_or(ReplayLaunchError::PlayerNotFound("ffplay")),
        ReplayPlayerKind::Vlc => find_executable(vlc_names, path_dirs, &extra.vlc)
            .map(ResolvedBackend::Vlc)
            .ok_or(ReplayLaunchError::PlayerNotFound("VLC")),
        ReplayPlayerKind::OsDefault => Ok(ResolvedBackend::OsDefault),
        ReplayPlayerKind::Custom => {
            validate_custom_exe_with(custom_exe, path_dirs).map(ResolvedBackend::Custom)
        }
    }
}

/// Resolve the active video player backend on the host OS, prioritizing the managed
/// `<data_dir>\players\mpv\mpv.exe` sidecar first ahead of `PATH` and system install paths (`ADR-0008`).
pub fn resolve_player_backend_with_data_dir(
    kind: ReplayPlayerKind,
    custom_exe: Option<&str>,
    data_dir: &Path,
) -> Result<ResolvedBackend, ReplayLaunchError> {
    resolve_player_backend_with(
        kind,
        custom_exe,
        &env_path_dirs(),
        &PlayerSearchPaths::platform_defaults_with_data_dir(data_dir),
    )
}

/// Format milliseconds as `MM:SS` (or `HH:MM:SS` if `>= 1 hour`).
pub fn format_mm_ss(ms: u64) -> String {
    let total_secs = ms / 1_000;
    let hours = total_secs / 3_600;
    let mins = (total_secs % 3_600) / 60;
    let secs = total_secs % 60;
    if hours > 0 {
        format!("{hours}:{mins:02}:{secs:02}")
    } else {
        format!("{mins:02}:{secs:02}")
    }
}

/// Format milliseconds as fixed `HH:MM:SS`.
pub fn format_hms(ms: u64) -> String {
    let total_secs = ms / 1_000;
    let hours = total_secs / 3_600;
    let mins = (total_secs % 3_600) / 60;
    let secs = total_secs % 60;
    format!("{hours:02}:{mins:02}:{secs:02}")
}

/// Split a custom argument template on ASCII whitespace respecting balanced single/double quotes.
/// Zero shell execution; placeholders are expanded per-token afterwards so paths containing spaces
/// or shell metacharacters remain a single literal argv element (`GV6`).
pub fn tokenize_custom_args(template: &str) -> Result<Vec<String>, ReplayLaunchError> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut in_token = false;

    for ch in template.chars() {
        match quote {
            Some(q) => {
                if ch == q {
                    quote = None;
                } else {
                    cur.push(ch);
                }
            }
            None => {
                if ch == '"' || ch == '\'' {
                    quote = Some(ch);
                    in_token = true;
                } else if ch.is_ascii_whitespace() {
                    if in_token {
                        tokens.push(std::mem::take(&mut cur));
                        in_token = false;
                    }
                } else {
                    cur.push(ch);
                    in_token = true;
                }
            }
        }
    }

    if let Some(q) = quote {
        return Err(ReplayLaunchError::InvalidCustomArgs(format!(
            "unclosed quote {q}"
        )));
    }
    if in_token {
        tokens.push(cur);
    }
    Ok(tokens)
}

/// Tokenize and expand custom player arguments directly into argv strings (never invoking a shell).
pub fn expand_custom_args(
    template: &str,
    video_path: &Path,
    target_ms: u64,
) -> Result<Vec<String>, ReplayLaunchError> {
    let raw_tokens = tokenize_custom_args(template)?;
    let file_str = video_path.to_string_lossy();
    let seconds = format!("{:.3}", target_ms as f64 / 1_000.0);
    let seconds_int = (target_ms / 1_000).to_string();
    let ms = target_ms.to_string();
    let hms = format_hms(target_ms);

    let mut out = Vec::with_capacity(raw_tokens.len());
    for token in raw_tokens {
        let expanded = token
            .replace("{file}", &file_str)
            .replace("{seconds}", &seconds)
            .replace("{seconds_int}", &seconds_int)
            .replace("{ms}", &ms)
            .replace("{hms}", &hms);
        out.push(expanded);
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// mpv JSON IPC formatting & parsing helpers (pure, unit-tested)
// ---------------------------------------------------------------------------

pub fn mpv_seek_cmd(target_ms: u64) -> String {
    format!(
        "{{\"command\":[\"seek\",{:.3},\"absolute\",\"exact\"]}}\n",
        target_ms as f64 / 1_000.0
    )
}

pub fn mpv_set_start_none_cmd(request_id: u64) -> String {
    format!("{{\"command\":[\"set_property\",\"start\",\"none\"],\"request_id\":{request_id}}}\n")
}

pub fn mpv_loadfile_cmd_with_id(video_path: &Path, request_id: u64) -> String {
    let payload = serde_json::json!({
        "command": ["loadfile", video_path.to_string_lossy(), "replace"],
        "request_id": request_id
    });
    format!("{payload}\n")
}

pub fn mpv_cycle_pause_cmd() -> String {
    "{\"command\":[\"cycle\",\"pause\"]}\n".to_string()
}

pub fn mpv_set_pause_cmd(paused: bool) -> String {
    format!("{{\"command\":[\"set_property\",\"pause\",{paused}]}}\n")
}

pub fn mpv_set_ab_loop_a_cmd(start_ms: Option<u64>) -> String {
    match start_ms {
        Some(ms) => format!(
            "{{\"command\":[\"set_property\",\"ab-loop-a\",{:.3}]}}\n",
            ms as f64 / 1_000.0
        ),
        None => "{\"command\":[\"set_property\",\"ab-loop-a\",\"no\"]}\n".to_string(),
    }
}

pub fn mpv_set_ab_loop_b_cmd(end_ms: Option<u64>) -> String {
    match end_ms {
        Some(ms) => format!(
            "{{\"command\":[\"set_property\",\"ab-loop-b\",{:.3}]}}\n",
            ms as f64 / 1_000.0
        ),
        None => "{\"command\":[\"set_property\",\"ab-loop-b\",\"no\"]}\n".to_string(),
    }
}

pub fn mpv_set_speed_cmd(speed: ReplaySpeed) -> String {
    format!(
        "{{\"command\":[\"set_property\",\"speed\",{}]}}\n",
        speed.arg_value()
    )
}

pub fn mpv_get_time_pos_cmd(request_id: u64) -> String {
    format!("{{\"command\":[\"get_property\",\"time-pos\"],\"request_id\":{request_id}}}\n")
}

pub fn mpv_get_pause_cmd(request_id: u64) -> String {
    format!("{{\"command\":[\"get_property\",\"pause\"],\"request_id\":{request_id}}}\n")
}

pub fn mpv_quit_cmd() -> String {
    "{\"command\":[\"quit\"]}\n".to_string()
}

/// Parsed newline-delimited `mpv` JSON IPC message (event or request reply).
#[derive(Clone, Debug, PartialEq)]
pub enum MpvIpcMessage {
    Event {
        name: String,
        reason: Option<String>,
    },
    Reply {
        request_id: u64,
        success: bool,
        data: Option<serde_json::Value>,
    },
}

pub fn parse_mpv_ipc_message(line: &str) -> Option<MpvIpcMessage> {
    let val: serde_json::Value = serde_json::from_str(line.trim()).ok()?;
    let obj = val.as_object()?;
    if let Some(ev) = obj.get("event").and_then(serde_json::Value::as_str) {
        let reason = obj
            .get("reason")
            .and_then(serde_json::Value::as_str)
            .map(ToOwned::to_owned);
        return Some(MpvIpcMessage::Event {
            name: ev.to_string(),
            reason,
        });
    }
    let request_id = obj.get("request_id").and_then(serde_json::Value::as_u64)?;
    let success = obj.get("error").and_then(serde_json::Value::as_str) == Some("success");
    let data = obj.get("data").cloned();
    Some(MpvIpcMessage::Reply {
        request_id,
        success,
        data,
    })
}

// ---------------------------------------------------------------------------
// Injectable ProcessLauncher seam (`SystemProcessLauncher` & `MockProcessLauncher`)
// ---------------------------------------------------------------------------

pub trait SpawnedProcess: Send {
    fn is_alive(&mut self) -> bool;
    fn terminate(&mut self);
}

pub trait ProcessLauncher: Send + Sync {
    fn spawn(&self, program: &Path, args: &[String]) -> Result<Box<dyn SpawnedProcess>, String>;
}

struct SystemSpawnedProcess(Child);

impl SpawnedProcess for SystemSpawnedProcess {
    fn is_alive(&mut self) -> bool {
        matches!(self.0.try_wait(), Ok(None))
    }

    fn terminate(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Production OS process launcher executing direct argv with zero shell invocation.
pub struct SystemProcessLauncher;

impl ProcessLauncher for SystemProcessLauncher {
    fn spawn(&self, program: &Path, args: &[String]) -> Result<Box<dyn SpawnedProcess>, String> {
        let child = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(Box::new(SystemSpawnedProcess(child)))
    }
}

#[cfg(test)]
struct MockSpawnedProcess {
    alive: Arc<AtomicBool>,
    terminated: Arc<AtomicBool>,
}

#[cfg(test)]
impl SpawnedProcess for MockSpawnedProcess {
    fn is_alive(&mut self) -> bool {
        self.alive.load(Ordering::Acquire) && !self.terminated.load(Ordering::Acquire)
    }

    fn terminate(&mut self) {
        self.terminated.store(true, Ordering::Release);
        self.alive.store(false, Ordering::Release);
    }
}

#[cfg(test)]
type RecordedCalls = Arc<Mutex<Vec<(PathBuf, Vec<String>)>>>;

/// Recording test launcher that never spawns real OS binaries.
#[cfg(test)]
#[derive(Clone, Default)]
pub struct MockProcessLauncher {
    calls: RecordedCalls,
    terminations: Arc<Mutex<Vec<Arc<AtomicBool>>>>,
    fail_with: Arc<Mutex<Option<String>>>,
}

#[cfg(test)]
impl MockProcessLauncher {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn calls(&self) -> Vec<(PathBuf, Vec<String>)> {
        self.calls.lock().unwrap().clone()
    }

    pub fn termination_count(&self) -> usize {
        self.terminations
            .lock()
            .unwrap()
            .iter()
            .filter(|t| t.load(Ordering::Acquire))
            .count()
    }

    pub fn set_fail_with(&self, err: Option<String>) {
        *self.fail_with.lock().unwrap() = err;
    }
}

#[cfg(test)]
impl ProcessLauncher for MockProcessLauncher {
    fn spawn(&self, program: &Path, args: &[String]) -> Result<Box<dyn SpawnedProcess>, String> {
        if let Some(err) = self.fail_with.lock().unwrap().clone() {
            return Err(err);
        }
        self.calls
            .lock()
            .unwrap()
            .push((program.to_path_buf(), args.to_vec()));
        let alive = Arc::new(AtomicBool::new(true));
        let terminated = Arc::new(AtomicBool::new(false));
        self.terminations
            .lock()
            .unwrap()
            .push(Arc::clone(&terminated));
        Ok(Box::new(MockSpawnedProcess { alive, terminated }))
    }
}

// ---------------------------------------------------------------------------
// Background `"mpv-ipc"` worker thread (zero UI-thread pipe/socket blocking)
// ---------------------------------------------------------------------------

enum MpvCommand {
    Seek {
        target_ms: u64,
        play_mode: PlayMode,
        loop_action: LoopAction,
    },
    LoadAndSeek {
        video_path: PathBuf,
        target_ms: u64,
        play_mode: PlayMode,
        loop_action: LoopAction,
        speed: Option<ReplaySpeed>,
    },
    SetLoop(LoopAction),
    SetSpeed(ReplaySpeed),
    TogglePause,
    Quit,
}

enum MpvEvent {
    Connected {
        video_path: PathBuf,
    },
    Status {
        video_path: PathBuf,
        pos_ms: u64,
        paused: bool,
        /// Stamped ONLY inside the IPC worker on a successful `time-pos` reply (`R1`).
        updated_at: Option<Instant>,
    },
    FileError,
    Disconnected,
}

struct MpvWorkerHandle {
    cmd_tx: mpsc::Sender<MpvCommand>,
    evt_rx: mpsc::Receiver<MpvEvent>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
    child: Option<Box<dyn SpawnedProcess>>,
    active_video: PathBuf,
    connected: bool,
}

impl MpvWorkerHandle {
    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = self.cmd_tx.send(MpvCommand::Quit);
        if let Some(mut child) = self.child.take() {
            // Give mpv a brief moment to quit cleanly via IPC before terminating the child.
            if self.connected {
                thread::sleep(Duration::from_millis(25));
            }
            if child.is_alive() {
                child.terminate();
            }
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
        self.connected = false;
    }
}

impl Drop for MpvWorkerHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn next_mpv_ipc_endpoint() -> String {
    static SEQ: AtomicU64 = AtomicU64::new(1);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    #[cfg(windows)]
    {
        format!(r"\\.\pipe\nem-pvp-coach-mpv-{pid}-{seq}")
    }
    #[cfg(not(windows))]
    {
        std::env::temp_dir()
            .join(format!("nem-pvp-coach-mpv-{pid}-{seq}.sock"))
            .to_string_lossy()
            .into_owned()
    }
}

#[cfg(windows)]
fn connect_mpv_stream(endpoint: &str) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(endpoint)
}

#[cfg(unix)]
fn connect_mpv_stream(endpoint: &str) -> std::io::Result<std::os::unix::net::UnixStream> {
    let stream = std::os::unix::net::UnixStream::connect(endpoint)?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
    Ok(stream)
}

fn write_loop_action<W: Write>(writer: &mut W, action: LoopAction) -> std::io::Result<()> {
    match action {
        LoopAction::Arm(win) => {
            writer.write_all(mpv_set_ab_loop_a_cmd(Some(win.start_ms)).as_bytes())?;
            writer.write_all(mpv_set_ab_loop_b_cmd(Some(win.end_ms)).as_bytes())?;
        }
        LoopAction::Clear => {
            writer.write_all(mpv_set_ab_loop_a_cmd(None).as_bytes())?;
            writer.write_all(mpv_set_ab_loop_b_cmd(None).as_bytes())?;
        }
    }
    Ok(())
}

struct MpvLoopState {
    current_video: PathBuf,
    file_ready: bool,
    awaiting_file_loaded: bool,
    loadfile_reply_seen: bool,
    pending_load_req_id: Option<u64>,
    min_ready_time_req_id: u64,
    pending_seek_after_load: Option<u64>,
    pending_unpause_after_load: bool,
    pending_loop_after_load: Option<LoopAction>,
    pending_speed_after_load: Option<ReplaySpeed>,
    pending_after_load_from_load: bool,
}

fn flush_pending_after_ready<W: Write>(writer: &mut W, st: &mut MpvLoopState) -> bool {
    st.pending_after_load_from_load = false;
    let mut wrote = false;
    if let Some(seek_ms) = st.pending_seek_after_load.take() {
        if writer.write_all(mpv_seek_cmd(seek_ms).as_bytes()).is_err() {
            return false;
        }
        wrote = true;
    }
    if std::mem::take(&mut st.pending_unpause_after_load) {
        if writer
            .write_all(mpv_set_pause_cmd(false).as_bytes())
            .is_err()
        {
            return false;
        }
        wrote = true;
    }
    if let Some(loop_action) = st.pending_loop_after_load.take() {
        if write_loop_action(writer, loop_action).is_err() {
            return false;
        }
        wrote = true;
    }
    if let Some(speed) = st.pending_speed_after_load.take() {
        if writer
            .write_all(mpv_set_speed_cmd(speed).as_bytes())
            .is_err()
        {
            return false;
        }
        wrote = true;
    }
    !wrote || writer.flush().is_ok()
}

/// Handle an incoming `mpv` event; returns `false` on fatal stream write error.
fn handle_mpv_event<W: Write>(
    writer: &mut W,
    st: &mut MpvLoopState,
    name: &str,
    reason: Option<&str>,
    evt_tx: &mpsc::Sender<MpvEvent>,
    on_event: &(dyn Fn() + Send + Sync),
) -> bool {
    if name == "file-loaded" {
        // Ignore stale `file-loaded` emitted before the active `loadfile` reply.
        if st.loadfile_reply_seen {
            st.file_ready = true;
            st.awaiting_file_loaded = false;
            return flush_pending_after_ready(writer, st);
        }
    } else if name == "end-file" && reason == Some("error") {
        // G6: Ignore outgoing file's `end-file` error while `!loadfile_reply_seen`.
        // Only clear pending load state once `loadfile_reply_seen` is true (or outside an in-flight loadfile).
        if st.loadfile_reply_seen {
            st.current_video.clear();
            st.file_ready = false;
            st.awaiting_file_loaded = false;
            st.pending_seek_after_load = None;
            st.pending_unpause_after_load = false;
            st.pending_loop_after_load = None;
            st.pending_after_load_from_load = false;
            let _ = evt_tx.send(MpvEvent::FileError);
            on_event();
        }
    }
    true
}

fn run_mpv_ipc_loop<S: std::io::Read + Write>(
    stream: S,
    initial_video: PathBuf,
    cmd_rx: &mpsc::Receiver<MpvCommand>,
    evt_tx: &mpsc::Sender<MpvEvent>,
    stop: &AtomicBool,
    on_event: &(dyn Fn() + Send + Sync),
) {
    let mut reader = BufReader::new(stream);
    let _ = evt_tx.send(MpvEvent::Connected {
        video_path: initial_video.clone(),
    });
    on_event();

    let mut req_seq: u64 = 1;
    let mut last_poll = Instant::now() - Duration::from_secs(1);
    let mut last_pos_ms: u64 = 0;
    let mut last_paused = true;
    // R1: Stamped ONLY on a successful `time-pos` reply inside this IPC worker.
    let mut last_time_pos_at: Option<Instant> = None;

    // B1 / R1 (match-switch) / R2:
    // - On fresh connect, `awaiting_file_loaded` starts false and `loadfile_reply_seen` starts true,
    //   so either `file-loaded` or a post-connect `time-pos` success marks `file_ready = true` and
    //   flushes queued seek, PlayMode::Play unpause, LoopAction, and ReplaySpeed.
    // - On match switch (`LoadAndSeek`), `awaiting_file_loaded` becomes true and `loadfile_reply_seen`
    //   resets to false so stale `time-pos` replies NEVER mark the new file ready; pending commands
    //   wait strictly for `Event("file-loaded")` after the `loadfile` reply.
    let mut st = MpvLoopState {
        current_video: initial_video,
        file_ready: false,
        awaiting_file_loaded: false,
        loadfile_reply_seen: true,
        pending_load_req_id: None,
        min_ready_time_req_id: 1,
        pending_seek_after_load: None,
        pending_unpause_after_load: false,
        pending_loop_after_load: None,
        pending_speed_after_load: None,
        pending_after_load_from_load: false,
    };
    let mut line = String::new();

    while !stop.load(Ordering::Acquire) {
        // Drain pending commands with documented PlayMode/LoopAction/Speed coalescing (G6, R2).
        let mut quit = false;
        let mut pending_load: Option<(PathBuf, u64, PlayMode, LoopAction, Option<ReplaySpeed>)> =
            None;
        let mut pending_seek: Option<(u64, PlayMode, LoopAction)> = None;
        let mut pending_standalone_loop: Option<LoopAction> = None;
        let mut pending_standalone_speed: Option<ReplaySpeed> = None;
        let mut toggle_count: usize = 0;

        let mut ingest = |cmd: MpvCommand| match cmd {
            MpvCommand::Quit => quit = true,
            MpvCommand::LoadAndSeek {
                video_path,
                target_ms,
                play_mode,
                loop_action,
                speed,
            } => {
                let merged_speed = speed.or(pending_standalone_speed);
                pending_load = Some((video_path, target_ms, play_mode, loop_action, merged_speed));
                pending_seek = None;
                pending_standalone_loop = None;
                pending_standalone_speed = None;
            }
            MpvCommand::Seek {
                target_ms,
                play_mode,
                loop_action,
            } => {
                if let Some((_, ref mut p_target, ref mut p_mode, ref mut p_loop, _)) = pending_load
                {
                    *p_target = target_ms;
                    *p_loop = loop_action;
                    // Sticky Play on Seek coalesced onto pending LoadAndSeek (G6).
                    if play_mode == PlayMode::Play {
                        *p_mode = PlayMode::Play;
                    }
                } else {
                    // Seek coalesced onto prior Seek uses the latest Seek's target, PlayMode, and LoopAction.
                    pending_seek = Some((target_ms, play_mode, loop_action));
                    pending_standalone_loop = None;
                }
            }
            MpvCommand::SetLoop(action) => {
                if let Some((_, _, _, ref mut p_loop, _)) = pending_load {
                    *p_loop = action;
                } else if let Some((_, _, ref mut p_loop)) = pending_seek {
                    *p_loop = action;
                } else {
                    pending_standalone_loop = Some(action);
                }
            }
            MpvCommand::SetSpeed(speed) => {
                if let Some((_, _, _, _, ref mut p_speed)) = pending_load {
                    *p_speed = Some(speed);
                } else {
                    pending_standalone_speed = Some(speed);
                }
            }
            MpvCommand::TogglePause => toggle_count += 1,
        };

        match cmd_rx.recv_timeout(Duration::from_millis(25)) {
            Ok(first) => {
                ingest(first);
                while let Ok(next) = cmd_rx.try_recv() {
                    ingest(next);
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }

        if quit || stop.load(Ordering::Acquire) {
            let _ = reader.get_mut().write_all(mpv_quit_cmd().as_bytes());
            let _ = reader.get_mut().flush();
            break;
        }

        if let Some((path, target_ms, play_mode, loop_action, speed)) = pending_load {
            st.current_video = path;
            st.file_ready = false;
            st.awaiting_file_loaded = true;
            st.loadfile_reply_seen = false;
            st.pending_seek_after_load = Some(target_ms);
            st.pending_unpause_after_load = play_mode == PlayMode::Play;
            st.pending_loop_after_load = Some(loop_action);
            if let Some(sp) = speed {
                st.pending_speed_after_load = Some(sp);
            }
            st.pending_after_load_from_load = true;

            let reset_id = req_seq;
            req_seq += 1;
            let load_id = req_seq;
            req_seq += 1;
            st.pending_load_req_id = Some(load_id);
            let reset_cmd = mpv_set_start_none_cmd(reset_id);
            let load_cmd = mpv_loadfile_cmd_with_id(&st.current_video, load_id);
            if reader.get_mut().write_all(reset_cmd.as_bytes()).is_err()
                || reader.get_mut().write_all(load_cmd.as_bytes()).is_err()
                || reader.get_mut().flush().is_err()
            {
                break;
            }

            let mut reset_replied = false;
            for _ in 0..128 {
                if stop.load(Ordering::Acquire) || (reset_replied && st.loadfile_reply_seen) {
                    break;
                }
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) => {
                        let _ = evt_tx.send(MpvEvent::Disconnected);
                        on_event();
                        return;
                    }
                    Ok(_) => match parse_mpv_ipc_message(&line) {
                        Some(MpvIpcMessage::Event { name, reason }) => {
                            if !handle_mpv_event(
                                reader.get_mut(),
                                &mut st,
                                &name,
                                reason.as_deref(),
                                evt_tx,
                                on_event,
                            ) {
                                let _ = evt_tx.send(MpvEvent::Disconnected);
                                on_event();
                                return;
                            }
                        }
                        Some(MpvIpcMessage::Reply { request_id, .. }) => {
                            if request_id == reset_id {
                                reset_replied = true;
                            } else if st.pending_load_req_id == Some(request_id) {
                                st.pending_load_req_id = None;
                                st.loadfile_reply_seen = true;
                                st.min_ready_time_req_id = req_seq;
                            }
                        }
                        _ => {}
                    },
                    Err(e)
                        if matches!(
                            e.kind(),
                            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                        ) =>
                    {
                        break;
                    }
                    Err(_) => {
                        let _ = evt_tx.send(MpvEvent::Disconnected);
                        on_event();
                        return;
                    }
                }
            }
        } else if let Some((target_ms, play_mode, loop_action)) = pending_seek {
            if !st.file_ready {
                st.pending_seek_after_load = Some(target_ms);
                if st.pending_after_load_from_load {
                    if play_mode == PlayMode::Play {
                        st.pending_unpause_after_load = true;
                    }
                } else {
                    st.pending_unpause_after_load = play_mode == PlayMode::Play;
                }
                st.pending_loop_after_load = Some(loop_action);
            } else {
                let mut ok = reader
                    .get_mut()
                    .write_all(mpv_seek_cmd(target_ms).as_bytes())
                    .is_ok();
                if ok && play_mode == PlayMode::Play {
                    ok = reader
                        .get_mut()
                        .write_all(mpv_set_pause_cmd(false).as_bytes())
                        .is_ok();
                }
                if ok {
                    ok = write_loop_action(reader.get_mut(), loop_action).is_ok();
                }
                if !ok || reader.get_mut().flush().is_err() {
                    break;
                }
            }
        }

        // R2: Hold/order standalone `set_loop` while `!file_ready` so an `Arm` for the new file
        // is not prematurely sent or overwritten by a pending load action.
        if let Some(loop_action) = pending_standalone_loop {
            if !st.file_ready {
                st.pending_loop_after_load = Some(loop_action);
            } else if write_loop_action(reader.get_mut(), loop_action).is_err()
                || reader.get_mut().flush().is_err()
            {
                break;
            }
        }

        if let Some(speed) = pending_standalone_speed {
            if !st.file_ready {
                st.pending_speed_after_load = Some(speed);
            } else if reader
                .get_mut()
                .write_all(mpv_set_speed_cmd(speed).as_bytes())
                .is_err()
                || reader.get_mut().flush().is_err()
            {
                break;
            }
        }

        for _ in 0..toggle_count {
            if reader
                .get_mut()
                .write_all(mpv_cycle_pause_cmd().as_bytes())
                .is_err()
                || reader.get_mut().flush().is_err()
            {
                break;
            }
        }

        let poll_interval = if !st.file_ready || st.pending_seek_after_load.is_some() {
            Duration::from_millis(50)
        } else {
            Duration::from_millis(250)
        };
        if last_poll.elapsed() >= poll_interval {
            last_poll = Instant::now();
            let time_id = req_seq;
            req_seq += 1;
            let pause_id = req_seq;
            req_seq += 1;
            let req_time = mpv_get_time_pos_cmd(time_id);
            let req_pause = mpv_get_pause_cmd(pause_id);
            if reader.get_mut().write_all(req_time.as_bytes()).is_err()
                || reader.get_mut().write_all(req_pause.as_bytes()).is_err()
                || reader.get_mut().flush().is_err()
            {
                break;
            }

            let mut time_replied = false;
            let mut pause_replied = false;
            let mut got_valid_status = false;
            for _ in 0..128 {
                if stop.load(Ordering::Acquire) || (time_replied && pause_replied) {
                    break;
                }
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) => {
                        let _ = evt_tx.send(MpvEvent::Disconnected);
                        on_event();
                        return;
                    }
                    Ok(_) => match parse_mpv_ipc_message(&line) {
                        Some(MpvIpcMessage::Event { name, reason }) => {
                            if !handle_mpv_event(
                                reader.get_mut(),
                                &mut st,
                                &name,
                                reason.as_deref(),
                                evt_tx,
                                on_event,
                            ) {
                                let _ = evt_tx.send(MpvEvent::Disconnected);
                                on_event();
                                return;
                            }
                        }
                        Some(MpvIpcMessage::Reply {
                            request_id,
                            success,
                            data,
                        }) => {
                            if st.pending_load_req_id == Some(request_id) {
                                st.pending_load_req_id = None;
                                st.loadfile_reply_seen = true;
                                st.min_ready_time_req_id = req_seq;
                            } else if request_id == time_id {
                                time_replied = true;
                                if success
                                    && let Some(secs) = data
                                        .as_ref()
                                        .and_then(serde_json::Value::as_f64)
                                        .filter(|s| s.is_finite() && *s >= 0.0)
                                {
                                    last_pos_ms = (secs * 1_000.0).round() as u64;
                                    // R1: Stamp updated_at ONLY on successful time-pos reply.
                                    last_time_pos_at = Some(Instant::now());
                                    got_valid_status = true;
                                    // G5 / G6: On initial connect (`!awaiting_file_loaded`),
                                    // a post-connect `time-pos` success marks `file_ready = true`
                                    // and flushes queued seek, unpause, loop, and speed properties.
                                    // During `LoadAndSeek` (`awaiting_file_loaded == true`), ignore
                                    // `time-pos` for readiness and wait strictly for `file-loaded`.
                                    if !st.file_ready
                                        && !st.awaiting_file_loaded
                                        && st.loadfile_reply_seen
                                        && request_id >= st.min_ready_time_req_id
                                    {
                                        st.file_ready = true;
                                        if !flush_pending_after_ready(reader.get_mut(), &mut st) {
                                            let _ = evt_tx.send(MpvEvent::Disconnected);
                                            on_event();
                                            return;
                                        }
                                    }
                                }
                            } else if request_id == pause_id {
                                pause_replied = true;
                                if success
                                    && let Some(p) =
                                        data.as_ref().and_then(serde_json::Value::as_bool)
                                {
                                    last_paused = p;
                                    got_valid_status = true;
                                }
                            }
                        }
                        _ => {}
                    },
                    Err(e)
                        if matches!(
                            e.kind(),
                            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                        ) =>
                    {
                        break;
                    }
                    Err(_) => {
                        let _ = evt_tx.send(MpvEvent::Disconnected);
                        on_event();
                        return;
                    }
                }
            }

            if got_valid_status
                && !st.awaiting_file_loaded
                && !st.current_video.as_os_str().is_empty()
            {
                let _ = evt_tx.send(MpvEvent::Status {
                    video_path: st.current_video.clone(),
                    pos_ms: last_pos_ms,
                    paused: last_paused,
                    updated_at: last_time_pos_at,
                });
                on_event();
            }
        }
    }

    let _ = evt_tx.send(MpvEvent::Disconnected);
    on_event();
}

fn spawn_mpv_ipc_worker(
    endpoint: String,
    video_path: PathBuf,
    on_event: Arc<dyn Fn() + Send + Sync>,
) -> (
    mpsc::Sender<MpvCommand>,
    mpsc::Receiver<MpvEvent>,
    Arc<AtomicBool>,
    Option<JoinHandle<()>>,
) {
    let (cmd_tx, cmd_rx) = mpsc::channel::<MpvCommand>();
    let (evt_tx, evt_rx) = mpsc::channel::<MpvEvent>();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_worker = Arc::clone(&stop);

    let handle = thread::Builder::new()
        .name("mpv-ipc".into())
        .spawn(move || {
            let mut connected_stream = None;
            for _ in 0..30 {
                if stop_worker.load(Ordering::Acquire) {
                    return;
                }
                match connect_mpv_stream(&endpoint) {
                    Ok(s) => {
                        connected_stream = Some(s);
                        break;
                    }
                    Err(_) => thread::sleep(Duration::from_millis(100)),
                }
            }
            let Some(stream) = connected_stream else {
                let _ = evt_tx.send(MpvEvent::Disconnected);
                on_event();
                return;
            };
            run_mpv_ipc_loop(
                stream,
                video_path,
                &cmd_rx,
                &evt_tx,
                &stop_worker,
                on_event.as_ref(),
            );
            #[cfg(unix)]
            let _ = std::fs::remove_file(&endpoint);
        })
        .ok();

    (cmd_tx, evt_rx, stop, handle)
}

/// Process-isolated external video player controller (`ADR-0005`).
pub struct PlayerBridge {
    launcher: Arc<dyn ProcessLauncher>,
    connect_real_ipc: bool,
    on_ipc_event: Arc<dyn Fn() + Send + Sync>,
    mpv: Option<MpvWorkerHandle>,
    ffplay_child: Option<Box<dyn SpawnedProcess>>,
    live_state: Option<LiveVideoState>,
    #[cfg(test)]
    recorded_ipc: Vec<String>,
}

impl PlayerBridge {
    pub fn new(on_ipc_event: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self {
            launcher: Arc::new(SystemProcessLauncher),
            connect_real_ipc: true,
            on_ipc_event,
            mpv: None,
            ffplay_child: None,
            live_state: None,
            #[cfg(test)]
            recorded_ipc: Vec::new(),
        }
    }

    #[cfg(test)]
    pub fn with_launcher(launcher: Arc<dyn ProcessLauncher>) -> Self {
        Self {
            launcher,
            connect_real_ipc: false,
            on_ipc_event: Arc::new(|| {}),
            mpv: None,
            ffplay_child: None,
            live_state: None,
            recorded_ipc: Vec::new(),
        }
    }

    #[cfg(test)]
    pub fn set_launcher_for_test(&mut self, launcher: Arc<dyn ProcessLauncher>) {
        self.shutdown();
        self.launcher = launcher;
        self.connect_real_ipc = false;
        self.recorded_ipc.clear();
    }

    #[cfg(test)]
    pub fn recorded_ipc_commands(&self) -> &[String] {
        &self.recorded_ipc
    }

    pub fn live_video_state(&self) -> Option<&LiveVideoState> {
        self.live_state.as_ref()
    }

    pub fn is_mpv_connected(&self) -> bool {
        self.live_state.as_ref().is_some_and(|s| s.connected)
            || self.mpv.as_ref().is_some_and(|m| m.connected)
    }

    /// Non-blocking poll draining status updates from the background `"mpv-ipc"` worker thread.
    pub fn poll_ipc(&mut self) -> bool {
        let mut changed = false;
        let mut disconnected = false;
        if let Some(mpv) = self.mpv.as_mut() {
            if let Some(child) = mpv.child.as_mut()
                && !child.is_alive()
            {
                disconnected = true;
            }
            while let Ok(evt) = mpv.evt_rx.try_recv() {
                match evt {
                    MpvEvent::Connected { video_path } => {
                        mpv.connected = true;
                        mpv.active_video = video_path.clone();
                        // R1: Never stamp `updated_at` fresh on Connected; wait for a successful time-pos reply.
                        self.live_state = Some(LiveVideoState {
                            video_path,
                            pos_ms: 0,
                            paused: true,
                            connected: true,
                            mapped_round: None,
                            updated_at: stale_instant(),
                        });
                        changed = true;
                    }
                    MpvEvent::Status {
                        video_path,
                        pos_ms,
                        paused,
                        updated_at,
                    } => {
                        mpv.connected = true;
                        mpv.active_video = video_path.clone();
                        // R1: Preserve the worker's `time-pos` timestamp verbatim (never re-stamp at drain time
                        // or on pause-only replies where `updated_at` is `None`).
                        let effective_updated_at = updated_at.unwrap_or_else(|| {
                            self.live_state
                                .as_ref()
                                .map_or_else(stale_instant, |s| s.updated_at)
                        });
                        self.live_state = Some(LiveVideoState {
                            video_path,
                            pos_ms,
                            paused,
                            connected: true,
                            mapped_round: None,
                            updated_at: effective_updated_at,
                        });
                        changed = true;
                    }
                    MpvEvent::FileError => {
                        mpv.active_video.clear();
                        if let Some(live) = self.live_state.as_mut() {
                            live.video_path.clear();
                            live.mapped_round = None;
                        }
                        changed = true;
                    }
                    MpvEvent::Disconnected => {
                        disconnected = true;
                    }
                }
            }
        }
        if disconnected {
            if let Some(mut mpv) = self.mpv.take() {
                mpv.shutdown();
            }
            if self.live_state.is_some() {
                self.live_state = None;
                changed = true;
            }
        }
        changed
    }

    /// Thin compatibility wrapper delegating to `launch_or_seek_with_options` with
    /// `PlayMode::Preserve`, `LoopAction::Clear`, and `speed: None`.
    #[allow(dead_code)] // Compatibility wrapper exercised by bridge unit tests.
    pub fn launch_or_seek(
        &mut self,
        backend: &ResolvedBackend,
        video_path: &Path,
        target_ms: u64,
        custom_args: &str,
    ) -> Result<LaunchOutcome, ReplayLaunchError> {
        self.launch_or_seek_with_options(
            backend,
            video_path,
            target_ms,
            custom_args,
            PlayMode::Preserve,
            LoopAction::Clear,
            None,
        )
    }

    /// Launch or seek `video_path` at `target_ms` with explicit `PlayMode`, atomic `LoopAction`,
    /// and optional `ReplaySpeed`.
    #[allow(clippy::too_many_arguments)]
    pub fn launch_or_seek_with_options(
        &mut self,
        backend: &ResolvedBackend,
        video_path: &Path,
        target_ms: u64,
        custom_args: &str,
        play_mode: PlayMode,
        loop_action: LoopAction,
        speed: Option<ReplaySpeed>,
    ) -> Result<LaunchOutcome, ReplayLaunchError> {
        if !video_path.is_file() {
            return Err(ReplayLaunchError::MissingFile(video_path.to_path_buf()));
        }

        match backend {
            ResolvedBackend::Mpv(exe) => {
                self.launch_or_seek_mpv(exe, video_path, target_ms, play_mode, loop_action, speed)
            }
            ResolvedBackend::Ffplay(exe) => {
                self.stop_mpv();
                if let Some(mut prev) = self.ffplay_child.take() {
                    prev.terminate();
                }
                let args = vec![
                    "-ss".to_string(),
                    format!("{:.3}", target_ms as f64 / 1_000.0),
                    "-window_title".to_string(),
                    "Nem PvP Coach Replay".to_string(),
                    video_path.to_string_lossy().into_owned(),
                ];
                let child = self
                    .launcher
                    .spawn(exe, &args)
                    .map_err(ReplayLaunchError::SpawnFailed)?;
                self.ffplay_child = Some(child);
                Ok(LaunchOutcome::LaunchedWithSeek {
                    backend_label: "ffplay",
                    target_ms,
                })
            }
            ResolvedBackend::Vlc(exe) => {
                self.stop_mpv();
                // G8: Pass sub-second `--start-time` without queuing duplicate playlist items.
                // Fallback note: if a host Windows VLC build ignores global `--start-time` on
                // reused single-instance invocations, pass per-item `:start-time=<sec:.3>` after
                // the media path instead.
                let args = vec![
                    "--one-instance".to_string(),
                    "--no-playlist-enqueue".to_string(),
                    format!("--start-time={:.3}", target_ms as f64 / 1_000.0),
                    video_path.to_string_lossy().into_owned(),
                ];
                let _child = self
                    .launcher
                    .spawn(exe, &args)
                    .map_err(ReplayLaunchError::SpawnFailed)?;
                Ok(LaunchOutcome::LaunchedWithSeek {
                    backend_label: "VLC",
                    target_ms,
                })
            }
            ResolvedBackend::Custom(exe) => {
                if is_unsafe_shell_script(exe) {
                    return Err(ReplayLaunchError::UnsafeShellScript(exe.clone()));
                }
                self.stop_mpv();
                let args = expand_custom_args(custom_args, video_path, target_ms)?;
                let _child = self
                    .launcher
                    .spawn(exe, &args)
                    .map_err(ReplayLaunchError::SpawnFailed)?;
                Ok(LaunchOutcome::LaunchedWithSeek {
                    backend_label: "Custom",
                    target_ms,
                })
            }
            ResolvedBackend::OsDefault => {
                self.stop_mpv();
                let program = os_default_open_program();
                let args = vec![video_path.to_string_lossy().into_owned()];
                let _child = self
                    .launcher
                    .spawn(Path::new(program), &args)
                    .map_err(ReplayLaunchError::SpawnFailed)?;
                Ok(LaunchOutcome::OpenedWithoutSeek { target_ms })
            }
        }
    }

    #[cfg(test)]
    fn record_loop_action(&mut self, action: LoopAction) {
        match action {
            LoopAction::Arm(win) => {
                self.recorded_ipc
                    .push(mpv_set_ab_loop_a_cmd(Some(win.start_ms)));
                self.recorded_ipc
                    .push(mpv_set_ab_loop_b_cmd(Some(win.end_ms)));
            }
            LoopAction::Clear => {
                self.recorded_ipc.push(mpv_set_ab_loop_a_cmd(None));
                self.recorded_ipc.push(mpv_set_ab_loop_b_cmd(None));
            }
        }
    }

    fn launch_or_seek_mpv(
        &mut self,
        exe: &Path,
        video_path: &Path,
        target_ms: u64,
        play_mode: PlayMode,
        loop_action: LoopAction,
        speed: Option<ReplaySpeed>,
    ) -> Result<LaunchOutcome, ReplayLaunchError> {
        let reuse = self
            .mpv
            .as_mut()
            .is_some_and(|m| m.child.as_mut().is_some_and(|c| c.is_alive()));

        if reuse && let Some(mpv) = self.mpv.as_mut() {
            let same_video =
                !mpv.active_video.as_os_str().is_empty() && mpv.active_video == video_path;
            if same_video {
                let _ = mpv.cmd_tx.send(MpvCommand::Seek {
                    target_ms,
                    play_mode,
                    loop_action,
                });
                if let Some(sp) = speed {
                    let _ = mpv.cmd_tx.send(MpvCommand::SetSpeed(sp));
                }
                #[cfg(test)]
                if !self.connect_real_ipc {
                    self.recorded_ipc.push(mpv_seek_cmd(target_ms));
                    if play_mode == PlayMode::Play {
                        self.recorded_ipc.push(mpv_set_pause_cmd(false));
                    }
                    self.record_loop_action(loop_action);
                    if let Some(sp) = speed {
                        self.recorded_ipc.push(mpv_set_speed_cmd(sp));
                    }
                }
            } else {
                mpv.active_video = video_path.to_path_buf();
                let _ = mpv.cmd_tx.send(MpvCommand::LoadAndSeek {
                    video_path: video_path.to_path_buf(),
                    target_ms,
                    play_mode,
                    loop_action,
                    speed,
                });
                #[cfg(test)]
                if !self.connect_real_ipc {
                    self.recorded_ipc.push(mpv_set_start_none_cmd(0));
                    self.recorded_ipc
                        .push(mpv_loadfile_cmd_with_id(video_path, 0));
                    self.recorded_ipc.push(mpv_seek_cmd(target_ms));
                    if play_mode == PlayMode::Play {
                        self.recorded_ipc.push(mpv_set_pause_cmd(false));
                    }
                    self.record_loop_action(loop_action);
                    if let Some(sp) = speed {
                        self.recorded_ipc.push(mpv_set_speed_cmd(sp));
                    }
                }
            }
            return Ok(LaunchOutcome::LiveSeeked { target_ms });
        }

        // Fresh mpv launch (G5): PlayMode::Play omits --pause; PlayMode::Preserve passes --pause.
        self.stop_mpv();
        let endpoint = next_mpv_ipc_endpoint();
        let mut args = vec![
            "--force-window=yes".to_string(),
            "--keep-open=yes".to_string(),
        ];
        if play_mode == PlayMode::Preserve {
            args.push("--pause".to_string());
        }
        args.push(format!("--start={:.3}", target_ms as f64 / 1_000.0));
        if let Some(sp) = speed {
            args.push(format!("--speed={}", sp.arg_value()));
        }
        if let LoopAction::Arm(win) = loop_action {
            args.push(format!("--ab-loop-a={:.3}", win.start_ms as f64 / 1_000.0));
            args.push(format!("--ab-loop-b={:.3}", win.end_ms as f64 / 1_000.0));
        }
        args.push(format!("--input-ipc-server={endpoint}"));
        args.push("--title=Nem PvP Coach Replay".to_string());
        args.push("--".to_string());
        args.push(video_path.to_string_lossy().into_owned());

        let child = self
            .launcher
            .spawn(exe, &args)
            .map_err(ReplayLaunchError::SpawnFailed)?;

        let (cmd_tx, evt_rx, stop, handle) = if self.connect_real_ipc {
            spawn_mpv_ipc_worker(
                endpoint,
                video_path.to_path_buf(),
                Arc::clone(&self.on_ipc_event),
            )
        } else {
            let (cmd_tx, _cmd_rx) = mpsc::channel();
            let (_evt_tx, evt_rx) = mpsc::channel();
            (cmd_tx, evt_rx, Arc::new(AtomicBool::new(false)), None)
        };

        self.mpv = Some(MpvWorkerHandle {
            cmd_tx,
            evt_rx,
            stop,
            handle,
            child: Some(child),
            active_video: video_path.to_path_buf(),
            connected: !self.connect_real_ipc,
        });

        Ok(LaunchOutcome::LaunchedWithSeek {
            backend_label: "mpv",
            target_ms,
        })
    }

    /// Standalone `mpv` A-B Mistake Loop Window update (`B2`).
    pub fn set_loop(&mut self, action: LoopAction) -> bool {
        if let Some(mpv) = self.mpv.as_ref()
            && mpv.connected
        {
            let _ = mpv.cmd_tx.send(MpvCommand::SetLoop(action));
            #[cfg(test)]
            if !self.connect_real_ipc {
                self.record_loop_action(action);
            }
            return true;
        }
        #[cfg(test)]
        if self.live_state.as_ref().is_some_and(|s| s.connected) {
            self.record_loop_action(action);
            return true;
        }
        false
    }

    /// Standalone `mpv` playback speed update (`B3`).
    pub fn set_speed(&mut self, speed: ReplaySpeed) -> bool {
        if let Some(mpv) = self.mpv.as_ref()
            && mpv.connected
        {
            let _ = mpv.cmd_tx.send(MpvCommand::SetSpeed(speed));
            #[cfg(test)]
            if !self.connect_real_ipc {
                self.recorded_ipc.push(mpv_set_speed_cmd(speed));
            }
            return true;
        }
        #[cfg(test)]
        if self.live_state.as_ref().is_some_and(|s| s.connected) {
            self.recorded_ipc.push(mpv_set_speed_cmd(speed));
            return true;
        }
        false
    }

    /// Toggle `mpv` playback pause state when an `mpv` session is active/connected.
    pub fn toggle_pause(&mut self) -> bool {
        if let Some(mpv) = self.mpv.as_ref()
            && mpv.connected
        {
            #[cfg(test)]
            if !self.connect_real_ipc {
                self.recorded_ipc.push(mpv_cycle_pause_cmd());
                if let Some(live) = self.live_state.as_mut() {
                    live.paused = !live.paused;
                }
            }
            let _ = mpv.cmd_tx.send(MpvCommand::TogglePause);
            return true;
        }
        #[cfg(test)]
        if let Some(live) = self.live_state.as_mut()
            && live.connected
        {
            live.paused = !live.paused;
            self.recorded_ipc.push(mpv_cycle_pause_cmd());
            return true;
        }
        false
    }

    #[cfg(test)]
    pub fn set_live_video_state_for_test(&mut self, state: Option<LiveVideoState>) {
        self.live_state = state;
    }

    fn stop_mpv(&mut self) {
        if let Some(mut mpv) = self.mpv.take() {
            mpv.shutdown();
        }
        self.live_state = None;
    }

    /// Shut down any active `"mpv-ipc"` worker thread and terminate owned `mpv` / `ffplay` processes.
    pub fn shutdown(&mut self) {
        self.stop_mpv();
        if let Some(mut ffplay) = self.ffplay_child.take() {
            ffplay.terminate();
        }
    }
}

impl Drop for PlayerBridge {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn os_default_open_program() -> &'static str {
    #[cfg(windows)]
    {
        "explorer"
    }
    #[cfg(target_os = "macos")]
    {
        "open"
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        "xdg-open"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn temp_dir(tag: &str) -> PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "nem_pvp_coach_bridge_{tag}_{}_{id}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn auto_resolution_follows_mpv_ffplay_vlc_os_default_order() {
        let dir = temp_dir("auto_order");
        let mpv_name = if cfg!(windows) { "mpv.exe" } else { "mpv" };
        let ffplay_name = if cfg!(windows) {
            "ffplay.exe"
        } else {
            "ffplay"
        };
        let vlc_name = if cfg!(windows) { "vlc.exe" } else { "vlc" };

        let mpv = dir.join(mpv_name);
        let ffplay = dir.join(ffplay_name);
        let vlc = dir.join(vlc_name);
        std::fs::write(&mpv, b"").unwrap();
        std::fs::write(&ffplay, b"").unwrap();
        std::fs::write(&vlc, b"").unwrap();

        let empty_extra = PlayerSearchPaths::default();
        let dirs = vec![dir.clone()];

        assert_eq!(
            resolve_player_backend_with(ReplayPlayerKind::Auto, None, &dirs, &empty_extra),
            Ok(ResolvedBackend::Mpv(mpv.clone()))
        );

        std::fs::remove_file(&mpv).unwrap();
        assert_eq!(
            resolve_player_backend_with(ReplayPlayerKind::Auto, None, &dirs, &empty_extra),
            Ok(ResolvedBackend::Ffplay(ffplay.clone()))
        );

        std::fs::remove_file(&ffplay).unwrap();
        assert_eq!(
            resolve_player_backend_with(ReplayPlayerKind::Auto, None, &dirs, &empty_extra),
            Ok(ResolvedBackend::Vlc(vlc.clone()))
        );

        std::fs::remove_file(&vlc).unwrap();
        assert_eq!(
            resolve_player_backend_with(ReplayPlayerKind::Auto, None, &dirs, &empty_extra),
            Ok(ResolvedBackend::OsDefault)
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn gv6_custom_argv_safety_and_bat_cmd_missing_exe_rejection() {
        let dir = temp_dir("gv6");
        let video = dir.join("2026-12-14 match & calc.exe.mp4");
        std::fs::write(&video, b"fake-mp4").unwrap();
        let custom_exe = dir.join("myplayer.exe");
        std::fs::write(&custom_exe, b"fake-exe").unwrap();

        let launcher = Arc::new(MockProcessLauncher::new());
        let mut bridge = PlayerBridge::with_launcher(launcher.clone());
        let backend = ResolvedBackend::Custom(custom_exe.clone());

        let outcome = bridge
            .launch_or_seek(&backend, &video, 42_500, r#"--start={seconds} "{file}""#)
            .expect("custom launch should succeed via mock launcher");
        assert_eq!(
            outcome,
            LaunchOutcome::LaunchedWithSeek {
                backend_label: "Custom",
                target_ms: 42_500
            }
        );

        let calls = launcher.calls();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, custom_exe);
        // GV6: literal path with spaces and `& calc.exe` stays ONE argv element; no cmd/sh invoked.
        assert_eq!(
            calls[0].1,
            vec![
                "--start=42.500".to_string(),
                video.to_string_lossy().into_owned(),
            ]
        );

        // .bat and .cmd rejection (case-insensitive).
        let bat = dir.join("evil.BAT");
        let cmd = dir.join("evil.cmd");
        std::fs::write(&bat, b"@echo hi").unwrap();
        std::fs::write(&cmd, b"@echo hi").unwrap();
        assert!(matches!(
            validate_custom_exe_with(Some(bat.to_str().unwrap()), &[]),
            Err(ReplayLaunchError::UnsafeShellScript(_))
        ));
        assert!(matches!(
            validate_custom_exe_with(Some(cmd.to_str().unwrap()), &[]),
            Err(ReplayLaunchError::UnsafeShellScript(_))
        ));

        // Empty or missing custom executable rejection.
        assert_eq!(
            validate_custom_exe_with(None, &[]),
            Err(ReplayLaunchError::MissingCustomExecutable)
        );
        assert_eq!(
            validate_custom_exe_with(Some("   "), &[]),
            Err(ReplayLaunchError::MissingCustomExecutable)
        );
        assert_eq!(
            validate_custom_exe_with(Some(dir.join("missing.exe").to_str().unwrap()), &[]),
            Err(ReplayLaunchError::MissingCustomExecutable)
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mpv_ipc_formatting_parsing_worker_and_missing_file_guard() {
        assert_eq!(
            mpv_seek_cmd(487_450),
            "{\"command\":[\"seek\",487.450,\"absolute\",\"exact\"]}\n"
        );
        assert_eq!(
            mpv_cycle_pause_cmd(),
            "{\"command\":[\"cycle\",\"pause\"]}\n"
        );
        assert_eq!(mpv_quit_cmd(), "{\"command\":[\"quit\"]}\n");
        let load = mpv_loadfile_cmd_with_id(Path::new(r"C:\Videos\clip.mp4"), 7);
        let load_val: serde_json::Value = serde_json::from_str(load.trim()).unwrap();
        assert_eq!(load_val["command"][0], "loadfile");
        assert_eq!(load_val["command"][1], r"C:\Videos\clip.mp4");
        assert_eq!(load_val["command"][2], "replace");
        assert_eq!(load_val["request_id"], 7);

        assert_eq!(
            parse_mpv_ipc_message(r#"{"data":490.0,"request_id":10,"error":"success"}"#),
            Some(MpvIpcMessage::Reply {
                request_id: 10,
                success: true,
                data: Some(serde_json::json!(490.0)),
            })
        );
        assert_eq!(
            parse_mpv_ipc_message(r#"{"request_id":11,"error":"property unavailable"}"#),
            Some(MpvIpcMessage::Reply {
                request_id: 11,
                success: false,
                data: None,
            })
        );
        assert_eq!(
            parse_mpv_ipc_message(r#"{"event":"playback-restart"}"#),
            Some(MpvIpcMessage::Event {
                name: "playback-restart".into(),
                reason: None,
            })
        );
        assert_eq!(
            parse_mpv_ipc_message(r#"{"event":"end-file","reason":"error"}"#),
            Some(MpvIpcMessage::Event {
                name: "end-file".into(),
                reason: Some("error".into()),
            })
        );

        // Exercise the IPC worker loop over an in-memory Read+Write stream off-thread.
        struct FakePipe {
            read: Cursor<Vec<u8>>,
            written: Arc<Mutex<Vec<u8>>>,
        }
        impl std::io::Read for FakePipe {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                self.read.read(buf)
            }
        }
        impl Write for FakePipe {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                self.written.lock().unwrap().extend_from_slice(buf);
                Ok(buf.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        let written = Arc::new(Mutex::new(Vec::new()));
        let fake_responses = concat!(
            "{\"event\":\"file-loaded\"}\n",
            "{\"data\":490.0,\"request_id\":1,\"error\":\"success\"}\n",
            "{\"data\":false,\"request_id\":2,\"error\":\"success\"}\n"
        );
        let pipe = FakePipe {
            read: Cursor::new(fake_responses.as_bytes().to_vec()),
            written: Arc::clone(&written),
        };
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (evt_tx, evt_rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);

        cmd_tx
            .send(MpvCommand::Seek {
                target_ms: 12_345,
                play_mode: PlayMode::Preserve,
                loop_action: LoopAction::Clear,
            })
            .unwrap();
        let handle = thread::Builder::new()
            .name("mpv-ipc-test".into())
            .spawn(move || {
                run_mpv_ipc_loop(
                    pipe,
                    PathBuf::from("match.mp4"),
                    &cmd_rx,
                    &evt_tx,
                    &stop_bg,
                    &|| {},
                );
            })
            .unwrap();

        let mut saw_status = None;
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if let Ok(MpvEvent::Status { pos_ms, paused, .. }) =
                evt_rx.recv_timeout(Duration::from_millis(50))
            {
                saw_status = Some((pos_ms, paused));
                break;
            }
        }
        stop.store(true, Ordering::Release);
        let _ = cmd_tx.send(MpvCommand::Quit);
        handle.join().unwrap();

        assert_eq!(saw_status, Some((490_000, false)));
        let sent_text = String::from_utf8(written.lock().unwrap().clone()).unwrap();
        assert!(sent_text.contains(r#"{"command":["seek",12.345,"absolute","exact"]}"#));
        assert!(sent_text.contains(r#"{"command":["get_property","time-pos"],"request_id":1}"#));
        assert!(sent_text.contains(r#"{"command":["get_property","pause"],"request_id":2}"#));

        // MissingFile guard + tracked ffplay termination on re-seek.
        let dir = temp_dir("missing_and_ffplay");
        let missing = dir.join("gone.mp4");
        let launcher = Arc::new(MockProcessLauncher::new());
        let mut bridge = PlayerBridge::with_launcher(launcher.clone());
        assert_eq!(
            bridge.launch_or_seek(&ResolvedBackend::OsDefault, &missing, 5_000, ""),
            Err(ReplayLaunchError::MissingFile(missing))
        );

        let present = dir.join("ok.mp4");
        std::fs::write(&present, b"mp4").unwrap();
        let ff = ResolvedBackend::Ffplay(PathBuf::from("ffplay.exe"));
        bridge.launch_or_seek(&ff, &present, 10_000, "").unwrap();
        bridge.launch_or_seek(&ff, &present, 20_000, "").unwrap();
        assert_eq!(launcher.calls().len(), 2);
        assert_eq!(
            launcher.termination_count(),
            1,
            "second ffplay seek must terminate prior tracked child"
        );
        bridge.shutdown();
        assert_eq!(launcher.termination_count(), 2);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn f1_blocking_stream_property_unavailable_does_not_deadlock() {
        use std::net::{TcpListener, TcpStream};

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server_done = Arc::new(AtomicBool::new(false));
        let server_done_bg = Arc::clone(&server_done);

        // Live blocking socket that stays open (never EOF) until client sends `quit`.
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut writer = stream;
            let mut line = String::new();
            while reader.read_line(&mut line).unwrap_or(0) > 0 {
                let val: serde_json::Value = serde_json::from_str(line.trim()).unwrap();
                let cmd = val["command"][0].as_str().unwrap_or("");
                let req_id = val.get("request_id").and_then(serde_json::Value::as_u64);
                match cmd {
                    "get_property" => {
                        let prop = val["command"][1].as_str().unwrap_or("");
                        let id = req_id.expect("get_property must carry explicit request_id");
                        if prop == "time-pos" {
                            // Emit an unrelated async event followed by an error reply.
                            writer
                                .write_all(b"{\"event\":\"audio-reconfig\"}\n")
                                .unwrap();
                            writer
                                .write_all(
                                    format!(
                                        "{{\"request_id\":{id},\"error\":\"property unavailable\"}}\n"
                                    )
                                    .as_bytes(),
                                )
                                .unwrap();
                        } else if prop == "pause" {
                            writer
                                .write_all(
                                    format!(
                                        "{{\"request_id\":{id},\"data\":false,\"error\":\"success\"}}\n"
                                    )
                                    .as_bytes(),
                                )
                                .unwrap();
                        }
                        writer.flush().unwrap();
                    }
                    "quit" => {
                        server_done_bg.store(true, Ordering::Release);
                        break;
                    }
                    _ => {}
                }
                line.clear();
            }
        });

        // Client stream has NO read timeout, matching blocking Windows named pipes.
        let client = TcpStream::connect(addr).unwrap();
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (evt_tx, evt_rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);

        let worker = thread::spawn(move || {
            run_mpv_ipc_loop(
                client,
                PathBuf::from("loading.mp4"),
                &cmd_rx,
                &evt_tx,
                &stop_bg,
                &|| {},
            );
        });

        let mut got_status = None;
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if let Ok(MpvEvent::Status { paused, .. }) =
                evt_rx.recv_timeout(Duration::from_millis(50))
            {
                got_status = Some(paused);
                break;
            }
        }
        assert_eq!(
            got_status,
            Some(false),
            "F1: worker must complete poll cycle and report pause status even when time-pos is property unavailable"
        );

        let _ = cmd_tx.send(MpvCommand::Quit);
        stop.store(true, Ordering::Release);
        worker.join().unwrap();
        server.join().unwrap();
        assert!(server_done.load(Ordering::Acquire));
    }

    #[test]
    fn f2_match_switch_resets_global_start_and_waits_for_file_loaded_before_seek() {
        use std::net::{TcpListener, TcpStream};

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        #[derive(Default)]
        struct SimMpv {
            global_start_s: Option<f64>,
            loaded_file: String,
            file_loaded: bool,
            landed_pos_s: Option<f64>,
            premature_seek: bool,
            reset_before_load: bool,
        }
        let sim = Arc::new(Mutex::new(SimMpv {
            global_start_s: Some(120.0), // Match A launched with --start=120.000
            loaded_file: "match_a.mp4".into(),
            file_loaded: true,
            ..Default::default()
        }));
        let sim_srv = Arc::clone(&sim);

        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut writer = stream;
            let mut line = String::new();
            let mut polls_since_load = 0u32;

            while reader.read_line(&mut line).unwrap_or(0) > 0 {
                let val: serde_json::Value = serde_json::from_str(line.trim()).unwrap();
                let cmd = val["command"][0].as_str().unwrap_or("");
                let req_id = val.get("request_id").and_then(serde_json::Value::as_u64);
                let mut st = sim_srv.lock().unwrap();
                match cmd {
                    "set_property" => {
                        if val["command"][1].as_str() == Some("start")
                            && val["command"][2].as_str() == Some("none")
                        {
                            st.global_start_s = None;
                        }
                        if let Some(id) = req_id {
                            writer
                                .write_all(
                                    format!("{{\"request_id\":{id},\"error\":\"success\"}}\n")
                                        .as_bytes(),
                                )
                                .unwrap();
                            writer.flush().unwrap();
                        }
                    }
                    "loadfile" => {
                        st.reset_before_load = st.global_start_s.is_none();
                        st.loaded_file = val["command"][1].as_str().unwrap_or("").to_string();
                        st.file_loaded = false;
                        // Simulate mpv inheriting global_start if it wasn't cleared!
                        st.landed_pos_s = st.global_start_s;
                        polls_since_load = 0;
                        // mpv emits end-file for the previous file and replies success to loadfile
                        // asynchronously BEFORE the new file finishes initializing.
                        writer.write_all(b"{\"event\":\"end-file\"}\n").unwrap();
                        if let Some(id) = req_id {
                            writer
                                .write_all(
                                    format!("{{\"request_id\":{id},\"error\":\"success\"}}\n")
                                        .as_bytes(),
                                )
                                .unwrap();
                        }
                        writer.write_all(b"{\"event\":\"start-file\"}\n").unwrap();
                        writer.flush().unwrap();
                    }
                    "seek" => {
                        if !st.file_loaded {
                            st.premature_seek = true;
                        } else {
                            st.landed_pos_s = val["command"][1].as_f64();
                        }
                    }
                    "get_property" => {
                        let prop = val["command"][1].as_str().unwrap_or("");
                        let id = req_id.unwrap();
                        if prop == "time-pos" {
                            if !st.file_loaded {
                                polls_since_load += 1;
                                if polls_since_load >= 1 {
                                    // Finish async load now and emit file-loaded!
                                    st.file_loaded = true;
                                    writer.write_all(b"{\"event\":\"file-loaded\"}\n").unwrap();
                                }
                                writer
                                    .write_all(
                                        format!(
                                            "{{\"request_id\":{id},\"error\":\"property unavailable\"}}\n"
                                        )
                                        .as_bytes(),
                                    )
                                    .unwrap();
                            } else {
                                let pos = st.landed_pos_s.unwrap_or(0.0);
                                writer
                                    .write_all(
                                        format!(
                                            "{{\"request_id\":{id},\"data\":{pos},\"error\":\"success\"}}\n"
                                        )
                                        .as_bytes(),
                                    )
                                    .unwrap();
                            }
                        } else if prop == "pause" {
                            writer
                                .write_all(
                                    format!(
                                        "{{\"request_id\":{id},\"data\":true,\"error\":\"success\"}}\n"
                                    )
                                    .as_bytes(),
                                )
                                .unwrap();
                        }
                        writer.flush().unwrap();
                    }
                    "quit" => break,
                    _ => {}
                }
                line.clear();
            }
        });

        let client = TcpStream::connect(addr).unwrap();
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (evt_tx, evt_rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);

        let worker = thread::spawn(move || {
            run_mpv_ipc_loop(
                client,
                PathBuf::from("match_a.mp4"),
                &cmd_rx,
                &evt_tx,
                &stop_bg,
                &|| {},
            );
        });

        // Switch from Match A (120s) to Match B (45s).
        cmd_tx
            .send(MpvCommand::LoadAndSeek {
                video_path: PathBuf::from("match_b.mp4"),
                target_ms: 45_000,
                play_mode: PlayMode::Preserve,
                loop_action: LoopAction::Clear,
                speed: None,
            })
            .unwrap();

        let deadline = Instant::now() + Duration::from_secs(3);
        let mut landed_at_45s = false;
        while Instant::now() < deadline {
            if let Ok(MpvEvent::Status {
                video_path, pos_ms, ..
            }) = evt_rx.recv_timeout(Duration::from_millis(50))
                && video_path == Path::new("match_b.mp4")
                && pos_ms == 45_000
            {
                landed_at_45s = true;
                break;
            }
        }

        let _ = cmd_tx.send(MpvCommand::Quit);
        stop.store(true, Ordering::Release);
        worker.join().unwrap();
        server.join().unwrap();

        let st = sim.lock().unwrap();
        assert!(
            st.reset_before_load,
            "F2: set_property start none must run before loadfile"
        );
        assert!(
            !st.premature_seek,
            "F2: seek must NOT fire before file-loaded arrives"
        );
        assert_eq!(st.loaded_file, "match_b.mp4");
        assert_eq!(st.landed_pos_s, Some(45.0));
        assert!(
            landed_at_45s,
            "F2: Match B must report live position at 45_000 ms"
        );
    }

    #[test]
    fn b1_seek_during_initial_load_held_until_file_loaded() {
        use std::net::{TcpListener, TcpStream};

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let state = Arc::new(Mutex::new((false, false, Option::<f64>::None))); // (file_loaded, premature_seek, seek_target)
        let state_srv = Arc::clone(&state);

        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut writer = stream;
            let mut line = String::new();
            let mut polls = 0u32;

            while reader.read_line(&mut line).unwrap_or(0) > 0 {
                let val: serde_json::Value = serde_json::from_str(line.trim()).unwrap();
                let cmd = val["command"][0].as_str().unwrap_or("");
                let req_id = val.get("request_id").and_then(serde_json::Value::as_u64);
                let mut st = state_srv.lock().unwrap();
                match cmd {
                    "seek" => {
                        if !st.0 {
                            st.1 = true;
                        } else {
                            st.2 = val["command"][1].as_f64();
                        }
                    }
                    "get_property" => {
                        let prop = val["command"][1].as_str().unwrap_or("");
                        let id = req_id.unwrap();
                        if prop == "time-pos" {
                            polls += 1;
                            if !st.0 && polls >= 2 {
                                st.0 = true;
                                writer.write_all(b"{\"event\":\"file-loaded\"}\n").unwrap();
                            }
                            if !st.0 {
                                writer
                                    .write_all(
                                        format!(
                                            "{{\"request_id\":{id},\"error\":\"property unavailable\"}}\n"
                                        )
                                        .as_bytes(),
                                    )
                                    .unwrap();
                            } else {
                                let pos = st.2.unwrap_or(0.0);
                                writer
                                    .write_all(
                                        format!(
                                            "{{\"request_id\":{id},\"data\":{pos},\"error\":\"success\"}}\n"
                                        )
                                        .as_bytes(),
                                    )
                                    .unwrap();
                            }
                        } else if prop == "pause" {
                            writer
                                .write_all(
                                    format!(
                                        "{{\"request_id\":{id},\"data\":true,\"error\":\"success\"}}\n"
                                    )
                                    .as_bytes(),
                                )
                                .unwrap();
                        }
                        writer.flush().unwrap();
                    }
                    "quit" => break,
                    _ => {}
                }
                line.clear();
            }
        });

        let client = TcpStream::connect(addr).unwrap();
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (evt_tx, evt_rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);

        // Send a seek immediately on fresh connect before initial `file-loaded` arrives.
        cmd_tx
            .send(MpvCommand::Seek {
                target_ms: 33_000,
                play_mode: PlayMode::Preserve,
                loop_action: LoopAction::Clear,
            })
            .unwrap();

        let worker = thread::spawn(move || {
            run_mpv_ipc_loop(
                client,
                PathBuf::from("initial.mp4"),
                &cmd_rx,
                &evt_tx,
                &stop_bg,
                &|| {},
            );
        });

        let deadline = Instant::now() + Duration::from_secs(3);
        let mut saw_33s = false;
        while Instant::now() < deadline {
            if let Ok(MpvEvent::Status { pos_ms, .. }) =
                evt_rx.recv_timeout(Duration::from_millis(50))
                && pos_ms == 33_000
            {
                saw_33s = true;
                break;
            }
        }
        let _ = cmd_tx.send(MpvCommand::Quit);
        stop.store(true, Ordering::Release);
        worker.join().unwrap();
        server.join().unwrap();

        let st = state.lock().unwrap();
        assert!(
            !st.1,
            "B1: seek during initial load must be held until file-loaded"
        );
        assert_eq!(st.2, Some(33.0));
        assert!(saw_33s);
    }

    #[test]
    fn b1_connect_after_initial_load_uses_post_connect_time_pos_to_become_ready() {
        use std::net::{TcpListener, TcpStream};

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        // mpv already finished loading before IPC connected: never emits `file-loaded`,
        // only answers `time-pos` with success.
        let state = Arc::new(Mutex::new((false, false, 12.0_f64))); // (time_polled_once, premature_seek, cur_pos)
        let state_srv = Arc::clone(&state);

        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut writer = stream;
            let mut line = String::new();

            while reader.read_line(&mut line).unwrap_or(0) > 0 {
                let val: serde_json::Value = serde_json::from_str(line.trim()).unwrap();
                let cmd = val["command"][0].as_str().unwrap_or("");
                let req_id = val.get("request_id").and_then(serde_json::Value::as_u64);
                let mut st = state_srv.lock().unwrap();
                match cmd {
                    "seek" => {
                        if !st.0 {
                            st.1 = true;
                        } else if let Some(s) = val["command"][1].as_f64() {
                            st.2 = s;
                        }
                    }
                    "get_property" => {
                        let prop = val["command"][1].as_str().unwrap_or("");
                        let id = req_id.unwrap();
                        if prop == "time-pos" {
                            st.0 = true;
                            let pos = st.2;
                            writer
                                .write_all(
                                    format!(
                                        "{{\"request_id\":{id},\"data\":{pos},\"error\":\"success\"}}\n"
                                    )
                                    .as_bytes(),
                                )
                                .unwrap();
                        } else if prop == "pause" {
                            writer
                                .write_all(
                                    format!(
                                        "{{\"request_id\":{id},\"data\":false,\"error\":\"success\"}}\n"
                                    )
                                    .as_bytes(),
                                )
                                .unwrap();
                        }
                        writer.flush().unwrap();
                    }
                    "quit" => break,
                    _ => {}
                }
                line.clear();
            }
        });

        let client = TcpStream::connect(addr).unwrap();
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (evt_tx, evt_rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);

        cmd_tx
            .send(MpvCommand::Seek {
                target_ms: 77_000,
                play_mode: PlayMode::Preserve,
                loop_action: LoopAction::Clear,
            })
            .unwrap();

        let worker = thread::spawn(move || {
            run_mpv_ipc_loop(
                client,
                PathBuf::from("already_loaded.mp4"),
                &cmd_rx,
                &evt_tx,
                &stop_bg,
                &|| {},
            );
        });

        let deadline = Instant::now() + Duration::from_secs(3);
        let mut saw_77s = false;
        while Instant::now() < deadline {
            if let Ok(MpvEvent::Status { pos_ms, .. }) =
                evt_rx.recv_timeout(Duration::from_millis(50))
                && pos_ms == 77_000
            {
                saw_77s = true;
                break;
            }
        }
        let _ = cmd_tx.send(MpvCommand::Quit);
        stop.store(true, Ordering::Release);
        worker.join().unwrap();
        server.join().unwrap();

        let st = state.lock().unwrap();
        assert!(
            !st.1,
            "B1: seek must wait until post-connect time-pos proves file_ready"
        );
        assert_eq!(st.2, 77.0);
        assert!(saw_77s);
    }

    #[test]
    fn b1_match_switch_ignores_stale_file_loaded_before_loadfile_reply() {
        use std::net::{TcpListener, TcpStream};

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        #[derive(Default)]
        struct SwitchState {
            new_file_loaded: bool,
            premature_seek: bool,
            landed_pos_s: Option<f64>,
        }
        let state = Arc::new(Mutex::new(SwitchState::default()));
        let state_srv = Arc::clone(&state);

        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut writer = stream;
            let mut line = String::new();
            let mut post_load_polls = 0u32;

            while reader.read_line(&mut line).unwrap_or(0) > 0 {
                let val: serde_json::Value = serde_json::from_str(line.trim()).unwrap();
                let cmd = val["command"][0].as_str().unwrap_or("");
                let req_id = val.get("request_id").and_then(serde_json::Value::as_u64);
                let mut st = state_srv.lock().unwrap();
                match cmd {
                    "set_property" => {
                        if let Some(id) = req_id {
                            // Inject a STALE `file-loaded` from the prior file BEFORE `loadfile` replies!
                            writer.write_all(b"{\"event\":\"file-loaded\"}\n").unwrap();
                            writer
                                .write_all(
                                    format!("{{\"request_id\":{id},\"error\":\"success\"}}\n")
                                        .as_bytes(),
                                )
                                .unwrap();
                            writer.flush().unwrap();
                        }
                    }
                    "loadfile" => {
                        st.new_file_loaded = false;
                        st.landed_pos_s = None;
                        post_load_polls = 0;
                        // Emit ANOTHER stale `file-loaded` right before `loadfile`'s own reply!
                        writer.write_all(b"{\"event\":\"file-loaded\"}\n").unwrap();
                        if let Some(id) = req_id {
                            writer
                                .write_all(
                                    format!("{{\"request_id\":{id},\"error\":\"success\"}}\n")
                                        .as_bytes(),
                                )
                                .unwrap();
                        }
                        writer.flush().unwrap();
                    }
                    "seek" => {
                        if !st.new_file_loaded {
                            st.premature_seek = true;
                        } else {
                            st.landed_pos_s = val["command"][1].as_f64();
                        }
                    }
                    "get_property" => {
                        let prop = val["command"][1].as_str().unwrap_or("");
                        let id = req_id.unwrap();
                        if prop == "time-pos" {
                            post_load_polls += 1;
                            if !st.new_file_loaded && post_load_polls >= 2 {
                                st.new_file_loaded = true;
                                writer.write_all(b"{\"event\":\"file-loaded\"}\n").unwrap();
                            }
                            if !st.new_file_loaded {
                                writer
                                    .write_all(
                                        format!(
                                            "{{\"request_id\":{id},\"error\":\"property unavailable\"}}\n"
                                        )
                                        .as_bytes(),
                                    )
                                    .unwrap();
                            } else {
                                let pos = st.landed_pos_s.unwrap_or(0.0);
                                writer
                                    .write_all(
                                        format!(
                                            "{{\"request_id\":{id},\"data\":{pos},\"error\":\"success\"}}\n"
                                        )
                                        .as_bytes(),
                                    )
                                    .unwrap();
                            }
                        } else if prop == "pause" {
                            writer
                                .write_all(
                                    format!(
                                        "{{\"request_id\":{id},\"data\":true,\"error\":\"success\"}}\n"
                                    )
                                    .as_bytes(),
                                )
                                .unwrap();
                        }
                        writer.flush().unwrap();
                    }
                    "quit" => break,
                    _ => {}
                }
                line.clear();
            }
        });

        let client = TcpStream::connect(addr).unwrap();
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (evt_tx, evt_rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);

        cmd_tx
            .send(MpvCommand::LoadAndSeek {
                video_path: PathBuf::from("match_b.mp4"),
                target_ms: 45_000,
                play_mode: PlayMode::Preserve,
                loop_action: LoopAction::Clear,
                speed: None,
            })
            .unwrap();

        let worker = thread::spawn(move || {
            run_mpv_ipc_loop(
                client,
                PathBuf::from("match_a.mp4"),
                &cmd_rx,
                &evt_tx,
                &stop_bg,
                &|| {},
            );
        });

        let deadline = Instant::now() + Duration::from_secs(3);
        let mut saw_45s = false;
        while Instant::now() < deadline {
            if let Ok(MpvEvent::Status {
                video_path, pos_ms, ..
            }) = evt_rx.recv_timeout(Duration::from_millis(50))
                && video_path == Path::new("match_b.mp4")
                && pos_ms == 45_000
            {
                saw_45s = true;
                break;
            }
        }

        let _ = cmd_tx.send(MpvCommand::Quit);
        stop.store(true, Ordering::Release);
        worker.join().unwrap();
        server.join().unwrap();

        let st = state.lock().unwrap();
        assert!(
            !st.premature_seek,
            "B1: stale file-loaded before loadfile reply must NOT release held seek early"
        );
        assert_eq!(st.landed_pos_s, Some(45.0));
        assert!(saw_45s);
    }

    #[test]
    fn gv12_fresh_launch_play_mode_speed_loop_standalone_ipc_and_vlc_precision() {
        let dir = temp_dir("gv12_launch");
        let video = dir.join("arena.mp4");
        std::fs::write(&video, b"fake-mp4").unwrap();

        let launcher = Arc::new(MockProcessLauncher::new());
        let mut bridge = PlayerBridge::with_launcher(launcher.clone());
        let mpv_backend = ResolvedBackend::Mpv(PathBuf::from("mpv.exe"));

        // 1. Fresh mpv launch with PlayMode::Play omits --pause and passes --speed & --ab-loop-a/b.
        bridge
            .launch_or_seek_with_options(
                &mpv_backend,
                &video,
                47_000,
                "",
                PlayMode::Play,
                LoopAction::Arm(LoopWindow {
                    start_ms: 47_000,
                    end_ms: 54_000,
                }),
                Some(ReplaySpeed::ThreeQuarter),
            )
            .unwrap();
        let calls = launcher.calls();
        assert_eq!(calls.len(), 1);
        assert!(
            !calls[0].1.iter().any(|a| a == "--pause"),
            "PlayMode::Play fresh launch must omit --pause"
        );
        assert!(calls[0].1.iter().any(|a| a == "--start=47.000"));
        assert!(calls[0].1.iter().any(|a| a == "--speed=0.75"));
        assert!(calls[0].1.iter().any(|a| a == "--ab-loop-a=47.000"));
        assert!(calls[0].1.iter().any(|a| a == "--ab-loop-b=54.000"));

        // 2. Live seek with PlayMode::Play emits seek, pause=false, ab-loop-a/b; Preserve omits pause=false.
        bridge
            .launch_or_seek_with_options(
                &mpv_backend,
                &video,
                60_000,
                "",
                PlayMode::Play,
                LoopAction::Clear,
                None,
            )
            .unwrap();
        let ipc = bridge.recorded_ipc_commands();
        assert_eq!(
            ipc,
            &[
                "{\"command\":[\"seek\",60.000,\"absolute\",\"exact\"]}\n",
                "{\"command\":[\"set_property\",\"pause\",false]}\n",
                "{\"command\":[\"set_property\",\"ab-loop-a\",\"no\"]}\n",
                "{\"command\":[\"set_property\",\"ab-loop-b\",\"no\"]}\n",
            ]
        );

        let before_preserve = bridge.recorded_ipc_commands().len();
        bridge
            .launch_or_seek_with_options(
                &mpv_backend,
                &video,
                62_500,
                "",
                PlayMode::Preserve,
                LoopAction::Arm(LoopWindow {
                    start_ms: 62_500,
                    end_ms: 69_500,
                }),
                None,
            )
            .unwrap();
        assert_eq!(
            &bridge.recorded_ipc_commands()[before_preserve..],
            &[
                "{\"command\":[\"seek\",62.500,\"absolute\",\"exact\"]}\n",
                "{\"command\":[\"set_property\",\"ab-loop-a\",62.500]}\n",
                "{\"command\":[\"set_property\",\"ab-loop-b\",69.500]}\n",
            ]
        );

        // 3. Standalone set_loop and set_speed emit exact mpv IPC JSON commands.
        let before_standalone = bridge.recorded_ipc_commands().len();
        assert!(bridge.set_loop(LoopAction::Arm(LoopWindow {
            start_ms: 10_250,
            end_ms: 17_750,
        })));
        assert!(bridge.set_loop(LoopAction::Clear));
        assert!(bridge.set_speed(ReplaySpeed::Half));
        assert!(bridge.set_speed(ReplaySpeed::ThreeQuarter));
        assert!(bridge.set_speed(ReplaySpeed::Normal));
        assert_eq!(
            &bridge.recorded_ipc_commands()[before_standalone..],
            &[
                "{\"command\":[\"set_property\",\"ab-loop-a\",10.250]}\n",
                "{\"command\":[\"set_property\",\"ab-loop-b\",17.750]}\n",
                "{\"command\":[\"set_property\",\"ab-loop-a\",\"no\"]}\n",
                "{\"command\":[\"set_property\",\"ab-loop-b\",\"no\"]}\n",
                "{\"command\":[\"set_property\",\"speed\",0.5]}\n",
                "{\"command\":[\"set_property\",\"speed\",0.75]}\n",
                "{\"command\":[\"set_property\",\"speed\",1.0]}\n",
            ]
        );

        // 4. Fresh mpv launch with PlayMode::Preserve includes --pause and omits ab-loop on Clear.
        bridge.shutdown();
        bridge
            .launch_or_seek_with_options(
                &mpv_backend,
                &video,
                15_000,
                "",
                PlayMode::Preserve,
                LoopAction::Clear,
                Some(ReplaySpeed::Normal),
            )
            .unwrap();
        let calls2 = launcher.calls();
        assert_eq!(calls2.len(), 2);
        assert!(calls2[1].1.iter().any(|a| a == "--pause"));
        assert!(calls2[1].1.iter().any(|a| a == "--speed=1.0"));
        assert!(!calls2[1].1.iter().any(|a| a.starts_with("--ab-loop-")));

        // 5. VLC sub-second precision + --no-playlist-enqueue + --one-instance.
        let vlc_backend = ResolvedBackend::Vlc(PathBuf::from("vlc.exe"));
        bridge
            .launch_or_seek(&vlc_backend, &video, 42_513, "")
            .unwrap();
        let calls3 = launcher.calls();
        assert_eq!(calls3.len(), 3);
        assert_eq!(
            calls3[2].1,
            vec![
                "--one-instance".to_string(),
                "--no-playlist-enqueue".to_string(),
                "--start-time=42.513".to_string(),
                video.to_string_lossy().into_owned(),
            ]
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn gv12_initial_connect_time_pos_flushes_speed_loop_and_unpause() {
        use std::net::{TcpListener, TcpStream};

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let received = Arc::new(Mutex::new(Vec::<serde_json::Value>::new()));
        let recv_srv = Arc::clone(&received);

        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut writer = stream;
            let mut line = String::new();
            while reader.read_line(&mut line).unwrap_or(0) > 0 {
                let val: serde_json::Value = serde_json::from_str(line.trim()).unwrap();
                recv_srv.lock().unwrap().push(val.clone());
                let cmd = val["command"][0].as_str().unwrap_or("");
                let req_id = val.get("request_id").and_then(serde_json::Value::as_u64);
                if cmd == "get_property" {
                    let prop = val["command"][1].as_str().unwrap_or("");
                    let id = req_id.unwrap();
                    if prop == "time-pos" {
                        writer
                            .write_all(
                                format!(
                                    "{{\"request_id\":{id},\"data\":12.0,\"error\":\"success\"}}\n"
                                )
                                .as_bytes(),
                            )
                            .unwrap();
                    } else if prop == "pause" {
                        writer
                            .write_all(
                                format!(
                                    "{{\"request_id\":{id},\"data\":true,\"error\":\"success\"}}\n"
                                )
                                .as_bytes(),
                            )
                            .unwrap();
                    }
                    writer.flush().unwrap();
                } else if cmd == "quit" {
                    break;
                }
                line.clear();
            }
        });

        let client = TcpStream::connect(addr).unwrap();
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (evt_tx, evt_rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);

        cmd_tx
            .send(MpvCommand::Seek {
                target_ms: 50_000,
                play_mode: PlayMode::Play,
                loop_action: LoopAction::Arm(LoopWindow {
                    start_ms: 47_000,
                    end_ms: 54_000,
                }),
            })
            .unwrap();
        cmd_tx
            .send(MpvCommand::SetSpeed(ReplaySpeed::Half))
            .unwrap();

        let worker = thread::spawn(move || {
            run_mpv_ipc_loop(
                client,
                PathBuf::from("already_loaded.mp4"),
                &cmd_rx,
                &evt_tx,
                &stop_bg,
                &|| {},
            );
        });

        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            let _ = evt_rx.recv_timeout(Duration::from_millis(30));
            let cmds = received.lock().unwrap();
            let has_speed = cmds
                .iter()
                .any(|v| v["command"] == serde_json::json!(["set_property", "speed", 0.5]));
            let has_loop_b = cmds
                .iter()
                .any(|v| v["command"] == serde_json::json!(["set_property", "ab-loop-b", 54.0]));
            let has_unpause = cmds
                .iter()
                .any(|v| v["command"] == serde_json::json!(["set_property", "pause", false]));
            let has_seek = cmds.iter().any(|v| v["command"][0] == "seek");
            if has_speed && has_loop_b && has_unpause && has_seek {
                break;
            }
        }

        let _ = cmd_tx.send(MpvCommand::Quit);
        stop.store(true, Ordering::Release);
        worker.join().unwrap();
        server.join().unwrap();

        let cmds = received.lock().unwrap();
        assert!(
            cmds.iter()
                .any(|v| v["command"][0] == "seek" && v["command"][1] == 50.0)
        );
        assert!(
            cmds.iter()
                .any(|v| v["command"] == serde_json::json!(["set_property", "pause", false]))
        );
        assert!(
            cmds.iter()
                .any(|v| v["command"] == serde_json::json!(["set_property", "ab-loop-a", 47.0]))
        );
        assert!(
            cmds.iter()
                .any(|v| v["command"] == serde_json::json!(["set_property", "ab-loop-b", 54.0]))
        );
        assert!(
            cmds.iter()
                .any(|v| v["command"] == serde_json::json!(["set_property", "speed", 0.5]))
        );
    }

    #[test]
    fn gv12_r1_awaiting_file_loaded_ignores_stale_time_pos_and_end_file_error_recovery() {
        use std::net::{TcpListener, TcpStream};

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        #[derive(Default)]
        struct Sim {
            loaded_file: String,
            new_file_loaded: bool,
            premature_seek: bool,
            landed_pos: Option<f64>,
            unpaused: bool,
            loop_a: Option<f64>,
            loop_b: Option<f64>,
        }
        let sim = Arc::new(Mutex::new(Sim::default()));
        let sim_srv = Arc::clone(&sim);

        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut writer = stream;
            let mut line = String::new();
            let mut polls_since_load = 0u32;

            while reader.read_line(&mut line).unwrap_or(0) > 0 {
                let val: serde_json::Value = serde_json::from_str(line.trim()).unwrap();
                let cmd = val["command"][0].as_str().unwrap_or("");
                let req_id = val.get("request_id").and_then(serde_json::Value::as_u64);
                let mut st = sim_srv.lock().unwrap();
                match cmd {
                    "set_property" => {
                        let prop = val["command"][1].as_str().unwrap_or("");
                        if prop == "pause" && val["command"][2].as_bool() == Some(false) {
                            if !st.new_file_loaded {
                                st.premature_seek = true;
                            } else {
                                st.unpaused = true;
                            }
                        } else if prop == "ab-loop-a" {
                            st.loop_a = val["command"][2].as_f64();
                        } else if prop == "ab-loop-b" {
                            st.loop_b = val["command"][2].as_f64();
                        }
                        if let Some(id) = req_id {
                            writer
                                .write_all(
                                    format!("{{\"request_id\":{id},\"error\":\"success\"}}\n")
                                        .as_bytes(),
                                )
                                .unwrap();
                            writer.flush().unwrap();
                        }
                    }
                    "loadfile" => {
                        let path = val["command"][1].as_str().unwrap_or("").to_string();
                        st.loaded_file = path.clone();
                        st.new_file_loaded = false;
                        st.landed_pos = None;
                        st.unpaused = false;
                        polls_since_load = 0;
                        // Emit outgoing file's end-file error BEFORE loadfile reply -> MUST BE IGNORED!
                        writer
                            .write_all(b"{\"event\":\"end-file\",\"reason\":\"error\"}\n")
                            .unwrap();
                        if let Some(id) = req_id {
                            writer
                                .write_all(
                                    format!("{{\"request_id\":{id},\"error\":\"success\"}}\n")
                                        .as_bytes(),
                                )
                                .unwrap();
                        }
                        if path == "corrupt.mp4" {
                            // After loadfile reply, new file fails with end-file reason=error!
                            writer
                                .write_all(b"{\"event\":\"end-file\",\"reason\":\"error\"}\n")
                                .unwrap();
                        }
                        writer.flush().unwrap();
                    }
                    "seek" => {
                        if !st.new_file_loaded {
                            st.premature_seek = true;
                        } else {
                            st.landed_pos = val["command"][1].as_f64();
                        }
                    }
                    "get_property" => {
                        let prop = val["command"][1].as_str().unwrap_or("");
                        let id = req_id.unwrap();
                        if prop == "time-pos" {
                            if st.loaded_file == "match_b.mp4" && !st.new_file_loaded {
                                polls_since_load += 1;
                                if polls_since_load <= 2 {
                                    // R1 race: stale outgoing time-pos succeeds even after loadfile reply!
                                    writer
                                        .write_all(
                                            format!("{{\"request_id\":{id},\"data\":120.0,\"error\":\"success\"}}\n")
                                                .as_bytes(),
                                        )
                                        .unwrap();
                                } else {
                                    st.new_file_loaded = true;
                                    writer.write_all(b"{\"event\":\"file-loaded\"}\n").unwrap();
                                    writer
                                        .write_all(
                                            format!("{{\"request_id\":{id},\"data\":0.0,\"error\":\"success\"}}\n")
                                                .as_bytes(),
                                        )
                                        .unwrap();
                                }
                            } else if st.loaded_file == "match_d.mp4" && !st.new_file_loaded {
                                st.new_file_loaded = true;
                                writer.write_all(b"{\"event\":\"file-loaded\"}\n").unwrap();
                                writer
                                    .write_all(
                                        format!("{{\"request_id\":{id},\"data\":0.0,\"error\":\"success\"}}\n")
                                            .as_bytes(),
                                    )
                                    .unwrap();
                            } else {
                                let pos = st.landed_pos.unwrap_or(0.0);
                                writer
                                    .write_all(
                                        format!("{{\"request_id\":{id},\"data\":{pos},\"error\":\"success\"}}\n")
                                            .as_bytes(),
                                    )
                                    .unwrap();
                            }
                        } else if prop == "pause" {
                            writer
                                .write_all(
                                    format!("{{\"request_id\":{id},\"data\":false,\"error\":\"success\"}}\n")
                                        .as_bytes(),
                                )
                                .unwrap();
                        }
                        writer.flush().unwrap();
                    }
                    "quit" => break,
                    _ => {}
                }
                line.clear();
            }
        });

        let client = TcpStream::connect(addr).unwrap();
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (evt_tx, evt_rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);

        let worker = thread::spawn(move || {
            run_mpv_ipc_loop(
                client,
                PathBuf::from("match_a.mp4"),
                &cmd_rx,
                &evt_tx,
                &stop_bg,
                &|| {},
            );
        });

        // Step 1: Load match_b.mp4 (server sends outgoing end-file error before reply, then 2 stale time-pos replies).
        cmd_tx
            .send(MpvCommand::LoadAndSeek {
                video_path: PathBuf::from("match_b.mp4"),
                target_ms: 45_000,
                play_mode: PlayMode::Play,
                loop_action: LoopAction::Arm(LoopWindow {
                    start_ms: 42_000,
                    end_ms: 49_000,
                }),
                speed: Some(ReplaySpeed::ThreeQuarter),
            })
            .unwrap();

        let deadline = Instant::now() + Duration::from_secs(3);
        let mut landed_b = false;
        while Instant::now() < deadline {
            if let Ok(MpvEvent::Status {
                video_path, pos_ms, ..
            }) = evt_rx.recv_timeout(Duration::from_millis(40))
                && video_path == Path::new("match_b.mp4")
                && pos_ms == 45_000
            {
                landed_b = true;
                break;
            }
        }
        assert!(landed_b, "match_b must finish loading and land at 45_000");
        {
            let st = sim.lock().unwrap();
            assert!(
                !st.premature_seek,
                "R1: stale time-pos replies after loadfile reply must NEVER release held seek before file-loaded"
            );
            assert!(st.unpaused);
            assert_eq!(st.loop_a, Some(42.0));
            assert_eq!(st.loop_b, Some(49.0));
        }

        // Step 2: Load corrupt.mp4 -> end-file error AFTER loadfile reply clears active state.
        cmd_tx
            .send(MpvCommand::LoadAndSeek {
                video_path: PathBuf::from("corrupt.mp4"),
                target_ms: 10_000,
                play_mode: PlayMode::Play,
                loop_action: LoopAction::Clear,
                speed: None,
            })
            .unwrap();
        let deadline2 = Instant::now() + Duration::from_secs(3);
        let mut saw_file_err = false;
        while Instant::now() < deadline2 {
            if let Ok(MpvEvent::FileError) = evt_rx.recv_timeout(Duration::from_millis(40)) {
                saw_file_err = true;
                break;
            }
        }
        assert!(
            saw_file_err,
            "end-file reason=error after loadfile reply must notify FileError and clear pending state"
        );

        // Step 3: Subsequent LoadAndSeek to match_d.mp4 recovers cleanly without being trapped.
        cmd_tx
            .send(MpvCommand::LoadAndSeek {
                video_path: PathBuf::from("match_d.mp4"),
                target_ms: 22_000,
                play_mode: PlayMode::Preserve,
                loop_action: LoopAction::Clear,
                speed: None,
            })
            .unwrap();
        let deadline3 = Instant::now() + Duration::from_secs(3);
        let mut landed_d = false;
        while Instant::now() < deadline3 {
            if let Ok(MpvEvent::Status {
                video_path, pos_ms, ..
            }) = evt_rx.recv_timeout(Duration::from_millis(40))
                && video_path == Path::new("match_d.mp4")
                && pos_ms == 22_000
            {
                landed_d = true;
                break;
            }
        }
        assert!(
            landed_d,
            "match_d must recover cleanly after corrupt.mp4 error"
        );

        let _ = cmd_tx.send(MpvCommand::Quit);
        stop.store(true, Ordering::Release);
        worker.join().unwrap();
        server.join().unwrap();
    }

    #[test]
    fn gv12_play_mode_coalescing_and_r2_set_loop_held_while_not_file_ready() {
        use std::net::{TcpListener, TcpStream};

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let load_replied = Arc::new(AtomicBool::new(false));
        let release_file_loaded = Arc::new(AtomicBool::new(false));
        let sent_cmds = Arc::new(Mutex::new(Vec::<serde_json::Value>::new()));
        let load_replied_srv = Arc::clone(&load_replied);
        let release_srv = Arc::clone(&release_file_loaded);
        let sent_srv = Arc::clone(&sent_cmds);

        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut writer = stream;
            let mut line = String::new();
            let mut file_loaded_sent = false;

            while reader.read_line(&mut line).unwrap_or(0) > 0 {
                let val: serde_json::Value = serde_json::from_str(line.trim()).unwrap();
                sent_srv.lock().unwrap().push(val.clone());
                let cmd = val["command"][0].as_str().unwrap_or("");
                let req_id = val.get("request_id").and_then(serde_json::Value::as_u64);
                match cmd {
                    "set_property" => {
                        if let Some(id) = req_id {
                            writer
                                .write_all(
                                    format!("{{\"request_id\":{id},\"error\":\"success\"}}\n")
                                        .as_bytes(),
                                )
                                .unwrap();
                            writer.flush().unwrap();
                        }
                    }
                    "loadfile" => {
                        file_loaded_sent = false;
                        if let Some(id) = req_id {
                            writer
                                .write_all(
                                    format!("{{\"request_id\":{id},\"error\":\"success\"}}\n")
                                        .as_bytes(),
                                )
                                .unwrap();
                            writer.flush().unwrap();
                        }
                        load_replied_srv.store(true, Ordering::Release);
                    }
                    "get_property" => {
                        let prop = val["command"][1].as_str().unwrap_or("");
                        let id = req_id.unwrap();
                        if prop == "time-pos" {
                            if !file_loaded_sent && release_srv.load(Ordering::Acquire) {
                                file_loaded_sent = true;
                                writer.write_all(b"{\"event\":\"file-loaded\"}\n").unwrap();
                            }
                            if !file_loaded_sent {
                                writer
                                    .write_all(
                                        format!("{{\"request_id\":{id},\"error\":\"property unavailable\"}}\n")
                                            .as_bytes(),
                                    )
                                    .unwrap();
                            } else {
                                writer
                                    .write_all(
                                        format!("{{\"request_id\":{id},\"data\":20.0,\"error\":\"success\"}}\n")
                                            .as_bytes(),
                                    )
                                    .unwrap();
                            }
                        } else if prop == "pause" {
                            writer
                                .write_all(
                                    format!("{{\"request_id\":{id},\"data\":false,\"error\":\"success\"}}\n")
                                        .as_bytes(),
                                )
                                .unwrap();
                        }
                        writer.flush().unwrap();
                    }
                    "quit" => break,
                    _ => {}
                }
                line.clear();
            }
        });

        let client = TcpStream::connect(addr).unwrap();
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (evt_tx, evt_rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);

        // Coalesce Seek(Preserve) onto LoadAndSeek(Play) in one batch -> sticky PlayMode::Play!
        cmd_tx
            .send(MpvCommand::LoadAndSeek {
                video_path: PathBuf::from("match_r2.mp4"),
                target_ms: 10_000,
                play_mode: PlayMode::Play,
                loop_action: LoopAction::Clear,
                speed: None,
            })
            .unwrap();
        cmd_tx
            .send(MpvCommand::Seek {
                target_ms: 20_000,
                play_mode: PlayMode::Preserve,
                loop_action: LoopAction::Clear,
            })
            .unwrap();

        let worker = thread::spawn(move || {
            run_mpv_ipc_loop(
                client,
                PathBuf::from("match_a.mp4"),
                &cmd_rx,
                &evt_tx,
                &stop_bg,
                &|| {},
            );
        });

        // Wait until loadfile has been replied to, while !file_ready (release_file_loaded is still false).
        let dl = Instant::now() + Duration::from_secs(3);
        while !load_replied.load(Ordering::Acquire) {
            assert!(Instant::now() < dl);
            thread::sleep(Duration::from_millis(10));
        }

        // R2: Send standalone SetLoop(Arm) while !file_ready!
        cmd_tx
            .send(MpvCommand::SetLoop(LoopAction::Arm(LoopWindow {
                start_ms: 17_000,
                end_ms: 24_000,
            })))
            .unwrap();
        thread::sleep(Duration::from_millis(80));

        // Verify ab-loop-a was HELD (NOT emitted prematurely before file-loaded).
        {
            let cmds = sent_cmds.lock().unwrap();
            assert!(
                !cmds.iter().any(|v| v["command"][1] == "ab-loop-a"),
                "R2: set_loop must be held while !file_ready"
            );
        }

        // Now release file-loaded and verify Arm(17..24) + seek 20.0 + sticky pause=false flush (NOT Clear!).
        release_file_loaded.store(true, Ordering::Release);
        let dl2 = Instant::now() + Duration::from_secs(3);
        while Instant::now() < dl2 {
            let _ = evt_rx.recv_timeout(Duration::from_millis(30));
            let cmds = sent_cmds.lock().unwrap();
            if cmds
                .iter()
                .any(|v| v["command"] == serde_json::json!(["set_property", "ab-loop-b", 24.0]))
            {
                break;
            }
        }

        let _ = cmd_tx.send(MpvCommand::Quit);
        stop.store(true, Ordering::Release);
        worker.join().unwrap();
        server.join().unwrap();

        let cmds = sent_cmds.lock().unwrap();
        assert!(
            cmds.iter()
                .any(|v| v["command"][0] == "seek" && v["command"][1] == 20.0)
        );
        assert!(
            cmds.iter()
                .any(|v| v["command"] == serde_json::json!(["set_property", "pause", false])),
            "Seek(Preserve) coalesced onto LoadAndSeek(Play) must keep sticky PlayMode::Play"
        );
        let last_loop_a = cmds
            .iter()
            .rev()
            .find(|v| v["command"][1] == "ab-loop-a")
            .expect("ab-loop-a must be flushed on file-loaded");
        assert_eq!(
            last_loop_a["command"],
            serde_json::json!(["set_property", "ab-loop-a", 17.0]),
            "R2: SetLoop(Arm) sent while !file_ready must NOT be overwritten by pending load Clear"
        );
    }

    #[test]
    fn gv12_seek_coalesced_onto_prior_seek_uses_latest_play_mode_and_loop_action() {
        use std::net::{TcpListener, TcpStream};

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let sent_cmds = Arc::new(Mutex::new(Vec::<serde_json::Value>::new()));
        let sent_srv = Arc::clone(&sent_cmds);

        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut writer = stream;
            let mut line = String::new();
            while reader.read_line(&mut line).unwrap_or(0) > 0 {
                let val: serde_json::Value = serde_json::from_str(line.trim()).unwrap();
                sent_srv.lock().unwrap().push(val.clone());
                let cmd = val["command"][0].as_str().unwrap_or("");
                let req_id = val.get("request_id").and_then(serde_json::Value::as_u64);
                if cmd == "get_property" {
                    let prop = val["command"][1].as_str().unwrap_or("");
                    let id = req_id.unwrap();
                    if prop == "time-pos" {
                        writer
                            .write_all(
                                format!(
                                    "{{\"request_id\":{id},\"data\":35.0,\"error\":\"success\"}}\n"
                                )
                                .as_bytes(),
                            )
                            .unwrap();
                    } else if prop == "pause" {
                        writer
                            .write_all(
                                format!(
                                    "{{\"request_id\":{id},\"data\":true,\"error\":\"success\"}}\n"
                                )
                                .as_bytes(),
                            )
                            .unwrap();
                    }
                    writer.flush().unwrap();
                } else if cmd == "quit" {
                    break;
                }
                line.clear();
            }
        });

        let client = TcpStream::connect(addr).unwrap();
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (evt_tx, evt_rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);

        // Two rapid Seeks in one batch: first requests Play+Arm, second requests Preserve+Clear.
        // Coalescing Seek onto Seek MUST use the latest Seek's target, PlayMode (Preserve -> NO pause=false), and LoopAction (Clear).
        cmd_tx
            .send(MpvCommand::Seek {
                target_ms: 30_000,
                play_mode: PlayMode::Play,
                loop_action: LoopAction::Arm(LoopWindow {
                    start_ms: 27_000,
                    end_ms: 34_000,
                }),
            })
            .unwrap();
        cmd_tx
            .send(MpvCommand::Seek {
                target_ms: 35_000,
                play_mode: PlayMode::Preserve,
                loop_action: LoopAction::Clear,
            })
            .unwrap();

        let worker = thread::spawn(move || {
            run_mpv_ipc_loop(
                client,
                PathBuf::from("seek_coalesce.mp4"),
                &cmd_rx,
                &evt_tx,
                &stop_bg,
                &|| {},
            );
        });

        let dl = Instant::now() + Duration::from_secs(3);
        while Instant::now() < dl {
            let _ = evt_rx.recv_timeout(Duration::from_millis(30));
            let cmds = sent_cmds.lock().unwrap();
            if cmds
                .iter()
                .any(|v| v["command"] == serde_json::json!(["set_property", "ab-loop-b", "no"]))
            {
                break;
            }
        }

        let _ = cmd_tx.send(MpvCommand::Quit);
        stop.store(true, Ordering::Release);
        worker.join().unwrap();
        server.join().unwrap();

        let cmds = sent_cmds.lock().unwrap();
        assert!(
            cmds.iter()
                .any(|v| v["command"][0] == "seek" && v["command"][1] == 35.0)
        );
        assert!(
            !cmds
                .iter()
                .any(|v| v["command"][0] == "seek" && v["command"][1] == 30.0)
        );
        assert!(
            !cmds
                .iter()
                .any(|v| v["command"] == serde_json::json!(["set_property", "pause", false])),
            "Seek(Preserve) coalesced onto Seek(Play) must NOT emit pause=false"
        );
        assert!(
            cmds.iter()
                .any(|v| v["command"] == serde_json::json!(["set_property", "ab-loop-a", "no"]))
        );
    }

    #[test]
    fn r1_updated_at_stamped_only_on_successful_time_pos_never_on_connected_pause_or_drain() {
        use std::net::{TcpListener, TcpStream};

        // Part A: Connected event must NEVER stamp updated_at fresh.
        let (cmd_tx_a, _cmd_rx_a) = mpsc::channel();
        let (evt_tx_a, evt_rx_a) = mpsc::channel();
        evt_tx_a
            .send(MpvEvent::Connected {
                video_path: PathBuf::from("a.mp4"),
            })
            .unwrap();
        let launcher = Arc::new(MockProcessLauncher::new());
        let mut bridge = PlayerBridge::with_launcher(launcher);
        bridge.mpv = Some(MpvWorkerHandle {
            cmd_tx: cmd_tx_a,
            evt_rx: evt_rx_a,
            stop: Arc::new(AtomicBool::new(false)),
            handle: None,
            child: None,
            active_video: PathBuf::from("a.mp4"),
            connected: false,
        });
        assert!(bridge.poll_ipc());
        assert!(
            bridge.live_video_state().unwrap().updated_at.elapsed() > Duration::from_millis(500),
            "R1: Connected must NEVER stamp updated_at as fresh"
        );

        // Part B & C & D: Real blocking IPC loop:
        // Poll 1: time-pos unavailable, pause=false -> Status { updated_at: None } -> stays stale!
        // Poll 2: time-pos=30.0 success, pause=false -> Status { updated_at: Some(t2) }.
        //         Sleep 70ms BEFORE draining via poll_ipc -> live.updated_at MUST equal t2 (NOT drain time!).
        // Poll 3: time-pos unavailable, pause=true -> Status { updated_at: Some(t2) } (NOT refreshed!).
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let poll_phase = Arc::new(AtomicU64::new(1));
        let poll_phase_srv = Arc::clone(&poll_phase);

        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut writer = stream;
            let mut line = String::new();
            while reader.read_line(&mut line).unwrap_or(0) > 0 {
                let val: serde_json::Value = serde_json::from_str(line.trim()).unwrap();
                let cmd = val["command"][0].as_str().unwrap_or("");
                let req_id = val.get("request_id").and_then(serde_json::Value::as_u64);
                if cmd == "get_property" {
                    let prop = val["command"][1].as_str().unwrap_or("");
                    let id = req_id.unwrap();
                    let phase = poll_phase_srv.load(Ordering::Acquire);
                    if prop == "time-pos" {
                        if phase == 2 {
                            writer
                                .write_all(
                                    format!("{{\"request_id\":{id},\"data\":30.0,\"error\":\"success\"}}\n")
                                        .as_bytes(),
                                )
                                .unwrap();
                        } else {
                            writer
                                .write_all(
                                    format!("{{\"request_id\":{id},\"error\":\"property unavailable\"}}\n")
                                        .as_bytes(),
                                )
                                .unwrap();
                        }
                    } else if prop == "pause" {
                        let p = phase >= 3;
                        writer
                            .write_all(
                                format!(
                                    "{{\"request_id\":{id},\"data\":{p},\"error\":\"success\"}}\n"
                                )
                                .as_bytes(),
                            )
                            .unwrap();
                    }
                    writer.flush().unwrap();
                } else if cmd == "quit" {
                    break;
                }
                line.clear();
            }
        });

        let client = TcpStream::connect(addr).unwrap();
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (evt_tx, evt_rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);

        let worker = thread::spawn(move || {
            run_mpv_ipc_loop(
                client,
                PathBuf::from("freshness.mp4"),
                &cmd_rx,
                &evt_tx,
                &stop_bg,
                &|| {},
            );
        });

        // Phase 1: pause-only reply -> updated_at MUST be None.
        let dl1 = Instant::now() + Duration::from_secs(3);
        let mut saw_phase1 = false;
        while Instant::now() < dl1 {
            if let Ok(MpvEvent::Status {
                paused: false,
                updated_at,
                ..
            }) = evt_rx.recv_timeout(Duration::from_millis(40))
            {
                assert_eq!(
                    updated_at, None,
                    "R1: pause-only reply without successful time-pos must carry updated_at: None"
                );
                saw_phase1 = true;
                break;
            }
        }
        assert!(saw_phase1);

        // Phase 2: successful time-pos reply -> updated_at stamped in worker.
        poll_phase.store(2, Ordering::Release);
        let dl2 = Instant::now() + Duration::from_secs(3);
        let mut t_pos_stamp: Option<Instant> = None;
        while Instant::now() < dl2 {
            if let Ok(MpvEvent::Status {
                pos_ms: 30_000,
                updated_at: Some(ts),
                ..
            }) = evt_rx.recv_timeout(Duration::from_millis(40))
            {
                t_pos_stamp = Some(ts);
                break;
            }
        }
        let t_pos = t_pos_stamp.expect("R1: successful time-pos must stamp updated_at in worker");

        // Feed this exact Status event into PlayerBridge AFTER sleeping 70ms to prove poll_ipc
        // preserves the worker timestamp and does NOT re-stamp at drain time!
        thread::sleep(Duration::from_millis(70));
        let (cmd_tx_b, _cmd_rx_b) = mpsc::channel();
        let (evt_tx_b, evt_rx_b) = mpsc::channel();
        evt_tx_b
            .send(MpvEvent::Status {
                video_path: PathBuf::from("freshness.mp4"),
                pos_ms: 30_000,
                paused: false,
                updated_at: Some(t_pos),
            })
            .unwrap();
        bridge.mpv = Some(MpvWorkerHandle {
            cmd_tx: cmd_tx_b,
            evt_rx: evt_rx_b,
            stop: Arc::new(AtomicBool::new(false)),
            handle: None,
            child: None,
            active_video: PathBuf::from("freshness.mp4"),
            connected: true,
        });
        assert!(bridge.poll_ipc());
        let drained_ts = bridge.live_video_state().unwrap().updated_at;
        assert_eq!(
            drained_ts, t_pos,
            "R1: poll_ipc must preserve worker updated_at and NEVER stamp at drain time"
        );
        assert!(drained_ts.elapsed() >= Duration::from_millis(60));

        // Phase 3: pause-only reply after phase 2 -> must NOT advance updated_at beyond t_pos!
        // (Drain any queued phase-2 statuses first, then wait for paused=true.)
        poll_phase.store(3, Ordering::Release);
        let mut max_phase2_ts = t_pos;
        let dl3 = Instant::now() + Duration::from_secs(3);
        let mut saw_phase3 = false;
        while Instant::now() < dl3 {
            if let Ok(MpvEvent::Status {
                paused, updated_at, ..
            }) = evt_rx.recv_timeout(Duration::from_millis(40))
            {
                if !paused {
                    if let Some(ts) = updated_at {
                        max_phase2_ts = max_phase2_ts.max(ts);
                    }
                } else {
                    assert_eq!(
                        updated_at,
                        Some(max_phase2_ts),
                        "R1: pause-only reply must NOT refresh updated_at"
                    );
                    saw_phase3 = true;
                    break;
                }
            }
        }
        assert!(saw_phase3);

        let _ = cmd_tx.send(MpvCommand::Quit);
        stop.store(true, Ordering::Release);
        worker.join().unwrap();
        server.join().unwrap();
    }
}
