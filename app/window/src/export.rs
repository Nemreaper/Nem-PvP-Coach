//! One-click single-match combat-log `.zip` export (pure-Rust Deflate PKZIP writer).
//!
//! Exports only the selected match's raw combat-log slices (each validated round of a
//! Solo Shuffle match stitched cleanly without intervening gaps) plus a small
//! `match_meta.json` into `<data_dir>/exports/<slug>.zip`.
use chrono::{Datelike, NaiveDate, Timelike};
use engine::Match;
use flate2::{Compression, write::DeflateEncoder};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
};

const MAX_COLLISION_ATTEMPTS: u32 = 9999;
const ZIP_METHOD_DEFLATE: u16 = 8;
const ZIP_FLAG_UTF8: u16 = 0x0800;
const ZIP_VERSION_NEEDED: u16 = 20;
const ZIP_VERSION_MADE_BY_UNIX: u16 = (3 << 8) | 20;
const ZIP_EXTERNAL_ATTR_FILE_644: u32 = 0o100644 << 16;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct MatchMeta {
    pub date: String,
    pub bracket: String,
    pub class: String,
    pub spec: String,
    pub app_version: String,
}

#[derive(Debug, Clone)]
pub enum ExportOutcome {
    Exported {
        match_id: String,
        path: PathBuf,
        file_name: String,
        size_bytes: u64,
    },
    MissingLog {
        match_id: String,
    },
    Failed {
        match_id: String,
        message: String,
    },
}

#[derive(Debug)]
pub enum ExportError {
    MissingLog { path: PathBuf },
    Replay(engine::replay::ReplayError),
    InvalidFilename(String),
    Io(io::Error),
}

impl std::fmt::Display for ExportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingLog { path } => {
                if let Some(name) = path.file_name().filter(|n| !n.is_empty()) {
                    write!(
                        f,
                        "original WoW combat log file '{}' was moved or deleted.",
                        name.to_string_lossy()
                    )
                } else {
                    write!(f, "original WoW combat log file was moved or deleted.")
                }
            }
            Self::Replay(err) => write!(f, "{err}"),
            Self::InvalidFilename(msg) => write!(f, "invalid export filename: {msg}"),
            Self::Io(err) => write!(f, "{err}"),
        }
    }
}

impl From<engine::replay::ReplayError> for ExportError {
    fn from(value: engine::replay::ReplayError) -> Self {
        match value {
            engine::replay::ReplayError::FileNotFound { path } => Self::MissingLog { path },
            other => Self::Replay(other),
        }
    }
}

impl From<io::Error> for ExportError {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}

/// Fast O(1) check for whether every round's source combat log is still present and matches
/// its recorded start and end boundary lines. Delegates to `engine::replay::quick_check_match_slice`.
#[cfg(test)]
pub fn source_log_available(m: &Match) -> bool {
    engine::replay::quick_check_match_slice(m)
}

/// Read ONLY the selected match's validated per-round combat-log slices from disk via `engine::replay`,
/// preserving specific `ReplayError` causes instead of collapsing every failure to `MissingLog`.
pub fn extract_match_slice_with_logs(
    m: &Match,
    logs_dir: Option<&Path>,
) -> Result<Vec<u8>, ExportError> {
    engine::replay::extract_match_slice_with_logs(m, logs_dir).map_err(ExportError::from)
}

/// Convert a WoW log date (`12/18/2026 17:30:12.528-8`) into `YYYY-MM-DD`.
pub fn format_date_ymd(raw: &str) -> String {
    let date_part = raw.split(' ').next().unwrap_or("").trim();
    if let Ok(d) = NaiveDate::parse_from_str(date_part, "%m/%d/%Y") {
        return d.format("%Y-%m-%d").to_string();
    }
    if let Ok(d) = NaiveDate::parse_from_str(date_part, "%Y-%m-%d") {
        return d.format("%Y-%m-%d").to_string();
    }
    "unknown-date".to_string()
}

/// Convert a WoW log timestamp into an ISO-like `YYYY-MM-DDTHH:MM:SS...` string for metadata.
fn format_meta_date(raw: &str) -> String {
    let trimmed = raw.trim();
    let (date_part, time_part) = trimmed.split_once(' ').unwrap_or((trimmed, ""));
    let ymd = if let Ok(d) = NaiveDate::parse_from_str(date_part, "%m/%d/%Y") {
        d.format("%Y-%m-%d").to_string()
    } else if let Ok(d) = NaiveDate::parse_from_str(date_part, "%Y-%m-%d") {
        d.format("%Y-%m-%d").to_string()
    } else {
        return trimmed.to_string();
    };
    if time_part.is_empty() {
        ymd
    } else {
        format!("{ymd}T{time_part}")
    }
}

pub fn build_match_meta(m: &Match) -> MatchMeta {
    let class = if m.own.class.trim().is_empty() {
        "Unknown".to_string()
    } else {
        m.own.class.trim().to_string()
    };
    let spec = if m.own.name.trim().is_empty() {
        "Unknown".to_string()
    } else {
        m.own.name.trim().to_string()
    };
    MatchMeta {
        date: format_meta_date(&m.date),
        bracket: m.bracket.export_meta_name(),
        class,
        spec,
        app_version: env!("CARGO_PKG_VERSION").to_string(),
    }
}

/// Strict lowercase ASCII slug component (`a-z`, `0-9`, `-`). Strips path traversal and
/// any non-ASCII or punctuation characters.
pub fn slug_component(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut last_dash = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if matches!(ch, ' ' | '-' | '_') && !out.is_empty() && !last_dash {
            out.push('-');
            last_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        "unknown".to_string()
    } else {
        out
    }
}

/// Build the base filename stem `<YYYY-MM-DD>_<bracket>_<class>_<spec>`.
pub fn base_export_stem(m: &Match) -> String {
    let date = format_date_ymd(&m.date);
    let bracket = slug_component(m.bracket.as_str());
    let class = slug_component(&m.own.class);
    let spec = slug_component(&m.own.name);
    format!("{date}_{bracket}_{class}_{spec}")
}

