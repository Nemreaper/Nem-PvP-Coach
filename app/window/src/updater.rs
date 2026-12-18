//! In-app HTTPS + SHA-256 auto-updater against GitHub Releases.
//!
//! Security model:
//! - Pure-Rust TLS (`ureq` + `rustls` + `ring` + `webpki-roots`).
//! - Manual hop-by-hop redirect validation (`max_redirects(0)`, max 5 hops,
//!   HTTPS-only, strict GitHub host allowlist, no userinfo/IPs/custom ports).
//! - Bounded streaming reads with cancellation checks.
//! - Mandatory fail-closed SHA-256 verification against `SHA256SUMS.txt` from the same release.
//! - Zip-slip, symlink, and zip-bomb defenses during staging extraction.
//! - Zero automatic restarts without an explicit user click.

use eframe::egui;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    ffi::OsString,
    fmt,
    fs::{self, File},
    io::{self, Cursor, Read, Seek, Write},
    path::{Component, Path, PathBuf},
    process::Command,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    time::{Duration, Instant},
};

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const RELEASES_API_URL: &str =
    "https://api.github.com/repos/Nemreaper/Nem-PvP-Coach/releases/latest";
pub const RELEASES_PAGE_URL: &str = "https://github.com/Nemreaper/Nem-PvP-Coach/releases/latest";
pub const CHECKSUMS_ASSET_NAME: &str = "SHA256SUMS.txt";

const RELEASES_URL_PREFIX: &str = "https://github.com/Nemreaper/Nem-PvP-Coach/releases";
const ALLOWED_HOSTS: &[&str] = &[
    "api.github.com",
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
];
const MAX_REDIRECT_HOPS: usize = 5;
const MAX_METADATA_BYTES: u64 = 64 * 1024;
const MAX_ZIP_BYTES: u64 = 100 * 1024 * 1024;
const MAX_EXTRACTED_BYTES: u64 = 250 * 1024 * 1024;
const MAX_EXTRACTED_FILES: usize = 4096;
const PER_READ_TIMEOUT: Duration = Duration::from_secs(2);
const METADATA_REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
const ZIP_DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(180);

// Verbatim microcopy constants (3. Publisher spec).
pub const BTN_CHECK_FOR_UPDATES: &str = "Check for updates";
pub const STATUS_CHECKING: &str = "Checking for updates…";
pub const LINK_RELEASE_NOTES: &str = "Release notes";
pub const BTN_DOWNLOAD_UPDATE: &str = "Download & Update";
pub const STATUS_DOWNLOADING: &str = "Downloading…";
pub const STATUS_VERIFYING: &str = "Verifying checksum…";
pub const BTN_CANCEL: &str = "Cancel";
pub const BTN_RETRY: &str = "Retry";
pub const BTN_OPEN_GITHUB_RELEASE: &str = "Open GitHub Release";
pub const BTN_SHOW_IN_FINDER: &str = "Show in Finder";
pub const MACOS_GATEKEEPER_NOTE: &str =
    "Note: macOS may ask for Open Anyway once on the new version.";
pub const ERR_OFFLINE_CHECK: &str =
    "Couldn't check for updates. Check your connection and try again, or open GitHub Releases.";
pub const ERR_DOWNLOAD_FAILED: &str =
    "Download failed. Check your connection and click Retry, or open GitHub Releases.";
pub const ERR_SHA256_MISMATCH: &str =
    "Update aborted: SHA-256 checksum didn't match the release manifest. Nothing was changed.";
pub const ERR_MACOS_PERMISSIONS: &str = "Couldn't replace the app in /Applications due to permissions. Click Show in Finder and drag the new app into Applications manually.";
pub const STATUS_CANCELLED: &str = "Update cancelled.";

pub fn label_pill_update(version: &str) -> String {
    format!("Update v{version}")
}

pub fn label_up_to_date(version: &str) -> String {
    format!("Up to date (v{version})")
}

pub fn label_version_available(version: &str) -> String {
    format!("Version v{version} is available.")
}

pub fn label_updating_restarting(version: &str) -> String {
    format!("Updating to v{version} and restarting…")
}

pub fn label_macos_finder_fallback(version: &str) -> String {
    format!(
        "Downloaded and verified v{version}. Drag the new app into Applications to replace the old one."
    )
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

pub fn platform_asset_name(version: &str, os: &str) -> Option<String> {
    match os {
        "windows" => Some(format!("Nem-PvP-Coach-v{version}-windows-x64.zip")),
        "macos" => Some(format!("Nem-PvP-Coach-v{version}-macos-universal.zip")),
        _ => None,
    }
}

/// Metadata for an available GitHub release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub version: String,
    pub tag: String,
    pub asset_name: String,
    pub asset_url: String,
    pub asset_size: u64,
    pub checksums_url: Option<String>,
    pub release_url: String,
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RetryAction {
    Check,
    Download(ReleaseInfo),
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
        downloaded: u64,
        total: Option<u64>,
    },
    Verifying {
        info: ReleaseInfo,
    },
    Applying {
        version: String,
    },
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    MacFinderFallback {
        version: String,
        app_path: PathBuf,
        permission_denied: bool,
    },
    Cancelled {
        info: ReleaseInfo,
    },
    Error {
        message: String,
        retry: RetryAction,
        release_url: String,
        info: Option<ReleaseInfo>,
    },
}

enum UpdateCmd {
    Check { manual: bool },
    DownloadAndApply(ReleaseInfo),
}

enum UpdateEvent {
    Checking {
        manual: bool,
    },
    UpToDate {
        manual: bool,
    },
    Available {
        info: ReleaseInfo,
        manual: bool,
    },
    CheckFailed {
        manual: bool,
    },
    DownloadProgress {
        info: ReleaseInfo,
        downloaded: u64,
        total: Option<u64>,
    },
    Verifying {
        info: ReleaseInfo,
    },
    Applying {
        version: String,
    },
    RestartReady {
        version: String,
    },
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    MacFinderFallback {
        version: String,
        app_path: PathBuf,
        permission_denied: bool,
    },
    Cancelled {
        info: ReleaseInfo,
    },
    DownloadError {
        info: ReleaseInfo,
        message: String,
    },
}

/// Owns the background updater thread handle and UI-facing update state.
pub struct Updater {
    tx: Sender<UpdateCmd>,
    rx: Receiver<UpdateEvent>,
    cancel: Arc<AtomicBool>,
    active_agent: Arc<Mutex<Option<ureq::Agent>>>,
    pub status: UpdateStatus,
    pub drawer_open: bool,
    pub snoozed_version: Option<String>,
    pub exit_at: Option<f64>,
}

impl Updater {
    pub fn spawn(ctx: egui::Context, data_dir: PathBuf, auto_check: bool) -> Self {
        let (tx, cmd_rx) = channel();
        let (ev_tx, rx) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let active_agent = Arc::new(Mutex::new(None));
        let worker_agent = Arc::clone(&active_agent);

        std::thread::Builder::new()
            .name("updater".into())
            .spawn(move || {
                worker_loop(ctx, data_dir, cmd_rx, ev_tx, worker_cancel, worker_agent);
            })
            .expect("start updater thread");

        let mut updater = Self {
            tx,
            rx,
            cancel,
            active_agent,
            status: UpdateStatus::Idle,
            drawer_open: false,
            snoozed_version: None,
            exit_at: None,
        };
        if auto_check {
            updater.start_check(false);
        }
        updater
    }

    pub fn start_check(&mut self, manual: bool) {
        if matches!(
            self.status,
            UpdateStatus::Checking { .. }
                | UpdateStatus::Downloading { .. }
                | UpdateStatus::Verifying { .. }
                | UpdateStatus::Applying { .. }
        ) {
            return;
        }
        if manual {
            self.snoozed_version = None;
        }
        self.cancel.store(false, Ordering::SeqCst);
        self.status = UpdateStatus::Checking { manual };
        let _ = self.tx.send(UpdateCmd::Check { manual });
    }

    pub fn start_download(&mut self, info: ReleaseInfo) {
        if matches!(
            self.status,
            UpdateStatus::Downloading { .. }
                | UpdateStatus::Verifying { .. }
                | UpdateStatus::Applying { .. }
        ) {
            return;
        }
        self.snoozed_version = None;
        self.drawer_open = true;
        self.cancel.store(false, Ordering::SeqCst);
        self.status = UpdateStatus::Downloading {
            total: (info.asset_size > 0).then_some(info.asset_size),
            downloaded: 0,
            info: info.clone(),
        };
        let _ = self.tx.send(UpdateCmd::DownloadAndApply(info));
    }

    pub fn cancel_active(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
        if let Ok(mut slot) = self.active_agent.lock()
            && let Some(agent) = slot.take()
        {
            agent.shutdown();
        }
    }

    pub fn snooze_current(&mut self) {
        if let UpdateStatus::Available(info) = &self.status {
            self.snoozed_version = Some(info.version.clone());
        }
        self.drawer_open = false;
    }

    pub fn dismiss_drawer(&mut self) {
        match &self.status {
            UpdateStatus::Available(_) => self.snooze_current(),
            UpdateStatus::Cancelled { info } => {
                self.status = UpdateStatus::Available(info.clone());
                self.drawer_open = false;
            }
            UpdateStatus::Error {
                info: Some(info), ..
            } => {
                self.status = UpdateStatus::Available(info.clone());
                self.drawer_open = false;
            }
            UpdateStatus::Error { info: None, .. } => {
                self.status = UpdateStatus::Idle;
                self.drawer_open = false;
            }
            UpdateStatus::MacFinderFallback { .. } => {
                self.drawer_open = false;
            }
            _ => {
                self.drawer_open = false;
            }
        }
    }

    /// Whether the top-bar update pill should be displayed.
    pub fn show_pill(&self) -> bool {
        match &self.status {
            UpdateStatus::Available(info) => {
                self.snoozed_version.as_deref() != Some(info.version.as_str())
            }
            UpdateStatus::Downloading { .. }
            | UpdateStatus::Verifying { .. }
            | UpdateStatus::Applying { .. }
            | UpdateStatus::MacFinderFallback { .. }
            | UpdateStatus::Cancelled { .. } => true,
            UpdateStatus::Error { info, .. } => info.is_some() || self.drawer_open,
            UpdateStatus::Idle | UpdateStatus::Checking { .. } | UpdateStatus::UpToDate => false,
        }
    }

    /// Label for the top-bar update pill.
    pub fn pill_text(&self) -> Option<String> {
        if !self.show_pill() {
            return None;
        }
        match &self.status {
            UpdateStatus::Available(info) | UpdateStatus::Cancelled { info } => {
                Some(label_pill_update(&info.version))
            }
            UpdateStatus::Downloading {
                downloaded, total, ..
            } => {
                if let Some(t) = *total
                    && t > 0
                {
                    let pct = ((*downloaded as f64 / t as f64) * 100.0).clamp(0.0, 100.0) as u32;
                    Some(format!("{STATUS_DOWNLOADING} {pct}%"))
                } else {
                    Some(STATUS_DOWNLOADING.to_string())
                }
            }
            UpdateStatus::Verifying { .. } => Some(STATUS_VERIFYING.to_string()),
            UpdateStatus::Applying { version }
            | UpdateStatus::MacFinderFallback { version, .. } => Some(label_pill_update(version)),
            UpdateStatus::Error { info, .. } => Some(
                info.as_ref()
                    .map(|i| label_pill_update(&i.version))
                    .unwrap_or_else(|| "Update".to_string()),
            ),
            UpdateStatus::Idle | UpdateStatus::Checking { .. } | UpdateStatus::UpToDate => None,
        }
    }

