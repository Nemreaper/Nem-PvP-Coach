//! In-app HTTPS update checker against GitHub Releases (Notify + Open GitHub Release).
//!
//! Security model:
//! - Pure-Rust TLS (`ureq` + `rustls` + `ring` + `webpki-roots`).
//! - Manual hop-by-hop redirect validation (`max_redirects(0)`, max 5 hops,
//!   HTTPS-only, strict `api.github.com` / `github.com` host allowlist, no userinfo/IPs/custom ports).
//! - 64 KiB cap on GitHub release metadata responses.
//! - Strict 3-component SemVer comparison ignoring drafts and prereleases.
//! - Browser open strictly restricted to verified `https://github.com/Nemreaper/Nem-PvP-Coach/releases/` URLs.

use crate::self_update::{
    DownloadProgress, InstallCapability, RealFileOps, ReleaseAsset, SelfUpdateConfig,
    SelfUpdateError, StagedUpdate, TargetPlatform, UreqTransport, absolutize_cli_path,
    check_install_capability, download_and_stage_with,
};
use eframe::egui;
use serde::Deserialize;
use std::{
    fmt,
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const RELEASES_API_URL: &str =
    "https://api.github.com/repos/Nemreaper/Nem-PvP-Coach/releases/latest";
pub const RELEASES_PAGE_URL: &str = "https://github.com/Nemreaper/Nem-PvP-Coach/releases/latest";

const RELEASES_URL_PREFIX: &str = "https://github.com/Nemreaper/Nem-PvP-Coach/releases/";
const ALLOWED_HOSTS: &[&str] = &["api.github.com", "github.com"];
const MAX_REDIRECT_HOPS: usize = 5;
const MAX_METADATA_BYTES: u64 = 64 * 1024;
const PER_READ_TIMEOUT: Duration = Duration::from_secs(2);
const METADATA_REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

// Verbatim microcopy constants.
pub const BTN_CHECK_FOR_UPDATES: &str = "Check for updates";
pub const STATUS_CHECKING: &str = "Checking for updates…";
pub const BTN_RETRY_UPDATE: &str = "Retry update";
pub const LABEL_UPDATE_FAILED: &str = "Update failed";
pub const STATUS_UPDATING: &str = "Updating…";
pub const STATUS_VERIFYING_SHORT: &str = "Verifying…";
pub const STATUS_INSTALLING_SHORT: &str = "Installing…";
pub const STATUS_VERIFYING: &str = "Verifying SHA-256 checksum...";
pub const STATUS_INSTALLING: &str = "Installing update and restarting...";
pub const ERR_OFFLINE_CHECK: &str =
    "Couldn't check for updates. Check your connection and try again.";

/// Builds relaunch CLI arguments, preserving an absolutized `--data-dir <path>` when explicitly
/// passed and never forwarding `--shot` or transient view flags.
pub fn build_relaunch_args(cli_data_dir: Option<&Path>) -> Vec<String> {
    match cli_data_dir {
        Some(dir) => vec![
            "--data-dir".to_string(),
            absolutize_cli_path(dir).to_string_lossy().into_owned(),
        ],
        None => Vec::new(),
    }
}

/// Builds the canonical `SelfUpdateConfig` for `Nem PvP Coach`.
pub fn pvp_coach_self_update_config(
    data_dir: PathBuf,
    cli_data_dir: Option<&Path>,
) -> SelfUpdateConfig {
    SelfUpdateConfig {
        repo_name: "Nem-PvP-Coach",
        app_display_name: "Nem PvP Coach",
        windows_zip_pattern: "Nem-PvP-Coach-v{version}-windows-x64.zip",
        macos_zip_pattern: "Nem-PvP-Coach-v{version}-macos-universal.zip",
        windows_primary_exe: "NemPvPCoach.exe",
        windows_companion_exes: &[],
        macos_app_bundle: "Nem PvP Coach.app",
        macos_primary_exe: "NemPvPCoach",
        data_dir,
        user_agent: format!("Nem-PvP-Coach/{CURRENT_VERSION}"),
        relaunch_args: build_relaunch_args(cli_data_dir),
    }
}

/// Win32 `SHChangeNotify` event: file/executable association or icon resource changed.
#[cfg(windows)]
pub const SHCNE_ASSOCCHANGED: i32 = 0x0800_0000;
/// Win32 `SHChangeNotify` flag: `dwItem1`/`dwItem2` are item-ID lists (null for global refresh).
#[cfg(windows)]
pub const SHCNF_IDLIST: u32 = 0x0000;

/// Best-effort Windows Explorer icon-cache refresh so taskbar/desktop shortcuts pick up updated
/// PE icon resources after an in-place `.exe` swap. Non-fatal; no-op on non-Windows.
pub fn notify_windows_icon_cache_refresh() {
    #[cfg(windows)]
    {
        #[link(name = "shell32")]
        unsafe extern "system" {
            fn SHChangeNotify(
                w_event_id: i32,
                u_flags: u32,
                dw_item1: *const std::ffi::c_void,
                dw_item2: *const std::ffi::c_void,
            );
        }
        // SAFETY: `SHChangeNotify` with `SHCNE_ASSOCCHANGED` and `SHCNF_IDLIST` accepts null
        // item pointers per Microsoft Docs and performs a thread-safe, non-fatal shell
        // notification without borrowing any Rust memory.
        unsafe {
            SHChangeNotify(
                SHCNE_ASSOCCHANGED,
                SHCNF_IDLIST,
                std::ptr::null(),
                std::ptr::null(),
            );
        }
    }
}

/// Production `Launcher` wrapping `self_update::RealLauncher` with the Windows `SHChangeNotify`
/// icon-cache refresh hook (kept outside `self_update.rs` to preserve its
/// `#![forbid(unsafe_code)]` 4-way parity invariant).
pub struct DesktopLauncher;

impl crate::self_update::Launcher for DesktopLauncher {
    fn spawn_windows(
        &self,
        exe_path: &Path,
        args: &[String],
        cwd: Option<&Path>,
    ) -> Result<(), SelfUpdateError> {
        crate::self_update::RealLauncher.spawn_windows(exe_path, args, cwd)
    }

    fn open_macos_bundle(
        &self,
        full_bundle_path: &Path,
        args: &[String],
    ) -> Result<(), SelfUpdateError> {
        crate::self_update::RealLauncher.open_macos_bundle(full_bundle_path, args)
    }

    fn notify_shell_icon_cache_refresh(&self) {
        notify_windows_icon_cache_refresh();
    }
}

pub fn label_pill_update(version: &str) -> String {
    format!("Update v{version}")
}

pub fn label_pill_install(version: &str) -> String {
    format!("Install v{version}")
}

pub fn label_up_to_date(version: &str) -> String {
    format!("Up to date (v{version})")
}

/// Strict 3-component SemVer (`X.Y.Z`, ASCII digits only, no prerelease/build metadata).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct SemVer {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
}

impl fmt::Display for SemVer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