fn is_windows_reserved_basename(name: &str) -> bool {
    let base = name.split('.').next().unwrap_or("");
    matches!(
        base.to_ascii_uppercase().as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

/// Validate that a candidate `.zip` filename is strictly lowercase ASCII with zero path
/// traversal, directory separator characters, or Windows reserved device basenames.
pub fn validate_zip_filename(name: &str) -> Result<(), ExportError> {
    if name.is_empty()
        || name.contains('/')
        || name.contains('\\')
        || name.contains("..")
        || name.contains(':')
        || name.contains('\0')
    {
        return Err(ExportError::InvalidFilename(format!(
            "path traversal or forbidden characters in '{name}'"
        )));
    }
    if is_windows_reserved_basename(name) {
        return Err(ExportError::InvalidFilename(format!(
            "Windows reserved device basename in '{name}'"
        )));
    }
    let Some(stem) = name.strip_suffix(".zip") else {
        return Err(ExportError::InvalidFilename(format!(
            "missing .zip suffix in '{name}'"
        )));
    };
    if stem.is_empty()
        || stem.starts_with('.')
        || stem.starts_with('-')
        || !stem
            .bytes()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-'))
    {
        return Err(ExportError::InvalidFilename(format!(
            "non-slug characters in '{name}'"
        )));
    }
    Ok(())
}

struct FileCleanupGuard {
    path: PathBuf,
    armed: bool,
}

impl FileCleanupGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, armed: true }
    }
    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for FileCleanupGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = fs::remove_file(&self.path);
        }
    }
}

fn dos_timestamp_now() -> (u16, u16) {
    let now = chrono::Local::now();
    let time =
        ((now.hour() as u16) << 11) | ((now.minute() as u16) << 5) | ((now.second() as u16) / 2);
    let year = now.year().clamp(1980, 2107) as u16;
    let date = ((year - 1980) << 9) | ((now.month() as u16) << 5) | (now.day() as u16);
    (time, date)
}

/// Write a standard PKZIP 2.0 Deflate archive (method 8, UTF-8 flag `0x0800`) to `writer`.
/// Pure Rust (`flate2` + `crc32fast`), zero extraction code.
pub fn write_zip<W: Write>(
    mut writer: W,
    entries: &[(&str, &[u8])],
    dos_time: u16,
    dos_date: u16,
) -> io::Result<()> {
    struct CentralRecord<'a> {
        name: &'a [u8],
        crc32: u32,
        compressed_len: u32,
        uncompressed_len: u32,
        local_offset: u32,
    }

    let mut offset: u64 = 0;
    let mut records = Vec::with_capacity(entries.len());

    for &(name, data) in entries {
        let name_bytes = name.as_bytes();
        let name_len = u16::try_from(name_bytes.len()).map_err(|_| {
            io::Error::new(io::ErrorKind::InvalidInput, "ZIP entry name exceeds u16")
        })?;
        let uncompressed_len = u32::try_from(data.len())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "ZIP entry exceeds 4 GiB"))?;
        let local_offset = u32::try_from(offset).map_err(|_| {
            io::Error::new(io::ErrorKind::InvalidInput, "ZIP archive exceeds 4 GiB")
        })?;

        let crc32 = crc32fast::hash(data);
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(data)?;
        let compressed = encoder.finish()?;
        let compressed_len = u32::try_from(compressed.len()).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "compressed entry exceeds 4 GiB",
            )
        })?;

        // Local file header (30 bytes + filename).
        let mut lfh = [0u8; 30];
        lfh[0..4].copy_from_slice(&0x04034b50u32.to_le_bytes());
        lfh[4..6].copy_from_slice(&ZIP_VERSION_NEEDED.to_le_bytes());
        lfh[6..8].copy_from_slice(&ZIP_FLAG_UTF8.to_le_bytes());
        lfh[8..10].copy_from_slice(&ZIP_METHOD_DEFLATE.to_le_bytes());
        lfh[10..12].copy_from_slice(&dos_time.to_le_bytes());
        lfh[12..14].copy_from_slice(&dos_date.to_le_bytes());
        lfh[14..18].copy_from_slice(&crc32.to_le_bytes());
        lfh[18..22].copy_from_slice(&compressed_len.to_le_bytes());
        lfh[22..26].copy_from_slice(&uncompressed_len.to_le_bytes());
        lfh[26..28].copy_from_slice(&name_len.to_le_bytes());
        lfh[28..30].copy_from_slice(&0u16.to_le_bytes());

        writer.write_all(&lfh)?;
        writer.write_all(name_bytes)?;
        writer.write_all(&compressed)?;

        offset += 30 + name_bytes.len() as u64 + compressed.len() as u64;
        records.push(CentralRecord {
            name: name_bytes,
            crc32,
            compressed_len,
            uncompressed_len,
            local_offset,
        });
    }

    let cd_offset = u32::try_from(offset).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "central directory offset > 4 GiB",
        )
    })?;
    let mut cd_size: u64 = 0;

    for rec in &records {
        let name_len = rec.name.len() as u16;
        let mut cdfh = [0u8; 46];
        cdfh[0..4].copy_from_slice(&0x02014b50u32.to_le_bytes());
        cdfh[4..6].copy_from_slice(&ZIP_VERSION_MADE_BY_UNIX.to_le_bytes());
        cdfh[6..8].copy_from_slice(&ZIP_VERSION_NEEDED.to_le_bytes());
        cdfh[8..10].copy_from_slice(&ZIP_FLAG_UTF8.to_le_bytes());
        cdfh[10..12].copy_from_slice(&ZIP_METHOD_DEFLATE.to_le_bytes());
        cdfh[12..14].copy_from_slice(&dos_time.to_le_bytes());
        cdfh[14..16].copy_from_slice(&dos_date.to_le_bytes());
        cdfh[16..20].copy_from_slice(&rec.crc32.to_le_bytes());
        cdfh[20..24].copy_from_slice(&rec.compressed_len.to_le_bytes());
        cdfh[24..28].copy_from_slice(&rec.uncompressed_len.to_le_bytes());
        cdfh[28..30].copy_from_slice(&name_len.to_le_bytes());
        cdfh[30..32].copy_from_slice(&0u16.to_le_bytes()); // extra len
        cdfh[32..34].copy_from_slice(&0u16.to_le_bytes()); // comment len
        cdfh[34..36].copy_from_slice(&0u16.to_le_bytes()); // disk start
        cdfh[36..38].copy_from_slice(&0u16.to_le_bytes()); // internal attrs
        cdfh[38..42].copy_from_slice(&ZIP_EXTERNAL_ATTR_FILE_644.to_le_bytes());
        cdfh[42..46].copy_from_slice(&rec.local_offset.to_le_bytes());

        writer.write_all(&cdfh)?;
        writer.write_all(rec.name)?;
        cd_size += 46 + rec.name.len() as u64;
    }

    let cd_size_u32 = u32::try_from(cd_size).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "central directory exceeds 4 GiB",
        )
    })?;
    let entry_count = u16::try_from(records.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "too many ZIP entries"))?;

    let mut eocd = [0u8; 22];
    eocd[0..4].copy_from_slice(&0x06054b50u32.to_le_bytes());
    eocd[4..6].copy_from_slice(&0u16.to_le_bytes()); // disk number
    eocd[6..8].copy_from_slice(&0u16.to_le_bytes()); // cd start disk
    eocd[8..10].copy_from_slice(&entry_count.to_le_bytes());
    eocd[10..12].copy_from_slice(&entry_count.to_le_bytes());
    eocd[12..16].copy_from_slice(&cd_size_u32.to_le_bytes());
    eocd[16..20].copy_from_slice(&cd_offset.to_le_bytes());
    eocd[20..22].copy_from_slice(&0u16.to_le_bytes()); // comment len

    writer.write_all(&eocd)?;
    writer.flush()
}