    /// Drain background events; returns an optional toast message to display.
    pub fn poll(&mut self, now: f64) -> Option<String> {
        let mut toast = None;
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                UpdateEvent::Checking { manual } => {
                    self.status = UpdateStatus::Checking { manual };
                }
                UpdateEvent::UpToDate { manual } => {
                    self.status = UpdateStatus::UpToDate;
                    if !manual {
                        self.drawer_open = false;
                    }
                }
                UpdateEvent::Available { info, manual } => {
                    let snoozed = self.snoozed_version.as_deref() == Some(info.version.as_str());
                    self.status = UpdateStatus::Available(info);
                    if manual || !snoozed && self.drawer_open {
                        self.drawer_open = true;
                    }
                }
                UpdateEvent::CheckFailed { manual } => {
                    if manual {
                        self.status = UpdateStatus::Error {
                            message: ERR_OFFLINE_CHECK.to_string(),
                            retry: RetryAction::Check,
                            release_url: RELEASES_PAGE_URL.to_string(),
                            info: None,
                        };
                        self.drawer_open = true;
                    } else {
                        // Silent startup failure: zero UI noise.
                        self.status = UpdateStatus::Idle;
                        self.drawer_open = false;
                    }
                }
                UpdateEvent::DownloadProgress {
                    info,
                    downloaded,
                    total,
                } => {
                    self.status = UpdateStatus::Downloading {
                        info,
                        downloaded,
                        total,
                    };
                }
                UpdateEvent::Verifying { info } => {
                    self.status = UpdateStatus::Verifying { info };
                }
                UpdateEvent::Applying { version } => {
                    toast = Some(label_updating_restarting(&version));
                    self.status = UpdateStatus::Applying { version };
                    self.drawer_open = true;
                }
                UpdateEvent::RestartReady { version } => {
                    toast = Some(label_updating_restarting(&version));
                    self.status = UpdateStatus::Applying { version };
                    self.drawer_open = true;
                    self.exit_at = Some(now + 0.15);
                }
                UpdateEvent::MacFinderFallback {
                    version,
                    app_path,
                    permission_denied,
                } => {
                    self.status = UpdateStatus::MacFinderFallback {
                        version,
                        app_path,
                        permission_denied,
                    };
                    self.drawer_open = true;
                }
                UpdateEvent::Cancelled { info } => {
                    self.status = UpdateStatus::Cancelled { info };
                    self.drawer_open = true;
                }
                UpdateEvent::DownloadError { info, message } => {
                    let release_url = info.release_url.clone();
                    self.status = UpdateStatus::Error {
                        message,
                        retry: RetryAction::Download(info.clone()),
                        release_url,
                        info: Some(info),
                    };
                    self.drawer_open = true;
                }
            }
        }
        toast
    }
}

fn send_event(ctx: &egui::Context, tx: &Sender<UpdateEvent>, ev: UpdateEvent) {
    let _ = tx.send(ev);
    ctx.request_repaint();
}

struct ActiveAgentGuard<'a> {
    slot: &'a Mutex<Option<ureq::Agent>>,
}

impl Drop for ActiveAgentGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.slot.lock() {
            *guard = None;
        }
    }
}

fn worker_loop(
    ctx: egui::Context,
    data_dir: PathBuf,
    rx: Receiver<UpdateCmd>,
    tx: Sender<UpdateEvent>,
    cancel: Arc<AtomicBool>,
    active_agent: Arc<Mutex<Option<ureq::Agent>>>,
) {
    while let Ok(cmd) = rx.recv() {
        let agent = build_http_agent();
        if let Ok(mut slot) = active_agent.lock() {
            *slot = Some(agent.clone());
        }
        let _guard = ActiveAgentGuard {
            slot: &active_agent,
        };
        match cmd {
            UpdateCmd::Check { manual } => {
                send_event(&ctx, &tx, UpdateEvent::Checking { manual });
                match fetch_latest_release(&agent, CURRENT_VERSION, std::env::consts::OS, &cancel) {
                    Ok(CheckResult::UpToDate) => {
                        send_event(&ctx, &tx, UpdateEvent::UpToDate { manual });
                    }
                    Ok(CheckResult::Available(info)) => {
                        send_event(&ctx, &tx, UpdateEvent::Available { info, manual });
                    }
                    Err(_) => {
                        send_event(&ctx, &tx, UpdateEvent::CheckFailed { manual });
                    }
                }
            }
            UpdateCmd::DownloadAndApply(info) => {
                run_download_and_apply(&ctx, &agent, &data_dir, &info, &tx, &cancel);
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
        .timeout_recv_body(Some(ZIP_DOWNLOAD_TIMEOUT))
        .build()
}

fn build_http_agent() -> ureq::Agent {
    build_http_config().into()
}

/// Strictly validate an HTTPS URL against the GitHub host allowlist.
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

fn sanitize_release_page_url(raw: &str) -> String {
    if let Ok(u) = validate_allowed_url(raw)
        && u.as_str().starts_with(RELEASES_URL_PREFIX)
        && !u.as_str().chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return u.to_string();
    }
    RELEASES_PAGE_URL.to_string()
}

/// Open a validated GitHub Release URL in the system default browser (no shell invocation).
pub fn open_release_url(url: &str) {
    let safe = sanitize_release_page_url(url);
    #[cfg(windows)]
    let mut cmd = Command::new("explorer");
    #[cfg(target_os = "macos")]
    let mut cmd = Command::new("open");
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = Command::new("xdg-open");
    let _ = cmd.arg(safe).spawn();
}

/// Reveal an extracted `.app` bundle in Finder on macOS (or open parent folder elsewhere).
pub fn reveal_in_finder(path: &Path) {
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("open").arg("-R").arg(path).spawn();
    }
    #[cfg(not(target_os = "macos"))]
    {
        let target = path.parent().unwrap_or(path);
        crate::paths::open_folder(target);
    }
}

#[derive(Debug, PartialEq, Eq)]
enum FetchError {
    Cancelled,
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
    cancel: &AtomicBool,
) -> Result<ureq::http::Response<ureq::Body>, FetchError> {
    let mut current = validate_allowed_url(initial_url).map_err(|_| FetchError::Network)?;
    let user_agent = format!("Nem-PvP-Coach/{CURRENT_VERSION}");

    for hop in 0..=MAX_REDIRECT_HOPS {
        if cancel.load(Ordering::Relaxed) {
            return Err(FetchError::Cancelled);
        }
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
        let resp = match req.call() {
            Ok(r) => r,
            Err(_) => {
                if cancel.load(Ordering::Relaxed) {
                    return Err(FetchError::Cancelled);
                }
                return Err(FetchError::Network);
            }
        };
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
    reader: R,
    max_bytes: u64,
    deadline: Instant,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, FetchError> {
    read_stream_to_vec(reader, max_bytes, None, deadline, cancel, |_| {})
}

fn read_stream_to_vec<R: Read, F: FnMut(u64)>(
    mut reader: R,
    max_bytes: u64,
    capacity_hint: Option<u64>,
    deadline: Instant,
    cancel: &AtomicBool,
    mut on_progress: F,
) -> Result<Vec<u8>, FetchError> {
    let initial_cap = capacity_hint
        .map(|len| len.min(max_bytes).min(1024 * 1024) as usize)
        .unwrap_or(0);
    let mut out = Vec::with_capacity(initial_cap);
    let mut buf = [0u8; 32 * 1024];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(FetchError::Cancelled);
        }
        if Instant::now() >= deadline {
            return Err(FetchError::Network);
        }
        let n = match reader.read(&mut buf) {
            Ok(n) => n,
            Err(err) if is_retryable_read_timeout(&err) => {
                if cancel.load(Ordering::Relaxed) {
                    return Err(FetchError::Cancelled);
                }
                if Instant::now() >= deadline {
                    return Err(FetchError::Network);
                }
                continue;
            }
            Err(_) => {
                if cancel.load(Ordering::Relaxed) {
                    return Err(FetchError::Cancelled);
                }
                return Err(FetchError::Network);
            }
        };
        if n == 0 {
            break;
        }
        let next_len = (out.len() as u64).saturating_add(n as u64);
        if next_len > max_bytes {
            return Err(FetchError::Network);
        }
        out.extend_from_slice(&buf[..n]);
        on_progress(next_len);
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
    assets: Vec<GhAsset>,
}

#[derive(Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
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
        let cleaned = trimmed
            .trim_start_matches(['#', '-', '*', '>', ' '])
            .trim();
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

/// Parse a GitHub `/releases/latest` payload against `current_version` and `target_os`.
pub fn parse_release_json(
    bytes: &[u8],
    current_version: &str,
    target_os: &str,
) -> Result<CheckResult, String> {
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
    let Some(expected_asset) = platform_asset_name(&ver_str, target_os) else {
        return Ok(CheckResult::UpToDate);
    };
    let Some(asset) = rel.assets.iter().find(|a| a.name == expected_asset) else {
        return Ok(CheckResult::UpToDate);
    };
    validate_allowed_url(&asset.browser_download_url)?;
    let checksums_url = match rel.assets.iter().find(|a| a.name == CHECKSUMS_ASSET_NAME) {
        Some(c) => {
            validate_allowed_url(&c.browser_download_url)?;
            Some(c.browser_download_url.clone())
        }
        None => None,
    };
    Ok(CheckResult::Available(ReleaseInfo {
        version: ver_str,
        tag: rel.tag_name,
        asset_name: asset.name.clone(),
        asset_url: asset.browser_download_url.clone(),
        asset_size: asset.size,
        checksums_url,
        release_url: sanitize_release_page_url(&rel.html_url),
        summary: extract_summary(rel.body.as_deref()),
    }))
}

fn fetch_latest_release(
    agent: &ureq::Agent,
    current_version: &str,
    target_os: &str,
    cancel: &AtomicBool,
) -> Result<CheckResult, FetchError> {
    let deadline = Instant::now() + METADATA_REQUEST_TIMEOUT;
    let resp = get_with_validated_redirects(agent, RELEASES_API_URL, true, deadline, cancel)?;
    let bytes = read_bounded_bytes(
        resp.into_body().into_reader(),
        MAX_METADATA_BYTES,
        deadline,
        cancel,
    )?;
    parse_release_json(&bytes, current_version, target_os).map_err(|_| FetchError::Network)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChecksumError {
    MissingAsset,
    MalformedHash,
    ConflictingEntries,
    Mismatch,
    Cancelled,
}

fn decode_hex_64(hex: &str) -> Result<[u8; 32], ChecksumError> {
    let bytes = hex.as_bytes();
    if bytes.len() != 64 || !bytes.iter().all(|b| b.is_ascii_hexdigit()) {
        return Err(ChecksumError::MalformedHash);
    }
    let mut out = [0u8; 32];
    for i in 0..32 {
        let hi = hex_nibble(bytes[i * 2]).ok_or(ChecksumError::MalformedHash)?;
        let lo = hex_nibble(bytes[i * 2 + 1]).ok_or(ChecksumError::MalformedHash)?;
        out[i] = (hi << 4) | lo;
    }
    Ok(out)
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn is_valid_manifest_filename(name: &str) -> bool {
    if name.is_empty() || name == "." || name == ".." {
        return false;
    }
    if name.chars().any(|c| {
        c.is_whitespace()
            || c.is_control()
            || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
    }) {
        return false;
    }
    let mut comps = Path::new(name).components();
    matches!(
        (comps.next(), comps.next()),
        (Some(Component::Normal(_)), None)
    )
}

/// Strictly validate the entire `SHA256SUMS.txt` manifest (`<64-hex>  <valid-filename>` per
/// non-empty line, rejecting any malformed line or duplicate filename across all assets) and
/// return the expected digest for `target_filename`.
pub fn parse_sha256sums(content: &str, target_filename: &str) -> Result<[u8; 32], ChecksumError> {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut found: Option<[u8; 32]> = None;
    for line in content.lines() {
        if line.is_empty() {
            continue;
        }
        if line.contains('\r') {
            return Err(ChecksumError::MalformedHash);
        }
        let Some((hash_part, name_part)) = line.split_once("  ") else {
            return Err(ChecksumError::MalformedHash);
        };
        let digest = decode_hex_64(hash_part)?;
        if !is_valid_manifest_filename(name_part) {
            return Err(ChecksumError::MalformedHash);
        }
        if !seen.insert(name_part) {
            return Err(ChecksumError::ConflictingEntries);
        }
        if name_part == target_filename {
            found = Some(digest);
        }
    }
    found.ok_or(ChecksumError::MissingAsset)
}

/// Compute the SHA-256 digest of an in-memory buffer, checking cancellation periodically.
fn sha256_bytes(bytes: &[u8], cancel: &AtomicBool) -> Result<[u8; 32], ChecksumError> {
    let mut hasher = Sha256::new();
    for chunk in bytes.chunks(64 * 1024) {
        if cancel.load(Ordering::Relaxed) {
            return Err(ChecksumError::Cancelled);
        }
        hasher.update(chunk);
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(ChecksumError::Cancelled);
    }
    Ok(hasher.finalize().into())
}

/// Fail-closed in-memory verification of downloaded archive bytes against `SHA256SUMS.txt`.
pub fn verify_bytes_sha256(
    bytes: &[u8],
    sums_text: &str,
    target_filename: &str,
    cancel: &AtomicBool,
) -> Result<(), ChecksumError> {
    let expected = parse_sha256sums(sums_text, target_filename)?;
    let actual = sha256_bytes(bytes, cancel)?;
    if actual == expected {
        Ok(())
    } else {
        Err(ChecksumError::Mismatch)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ZipExtractError {
    Cancelled,
    UnsafePath(String),
    SymlinkEntry(String),
    UnsupportedFileType(String),
    TooManyFiles,
    SizeLimitExceeded,
    Io(String),
}

fn validate_zip_entry_path(raw_name: &str) -> Result<PathBuf, ZipExtractError> {
    if raw_name.is_empty() || raw_name.contains('\0') {
        return Err(ZipExtractError::UnsafePath(raw_name.to_string()));
    }
    if raw_name.starts_with('/') || raw_name.starts_with('\\') {
        return Err(ZipExtractError::UnsafePath(raw_name.to_string()));
    }
    let mut rel = PathBuf::new();
    let trimmed = raw_name.trim_end_matches(['/', '\\']);
    if trimmed.is_empty() {
        return Err(ZipExtractError::UnsafePath(raw_name.to_string()));
    }
    for seg in trimmed.split(['/', '\\']) {
        if seg.is_empty() || seg == "." || seg == ".." || seg.contains(':') {
            return Err(ZipExtractError::UnsafePath(raw_name.to_string()));
        }
        rel.push(seg);
    }
    for comp in rel.components() {
        if !matches!(comp, Component::Normal(_)) {
            return Err(ZipExtractError::UnsafePath(raw_name.to_string()));
        }
    }
    Ok(rel)
}

/// Safely extract a ZIP archive from a file on disk into `dest_dir`, rejecting zip-slip,
/// symlinks, and zip bombs.
#[cfg_attr(not(test), allow(dead_code))]
pub fn extract_zip_safely(
    zip_path: &Path,
    dest_dir: &Path,
    max_extracted_bytes: u64,
    cancel: &AtomicBool,
) -> Result<(), ZipExtractError> {
    let file = File::open(zip_path).map_err(|e| ZipExtractError::Io(e.to_string()))?;
    extract_zip_reader_safely(file, dest_dir, max_extracted_bytes, cancel)
}

/// Safely extract a ZIP archive from any seekable reader (such as an in-memory `Cursor<Vec<u8>>`)
/// into `dest_dir`, rejecting zip-slip, symlinks, and zip bombs.
pub fn extract_zip_reader_safely<R: Read + Seek>(
    reader: R,
    dest_dir: &Path,
    max_extracted_bytes: u64,
    cancel: &AtomicBool,
) -> Result<(), ZipExtractError> {
    let mut archive =
        zip::ZipArchive::new(reader).map_err(|e| ZipExtractError::Io(e.to_string()))?;

    if archive.len() > MAX_EXTRACTED_FILES {
        return Err(ZipExtractError::TooManyFiles);
    }

    fs::create_dir_all(dest_dir).map_err(|e| ZipExtractError::Io(e.to_string()))?;

    let mut total_bytes: u64 = 0;
    let mut buf = [0u8; 32 * 1024];

    for i in 0..archive.len() {
        if cancel.load(Ordering::Relaxed) {
            return Err(ZipExtractError::Cancelled);
        }
        let mut entry = archive
            .by_index(i)
            .map_err(|e| ZipExtractError::Io(e.to_string()))?;
        let raw_name = entry.name().to_string();

        // Reject Unix symlinks and special file types (FIFO/device/socket).
        if entry.is_symlink() {
            return Err(ZipExtractError::SymlinkEntry(raw_name));
        }
        if let Some(mode) = entry.unix_mode() {
            let file_type = mode & 0o170000;
            if file_type == 0o120000 {
                return Err(ZipExtractError::SymlinkEntry(raw_name));
            }
            if file_type != 0 && file_type != 0o100000 && file_type != 0o040000 {
                return Err(ZipExtractError::UnsupportedFileType(raw_name));
            }
        }

        // Defense-in-depth: validate raw path manually AND via zip's enclosed_name().
        let rel = validate_zip_entry_path(&raw_name)?;
        if entry.enclosed_name().is_none() {
            return Err(ZipExtractError::UnsafePath(raw_name));
        }

        let target = dest_dir.join(&rel);
        if !target.starts_with(dest_dir) {
            return Err(ZipExtractError::UnsafePath(raw_name));
        }

        let is_dir = entry.is_dir() || raw_name.ends_with('/') || raw_name.ends_with('\\');
        if is_dir {
            fs::create_dir_all(&target).map_err(|e| ZipExtractError::Io(e.to_string()))?;
            continue;
        }

        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| ZipExtractError::Io(e.to_string()))?;
        }
        let mut out = File::create(&target).map_err(|e| ZipExtractError::Io(e.to_string()))?;
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(ZipExtractError::Cancelled);
            }
            let n = entry
                .read(&mut buf)
                .map_err(|e| ZipExtractError::Io(e.to_string()))?;
            if n == 0 {
                break;
            }
            total_bytes = total_bytes.saturating_add(n as u64);
            if total_bytes > max_extracted_bytes {
                return Err(ZipExtractError::SizeLimitExceeded);
            }
            out.write_all(&buf[..n])
                .map_err(|e| ZipExtractError::Io(e.to_string()))?;
        }
        out.flush()
            .map_err(|e| ZipExtractError::Io(e.to_string()))?;

        #[cfg(unix)]
        if let Some(mode) = entry.unix_mode() {
            use std::os::unix::fs::PermissionsExt;
            // Strip setuid/setgid/sticky bits; preserve owner/group/other rwx.
            let perm = mode & 0o777;
            if perm != 0 {
                fs::set_permissions(&target, fs::Permissions::from_mode(perm))
                    .map_err(|e| ZipExtractError::Io(e.to_string()))?;
            }
        }
    }
    Ok(())
}

/// Path for the rotated previous executable (`<exe>.old`).
pub fn old_binary_path(exe_path: &Path) -> PathBuf {
    let mut os = OsString::from(exe_path.as_os_str());
    os.push(".old");
    PathBuf::from(os)
}

/// Path for the temporary staged executable on the same volume (`<exe>.new`).
pub fn new_binary_path(exe_path: &Path) -> PathBuf {
    let mut os = OsString::from(exe_path.as_os_str());
    os.push(".new");
    PathBuf::from(os)
}

/// Remove any leftover `<current_exe>.old` (and `<current_exe>.new`) silently on startup.
pub fn cleanup_stale_old_binary() {
    if let Ok(exe) = std::env::current_exe() {
        cleanup_stale_old_binary_for(&exe);
    }
}

pub fn cleanup_stale_old_binary_for(exe_path: &Path) {
    let _ = fs::remove_file(old_binary_path(exe_path));
    let _ = fs::remove_file(new_binary_path(exe_path));
}

#[cfg(windows)]
mod win_fs {
    use std::ffi::OsStr;
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    const MOVEFILE_REPLACE_EXISTING: u32 = 0x0000_0001;
    const MOVEFILE_WRITE_THROUGH: u32 = 0x0000_0008;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MoveFileExW(
            lpExistingFileName: *const u16,
            lpNewFileName: *const u16,
            dwFlags: u32,
        ) -> i32;
    }

    fn wide_null(p: &Path) -> Vec<u16> {
        OsStr::new(p)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    pub fn move_replace(from: &Path, to: &Path) -> io::Result<()> {
        let from_w = wide_null(from);
        let to_w = wide_null(to);
        // SAFETY: Both buffers are NUL-terminated UTF-16 strings valid for the call duration.
        let ok = unsafe {
            MoveFileExW(
                from_w.as_ptr(),
                to_w.as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        };
        if ok == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }
}

#[cfg(not(windows))]
mod win_fs {
    use std::{fs, io, path::Path};

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn move_replace(from: &Path, to: &Path) -> io::Result<()> {
        fs::rename(from, to)
    }
}

/// Swap `current_exe` with `staged_exe` safely via same-volume copy + atomic replace,
/// performing a checked rollback of `<exe>.old` -> `<exe>` if moving the new binary into place
/// fails and surfacing any rollback failure in the returned error.
#[cfg_attr(not(test), allow(dead_code))]
pub fn swap_windows_binary(current_exe: &Path, staged_exe: &Path) -> io::Result<PathBuf> {
    swap_windows_binary_with(current_exe, staged_exe, win_fs::move_replace)
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn swap_windows_binary_with<F>(
    current_exe: &Path,
    staged_exe: &Path,
    mut move_fn: F,
) -> io::Result<PathBuf>
where
    F: FnMut(&Path, &Path) -> io::Result<()>,
{
    let meta = fs::symlink_metadata(staged_exe)?;
    if !meta.file_type().is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "staged binary is not a regular file",
        ));
    }

    let old_path = old_binary_path(current_exe);
    let new_path = new_binary_path(current_exe);

    let live_exists = fs::symlink_metadata(current_exe).is_ok();
    let backup_exists = fs::symlink_metadata(&old_path).is_ok();
    if backup_exists {
        if !live_exists {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!(
                    "refusing to overwrite backup {}: live executable {} is missing after a prior failed update; restore the backup before retrying",
                    old_path.display(),
                    current_exe.display()
                ),
            ));
        }
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!(
                "refusing to overwrite existing backup {} while retrying update; restore or remove it before retrying",
                old_path.display()
            ),
        ));
    }

    // Stage the verified binary on the same volume as `current_exe` before touching it.
    let mut src = File::open(staged_exe)?;
    let mut dst = File::create(&new_path)?;
    if let Err(err) = io::copy(&mut src, &mut dst).and_then(|_| dst.sync_all()) {
        drop(dst);
        let _ = fs::remove_file(&new_path);
        return Err(err);
    }
    drop(dst);
    drop(src);

    if let Err(err) = move_fn(current_exe, &old_path) {
        let _ = fs::remove_file(&new_path);
        return Err(err);
    }

    if let Err(err) = move_fn(&new_path, current_exe) {
        // Attempt checked rollback so the original executable remains in place.
        match move_fn(&old_path, current_exe) {
            Ok(()) => {
                let _ = fs::remove_file(&new_path);
                return Err(io::Error::new(
                    err.kind(),
                    format!("failed to move new binary into place ({err}); original binary restored"),
                ));
            }
            Err(rollback_err) => {
                return Err(io::Error::new(
                    err.kind(),
                    format!(
                        "failed to move new binary into place ({err}); rollback from {} failed ({rollback_err})",
                        old_path.display()
                    ),
                ));
            }
        }
    }

    Ok(old_path)
}