fn parse_strict_component(s: &str) -> Option<u64> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if s.len() > 1 && s.starts_with('0') {
        return None;
    }
    s.parse::<u64>().ok()
}

/// Parse a strict `X.Y.Z` version string (no leading `v`, no prerelease or build suffix).
pub fn parse_version(raw: &str) -> Option<SemVer> {
    let mut parts = raw.split('.');
    let major = parse_strict_component(parts.next()?)?;
    let minor = parse_strict_component(parts.next()?)?;
    let patch = parse_strict_component(parts.next()?)?;
    if parts.next().is_some() {
        return None;
    }
    Some(SemVer {
        major,
        minor,
        patch,
    })
}

/// Parse a strict GitHub release tag `vX.Y.Z`.
pub fn parse_release_tag(tag: &str) -> Option<SemVer> {
    let rest = tag.strip_prefix('v')?;
    parse_version(rest)
}

/// Metadata for an available GitHub release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub version: String,
    #[allow(dead_code)] // Parsed from GitHub release metadata and verified in unit tests
    pub tag: String,
    #[allow(dead_code)] // Parsed from GitHub release metadata and verified in unit tests
    pub release_url: String,
    #[allow(dead_code)] // Parsed from GitHub release metadata and verified in unit tests
    pub summary: String,
    pub assets: Vec<ReleaseAsset>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateStatus {
    Idle,
    Checking {
        manual: bool,
    },
    UpToDate,
    Available(ReleaseInfo),
    Downloading {
        info: ReleaseInfo,
        progress: DownloadProgress,
    },
    Verifying {
        info: ReleaseInfo,
    },
    ReadyToInstall {
        info: ReleaseInfo,
        staged: StagedUpdate,
    },
    Installing {
        info: ReleaseInfo,
    },
    Error {
        message: String,
        retry_info: Option<ReleaseInfo>,
        can_retry: bool,
    },
}

enum UpdateCmd {
    Check { manual: bool },
}

enum UpdateEvent {
    Checking { manual: bool },
    UpToDate,
    Available { info: ReleaseInfo },
    CheckFailed { manual: bool },
}

enum DownloadEvent {
    Progress(DownloadProgress),
    Verifying,
    Done(Result<StagedUpdate, SelfUpdateError>),
}

/// Owns the background update-checker thread handle and UI-facing update state.
pub struct Updater {
    ctx: egui::Context,
    tx: Option<Sender<UpdateCmd>>,
    rx: Receiver<UpdateEvent>,
    handle: Option<JoinHandle<()>>,
    download_rx: Option<Receiver<DownloadEvent>>,
    download_cancel: Option<Arc<AtomicBool>>,
    download_handle: Option<JoinHandle<()>>,
    capability: Option<InstallCapability>,
    install_in_progress: bool,
    auto_install_when_ready: bool,
    pending_install: Option<(ReleaseInfo, StagedUpdate)>,
    deferred_install_paint_wait: bool,
    pub status: UpdateStatus,
}

impl Updater {
    pub fn spawn(ctx: egui::Context, auto_check: bool) -> Self {
        Self::spawn_with(ctx, auto_check, |f| {
            std::thread::Builder::new().name("updater".into()).spawn(f)
        })
    }

