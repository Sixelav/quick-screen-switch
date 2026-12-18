use crate::error::{Result, VireventError};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::{
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
};
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};
use windows::core::PCWSTR;

static TMP_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Named inter-process Win32 mutex synchronizing concurrent `config.toml` / `state.json` /
/// `known_monitors.json` reads-modify-writes across `virevent.exe`, `virevent-tray.exe`, and `virevent-gui.exe`.
const STORAGE_MUTEX_NAME: &str = "Local\\VireventStorageLock";

pub struct StorageLockGuard {
    handle: HANDLE,
    acquired: bool,
}

impl StorageLockGuard {
    /// Acquires the inter-process storage lock (waiting up to `timeout_ms`).
    pub fn acquire(timeout_ms: u32) -> Self {
        let wide: Vec<u16> = STORAGE_MUTEX_NAME
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: `wide` is null-terminated UTF-16.
        unsafe {
            let Ok(handle) = CreateMutexW(None, false, PCWSTR(wide.as_ptr())) else {
                return Self {
                    handle: HANDLE::default(),
                    acquired: false,
                };
            };
            let wait_res = WaitForSingleObject(handle, timeout_ms);
            let acquired = wait_res == WAIT_OBJECT_0 || wait_res == WAIT_ABANDONED;
            Self { handle, acquired }
        }
    }
}

impl Drop for StorageLockGuard {
    fn drop(&mut self) {
        if !self.handle.is_invalid() {
            // SAFETY: Valid `HANDLE` returned by `CreateMutexW`.
            unsafe {
                if self.acquired {
                    let _ = ReleaseMutex(self.handle);
                }
                let _ = CloseHandle(self.handle);
            }
        }
    }
}

fn to_wide_null(path: &Path) -> Vec<u16> {
    path.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn make_temp_sibling_path(dest: &Path) -> PathBuf {
    let parent = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let stem = dest
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("virevent-data");
    let pid = std::process::id();
    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    parent.join(format!(".{stem}.{pid}.{seq}.tmp"))
}

/// Atomically writes `content` to `dest_path`:
/// 1. Acquires the inter-process storage mutex.
/// 2. Ensures parent directories exist.
/// 3. Writes to a unique temporary sibling file with `create_new(true)`.
/// 4. Flushes and calls `sync_all()` so bytes reach disk before replacement.
/// 5. Atomically replaces `dest_path` via `MoveFileExW(MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)`
///    with brief retries in case an indexer/antivirus momentarily holds a read handle.
pub fn atomic_write_str(dest_path: &Path, content: &str) -> Result<()> {
    let _lock = StorageLockGuard::acquire(3_000);

    if let Some(parent) = dest_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|source| VireventError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }

    let tmp_path = make_temp_sibling_path(dest_path);

    let write_res = (|| -> std::io::Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)?;
        file.write_all(content.as_bytes())?;
        file.flush()?;
        file.sync_all()?;
        Ok(())
    })();

    if let Err(source) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(VireventError::Io {
            path: tmp_path,
            source,
        });
    }

    let src_wide = to_wide_null(&tmp_path);
    let dst_wide = to_wide_null(dest_path);
    let flags = MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH;

    let mut last_err: Option<std::io::Error> = None;
    for attempt in 0..5 {
        // SAFETY: Both paths are valid null-terminated UTF-16 buffers.
        let moved =
            unsafe { MoveFileExW(PCWSTR(src_wide.as_ptr()), PCWSTR(dst_wide.as_ptr()), flags) };
        if moved.is_ok() {
            return Ok(());
        }
        last_err = Some(std::io::Error::last_os_error());
        if attempt < 4 {
            std::thread::sleep(Duration::from_millis(15 * (attempt + 1)));
        }
    }

    let _ = fs::remove_file(&tmp_path);
    Err(VireventError::Io {
        path: dest_path.to_path_buf(),
        source: last_err.unwrap_or_else(|| std::io::Error::other("MoveFileExW failed")),
    })
}

/// Reads a UTF-8 text file while enforcing a strict maximum byte limit (`max_bytes`)
/// both on file metadata and during streaming `Read::take`, preventing memory-exhaustion DoS
/// even on special files or files growing concurrently.
pub fn read_bounded_utf8(path: &Path, max_bytes: u64) -> Result<String> {
    let file = File::open(path).map_err(|source| VireventError::Io {
        path: path.to_path_buf(),
        source,
    })?;

    if let Ok(meta) = file.metadata()
        && meta.len() > max_bytes
    {
        return Err(VireventError::FileTooLarge {
            path: path.to_path_buf(),
            size_bytes: meta.len(),
            max_bytes,
        });
    }

    let cap = (max_bytes.min(64 * 1024) as usize).max(256);
    let mut buf = Vec::with_capacity(cap);
    let mut limited = file.take(max_bytes.saturating_add(1));
    limited
        .read_to_end(&mut buf)
        .map_err(|source| VireventError::Io {
            path: path.to_path_buf(),
            source,
        })?;

    if (buf.len() as u64) > max_bytes {
        return Err(VireventError::FileTooLarge {
            path: path.to_path_buf(),
            size_bytes: buf.len() as u64,
            max_bytes,
        });
    }

    String::from_utf8(buf).map_err(|e| VireventError::Io {
        path: path.to_path_buf(),
        source: std::io::Error::new(std::io::ErrorKind::InvalidData, e),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_write_replaces_cleanly_and_leaves_no_temp_file_behind() {
        let dir = std::env::temp_dir().join(format!("virevent_atomic_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let target = dir.join("config.toml");
        atomic_write_str(&target, "[settings]\nlanguage = \"fr\"\n").unwrap();
        assert_eq!(
            read_bounded_utf8(&target, 1024).unwrap(),
            "[settings]\nlanguage = \"fr\"\n"
        );

        // Overwrite existing file atomically
        atomic_write_str(&target, "[settings]\nlanguage = \"en\"\n").unwrap();
        assert_eq!(
            read_bounded_utf8(&target, 1024).unwrap(),
            "[settings]\nlanguage = \"en\"\n"
        );

        // Enforce byte limit
        let too_small = read_bounded_utf8(&target, 5);
        assert!(matches!(too_small, Err(VireventError::FileTooLarge { .. })));

        // Verify zero leftover `.tmp` files in directory
        let entries: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(entries, vec!["config.toml".to_string()]);

        let _ = fs::remove_dir_all(&dir);
    }
}
