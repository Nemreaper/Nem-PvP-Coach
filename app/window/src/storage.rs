//! Local crash-safe atomic file replacement and generic JSON persistence with
//! one-time `.bad` backup and I/O-error pause recovery.
use serde::{Serialize, de::DeserializeOwned};
use std::{
    fs, io,
    marker::PhantomData,
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[cfg(windows)]
fn replace_file(tmp: &Path, dest: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;

    const MOVEFILE_REPLACE_EXISTING: u32 = 0x1;
    const MOVEFILE_WRITE_THROUGH: u32 = 0x8;

    #[link(name = "kernel32")]
    // SAFETY: `MoveFileExW` is a standard Win32 API exported by `kernel32.dll` using the
    // `system` ABI with parameter and return types matching the Windows SDK signature.
    unsafe extern "system" {
        fn MoveFileExW(
            lpExistingFileName: *const u16,
            lpNewFileName: *const u16,
            dwFlags: u32,
        ) -> i32;
    }

    let src: Vec<u16> = tmp.as_os_str().encode_wide().chain(Some(0)).collect();
    let dst: Vec<u16> = dest.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: `src` and `dst` are valid, null-terminated UTF-16 paths that outlive the call.
    let ok = unsafe {
        MoveFileExW(
            src.as_ptr(),
            dst.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if ok != 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(not(windows))]
fn replace_file(tmp: &Path, dest: &Path) -> io::Result<()> {
    fs::rename(tmp, dest)
}

fn ensure_parent_dir(path: &Path) -> io::Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    Ok(())
}

fn write_atomic_with<F>(path: &Path, write_fn: F) -> io::Result<()>
where
    F: FnOnce(&mut fs::File) -> io::Result<()>,
{
    ensure_parent_dir(path)?;
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".to_string());
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_file_name(format!(".{file_name}.tmp.{}.{seq}", std::process::id()));
    let write_res = (|| -> io::Result<()> {
        let mut f = fs::File::create(&tmp)?;
        write_fn(&mut f)?;
        io::Write::flush(&mut f)?;
        f.sync_all()
    })();
    if let Err(e) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = replace_file(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

/// Atomically write raw `content` bytes to `path` via a sibling temporary file + `sync_all`
/// + atomic replacement (`MoveFileExW` on Windows, `rename` on Unix).
pub(crate) fn write_atomic_bytes(path: &Path, content: &[u8]) -> io::Result<()> {
    write_atomic_with(path, |f| io::Write::write_all(f, content))
}

/// Atomically write UTF-8 `content` to `path`.
pub(crate) fn write_atomic(path: &Path, content: &str) -> io::Result<()> {
    write_atomic_bytes(path, content.as_bytes())
}

/// Generic JSON file adapter providing atomic writes, one-time corrupt-file `.bad` backup,
/// and I/O-error pause recovery for local application stores (`settings.json`, `calibration.json`).
pub(crate) struct JsonFile<T> {
    file_name: &'static str,
    label: &'static str,
    saved_noun: &'static str,
    write_defaults_on_corrupt: bool,
    _marker: PhantomData<fn() -> T>,
}

impl<T> JsonFile<T> {
    pub(crate) const fn new(
        file_name: &'static str,
        label: &'static str,
        saved_noun: &'static str,
        write_defaults_on_corrupt: bool,
    ) -> Self {
        Self {
            file_name,
            label,
            saved_noun,
            write_defaults_on_corrupt,
            _marker: PhantomData,
        }
    }
}

impl<T: Default + Serialize + DeserializeOwned> JsonFile<T> {
    /// Load `<dir>/<file_name>`, returning `Ok(Default)` only when the file does not exist.
    /// Any I/O or JSON parse error returns `Err` so callers never overwrite unreadable data.
    pub(crate) fn load(&self, dir: &Path) -> Result<T, String> {
        let path = dir.join(self.file_name);
        let bytes = match fs::read(&path) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(T::default()),
            Err(e) => {
                return Err(format!(
                    "Could not read {} ({e}). Saving {} is paused to protect existing data.",
                    self.file_name, self.label
                ));
            }
        };
        serde_json::from_slice::<T>(&bytes).map_err(|e| {
            format!(
                "Could not parse {} ({e}). Saving {} is paused to protect existing data.",
                self.file_name, self.label
            )
        })
    }

    /// Startup load with corrupt-file recovery:
    /// - Missing file -> `Ok((Default, None))`.
    /// - I/O read failure -> `Err(notice)` (caller must pause saves until a re-read succeeds).
    /// - Corrupt JSON -> backs up exact original bytes to `<file_name>.bad`, optionally writes
    ///   defaults atomically when `write_defaults_on_corrupt` is set, and returns
    ///   `Ok((Default, Some(notice)))` (or `Err(notice)` if backup / default write fails).
    pub(crate) fn load_with_notice(&self, dir: &Path) -> Result<(T, Option<String>), String> {
        let path = dir.join(self.file_name);
        let bytes = match fs::read(&path) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok((T::default(), None)),
            Err(e) => {
                return Err(format!(
                    "Could not read {} ({e}). Saving {} is paused until {} can be read again.",
                    self.file_name, self.label, self.file_name
                ));
            }
        };
        match serde_json::from_slice::<T>(&bytes) {
            Ok(value) => Ok((value, None)),
            Err(_) => {
                let bad_name = format!("{}.bad", self.file_name);
                let bad_path = dir.join(&bad_name);
                if let Err(e) =
                    write_atomic_bytes(&bad_path, &bytes).or_else(|_| fs::write(&bad_path, &bytes))
                {
                    return Err(format!(
                        "{} could not be parsed and backing them up to {bad_name} failed ({e}). Saving is paused to protect {}.",
                        self.saved_noun, self.file_name
                    ));
                }
                let defaults = T::default();
                if self.write_defaults_on_corrupt
                    && let Err(e) = self.save(dir, &defaults)
                {
                    return Err(format!(
                        "{} could not be parsed (backed up to {bad_name}), and writing default {} failed ({e}). Saving is paused.",
                        self.saved_noun, self.file_name
                    ));
                }
                Ok((
                    defaults,
                    Some(format!(
                        "{} could not be read and were reset. The original file was backed up to {bad_name}.",
                        self.saved_noun
                    )),
                ))
            }
        }
    }

    /// Serialize `value` as pretty JSON and write atomically to `<dir>/<file_name>`.
    pub(crate) fn save(&self, dir: &Path, value: &T) -> Result<(), String> {
        let json = serde_json::to_string_pretty(value)
            .map_err(|e| format!("Could not serialize {}: {e}", self.file_name))?;
        write_atomic(&dir.join(self.file_name), &json)
            .map_err(|e| format!("Could not save {}: {e}", self.file_name))
    }

    /// Read `<dir>/<file_name>`, apply `f`, and save atomically. Aborts on read/parse error.
    pub(crate) fn update(&self, dir: &Path, f: impl FnOnce(&mut T)) -> Result<T, String> {
        let mut value = self.load(dir)?;
        f(&mut value);
        self.save(dir, &value)?;
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
    struct Sample {
        #[serde(default)]
        items: Vec<String>,
    }

    const SAMPLE_FILE: JsonFile<Sample> =
        JsonFile::new("sample.json", "sample data", "Saved sample data", true);

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("mc-storage-{tag}-{}-{seq}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn write_atomic_overwrites_cleanly_without_leaving_tmp_files() {
        let dir = temp_dir("atomic");
        let target = dir.join("nested").join("data.txt");
        for i in 0..8 {
            let body = format!("payload-{i}");
            write_atomic(&target, &body).unwrap();
            assert_eq!(fs::read_to_string(&target).unwrap(), body);
        }
        let entries: Vec<String> = fs::read_dir(target.parent().unwrap())
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries, vec!["data.txt"]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn json_file_backs_up_corrupt_bytes_writes_defaults_and_supports_update() {
        let dir = temp_dir("corrupt");
        let corrupt = b"{ broken json [1, 2";
        fs::write(dir.join("sample.json"), corrupt).unwrap();

        let (loaded, notice) = SAMPLE_FILE.load_with_notice(&dir).unwrap();
        assert_eq!(loaded, Sample::default());
        assert!(
            notice
                .as_deref()
                .is_some_and(|n| n.contains("sample.json.bad")),
            "expected .bad notice, got {notice:?}"
        );
        assert_eq!(fs::read(dir.join("sample.json.bad")).unwrap(), corrupt);

        let updated = SAMPLE_FILE
            .update(&dir, |s| s.items.push("ok".into()))
            .unwrap();
        assert_eq!(updated.items, vec!["ok"]);
        assert_eq!(SAMPLE_FILE.load(&dir).unwrap(), updated);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn json_file_pauses_on_io_error_without_overwriting_existing_data() {
        let dir = temp_dir("io-pause");
        let path = dir.join("sample.json");
        SAMPLE_FILE
            .save(
                &dir,
                &Sample {
                    items: vec!["keep".into()],
                },
            )
            .unwrap();
        let original = fs::read(&path).unwrap();

        #[cfg(windows)]
        let _lock = {
            use std::os::windows::fs::OpenOptionsExt;
            fs::OpenOptions::new()
                .read(true)
                .write(true)
                .share_mode(0)
                .open(&path)
                .unwrap()
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
        }

        let err = SAMPLE_FILE.load_with_notice(&dir);
        let upd_err = SAMPLE_FILE.update(&dir, |s| s.items.push("wiped".into()));

        #[cfg(windows)]
        drop(_lock);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        }

        assert!(err.is_err());
        assert!(upd_err.is_err());
        assert_eq!(fs::read(&path).unwrap(), original);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn breakit_cat3_ensure_parent_dir_handles_bare_relative_and_nested_paths() {
        assert!(ensure_parent_dir(Path::new("bare-relative.json")).is_ok());
        assert!(ensure_parent_dir(Path::new("")).is_ok());

        let base = temp_dir("relpath");
        let nested_file = base.join("a").join("b").join("settings.json");
        assert!(ensure_parent_dir(&nested_file).is_ok());
        assert!(base.join("a").join("b").is_dir());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn breakit_cat5_write_atomic_simulated_storage_full_preserves_prior_file_and_cleans_tmp() {
        let base = temp_dir("enospc");
        let dest = base.join("settings.json");
        let original = b"{\"starred\":[\"keep-me\"]}";
        fs::write(&dest, original).unwrap();

        let err = write_atomic_with(&dest, |f| {
            io::Write::write_all(f, b"{\"starred\":[\"half")?;
            Err(io::Error::new(
                io::ErrorKind::StorageFull,
                "simulated disk full",
            ))
        })
        .expect_err("expected StorageFull error");
        assert_eq!(err.kind(), io::ErrorKind::StorageFull);
        assert_eq!(fs::read(&dest).unwrap(), original);
        let leftovers: Vec<String> = fs::read_dir(&base)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            !leftovers.iter().any(|n| n.contains(".tmp.")),
            "{leftovers:?}"
        );
        let _ = fs::remove_dir_all(&base);
    }
}