    fn spawn_with<F>(ctx: egui::Context, auto_check: bool, spawner: F) -> Self
    where
        F: FnOnce(Box<dyn FnOnce() + Send + 'static>) -> io::Result<std::thread::JoinHandle<()>>,
    {
        let (tx, cmd_rx) = channel();
        let (ev_tx, rx) = channel();
        let worker_ctx = ctx.clone();

        let handle = spawner(Box::new(move || {
            worker_loop(worker_ctx, cmd_rx, ev_tx);
        }))
        .ok();
        let spawned = handle.is_some();

        let mut updater = Self {
            ctx,
            tx: Some(tx),
            rx,
            handle,
            download_rx: None,
            download_cancel: None,
            download_handle: None,
            capability: None,
            install_in_progress: false,
            auto_install_when_ready: false,
            pending_install: None,
            deferred_install_paint_wait: false,
            status: UpdateStatus::Idle,
        };
        if spawned && auto_check {
            updater.start_check(false);
        }
        updater
    }

    pub fn install_in_progress(&self) -> bool {
        self.install_in_progress
    }

    pub fn is_busy(&self) -> bool {
        self.install_in_progress
            || matches!(
                self.status,
                UpdateStatus::Checking { .. }
                    | UpdateStatus::Downloading { .. }
                    | UpdateStatus::Verifying { .. }
                    | UpdateStatus::Installing { .. }
            )
    }

    pub fn capability(&mut self) -> InstallCapability {
        if let Some(cap) = &self.capability {
            return cap.clone();
        }
        let cap = check_install_capability(&RealFileOps);
        self.capability = Some(cap.clone());
        cap
    }

    #[cfg(test)]
    pub fn set_test_capability(&mut self, cap: InstallCapability) {
        self.capability = Some(cap);
    }

    #[cfg(test)]
    pub fn is_check_worker_alive(&self) -> bool {
        self.tx.is_some()
    }

    /// Releases and joins the background update-checker thread before in-place binary swap.
    pub fn shutdown_check_worker(&mut self) {
        self.tx = None;
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
        if let Some(flag) = self.download_cancel.take() {
            flag.store(true, Ordering::Release);
        }
        self.download_rx = None;
        if let Some(handle) = self.download_handle.take() {
            let _ = handle.join();
        }
    }

    /// Restarts the background update-checker thread after a rolled-back install failure.
    pub fn restart_check_worker(&mut self) {
        self.shutdown_check_worker();
        let (tx, cmd_rx) = channel();
        let (ev_tx, rx) = channel();
        let worker_ctx = self.ctx.clone();
        let handle = std::thread::Builder::new()
            .name("updater".into())
            .spawn(move || {
                worker_loop(worker_ctx, cmd_rx, ev_tx);
            })
            .ok();
        self.tx = Some(tx);
        self.rx = rx;
        self.handle = handle;
    }

    pub fn start_check(&mut self, manual: bool) {
        if self.is_busy() {
            return;
        }
        let sent = self
            .tx
            .as_ref()
            .is_some_and(|tx| tx.send(UpdateCmd::Check { manual }).is_ok());
        if sent {
            self.status = UpdateStatus::Checking { manual };
        } else {
            self.status = UpdateStatus::Error {
                message: ERR_OFFLINE_CHECK.to_string(),
                retry_info: None,
                can_retry: true,
            };
        }
    }

    /// Starts an asynchronous verified download into the per-PID staging directory and arms
    /// automatic in-place installation as soon as verification completes.
    pub fn start_download(&mut self, info: ReleaseInfo, config: SelfUpdateConfig) {
        if self.is_busy() {
            return;
        }
        match self.capability() {
            InstallCapability::Supported => {}
            InstallCapability::ReadOnly(reason) | InstallCapability::Unsupported(reason) => {
                self.auto_install_when_ready = false;
                self.status = UpdateStatus::Error {
                    message: reason,
                    retry_info: None,
                    can_retry: false,
                };
                return;
            }
        }
        let Ok(current_exe) = std::env::current_exe() else {
            self.auto_install_when_ready = false;
            self.status = UpdateStatus::Error {
                message: "Unable to locate current executable.".to_string(),
                retry_info: Some(info),
                can_retry: true,
            };
            return;
        };

        if let Some(prev_handle) = self.download_handle.take() {
            let _ = prev_handle.join();
        }
        let (ev_tx, ev_rx) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_worker = Arc::clone(&cancel);
        let ctx = self.ctx.clone();
        let version = info.version.clone();
        let assets = info.assets.clone();
        let platform = TargetPlatform::current();
        let pid = std::process::id();

        let spawned = std::thread::Builder::new()
            .name("nem-update-download".into())
            .spawn(move || {
                let transport = UreqTransport::new(config.user_agent.clone());
                let files = RealFileOps;
                let tx_prog = ev_tx.clone();
                let ctx_prog = ctx.clone();
                let tx_ver = ev_tx.clone();
                let ctx_ver = ctx.clone();
                let res = download_and_stage_with(
                    &config,
                    platform,
                    &version,
                    &assets,
                    &current_exe,
                    pid,
                    &transport,
                    &files,
                    &cancel_worker,
                    move |progress| {
                        let _ = tx_prog.send(DownloadEvent::Progress(progress));
                        ctx_prog.request_repaint();
                    },
                    move || {
                        let _ = tx_ver.send(DownloadEvent::Verifying);
                        ctx_ver.request_repaint();
                    },
                );
                let _ = ev_tx.send(DownloadEvent::Done(res));
                ctx.request_repaint();
            });

        match spawned {
            Ok(handle) => {
                self.download_rx = Some(ev_rx);
                self.download_cancel = Some(cancel);
                self.download_handle = Some(handle);
                self.auto_install_when_ready = true;
                self.status = UpdateStatus::Downloading {
                    info,
                    progress: DownloadProgress {
                        downloaded_bytes: 0,
                        total_bytes: None,
                    },
                };
            }
            Err(err) => {
                self.auto_install_when_ready = false;
                self.status = UpdateStatus::Error {
                    message: format!("Could not start update download ({err}). Click to retry."),
                    retry_info: Some(info),
                    can_retry: true,
                };
            }
        }
    }

    #[cfg(test)]
    pub fn arm_auto_install_for_test(&mut self) {
        self.auto_install_when_ready = true;
    }

    /// Consumes and returns `true` once when a user-initiated download has finished staging and
    /// is ready to install in place immediately.
    pub fn take_pending_auto_install(&mut self) -> bool {
        if self.auto_install_when_ready
            && matches!(self.status, UpdateStatus::ReadyToInstall { .. })
        {
            self.auto_install_when_ready = false;
            true
        } else {
            false
        }
    }

    /// Transitions `ReadyToInstall` -> `Installing` and queues the synchronous swap to run on the
    /// next frame AFTER `Installing…` has painted at least once.
    pub fn arm_deferred_install(&mut self) -> bool {
        if self.install_in_progress || self.pending_install.is_some() {
            return false;
        }
        let prev = std::mem::replace(&mut self.status, UpdateStatus::Idle);
        match prev {
            UpdateStatus::ReadyToInstall { info, staged } => {
                self.install_in_progress = true;
                self.auto_install_when_ready = false;
                self.status = UpdateStatus::Installing { info: info.clone() };
                self.pending_install = Some((info, staged));
                self.deferred_install_paint_wait = true;
                true
            }
            other => {
                self.status = other;
                false
            }
        }
    }

    /// Records that a frame visibly painted the `Installing…` state so the queued synchronous
    /// swap can run at the start of the next frame.
    pub fn mark_installing_painted(&mut self) -> bool {
        if self.deferred_install_paint_wait && self.pending_install.is_some() {
            self.deferred_install_paint_wait = false;
            true
        } else {
            false
        }
    }

    /// True once `Installing…` has painted at least one frame and the queued swap is ready to run.
    pub fn is_deferred_install_ready(&self) -> bool {
        self.pending_install.is_some() && !self.deferred_install_paint_wait
    }

    /// Takes the queued `(ReleaseInfo, StagedUpdate)` payload once the paint frame has completed.
    pub fn take_deferred_install(&mut self) -> Option<(ReleaseInfo, StagedUpdate)> {
        if self.deferred_install_paint_wait {
            return None;
        }
        self.pending_install.take()
    }

    /// Latches `install_in_progress = true` and transitions `ReadyToInstall` -> `Installing`.
    #[cfg(test)]
    pub fn begin_install(&mut self) -> Option<(ReleaseInfo, StagedUpdate)> {
        if let Some(pair) = self.pending_install.take() {
            self.deferred_install_paint_wait = false;
            return Some(pair);
        }
        if self.install_in_progress {
            return None;
        }
        let prev = std::mem::replace(&mut self.status, UpdateStatus::Idle);
        match prev {
            UpdateStatus::ReadyToInstall { info, staged } => {
                self.install_in_progress = true;
                self.auto_install_when_ready = false;
                self.status = UpdateStatus::Installing { info: info.clone() };
                Some((info, staged))
            }
            other => {
                self.status = other;
                None
            }
        }
    }

    /// Clears `install_in_progress` and transitions to `Error` on swap/relaunch failure.
    pub fn finish_install_error(&mut self, info: ReleaseInfo, err: SelfUpdateError) {
        let can_retry = err.is_retryable();
        self.install_in_progress = false;
        self.auto_install_when_ready = false;
        self.pending_install = None;
        self.deferred_install_paint_wait = false;
        self.status = UpdateStatus::Error {
            message: err.user_message(),
            retry_info: can_retry.then_some(info),
            can_retry,
        };
    }

    /// Whether the stationary top-bar update button should be displayed.
    pub fn show_pill(&self) -> bool {
        matches!(
            self.status,
            UpdateStatus::Available(_)
                | UpdateStatus::Downloading { .. }
                | UpdateStatus::Verifying { .. }
                | UpdateStatus::ReadyToInstall { .. }
                | UpdateStatus::Installing { .. }
                | UpdateStatus::Error { .. }
        )
    }

    /// Label for the stationary top-bar update button.
    pub fn pill_text(&self) -> Option<String> {
        if !self.show_pill() {
            return None;
        }
        match &self.status {
            UpdateStatus::Available(info) => Some(label_pill_update(&info.version)),
            UpdateStatus::Downloading { .. } => Some(STATUS_UPDATING.to_string()),
            UpdateStatus::Verifying { .. } => Some(STATUS_VERIFYING_SHORT.to_string()),
            UpdateStatus::ReadyToInstall { info, .. } => Some(label_pill_install(&info.version)),
            UpdateStatus::Installing { .. } => Some(STATUS_INSTALLING_SHORT.to_string()),
            UpdateStatus::Error { can_retry, .. } => Some(if *can_retry {
                BTN_RETRY_UPDATE.to_string()
            } else {
                LABEL_UPDATE_FAILED.to_string()
            }),
            UpdateStatus::Idle | UpdateStatus::Checking { .. } | UpdateStatus::UpToDate => None,
        }
    }

    /// Drain background events from the update checker and active download worker.
    pub fn poll(&mut self) {
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                UpdateEvent::Checking { manual } => {
                    if !self.install_in_progress {
                        self.status = UpdateStatus::Checking { manual };
                    }
                }
                UpdateEvent::UpToDate => {
                    self.status = UpdateStatus::UpToDate;
                }
                UpdateEvent::Available { info } => {
                    self.status = UpdateStatus::Available(info);
                }
                UpdateEvent::CheckFailed { manual } => {
                    if manual {
                        self.status = UpdateStatus::Error {
                            message: ERR_OFFLINE_CHECK.to_string(),
                            retry_info: None,
                            can_retry: true,
                        };
                    } else {
                        // Silent startup failure: zero UI noise.
                        self.status = UpdateStatus::Idle;
                    }
                }
            }
        }