#[cfg(any(windows, test))]
fn rollback_windows_binary_after_spawn_failure<F>(
    current_exe: &Path,
    old_path: &Path,
    spawn_err: &io::Error,
    mut move_fn: F,
) -> io::Error
where
    F: FnMut(&Path, &Path) -> io::Result<()>,
{
    let failed = new_binary_path(current_exe);
    let park_res = move_fn(current_exe, &failed);
    let restore_res = move_fn(old_path, current_exe);
    match (park_res, restore_res) {
        (Ok(()), Ok(())) => {
            let _ = fs::remove_file(&failed);
            io::Error::new(
                spawn_err.kind(),
                format!("failed to launch updated binary ({spawn_err}); original binary restored"),
            )
        }
        (Err(park_err), Ok(())) => io::Error::new(
            spawn_err.kind(),
            format!(
                "failed to launch updated binary ({spawn_err}); original binary restored directly after failing to park replacement ({park_err})"
            ),
        ),
        (Ok(()), Err(restore_err)) => io::Error::new(
            spawn_err.kind(),
            format!(
                "failed to launch updated binary ({spawn_err}); rollback from {} to {} failed ({restore_err}); replacement parked at {}",
                old_path.display(),
                current_exe.display(),
                failed.display()
            ),
        ),
        (Err(park_err), Err(restore_err)) => io::Error::new(
            spawn_err.kind(),
            format!(
                "failed to launch updated binary ({spawn_err}); rollback failed: could not park replacement ({park_err}) and could not restore {} ({restore_err})",
                old_path.display()
            ),
        ),
    }
}

#[cfg(any(windows, test))]
fn swap_and_relaunch_windows_with<F, S>(
    current_exe: &Path,
    staged_exe: &Path,
    mut move_fn: F,
    spawn_fn: S,
) -> io::Result<PathBuf>
where
    F: FnMut(&Path, &Path) -> io::Result<()>,
    S: FnOnce(&Path) -> io::Result<()>,
{
    let old_path = swap_windows_binary_with(current_exe, staged_exe, &mut move_fn)?;
    if let Err(spawn_err) = spawn_fn(current_exe) {
        return Err(rollback_windows_binary_after_spawn_failure(
            current_exe,
            &old_path,
            &spawn_err,
            &mut move_fn,
        ));
    }
    Ok(old_path)
}

