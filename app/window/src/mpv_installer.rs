//! User-initiated, SHA-256-verified official `mpv-player/mpv v0.42.0` `.zip` sidecar installer
//! (`ADR-0008`).
//!
//! Zero new Cargo dependencies: reuses workspace `ureq`, `rustls`, `ring`, `webpki-roots`, `sha2`,
//! and `zip = "9"`. Zero automatic downloads at startup — only runs when explicitly triggered by
//! the user. On non-Windows targets, reports `ExternalGuidance` (Homebrew / `mpv.app`).

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fmt,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use url::{Host, Url};
use zip::ZipArchive;

/// Pinned official `mpv-player/mpv` tagged release (`ADR-0008`).
pub const PINNED_MPV_TAG: &str = "v0.42.0";
pub const PINNED_MPV_ASSET: &str = "mpv-v0.42.0-x86_64-pc-windows-msvc.zip";
pub const PINNED_MPV_URL: &str = "https://github.com/mpv-player/mpv/releases/download/v0.42.0/mpv-v0.42.0-x86_64-pc-windows-msvc.zip";
pub const PINNED_MPV_SHA256: &str =
    "8dd69cbab079086765fa5d873c09513b2834b85d146c1301718a757e8c0595ef";
pub const PINNED_MPV_SIZE_BYTES: u64 = 28_696_222;

pub const MAX_MPV_ARCHIVE_BYTES: u64 = 80 * 1024 * 1024;
pub const MAX_MPV_ZIP_ENTRIES: usize = 256;
pub const MAX_MPV_DECOMPRESSED_BYTES: u64 = 256 * 1024 * 1024;
pub const MAX_MPV_REDIRECT_HOPS: usize = 5;
pub const MPV_DOWNLOAD_STALL_TIMEOUT: Duration = Duration::from_secs(15);
pub const MPV_DOWNLOAD_TOTAL_TIMEOUT: Duration = Duration::from_secs(300);
pub const MPV_SMOKE_CHECK_TIMEOUT: Duration = Duration::from_secs(5);
const SOCKET_READ_TIMEOUT: Duration = Duration::from_secs(2);
const STREAM_CHUNK_BYTES: usize = 16 * 1024;

pub const ALLOWED_MPV_HOSTS: &[&str] = &[
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
];

pub const VCPP_RUNTIME_HINT: &str = "Microsoft Visual C++ 2015-2022 Redistributable (x64)";

/// Platform capability for 1-click managed `mpv` installation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MpvInstallCapability {
    Supported,
    ExternalGuidance {
        command: &'static str,
        url: &'static str,
    },
}

/// Return managed `mpv` installation capability for a target OS (`is_windows`), keeping both
/// variants live and testable across Windows and macOS without `#[allow(dead_code)]`.
pub const fn mpv_install_capability_for(is_windows: bool) -> MpvInstallCapability {
    if is_windows {
        MpvInstallCapability::Supported
    } else {
        macos_external_guidance()
    }
}

/// Return current platform's managed `mpv` installation capability.
pub const fn mpv_install_capability() -> MpvInstallCapability {
    mpv_install_capability_for(cfg!(windows))
}

/// Canonical external `mpv` guidance for non-Windows targets (also unit-tested on Windows).
pub const fn macos_external_guidance() -> MpvInstallCapability {
    MpvInstallCapability::ExternalGuidance {
        command: "brew install mpv",
        url: "https://mpv.io/installation/",
    }
}

/// Return the managed `mpv` install directory (`<data_dir>\players\mpv`).
pub fn managed_mpv_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("players").join("mpv")
}

/// Return the managed `mpv` executable path (`<data_dir>\players\mpv\mpv.exe`).
pub fn managed_mpv_exe_path(data_dir: &Path) -> PathBuf {
    managed_mpv_dir(data_dir).join("mpv.exe")
}

/// Metadata written to `<data_dir>\players\mpv\installed.json` after verification passes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledMpvInfo {
    pub tag: String,
    pub asset: String,
    pub sha256: String,
    pub installed_at_utc_ms: i64,
    #[serde(skip)]
    pub exe_path: PathBuf,
}

/// Detect an already-installed managed `mpv` sidecar under `<data_dir>\players\mpv\`.
pub fn detect_installed_mpv(data_dir: &Path) -> Option<InstalledMpvInfo> {
    let dir = managed_mpv_dir(data_dir);
    let exe_path = dir.join("mpv.exe");
    if !exe_path.is_file() {
        return None;
    }
    let meta_path = dir.join("installed.json");
    let raw = fs::read_to_string(meta_path).ok()?;
    let mut info: InstalledMpvInfo = serde_json::from_str(&raw).ok()?;
    info.exe_path = exe_path;
    Some(info)
}

/// Remove strictly `<data_dir>\players\mpv\`.
pub fn uninstall_managed_mpv(data_dir: &Path) -> io::Result<()> {
    let dir = managed_mpv_dir(data_dir);
    match fs::remove_dir_all(&dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// Live UI status of the managed `mpv` installer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MpvInstallStatus {
    Idle,
    Downloading {
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
    },
    Verifying,
    Installed(InstalledMpvInfo),
    Error(String),
}

/// Structured error for managed `mpv` installation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MpvInstallError {
    UnsupportedPlatform,
    Cancelled,
    Network(String),
    StallTimeout,
    TotalTimeout,
    TooLarge(u64),
    ChecksumMismatch { expected: String, actual: String },
    InvalidArchive(String),
    MissingRequiredFile(String),
    InvalidBinary(String),
    SmokeCheckFailed(String),
    Io(String),
}

impl fmt::Display for MpvInstallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedPlatform => {
                write!(f, "1-click mpv installation is only supported on Windows.")
            }
            Self::Cancelled => write!(f, "mpv download cancelled."),
            Self::Network(msg) => write!(f, "Download failed: {msg}"),
            Self::StallTimeout => write!(
                f,
                "Download stalled with no data received for 15 s. Please retry."
            ),
            Self::TotalTimeout => write!(
                f,
                "Download exceeded the 5-minute time limit. Please retry."
            ),
            Self::TooLarge(limit) => write!(
                f,
                "Download exceeded maximum allowed size ({} MiB).",
                limit / (1024 * 1024)
            ),
            Self::ChecksumMismatch { expected, actual } => write!(
                f,
                "SHA-256 verification failed (expected {}, got {}).",
                &expected[..expected.len().min(12)],
                &actual[..actual.len().min(12)]
            ),
            Self::InvalidArchive(msg) => write!(f, "Invalid mpv archive: {msg}"),
            Self::MissingRequiredFile(name) => {
                write!(f, "mpv archive is missing required file '{name}'.")
            }
            Self::InvalidBinary(name) => {
                write!(f, "'{name}' failed Windows PE executable verification.")
            }
            Self::SmokeCheckFailed(msg) => write!(f, "{msg}"),
            Self::Io(msg) => write!(f, "Could not install mpv: {msg}"),
        }
    }
}

impl std::error::Error for MpvInstallError {}

/// Single-hop HTTP response returned by `MpvHttpClient`.
pub struct MpvHopResponse {
    pub status: u16,
    pub location: Option<String>,
    pub content_length: Option<u64>,
    pub body: Box<dyn Read + Send>,
}

/// Injectable single-hop HTTP client seam for offline `GV17` tests.
pub trait MpvHttpClient: Send + Sync {
    fn get_hop(
        &self,
        url: &str,
        per_read_timeout: Duration,
    ) -> Result<MpvHopResponse, MpvInstallError>;
}

/// Result of running staged `mpv.exe --version` pre-promotion smoke check (`R1`, `C1`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SmokeCheckResult {
    Ok,
    Failed(String),
    TimedOut,
}

/// Injectable pre-promotion smoke check runner seam (`R1`, `C1`).
pub trait MpvSmokeRunner: Send + Sync {
    fn run_version_check(&self, exe_path: &Path, timeout: Duration) -> SmokeCheckResult;
}

/// Wraps `ureq`'s `BodyReader` to map wrapped `ureq::Error::Timeout(_)` errors (`ErrorKind::Other`
/// in `ureq 3.6`) back to `io::ErrorKind::TimedOut` so the outer download loop honors the full
/// 15 s stall budget rather than aborting after the 2 s per-read socket tick (`F2`).
struct TimeoutMappingReader<R>(R);