        let mut download_finished = false;
        let mut download_disconnected = false;
        let mut events = Vec::new();
        if let Some(rx) = &self.download_rx {
            loop {
                match rx.try_recv() {
                    Ok(ev) => events.push(ev),
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        download_disconnected = true;
                        break;
                    }
                }
            }
        }
        for ev in events {
            match ev {
                DownloadEvent::Progress(progress) => {
                    if let UpdateStatus::Downloading {
                        progress: current, ..
                    } = &mut self.status
                    {
                        *current = progress;
                    }
                }
                DownloadEvent::Verifying => {
                    if let UpdateStatus::Downloading { info, .. } = &self.status {
                        self.status = UpdateStatus::Verifying { info: info.clone() };
                    }
                }
                DownloadEvent::Done(result) => {
                    download_finished = true;
                    let info = match &self.status {
                        UpdateStatus::Downloading { info, .. }
                        | UpdateStatus::Verifying { info } => Some(info.clone()),
                        _ => None,
                    };
                    if let Some(info) = info {
                        match result {
                            Ok(staged) => {
                                self.status = UpdateStatus::ReadyToInstall { info, staged };
                            }
                            Err(SelfUpdateError::Cancelled) => {
                                self.auto_install_when_ready = false;
                                self.status = UpdateStatus::Available(info);
                            }
                            Err(err) => {
                                self.auto_install_when_ready = false;
                                let can_retry = err.is_retryable();
                                self.status = UpdateStatus::Error {
                                    message: err.user_message(),
                                    retry_info: can_retry.then_some(info),
                                    can_retry,
                                };
                            }
                        }
                    }
                }
            }
        }
        if download_disconnected && !download_finished {
            download_finished = true;
            self.auto_install_when_ready = false;
            let info = match &self.status {
                UpdateStatus::Downloading { info, .. } | UpdateStatus::Verifying { info } => {
                    Some(info.clone())
                }
                _ => None,
            };
            if let Some(info) = info {
                self.status = UpdateStatus::Error {
                    message: "Update download stopped unexpectedly. Click to try again."
                        .to_string(),
                    retry_info: Some(info),
                    can_retry: true,
                };
            }
        }
        if download_finished {
            self.download_rx = None;
            self.download_cancel = None;
            if let Some(handle) = self.download_handle.take() {
                let _ = handle.join();
            }
        }
    }
}

fn send_event(ctx: &egui::Context, tx: &Sender<UpdateEvent>, ev: UpdateEvent) {
    let _ = tx.send(ev);
    ctx.request_repaint();
}

fn worker_loop(ctx: egui::Context, rx: Receiver<UpdateCmd>, tx: Sender<UpdateEvent>) {
    while let Ok(cmd) = rx.recv() {
        let agent = build_http_agent();
        match cmd {
            UpdateCmd::Check { manual } => {
                send_event(&ctx, &tx, UpdateEvent::Checking { manual });
                match fetch_latest_release(&agent, CURRENT_VERSION) {
                    Ok(CheckResult::UpToDate) => {
                        send_event(&ctx, &tx, UpdateEvent::UpToDate);
                    }
                    Ok(CheckResult::Available(info)) => {
                        send_event(&ctx, &tx, UpdateEvent::Available { info });
                    }
                    Err(_) => {
                        send_event(&ctx, &tx, UpdateEvent::CheckFailed { manual });
                    }
                }
            }
        }
    }
}

fn build_http_config() -> ureq::config::Config {
    // Pure-Rust TLS via ring (zero aws-lc / OpenSSL / native-tls on macOS).
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::Rustls)
        .root_certs(ureq::tls::RootCerts::WebPki)
        .unversioned_rustls_crypto_provider(provider)
        .build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_resolve(Some(Duration::from_secs(5)))
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_send_request(Some(Duration::from_secs(10)))
        .timeout_recv_response(Some(METADATA_REQUEST_TIMEOUT))
        .timeout_per_read(Some(PER_READ_TIMEOUT))
        .timeout_recv_body(Some(METADATA_REQUEST_TIMEOUT))
        .build()
}

fn build_http_agent() -> ureq::Agent {
    build_http_config().into()
}

/// Strictly validate an HTTPS URL against the GitHub host allowlist (`api.github.com` / `github.com`).
pub fn validate_allowed_url(raw: &str) -> Result<url::Url, String> {
    let parsed = url::Url::parse(raw).map_err(|e| format!("invalid URL: {e}"))?;
    if parsed.scheme() != "https" {
        return Err(format!("disallowed scheme '{}'", parsed.scheme()));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("URL userinfo is not allowed".to_string());
    }
    // Reject explicit non-default ports (url normalizes explicit :443 to None on https).
    if parsed.port().is_some() {
        return Err("non-default port is not allowed".to_string());
    }
    match parsed.host() {
        Some(url::Host::Domain(host)) => {
            let lower = host.to_ascii_lowercase();
            if ALLOWED_HOSTS.contains(&lower.as_str()) {
                Ok(parsed)
            } else {
                Err(format!("host '{lower}' is not in allowlist"))
            }
        }
        Some(url::Host::Ipv4(_)) | Some(url::Host::Ipv6(_)) => {
            Err("IP literal hosts are not allowed".to_string())
        }
        None => Err("URL missing host".to_string()),
    }
}

/// Resolve and validate a single redirect hop from `current` to `location`.
pub fn resolve_redirect_hop(
    current: &url::Url,
    location: &str,
    hop_index: usize,
) -> Result<url::Url, String> {
    if hop_index >= MAX_REDIRECT_HOPS {
        return Err("exceeded maximum redirect hops".to_string());
    }
    let trimmed = location.trim();
    if trimmed.is_empty() {
        return Err("empty redirect location".to_string());
    }
    let next = current
        .join(trimmed)
        .map_err(|e| format!("invalid redirect URL: {e}"))?;
    validate_allowed_url(next.as_str())
}