#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
pub fn detect_running_macos_bundle(exe_path: &Path) -> Option<PathBuf> {
    let macos_dir = exe_path.parent()?;
    if macos_dir.file_name()?.to_str()? != "MacOS" {
        return None;
    }
    let contents_dir = macos_dir.parent()?;
    if contents_dir.file_name()?.to_str()? != "Contents" {
        return None;
    }
    let bundle_dir = contents_dir.parent()?;
    let name = bundle_dir.file_name()?.to_str()?;
    if name.ends_with(".app") {
        Some(bundle_dir.to_path_buf())
    } else {
        None
    }
}

#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
pub fn is_app_translocated(path: &Path) -> bool {
    path.components().any(|c| {
        matches!(
            c,
            Component::Normal(s) if s.to_string_lossy().eq_ignore_ascii_case("AppTranslocation")
        )
    })
}

#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
fn is_applications_path(path: &Path) -> bool {
    path.starts_with("/Applications")
}

#[cfg(any(target_os = "macos", test))]
fn find_macos_app_in_stage(stage_dir: &Path) -> Option<PathBuf> {
    let direct = stage_dir.join("Nem PvP Coach.app");
    if is_valid_macos_app_bundle(&direct) {
        return Some(direct);
    }
    if let Ok(rd) = fs::read_dir(stage_dir) {
        for entry in rd.flatten() {
            let p = entry.path();
            if p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n == "Nem PvP Coach.app")
                && is_valid_macos_app_bundle(&p)
            {
                return Some(p);
            }
        }
    }
    None
}

#[cfg(any(target_os = "macos", test))]
fn is_valid_macos_app_bundle(bundle: &Path) -> bool {
    let Ok(bundle_meta) = fs::symlink_metadata(bundle) else {
        return false;
    };
    if !bundle_meta.file_type().is_dir() {
        return false;
    }
    let contents_dir = bundle.join("Contents");
    let macos_dir = contents_dir.join("MacOS");
    let bin = macos_dir.join("NemPvPCoach");
    let info_plist = contents_dir.join("Info.plist");
    fs::symlink_metadata(&contents_dir).is_ok_and(|m| m.file_type().is_dir())
        && fs::symlink_metadata(&macos_dir).is_ok_and(|m| m.file_type().is_dir())
        && fs::symlink_metadata(&bin).is_ok_and(|m| m.file_type().is_file())
        && fs::symlink_metadata(&info_plist).is_ok_and(|m| m.file_type().is_file())
}

#[cfg(any(target_os = "macos", test))]
fn copy_dir_recursive(src: &Path, dst: &Path) -> io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let src_path = entry.path();
        let dst_path = dst.join(entry.file_name());
        let meta = fs::symlink_metadata(&src_path)?;
        if meta.file_type().is_symlink() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "unexpected symlink in staged bundle",
            ));
        }
        if meta.file_type().is_dir() {
            copy_dir_recursive(&src_path, &dst_path)?;
        } else if meta.file_type().is_file() {
            fs::copy(&src_path, &dst_path)?;
            fs::set_permissions(&dst_path, meta.permissions())?;
        }
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn ensure_macos_binary_executable(staged_app: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    if !is_valid_macos_app_bundle(staged_app) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "staged macOS app bundle failed symlink-safe structure validation",
        ));
    }
    let staged_bin = staged_app.join("Contents").join("MacOS").join("NemPvPCoach");
    fs::set_permissions(&staged_bin, fs::Permissions::from_mode(0o755))?;
    Ok(())
}