fn verify_zip_buffer(zip_bytes: &[u8], expected_entries: u16) -> io::Result<()> {
    if zip_bytes.len() < 22 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "generated ZIP payload is truncated",
        ));
    }
    let eocd_pos = zip_bytes.len() - 22;
    let sig_ok = zip_bytes[eocd_pos..eocd_pos + 4] == 0x06054b50u32.to_le_bytes();
    let count = u16::from_le_bytes([zip_bytes[eocd_pos + 10], zip_bytes[eocd_pos + 11]]);
    let cd_size = u32::from_le_bytes(
        zip_bytes[eocd_pos + 12..eocd_pos + 16]
            .try_into()
            .unwrap_or([0; 4]),
    ) as usize;
    let cd_offset = u32::from_le_bytes(
        zip_bytes[eocd_pos + 16..eocd_pos + 20]
            .try_into()
            .unwrap_or([0; 4]),
    ) as usize;
    if !sig_ok || count != expected_entries || cd_offset.saturating_add(cd_size) != eocd_pos {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "generated ZIP payload failed EOCD verification",
        ));
    }
    Ok(())
}

/// Export one match atomically into `<data_dir>/exports/<slug>.zip` without clobbering
/// concurrent exports, using `logs_dir` as a fallback search root when the recorded path was moved.
pub fn export_match_to_dir_with_logs(
    m: &Match,
    data_dir: &Path,
    logs_dir: Option<&Path>,
) -> Result<(PathBuf, String, u64), ExportError> {
    let slice = extract_match_slice_with_logs(m, logs_dir)?;
    let meta = build_match_meta(m);
    let meta_json = serde_json::to_vec_pretty(&meta)
        .map_err(|e| ExportError::Io(io::Error::other(e.to_string())))?;

    let base_stem = base_export_stem(m);
    validate_zip_filename(&format!("{base_stem}.zip"))?;

    // Build and verify the complete ZIP payload in memory before touching disk.
    let log_entry_name = format!("{base_stem}.txt");
    let (dos_time, dos_date) = dos_timestamp_now();
    let mut zip_bytes = Vec::new();
    write_zip(
        &mut zip_bytes,
        &[
            (log_entry_name.as_str(), slice.as_slice()),
            ("match_meta.json", meta_json.as_slice()),
        ],
        dos_time,
        dos_date,
    )?;
    verify_zip_buffer(&zip_bytes, 2)?;

    let exports_dir = data_dir.join("exports");
    fs::create_dir_all(&exports_dir)?;

    for n in 1u32..=MAX_COLLISION_ATTEMPTS {
        let stem = if n == 1 {
            base_stem.clone()
        } else {
            format!("{base_stem}_{n}")
        };
        let file_name = format!("{stem}.zip");
        validate_zip_filename(&file_name)?;
        let target_path = exports_dir.join(&file_name);

        let file = match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target_path)
        {
            Ok(f) => f,
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(ExportError::Io(err)),
        };

        let mut guard = FileCleanupGuard::new(target_path.clone());
        {
            let mut file = file;
            file.write_all(&zip_bytes)?;
            file.flush()?;
        }
        guard.disarm();

        return Ok((target_path, file_name, zip_bytes.len() as u64));
    }

    Err(ExportError::Io(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "too many exported copies of this match already exist",
    )))
}

/// Export one match atomically into `<data_dir>/exports/<slug>.zip` without clobbering
/// concurrent exports.
#[cfg(test)]
pub fn export_match_to_dir(
    m: &Match,
    data_dir: &Path,
) -> Result<(PathBuf, String, u64), ExportError> {
    export_match_to_dir_with_logs(m, data_dir, None)
}

/// Background-thread wrapper returning an `ExportOutcome` ready for the UI channel.
pub fn export_match_zip_with_logs(
    m: &Match,
    data_dir: &Path,
    logs_dir: Option<&Path>,
) -> ExportOutcome {
    match export_match_to_dir_with_logs(m, data_dir, logs_dir) {
        Ok((path, file_name, size_bytes)) => ExportOutcome::Exported {
            match_id: m.id.clone(),
            path,
            file_name,
            size_bytes,
        },
        Err(ExportError::MissingLog { .. }) => ExportOutcome::MissingLog {
            match_id: m.id.clone(),
        },
        Err(err) => ExportOutcome::Failed {
            match_id: m.id.clone(),
            message: err.to_string(),
        },
    }
}

/// Background-thread wrapper returning an `ExportOutcome` ready for the UI channel.
#[cfg(test)]
pub fn export_match_zip(m: &Match, data_dir: &Path) -> ExportOutcome {
    export_match_zip_with_logs(m, data_dir, None)
}

/// Format rounded kilobytes (minimum `1 KB`) for the export confirmation toast.
pub fn format_kb(size_bytes: u64) -> u64 {
    size_bytes.saturating_add(512).div_euclid(1024).max(1)
}

#[cfg(any(windows, test))]
fn strip_windows_verbatim(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    if let Some(unc) = s.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{unc}"))
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path.to_path_buf()
    }
}