impl<R: Read> Read for TimeoutMappingReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf).map_err(|e| {
            let is_ureq_timeout = e
                .get_ref()
                .and_then(|inner| inner.downcast_ref::<ureq::Error>())
                .is_some_and(|ue| matches!(ue, ureq::Error::Timeout(_)));
            if is_ureq_timeout {
                io::Error::new(io::ErrorKind::TimedOut, e)
            } else {
                e
            }
        })
    }
}

/// Production `ureq` + `rustls` (`ring` + `webpki-roots`) HTTP client with `max_redirects(0)`.
pub struct UreqMpvHttpClient;

impl MpvHttpClient for UreqMpvHttpClient {
    fn get_hop(
        &self,
        url: &str,
        per_read_timeout: Duration,
    ) -> Result<MpvHopResponse, MpvInstallError> {
        // Pure-Rust TLS via ring (matches `self_update.rs` and `updater.rs`; `ureq` is built
        // with `rustls-no-provider` so omitting this panics with "No CryptoProvider for Rustls").
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let tls = TlsConfig::builder()
            .provider(TlsProvider::Rustls)
            .root_certs(RootCerts::WebPki)
            .unversioned_rustls_crypto_provider(provider)
            .build();
        let cfg = ureq::Agent::config_builder()
            .tls_config(tls)
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_recv_response(Some(Duration::from_secs(15)))
            .timeout_per_read(Some(per_read_timeout))
            .build();
        let agent: ureq::Agent = cfg.into();

        let resp = agent
            .get(url)
            .header(
                "User-Agent",
                concat!("Nem-PvP-Coach/", env!("CARGO_PKG_VERSION")),
            )
            .call()
            .map_err(|e| MpvInstallError::Network(e.to_string()))?;

        let status = resp.status().as_u16();
        let location = resp
            .headers()
            .get("location")
            .and_then(|v| v.to_str().ok())
            .map(ToOwned::to_owned);
        let content_length = resp
            .headers()
            .get("content-length")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<u64>().ok());
        let body: Box<dyn Read + Send> =
            Box::new(TimeoutMappingReader(resp.into_body().into_reader()));
        Ok(MpvHopResponse {
            status,
            location,
            content_length,
            body,
        })
    }
}

/// Production pre-promotion `mpv.exe --version` smoke runner (`C1`).
///
/// Suppresses Windows missing-DLL modal dialogs (`SetErrorMode`), spawns `mpv.exe --version`
/// with `CREATE_NO_WINDOW`, and kills + reaps the child process before returning on timeout so
/// staging cleanup never fails with a locked executable handle.
pub struct OsMpvSmokeRunner;

impl MpvSmokeRunner for OsMpvSmokeRunner {
    fn run_version_check(&self, exe_path: &Path, timeout: Duration) -> SmokeCheckResult {
        let mut cmd = Command::new(exe_path);
        cmd.arg("--version");
        run_command_with_timeout(&mut cmd, timeout)
    }
}

fn run_command_with_timeout(cmd: &mut Command, timeout: Duration) -> SmokeCheckResult {
    #[cfg(windows)]
    let _err_mode = WinErrorModeGuard::suppress_critical_dialogs();

    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return SmokeCheckResult::Failed(format!("spawn failed: {e}")),
    };

    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                return if status.success() {
                    SmokeCheckResult::Ok
                } else {
                    SmokeCheckResult::Failed(format!("exited with {status}"))
                };
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    // C1: Explicitly kill and wait for the child before deleting staging!
                    let _ = child.kill();
                    let _ = child.wait();
                    return SmokeCheckResult::TimedOut;
                }
                thread::sleep(Duration::from_millis(20));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return SmokeCheckResult::Failed(format!("wait failed: {e}"));
            }
        }
    }
}

#[cfg(windows)]
struct WinErrorModeGuard {
    previous: windows::Win32::System::Diagnostics::Debug::THREAD_ERROR_MODE,
}

#[cfg(windows)]
impl WinErrorModeGuard {
    fn suppress_critical_dialogs() -> Self {
        use windows::Win32::System::Diagnostics::Debug::{
            SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SEM_NOOPENFILEERRORBOX, SetErrorMode,
        };
        let mask = SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX | SEM_NOOPENFILEERRORBOX;
        // SAFETY: `SetErrorMode` sets process error-dialog suppression flags (inherited by child
        // processes so missing VC++ DLLs never hang behind a modal dialog) and returns the old mask.
        let previous = unsafe { SetErrorMode(mask) };
        Self { previous }
    }
}

#[cfg(windows)]
impl Drop for WinErrorModeGuard {
    fn drop(&mut self) {
        use windows::Win32::System::Diagnostics::Debug::SetErrorMode;
        // SAFETY: Restores the previous process error mode saved in `suppress_critical_dialogs`.
        let _ = unsafe { SetErrorMode(self.previous) };
    }
}

/// Configurable parameters for `install_mpv_with` (defaults to pinned `mpv v0.42.0`).
#[derive(Clone, Debug)]
pub struct MpvInstallSpec {
    pub tag: String,
    pub asset: String,
    pub url: String,
    pub expected_sha256: String,
    pub max_archive_bytes: u64,
    pub stall_timeout: Duration,
    pub total_timeout: Duration,
    pub smoke_timeout: Duration,
}

impl Default for MpvInstallSpec {
    fn default() -> Self {
        Self {
            tag: PINNED_MPV_TAG.to_string(),
            asset: PINNED_MPV_ASSET.to_string(),
            url: PINNED_MPV_URL.to_string(),
            expected_sha256: PINNED_MPV_SHA256.to_string(),
            max_archive_bytes: MAX_MPV_ARCHIVE_BYTES,
            stall_timeout: MPV_DOWNLOAD_STALL_TIMEOUT,
            total_timeout: MPV_DOWNLOAD_TOTAL_TIMEOUT,
            smoke_timeout: MPV_SMOKE_CHECK_TIMEOUT,
        }
    }
}

/// Strictly validate an HTTPS GitHub download/redirect URL (`ADR-0008`).
/// Rejects HTTP, userinfo, IP literals, non-default ports, and hosts outside `ALLOWED_MPV_HOSTS`.
pub fn validate_mpv_url(raw: &str) -> Result<Url, MpvInstallError> {
    let url = Url::parse(raw)
        .map_err(|e| MpvInstallError::Network(format!("invalid URL '{raw}': {e}")))?;
    if url.scheme() != "https" {
        return Err(MpvInstallError::Network(format!(
            "disallowed URL scheme '{}': HTTPS required",
            url.scheme()
        )));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(MpvInstallError::Network(
            "URL userinfo is not allowed".to_string(),
        ));
    }
    if let Some(port) = url.port()
        && port != 443
    {
        return Err(MpvInstallError::Network(format!(
            "non-default port {port} is not allowed"
        )));
    }
    let host_str = match url.host() {
        Some(Host::Domain(d)) => d.to_ascii_lowercase(),
        Some(Host::Ipv4(_)) | Some(Host::Ipv6(_)) => {
            return Err(MpvInstallError::Network(
                "IP literal hosts are not allowed".to_string(),
            ));
        }
        None => {
            return Err(MpvInstallError::Network("URL missing host".to_string()));
        }
    };
    if !ALLOWED_MPV_HOSTS.contains(&host_str.as_str()) {
        return Err(MpvInstallError::Network(format!(
            "host '{host_str}' is not in the GitHub release allowlist"
        )));
    }
    Ok(url)
}