/// Strictly validate a GitHub release URL; must start with
/// `https://github.com/Nemreaper/Nem-PvP-Coach/releases/`.
pub fn validate_release_page_url(raw: &str) -> Result<String, String> {
    if raw.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("URL contains whitespace or control characters".to_string());
    }
    let u = validate_allowed_url(raw)?;
    if u.host_str() != Some("github.com") {
        return Err("release page host must be github.com".to_string());
    }
    if !u.as_str().starts_with(RELEASES_URL_PREFIX) {
        return Err("URL does not start with expected GitHub releases prefix".to_string());
    }
    Ok(u.to_string())
}

fn sanitize_release_page_url(raw: &str, fallback_tag: Option<&str>) -> String {
    if let Ok(valid) = validate_release_page_url(raw) {
        return valid;
    }
    if let Some(tag) = fallback_tag
        && parse_release_tag(tag).is_some()
    {
        let candidate = format!("{RELEASES_URL_PREFIX}tag/{tag}");
        if let Ok(valid) = validate_release_page_url(&candidate) {
            return valid;
        }
    }
    RELEASES_PAGE_URL.to_string()
}

#[derive(Debug, PartialEq, Eq)]
enum FetchError {
    Network,
}

fn is_retryable_read_timeout(err: &io::Error) -> bool {
    if matches!(
        err.kind(),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
    ) {
        return true;
    }
    err.get_ref()
        .and_then(|e| e.downcast_ref::<ureq::Error>())
        .is_some_and(|e| matches!(e, ureq::Error::Timeout(ureq::Timeout::PerRead)))
}

fn get_with_validated_redirects(
    agent: &ureq::Agent,
    initial_url: &str,
    accept_github_json: bool,
    deadline: Instant,
) -> Result<ureq::http::Response<ureq::Body>, FetchError> {
    let mut current = validate_allowed_url(initial_url).map_err(|_| FetchError::Network)?;
    let user_agent = format!("Nem-PvP-Coach/{CURRENT_VERSION}");

    for hop in 0..=MAX_REDIRECT_HOPS {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(FetchError::Network);
        }
        let mut req = agent
            .get(current.as_str())
            .header("User-Agent", &user_agent)
            .config()
            .timeout_per_call(Some(remaining))
            .build();
        if accept_github_json && current.host_str() == Some("api.github.com") {
            req = req.header("Accept", "application/vnd.github+json");
        }
        let resp = req.call().map_err(|_| FetchError::Network)?;
        let status = resp.status().as_u16();
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            let loc = resp
                .headers()
                .get("location")
                .and_then(|v| v.to_str().ok())
                .ok_or(FetchError::Network)?;
            current = resolve_redirect_hop(&current, loc, hop).map_err(|_| FetchError::Network)?;
            continue;
        }
        if status == 200 {
            return Ok(resp);
        }
        return Err(FetchError::Network);
    }
    Err(FetchError::Network)
}

fn read_bounded_bytes<R: Read>(
    mut reader: R,
    max_bytes: u64,
    deadline: Instant,
) -> Result<Vec<u8>, FetchError> {
    let mut out = Vec::new();
    let mut buf = [0u8; 8 * 1024];
    loop {
        if Instant::now() >= deadline {
            return Err(FetchError::Network);
        }
        let n = match reader.read(&mut buf) {
            Ok(n) => n,
            Err(err) if is_retryable_read_timeout(&err) => {
                if Instant::now() >= deadline {
                    return Err(FetchError::Network);
                }
                continue;
            }
            Err(_) => return Err(FetchError::Network),
        };
        if n == 0 {
            break;
        }
        let next_len = (out.len() as u64).saturating_add(n as u64);
        if next_len > max_bytes {
            return Err(FetchError::Network);
        }
        out.extend_from_slice(&buf[..n]);
    }
    Ok(out)
}

#[derive(Deserialize)]
struct GhRelease {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    assets: Vec<ReleaseAsset>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum CheckResult {
    UpToDate,
    Available(ReleaseInfo),
}

fn extract_summary(body: Option<&str>) -> String {
    let Some(body) = body else {
        return String::new();
    };
    for line in body.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let cleaned = trimmed.trim_start_matches(['#', '-', '*', '>', ' ']).trim();
        if cleaned.is_empty() {
            continue;
        }
        let mut s = cleaned.to_string();
        if s.chars().count() > 120 {
            s = s.chars().take(119).collect::<String>() + "…";
        }
        return s;
    }
    String::new()
}

/// Parse a GitHub `/releases/latest` payload against `current_version`.
pub fn parse_release_json(bytes: &[u8], current_version: &str) -> Result<CheckResult, String> {
    let current = parse_version(current_version)
        .ok_or_else(|| format!("invalid current version '{current_version}'"))?;
    let rel: GhRelease =
        serde_json::from_slice(bytes).map_err(|e| format!("invalid release JSON: {e}"))?;
    if rel.draft || rel.prerelease {
        return Ok(CheckResult::UpToDate);
    }
    let Some(latest) = parse_release_tag(&rel.tag_name) else {
        return Ok(CheckResult::UpToDate);
    };
    if latest <= current {
        return Ok(CheckResult::UpToDate);
    }
    let ver_str = latest.to_string();
    let release_url = sanitize_release_page_url(&rel.html_url, Some(&rel.tag_name));
    Ok(CheckResult::Available(ReleaseInfo {
        version: ver_str,
        tag: rel.tag_name,
        release_url,
        summary: extract_summary(rel.body.as_deref()),
        assets: rel.assets,
    }))
}

