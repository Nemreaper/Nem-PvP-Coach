//! In-app HTTPS update checker against GitHub Releases (Notify + Open GitHub Release).
//!
//! Security model:
//! - Pure-Rust TLS (`ureq` + `rustls` + `ring` + `webpki-roots`).
//! - Manual hop-by-hop redirect validation (`max_redirects(0)`, max 5 hops,
//!   HTTPS-only, strict `api.github.com` / `github.com` host allowlist, no userinfo/IPs/custom ports).
//! - 64 KiB cap on GitHub release metadata responses.
//! - Strict 3-component SemVer comparison ignoring drafts and prereleases.
//! - Browser open strictly restricted to verified `https://github.com/Nemreaper/Nem-PvP-Coach/releases/` URLs.

use eframe::egui;
use serde::Deserialize;
use std::{
    fmt,
    io::{self, Read},
    sync::{
        Arc,
        mpsc::{Receiver, Sender, channel},
    },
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
pub const LINK_RELEASE_NOTES: &str = "Release notes";
pub const BTN_DOWNLOAD_ON_GITHUB: &str = "Download on GitHub";
pub const BTN_RETRY: &str = "Retry";
pub const BTN_OPEN_GITHUB_RELEASE: &str = "Open GitHub Release";
pub const ERR_OFFLINE_CHECK: &str =
    "Couldn't check for updates. Check your connection and try again, or open GitHub Releases.";

pub fn label_pill_update(version: &str) -> String {
    format!("Update v{version}")
}

pub fn label_up_to_date(version: &str) -> String {
    format!("Up to date (v{version})")
}

pub fn label_version_available(version: &str) -> String {
    format!("Version v{version} is available.")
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
    pub tag: String,
    pub release_url: String,
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateStatus {
    Idle,
    Checking {
        manual: bool,
    },
    UpToDate,
    Available(ReleaseInfo),
    Error {
        message: String,
        release_url: String,
    },
}

enum UpdateCmd {
    Check { manual: bool },
}

enum UpdateEvent {
    Checking { manual: bool },
    UpToDate { manual: bool },
    Available { info: ReleaseInfo, manual: bool },
    CheckFailed { manual: bool },
}

/// Owns the background update-checker thread handle and UI-facing update state.
pub struct Updater {
    tx: Sender<UpdateCmd>,
    rx: Receiver<UpdateEvent>,
    pub status: UpdateStatus,
    pub drawer_open: bool,
    pub snoozed_version: Option<String>,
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

        let spawned = spawner(Box::new(move || {
            worker_loop(ctx, cmd_rx, ev_tx);
        }))
        .is_ok();

        let mut updater = Self {
            tx,
            rx,
            status: UpdateStatus::Idle,
            drawer_open: false,
            snoozed_version: None,
        };
        if spawned && auto_check {
            updater.start_check(false);
        }
        updater
    }

    pub fn start_check(&mut self, manual: bool) {
        if matches!(self.status, UpdateStatus::Checking { .. }) {
            return;
        }
        if manual {
            self.snoozed_version = None;
        }
        if self.tx.send(UpdateCmd::Check { manual }).is_ok() {
            self.status = UpdateStatus::Checking { manual };
        } else {
            self.status = UpdateStatus::Error {
                message: ERR_OFFLINE_CHECK.to_string(),
                release_url: RELEASES_PAGE_URL.to_string(),
            };
            if manual {
                self.drawer_open = true;
            }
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
            UpdateStatus::Error { .. } => {
                self.status = UpdateStatus::Idle;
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
            UpdateStatus::Error { .. } => self.drawer_open,
            UpdateStatus::Idle | UpdateStatus::Checking { .. } | UpdateStatus::UpToDate => false,
        }
    }

    /// Label for the top-bar update pill.
    pub fn pill_text(&self) -> Option<String> {
        if !self.show_pill() {
            return None;
        }
        match &self.status {
            UpdateStatus::Available(info) => Some(label_pill_update(&info.version)),
            UpdateStatus::Error { .. } => Some("Update".to_string()),
            UpdateStatus::Idle | UpdateStatus::Checking { .. } | UpdateStatus::UpToDate => None,
        }
    }

    /// Drain background events from the update checker.
    pub fn poll(&mut self) {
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
                    if manual || (!snoozed && self.drawer_open) {
                        self.drawer_open = true;
                    }
                }
                UpdateEvent::CheckFailed { manual } => {
                    if manual {
                        self.status = UpdateStatus::Error {
                            message: ERR_OFFLINE_CHECK.to_string(),
                            release_url: RELEASES_PAGE_URL.to_string(),
                        };
                        self.drawer_open = true;
                    } else {
                        // Silent startup failure: zero UI noise.
                        self.status = UpdateStatus::Idle;
                        self.drawer_open = false;
                    }
                }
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

/// Open a validated GitHub Release URL in the system default browser (no shell invocation).
pub fn open_release_url(url: &str) {
    let safe = sanitize_release_page_url(url, None);
    let s = safe.as_str();
    #[cfg(windows)]
    {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use std::ptr;

        const SW_SHOWNORMAL: i32 = 1;

        #[link(name = "shell32")]
        // SAFETY: `ShellExecuteW` is a standard Win32 API exported by `shell32.dll` using the
        // `system` ABI with parameter and return types matching the Windows SDK signature.
        unsafe extern "system" {
            fn ShellExecuteW(
                hwnd: *mut core::ffi::c_void,
                operation: *const u16,
                file: *const u16,
                parameters: *const u16,
                directory: *const u16,
                show_cmd: i32,
            ) -> isize;
        }

        let op: Vec<u16> = OsStr::new("open")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let target: Vec<u16> = OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: `op` and `target` are NUL-terminated UTF-16 strings that outlive the FFI call.
        unsafe {
            let _ = ShellExecuteW(
                ptr::null_mut(),
                op.as_ptr(),
                target.as_ptr(),
                ptr::null(),
                ptr::null(),
                SW_SHOWNORMAL,
            );
        }
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(s).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = std::process::Command::new("xdg-open").arg(s).spawn();
    }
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
        assert!(!updater.drawer_open);

        // Manual check against unspawned worker transitions to Error (never stuck in Checking).
        updater.start_check(true);
        assert_eq!(
            updater.status,
            UpdateStatus::Error {
                message: ERR_OFFLINE_CHECK.to_string(),
                release_url: RELEASES_PAGE_URL.to_string(),
            }
        );
        assert!(updater.drawer_open);

        // Dismiss returns to Idle; subsequent retries are not permanently blocked.
        updater.dismiss_drawer();
        assert_eq!(updater.status, UpdateStatus::Idle);
        assert!(!updater.drawer_open);

        updater.start_check(true);
        assert!(matches!(updater.status, UpdateStatus::Error { .. }));
        assert!(updater.drawer_open);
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

        // Non-manual check against a dead worker records Error without opening the drawer.
        updater.start_check(false);
        assert_eq!(
            updater.status,
            UpdateStatus::Error {
                message: ERR_OFFLINE_CHECK.to_string(),
                release_url: RELEASES_PAGE_URL.to_string(),
            }
        );
        assert!(!updater.drawer_open);

        // Subsequent manual retry is allowed (not blocked by a stuck Checking state).
        updater.start_check(true);
        assert_eq!(
            updater.status,
            UpdateStatus::Error {
                message: ERR_OFFLINE_CHECK.to_string(),
                release_url: RELEASES_PAGE_URL.to_string(),
            }
        );
        assert!(updater.drawer_open);
    }
}