/// Download, SHA-256 verify, allowlist-extract, smoke-check, and atomically install `mpv`
/// into `<data_dir>\players\mpv\` using injectable HTTP and smoke-check seams.
pub fn install_mpv_with<F>(
    data_dir: &Path,
    spec: &MpvInstallSpec,
    http: &dyn MpvHttpClient,
    smoke: &dyn MpvSmokeRunner,
    cancel: &AtomicBool,
    mut on_status: F,
) -> Result<InstalledMpvInfo, MpvInstallError>
where
    F: FnMut(MpvInstallStatus),
{
    let install_dir = managed_mpv_dir(data_dir);
    let staging_dir = install_dir.join(format!(".staging-{}", std::process::id()));
    let _ = fs::remove_dir_all(&staging_dir);
    fs::create_dir_all(&staging_dir)
        .map_err(|e| MpvInstallError::Io(format!("create staging dir: {e}")))?;

    struct StagingCleanup(PathBuf);
    impl Drop for StagingCleanup {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = StagingCleanup(staging_dir.clone());

    if cancel.load(Ordering::SeqCst) {
        return Err(MpvInstallError::Cancelled);
    }

    // 1. Follow up to MAX_MPV_REDIRECT_HOPS strictly allowlisted HTTPS hops.
    let mut current_url = validate_mpv_url(&spec.url)?;
    let per_read = spec.stall_timeout.min(SOCKET_READ_TIMEOUT);
    let mut resp_opt: Option<MpvHopResponse> = None;

    for hop in 0..=MAX_MPV_REDIRECT_HOPS {
        if cancel.load(Ordering::SeqCst) {
            return Err(MpvInstallError::Cancelled);
        }
        let resp = http.get_hop(current_url.as_str(), per_read)?;
        match resp.status {
            200 => {
                resp_opt = Some(resp);
                break;
            }
            301 | 302 | 303 | 307 | 308 => {
                if hop == MAX_MPV_REDIRECT_HOPS {
                    return Err(MpvInstallError::Network(
                        "too many HTTPS redirects".to_string(),
                    ));
                }
                let loc = resp.location.ok_or_else(|| {
                    MpvInstallError::Network("redirect response missing Location header".into())
                })?;
                let next_url = current_url
                    .join(&loc)
                    .map_err(|e| MpvInstallError::Network(format!("invalid redirect URL: {e}")))?;
                current_url = validate_mpv_url(next_url.as_str())?;
            }
            other => {
                return Err(MpvInstallError::Network(format!(
                    "unexpected HTTP status {other}"
                )));
            }
        }
    }

    let mut resp =
        resp_opt.ok_or_else(|| MpvInstallError::Network("no response received".to_string()))?;
    if let Some(len) = resp.content_length
        && len > spec.max_archive_bytes
    {
        return Err(MpvInstallError::TooLarge(spec.max_archive_bytes));
    }

    // 2. Stream archive to staging while enforcing stall timeout, total budget, size cap, and SHA-256.
    let zip_path = staging_dir.join("download.zip");
    let mut zip_file =
        File::create(&zip_path).map_err(|e| MpvInstallError::Io(format!("create zip: {e}")))?;
    let mut hasher = Sha256::new();
    let mut downloaded = 0u64;
    let total_expected = resp.content_length;
    let started = Instant::now();
    let mut last_byte_at = started;
    let mut buf = [0u8; STREAM_CHUNK_BYTES];

    on_status(MpvInstallStatus::Downloading {
        downloaded_bytes: 0,
        total_bytes: total_expected,
    });

    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err(MpvInstallError::Cancelled);
        }
        let now = Instant::now();
        if now.saturating_duration_since(started) >= spec.total_timeout {
            return Err(MpvInstallError::TotalTimeout);
        }
        if now.saturating_duration_since(last_byte_at) >= spec.stall_timeout {
            return Err(MpvInstallError::StallTimeout);
        }

        match resp.body.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                last_byte_at = Instant::now();
                downloaded = downloaded.saturating_add(n as u64);
                if downloaded > spec.max_archive_bytes {
                    return Err(MpvInstallError::TooLarge(spec.max_archive_bytes));
                }
                zip_file
                    .write_all(&buf[..n])
                    .map_err(|e| MpvInstallError::Io(format!("write zip: {e}")))?;
                hasher.update(&buf[..n]);
                on_status(MpvInstallStatus::Downloading {
                    downloaded_bytes: downloaded,
                    total_bytes: total_expected,
                });
            }
            Err(e)
                if e.kind() == io::ErrorKind::WouldBlock
                    || e.kind() == io::ErrorKind::TimedOut
                    || e.kind() == io::ErrorKind::Interrupted =>
            {
                let now = Instant::now();
                if now.saturating_duration_since(started) >= spec.total_timeout {
                    return Err(MpvInstallError::TotalTimeout);
                }
                if now.saturating_duration_since(last_byte_at) >= spec.stall_timeout {
                    return Err(MpvInstallError::StallTimeout);
                }
            }
            Err(e) => return Err(MpvInstallError::Network(e.to_string())),
        }
    }
    zip_file
        .sync_all()
        .map_err(|e| MpvInstallError::Io(format!("sync zip: {e}")))?;
    drop(zip_file);

    // 3. Fail-closed SHA-256 verification before opening the archive.
    on_status(MpvInstallStatus::Verifying);
    let actual_sha256 = hex_lower(&hasher.finalize());
    if !actual_sha256.eq_ignore_ascii_case(&spec.expected_sha256) {
        return Err(MpvInstallError::ChecksumMismatch {
            expected: spec.expected_sha256.clone(),
            actual: actual_sha256,
        });
    }

    // 4. Allowlist-only ZIP extraction into `<staging_dir>\extracted\`.
    let extract_dir = staging_dir.join("extracted");
    fs::create_dir_all(&extract_dir)
        .map_err(|e| MpvInstallError::Io(format!("create extract dir: {e}")))?;
    let extracted_names = extract_allowlisted_mpv_zip(&zip_path, &extract_dir)?;

    // 5. Pre-promotion `mpv.exe --version` smoke check (R1, C1).
    let staged_exe = extract_dir.join("mpv.exe");
    match smoke.run_version_check(&staged_exe, spec.smoke_timeout) {
        SmokeCheckResult::Ok => {}
        SmokeCheckResult::TimedOut => {
            return Err(MpvInstallError::SmokeCheckFailed(format!(
                "Staged mpv.exe could not verify within {} s (timed out). If a runtime DLL is missing, install the {VCPP_RUNTIME_HINT} and retry.",
                spec.smoke_timeout.as_secs().max(1)
            )));
        }
        SmokeCheckResult::Failed(detail) => {
            return Err(MpvInstallError::SmokeCheckFailed(format!(
                "Staged mpv.exe could not verify ({detail}). Ensure the {VCPP_RUNTIME_HINT} is installed and retry."
            )));
        }
    }

    // 6. Write `installed.json` in staging and promote allowlisted files into `<data_dir>\players\mpv\`.
    let installed_info = InstalledMpvInfo {
        tag: spec.tag.clone(),
        asset: spec.asset.clone(),
        sha256: actual_sha256,
        installed_at_utc_ms: now_utc_ms(),
        exe_path: install_dir.join("mpv.exe"),
    };
    let meta_bytes = serde_json::to_vec_pretty(&installed_info)
        .map_err(|e| MpvInstallError::Io(format!("serialize installed.json: {e}")))?;
    fs::write(extract_dir.join("installed.json"), &meta_bytes)
        .map_err(|e| MpvInstallError::Io(format!("write installed.json: {e}")))?;

    promote_extracted_files(&extract_dir, &install_dir, &extracted_names)?;

    on_status(MpvInstallStatus::Installed(installed_info.clone()));
    Ok(installed_info)
}