fn fetch_latest_release(
    agent: &ureq::Agent,
    current_version: &str,
) -> Result<CheckResult, FetchError> {
    let deadline = Instant::now() + METADATA_REQUEST_TIMEOUT;
    let resp = get_with_validated_redirects(agent, RELEASES_API_URL, true, deadline)?;
    let bytes = read_bounded_bytes(resp.into_body().into_reader(), MAX_METADATA_BYTES, deadline)?;
    parse_release_json(&bytes, current_version).map_err(|_| FetchError::Network)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_parsing_and_comparison() {
        assert_eq!(
            parse_version("0.4.0"),
            Some(SemVer {
                major: 0,
                minor: 4,
                patch: 0
            })
        );
        assert_eq!(parse_release_tag("v1.2.10"), parse_version("1.2.10"));
        assert!(parse_version("0.4.0") > parse_version("0.3.9"));
        assert!(parse_version("1.0.0") > parse_version("0.99.99"));
        assert!(parse_version("0.3.0") == parse_version("0.3.0"));

        for bad in [
            "",
            "v0.4.0",
            "0.4",
            "0.4.0.1",
            "0.4.0-rc1",
            "0.4.0+build",
            "01.2.3",
            "0.02.3",
            "0.2.03",
            "a.b.c",
        ] {
            assert_eq!(parse_version(bad), None, "expected reject for {bad:?}");
        }
        assert_eq!(parse_release_tag("0.4.0"), None);
        assert_eq!(parse_release_tag("v0.4.0-beta.1"), None);
    }

    #[test]
    fn release_json_rejects_draft_prerelease_older_equal_and_malformed() {
        let valid = br###"{
            "tag_name": "v0.4.0",
            "draft": false,
            "prerelease": false,
            "html_url": "https://github.com/Nemreaper/Nem-PvP-Coach/releases/tag/v0.4.0",
            "body": "## Highlights\n- Faster combat log review."
        }"###;
        let res = parse_release_json(valid, "0.3.0").unwrap();
        match res {
            CheckResult::Available(info) => {
                assert_eq!(info.version, "0.4.0");
                assert_eq!(info.tag, "v0.4.0");
                assert_eq!(
                    info.release_url,
                    "https://github.com/Nemreaper/Nem-PvP-Coach/releases/tag/v0.4.0"
                );
                assert_eq!(info.summary, "Highlights");
            }
            other => panic!("expected Available, got {other:?}"),
        }

        // Equal and older versions return UpToDate.
        assert_eq!(
            parse_release_json(valid, "0.4.0").unwrap(),
            CheckResult::UpToDate
        );
        assert_eq!(
            parse_release_json(valid, "0.5.0").unwrap(),
            CheckResult::UpToDate
        );

        // Draft and prerelease return UpToDate.
        let draft = br#"{"tag_name":"v0.5.0","draft":true,"prerelease":false,"html_url":"https://github.com/Nemreaper/Nem-PvP-Coach/releases/tag/v0.5.0"}"#;
        assert_eq!(
            parse_release_json(draft, "0.3.0").unwrap(),
            CheckResult::UpToDate
        );

        let pre = br#"{"tag_name":"v0.5.0","draft":false,"prerelease":true,"html_url":"https://github.com/Nemreaper/Nem-PvP-Coach/releases/tag/v0.5.0"}"#;
        assert_eq!(
            parse_release_json(pre, "0.3.0").unwrap(),
            CheckResult::UpToDate
        );

        // Malformed tag returns UpToDate; malformed JSON returns Err.
        let bad_tag = br#"{"tag_name":"v0.5.0-rc1","draft":false,"prerelease":false}"#;
        assert_eq!(
            parse_release_json(bad_tag, "0.3.0").unwrap(),
            CheckResult::UpToDate
        );
        assert!(parse_release_json(b"{not json", "0.3.0").is_err());

        // Spoofed html_url falls back to canonical tag URL on GitHub.
        let spoofed = br#"{
            "tag_name": "v0.5.0",
            "draft": false,
            "prerelease": false,
            "html_url": "https://evil.example/Nemreaper/Nem-PvP-Coach/releases/tag/v0.5.0"
        }"#;
        match parse_release_json(spoofed, "0.4.0").unwrap() {
            CheckResult::Available(info) => {
                assert_eq!(
                    info.release_url,
                    "https://github.com/Nemreaper/Nem-PvP-Coach/releases/tag/v0.5.0"
                );
            }
            other => panic!("expected Available, got {other:?}"),
        }
    }

    #[test]
    fn url_and_redirect_validation_blocks_ssrf_and_allows_github_api() {
        for ok in [
            "https://api.github.com/repos/Nemreaper/Nem-PvP-Coach/releases/latest",
            "https://github.com/Nemreaper/Nem-PvP-Coach/releases/tag/v0.4.0",
            "https://github.com:443/Nemreaper/Nem-PvP-Coach/releases/latest",
        ] {
            assert!(validate_allowed_url(ok).is_ok(), "should allow {ok}");
        }

        for bad in [
            "http://api.github.com/repos/Nemreaper/Nem-PvP-Coach/releases/latest",
            "file:///C:/Windows/System32/calc.exe",
            "https://user:pass@github.com/Nemreaper/Nem-PvP-Coach/releases/latest",
            "https://github.com:8443/Nemreaper/Nem-PvP-Coach/releases/latest",
            "https://127.0.0.1/latest",
            "https://[::1]/latest",
            "https://evil.example/latest",
            "https://github.com.evil.example/latest",
            "https://objects.githubusercontent.com/file.zip",
            "https://release-assets.githubusercontent.com/file.zip",
        ] {
            assert!(validate_allowed_url(bad).is_err(), "should reject {bad}");
        }

        let start = validate_allowed_url(RELEASES_API_URL).unwrap();
        assert!(
            resolve_redirect_hop(&start, "/repos/Nemreaper/Nem-PvP-Coach/releases/1", 0).is_ok()
        );
        assert!(resolve_redirect_hop(&start, "https://evil.example/steal", 0).is_err());
        assert!(resolve_redirect_hop(&start, "http://github.com/downgrade", 0).is_err());
        assert!(resolve_redirect_hop(&start, "/too-many-hops", MAX_REDIRECT_HOPS).is_err());
    }

    #[test]
    fn github_release_url_validation_is_strict() {
        assert!(
            validate_release_page_url(
                "https://github.com/Nemreaper/Nem-PvP-Coach/releases/tag/v0.4.0"
            )
            .is_ok()
        );
        assert!(
            validate_release_page_url("https://github.com/Nemreaper/Nem-PvP-Coach/releases/latest")
                .is_ok()
        );

        for bad in [
            "https://github.com/Nemreaper/Nem-PvP-Coach/releases",
            "https://github.com/Nemreaper/Nem-PvP-Coach/releases-evil/tag/v0.4.0",
            "https://github.com/OtherUser/Nem-PvP-Coach/releases/tag/v0.4.0",
            "https://api.github.com/Nemreaper/Nem-PvP-Coach/releases/tag/v0.4.0",
            "http://github.com/Nemreaper/Nem-PvP-Coach/releases/tag/v0.4.0",
            "https://github.com/Nemreaper/Nem-PvP-Coach/releases/tag/v0.4.0\n--flag",
        ] {
            assert!(
                validate_release_page_url(bad).is_err(),
                "should reject release URL {bad:?}"
            );
            assert_eq!(sanitize_release_page_url(bad, None), RELEASES_PAGE_URL);
        }
    }

    #[test]
    fn http_config_sets_per_read_timeout_and_enforces_64kib_cap() {
        let cfg = build_http_config();
        assert_eq!(cfg.timeout_per_read(), Some(PER_READ_TIMEOUT));
        assert_eq!(cfg.max_redirects(), 0);

        let small = vec![b'a'; 1024];
        let deadline = Instant::now() + Duration::from_secs(5);
        assert_eq!(
            read_bounded_bytes(io::Cursor::new(&small), MAX_METADATA_BYTES, deadline)
                .unwrap()
                .len(),
            1024
        );

        let oversized = vec![b'a'; (MAX_METADATA_BYTES as usize) + 1];
        assert_eq!(
            read_bounded_bytes(io::Cursor::new(&oversized), MAX_METADATA_BYTES, deadline),
            Err(FetchError::Network)
        );
    }

    #[test]
    fn breakit_cat6_network_errors_timeouts_truncated_bodies_and_updater_states() {
        use std::io::Write;
        use std::net::TcpListener;

        // 1) read_bounded_bytes: retryable timeout past deadline returns FetchError::Network without hanging
        struct AlwaysTimeoutReader;
        impl Read for AlwaysTimeoutReader {
            fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
                std::thread::sleep(Duration::from_millis(15));
                Err(io::Error::new(io::ErrorKind::TimedOut, "simulated timeout"))
            }
        }
        let short_deadline = Instant::now() + Duration::from_millis(40);
        assert_eq!(
            read_bounded_bytes(AlwaysTimeoutReader, MAX_METADATA_BYTES, short_deadline),
            Err(FetchError::Network)
        );

        // 2) read_bounded_bytes: non-retryable connection reset returns FetchError::Network immediately
        struct ResetReader;
        impl Read for ResetReader {
            fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::new(
                    io::ErrorKind::ConnectionReset,
                    "connection reset by peer",
                ))
            }
        }
        assert_eq!(
            read_bounded_bytes(
                ResetReader,
                MAX_METADATA_BYTES,
                Instant::now() + Duration::from_secs(2)
            ),
            Err(FetchError::Network)
        );

        // 3) Local mock HTTP server via TcpListener testing connection refused, 404, 429, 500,
        //    truncated body, and oversized (>64 KiB) response with build_http_agent().
        let agent = build_http_agent();

        // 3a) Connection refused (bind then drop)
        let closed_port = {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let refused_url = format!("http://127.0.0.1:{closed_port}/latest");
        assert!(agent.get(&refused_url).call().is_err());

        // 3b) HTTP 404, 429, 500 status codes
        for code in [404u16, 429, 500] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let handle = std::thread::spawn(move || {
                if let Ok((mut stream, _)) = listener.accept() {
                    let mut req_buf = [0u8; 1024];
                    let _ = stream.read(&mut req_buf);
                    let resp = format!(
                        "HTTP/1.1 {code} Err\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}"
                    );
                    let _ = stream.write_all(resp.as_bytes());
                }
            });
            let url = format!("http://127.0.0.1:{port}/latest");
            let resp = agent.get(&url).call().unwrap();
            assert_eq!(resp.status().as_u16(), code);
            handle.join().unwrap();
        }

        // 3c) Truncated HTTP body (Content-Length: 200, closes after 15 bytes) -> JSON parse fails
        {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let handle = std::thread::spawn(move || {
                if let Ok((mut stream, _)) = listener.accept() {
                    let mut req_buf = [0u8; 1024];
                    let _ = stream.read(&mut req_buf);
                    let resp = "HTTP/1.1 200 OK\r\nContent-Length: 200\r\nConnection: close\r\n\r\n{\"tag_name\":\"v9";
                    let _ = stream.write_all(resp.as_bytes());
                }
            });
            let url = format!("http://127.0.0.1:{port}/latest");
            let resp = agent.get(&url).call().unwrap();
            let deadline = Instant::now() + Duration::from_secs(2);
            let read_res =
                read_bounded_bytes(resp.into_body().into_reader(), MAX_METADATA_BYTES, deadline);
            if let Ok(bytes) = read_res {
                assert!(parse_release_json(&bytes, "0.9.0").is_err());
            }
            handle.join().unwrap();
        }

        // 3d) Oversized HTTP response (> 64 KiB) -> rejected by read_bounded_bytes
        {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let handle = std::thread::spawn(move || {
                if let Ok((mut stream, _)) = listener.accept() {
                    let mut req_buf = [0u8; 1024];
                    let _ = stream.read(&mut req_buf);
                    let big = vec![b'x'; (MAX_METADATA_BYTES as usize) + 1024];
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        big.len()
                    );
                    let _ = stream.write_all(hdr.as_bytes());
                    let _ = stream.write_all(&big);
                }
            });
            let url = format!("http://127.0.0.1:{port}/latest");
            let resp = agent.get(&url).call().unwrap();
            let deadline = Instant::now() + Duration::from_secs(2);
            assert_eq!(
                read_bounded_bytes(resp.into_body().into_reader(), MAX_METADATA_BYTES, deadline),
                Err(FetchError::Network)
            );
            handle.join().unwrap();
        }

        // 4) Wrong/malformed version tags & u64 overflow tag
        for bad_tag in [
            r#"{"tag_name":""}"#,
            r#"{"tag_name":"not-a-version"}"#,
            r#"{"tag_name":"v99999999999999999999999999999.0.0"}"#,
            r#"{"tag_name":"v1.2"}"#,
        ] {
            assert_eq!(
                parse_release_json(bad_tag.as_bytes(), "0.9.0").unwrap(),
                CheckResult::UpToDate
            );
        }
        assert!(parse_release_json(br#"{"no_tag":true}"#, "0.9.0").is_err());
    }

    #[test]
    fn spawn_failure_degrades_gracefully_and_start_check_reports_error() {
        let ctx = egui::Context::default();
        let mut updater = Updater::spawn_with(ctx, true, |_task| {
            Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "simulated OS thread limit",
            ))
        });

        // Failed startup spawn does not panic and does not leave auto-check stuck in Checking.
        assert_eq!(updater.status, UpdateStatus::Idle);
        assert!(updater.pill_text().is_none());

        // Manual check against unspawned worker transitions to Error (never stuck in Checking).
        updater.start_check(true);
        assert_eq!(
            updater.status,
            UpdateStatus::Error {
                message: ERR_OFFLINE_CHECK.to_string(),
                retry_info: None,
                can_retry: true,
            }
        );
        assert_eq!(updater.pill_text().as_deref(), Some(BTN_RETRY_UPDATE));

        // Subsequent retries are not permanently blocked.
        updater.start_check(true);
        assert!(matches!(updater.status, UpdateStatus::Error { .. }));
    }

    #[test]
    fn dead_worker_send_failure_transitions_to_error_and_allows_retry() {
        let ctx = egui::Context::default();
        // Spawner succeeds, but immediately drops the worker closure so the channel disconnects.
        let mut updater = Updater::spawn_with(ctx, false, |task| {
            drop(task);
            std::thread::Builder::new().spawn(|| {})
        });
        assert_eq!(updater.status, UpdateStatus::Idle);

        // Non-manual check against a dead worker records Error.
        updater.start_check(false);
        assert_eq!(
            updater.status,
            UpdateStatus::Error {
                message: ERR_OFFLINE_CHECK.to_string(),
                retry_info: None,
                can_retry: true,
            }
        );

        // Subsequent manual retry is allowed (not blocked by a stuck Checking state).
        updater.start_check(true);
        assert_eq!(
            updater.status,
            UpdateStatus::Error {
                message: ERR_OFFLINE_CHECK.to_string(),
                retry_info: None,
                can_retry: true,
            }
        );
    }

    #[test]
    fn self_update_config_and_release_assets_wire_exact_pvp_coach_contract() {
        let data_dir = PathBuf::from("custom-data-dir");
        let rel_cli = PathBuf::from("relative-cli-data");
        let cfg = pvp_coach_self_update_config(data_dir.clone(), Some(&rel_cli));
        assert_eq!(cfg.repo_name, "Nem-PvP-Coach");
        assert_eq!(cfg.app_display_name, "Nem PvP Coach");
        assert_eq!(
            cfg.expected_asset_name(TargetPlatform::Windows, "0.9.6")
                .as_deref(),
            Some("Nem-PvP-Coach-v0.9.6-windows-x64.zip")
        );
        assert_eq!(
            cfg.expected_asset_name(TargetPlatform::MacOs, "0.9.6")
                .as_deref(),
            Some("Nem-PvP-Coach-v0.9.6-macos-universal.zip")
        );
        assert_eq!(
            cfg.expected_asset_name(TargetPlatform::Other, "0.9.6"),
            None
        );
        assert_eq!(cfg.windows_primary_exe, "NemPvPCoach.exe");
        assert!(cfg.windows_companion_exes.is_empty());
        assert_eq!(cfg.macos_app_bundle, "Nem PvP Coach.app");
        assert_eq!(cfg.macos_primary_exe, "NemPvPCoach");
        assert_eq!(cfg.data_dir, data_dir);
        assert_eq!(cfg.user_agent, format!("Nem-PvP-Coach/{CURRENT_VERSION}"));

        // Relative --data-dir is absolutized; None yields empty relaunch_args.
        assert_eq!(cfg.relaunch_args.len(), 2);
        assert_eq!(cfg.relaunch_args[0], "--data-dir");
        let relaunch_path = PathBuf::from(&cfg.relaunch_args[1]);
        assert!(
            relaunch_path.is_absolute(),
            "relaunch --data-dir must be absolutized: {:?}",
            relaunch_path
        );
        assert!(relaunch_path.ends_with("relative-cli-data"));
        assert!(build_relaunch_args(None).is_empty());

        // Release JSON deserializes assets including optional GitHub API digest.
        let payload = br###"{
            "tag_name": "v0.9.6",
            "draft": false,
            "prerelease": false,
            "html_url": "https://github.com/Nemreaper/Nem-PvP-Coach/releases/tag/v0.9.6",
            "body": "## Release\n- In-app updater.",
            "assets": [
                {
                    "name": "Nem-PvP-Coach-v0.9.6-windows-x64.zip",
                    "browser_download_url": "https://github.com/Nemreaper/Nem-PvP-Coach/releases/download/v0.9.6/Nem-PvP-Coach-v0.9.6-windows-x64.zip",
                    "size": 5242880,
                    "digest": "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
                }
            ]
        }"###;
        match parse_release_json(payload, "0.9.5").unwrap() {
            CheckResult::Available(info) => {
                assert_eq!(info.version, "0.9.6");
                assert_eq!(info.assets.len(), 1);
                assert_eq!(info.assets[0].name, "Nem-PvP-Coach-v0.9.6-windows-x64.zip");
                assert_eq!(info.assets[0].size, 5_242_880);
                assert_eq!(
                    info.assets[0].digest.as_deref(),
                    Some("sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")
                );
            }
            other => panic!("expected Available, got {other:?}"),
        }
    }

    #[test]
    fn finish_install_error_honors_is_retryable_and_disconnected_download_recovers() {
        use crate::self_update::UnrestoredBackup;

        let ctx = egui::Context::default();
        let mut updater = Updater::spawn(ctx, false);
        let info = ReleaseInfo {
            version: "0.9.6".into(),
            tag: "v0.9.6".into(),
            release_url: "https://github.com/Nemreaper/Nem-PvP-Coach/releases/tag/v0.9.6".into(),
            summary: "Self-updater.".into(),
            assets: Vec::new(),
        };

        // Non-retryable RollbackFailed disables retry, lists all unrestored paths, and never claims intact.
        let rb = SelfUpdateError::RollbackFailed {
            backup_path: PathBuf::from("NemPvPCoach.exe.old"),
            target_path: PathBuf::from("NemPvPCoach.exe"),
            cause: "locked".into(),
            additional_failures: vec![UnrestoredBackup {
                backup_path: PathBuf::from("extra.exe.old"),
                target_path: PathBuf::from("extra.exe"),
                cause: "locked".into(),
            }],
        };
        assert!(!rb.is_retryable());
        updater.finish_install_error(info.clone(), rb);
        match &updater.status {
            UpdateStatus::Error {
                message,
                retry_info,
                can_retry,
                ..
            } => {
                assert!(!can_retry, "RollbackFailed must not be retryable");
                assert!(retry_info.is_none());
                assert!(message.contains("NemPvPCoach.exe.old"), "{message}");
                assert!(message.contains("extra.exe.old"), "{message}");
                assert!(
                    !message.to_ascii_lowercase().contains("intact"),
                    "RollbackFailed must not claim previous version is intact: {message}"
                );
            }
            other => panic!("expected Error, got {other:?}"),
        }

        // Retryable SwapFailed keeps can_retry = true and retry_info = Some.
        let swap = SelfUpdateError::SwapFailed("access denied".into());
        assert!(swap.is_retryable());
        updater.finish_install_error(info.clone(), swap);
        match &updater.status {
            UpdateStatus::Error {
                retry_info,
                can_retry,
                ..
            } => {
                assert!(*can_retry);
                assert!(retry_info.is_some());
            }
            other => panic!("expected Error, got {other:?}"),
        }

        // F6: Disconnected download channel transitions Downloading -> retryable Error instead of hanging.
        let (dl_tx, dl_rx) = channel::<DownloadEvent>();
        drop(dl_tx);
        updater.download_rx = Some(dl_rx);
        updater.status = UpdateStatus::Downloading {
            info: info.clone(),
            progress: DownloadProgress {
                downloaded_bytes: 1024,
                total_bytes: Some(4096),
            },
        };
        updater.poll();
        match &updater.status {
            UpdateStatus::Error {
                message,
                retry_info,
                can_retry,
                ..
            } => {
                assert!(message.contains("stopped unexpectedly"), "{message}");
                assert!(*can_retry);
                assert!(retry_info.is_some());
            }
            other => panic!("expected Error after disconnect, got {other:?}"),
        }
        assert!(updater.download_rx.is_none());
        updater.shutdown_check_worker();
    }

    #[test]
    fn windows_shell_icon_cache_refresh_constants_and_desktop_launcher_do_not_panic() {
        use crate::self_update::Launcher;

        #[cfg(windows)]
        {
            assert_eq!(SHCNE_ASSOCCHANGED, 0x0800_0000);
            assert_eq!(SHCNF_IDLIST, 0x0000);
        }
        notify_windows_icon_cache_refresh();
        DesktopLauncher.notify_shell_icon_cache_refresh();
    }
}
