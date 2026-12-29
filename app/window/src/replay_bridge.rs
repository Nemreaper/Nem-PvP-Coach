//! Process-isolated External Player Bridge (`ADR-0005`) for local WarcraftRecorder `.mp4` playback.
//!
//! Zero bundled decoders, zero GPL linking, zero new Cargo dependencies, and zero shell execution.
//! All `mpv` named-pipe / Unix-socket I/O runs exclusively on a dedicated background `"mpv-ipc"`
//! worker thread communicating through non-blocking channels.

use crate::paths::ReplayPlayerKind;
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

/// Live playback state reported by an active `mpv` IPC session (or test stub).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveVideoState {
    pub video_path: PathBuf,
    pub pos_ms: u64,
    pub paused: bool,
    pub connected: bool,
    pub mapped_round: Option<(usize, u32)>,
}

/// Extra standard install locations searched in addition to `PATH`.
#[derive(Clone, Debug, Default)]
pub struct PlayerSearchPaths {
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
            Self { mpv, ffplay, vlc }
        }
        #[cfg(target_os = "macos")]
        {
            Self {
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
}

fn env_path_dirs() -> Vec<PathBuf> {
    std::env::var_os("PATH")
        .map(|v| std::env::split_paths(&v).collect())
        .unwrap_or_default()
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
            if let Some(p) = find_executable(mpv_names, path_dirs, &extra.mpv) {
                Ok(ResolvedBackend::Mpv(p))
            } else if let Some(p) = find_executable(ffplay_names, path_dirs, &extra.ffplay) {
                Ok(ResolvedBackend::Ffplay(p))
            } else if let Some(p) = find_executable(vlc_names, path_dirs, &extra.vlc) {
                Ok(ResolvedBackend::Vlc(p))
            } else {
                Ok(ResolvedBackend::OsDefault)
            }
        }
        ReplayPlayerKind::Mpv => find_executable(mpv_names, path_dirs, &extra.mpv)
            .map(ResolvedBackend::Mpv)
            .ok_or(ReplayLaunchError::PlayerNotFound("mpv")),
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

/// Resolve the active video player backend on the host OS.
pub fn resolve_player_backend(
    kind: ReplayPlayerKind,
    custom_exe: Option<&str>,
) -> Result<ResolvedBackend, ReplayLaunchError> {
    resolve_player_backend_with(
        kind,
        custom_exe,
        &env_path_dirs(),
        &PlayerSearchPaths::platform_defaults(),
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
    Event(String),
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
        return Some(MpvIpcMessage::Event(ev.to_string()));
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
    Seek(u64),
    LoadAndSeek { video_path: PathBuf, target_ms: u64 },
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
    },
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

fn run_mpv_ipc_loop<S: std::io::Read + Write>(
    stream: S,
    initial_video: PathBuf,
    cmd_rx: &mpsc::Receiver<MpvCommand>,
    evt_tx: &mpsc::Sender<MpvEvent>,
    stop: &AtomicBool,
    on_event: &(dyn Fn() + Send + Sync),
) {
    let mut reader = BufReader::new(stream);
    let mut current_video = initial_video;
    let _ = evt_tx.send(MpvEvent::Connected {
        video_path: current_video.clone(),
    });
    on_event();

    let mut req_seq: u64 = 1;
    let mut last_poll = Instant::now() - Duration::from_secs(1);
    let mut last_pos_ms: u64 = 0;
    let mut last_paused = true;
    // B1: Never send `seek` until the active file is confirmed loaded (`file_ready`).
    // On fresh connect, `loadfile_reply_seen` starts true so either `file-loaded` or a
    // post-connect `time-pos` success (connect-after-initial-load) marks `file_ready = true`.
    // On match switch (`LoadAndSeek`), both reset to false so any stale `file-loaded` or
    // pre-loadfile `time-pos` reply is ignored until the new `loadfile` reply arrives.
    let mut file_ready = false;
    let mut loadfile_reply_seen = true;
    let mut pending_load_req_id: Option<u64> = None;
    let mut min_ready_time_req_id: u64 = 1;
    let mut pending_seek_after_load: Option<u64> = None;
    let mut line = String::new();

    while !stop.load(Ordering::Acquire) {
        // Drain pending commands, coalescing rapid consecutive seeks to the latest position.
        let mut quit = false;
        let mut pending_load: Option<(PathBuf, u64)> = None;
        let mut pending_seek: Option<u64> = None;
        let mut toggle_count: usize = 0;

        let mut ingest = |cmd: MpvCommand| match cmd {
            MpvCommand::Quit => quit = true,
            MpvCommand::LoadAndSeek {
                video_path,
                target_ms,
            } => {
                pending_load = Some((video_path, target_ms));
                pending_seek = None;
            }
            MpvCommand::Seek(ms) => {
                if let Some((_, ref mut target)) = pending_load {
                    *target = ms;
                } else {
                    pending_seek = Some(ms);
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

        if let Some((path, target_ms)) = pending_load {
            current_video = path;
            // F2 / B1: Clear global `start` before `loadfile` so the initial CLI `--start=`
            // never leaks into subsequent matches; reset `file_ready` and `loadfile_reply_seen`
            // so stale `file-loaded` events from the prior file are ignored.
            file_ready = false;
            loadfile_reply_seen = false;
            pending_seek_after_load = Some(target_ms);
            let reset_id = req_seq;
            req_seq += 1;
            let load_id = req_seq;
            req_seq += 1;
            pending_load_req_id = Some(load_id);
            let reset_cmd = mpv_set_start_none_cmd(reset_id);
            let load_cmd = mpv_loadfile_cmd_with_id(&current_video, load_id);
            if reader.get_mut().write_all(reset_cmd.as_bytes()).is_err()
                || reader.get_mut().write_all(load_cmd.as_bytes()).is_err()
                || reader.get_mut().flush().is_err()
            {
                break;
            }

            let mut reset_replied = false;
            for _ in 0..128 {
                if stop.load(Ordering::Acquire) || (reset_replied && loadfile_reply_seen) {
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
                        Some(MpvIpcMessage::Event(ev)) if ev == "file-loaded" => {
                            // Ignore stale `file-loaded` read before the new `loadfile` reply.
                            if loadfile_reply_seen {
                                file_ready = true;
                                if let Some(seek_ms) = pending_seek_after_load.take() {
                                    let seek = mpv_seek_cmd(seek_ms);
                                    if reader.get_mut().write_all(seek.as_bytes()).is_err()
                                        || reader.get_mut().flush().is_err()
                                    {
                                        let _ = evt_tx.send(MpvEvent::Disconnected);
                                        on_event();
                                        return;
                                    }
                                }
                            }
                        }
                        Some(MpvIpcMessage::Reply { request_id, .. }) => {
                            if request_id == reset_id {
                                reset_replied = true;
                            } else if pending_load_req_id == Some(request_id) {
                                pending_load_req_id = None;
                                loadfile_reply_seen = true;
                                min_ready_time_req_id = req_seq;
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
        } else if let Some(target_ms) = pending_seek {
            if !file_ready {
                // B1: Hold the latest seek target until the active file becomes ready.
                pending_seek_after_load = Some(target_ms);
            } else {
                let seek = mpv_seek_cmd(target_ms);
                if reader.get_mut().write_all(seek.as_bytes()).is_err()
                    || reader.get_mut().flush().is_err()
                {
                    break;
                }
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

        let poll_interval = if !file_ready || pending_seek_after_load.is_some() {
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

            // F1: Track request_id replies regardless of success/error (e.g. `property unavailable`)
            // so blocking Windows named pipes never deadlock while mpv initializes a file.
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
                        Some(MpvIpcMessage::Event(ev)) if ev == "file-loaded" => {
                            if loadfile_reply_seen {
                                file_ready = true;
                                if let Some(seek_ms) = pending_seek_after_load.take() {
                                    let seek = mpv_seek_cmd(seek_ms);
                                    if reader.get_mut().write_all(seek.as_bytes()).is_err()
                                        || reader.get_mut().flush().is_err()
                                    {
                                        let _ = evt_tx.send(MpvEvent::Disconnected);
                                        on_event();
                                        return;
                                    }
                                }
                            }
                        }
                        Some(MpvIpcMessage::Reply {
                            request_id,
                            success,
                            data,
                        }) => {
                            if pending_load_req_id == Some(request_id) {
                                pending_load_req_id = None;
                                loadfile_reply_seen = true;
                                min_ready_time_req_id = req_seq;
                            } else if request_id == time_id {
                                time_replied = true;
                                if success
                                    && let Some(secs) = data
                                        .as_ref()
                                        .and_then(serde_json::Value::as_f64)
                                        .filter(|s| s.is_finite() && *s >= 0.0)
                                {
                                    last_pos_ms = (secs * 1_000.0).round() as u64;
                                    got_valid_status = true;
                                    if !file_ready
                                        && loadfile_reply_seen
                                        && request_id >= min_ready_time_req_id
                                    {
                                        file_ready = true;
                                        if let Some(seek_ms) = pending_seek_after_load.take() {
                                            let seek = mpv_seek_cmd(seek_ms);
                                            if reader.get_mut().write_all(seek.as_bytes()).is_err()
                                                || reader.get_mut().flush().is_err()
                                            {
                                                let _ = evt_tx.send(MpvEvent::Disconnected);
                                                on_event();
                                                return;
                                            }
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

            if got_valid_status {
                let _ = evt_tx.send(MpvEvent::Status {
                    video_path: current_video.clone(),
                    pos_ms: last_pos_ms,
                    paused: last_paused,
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
                        self.live_state = Some(LiveVideoState {
                            video_path,
                            pos_ms: 0,
                            paused: true,
                            connected: true,
                            mapped_round: None,
                        });
                        changed = true;
                    }
                    MpvEvent::Status {
                        video_path,
                        pos_ms,
                        paused,
                    } => {
                        mpv.connected = true;
                        mpv.active_video = video_path.clone();
                        self.live_state = Some(LiveVideoState {
                            video_path,
                            pos_ms,
                            paused,
                            connected: true,
                            mapped_round: None,
                        });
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

    /// Launch or seek `video_path` at `target_ms` using the resolved external player backend.
    pub fn launch_or_seek(
        &mut self,
        backend: &ResolvedBackend,
        video_path: &Path,
        target_ms: u64,
        custom_args: &str,
    ) -> Result<LaunchOutcome, ReplayLaunchError> {
        if !video_path.is_file() {
            return Err(ReplayLaunchError::MissingFile(video_path.to_path_buf()));
        }

        match backend {
            ResolvedBackend::Mpv(exe) => self.launch_or_seek_mpv(exe, video_path, target_ms),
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
                let args = vec![
                    "--one-instance".to_string(),
                    format!("--start-time={}", target_ms / 1_000),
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

    fn launch_or_seek_mpv(
        &mut self,
        exe: &Path,
        video_path: &Path,
        target_ms: u64,
    ) -> Result<LaunchOutcome, ReplayLaunchError> {
        let reuse = self
            .mpv
            .as_mut()
            .is_some_and(|m| m.child.as_mut().is_some_and(|c| c.is_alive()));

        if reuse && let Some(mpv) = self.mpv.as_mut() {
            if mpv.active_video == video_path {
                #[cfg(test)]
                if !self.connect_real_ipc {
                    self.recorded_ipc.push(mpv_seek_cmd(target_ms));
                }
                let _ = mpv.cmd_tx.send(MpvCommand::Seek(target_ms));
            } else {
                mpv.active_video = video_path.to_path_buf();
                #[cfg(test)]
                if !self.connect_real_ipc {
                    self.recorded_ipc.push(mpv_set_start_none_cmd(0));
                    self.recorded_ipc
                        .push(mpv_loadfile_cmd_with_id(video_path, 0));
                    self.recorded_ipc.push(mpv_seek_cmd(target_ms));
                }
                let _ = mpv.cmd_tx.send(MpvCommand::LoadAndSeek {
                    video_path: video_path.to_path_buf(),
                    target_ms,
                });
            }
            return Ok(LaunchOutcome::LiveSeeked { target_ms });
        }

        // Fresh mpv launch.
        self.stop_mpv();
        let endpoint = next_mpv_ipc_endpoint();
        let args = vec![
            "--force-window=yes".to_string(),
            "--keep-open=yes".to_string(),
            "--pause".to_string(),
            format!("--start={:.3}", target_ms as f64 / 1_000.0),
            format!("--input-ipc-server={endpoint}"),
            "--title=Nem PvP Coach Replay".to_string(),
            "--".to_string(),
            video_path.to_string_lossy().into_owned(),
        ];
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
            Some(MpvIpcMessage::Event("playback-restart".into()))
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

        cmd_tx.send(MpvCommand::Seek(12_345)).unwrap();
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
        cmd_tx.send(MpvCommand::Seek(33_000)).unwrap();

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

        cmd_tx.send(MpvCommand::Seek(77_000)).unwrap();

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
}