/// Allowlist-only ZIP extraction (`F4`, `R1`):
/// - Rejects entry count `> 256`, traversal (`..`, absolute, drive letters, null bytes),
///   and symlinks across ALL entries.
/// - Extracts strictly approved basenames (case-insensitive, stripping at most one matching
///   top-level directory prefix): required `mpv.exe` and `vulkan-1.dll` (both PE `MZ` verified),
///   optional `mpv.com`, `d3dcompiler_*.dll`, and license files (`LICENSE*`, `COPYING*`, `COPYRIGHT*`).
/// - Skips all other entries (including `.bat`/`.ps1` helper scripts) cleanly without rejecting.
fn extract_allowlisted_mpv_zip(
    zip_path: &Path,
    extract_dir: &Path,
) -> Result<Vec<String>, MpvInstallError> {
    let file =
        File::open(zip_path).map_err(|e| MpvInstallError::InvalidArchive(format!("open: {e}")))?;
    let mut archive = ZipArchive::new(file)
        .map_err(|e| MpvInstallError::InvalidArchive(format!("corrupt zip: {e}")))?;

    if archive.len() > MAX_MPV_ZIP_ENTRIES {
        return Err(MpvInstallError::InvalidArchive(format!(
            "archive has {} entries (max {MAX_MPV_ZIP_ENTRIES})",
            archive.len()
        )));
    }

    // Pass 1: Validate EVERY entry against traversal and symlinks, and detect optional shared single top-level dir.
    let mut single_prefix: Option<String> = None;
    let mut all_share_prefix = true;
    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|e| MpvInstallError::InvalidArchive(format!("read entry {i}: {e}")))?;
        let raw_name = entry
            .name()
            .map_err(|e| MpvInstallError::InvalidArchive(format!("entry {i} name: {e}")))?;
        validate_zip_entry_path(&raw_name)?;
        if is_zip_symlink(&entry) {
            return Err(MpvInstallError::InvalidArchive(format!(
                "symlink entry '{raw_name}' is not allowed"
            )));
        }
        let parts: Vec<&str> = raw_name.split('/').filter(|s| !s.is_empty()).collect();
        if parts.is_empty() {
            continue;
        }
        if parts.len() == 1 && !entry.is_dir() {
            all_share_prefix = false;
        } else if let Some(first) = parts.first() {
            match &single_prefix {
                None => single_prefix = Some((*first).to_string()),
                Some(p) if p != first => all_share_prefix = false,
                _ => {}
            }
        }
    }
    let strip_prefix = if all_share_prefix {
        single_prefix
    } else {
        None
    };

    // Pass 2: Extract strictly allowlisted files up to `MAX_MPV_DECOMPRESSED_BYTES`.
    let mut total_written = 0u64;
    let mut extracted_names: Vec<String> = Vec::new();
    let mut has_mpv_exe = false;
    let mut has_vulkan_dll = false;

    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| MpvInstallError::InvalidArchive(format!("open entry {i}: {e}")))?;
        if entry.is_dir() {
            continue;
        }
        let raw_name = entry
            .name()
            .map_err(|e| MpvInstallError::InvalidArchive(format!("entry {i} name: {e}")))?
            .into_owned();
        let parts: Vec<&str> = raw_name.split('/').filter(|s| !s.is_empty()).collect();
        let rel_parts: &[&str] = match (&strip_prefix, parts.first()) {
            (Some(pfx), Some(first)) if first == pfx => &parts[1..],
            _ => &parts[..],
        };
        // Only root-level files (after stripping at most one matching top-level directory) are considered.
        if rel_parts.len() != 1 {
            continue;
        }
        let basename = rel_parts[0];
        let Some(canonical_name) = allowlisted_target_name(basename) else {
            // Skip non-allowlisted files (such as .bat / .ps1 scripts) cleanly without rejecting archive (F4).
            continue;
        };

        let dst_path = extract_dir.join(&canonical_name);
        let mut out = File::create(&dst_path)
            .map_err(|e| MpvInstallError::Io(format!("create '{canonical_name}': {e}")))?;
        let mut buf = [0u8; 32 * 1024];
        loop {
            let n = entry.read(&mut buf).map_err(|e| {
                MpvInstallError::InvalidArchive(format!("decompress '{canonical_name}': {e}"))
            })?;
            if n == 0 {
                break;
            }
            total_written = total_written.saturating_add(n as u64);
            if total_written > MAX_MPV_DECOMPRESSED_BYTES {
                return Err(MpvInstallError::InvalidArchive(
                    "decompressed archive exceeds 256 MiB limit".to_string(),
                ));
            }
            out.write_all(&buf[..n])
                .map_err(|e| MpvInstallError::Io(format!("write '{canonical_name}': {e}")))?;
        }
        out.sync_all()
            .map_err(|e| MpvInstallError::Io(format!("sync '{canonical_name}': {e}")))?;

        if canonical_name.eq_ignore_ascii_case("mpv.exe") {
            verify_pe_mz(&dst_path, "mpv.exe")?;
            has_mpv_exe = true;
        } else if canonical_name.eq_ignore_ascii_case("vulkan-1.dll") {
            verify_pe_mz(&dst_path, "vulkan-1.dll")?;
            has_vulkan_dll = true;
        }
        extracted_names.push(canonical_name);
    }

    if !has_mpv_exe {
        return Err(MpvInstallError::MissingRequiredFile("mpv.exe".to_string()));
    }
    if !has_vulkan_dll {
        return Err(MpvInstallError::MissingRequiredFile(
            "vulkan-1.dll".to_string(),
        ));
    }

    Ok(extracted_names)
}

fn validate_zip_entry_path(raw: &str) -> Result<(), MpvInstallError> {
    if raw.contains('\0') {
        return Err(MpvInstallError::InvalidArchive(
            "archive entry contains null byte".to_string(),
        ));
    }
    if raw.starts_with('/') || raw.starts_with('\\') {
        return Err(MpvInstallError::InvalidArchive(format!(
            "absolute path entry '{raw}' is not allowed"
        )));
    }
    if raw.contains('\\') {
        return Err(MpvInstallError::InvalidArchive(format!(
            "backslash path entry '{raw}' is not allowed"
        )));
    }
    // Reject Windows drive-letter prefixes (e.g. "C:foo" or "C:/foo").
    let bytes = raw.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(MpvInstallError::InvalidArchive(format!(
            "drive-qualified path entry '{raw}' is not allowed"
        )));
    }
    for segment in raw.split('/') {
        if segment == ".." {
            return Err(MpvInstallError::InvalidArchive(format!(
                "path traversal entry '{raw}' is not allowed"
            )));
        }
    }
    Ok(())
}

fn is_zip_symlink(entry: &zip::read::ZipFile<'_, File>) -> bool {
    if entry.is_symlink() {
        return true;
    }
    entry
        .unix_mode()
        .is_some_and(|mode| (mode & 0o170_000) == 0o120_000)
}

fn allowlisted_target_name(basename: &str) -> Option<String> {
    let lower = basename.to_ascii_lowercase();
    if lower == "mpv.exe" {
        return Some("mpv.exe".to_string());
    }
    if lower == "vulkan-1.dll" {
        return Some("vulkan-1.dll".to_string());
    }
    if lower == "mpv.com" {
        return Some("mpv.com".to_string());
    }
    if lower.starts_with("d3dcompiler_") && lower.ends_with(".dll") {
        return Some(lower);
    }
    if lower.starts_with("license")
        || lower.starts_with("copying")
        || lower.starts_with("copyright")
    {
        return Some(basename.to_string());
    }
    None
}

fn verify_pe_mz(path: &Path, display_name: &str) -> Result<(), MpvInstallError> {
    let mut f = File::open(path).map_err(|e| MpvInstallError::Io(e.to_string()))?;
    let mut magic = [0u8; 2];
    if f.read_exact(&mut magic).is_err() || magic != *b"MZ" {
        return Err(MpvInstallError::InvalidBinary(display_name.to_string()));
    }
    Ok(())
}

fn promote_extracted_files(
    extract_dir: &Path,
    install_dir: &Path,
    extracted_names: &[String],
) -> Result<(), MpvInstallError> {
    fs::create_dir_all(install_dir)
        .map_err(|e| MpvInstallError::Io(format!("create install dir: {e}")))?;

    let mut all_names = extracted_names.to_vec();
    all_names.push("installed.json".to_string());

    let backup_dir = install_dir.join(format!(".prev-{}", std::process::id()));
    let _ = fs::remove_dir_all(&backup_dir);
    fs::create_dir_all(&backup_dir)
        .map_err(|e| MpvInstallError::Io(format!("create backup dir: {e}")))?;

    let mut backed_up: Vec<String> = Vec::new();
    let mut promoted: Vec<String> = Vec::new();

    for name in &all_names {
        let dst = install_dir.join(name);
        if dst.exists() {
            let bak = backup_dir.join(name);
            if let Err(e) = fs::rename(&dst, &bak) {
                rollback_promotion(install_dir, &backup_dir, &promoted, &backed_up);
                return Err(MpvInstallError::Io(format!("backup '{name}': {e}")));
            }
            backed_up.push(name.clone());
        }
        let src = extract_dir.join(name);
        if let Err(e) = fs::rename(&src, &dst) {
            rollback_promotion(install_dir, &backup_dir, &promoted, &backed_up);
            return Err(MpvInstallError::Io(format!("promote '{name}': {e}")));
        }
        promoted.push(name.clone());
    }

    let _ = fs::remove_dir_all(&backup_dir);
    Ok(())
}

