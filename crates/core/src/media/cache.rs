//! Disk cache of downloaded media: one file per (mxc URI, thumbnail size), bounded in size.
//! When the bound is exceeded, the least recently used files go first. A file's modification
//! time is its last use: lookups touch it.

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use matrix_sdk_base::crypto::{AttachmentDecryptor, MediaEncryptionInfo};

use super::MediaError;
use crate::api::MxcUri;
use crate::api::media::ThumbnailSize;

/// Upper bound of the media cache, in bytes.
pub const MAX_CACHE_BYTES: u64 = 500 * 1024 * 1024;

/// Longest cache file name, in bytes. Keys are hex, so a URI of about 100 bytes is the limit.
pub const MAX_KEY_LEN: usize = 200;

/// Sub-directory of the core cache directory that holds the media files.
const SUBDIR: &str = "media";
/// Sub-directory of the core cache directory for decrypted files, outside the LRU bound.
const DECRYPTED_SUBDIR: &str = "media-tmp";
/// Suffix of the cache file of an encrypted download. Plain and encrypted copies never share a
/// name.
const CIPHERTEXT_SUFFIX: &str = ".enc";
/// A decrypted file not used for this long is removed by the next sweep.
const DECRYPTED_TTL: Duration = Duration::from_secs(60 * 60);
/// Suffix of the files written before their rename. Only hex names are cache files, so a
/// `.tmp` name never clashes with a key.
const TMP_SUFFIX: &str = ".tmp";
/// A temporary file older than this is left over from a crash and is removed by eviction.
const STALE_TMP: Duration = Duration::from_secs(60 * 60);

/// The media directory under the core cache directory.
pub fn dir(cache_dir: &Path) -> PathBuf {
    cache_dir.join(SUBDIR)
}

/// The directory of decrypted files, under the core cache directory.
pub fn decrypted_dir(cache_dir: &Path) -> PathBuf {
    cache_dir.join(DECRYPTED_SUBDIR)
}

/// Cache key of the ciphertext of an encrypted download, from the plain key of its request.
pub fn ciphertext_key(key: &str) -> String {
    format!("{key}{CIPHERTEXT_SUFFIX}")
}

/// File name of one cached download: the lowercase hex of the URI, a NUL byte and the
/// thumbnail size. Collision-free, unlike a hash of attacker-chosen input. Fails when the name
/// would exceed [`MAX_KEY_LEN`]: such a download is served but not cached.
pub fn key(uri: &MxcUri, thumbnail: Option<ThumbnailSize>) -> Result<String, MediaError> {
    let size = match thumbnail {
        None => "full".to_owned(),
        Some(size) => format!(
            "thumb-{}x{}-{}",
            size.width,
            size.height,
            if size.crop { "crop" } else { "scale" }
        ),
    };
    let name = hex(format!("{uri}\0{size}").as_bytes());
    if name.len() > MAX_KEY_LEN {
        return Err(MediaError::KeyTooLong(name.len()));
    }
    Ok(name)
}

/// Lowercase hex of `bytes`.
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The cached file for `key`, if any. A hit counts as a use: the file is touched.
pub fn lookup(dir: &Path, key: &str) -> io::Result<Option<PathBuf>> {
    let path = dir.join(key);
    if !path.is_file() {
        return Ok(None);
    }
    // Best effort: a file we cannot touch still serves the read.
    if let Err(err) = touch(&path) {
        tracing::debug!(error = %err, "cannot touch cached media");
    }
    Ok(Some(path))
}

/// Writes `bytes` as the file for `key` (through a temporary file, then a rename) and returns
/// its path. A failed write leaves no temporary file behind.
pub fn store(dir: &Path, key: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    std::fs::create_dir_all(dir)?;
    let unique = NEXT.fetch_add(1, Ordering::Relaxed);
    let tmp = dir.join(format!("{key}.{}.{unique}{TMP_SUFFIX}", std::process::id()));
    if let Err(err) = write_synced(&tmp, bytes) {
        let _ = std::fs::remove_file(&tmp);
        return Err(err);
    }
    let path = dir.join(key);
    if let Err(err) = std::fs::rename(&tmp, &path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(err);
    }
    Ok(path)
}