#[cfg(any(windows, test))]
fn format_explorer_select_arg(path: &Path) -> String {
    let clean = strip_windows_verbatim(path);
    let safe = clean.to_string_lossy().replace('"', "");
    format!("/select,\"{safe}\"")
}

/// Reveal an exported file pre-selected in the platform's OS file manager.
pub fn reveal_in_folder(path: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let resolved = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let raw = format_explorer_select_arg(&resolved);
        let _ = std::process::Command::new("explorer.exe")
            .raw_arg(raw)
            .spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open")
            .arg("-R")
            .arg(path)
            .spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let parent = path.parent().unwrap_or(path);
        crate::paths::open_folder(parent);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worker::testlog::{death, line, round_start};
    use flate2::read::DeflateDecoder;
    use std::io::Read;
    use std::sync::{
        Arc, Barrier,
        atomic::{AtomicU64, Ordering},
    };

    static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

    /// Minimal PKZIP reader (test-only) verifying EOCD, central directory, local headers,
    /// Deflate inflation, and CRC32 integrity.
    fn read_and_verify_zip(zip_bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
        assert!(zip_bytes.len() >= 22, "archive too short for EOCD");
        let eocd_pos = zip_bytes.len() - 22;
        assert_eq!(
            &zip_bytes[eocd_pos..eocd_pos + 4],
            &0x06054b50u32.to_le_bytes()
        );
        let total_entries =
            u16::from_le_bytes([zip_bytes[eocd_pos + 10], zip_bytes[eocd_pos + 11]]) as usize;
        let cd_size =
            u32::from_le_bytes(zip_bytes[eocd_pos + 12..eocd_pos + 16].try_into().unwrap())
                as usize;
        let cd_offset =
            u32::from_le_bytes(zip_bytes[eocd_pos + 16..eocd_pos + 20].try_into().unwrap())
                as usize;
        assert_eq!(cd_offset + cd_size, eocd_pos);

        let mut out = Vec::with_capacity(total_entries);
        let mut pos = cd_offset;
        for _ in 0..total_entries {
            assert_eq!(&zip_bytes[pos..pos + 4], &0x02014b50u32.to_le_bytes());
            let flags = u16::from_le_bytes([zip_bytes[pos + 8], zip_bytes[pos + 9]]);
            let method = u16::from_le_bytes([zip_bytes[pos + 10], zip_bytes[pos + 11]]);
            assert_eq!(flags, ZIP_FLAG_UTF8);
            assert_eq!(method, ZIP_METHOD_DEFLATE);

            let expected_crc =
                u32::from_le_bytes(zip_bytes[pos + 16..pos + 20].try_into().unwrap());
            let comp_len =
                u32::from_le_bytes(zip_bytes[pos + 20..pos + 24].try_into().unwrap()) as usize;
            let uncomp_len =
                u32::from_le_bytes(zip_bytes[pos + 24..pos + 28].try_into().unwrap()) as usize;
            let name_len = u16::from_le_bytes([zip_bytes[pos + 28], zip_bytes[pos + 29]]) as usize;
            let local_off =
                u32::from_le_bytes(zip_bytes[pos + 42..pos + 46].try_into().unwrap()) as usize;

            let name = std::str::from_utf8(&zip_bytes[pos + 46..pos + 46 + name_len])
                .unwrap()
                .to_string();
            pos += 46 + name_len;

            // Verify matching local file header.
            assert_eq!(
                &zip_bytes[local_off..local_off + 4],
                &0x04034b50u32.to_le_bytes()
            );
            let l_name_len =
                u16::from_le_bytes([zip_bytes[local_off + 26], zip_bytes[local_off + 27]]) as usize;
            let l_extra_len =
                u16::from_le_bytes([zip_bytes[local_off + 28], zip_bytes[local_off + 29]]) as usize;
            assert_eq!(l_name_len, name_len);
            let data_start = local_off + 30 + l_name_len + l_extra_len;
            let compressed = &zip_bytes[data_start..data_start + comp_len];

            let mut decoder = DeflateDecoder::new(compressed);
            let mut inflated = Vec::new();
            decoder.read_to_end(&mut inflated).unwrap();
            assert_eq!(inflated.len(), uncomp_len);
            assert_eq!(crc32fast::hash(&inflated), expected_crc);

            out.push((name, inflated));
        }
        assert_eq!(pos, eocd_pos);
        out
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("mc-export-{tag}-{}-{seq}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn zip_writer_deflate_roundtrip_and_crc32() {
        let payload = b"12/18/2026 17:30:12.528-8  ARENA_MATCH_START,1505,42,3v3,1\r\n".repeat(40);
        let meta = br#"{"date":"2026-12-18","bracket":"3v3","class":"Hunter","spec":"Marksmanship","app_version":"0.5.0"}"#;
        let mut archive = Vec::new();
        write_zip(
            &mut archive,
            &[("match.txt", payload.as_slice()), ("match_meta.json", meta)],
            0x4A20,
            0x5B92,
        )
        .unwrap();

        // Deflate should shrink repetitive combat log lines dramatically.
        assert!(archive.len() < payload.len() / 2);

        let entries = read_and_verify_zip(&archive);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].0, "match.txt");
        assert_eq!(entries[0].1, payload);
        assert_eq!(entries[1].0, "match_meta.json");
        assert_eq!(entries[1].1, meta);
    }

    #[test]
    fn exports_only_selected_match_slice_including_all_shuffle_rounds() {
        let dir = temp_dir("slice");
        let logs = dir.join("Logs");
        fs::create_dir_all(&logs).unwrap();

        let header = line(
            0,
            "COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7",
        );
        // Match 1: 3v3 match BEFORE the Shuffle.
        let match_before = line(10, "ARENA_MATCH_START,1505,42,3v3,1")
            + &line(
                11,
                "SPELL_CAST_SUCCESS,Player-1-1,\"BeforePlayer\",0x511,0x0,0000000000000000,nil,0x80000000,0x80000000,19434,\"Aimed Shot\",0x1",
            )
            + &line(50, "ARENA_MATCH_END,0,40,1800,1810");

        // Match 2: 6-round Solo Shuffle match.
        let mut shuffle_raw = String::new();
        for (n, &win) in [true, false, true, true, false, true].iter().enumerate() {
            let t = 1000 + 100 * n as u32;
            shuffle_raw += &(round_start(t, n) + &death(t + 60, n, win));
        }
        shuffle_raw += &line(1670, "ARENA_MATCH_END,0,300,0,0");

        // Match 3: 2v2 match AFTER the Shuffle.
        let match_after = line(3000, "ARENA_MATCH_START,1505,42,2v2,1")
            + &line(
                3005,
                "SPELL_CAST_SUCCESS,Player-9-9,\"AfterPlayer\",0x511,0x0,0000000000000000,nil,0x80000000,0x80000000,19434,\"AfterMarker\",0x1",
            )
            + &line(3050, "ARENA_MATCH_END,1,45,1900,1910");

        let full_log = format!("{header}{match_before}{shuffle_raw}{match_after}");
        fs::write(logs.join("WoWCombatLog-test.txt"), &full_log).unwrap();

        let report = engine::import(&logs, dir.join("coach.sqlite")).unwrap();
        assert_eq!(report.matches.len(), 3);
        let shuffle_match = report
            .matches
            .iter()
            .find(|m| m.bracket == "Shuffle")
            .expect("expected Shuffle match");
        assert_eq!(shuffle_match.rounds.len(), 6);
        assert!(source_log_available(shuffle_match));

        let (zip_path, file_name, size_bytes) =
            export_match_to_dir(shuffle_match, &dir).expect("export shuffle");
        assert!(zip_path.is_file());
        assert_eq!(size_bytes, fs::metadata(&zip_path).unwrap().len());
        assert_eq!(file_name, "2026-12-01_shuffle_hunter_marksmanship.zip");
        validate_zip_filename(&file_name).unwrap();

        let zip_bytes = fs::read(&zip_path).unwrap();
        let entries = read_and_verify_zip(&zip_bytes);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].0, "2026-12-01_shuffle_hunter_marksmanship.txt");
        let extracted_log = String::from_utf8(entries[0].1.clone()).unwrap();
        let expected_shf_header = line(
            1000,
            "COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7",
        );
        assert_eq!(extracted_log, format!("{expected_shf_header}{shuffle_raw}"));
        assert_eq!(extracted_log.matches("ARENA_MATCH_START").count(), 6);
        assert_eq!(extracted_log.matches("ARENA_MATCH_END").count(), 1);
        assert!(!extracted_log.contains("BeforePlayer"));
        assert!(!extracted_log.contains("AfterMarker"));

        assert_eq!(entries[1].0, "match_meta.json");
        let meta: MatchMeta = serde_json::from_slice(&entries[1].1).unwrap();
        assert_eq!(meta.bracket, "Shuffle");
        assert_eq!(meta.class, "Hunter");
        assert_eq!(meta.spec, "Marksmanship");
        assert_eq!(meta.app_version, env!("CARGO_PKG_VERSION"));
        assert!(meta.date.starts_with("2026-12-01T"));

        // Also export the 2v2 match and verify it contains ONLY the 2v2 slice (with F4 build header).
        let m2v2 = report
            .matches
            .iter()
            .find(|m| m.bracket == "2v2")
            .expect("expected 2v2 match");
        let (zip_2v2, _, _) = export_match_to_dir(m2v2, &dir).unwrap();
        let entries_2v2 = read_and_verify_zip(&fs::read(&zip_2v2).unwrap());
        let text_2v2 = String::from_utf8(entries_2v2[0].1.clone()).unwrap();
        let expected_2v2_header = line(
            3000,
            "COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7",
        );
        assert_eq!(text_2v2, format!("{expected_2v2_header}{match_after}"));
        assert!(!text_2v2.contains("BeforePlayer"));
        assert!(!text_2v2.contains("Rated Solo Shuffle"));

        // F4 round-trip: re-importing the exported Shuffle .txt from the .zip preserves
        // `is_verified_build == true` and emits zero `UnsupportedBuild` warnings.
        let reimport_logs = dir.join("ReimportLogs");
        fs::create_dir_all(&reimport_logs).unwrap();
        fs::write(
            reimport_logs.join("WoWCombatLog-reimport.txt"),
            &entries[0].1,
        )
        .unwrap();
        let reimported = engine::import(&reimport_logs, dir.join("reimport.sqlite")).unwrap();
        assert_eq!(reimported.matches.len(), 1);
        assert_eq!(reimported.matches[0].rounds.len(), 6);
        assert!(
            reimported.matches[0]
                .rounds
                .iter()
                .all(|r| engine::is_verified_build(&r.replay.build)),
            "all re-imported rounds must retain verified build 12.1.7"
        );
        assert!(
            reimported
                .typed_warnings
                .iter()
                .all(|w| !matches!(w, engine::ReportWarning::UnsupportedBuild { .. })),
            "re-imported zip must emit zero UnsupportedBuild warnings: {:?}",
            reimported.typed_warnings
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn strict_slugging_path_traversal_rejection_and_collision_suffixes() {
        assert_eq!(slug_component("Death Knight"), "death-knight");
        assert_eq!(slug_component("Marksmanship"), "marksmanship");
        assert_eq!(slug_component("../evil\\name:123?"), "evilname123");
        assert_eq!(slug_component("../../../"), "unknown");
        assert_eq!(slug_component("日本語"), "unknown");

        assert!(validate_zip_filename("2026-12-18_shuffle_hunter_marksmanship.zip").is_ok());
        assert!(validate_zip_filename("2026-12-18_shuffle_hunter_marksmanship_2.zip").is_ok());
        assert!(validate_zip_filename("console.zip").is_ok());
        assert!(validate_zip_filename("common.zip").is_ok());
        assert!(validate_zip_filename("com0.zip").is_ok());
        assert!(validate_zip_filename("com10.zip").is_ok());
        assert!(validate_zip_filename("lpt0.zip").is_ok());
        for bad in [
            "",
            "../escape.zip",
            "a/b.zip",
            "a\\b.zip",
            "C:evil.zip",
            "UpperCase.zip",
            "space name.zip",
            "no_ext",
            "-leading-dash.zip",
            ".hidden.zip",
            "CON.zip",
            "con.zip",
            "PRN.zip",
            "prn.zip",
            "AUX.zip",
            "aux.zip",
            "NUL.zip",
            "nul.zip",
            "nul.txt",
            "COM1.zip",
            "com1.zip",
            "com9.zip",
            "LPT1.zip",
            "lpt1.zip",
            "lpt9.foo",
            "con.extra.zip",
        ] {
            assert!(
                validate_zip_filename(bad).is_err(),
                "expected rejection for '{bad}'"
            );
        }

        // Collision auto-suffixing: base, _2, _3.
        let dir = temp_dir("collision");
        let logs = dir.join("Logs");
        fs::create_dir_all(&logs).unwrap();
        let raw = line(
            0,
            "COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7",
        ) + &round_start(100, 0)
            + &death(160, 0, true)
            + &line(170, "ARENA_MATCH_END,0,60,0,0");
        fs::write(logs.join("WoWCombatLog.txt"), raw).unwrap();
        let report = engine::import(&logs, dir.join("coach.sqlite")).unwrap();
        let m = &report.matches[0];

        let (p1, n1, _) = export_match_to_dir(m, &dir).unwrap();
        let (p2, n2, _) = export_match_to_dir(m, &dir).unwrap();
        let (p3, n3, _) = export_match_to_dir(m, &dir).unwrap();
        assert_eq!(n1, "2026-12-01_shuffle_hunter_marksmanship.zip");
        assert_eq!(n2, "2026-12-01_shuffle_hunter_marksmanship_2.zip");
        assert_eq!(n3, "2026-12-01_shuffle_hunter_marksmanship_3.zip");
        assert!(p1.is_file() && p2.is_file() && p3.is_file());

        // No stray temp files left behind.
        let leftovers: Vec<_> = fs::read_dir(dir.join("exports"))
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp-"))
            .collect();
        assert!(leftovers.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_source_log_returns_clean_error() {
        let dir = temp_dir("missing");
        let logs = dir.join("Logs");
        fs::create_dir_all(&logs).unwrap();
        let log_path = logs.join("WoWCombatLog.txt");
        let raw = line(
            0,
            "COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7",
        ) + &round_start(100, 0)
            + &death(160, 0, true)
            + &line(170, "ARENA_MATCH_END,0,60,0,0");
        fs::write(&log_path, raw).unwrap();
        let report = engine::import(&logs, dir.join("coach.sqlite")).unwrap();
        let m = &report.matches[0];
        assert!(source_log_available(m));

        fs::remove_file(&log_path).unwrap();
        assert!(!source_log_available(m));
        let dest = dir.join("out-missing");
        assert!(matches!(
            export_match_to_dir(m, &dest),
            Err(ExportError::MissingLog { .. })
        ));
        assert!(
            !dest.join("exports").exists(),
            "exports directory must not be created when slice validation fails"
        );
        assert!(matches!(
            export_match_zip(m, &dir),
            ExportOutcome::MissingLog { .. }
        ));

        // F3: Non-missing validation mismatch must return ExportOutcome::Failed with the real cause,
        // NOT ExportOutcome::MissingLog ("moved or deleted").
        let corrupt = line(
            0,
            "COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7",
        ) + &round_start(100, 0)
            + &death(160, 0, true)
            + &line(170, "ARENA_MATCH_END,9,60,0,0");
        fs::write(&log_path, corrupt).unwrap();
        match export_match_zip(m, &dir) {
            ExportOutcome::Failed { message, .. } => {
                assert!(
                    !message.contains("moved or deleted"),
                    "validation failure must not claim file moved or deleted: {message}"
                );
                assert!(
                    message.contains("validation"),
                    "expected validation cause in message: {message}"
                );
            }
            other => panic!("expected ExportOutcome::Failed for corrupted slice, got {other:?}"),
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn explorer_select_arg_handles_verbatim_prefix_and_spaces() {
        let p = Path::new(
            r"\\?\C:\Users\Player Name\AppData\Local\NemPvPCoach\exports\2026-12-18_shuffle_hunter_marksmanship.zip",
        );
        assert_eq!(
            format_explorer_select_arg(p),
            r#"/select,"C:\Users\Player Name\AppData\Local\NemPvPCoach\exports\2026-12-18_shuffle_hunter_marksmanship.zip""#
        );
        assert_eq!(format_kb(0), 1);
        assert_eq!(format_kb(400), 1);
        assert_eq!(format_kb(184 * 1024), 184);
        assert_eq!(format_kb(184 * 1024 + 600), 185);
    }

    #[test]
    fn headless_review_context_strip_anchors_export_zip_without_overlap() {
        use crate::app::{App, Page, ToastKind};
        use eframe::egui;

        let dir = temp_dir("headless");
        let logs = dir.join("Logs");
        fs::create_dir_all(&logs).unwrap();
        let log_path = logs.join("WoWCombatLog.txt");

        let mut text = line(
            0,
            "COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7",
        );
        // Match 0: 3v3 arena match.
        text += &line(10, "ARENA_MATCH_START,1505,42,3v3,1");
        text += &line(50, "ARENA_MATCH_END,0,40,1800,1810");
        // Match 1: 6-round Solo Shuffle match.
        for (n, &win) in [true, false, true, true, false, true].iter().enumerate() {
            let t = 1000 + 100 * n as u32;
            text += &(round_start(t, n) + &death(t + 60, n, win));
        }
        text += &line(1670, "ARENA_MATCH_END,0,300,0,0");
        fs::write(&log_path, text).unwrap();
        engine::import(&logs, dir.join("coach.sqlite")).unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let args = crate::Args {
            no_detect: true,
            logs: Some(logs),
            ..Default::default()
        };
        let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());
        for _ in 0..200 {
            app.poll(0.0);
            if app.db_loaded {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(app.db_loaded, "startup DB load must finish");
        app.page = Page::Review;

        fn render_texts(
            app: &mut App,
            ctx: &egui::Context,
            size: egui::Vec2,
        ) -> Vec<(String, egui::Rect)> {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(Default::default(), size)),
                ..Default::default()
            };
            let mut host = eframe::Frame::_new_kittest();
            let mut out = ctx.run_ui(input, |ui| eframe::App::ui(app, ui, &mut host));
            out.textures_delta.clear();
            fn walk(shape: &egui::Shape, out: &mut Vec<(String, egui::Rect)>) {
                match shape {
                    egui::Shape::Text(t) => {
                        let r = egui::Rect::from_min_size(t.pos, t.galley.size());
                        out.push((t.galley.text().to_string(), r));
                    }
                    egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                    _ => {}
                }
            }
            let mut items = Vec::new();
            out.shapes.iter().for_each(|s| walk(&s.shape, &mut items));
            items
        }

        let shuffle_idx = app
            .report
            .matches
            .iter()
            .position(|m| m.bracket == "Shuffle")
            .unwrap();
        let arena_idx = app
            .report
            .matches
            .iter()
            .position(|m| m.bracket == "3v3")
            .unwrap();

        for size in [egui::vec2(1180.0, 720.0), egui::vec2(1440.0, 900.0)] {
            // Solo Shuffle layout.
            app.select(shuffle_idx);
            app.page = Page::Review;
            render_texts(&mut app, &ctx, size);
            let shuffle_items = render_texts(&mut app, &ctx, size);
            let (label, shuffle_export_rect) = shuffle_items
                .iter()
                .find(|(t, _)| t == "Export .zip")
                .expect("Export .zip missing on Shuffle review strip")
                .clone();
            assert!(label.is_ascii(), "Export .zip must be pure ASCII");

            // Expected button rect: [size.x - 24 - 96, size.x - 24]
            let btn_left = size.x - 24.0 - 96.0;
            let btn_right = size.x - 24.0;
            assert!(
                shuffle_export_rect.left() >= btn_left && shuffle_export_rect.right() <= btn_right,
                "Export .zip text {shuffle_export_rect:?} outside expected [{btn_left}, {btn_right}]"
            );

            // Verify all 6 round pills sit strictly left of Export .zip with zero overlap.
            for label_prefix in ["R1 ", "R2 ", "R3 ", "R4 ", "R5 ", "R6 "] {
                let (_, pill_text_rect) = shuffle_items
                    .iter()
                    .find(|(t, _)| t.starts_with(label_prefix))
                    .unwrap_or_else(|| panic!("missing round pill {label_prefix} at {size:?}"));
                assert!(
                    pill_text_rect.right() < btn_left,
                    "round pill {label_prefix} ({pill_text_rect:?}) overlaps Export .zip left ({btn_left}) at {size:?}"
                );
            }

            // 3v3 Arena layout: Export .zip stays anchored in the exact same top-right spot.
            app.select(arena_idx);
            app.page = Page::Review;
            render_texts(&mut app, &ctx, size);
            let arena_items = render_texts(&mut app, &ctx, size);
            let (_, arena_export_rect) = arena_items
                .iter()
                .find(|(t, _)| t == "Export .zip")
                .expect("Export .zip missing on 3v3 review strip");
            assert!(
                (arena_export_rect.center().x - shuffle_export_rect.center().x).abs() < 0.5
                    && (arena_export_rect.center().y - shuffle_export_rect.center().y).abs() < 0.5,
                "Export .zip position drifted between Shuffle ({shuffle_export_rect:?}) and 3v3 ({arena_export_rect:?})"
            );
        }

        // Verify background export completion triggers the extended success toast with "Show in folder".
        let shuffle_match = app.report.matches[shuffle_idx].clone();
        let outcome = export_match_zip(&shuffle_match, &dir);
        app.exports.tx.send(outcome).unwrap();
        render_texts(&mut app, &ctx, egui::vec2(1440.0, 900.0));
        let items = render_texts(&mut app, &ctx, egui::vec2(1440.0, 900.0));
        let toast = app.toast.as_ref().expect("expected export success toast");
        assert_eq!(toast.kind, ToastKind::Success);
        assert_eq!(toast.duration, 8.0);
        assert!(toast.text.starts_with("Exported "));
        assert!(toast.text.contains(".zip ("));
        assert!(toast.text.contains(" KB)"));
        assert!(toast.text.contains("raw combat logs"));
        assert!(toast.reveal_path.as_ref().is_some_and(|p| p.is_file()));
        assert!(
            items
                .iter()
                .any(|(t, _)| t == "Show in folder" && t.is_ascii()),
            "missing Show in folder in {items:?}"
        );

        // Verify missing-log fallback triggers the exact GOLD warning toast.
        fs::remove_file(&log_path).unwrap();
        let missing_outcome = export_match_zip(&shuffle_match, &dir);
        app.exports.tx.send(missing_outcome).unwrap();
        render_texts(&mut app, &ctx, egui::vec2(1440.0, 900.0));
        let warn_items = render_texts(&mut app, &ctx, egui::vec2(1440.0, 900.0));
        let warn_toast = app.toast.as_ref().expect("expected missing-log toast");
        assert_eq!(warn_toast.kind, ToastKind::Warning);
        assert_eq!(warn_toast.duration, 8.0);
        assert_eq!(
            warn_toast.text,
            "Can't export: original WoW combat log file was moved or deleted."
        );
        assert!(warn_toast.reveal_path.is_none());
        assert!(
            warn_items
                .iter()
                .any(|(t, _)| t
                    == "Can't export: original WoW combat log file was moved or deleted.")
        );

        drop(app);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn python_zipfile_testzip_validates_exported_archive() {
        let dir = temp_dir("pyzip");
        let logs = dir.join("Logs");
        fs::create_dir_all(&logs).unwrap();

        let header = line(
            0,
            "COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7",
        );
        let mut shuffle_raw = String::new();
        for (n, &win) in [true, false, true, true, false, true].iter().enumerate() {
            let t = 500 + 100 * n as u32;
            shuffle_raw += &(round_start(t, n) + &death(t + 60, n, win));
        }
        shuffle_raw += &line(1170, "ARENA_MATCH_END,0,300,0,0");
        fs::write(
            logs.join("WoWCombatLog.txt"),
            format!("{header}{shuffle_raw}"),
        )
        .unwrap();

        let report = engine::import(&logs, dir.join("coach.sqlite")).unwrap();
        let m = &report.matches[0];
        let (zip_path, _, _) = export_match_to_dir(m, &dir).unwrap();

        let script = r#"
import json, sys, zipfile
p = sys.argv[1]
with zipfile.ZipFile(p, 'r') as zf:
    bad = zf.testzip()
    assert bad is None, f"corrupt member: {bad}"
    names = zf.namelist()
    assert len(names) == 2, f"unexpected entries: {names}"
    assert names[0].endswith('.txt')
    assert names[1] == 'match_meta.json'
    for info in zf.infolist():
        assert info.compress_type == zipfile.ZIP_DEFLATED
        assert info.flag_bits & 0x0800
    log_text = zf.read(names[0]).decode('utf-8')
    assert log_text.count('ARENA_MATCH_START') == 6
    assert log_text.count('ARENA_MATCH_END') == 1
    meta = json.loads(zf.read('match_meta.json').decode('utf-8'))
    assert meta['bracket'] == 'Shuffle'
    assert meta['class'] == 'Hunter'
    assert meta['spec'] == 'Marksmanship'
    assert meta['app_version']
print('PYTHON_TESTZIP_OK', names)
"#;

        let output = ["python", "python3"].into_iter().find_map(|exe| {
            std::process::Command::new(exe)
                .arg("-c")
                .arg(script)
                .arg(&zip_path)
                .output()
                .ok()
        });
        if let Some(out) = output {
            assert!(
                out.status.success(),
                "python zipfile validation failed:\nstdout: {}\nstderr: {}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            let stdout = String::from_utf8_lossy(&out.stdout);
            assert!(
                stdout.contains("PYTHON_TESTZIP_OK"),
                "unexpected stdout: {stdout}"
            );
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn concurrent_same_stem_exports_publish_distinct_valid_zips() {
        let dir = temp_dir("concurrent");
        let logs = dir.join("Logs");
        fs::create_dir_all(&logs).unwrap();

        let header = line(
            0,
            "COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7",
        );
        let match_a = line(10, "ARENA_MATCH_START,1505,42,2v2,1")
            + &line(
                11,
                "COMBATANT_INFO,Player-0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,254,[],(0),[]",
            )
            + &line(
                12,
                "SPELL_CAST_SUCCESS,Player-0,\"Self\",0x511,0x0,Player-1,\"MatchAMarker\",0x548,0x0,19434,\"Aimed Shot\",0x1",
            )
            + &line(50, "ARENA_MATCH_END,0,40,1800,1810");
        let match_b = line(200, "ARENA_MATCH_START,1505,42,2v2,1")
            + &line(
                201,
                "COMBATANT_INFO,Player-0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,254,[],(0),[]",
            )
            + &line(
                202,
                "SPELL_CAST_SUCCESS,Player-0,\"Self\",0x511,0x0,Player-1,\"MatchBMarker\",0x548,0x0,19434,\"Aimed Shot\",0x1",
            )
            + &line(240, "ARENA_MATCH_END,0,40,1810,1820");

        fs::write(
            logs.join("WoWCombatLog-concurrent.txt"),
            format!("{header}{match_a}{match_b}"),
        )
        .unwrap();

        let report = engine::import(&logs, dir.join("coach.sqlite")).unwrap();
        assert_eq!(report.matches.len(), 2);
        let m_a = report.matches[0].clone();
        let m_b = report.matches[1].clone();
        assert_eq!(base_export_stem(&m_a), base_export_stem(&m_b));

        // Run multiple synchronized rounds to catch any publish race.
        for _ in 0..4 {
            let barrier = Arc::new(Barrier::new(2));
            let b1 = Arc::clone(&barrier);
            let b2 = Arc::clone(&barrier);
            let d1 = dir.clone();
            let d2 = dir.clone();
            let ma = m_a.clone();
            let mb = m_b.clone();

            let h1 = std::thread::spawn(move || {
                b1.wait();
                export_match_to_dir(&ma, &d1)
            });
            let h2 = std::thread::spawn(move || {
                b2.wait();
                export_match_to_dir(&mb, &d2)
            });

            let (p1, n1, s1) = h1.join().unwrap().expect("thread 1 export");
            let (p2, n2, s2) = h2.join().unwrap().expect("thread 2 export");
            assert_ne!(p1, p2, "concurrent exports clobbered the same path");
            assert_ne!(n1, n2);
            assert!(p1.is_file() && p2.is_file());
            assert_eq!(s1, fs::metadata(&p1).unwrap().len());
            assert_eq!(s2, fs::metadata(&p2).unwrap().len());

            let e1 = read_and_verify_zip(&fs::read(&p1).unwrap());
            let e2 = read_and_verify_zip(&fs::read(&p2).unwrap());
            let t1 = String::from_utf8(e1[0].1.clone()).unwrap();
            let t2 = String::from_utf8(e2[0].1.clone()).unwrap();
            let header_a = line(
                10,
                "COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7",
            );
            let header_b = line(
                200,
                "COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7",
            );
            assert_eq!(t1, format!("{header_a}{match_a}"));
            assert_eq!(t2, format!("{header_b}{match_b}"));
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn breakit_cat5_write_zip_simulated_storage_full_propagates_cleanly() {
        struct StorageFullWriter {
            limit: usize,
            written: usize,
            fail_on_flush: bool,
        }

        impl Write for StorageFullWriter {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                if self.written >= self.limit {
                    return Err(io::Error::new(
                        io::ErrorKind::StorageFull,
                        "simulated disk full",
                    ));
                }
                let allow = (self.limit - self.written).min(buf.len());
                self.written += allow;
                Ok(allow)
            }
            fn flush(&mut self) -> io::Result<()> {
                if self.fail_on_flush {
                    Err(io::Error::new(
                        io::ErrorKind::StorageFull,
                        "simulated disk full on flush",
                    ))
                } else {
                    Ok(())
                }
            }
        }

        let payload = b"12/18/2026 17:30:12.528-8  ARENA_MATCH_START,1505,42,3v3,1\r\n".repeat(20);
        let meta = br#"{"date":"2026-12-18"}"#;
        let entries = [
            ("match.txt", payload.as_slice()),
            ("match_meta.json", meta.as_slice()),
        ];

        // Fail at 0 bytes, mid-header, mid-payload, mid-central-directory, and on flush.
        for (limit, fail_flush) in [
            (0, false),
            (16, false),
            (80, false),
            (200, false),
            (10_000, true),
        ] {
            let mut w = StorageFullWriter {
                limit,
                written: 0,
                fail_on_flush: fail_flush,
            };
            let err = write_zip(&mut w, &entries, 0x4A20, 0x5B92)
                .expect_err("expected StorageFull error");
            assert_eq!(err.kind(), io::ErrorKind::StorageFull);
        }
    }
}