fn rollback_promotion(
    install_dir: &Path,
    backup_dir: &Path,
    promoted: &[String],
    backed_up: &[String],
) {
    for name in promoted {
        let _ = fs::remove_file(install_dir.join(name));
    }
    for name in backed_up {
        let _ = fs::rename(backup_dir.join(name), install_dir.join(name));
    }
    let _ = fs::remove_dir_all(backup_dir);
}

fn hex_lower(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

fn now_utc_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn panic_payload_message(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "unexpected worker panic".to_string()
    }
}

struct TerminalStatusGuard<W: Fn()> {
    tx: Sender<MpvInstallStatus>,
    wake_ui: W,
    sent_terminal: bool,
}

impl<W: Fn()> TerminalStatusGuard<W> {
    fn send_progress(&self, status: MpvInstallStatus) {
        let _ = self.tx.send(status);
        (self.wake_ui)();
    }

    fn send_terminal(&mut self, status: MpvInstallStatus) {
        self.sent_terminal = true;
        let _ = self.tx.send(status);
        (self.wake_ui)();
    }

    fn mark_terminal_sent(&mut self) {
        self.sent_terminal = true;
    }
}

impl<W: Fn()> Drop for TerminalStatusGuard<W> {
    fn drop(&mut self) {
        if !self.sent_terminal {
            let _ = self.tx.send(MpvInstallStatus::Error(
                "mpv download stopped unexpectedly. Please retry.".to_string(),
            ));
            (self.wake_ui)();
        }
    }
}

/// Async worker wrapping a user-triggered managed `mpv` installation with live progress and cancel.
pub struct MpvInstallerWorker {
    cancel: Arc<AtomicBool>,
    status_rx: Receiver<MpvInstallStatus>,
    join: Option<JoinHandle<()>>,
}

impl MpvInstallerWorker {
    pub fn spawn(
        data_dir: PathBuf,
        wake_ui: impl Fn() + Send + 'static,
    ) -> Result<Self, MpvInstallError> {
        if !matches!(mpv_install_capability(), MpvInstallCapability::Supported) {
            return Err(MpvInstallError::UnsupportedPlatform);
        }
        Self::spawn_with(
            data_dir,
            MpvInstallSpec::default(),
            Box::new(UreqMpvHttpClient),
            Box::new(OsMpvSmokeRunner),
            wake_ui,
        )
    }

    pub(crate) fn spawn_with(
        data_dir: PathBuf,
        spec: MpvInstallSpec,
        http: Box<dyn MpvHttpClient>,
        smoke: Box<dyn MpvSmokeRunner>,
        wake_ui: impl Fn() + Send + 'static,
    ) -> Result<Self, MpvInstallError> {
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_worker = Arc::clone(&cancel);
        let (status_tx, status_rx): (Sender<MpvInstallStatus>, Receiver<MpvInstallStatus>) =
            mpsc::channel();

        let join = thread::Builder::new()
            .name("mpv-install".to_string())
            .spawn(move || {
                let mut guard = TerminalStatusGuard {
                    tx: status_tx,
                    wake_ui,
                    sent_terminal: false,
                };
                let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    install_mpv_with(
                        &data_dir,
                        &spec,
                        http.as_ref(),
                        smoke.as_ref(),
                        &cancel_worker,
                        |status| {
                            guard.send_progress(status);
                        },
                    )
                }));
                match outcome {
                    Ok(Ok(_installed)) => {
                        // `install_mpv_with` already emitted `MpvInstallStatus::Installed`.
                        guard.mark_terminal_sent();
                    }
                    Ok(Err(err)) => {
                        let final_status = if matches!(err, MpvInstallError::Cancelled) {
                            MpvInstallStatus::Idle
                        } else {
                            MpvInstallStatus::Error(err.to_string())
                        };
                        guard.send_terminal(final_status);
                    }
                    Err(panic_payload) => {
                        let detail = panic_payload_message(panic_payload.as_ref());
                        guard.send_terminal(MpvInstallStatus::Error(format!(
                            "mpv download failed unexpectedly ({detail}). Please retry."
                        )));
                    }
                }
            })
            .map_err(|e| MpvInstallError::Io(format!("spawn mpv-install thread: {e}")))?;

        Ok(Self {
            cancel,
            status_rx,
            join: Some(join),
        })
    }

    #[cfg(test)]
    pub(crate) fn from_parts_for_test(
        status_rx: Receiver<MpvInstallStatus>,
        join: Option<JoinHandle<()>>,
    ) -> Self {
        Self {
            cancel: Arc::new(AtomicBool::new(false)),
            status_rx,
            join,
        }
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    pub fn poll_status(&self) -> Result<MpvInstallStatus, mpsc::TryRecvError> {
        self.status_rx.try_recv()
    }

    pub fn is_finished(&self) -> bool {
        self.join.as_ref().is_none_or(JoinHandle::is_finished)
    }

    pub fn cancel_and_join(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
        if let Some(h) = self.join.take() {
            let _ = h.join();
        }
    }
}

impl Drop for MpvInstallerWorker {
    fn drop(&mut self) {
        self.cancel_and_join();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        paths::ReplayPlayerKind,
        replay_bridge::{PlayerSearchPaths, ResolvedBackend, resolve_player_backend_with},
    };
    use std::io::Cursor;
    use std::sync::atomic::AtomicU64;
    use zip::write::SimpleFileOptions;

    fn temp_dir(tag: &str) -> PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "nem_pvp_coach_mpv_inst_{tag}_{}_{id}",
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