#[cfg(target_os = "macos")]
fn launch_macos_bundle(bundle: &Path) -> Result<(), String> {
    let status = Command::new("open")
        .args(["-n"])
        .arg(bundle)
        .status()
        .map_err(|e| format!("failed to spawn open: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("open exited with status {status}"))
    }
}

#[cfg(any(target_os = "macos", test))]
fn rename_path(from: &Path, to: &Path) -> io::Result<()> {
    fs::rename(from, to)
}

#[cfg(any(target_os = "macos", test))]
#[derive(Debug, Clone, PartialEq, Eq)]
enum MacSwapError {
    /// Swap or relaunch failed, and the original bundle remains intact or was cleanly restored.
    RolledBack(String),
    /// Rollback itself failed; details must be surfaced to the user.
    RollbackFailed(String),
}

#[cfg(any(target_os = "macos", test))]
fn swap_and_relaunch_macos_bundle_with<C, R, L>(
    bundle: &Path,
    staged_app: &Path,
    mut copy_fn: C,
    mut rename_fn: R,
    relaunch_fn: L,
) -> Result<(), MacSwapError>
where
    C: FnMut(&Path, &Path) -> io::Result<()>,
    R: FnMut(&Path, &Path) -> io::Result<()>,
    L: FnOnce(&Path) -> Result<(), String>,
{
    if !is_valid_macos_app_bundle(staged_app) {
        return Err(MacSwapError::RolledBack(
            "staged macOS app bundle is invalid".to_string(),
        ));
    }
    let Some(parent) = bundle.parent() else {
        return Err(MacSwapError::RolledBack(
            "running macOS app bundle has no parent directory".to_string(),
        ));
    };

    let new_bundle = parent.join(format!(".NemPvPCoach-new-{}.app", std::process::id()));
    let old_bundle = old_binary_path(bundle);
    let live_exists = fs::symlink_metadata(bundle).is_ok();
    let backup_exists = fs::symlink_metadata(&old_bundle).is_ok();
    if backup_exists {
        if !live_exists {
            return Err(MacSwapError::RollbackFailed(format!(
                "refusing to remove backup bundle {}: live app bundle {} is missing after a prior failed update; restore the backup before retrying",
                old_bundle.display(),
                bundle.display()
            )));
        }
        return Err(MacSwapError::RollbackFailed(format!(
            "refusing to remove existing backup bundle {} while retrying update; restore or remove it before retrying",
            old_bundle.display()
        )));
    }
    if new_bundle.exists() {
        fs::remove_dir_all(&new_bundle).map_err(|e| {
            MacSwapError::RolledBack(format!("failed to clear stale staging bundle: {e}"))
        })?;
    }

    if let Err(err) = copy_fn(staged_app, &new_bundle) {
        let _ = fs::remove_dir_all(&new_bundle);
        return Err(MacSwapError::RolledBack(format!(
            "failed to stage new app bundle: {err}"
        )));
    }

    if let Err(err) = rename_fn(bundle, &old_bundle) {
        let _ = fs::remove_dir_all(&new_bundle);
        return Err(MacSwapError::RolledBack(format!(
            "failed to move current app bundle to backup: {err}"
        )));
    }

    if let Err(err) = rename_fn(&new_bundle, bundle) {
        match rename_fn(&old_bundle, bundle) {
            Ok(()) => {
                let _ = fs::remove_dir_all(&new_bundle);
                return Err(MacSwapError::RolledBack(format!(
                    "failed to move new app bundle into place ({err}); original bundle restored"
                )));
            }
            Err(rb_err) => {
                return Err(MacSwapError::RollbackFailed(format!(
                    "failed to move new app bundle into place ({err}); rollback from {} failed ({rb_err})",
                    old_bundle.display()
                )));
            }
        }
    }

    // Keep the backup `.app` intact until `open -n <bundle>` completes with exit code 0.
    match relaunch_fn(bundle) {
        Ok(()) => {
            let _ = fs::remove_dir_all(&old_bundle);
            Ok(())
        }
        Err(launch_err) => match rename_fn(bundle, &new_bundle) {
            Ok(()) => match rename_fn(&old_bundle, bundle) {
                Ok(()) => {
                    let _ = fs::remove_dir_all(&new_bundle);
                    Err(MacSwapError::RolledBack(format!(
                        "failed to relaunch updated app ({launch_err}); original app restored"
                    )))
                }
                Err(rb_err) => Err(MacSwapError::RollbackFailed(format!(
                    "failed to relaunch updated app ({launch_err}); rollback from {} to {} failed ({rb_err}); replacement parked at {}",
                    old_bundle.display(),
                    bundle.display(),
                    new_bundle.display()
                ))),
            },
            Err(park_err) => Err(MacSwapError::RollbackFailed(format!(
                "failed to relaunch updated app ({launch_err}); rollback failed because replacement bundle could not be moved aside ({park_err}); backup remains at {}",
                old_bundle.display()
            ))),
        },
    }
}

#[cfg(target_os = "macos")]
fn dir_is_writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".nem-pvp-coach-write-probe-{}", std::process::id()));
    match File::create(&probe) {
        Ok(_) => {
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

fn download_stream_to_vec(
    agent: &ureq::Agent,
    info: &ReleaseInfo,
    ctx: &egui::Context,
    tx: &Sender<UpdateEvent>,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, FetchError> {
    let deadline = Instant::now() + ZIP_DOWNLOAD_TIMEOUT;
    let resp = get_with_validated_redirects(agent, &info.asset_url, false, deadline, cancel)?;
    let content_len = resp
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u64>().ok())
        .or_else(|| (info.asset_size > 0).then_some(info.asset_size));
    if let Some(len) = content_len
        && len > MAX_ZIP_BYTES
    {
        return Err(FetchError::Network);
    }

    let mut last_emit = Instant::now() - Duration::from_secs(1);
    let bytes = read_stream_to_vec(
        resp.into_body().into_reader(),
        MAX_ZIP_BYTES,
        content_len,
        deadline,
        cancel,
        |downloaded| {
            if last_emit.elapsed() >= Duration::from_millis(80) {
                last_emit = Instant::now();
                send_event(
                    ctx,
                    tx,
                    UpdateEvent::DownloadProgress {
                        info: info.clone(),
                        downloaded,
                        total: content_len,
                    },
                );
            }
        },
    )?;

    let downloaded = bytes.len() as u64;
    send_event(
        ctx,
        tx,
        UpdateEvent::DownloadProgress {
            info: info.clone(),
            downloaded,
            total: content_len.or(Some(downloaded)),
        },
    );
    Ok(bytes)
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum StageError {
    Cancelled,
    Checksum(ChecksumError),
    Extract(ZipExtractError),
}

/// Verify `zip_bytes` against `SHA256SUMS.txt` entirely in memory BEFORE creating any directory
/// or writing any file on disk; only after SHA-256 passes does this create the staging directory
/// and extract the verified archive from memory.
fn verify_and_stage_zip_bytes(
    data_dir: &Path,
    version: &str,
    asset_name: &str,
    sums_text: &str,
    zip_bytes: &[u8],
    cancel: &AtomicBool,
) -> Result<(PathBuf, PathBuf, PathBuf), StageError> {
    match verify_bytes_sha256(zip_bytes, sums_text, asset_name, cancel) {
        Ok(()) => {}
        Err(ChecksumError::Cancelled) => return Err(StageError::Cancelled),
        Err(err) => return Err(StageError::Checksum(err)),
    }

    if cancel.load(Ordering::Relaxed) {
        return Err(StageError::Cancelled);
    }

    let updates_dir = data_dir.join("updates");
    let updates_dir_existed = updates_dir.exists();
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let work_dir = updates_dir.join(format!("stage-{version}-{}-{nonce}", std::process::id()));
    let extract_dir = work_dir.join("extracted");

    if let Err(err) = extract_zip_reader_safely(
        Cursor::new(zip_bytes),
        &extract_dir,
        MAX_EXTRACTED_BYTES,
        cancel,
    ) {
        let _ = fs::remove_dir_all(&work_dir);
        if !updates_dir_existed {
            let _ = fs::remove_dir(&updates_dir);
        }
        return match err {
            ZipExtractError::Cancelled => Err(StageError::Cancelled),
            other => Err(StageError::Extract(other)),
        };
    }

    Ok((updates_dir, work_dir, extract_dir))
}

fn run_download_and_apply(
    ctx: &egui::Context,
    agent: &ureq::Agent,
    data_dir: &Path,
    info: &ReleaseInfo,
    tx: &Sender<UpdateEvent>,
    cancel: &AtomicBool,
) {
    // Fail closed immediately if the release does not publish SHA256SUMS.txt (zero fs side effects).
    let Some(checksums_url) = info.checksums_url.as_deref() else {
        send_event(
            ctx,
            tx,
            UpdateEvent::DownloadError {
                info: info.clone(),
                message: ERR_SHA256_MISMATCH.to_string(),
            },
        );
        return;
    };

    // 1. Download and strictly validate SHA256SUMS.txt entirely in memory (zero fs side effects).
    let sums_deadline = Instant::now() + METADATA_REQUEST_TIMEOUT;
    let sums_bytes = match get_with_validated_redirects(
        agent,
        checksums_url,
        false,
        sums_deadline,
        cancel,
    )
    .and_then(|r| {
        read_bounded_bytes(
            r.into_body().into_reader(),
            MAX_METADATA_BYTES,
            sums_deadline,
            cancel,
        )
    }) {
        Ok(b) => b,
        Err(FetchError::Cancelled) => {
            send_event(ctx, tx, UpdateEvent::Cancelled { info: info.clone() });
            return;
        }
        Err(_) => {
            send_event(
                ctx,
                tx,
                UpdateEvent::DownloadError {
                    info: info.clone(),
                    message: ERR_DOWNLOAD_FAILED.to_string(),
                },
            );
            return;
        }
    };
    let Ok(sums_text) = String::from_utf8(sums_bytes) else {
        send_event(
            ctx,
            tx,
            UpdateEvent::DownloadError {
                info: info.clone(),
                message: ERR_SHA256_MISMATCH.to_string(),
            },
        );
        return;
    };

    // Fail closed before downloading a large ZIP if the manifest is malformed, has duplicate
    // entries, or does not list our ZIP.
    if parse_sha256sums(&sums_text, &info.asset_name).is_err() {
        send_event(
            ctx,
            tx,
            UpdateEvent::DownloadError {
                info: info.clone(),
                message: ERR_SHA256_MISMATCH.to_string(),
            },
        );
        return;
    }

    // 2. Stream download the ZIP archive into a bounded in-memory Vec<u8> (zero fs side effects).
    let zip_bytes = match download_stream_to_vec(agent, info, ctx, tx, cancel) {
        Ok(bytes) => bytes,
        Err(FetchError::Cancelled) => {
            send_event(ctx, tx, UpdateEvent::Cancelled { info: info.clone() });
            return;
        }
        Err(_) => {
            send_event(
                ctx,
                tx,
                UpdateEvent::DownloadError {
                    info: info.clone(),
                    message: ERR_DOWNLOAD_FAILED.to_string(),
                },
            );
            return;
        }
    };

    // 3. Verify SHA-256 in memory and ONLY THEN create staging dirs and extract onto disk.
    send_event(ctx, tx, UpdateEvent::Verifying { info: info.clone() });
    let (updates_dir, work_dir, extract_dir) = match verify_and_stage_zip_bytes(
        data_dir,
        &info.version,
        &info.asset_name,
        &sums_text,
        &zip_bytes,
        cancel,
    ) {
        Ok(paths) => paths,
        Err(StageError::Cancelled) => {
            send_event(ctx, tx, UpdateEvent::Cancelled { info: info.clone() });
            return;
        }
        Err(StageError::Checksum(_)) => {
            send_event(
                ctx,
                tx,
                UpdateEvent::DownloadError {
                    info: info.clone(),
                    message: ERR_SHA256_MISMATCH.to_string(),
                },
            );
            return;
        }
        Err(StageError::Extract(_)) => {
            send_event(
                ctx,
                tx,
                UpdateEvent::DownloadError {
                    info: info.clone(),
                    message: ERR_DOWNLOAD_FAILED.to_string(),
                },
            );
            return;
        }
    };

    // 4. OS-specific apply.
    apply_extracted_update(ctx, &updates_dir, &work_dir, &extract_dir, info, tx);
}

#[cfg(windows)]
fn apply_extracted_update(
    ctx: &egui::Context,
    _updates_dir: &Path,
    work_dir: &Path,
    extract_dir: &Path,
    info: &ReleaseInfo,
    tx: &Sender<UpdateEvent>,
) {
    let staged_exe = extract_dir.join("NemPvPCoach.exe");
    let Ok(current_exe) = std::env::current_exe() else {
        let _ = fs::remove_dir_all(work_dir);
        send_event(
            ctx,
            tx,
            UpdateEvent::DownloadError {
                info: info.clone(),
                message: ERR_DOWNLOAD_FAILED.to_string(),
            },
        );
        return;
    };

    send_event(
        ctx,
        tx,
        UpdateEvent::Applying {
            version: info.version.clone(),
        },
    );

    if let Err(err) = swap_and_relaunch_windows_with(
        &current_exe,
        &staged_exe,
        win_fs::move_replace,
        |exe| Command::new(exe).spawn().map(|_| ()),
    ) {
        let _ = fs::remove_dir_all(work_dir);
        send_event(
            ctx,
            tx,
            UpdateEvent::DownloadError {
                info: info.clone(),
                message: format!("{ERR_DOWNLOAD_FAILED} ({err})"),
            },
        );
        return;
    }

    let _ = fs::remove_dir_all(work_dir);
    send_event(
        ctx,
        tx,
        UpdateEvent::RestartReady {
            version: info.version.clone(),
        },
    );
}

#[cfg(target_os = "macos")]
fn apply_extracted_update(
    ctx: &egui::Context,
    updates_dir: &Path,
    work_dir: &Path,
    extract_dir: &Path,
    info: &ReleaseInfo,
    tx: &Sender<UpdateEvent>,
) {
    let Some(staged_app) = find_macos_app_in_stage(extract_dir) else {
        let _ = fs::remove_dir_all(work_dir);
        send_event(
            ctx,
            tx,
            UpdateEvent::DownloadError {
                info: info.clone(),
                message: ERR_DOWNLOAD_FAILED.to_string(),
            },
        );
        return;
    };

    if let Err(err) = ensure_macos_binary_executable(&staged_app) {
        let _ = fs::remove_dir_all(work_dir);
        send_event(
            ctx,
            tx,
            UpdateEvent::DownloadError {
                info: info.clone(),
                message: format!("{ERR_DOWNLOAD_FAILED} (chmod 0755 failed: {err})"),
            },
        );
        return;
    }

    let running_bundle = std::env::current_exe()
        .ok()
        .and_then(|p| detect_running_macos_bundle(&p));

    if let Some(bundle) = running_bundle.as_ref()
        && !is_app_translocated(bundle)
        && let Some(parent) = bundle.parent()
    {
        let in_apps = is_applications_path(bundle);
        if dir_is_writable(parent) {
            send_event(
                ctx,
                tx,
                UpdateEvent::Applying {
                    version: info.version.clone(),
                },
            );

            match swap_and_relaunch_macos_bundle_with(
                bundle,
                &staged_app,
                copy_dir_recursive,
                rename_path,
                launch_macos_bundle,
            ) {
                Ok(()) => {
                    let _ = fs::remove_dir_all(work_dir);
                    send_event(
                        ctx,
                        tx,
                        UpdateEvent::RestartReady {
                            version: info.version.clone(),
                        },
                    );
                    return;
                }
                Err(MacSwapError::RollbackFailed(detail)) => {
                    let _ = fs::remove_dir_all(work_dir);
                    send_event(
                        ctx,
                        tx,
                        UpdateEvent::DownloadError {
                            info: info.clone(),
                            message: format!("{ERR_DOWNLOAD_FAILED} ({detail})"),
                        },
                    );
                    return;
                }
                Err(MacSwapError::RolledBack(_)) => {
                    // Original app is cleanly restored; fall back to Finder reveal.
                    place_macos_finder_fallback(
                        ctx,
                        updates_dir,
                        work_dir,
                        &staged_app,
                        info,
                        in_apps,
                        tx,
                    );
                    return;
                }
            }
        }
        place_macos_finder_fallback(ctx, updates_dir, work_dir, &staged_app, info, in_apps, tx);
        return;
    }

    place_macos_finder_fallback(ctx, updates_dir, work_dir, &staged_app, info, false, tx);
}

#[cfg(target_os = "macos")]
fn place_macos_finder_fallback(
    ctx: &egui::Context,
    updates_dir: &Path,
    work_dir: &Path,
    staged_app: &Path,
    info: &ReleaseInfo,
    permission_denied: bool,
    tx: &Sender<UpdateEvent>,
) {
    let dest_version_dir = updates_dir.join(format!("v{}", info.version));
    let _ = fs::remove_dir_all(&dest_version_dir);
    let dest_app = dest_version_dir.join("Nem PvP Coach.app");
    if fs::create_dir_all(&dest_version_dir).is_err()
        || fs::rename(staged_app, &dest_app)
            .or_else(|_| copy_dir_recursive(staged_app, &dest_app))
            .is_err()
    {
        let _ = fs::remove_dir_all(work_dir);
        send_event(
            ctx,
            tx,
            UpdateEvent::DownloadError {
                info: info.clone(),
                message: ERR_DOWNLOAD_FAILED.to_string(),
            },
        );
        return;
    }
    let _ = fs::remove_dir_all(work_dir);
    reveal_in_finder(&dest_app);
    send_event(
        ctx,
        tx,
        UpdateEvent::MacFinderFallback {
            version: info.version.clone(),
            app_path: dest_app,
            permission_denied,
        },
    );
}

#[cfg(not(any(windows, target_os = "macos")))]
fn apply_extracted_update(
    ctx: &egui::Context,
    _updates_dir: &Path,
    work_dir: &Path,
    _extract_dir: &Path,
    info: &ReleaseInfo,
    tx: &Sender<UpdateEvent>,
) {
    let _ = fs::remove_dir_all(work_dir);
    send_event(
        ctx,
        tx,
        UpdateEvent::DownloadError {
            info: info.clone(),
            message: ERR_DOWNLOAD_FAILED.to_string(),
        },
    );
}

pub fn format_bytes_mb(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn unique_temp_dir(prefix: &str) -> PathBuf {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("{prefix}-{}-{nonce}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sha256_hex(bytes: &[u8]) -> String {
        let digest = Sha256::digest(bytes);
        digest.iter().map(|b| format!("{b:02x}")).collect()
    }

    // 1. SemVer X.Y.Z comparison & release tag/draft/prerelease filtering.
    #[test]
    fn semver_parsing_and_comparison() {
        let v030 = parse_version("0.3.0").unwrap();
        let v040 = parse_version("0.4.0").unwrap();
        let v031 = parse_version("0.3.1").unwrap();
        let v100 = parse_version("1.0.0").unwrap();
        assert!(v040 > v030);
        assert!(v031 > v030);
        assert!(v100 > v040);
        assert_eq!(parse_version("0.3.0"), Some(v030));
        assert_eq!(parse_release_tag("v0.4.0"), Some(v040));

        // Reject prerelease, build metadata, leading zeros, non-strict or missing v.
        for bad in [
            "0.4.0",
            "V0.4.0",
            "v0.4",
            "v0.4.0.1",
            "v0.4.0-rc1",
            "v0.4.0+build",
            "v01.2.3",
            "v0.02.3",
            "v0.2.03",
            "v0.2.a",
            "v-1.0.0",
            "",
        ] {
            assert_eq!(parse_release_tag(bad), None, "must reject tag {bad:?}");
        }
    }

    #[test]
    fn release_json_rejects_draft_prerelease_older_equal_and_malformed() {
        let mk_json = |tag: &str, draft: bool, pre: bool| {
            serde_json::json!({
                "tag_name": tag,
                "draft": draft,
                "prerelease": pre,
                "html_url": format!("https://github.com/Nemreaper/Nem-PvP-Coach/releases/tag/{tag}"),
                "body": "## Highlights\n- In-app auto-updater with SHA-256 verification.",
                "assets": [
                    {
                        "name": format!("Nem-PvP-Coach-{tag}-windows-x64.zip"),
                        "browser_download_url": format!("https://github.com/Nemreaper/Nem-PvP-Coach/releases/download/{tag}/Nem-PvP-Coach-{tag}-windows-x64.zip"),
                        "size": 123456
                    },
                    {
                        "name": "SHA256SUMS.txt",
                        "browser_download_url": format!("https://github.com/Nemreaper/Nem-PvP-Coach/releases/download/{tag}/SHA256SUMS.txt"),
                        "size": 256
                    }
                ]
            })
            .to_string()
        };

        // Newer stable release is accepted.
        let ok = parse_release_json(mk_json("v0.4.0", false, false).as_bytes(), "0.3.0", "windows")
            .unwrap();
        match ok {
            CheckResult::Available(info) => {
                assert_eq!(info.version, "0.4.0");
                assert_eq!(info.asset_name, "Nem-PvP-Coach-v0.4.0-windows-x64.zip");
                assert!(info.checksums_url.is_some());
                assert_eq!(info.summary, "Highlights");
            }
            other => panic!("expected Available, got {other:?}"),
        }

        // Equal, older, draft, prerelease, and non-strict tags all return UpToDate.
        for (tag, draft, pre) in [
            ("v0.3.0", false, false),
            ("v0.2.9", false, false),
            ("v0.4.0", true, false),
            ("v0.4.0", false, true),
            ("v0.4.0-rc.1", false, false),
            ("release-0.4.0", false, false),
        ] {
            let res = parse_release_json(mk_json(tag, draft, pre).as_bytes(), "0.3.0", "windows")
                .unwrap();
            assert_eq!(
                res,
                CheckResult::UpToDate,
                "case ({tag}, draft={draft}, pre={pre}) must not offer update"
            );
        }
    }

    // 2. Redirect hop allowlist & SSRF rejection.
    #[test]
    fn url_and_redirect_validation_blocks_ssrf_and_allows_github_cdns() {
        // Valid GitHub / CDN URLs.
        for good in [
            "https://api.github.com/repos/Nemreaper/Nem-PvP-Coach/releases/latest",
            "https://github.com/Nemreaper/Nem-PvP-Coach/releases/download/v0.4.0/SHA256SUMS.txt",
            "https://objects.githubusercontent.com/github-production-release-asset-123/file.zip",
            "https://release-assets.githubusercontent.com/github-production-release-asset/file.zip",
            "https://github.com:443/Nemreaper/Nem-PvP-Coach/releases/latest",
        ] {
            assert!(
                validate_allowed_url(good).is_ok(),
                "expected allowed URL: {good}"
            );
        }

        // Disallowed schemes, hosts, userinfo, IP literals, custom ports.
        for bad in [
            "http://api.github.com/repos/Nemreaper/Nem-PvP-Coach/releases/latest",
            "http://github.com/Nemreaper/Nem-PvP-Coach/releases/latest",
            "file:///etc/passwd",
            "https://evil.example.com/payload.zip",
            "https://github.com.evil.com/payload.zip",
            "https://sub.github.com/payload.zip",
            "https://user@github.com/Nemreaper/Nem-PvP-Coach/releases/latest",
            "https://user:pass@api.github.com/repos/Nemreaper/Nem-PvP-Coach/releases/latest",
            "https://127.0.0.1/releases/latest",
            "https://169.254.169.254/latest/meta-data/",
            "https://[::1]/releases/latest",
            "https://github.com:8443/Nemreaper/Nem-PvP-Coach/releases/latest",
        ] {
            assert!(
                validate_allowed_url(bad).is_err(),
                "must reject unsafe URL: {bad}"
            );
        }

        // Redirect hop validation: valid CDN hop succeeds, evil hop fails, >5 hops fails.
        let start = validate_allowed_url(
            "https://github.com/Nemreaper/Nem-PvP-Coach/releases/download/v0.4.0/file.zip",
        )
        .unwrap();
        let hop1 = resolve_redirect_hop(
            &start,
            "https://objects.githubusercontent.com/some/path?sig=abc",
            0,
        )
        .unwrap();
        assert_eq!(hop1.host_str(), Some("objects.githubusercontent.com"));

        let hop_rel = resolve_redirect_hop(&start, "/Nemreaper/Nem-PvP-Coach/releases", 1).unwrap();
        assert_eq!(hop_rel.host_str(), Some("github.com"));

        assert!(resolve_redirect_hop(&start, "http://objects.githubusercontent.com/x", 0).is_err());
        assert!(resolve_redirect_hop(&start, "https://attacker.tld/x.zip", 0).is_err());
        assert!(resolve_redirect_hop(&start, "https://127.0.0.1/x.zip", 0).is_err());
        assert!(
            resolve_redirect_hop(
                &start,
                "https://objects.githubusercontent.com/ok.zip",
                MAX_REDIRECT_HOPS
            )
            .is_err(),
            "must reject redirect past MAX_REDIRECT_HOPS"
        );
    }

    // 3. SHA256SUMS.txt parsing & fail-closed verification.
    #[test]
    fn sha256sums_parsing_and_fail_closed_verification() {
        let payload = b"verified-release-archive-bytes";
        let good_hex = sha256_hex(payload);
        let other_hex = sha256_hex(b"other-platform-archive");

        let sums = format!(
            "{other_hex}  Nem-PvP-Coach-v0.4.0-macos-universal.zip\n{good_hex}  Nem-PvP-Coach-v0.4.0-windows-x64.zip\n"
        );
        let cancel = AtomicBool::new(false);

        // Exact match succeeds.
        assert_eq!(
            verify_bytes_sha256(
                payload,
                &sums,
                "Nem-PvP-Coach-v0.4.0-windows-x64.zip",
                &cancel
            ),
            Ok(())
        );

        // Missing asset in manifest fails closed.
        assert_eq!(
            parse_sha256sums(&sums, "Nem-PvP-Coach-v0.4.0-linux-x64.zip"),
            Err(ChecksumError::MissingAsset)
        );

        // Malformed hash (too short, non-hex, wrong delimiter) fails closed.
        assert_eq!(
            parse_sha256sums(
                "deadbeef  Nem-PvP-Coach-v0.4.0-windows-x64.zip\n",
                "Nem-PvP-Coach-v0.4.0-windows-x64.zip"
            ),
            Err(ChecksumError::MalformedHash)
        );
        let non_hex = format!("{}z  Nem-PvP-Coach-v0.4.0-windows-x64.zip\n", "a".repeat(63));
        assert_eq!(
            parse_sha256sums(&non_hex, "Nem-PvP-Coach-v0.4.0-windows-x64.zip"),
            Err(ChecksumError::MalformedHash)
        );
        let single_space = format!("{good_hex} Nem-PvP-Coach-v0.4.0-windows-x64.zip\n");
        assert_eq!(
            parse_sha256sums(&single_space, "Nem-PvP-Coach-v0.4.0-windows-x64.zip"),
            Err(ChecksumError::MalformedHash)
        );

        // Tampered payload causes SHA-256 mismatch.
        assert_eq!(
            verify_bytes_sha256(
                b"tampered-bytes",
                &sums,
                "Nem-PvP-Coach-v0.4.0-windows-x64.zip",
                &cancel
            ),
            Err(ChecksumError::Mismatch)
        );
    }

    // B2: Strict whole-manifest validation (malformed lines & duplicate filenames across all assets).
    #[test]
    fn sha256sums_rejects_whole_manifest_malformed_and_duplicate_lines() {
        let win_hex = sha256_hex(b"win-bytes");
        let mac_hex = sha256_hex(b"mac-bytes");
        let alt_hex = sha256_hex(b"alt-bytes");
        let target = "Nem-PvP-Coach-v0.4.0-windows-x64.zip";

        // Malformed unrelated line rejects the entire manifest even when target line is valid.
        for bad_manifest in [
            format!("{win_hex}  {target}\ngarbage-line-without-delimiter\n"),
            format!("{win_hex}  {target}\ndeadbeef  Nem-PvP-Coach-v0.4.0-macos-universal.zip\n"),
            format!("{win_hex}  {target}\n{mac_hex}  Nem-PvP-Coach-v0.4.0-macos-universal.zip trailing\n"),
            format!("{win_hex}  {target}\n{mac_hex}   Nem-PvP-Coach-v0.4.0-macos-universal.zip\n"),
            format!("{win_hex}  {target}\n{mac_hex}  ../evil.zip\n"),
            format!("{win_hex}  {target}\n{mac_hex}  subdir/other.zip\n"),
            format!("{win_hex}  {target}\n{mac_hex}  \n"),
            format!("{mac_hex} Nem-PvP-Coach-v0.4.0-macos-universal.zip\n{win_hex}  {target}\n"),
        ] {
            assert_eq!(
                parse_sha256sums(&bad_manifest, target),
                Err(ChecksumError::MalformedHash),
                "manifest must be rejected as MalformedHash: {bad_manifest:?}"
            );
        }

        // Duplicate target filename (identical OR conflicting) is rejected.
        let dup_target_same = format!("{win_hex}  {target}\n{win_hex}  {target}\n");
        assert_eq!(
            parse_sha256sums(&dup_target_same, target),
            Err(ChecksumError::ConflictingEntries)
        );
        let dup_target_diff = format!("{win_hex}  {target}\n{alt_hex}  {target}\n");
        assert_eq!(
            parse_sha256sums(&dup_target_diff, target),
            Err(ChecksumError::ConflictingEntries)
        );

        // Duplicate non-target filename (identical OR conflicting) rejects the entire manifest.
        let dup_other_same = format!(
            "{win_hex}  {target}\n{mac_hex}  Nem-PvP-Coach-v0.4.0-macos-universal.zip\n{mac_hex}  Nem-PvP-Coach-v0.4.0-macos-universal.zip\n"
        );
        assert_eq!(
            parse_sha256sums(&dup_other_same, target),
            Err(ChecksumError::ConflictingEntries)
        );
        let dup_other_diff = format!(
            "{mac_hex}  Nem-PvP-Coach-v0.4.0-macos-universal.zip\n{alt_hex}  Nem-PvP-Coach-v0.4.0-macos-universal.zip\n{win_hex}  {target}\n"
        );
        assert_eq!(
            parse_sha256sums(&dup_other_diff, target),
            Err(ChecksumError::ConflictingEntries)
        );
    }

    // B1: Short per-read timeout configuration and prompt cancellation on stalled reads.
    #[test]
    fn http_config_sets_short_per_read_timeout_and_streaming_cancels_on_timeout() {
        let cfg = build_http_config();
        assert_eq!(cfg.timeout_per_read(), Some(PER_READ_TIMEOUT));
        assert_eq!(PER_READ_TIMEOUT, Duration::from_secs(2));

        // 1. Reader returning TimedOut / WouldBlock / ureq PerRead timeout resumes and finishes.
        struct FlakyReader {
            step: usize,
        }
        impl Read for FlakyReader {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                self.step += 1;
                match self.step {
                    1 => Err(io::Error::new(io::ErrorKind::TimedOut, "stalled")),
                    2 => Err(io::Error::new(io::ErrorKind::WouldBlock, "would block")),
                    3 => Err(io::Error::other(ureq::Error::Timeout(
                        ureq::Timeout::PerRead,
                    ))),
                    4 => {
                        let data = b"hello-update";
                        buf[..data.len()].copy_from_slice(data);
                        Ok(data.len())
                    }
                    _ => Ok(0),
                }
            }
        }
        let cancel = AtomicBool::new(false);
        let bytes = read_bounded_bytes(
            FlakyReader { step: 0 },
            1024,
            Instant::now() + Duration::from_secs(5),
            &cancel,
        )
        .unwrap();
        assert_eq!(bytes, b"hello-update");

        // 2. Reader continuously timing out aborts promptly as soon as `cancel` flips true.
        struct CancellingStallReader<'a> {
            timeouts: usize,
            cancel: &'a AtomicBool,
        }
        impl Read for CancellingStallReader<'_> {
            fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
                self.timeouts += 1;
                if self.timeouts >= 2 {
                    self.cancel.store(true, Ordering::SeqCst);
                }
                Err(io::Error::new(io::ErrorKind::TimedOut, "socket timed out"))
            }
        }
        let cancel = AtomicBool::new(false);
        let mut stall = CancellingStallReader {
            timeouts: 0,
            cancel: &cancel,
        };
        let err = read_bounded_bytes(
            &mut stall,
            1024,
            Instant::now() + Duration::from_secs(30),
            &cancel,
        )
        .unwrap_err();
        assert_eq!(err, FetchError::Cancelled);
        assert_eq!(stall.timeouts, 2);

        // 3. Expired overall deadline aborts with FetchError::Network.
        struct AlwaysTimeoutReader;
        impl Read for AlwaysTimeoutReader {
            fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::new(io::ErrorKind::TimedOut, "still stalled"))
            }
        }
        let cancel = AtomicBool::new(false);
        let err = read_bounded_bytes(
            AlwaysTimeoutReader,
            1024,
            Instant::now() - Duration::from_millis(1),
            &cancel,
        )
        .unwrap_err();
        assert_eq!(err, FetchError::Network);
    }

    // B3: Literal zero filesystem side effects before SHA-256 passes.
    #[test]
    fn verify_and_stage_zero_filesystem_side_effects_on_failure() {
        let data_dir = unique_temp_dir("nem-pvp-zero-fs");
        let updates_dir = data_dir.join("updates");
        assert!(!updates_dir.exists());

        // Build a valid ZIP in memory.
        let mut zip_buf = Vec::new();
        {
            let mut zw = zip::ZipWriter::new(Cursor::new(&mut zip_buf));
            let opts = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            zw.start_file("NemPvPCoach.exe", opts).unwrap();
            zw.write_all(b"MZ-verified-in-memory").unwrap();
            zw.finish().unwrap();
        }
        let good_hex = sha256_hex(&zip_buf);
        let asset = "Nem-PvP-Coach-v0.4.0-windows-x64.zip";
        let valid_sums = format!("{good_hex}  {asset}\n");
        let cancel = AtomicBool::new(false);

        // 1. Malformed manifest -> zero fs side effects.
        let bad_manifest = format!("{good_hex}  {asset}\nbroken-line\n");
        assert_eq!(
            verify_and_stage_zip_bytes(&data_dir, "0.4.0", asset, &bad_manifest, &zip_buf, &cancel),
            Err(StageError::Checksum(ChecksumError::MalformedHash))
        );
        assert!(!updates_dir.exists());
        assert_eq!(fs::read_dir(&data_dir).unwrap().count(), 0);

        // 2. Missing asset in manifest -> zero fs side effects.
        let other_hex = sha256_hex(b"other");
        let missing_manifest = format!("{other_hex}  Nem-PvP-Coach-v0.4.0-macos-universal.zip\n");
        assert_eq!(
            verify_and_stage_zip_bytes(
                &data_dir,
                "0.4.0",
                asset,
                &missing_manifest,
                &zip_buf,
                &cancel
            ),
            Err(StageError::Checksum(ChecksumError::MissingAsset))
        );
        assert!(!updates_dir.exists());
        assert_eq!(fs::read_dir(&data_dir).unwrap().count(), 0);

        // 3. Checksum mismatch -> zero fs side effects.
        assert_eq!(
            verify_and_stage_zip_bytes(
                &data_dir,
                "0.4.0",
                asset,
                &valid_sums,
                b"tampered-zip-payload",
                &cancel
            ),
            Err(StageError::Checksum(ChecksumError::Mismatch))
        );
        assert!(!updates_dir.exists());
        assert_eq!(fs::read_dir(&data_dir).unwrap().count(), 0);

        // 4. Valid SHA-256 -> creates staging dir and extracts directly from memory (no .zip file on disk).
        let (u_dir, work_dir, extract_dir) =
            verify_and_stage_zip_bytes(&data_dir, "0.4.0", asset, &valid_sums, &zip_buf, &cancel)
                .unwrap();
        assert_eq!(u_dir, updates_dir);
        assert!(updates_dir.exists());
        assert!(!work_dir.join(asset).exists());
        assert_eq!(
            fs::read(extract_dir.join("NemPvPCoach.exe")).unwrap(),
            b"MZ-verified-in-memory"
        );

        let _ = fs::remove_dir_all(&data_dir);
    }

    // 4. Zip-slip, backslash-traversal, absolute-path, symlink, and zip-bomb rejection.
    #[test]
    fn zip_extraction_blocks_traversal_absolute_symlinks_and_oversized() {
        let dir = unique_temp_dir("nem-pvp-zip");
        let cancel = AtomicBool::new(false);

        let build_zip = |name: &str, entries: &[(&str, &[u8], Option<u32>)]| -> PathBuf {
            let zp = dir.join(name);
            let f = File::create(&zp).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            for (entry_name, data, mode) in entries {
                let mut opts = zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Stored);
                if let Some(m) = mode {
                    opts = opts.unix_permissions(*m);
                }
                zw.start_file(*entry_name, opts).unwrap();
                zw.write_all(data).unwrap();
            }
            zw.finish().unwrap();
            zp
        };

        // Benign archive extracts cleanly.
        let good_zip = build_zip(
            "good.zip",
            &[
                ("NemPvPCoach.exe", b"MZ-good", Some(0o100755)),
                ("licenses/NOTICE.txt", b"MIT", Some(0o100644)),
            ],
        );
        let good_out = dir.join("out-good");
        extract_zip_safely(&good_zip, &good_out, MAX_EXTRACTED_BYTES, &cancel).unwrap();
        assert_eq!(fs::read(good_out.join("NemPvPCoach.exe")).unwrap(), b"MZ-good");
        assert_eq!(
            fs::read(good_out.join("licenses").join("NOTICE.txt")).unwrap(),
            b"MIT"
        );

        // Path traversal variants (Unix `..`, Windows backslash `..\`, absolute paths, drive prefix).
        for (idx, evil_name) in [
            "../evil.exe",
            "nested/../../evil.exe",
            r"..\evil.exe",
            r"nested\..\..\evil.exe",
            "/etc/evil",
            r"\Windows\evil.exe",
            "C:/evil.exe",
            r"C:\evil.exe",
        ]
        .iter()
        .enumerate()
        {
            let zp = build_zip(&format!("evil-{idx}.zip"), &[(evil_name, b"bad", None)]);
            let out = dir.join(format!("out-evil-{idx}"));
            let err = extract_zip_safely(&zp, &out, MAX_EXTRACTED_BYTES, &cancel).unwrap_err();
            assert!(
                matches!(err, ZipExtractError::UnsafePath(_)),
                "entry {evil_name:?} should fail with UnsafePath, got {err:?}"
            );
        }

        // Unix symlink entry (mode 0o120777 via add_symlink).
        let sym_zip = dir.join("sym.zip");
        {
            let f = File::create(&sym_zip).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            zw.add_symlink(
                "link",
                "/etc/passwd",
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
            zw.finish().unwrap();
        }
        let sym_out = dir.join("out-sym");
        let err = extract_zip_safely(&sym_zip, &sym_out, MAX_EXTRACTED_BYTES, &cancel).unwrap_err();
        assert!(
            matches!(err, ZipExtractError::SymlinkEntry(_)),
            "symlink entry must be rejected, got {err:?}"
        );

        // Size cap (zip bomb defense).
        let bomb_zip = build_zip("bomb.zip", &[("big.bin", &[0x55u8; 4096], None)]);
        let bomb_out = dir.join("out-bomb");
        let err = extract_zip_safely(&bomb_zip, &bomb_out, 1024, &cancel).unwrap_err();
        assert_eq!(err, ZipExtractError::SizeLimitExceeded);

        let _ = fs::remove_dir_all(&dir);
    }

    // 5. Windows .old cleanup and atomic swap logic.
    #[test]
    fn windows_old_cleanup_and_binary_swap() {
        let dir = unique_temp_dir("nem-pvp-swap");
        let current_exe = dir.join("NemPvPCoach.exe");
        let staged_dir = dir.join("staged");
        fs::create_dir_all(&staged_dir).unwrap();
        let staged_exe = staged_dir.join("NemPvPCoach.exe");

        fs::write(&current_exe, b"old-binary-v0.3.0").unwrap();
        fs::write(&staged_exe, b"new-binary-v0.4.0").unwrap();

        // Pre-existing stale .old and .new files are cleaned silently.
        let old_path = old_binary_path(&current_exe);
        let new_path = new_binary_path(&current_exe);
        assert_eq!(
            old_path.file_name().unwrap().to_str().unwrap(),
            "NemPvPCoach.exe.old"
        );
        fs::write(&old_path, b"stale-old").unwrap();
        fs::write(&new_path, b"stale-new").unwrap();
        cleanup_stale_old_binary_for(&current_exe);
        assert!(!old_path.exists());
        assert!(!new_path.exists());

        // Swap replaces current_exe and leaves the previous binary at <exe>.old.
        let rotated = swap_windows_binary(&current_exe, &staged_exe).unwrap();
        assert_eq!(rotated, old_path);
        assert_eq!(fs::read(&current_exe).unwrap(), b"new-binary-v0.4.0");
        assert_eq!(fs::read(&old_path).unwrap(), b"old-binary-v0.3.0");
        assert!(!new_path.exists());

        // Subsequent startup cleanup removes <exe>.old cleanly.
        cleanup_stale_old_binary_for(&current_exe);
        assert!(!old_path.exists());
        assert_eq!(fs::read(&current_exe).unwrap(), b"new-binary-v0.4.0");

        let _ = fs::remove_dir_all(&dir);
    }

    // B4: Windows checked rollback error propagation on swap failure and spawn failure.
    #[test]
    fn windows_swap_and_relaunch_checked_rollback_and_error_propagation() {
        let dir = unique_temp_dir("nem-pvp-b4-rollback");
        let current_exe = dir.join("NemPvPCoach.exe");
        let staged_exe = dir.join("staged").join("NemPvPCoach.exe");
        fs::create_dir_all(staged_exe.parent().unwrap()).unwrap();
        let old_path = old_binary_path(&current_exe);
        let new_path = new_binary_path(&current_exe);

        // Case 1: Second move fails, rollback succeeds -> original restored, error describes failure.
        fs::write(&current_exe, b"old-v0.3.0").unwrap();
        fs::write(&staged_exe, b"new-v0.4.0").unwrap();
        let mut calls = 0usize;
        let err = swap_windows_binary_with(&current_exe, &staged_exe, |from, to| {
            calls += 1;
            if calls == 2 {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "simulated swap lock",
                ));
            }
            win_fs::move_replace(from, to)
        })
        .unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("simulated swap lock"), "unexpected error: {msg}");
        assert!(msg.contains("original binary restored"), "unexpected error: {msg}");
        assert_eq!(fs::read(&current_exe).unwrap(), b"old-v0.3.0");
        assert!(!old_path.exists());
        assert!(!new_path.exists());

        // Case 2: Second move fails AND rollback fails -> error includes BOTH errors.
        let mut calls = 0usize;
        let err = swap_windows_binary_with(&current_exe, &staged_exe, |from, to| {
            calls += 1;
            match calls {
                1 => win_fs::move_replace(from, to),
                2 => Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "swap-move-denied",
                )),
                3 => Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "rollback-restore-denied",
                )),
                _ => unreachable!(),
            }
        })
        .unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("swap-move-denied"), "unexpected error: {msg}");
        assert!(
            msg.contains("rollback-restore-denied"),
            "rollback failure must be surfaced: {msg}"
        );
        // Clean up the intentionally unrestored fixture before next case.
        let _ = fs::remove_file(&old_path);
        let _ = fs::remove_file(&new_path);

        // Case 3: Spawn fails after swap, rollback succeeds -> original restored.
        fs::write(&current_exe, b"old-v0.3.0").unwrap();
        let err = swap_and_relaunch_windows_with(
            &current_exe,
            &staged_exe,
            win_fs::move_replace,
            |_| {
                Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "spawn-blocked",
                ))
            },
        )
        .unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("spawn-blocked"), "unexpected error: {msg}");
        assert!(msg.contains("original binary restored"), "unexpected error: {msg}");
        assert_eq!(fs::read(&current_exe).unwrap(), b"old-v0.3.0");
        assert!(!old_path.exists());
        assert!(!new_path.exists());

        // Case 4: Spawn fails after swap AND rollback restore fails -> error includes BOTH errors.
        let mut move_calls = 0usize;
        let err = swap_and_relaunch_windows_with(
            &current_exe,
            &staged_exe,
            |from, to| {
                move_calls += 1;
                if move_calls == 4 {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "spawn-rollback-restore-failed",
                    ));
                }
                win_fs::move_replace(from, to)
            },
            |_| Err(io::Error::new(io::ErrorKind::Other, "spawn-crashed")),
        )
        .unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("spawn-crashed"), "unexpected error: {msg}");
        assert!(
            msg.contains("spawn-rollback-restore-failed"),
            "spawn rollback failure must be surfaced: {msg}"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn macos_bundle_and_translocation_detection() {
        let app_exe = Path::new("/Applications/Nem PvP Coach.app/Contents/MacOS/NemPvPCoach");
        assert_eq!(
            detect_running_macos_bundle(app_exe),
            Some(PathBuf::from("/Applications/Nem PvP Coach.app"))
        );
        assert!(!is_app_translocated(app_exe));
        assert!(is_applications_path(Path::new(
            "/Applications/Nem PvP Coach.app"
        )));

        let translocated = Path::new(
            "/private/var/folders/xx/yy/T/AppTranslocation/1234/d/Nem PvP Coach.app/Contents/MacOS/NemPvPCoach",
        );
        assert!(is_app_translocated(translocated));

        let dev_bin = Path::new("/Users/dev/project/target/debug/NemPvPCoach");
        assert_eq!(detect_running_macos_bundle(dev_bin), None);

        let stage = unique_temp_dir("nem-pvp-mac-stage");
        assert_eq!(find_macos_app_in_stage(&stage), None);
        let bundle = stage.join("Nem PvP Coach.app");
        let contents_dir = bundle.join("Contents");
        let macos_dir = contents_dir.join("MacOS");
        fs::create_dir_all(&macos_dir).unwrap();
        fs::write(macos_dir.join("NemPvPCoach"), b"macho").unwrap();

        // B5: Bundle missing Contents/Info.plist MUST be rejected.
        assert!(!is_valid_macos_app_bundle(&bundle));
        assert_eq!(find_macos_app_in_stage(&stage), None);

        // Adding regular Contents/Info.plist makes the bundle valid.
        fs::write(contents_dir.join("Info.plist"), b"<plist/>").unwrap();
        assert!(is_valid_macos_app_bundle(&bundle));
        assert_eq!(find_macos_app_in_stage(&stage), Some(bundle.clone()));

        // Removing the binary while keeping Info.plist MUST be rejected.
        fs::remove_file(macos_dir.join("NemPvPCoach")).unwrap();
        assert!(!is_valid_macos_app_bundle(&bundle));
        assert_eq!(find_macos_app_in_stage(&stage), None);

        let _ = fs::remove_dir_all(&stage);
    }

    // B5: macOS in-place swap keeps backup until `open` exits 0, and rolls back on failure.
    #[test]
    fn macos_bundle_swap_keeps_backup_until_open_succeeds_and_rolls_back_on_failure() {
        let dir = unique_temp_dir("nem-pvp-b5-mac-swap");
        let mk_bundle = |root: &Path, bin_bytes: &[u8], plist_bytes: &[u8]| {
            let contents = root.join("Contents");
            let macos = contents.join("MacOS");
            fs::create_dir_all(&macos).unwrap();
            fs::write(macos.join("NemPvPCoach"), bin_bytes).unwrap();
            fs::write(contents.join("Info.plist"), plist_bytes).unwrap();
        };

        let apps_dir = dir.join("Applications");
        let bundle = apps_dir.join("Nem PvP Coach.app");
        let old_bundle = old_binary_path(&bundle);
        let staged_app = dir.join("stage").join("Nem PvP Coach.app");

        // 1. Successful relaunch: backup remains intact during `open` and is removed only after Ok(()).
        mk_bundle(&bundle, b"macho-v0.3.0", b"plist-v0.3.0");
        mk_bundle(&staged_app, b"macho-v0.4.0", b"plist-v0.4.0");
        let mut saw_backup_during_open = false;
        swap_and_relaunch_macos_bundle_with(
            &bundle,
            &staged_app,
            copy_dir_recursive,
            rename_path,
            |launched| {
                assert_eq!(launched, bundle);
                assert!(
                    old_bundle.exists(),
                    "backup bundle must remain intact until open exits 0"
                );
                assert_eq!(
                    fs::read(old_bundle.join("Contents/MacOS/NemPvPCoach")).unwrap(),
                    b"macho-v0.3.0"
                );
                assert_eq!(
                    fs::read(launched.join("Contents/MacOS/NemPvPCoach")).unwrap(),
                    b"macho-v0.4.0"
                );
                saw_backup_during_open = true;
                Ok(())
            },
        )
        .unwrap();
        assert!(saw_backup_during_open);
        assert!(
            !old_bundle.exists(),
            "backup bundle must be removed after open exits 0"
        );
        assert_eq!(
            fs::read(bundle.join("Contents/MacOS/NemPvPCoach")).unwrap(),
            b"macho-v0.4.0"
        );

        // 2. Non-zero exit / failed `open`: rolls back to original bundle cleanly.
        let _ = fs::remove_dir_all(&bundle);
        mk_bundle(&bundle, b"macho-v0.3.0", b"plist-v0.3.0");
        let err = swap_and_relaunch_macos_bundle_with(
            &bundle,
            &staged_app,
            copy_dir_recursive,
            rename_path,
            |_| Err("open exited with status exit status: 1".to_string()),
        )
        .unwrap_err();
        match err {
            MacSwapError::RolledBack(msg) => {
                assert!(msg.contains("exit status: 1"), "unexpected error: {msg}");
                assert!(msg.contains("original app restored"), "unexpected error: {msg}");
            }
            other => panic!("expected MacSwapError::RolledBack, got {other:?}"),
        }
        assert_eq!(
            fs::read(bundle.join("Contents/MacOS/NemPvPCoach")).unwrap(),
            b"macho-v0.3.0"
        );
        assert_eq!(
            fs::read(bundle.join("Contents/Info.plist")).unwrap(),
            b"plist-v0.3.0"
        );
        assert!(!old_bundle.exists());

        // 3. `open` fails AND rollback rename fails -> returns RollbackFailed with both errors.
        let mut rename_calls = 0usize;
        let err = swap_and_relaunch_macos_bundle_with(
            &bundle,
            &staged_app,
            copy_dir_recursive,
            |from, to| {
                rename_calls += 1;
                if rename_calls == 4 {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "mac-rollback-denied",
                    ));
                }
                fs::rename(from, to)
            },
            |_| Err("failed to spawn open: ENOENT".to_string()),
        )
        .unwrap_err();
        match err {
            MacSwapError::RollbackFailed(msg) => {
                assert!(msg.contains("failed to spawn open"), "unexpected error: {msg}");
                assert!(
                    msg.contains("mac-rollback-denied"),
                    "rollback failure must be surfaced: {msg}"
                );
            }
            other => panic!("expected MacSwapError::RollbackFailed, got {other:?}"),
        }

        // 4. Staged bundle missing Info.plist is rejected before touching existing bundle.
        let bad_stage = dir.join("bad-stage").join("Nem PvP Coach.app");
        fs::create_dir_all(bad_stage.join("Contents/MacOS")).unwrap();
        fs::write(bad_stage.join("Contents/MacOS/NemPvPCoach"), b"no-plist").unwrap();
        let err = swap_and_relaunch_macos_bundle_with(
            &bundle,
            &bad_stage,
            copy_dir_recursive,
            rename_path,
            |_| panic!("relaunch must not run for invalid staged bundle"),
        )
        .unwrap_err();
        assert!(matches!(err, MacSwapError::RolledBack(_)));

        let _ = fs::remove_dir_all(&dir);
    }

    // B2 Round 2: Strict row syntax (reject whitespace-only lines and extra `\r`, allow literally empty lines).
    #[test]
    fn sha256sums_strict_row_syntax_whitespace_and_extra_cr() {
        let win_hex = sha256_hex(b"win-bytes");
        let mac_hex = sha256_hex(b"mac-bytes");
        let target = "Nem-PvP-Coach-v0.4.0-windows-x64.zip";

        // Literally empty lines (LF and single CRLF) are allowed.
        let with_empty_lf = format!(
            "\n{win_hex}  {target}\n\n{mac_hex}  Nem-PvP-Coach-v0.4.0-macos-universal.zip\n\n"
        );
        assert!(parse_sha256sums(&with_empty_lf, target).is_ok());

        let with_empty_crlf = format!(
            "\r\n{win_hex}  {target}\r\n\r\n{mac_hex}  Nem-PvP-Coach-v0.4.0-macos-universal.zip\r\n"
        );
        assert!(parse_sha256sums(&with_empty_crlf, target).is_ok());

        // Whitespace-only lines MUST be rejected.
        for bad in [
            format!("{win_hex}  {target}\n   \n"),
            format!("{win_hex}  {target}\n\t\n"),
            format!("  \n{win_hex}  {target}\n"),
            format!("{win_hex}  {target}\r\n   \r\n"),
        ] {
            assert_eq!(
                parse_sha256sums(&bad, target),
                Err(ChecksumError::MalformedHash),
                "whitespace-only line must be rejected: {bad:?}"
            );
        }

        // Extra carriage returns (`\r\r\n`, bare `\r`, or `\r`-only row) MUST be rejected.
        for bad in [
            format!("{win_hex}  {target}\r\r\n"),
            format!("{win_hex}  {target}\n{mac_hex}  Nem-PvP-Coach-v0.4.0-macos-universal.zip\r\r\n"),
            format!("{win_hex}  {target}\n\r\r\n"),
            format!("{win_hex}  {target}\r"),
        ] {
            assert_eq!(
                parse_sha256sums(&bad, target),
                Err(ChecksumError::MalformedHash),
                "extra CR must be rejected: {bad:?}"
            );
        }
    }

    // B4 Round 2: Windows retry guard preserves existing `.old` backup when live exe is missing (or backup already exists).
    #[test]
    fn windows_swap_retry_preserves_existing_backup() {
        let dir = unique_temp_dir("nem-pvp-b4-retry-guard");
        let current_exe = dir.join("NemPvPCoach.exe");
        let staged_exe = dir.join("staged").join("NemPvPCoach.exe");
        fs::create_dir_all(staged_exe.parent().unwrap()).unwrap();
        let old_path = old_binary_path(&current_exe);
        let new_path = new_binary_path(&current_exe);

        fs::write(&staged_exe, b"new-v0.4.0").unwrap();
        fs::write(&old_path, b"original-working-v0.3.0").unwrap();

        // Case 1: `!live.exists() && backup.exists()` -> abort, never move/delete backup.
        assert!(!current_exe.exists());
        let err = swap_windows_binary_with(&current_exe, &staged_exe, |_, _| {
            panic!("move_fn must not be called when backup is preserved on missing live exe");
        })
        .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert!(
            err.to_string().contains("live executable"),
            "unexpected error: {err}"
        );
        assert_eq!(
            fs::read(&old_path).unwrap(),
            b"original-working-v0.3.0",
            "backup must remain intact"
        );
        assert!(!current_exe.exists());
        assert!(!new_path.exists());

        // Case 2: `live.exists() && backup.exists()` (failed park + failed restore) -> abort, never overwrite backup.
        fs::write(&current_exe, b"broken-v0.4.0").unwrap();
        let err = swap_windows_binary_with(&current_exe, &staged_exe, |_, _| {
            panic!("move_fn must not be called when prior backup still exists");
        })
        .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(
            fs::read(&old_path).unwrap(),
            b"original-working-v0.3.0",
            "original backup must not be overwritten on retry"
        );
        assert!(!new_path.exists());

        let _ = fs::remove_dir_all(&dir);
    }

    // B5 Round 2: macOS retry guard preserves existing `.old` backup bundle when live bundle is missing (or backup already exists).
    #[test]
    fn macos_bundle_swap_retry_preserves_existing_backup() {
        let dir = unique_temp_dir("nem-pvp-b5-retry-guard");
        let mk_bundle = |root: &Path, bin_bytes: &[u8], plist_bytes: &[u8]| {
            let contents = root.join("Contents");
            let macos = contents.join("MacOS");
            fs::create_dir_all(&macos).unwrap();
            fs::write(macos.join("NemPvPCoach"), bin_bytes).unwrap();
            fs::write(contents.join("Info.plist"), plist_bytes).unwrap();
        };

        let apps_dir = dir.join("Applications");
        let bundle = apps_dir.join("Nem PvP Coach.app");
        let old_bundle = old_binary_path(&bundle);
        let staged_app = dir.join("stage").join("Nem PvP Coach.app");

        mk_bundle(&staged_app, b"macho-v0.4.0", b"plist-v0.4.0");
        mk_bundle(&old_bundle, b"macho-original-v0.3.0", b"plist-original-v0.3.0");

        // Case 1: `!live_bundle.exists() && backup_bundle.exists()` -> abort with RollbackFailed, preserving backup.
        assert!(!bundle.exists());
        let err = swap_and_relaunch_macos_bundle_with(
            &bundle,
            &staged_app,
            |_, _| panic!("copy_fn must not run when backup must be preserved"),
            |_, _| panic!("rename_fn must not run when backup must be preserved"),
            |_| panic!("relaunch_fn must not run when backup must be preserved"),
        )
        .unwrap_err();
        match err {
            MacSwapError::RollbackFailed(msg) => {
                assert!(
                    msg.contains("live app bundle"),
                    "unexpected error: {msg}"
                );
            }
            other => panic!("expected MacSwapError::RollbackFailed, got {other:?}"),
        }
        assert_eq!(
            fs::read(old_bundle.join("Contents/MacOS/NemPvPCoach")).unwrap(),
            b"macho-original-v0.3.0",
            "backup bundle binary must remain intact"
        );
        assert_eq!(
            fs::read(old_bundle.join("Contents/Info.plist")).unwrap(),
            b"plist-original-v0.3.0",
            "backup bundle plist must remain intact"
        );
        assert!(!bundle.exists());

        // Case 2: `live_bundle.exists() && backup_bundle.exists()` -> abort with RollbackFailed, preserving backup.
        mk_bundle(&bundle, b"macho-broken-v0.4.0", b"plist-broken-v0.4.0");
        let err = swap_and_relaunch_macos_bundle_with(
            &bundle,
            &staged_app,
            |_, _| panic!("copy_fn must not run when prior backup exists"),
            |_, _| panic!("rename_fn must not run when prior backup exists"),
            |_| panic!("relaunch_fn must not run when prior backup exists"),
        )
        .unwrap_err();
        assert!(matches!(err, MacSwapError::RollbackFailed(_)));
        assert_eq!(
            fs::read(old_bundle.join("Contents/MacOS/NemPvPCoach")).unwrap(),
            b"macho-original-v0.3.0",
            "backup bundle must not be deleted on retry"
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