/// Writes `bytes` to a new file at `path` and flushes it to disk.
fn write_synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = std::fs::File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Removes the least recently used files of `dir` until their total size is at most
/// `max_bytes`. `keep` (the file just stored) is never removed, so a file larger than the
/// bound survives its own pass and goes on the next one. Stale temporary files are removed. A
/// file that cannot be removed (in use on Windows) is skipped.
pub fn evict(dir: &Path, max_bytes: u64, keep: &Path) -> io::Result<()> {
    let now = SystemTime::now();
    let mut files = Vec::new();
    let mut total = 0_u64;
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let meta = entry.metadata()?;
        if !meta.is_file() {
            continue;
        }
        let path = entry.path();
        let modified = meta.modified()?;
        if entry.file_name().to_string_lossy().ends_with(TMP_SUFFIX) {
            if now
                .duration_since(modified)
                .is_ok_and(|age| age > STALE_TMP)
            {
                let _ = std::fs::remove_file(&path);
            }
            continue;
        }
        total += meta.len();
        files.push((modified, path, meta.len()));
    }
    if total <= max_bytes {
        return Ok(());
    }
    files.sort_by_key(|(used, _, _)| *used);
    for (_, path, len) in files {
        if total <= max_bytes {
            break;
        }
        if path == keep {
            continue;
        }
        match std::fs::remove_file(&path) {
            Ok(()) => total -= len,
            Err(err) => tracing::debug!(error = %err, "cannot evict cached media"),
        }
    }
    Ok(())
}

/// Decrypts the ciphertext file `cipher` with `info` into a new file under `dir` and returns
/// its path. The result is plaintext on disk: it is only for [`sweep_decrypted`] to remove, so
/// callers must not keep it. A failed decryption leaves no file behind.
pub fn decrypt(
    cipher: &Path,
    info: MediaEncryptionInfo,
    dir: &Path,
) -> Result<PathBuf, MediaError> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let mut input = std::fs::File::open(cipher)?;
    let mut reader = AttachmentDecryptor::new(&mut input, info)
        .map_err(|err| MediaError::Decrypt(err.to_string()))?;
    std::fs::create_dir_all(dir)?;
    let unique = NEXT.fetch_add(1, Ordering::Relaxed);
    let path = dir.join(format!("{}.{unique}.bin", std::process::id()));
    let copied = std::fs::File::create(&path)
        .map_err(MediaError::from)
        .and_then(|mut output| copy_decrypted(&mut reader, &mut output));
    if let Err(err) = copied {
        let _ = std::fs::remove_file(&path);
        return Err(err);
    }
    // A handed-out file counts as in use: the sweep leaves it alone for the TTL.
    if let Err(err) = touch(&path) {
        tracing::debug!(error = %err, "cannot touch decrypted media");
    }
    Ok(path)
}

/// Streams the plaintext of `reader` into `output`, in blocks. A failed read is a decryption
/// failure (wrong key, hash mismatch); a failed write is an I/O failure.
fn copy_decrypted(reader: &mut impl Read, output: &mut impl Write) -> Result<(), MediaError> {
    let mut block = vec![0_u8; 64 * 1024];
    loop {
        let read = reader
            .read(&mut block)
            .map_err(|err| MediaError::Decrypt(err.to_string()))?;
        if read == 0 {
            return Ok(());
        }
        output.write_all(&block[..read])?;
    }
}

/// Removes a cache file that cannot be used (corrupt ciphertext), so the next read downloads
/// it again. A file already gone is not an error.
pub fn discard(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// Removes the decrypted files of `dir` not used for [`DECRYPTED_TTL`]. A missing directory has
/// nothing to remove. An entry whose metadata cannot be read is skipped.
pub fn sweep_decrypted(dir: &Path) -> io::Result<()> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err),
    };
    let now = SystemTime::now();
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let Ok(modified) = meta.modified() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let expired = now
            .duration_since(modified)
            .is_ok_and(|age| age > DECRYPTED_TTL);
        if expired && let Err(err) = std::fs::remove_file(entry.path()) {
            tracing::debug!(error = %err, "cannot remove decrypted media");
        }
    }
    Ok(())
}

/// Sets the modification time of `path` to now.
fn touch(path: &Path) -> io::Result<()> {
    std::fs::OpenOptions::new()
        .write(true)
        .open(path)?
        .set_modified(SystemTime::now())
}

#[cfg(test)]
mod tests {
    use std::time::UNIX_EPOCH;

    use super::*;