    fn build_zip_bytes(entries: &[(&str, &[u8], Option<u32>)]) -> Vec<u8> {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut zw = zip::ZipWriter::new(&mut cursor);
            for &(name, data, unix_mode) in entries {
                let mut opts = SimpleFileOptions::default();
                if let Some(m) = unix_mode {
                    opts = opts.unix_permissions(m);
                }
                zw.start_file(name, opts).unwrap();
                zw.write_all(data).unwrap();
            }
            zw.finish().unwrap();
        }
        cursor.into_inner()
    }

    fn sha256_hex(data: &[u8]) -> String {
        let mut h = Sha256::new();
        h.update(data);
        hex_lower(&h.finalize())
    }

    type MockHopHandler =
        Box<dyn Fn(&str, Duration) -> Result<MpvHopResponse, MpvInstallError> + Send + Sync>;

    struct MockHttp {
        handler: MockHopHandler,
    }

    impl MpvHttpClient for MockHttp {
        fn get_hop(
            &self,
            url: &str,
            per_read_timeout: Duration,
        ) -> Result<MpvHopResponse, MpvInstallError> {
            (self.handler)(url, per_read_timeout)
        }
    }

    struct FixedSmoke(SmokeCheckResult);
    impl MpvSmokeRunner for FixedSmoke {
        fn run_version_check(&self, _exe_path: &Path, _timeout: Duration) -> SmokeCheckResult {
            self.0.clone()
        }
    }

    fn valid_mpv_zip_bytes() -> Vec<u8> {
        build_zip_bytes(&[
            ("mpv-v0.42.0/mpv.exe", b"MZ\x90\x00fake-mpv-exe", None),
            ("mpv-v0.42.0/mpv.com", b"MZ\x90\x00fake-mpv-com", None),
            ("mpv-v0.42.0/vulkan-1.dll", b"MZ\x90\x00fake-vulkan", None),
            ("mpv-v0.42.0/LICENSE.GPL", b"GPL license text", None),
            (
                "mpv-v0.42.0/updater.bat",
                b"@echo should never extract",
                None,
            ),
            ("mpv-v0.42.0/install.ps1", b"Write-Host skip", None),
        ])
    }

    #[test]
    fn gv17_allowlist_extraction_skips_scripts_passes_smoke_check_and_priority_discovery() {
        let data_dir = TempDirGuard(temp_dir("gv17_happy"));
        let zip_bytes = valid_mpv_zip_bytes();
        let digest = sha256_hex(&zip_bytes);

        let zip_clone = zip_bytes.clone();
        let http = MockHttp {
            handler: Box::new(move |url, _timeout| {
                if url == PINNED_MPV_URL {
                    Ok(MpvHopResponse {
                        status: 302,
                        location: Some(
                            "https://objects.githubusercontent.com/mpv-v0.42.0.zip".to_string(),
                        ),
                        content_length: None,
                        body: Box::new(Cursor::new(Vec::new())),
                    })
                } else {
                    Ok(MpvHopResponse {
                        status: 200,
                        location: None,
                        content_length: Some(zip_clone.len() as u64),
                        body: Box::new(Cursor::new(zip_clone.clone())),
                    })
                }
            }),
        };

        let spec = MpvInstallSpec {
            expected_sha256: digest.clone(),
            ..MpvInstallSpec::default()
        };
        let cancel = AtomicBool::new(false);
        let mut seen_verifying = false;

        let installed = install_mpv_with(
            &data_dir.0,
            &spec,
            &http,
            &FixedSmoke(SmokeCheckResult::Ok),
            &cancel,
            |s| {
                if matches!(s, MpvInstallStatus::Verifying) {
                    seen_verifying = true;
                }
            },
        )
        .expect("GV17 happy path install must succeed");

        assert!(seen_verifying);
        assert_eq!(installed.tag, PINNED_MPV_TAG);
        assert_eq!(installed.sha256, digest);

        let mpv_dir = managed_mpv_dir(&data_dir.0);
        assert!(mpv_dir.join("mpv.exe").is_file());
        assert!(mpv_dir.join("mpv.com").is_file());
        assert!(mpv_dir.join("vulkan-1.dll").is_file());
        assert!(mpv_dir.join("LICENSE.GPL").is_file());
        assert!(mpv_dir.join("installed.json").is_file());
        // Non-allowlisted scripts MUST NOT be written to disk (F4).
        assert!(!mpv_dir.join("updater.bat").exists());
        assert!(!mpv_dir.join("install.ps1").exists());
        // Staging directory cleaned up.
        assert!(
            !mpv_dir
                .join(format!(".staging-{}", std::process::id()))
                .exists()
        );

        // detect_installed_mpv reads installed.json cleanly.
        let detected = detect_installed_mpv(&data_dir.0).expect("detect_installed_mpv");
        assert_eq!(detected.tag, PINNED_MPV_TAG);
        assert_eq!(detected.exe_path, mpv_dir.join("mpv.exe"));

        // Priority discovery: managed mpv.exe wins AHEAD of PATH mpv.exe!
        let fake_path_dir = TempDirGuard(temp_dir("gv17_path"));
        let path_mpv = fake_path_dir
            .0
            .join(if cfg!(windows) { "mpv.exe" } else { "mpv" });
        fs::write(&path_mpv, b"MZ-system-path-mpv").unwrap();
        let search = PlayerSearchPaths::platform_defaults_with_data_dir(&data_dir.0);
        let resolved = resolve_player_backend_with(
            ReplayPlayerKind::Auto,
            None,
            std::slice::from_ref(&fake_path_dir.0),
            &search,
        )
        .expect("Auto resolves managed mpv first");
        assert_eq!(resolved, ResolvedBackend::Mpv(mpv_dir.join("mpv.exe")));

        // Uninstall deletes strictly <data_dir>/players/mpv.
        uninstall_managed_mpv(&data_dir.0).expect("uninstall succeeds");
        assert!(!mpv_dir.exists());
        assert!(detect_installed_mpv(&data_dir.0).is_none());

        // macOS guidance contract verified offline.
        assert_eq!(
            macos_external_guidance(),
            MpvInstallCapability::ExternalGuidance {
                command: "brew install mpv",
                url: "https://mpv.io/installation/",
            }
        );
    }

    #[test]
    fn gv17_c1_smoke_check_failure_and_timeout_preserve_previous_player_and_hint_vcpp() {
        let data_dir = TempDirGuard(temp_dir("gv17_smoke_fail"));
        let mpv_dir = managed_mpv_dir(&data_dir.0);
        fs::create_dir_all(&mpv_dir).unwrap();
        let prev_exe = mpv_dir.join("mpv.exe");
        fs::write(&prev_exe, b"MZ-previous-good-mpv").unwrap();

        let zip_bytes = valid_mpv_zip_bytes();
        let spec = MpvInstallSpec {
            expected_sha256: sha256_hex(&zip_bytes),
            ..MpvInstallSpec::default()
        };

        for (smoke, expect_timeout_phrase) in [
            (
                FixedSmoke(SmokeCheckResult::Failed("exit code 0xc0000135".into())),
                false,
            ),
            (FixedSmoke(SmokeCheckResult::TimedOut), true),
        ] {
            let z = zip_bytes.clone();
            let http = MockHttp {
                handler: Box::new(move |_, _| {
                    Ok(MpvHopResponse {
                        status: 200,
                        location: None,
                        content_length: Some(z.len() as u64),
                        body: Box::new(Cursor::new(z.clone())),
                    })
                }),
            };
            let cancel = AtomicBool::new(false);
            let err = install_mpv_with(&data_dir.0, &spec, &http, &smoke, &cancel, |_| {})
                .expect_err("smoke check failure must abort promotion");
            let msg = err.to_string();
            assert!(
                msg.contains("could not verify"),
                "C1: error must report 'could not verify', got: {msg}"
            );
            assert!(
                msg.contains(VCPP_RUNTIME_HINT),
                "C1/R1: error must mention VC++ 2015-2022 x64 runtime, got: {msg}"
            );
            if expect_timeout_phrase {
                assert!(msg.contains("timed out"), "expected timeout hint in: {msg}");
            }
            // Previous player MUST be untouched and staging deleted!
            assert_eq!(fs::read(&prev_exe).unwrap(), b"MZ-previous-good-mpv");
            assert!(
                !mpv_dir
                    .join(format!(".staging-{}", std::process::id()))
                    .exists()
            );
        }
    }

    #[test]
    fn gv17_fail_closed_security_guards_checksum_redirect_size_missing_dll_traversal_symlink_pe() {
        let cancel = AtomicBool::new(false);
        let ok_smoke = FixedSmoke(SmokeCheckResult::Ok);

        // 1a. F3: Disallowed initial host is NEVER requested and error explicitly names allowlist.
        let d0 = TempDirGuard(temp_dir("gv17_bad_initial_host"));
        let initial_hits = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let initial_hits_c = Arc::clone(&initial_hits);
        let http_track_initial = MockHttp {
            handler: Box::new(move |url, _| {
                initial_hits_c.lock().unwrap().push(url.to_string());
                Ok(MpvHopResponse {
                    status: 200,
                    location: None,
                    content_length: Some(0),
                    body: Box::new(Cursor::new(Vec::new())),
                })
            }),
        };
        let err_initial = install_mpv_with(
            &d0.0,
            &MpvInstallSpec {
                url: "https://evil.example.com/mpv.zip".to_string(),
                ..MpvInstallSpec::default()
            },
            &http_track_initial,
            &ok_smoke,
            &cancel,
            |_| {},
        )
        .unwrap_err();
        assert!(
            initial_hits.lock().unwrap().is_empty(),
            "F3: disallowed initial host must NEVER be requested, got: {:?}",
            initial_hits.lock().unwrap()
        );
        assert!(
            matches!(&err_initial, MpvInstallError::Network(m) if m.contains("not in the GitHub release allowlist")),
            "F3: disallowed initial host error must name allowlist, got: {err_initial:?}"
        );

        // 1b. F3: Disallowed redirect host is NEVER requested after the initial 302 and error explicitly names allowlist.
        let d1 = TempDirGuard(temp_dir("gv17_bad_redirect"));
        let redirect_hits = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let redirect_hits_c = Arc::clone(&redirect_hits);
        let http_bad_redir = MockHttp {
            handler: Box::new(move |url, _| {
                redirect_hits_c.lock().unwrap().push(url.to_string());
                if url.contains("evil.example.com") {
                    Ok(MpvHopResponse {
                        status: 200,
                        location: None,
                        content_length: Some(0),
                        body: Box::new(Cursor::new(Vec::new())),
                    })
                } else {
                    Ok(MpvHopResponse {
                        status: 302,
                        location: Some("https://evil.example.com/mpv.zip".to_string()),
                        content_length: None,
                        body: Box::new(Cursor::new(Vec::new())),
                    })
                }
            }),
        };
        let err_redir = install_mpv_with(
            &d1.0,
            &MpvInstallSpec::default(),
            &http_bad_redir,
            &ok_smoke,
            &cancel,
            |_| {},
        )
        .unwrap_err();
        let redir_urls = redirect_hits.lock().unwrap().clone();
        assert_eq!(
            redir_urls.len(),
            1,
            "F3: redirect to disallowed host must stop before requesting target: {redir_urls:?}"
        );
        assert!(
            !redir_urls.iter().any(|u| u.contains("evil.example.com")),
            "F3: evil.example.com must never be contacted: {redir_urls:?}"
        );
        assert!(
            matches!(&err_redir, MpvInstallError::Network(m) if m.contains("not in the GitHub release allowlist")),
            "F3: disallowed redirect error must name allowlist, got: {err_redir:?}"
        );
        assert!(!managed_mpv_exe_path(&d1.0).exists());

        // Also validate URL rejections directly (disallowed host, HTTP, userinfo, IP literal, custom port).
        let err_evil = validate_mpv_url("https://evil.example.com/x").unwrap_err();
        assert!(
            matches!(&err_evil, MpvInstallError::Network(m) if m.contains("not in the GitHub release allowlist")),
            "F3: direct validate_mpv_url must reject disallowed host with allowlist reason: {err_evil:?}"
        );
        assert!(validate_mpv_url("http://github.com/a/b").is_err());
        assert!(validate_mpv_url("https://user@github.com/a/b").is_err());
        assert!(validate_mpv_url("https://127.0.0.1/a/b").is_err());
        assert!(validate_mpv_url("https://github.com:8443/a/b").is_err());

        // 2. SHA-256 checksum mismatch.
        let d2 = TempDirGuard(temp_dir("gv17_bad_sha"));
        let z = valid_mpv_zip_bytes();
        let http_z = MockHttp {
            handler: Box::new(move |_, _| {
                Ok(MpvHopResponse {
                    status: 200,
                    location: None,
                    content_length: Some(z.len() as u64),
                    body: Box::new(Cursor::new(z.clone())),
                })
            }),
        };
        assert!(matches!(
            install_mpv_with(
                &d2.0,
                &MpvInstallSpec {
                    expected_sha256: "0".repeat(64),
                    ..MpvInstallSpec::default()
                },
                &http_z,
                &ok_smoke,
                &cancel,
                |_| {}
            ),
            Err(MpvInstallError::ChecksumMismatch { .. })
        ));
        assert!(!managed_mpv_exe_path(&d2.0).exists());

        // 3. Oversize archive (> max_archive_bytes).
        let d3 = TempDirGuard(temp_dir("gv17_oversize"));
        let z3 = vec![0x41u8; 2048];
        let http_big = MockHttp {
            handler: Box::new(move |_, _| {
                Ok(MpvHopResponse {
                    status: 200,
                    location: None,
                    content_length: Some(z3.len() as u64),
                    body: Box::new(Cursor::new(z3.clone())),
                })
            }),
        };
        assert!(matches!(
            install_mpv_with(
                &d3.0,
                &MpvInstallSpec {
                    max_archive_bytes: 1024,
                    ..MpvInstallSpec::default()
                },
                &http_big,
                &ok_smoke,
                &cancel,
                |_| {}
            ),
            Err(MpvInstallError::TooLarge(1024))
        ));

        // 4. Missing required vulkan-1.dll.
        let d4 = TempDirGuard(temp_dir("gv17_no_vulkan"));
        let z_no_vk = build_zip_bytes(&[("mpv.exe", b"MZ\x90\x00fake", None)]);
        let spec4 = MpvInstallSpec {
            expected_sha256: sha256_hex(&z_no_vk),
            ..MpvInstallSpec::default()
        };
        let http4 = MockHttp {
            handler: Box::new(move |_, _| {
                Ok(MpvHopResponse {
                    status: 200,
                    location: None,
                    content_length: Some(z_no_vk.len() as u64),
                    body: Box::new(Cursor::new(z_no_vk.clone())),
                })
            }),
        };
        assert!(matches!(
            install_mpv_with(&d4.0, &spec4, &http4, &ok_smoke, &cancel, |_| {}),
            Err(MpvInstallError::MissingRequiredFile(ref f)) if f == "vulkan-1.dll"
        ));

        // 5. Path traversal (`../evil.exe`).
        let d5 = TempDirGuard(temp_dir("gv17_traversal"));
        let z_trav = build_zip_bytes(&[
            ("mpv.exe", b"MZ\x90\x00", None),
            ("vulkan-1.dll", b"MZ\x90\x00", None),
            ("../evil.exe", b"MZ", None),
        ]);
        let spec5 = MpvInstallSpec {
            expected_sha256: sha256_hex(&z_trav),
            ..MpvInstallSpec::default()
        };
        let http5 = MockHttp {
            handler: Box::new(move |_, _| {
                Ok(MpvHopResponse {
                    status: 200,
                    location: None,
                    content_length: Some(z_trav.len() as u64),
                    body: Box::new(Cursor::new(z_trav.clone())),
                })
            }),
        };
        assert!(matches!(
            install_mpv_with(&d5.0, &spec5, &http5, &ok_smoke, &cancel, |_| {}),
            Err(MpvInstallError::InvalidArchive(_))
        ));

        // 6. Symlink entry (`ZipWriter::add_symlink`).
        let d6 = TempDirGuard(temp_dir("gv17_symlink"));
        let z_sym = {
            let mut cursor = Cursor::new(Vec::new());
            {
                let mut zw = zip::ZipWriter::new(&mut cursor);
                let opts = SimpleFileOptions::default();
                zw.start_file("mpv.exe", opts).unwrap();
                zw.write_all(b"MZ\x90\x00").unwrap();
                zw.start_file("vulkan-1.dll", opts).unwrap();
                zw.write_all(b"MZ\x90\x00").unwrap();
                zw.add_symlink("link", "/etc/passwd", opts.unix_permissions(0o120_777))
                    .unwrap();
                zw.finish().unwrap();
            }
            cursor.into_inner()
        };
        let spec6 = MpvInstallSpec {
            expected_sha256: sha256_hex(&z_sym),
            ..MpvInstallSpec::default()
        };
        let http6 = MockHttp {
            handler: Box::new(move |_, _| {
                Ok(MpvHopResponse {
                    status: 200,
                    location: None,
                    content_length: Some(z_sym.len() as u64),
                    body: Box::new(Cursor::new(z_sym.clone())),
                })
            }),
        };
        assert!(matches!(
            install_mpv_with(&d6.0, &spec6, &http6, &ok_smoke, &cancel, |_| {}),
            Err(MpvInstallError::InvalidArchive(_))
        ));

        // 7. Missing PE MZ magic on mpv.exe.
        let d7 = TempDirGuard(temp_dir("gv17_bad_pe"));
        let z_bad_pe = build_zip_bytes(&[
            ("mpv.exe", b"NOT-A-PE-BINARY", None),
            ("vulkan-1.dll", b"MZ\x90\x00", None),
        ]);
        let spec7 = MpvInstallSpec {
            expected_sha256: sha256_hex(&z_bad_pe),
            ..MpvInstallSpec::default()
        };
        let http7 = MockHttp {
            handler: Box::new(move |_, _| {
                Ok(MpvHopResponse {
                    status: 200,
                    location: None,
                    content_length: Some(z_bad_pe.len() as u64),
                    body: Box::new(Cursor::new(z_bad_pe.clone())),
                })
            }),
        };
        assert!(matches!(
            install_mpv_with(&d7.0, &spec7, &http7, &ok_smoke, &cancel, |_| {}),
            Err(MpvInstallError::InvalidBinary(ref f)) if f == "mpv.exe"
        ));
    }

    #[test]
    fn gv17_real_stall_timeout_and_cancel_cleanup() {
        let ok_smoke = FixedSmoke(SmokeCheckResult::Ok);

        // Slow/stalling reader that returns TimedOut with zero bytes received.
        struct StallingReader;
        impl Read for StallingReader {
            fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
                thread::sleep(Duration::from_millis(20));
                Err(io::Error::new(io::ErrorKind::TimedOut, "stalled"))
            }
        }

        let d_stall = TempDirGuard(temp_dir("gv17_stall"));
        let http_stall = MockHttp {
            handler: Box::new(|_, _| {
                Ok(MpvHopResponse {
                    status: 200,
                    location: None,
                    content_length: Some(1_000_000),
                    body: Box::new(StallingReader),
                })
            }),
        };
        let spec_stall = MpvInstallSpec {
            stall_timeout: Duration::from_millis(80),
            total_timeout: Duration::from_secs(30),
            ..MpvInstallSpec::default()
        };
        let cancel = AtomicBool::new(false);
        assert_eq!(
            install_mpv_with(
                &d_stall.0,
                &spec_stall,
                &http_stall,
                &ok_smoke,
                &cancel,
                |_| {}
            ),
            Err(MpvInstallError::StallTimeout)
        );
        assert!(
            !managed_mpv_dir(&d_stall.0)
                .join(format!(".staging-{}", std::process::id()))
                .exists()
        );

        // Cancel mid-stream cleans up staging immediately.
        let d_cancel = TempDirGuard(temp_dir("gv17_cancel"));
        let cancel_flag = Arc::new(AtomicBool::new(false));
        let cancel_ref = Arc::clone(&cancel_flag);
        struct CancelReader(Arc<AtomicBool>);
        impl Read for CancelReader {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                self.0.store(true, Ordering::SeqCst);
                buf[0] = 0x55;
                Ok(1)
            }
        }
        let http_cancel = MockHttp {
            handler: Box::new(move |_, _| {
                Ok(MpvHopResponse {
                    status: 200,
                    location: None,
                    content_length: Some(1_000_000),
                    body: Box::new(CancelReader(Arc::clone(&cancel_ref))),
                })
            }),
        };
        assert_eq!(
            install_mpv_with(
                &d_cancel.0,
                &MpvInstallSpec::default(),
                &http_cancel,
                &ok_smoke,
                &cancel_flag,
                |_| {}
            ),
            Err(MpvInstallError::Cancelled)
        );
        assert!(
            !managed_mpv_dir(&d_cancel.0)
                .join(format!(".staging-{}", std::process::id()))
                .exists()
        );
    }

    #[test]
    fn f2_ureq_mpv_http_client_survives_mid_stream_pause_over_per_read_timeout() {
        use std::net::TcpListener;

        let payload = b"first-chunk-before-pause--second-chunk-after-2.6s-pause!".to_vec();
        let split_at = 24usize;
        let payload_server = payload.clone();

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback listener");
        let addr = listener.local_addr().unwrap();

        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept client");
            let mut req_buf = [0u8; 1024];
            let _ = stream.read(&mut req_buf);
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                payload_server.len()
            );
            stream.write_all(header.as_bytes()).unwrap();
            stream.write_all(&payload_server[..split_at]).unwrap();
            stream.flush().unwrap();
            // Pause longer than SOCKET_READ_TIMEOUT (2 s) and well under the 15 s stall budget.
            thread::sleep(Duration::from_millis(2_600));
            stream.write_all(&payload_server[split_at..]).unwrap();
            stream.flush().unwrap();
        });

        let url = format!("http://{addr}/mpv.zip");
        let mut resp = UreqMpvHttpClient
            .get_hop(&url, SOCKET_READ_TIMEOUT)
            .expect("get_hop against local loopback server");
        assert_eq!(resp.status, 200);
        assert_eq!(resp.content_length, Some(payload.len() as u64));

        // Drive the exact same retry-on-TimedOut streaming loop used by `install_mpv_with`.
        let mut received = Vec::new();
        let mut buf = [0u8; 1024];
        let mut saw_timed_out = false;
        let started = Instant::now();
        let mut last_byte_at = started;
        loop {
            assert!(
                last_byte_at.elapsed() < MPV_DOWNLOAD_STALL_TIMEOUT,
                "F2: loopback download stalled past 15 s budget"
            );
            match resp.body.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    last_byte_at = Instant::now();
                    received.extend_from_slice(&buf[..n]);
                }
                Err(e)
                    if e.kind() == io::ErrorKind::WouldBlock
                        || e.kind() == io::ErrorKind::TimedOut
                        || e.kind() == io::ErrorKind::Interrupted =>
                {
                    saw_timed_out = true;
                }
                Err(e) => panic!(
                    "F2: UreqMpvHttpClient aborted mid-stream instead of mapping timeout to ErrorKind::TimedOut: {e:?} (kind={:?})",
                    e.kind()
                ),
            }
        }
        server.join().unwrap();
        assert!(
            saw_timed_out,
            "F2: test must actually exercise the >2 s per-read timeout retry path"
        );
        assert_eq!(received, payload);
    }

    #[test]
    fn ureq_mpv_http_client_configures_ring_rustls_provider_for_https() {
        use std::net::TcpListener;

        // Bind an ephemeral loopback listener that accepts and immediately closes.
        // Without the ring CryptoProvider configured on `TlsConfig`, `ureq` panics
        // inside `src/tls/rustls.rs` with `"No CryptoProvider for Rustls"` before
        // returning a network error.
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback listener");
        let addr = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let _ = listener.accept();
        });

        let url = format!("https://{addr}/mpv.zip");
        let result = UreqMpvHttpClient.get_hop(&url, Duration::from_secs(2));
        let _ = server.join();
        assert!(
            matches!(result, Err(MpvInstallError::Network(_))),
            "expected clean TLS/network error against non-TLS loopback listener, got: {:?}",
            result.err()
        );
    }

    #[test]
    fn mpv_installer_worker_converts_thread_panic_into_error_status_and_wakes_ui() {
        struct PanickingHttp;
        impl MpvHttpClient for PanickingHttp {
            fn get_hop(
                &self,
                _url: &str,
                _per_read_timeout: Duration,
            ) -> Result<MpvHopResponse, MpvInstallError> {
                panic!("simulated tls crypto provider panic");
            }
        }

        let data_dir = TempDirGuard(temp_dir("worker_panic"));
        let wake_count = Arc::new(AtomicU64::new(0));
        let wake_ref = Arc::clone(&wake_count);
        let mut worker = MpvInstallerWorker::spawn_with(
            data_dir.0.clone(),
            MpvInstallSpec::default(),
            Box::new(PanickingHttp),
            Box::new(FixedSmoke(SmokeCheckResult::Ok)),
            move || {
                wake_ref.fetch_add(1, Ordering::SeqCst);
            },
        )
        .expect("spawn_with succeeds");

        let deadline = Instant::now() + Duration::from_secs(5);
        let msg = loop {
            match worker.poll_status() {
                Ok(MpvInstallStatus::Error(msg)) => break msg,
                Ok(_) => {}
                Err(mpsc::TryRecvError::Empty) => {
                    assert!(
                        Instant::now() < deadline,
                        "timed out waiting for error status after worker panic"
                    );
                    thread::sleep(Duration::from_millis(5));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    panic!("worker disconnected without sending Error status after panic");
                }
            }
        };
        worker.cancel_and_join();

        assert!(
            msg.contains("simulated tls crypto provider panic"),
            "error must surface panic reason, got: {msg}"
        );
        assert!(
            msg.contains("retry") || msg.contains("Retry"),
            "error must invite retry, got: {msg}"
        );
        assert!(
            wake_count.load(Ordering::SeqCst) >= 1,
            "UI wake callback must fire on worker panic"
        );
    }

    #[cfg(windows)]
    #[test]
    fn gv17_c1_os_smoke_runner_kills_hung_child_on_timeout() {
        // Real non-existent binary returns Failed cleanly without hanging.
        let missing = std::env::temp_dir().join("nonexistent_mpv_smoke_959.exe");
        let res = OsMpvSmokeRunner.run_version_check(&missing, Duration::from_millis(100));
        assert!(matches!(res, SmokeCheckResult::Failed(_)));

        // Real long-running child (`ping -n 10 127.0.0.1`) is killed and reaped on timeout (C1).
        let started = Instant::now();
        let mut cmd = Command::new("ping");
        cmd.args(["-n", "10", "127.0.0.1"]);
        let timeout_res = run_command_with_timeout(&mut cmd, Duration::from_millis(80));
        assert_eq!(timeout_res, SmokeCheckResult::TimedOut);
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "hung child must be killed immediately on timeout"
        );
    }
}