    /// Writes a file of `len` bytes whose last use is `secs` after the Unix epoch.
    fn file_used_at(dir: &Path, name: &str, len: usize, secs: u64) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, vec![0_u8; len]).unwrap();
        let used = UNIX_EPOCH + Duration::from_secs(secs);
        std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(used)
            .unwrap();
        path
    }

    #[test]
    fn cache_key_is_hex_of_uri_and_size() {
        // "mxc://example.org/abc", NUL, "full", both as lowercase hex.
        assert_eq!(
            key(&MxcUri::from("mxc://example.org/abc"), None).unwrap(),
            "6d78633a2f2f6578616d706c652e6f72672f6162630066756c6c"
        );
    }

    #[test]
    fn cache_key_differs_per_thumbnail_size() {
        let uri = MxcUri::from("mxc://example.org/abc");
        let small = ThumbnailSize {
            width: 32,
            height: 32,
            crop: false,
        };
        let keys = [
            key(&uri, None).unwrap(),
            key(&uri, Some(small)).unwrap(),
            key(
                &uri,
                Some(ThumbnailSize {
                    crop: true,
                    ..small
                }),
            )
            .unwrap(),
            key(&uri, Some(ThumbnailSize { width: 64, ..small })).unwrap(),
            key(&MxcUri::from("mxc://example.org/other"), None).unwrap(),
        ];
        for (i, a) in keys.iter().enumerate() {
            for b in &keys[i + 1..] {
                assert_ne!(a, b);
            }
        }
        assert_eq!(
            key(&uri, Some(small)).unwrap(),
            key(&uri, Some(small)).unwrap()
        );
    }

    #[test]
    fn cache_key_refuses_names_over_the_limit() {
        let long = MxcUri::from(format!("mxc://example.org/{}", "a".repeat(120)));
        assert!(matches!(
            key(&long, None),
            Err(MediaError::KeyTooLong(len)) if len > MAX_KEY_LEN
        ));
    }

    #[test]
    fn evict_removes_least_recently_used() {
        let dir = tempfile::tempdir().unwrap();
        file_used_at(dir.path(), "a", 10, 1);
        file_used_at(dir.path(), "b", 10, 2);
        file_used_at(dir.path(), "c", 10, 3);
        // Using `a` makes it the most recent file.
        lookup(dir.path(), "a").unwrap().unwrap();

        evict(dir.path(), 20, &dir.path().join("none")).unwrap();

        assert!(!dir.path().join("b").exists());
        assert!(dir.path().join("a").exists());
        assert!(dir.path().join("c").exists());
    }

    #[test]
    fn evict_keeps_everything_under_bound() {
        let dir = tempfile::tempdir().unwrap();
        file_used_at(dir.path(), "a", 10, 1);
        file_used_at(dir.path(), "b", 10, 2);

        evict(dir.path(), 20, &dir.path().join("none")).unwrap();

        assert!(dir.path().join("a").exists());
        assert!(dir.path().join("b").exists());
    }

    #[test]
    fn evict_never_removes_the_kept_file() {
        let dir = tempfile::tempdir().unwrap();
        file_used_at(dir.path(), "big", 50, 1);

        evict(dir.path(), 20, &dir.path().join("big")).unwrap();

        assert!(dir.path().join("big").exists());
    }

    #[test]
    fn evict_removes_stale_tmp_files_only() {
        let dir = tempfile::tempdir().unwrap();
        let stale = dir.path().join("x.1.0.tmp");
        let fresh = dir.path().join("x.1.1.tmp");
        std::fs::write(&stale, b"old").unwrap();
        std::fs::write(&fresh, b"new").unwrap();
        std::fs::OpenOptions::new()
            .write(true)
            .open(&stale)
            .unwrap()
            .set_modified(UNIX_EPOCH + Duration::from_secs(1))
            .unwrap();

        evict(dir.path(), 1000, &dir.path().join("none")).unwrap();

        assert!(!stale.exists());
        assert!(fresh.exists());
    }

    #[test]
    fn failed_store_leaves_no_tmp() {
        let dir = tempfile::tempdir().unwrap();
        let media = dir.path().join("media");
        // A non-empty directory where the file should go: the rename fails.
        std::fs::create_dir_all(media.join("abc")).unwrap();
        std::fs::write(media.join("abc").join("inner"), b"x").unwrap();

        assert!(store(&media, "abc", b"hello").is_err());

        let leftovers: Vec<_> = std::fs::read_dir(&media)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .filter(|name| name.to_string_lossy().ends_with(TMP_SUFFIX))
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
    }

    #[test]
    fn sweep_removes_only_expired_decrypted_files() {
        let dir = tempfile::tempdir().unwrap();
        let old = file_used_at(dir.path(), "old.bin", 3, 1);
        let fresh = dir.path().join("fresh.bin");
        std::fs::write(&fresh, b"new").unwrap();

        sweep_decrypted(dir.path()).unwrap();

        assert!(!old.exists());
        assert!(fresh.exists());
        sweep_decrypted(&dir.path().join("missing")).unwrap();
    }

    #[test]
    fn lookup_misses_without_directory() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(lookup(&dir.path().join("missing"), "k").unwrap(), None);
    }

    #[test]
    fn store_then_lookup_returns_the_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let media = dir.path().join("media");

        let stored = store(&media, "abc", b"hello").unwrap();

        assert_eq!(lookup(&media, "abc").unwrap(), Some(stored.clone()));
        assert_eq!(std::fs::read(stored).unwrap(), b"hello");
    }
}
