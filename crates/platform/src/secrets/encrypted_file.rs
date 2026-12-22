//! Encrypted-file secret store: the fallback when no OS keyring is usable.
//!
//! The file holds a JSON object `{key: value}` encrypted with ChaCha20-Poly1305. The
//! key is derived from a user passphrase with PBKDF2-HMAC-SHA256. Layout (binary):
//!
//! ```text
//! magic "LSEC1" (5) | salt (16) | pbkdf2 iterations, u32 BE (4) | nonce (12) | ciphertext + tag
//! ```
//!
//! The header is the AEAD associated data, so tampering with the salt, the iteration
//! count or the nonce makes decryption fail. A fresh random nonce is drawn on every
//! write. Writes go through a temporary file and a rename. Read-modify-write runs under
//! an in-process mutex and an exclusive lock on `<file>.lock`, so several processes can
//! share the file. Files over 16 MiB and iteration counts above the cap are refused
//! before any key derivation.
//!
//! On unix the file is created 0600 and its directory 0700. On Windows the mode is a
//! no-op: the files inherit the ACL of the user profile.
//!
//! Every read and write is synchronous: call the port from `spawn_blocking`.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{ChaCha20Poly1305, KeyInit, Nonce};
use core_api::ports::{PortError, SecretStore};
use pbkdf2::pbkdf2_hmac;
use sha2::Sha256;
use zeroize::Zeroizing;

#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};

/// Default PBKDF2 iteration count for new files.
pub const DEFAULT_ITERATIONS: u32 = 600_000;

/// Largest iteration count accepted from a file. Checked before any key derivation.
const MAX_ITERATIONS: u32 = 10_000_000;
/// Largest file accepted. A secrets file holds short strings.
const MAX_FILE_LEN: u64 = 16 * 1024 * 1024;

const MAGIC: &[u8; 5] = b"LSEC1";
const SALT_LEN: usize = 16;
const ITER_LEN: usize = 4;
const NONCE_LEN: usize = 12;
const KEY_LEN: usize = 32;
const TAG_LEN: usize = 16;

const SALT_AT: usize = MAGIC.len();
const ITER_AT: usize = SALT_AT + SALT_LEN;
const NONCE_AT: usize = ITER_AT + ITER_LEN;
const HEADER_LEN: usize = NONCE_AT + NONCE_LEN;

const DECRYPT_FAILED: &str = "cannot decrypt secrets file: wrong passphrase or corrupted";

/// Supplies the passphrase that protects the file.
///
/// `creating` is `true` when the file does not exist yet, so the implementation can
/// ask the user to type the passphrase twice. Returning `None` means the user did
/// not provide one: the store reports `Unavailable`.
pub trait PassphraseProvider: Send + Sync + 'static {
    /// Returns the passphrase, or `None` when none is available.
    fn passphrase(&self, creating: bool) -> Option<Zeroizing<String>>;
}

/// A passphrase that never changes: for the live-QA harness (`app`, feature `drive`), whose
/// secrets files are throwaway. Never use it for a real account.
#[derive(Debug, Clone, Copy)]
pub struct FixedPassphrase(pub &'static str);

impl PassphraseProvider for FixedPassphrase {
    fn passphrase(&self, _creating: bool) -> Option<Zeroizing<String>> {
        Some(Zeroizing::new(self.0.to_owned()))
    }
}

/// [`SecretStore`] backed by an encrypted file protected by a passphrase.
pub struct EncryptedFileSecrets {
    path: PathBuf,
    passphrase: Arc<dyn PassphraseProvider>,
    iterations: u32,
    state: Mutex<State>,
}

/// Mutable state, guarded by one mutex so each read-modify-write is atomic.
#[derive(Default)]
struct State {
    /// Key of the last file opened or written, reused while its salt and iteration
    /// count stay the same.
    key: Option<CachedKey>,
}

struct CachedKey {
    salt: [u8; SALT_LEN],
    iterations: u32,
    key: Zeroizing<[u8; KEY_LEN]>,
}

/// Decrypted contents of the file.
struct Vault {
    salt: [u8; SALT_LEN],
    iterations: u32,
    key: Zeroizing<[u8; KEY_LEN]>,
    secrets: BTreeMap<String, String>,
}

/// Header fields and body of an encrypted file.
struct Parsed<'a> {
    salt: [u8; SALT_LEN],
    iterations: u32,
    nonce: [u8; NONCE_LEN],
    header: &'a [u8],
    ciphertext: &'a [u8],
}

impl EncryptedFileSecrets {
    /// Creates a store at `path` using [`DEFAULT_ITERATIONS`]. Nothing is read or
    /// written until the first call.
    pub fn new(path: PathBuf, passphrase: Arc<dyn PassphraseProvider>) -> Self {
        Self::with_iterations(path, passphrase, DEFAULT_ITERATIONS)
    }

    /// Creates a store with an explicit PBKDF2 iteration count for new files. Meant for
    /// tests: the count is stored in the file, so existing files keep theirs. The count
    /// is clamped to `1..=10_000_000`.
    pub fn with_iterations(
        path: PathBuf,
        passphrase: Arc<dyn PassphraseProvider>,
        iterations: u32,
    ) -> Self {
        Self {
            path,
            passphrase,
            iterations: iterations.clamp(1, MAX_ITERATIONS),
            state: Mutex::new(State::default()),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes the exclusive lock on `<file>.lock`. The lock is held by the returned
    /// handle until it is dropped, and serialises writers across processes.
    fn file_lock(&self) -> Result<File, PortError> {
        ensure_dir(parent_dir(&self.path))?;
        let mut name = self.path.as_os_str().to_owned();
        name.push(".lock");
        let mut options = private_options();
        options.write(true).create(true);
        let file = options
            .open(PathBuf::from(name))
            .map_err(|err| io_failed("cannot open secrets lock file", err))?;
        file.lock()
            .map_err(|err| io_failed("cannot lock secrets file", err))?;
        Ok(file)
    }

    /// Returns the key for `salt`, from the cache when possible. Not cached here: the
    /// caller caches it once the file has been opened or written successfully.
    fn unlock(
        &self,
        state: &State,
        salt: &[u8; SALT_LEN],
        iterations: u32,
        creating: bool,
    ) -> Result<Zeroizing<[u8; KEY_LEN]>, PortError> {
        if let Some(cached) = state
            .key
            .as_ref()
            .filter(|cached| cached.salt == *salt && cached.iterations == iterations)
        {
            return Ok(Zeroizing::new(*cached.key));
        }
        let passphrase = self
            .passphrase
            .passphrase(creating)
            .ok_or_else(|| PortError::Unavailable("passphrase required".into()))?;
        Ok(derive_key(passphrase.as_bytes(), salt, iterations))
    }

    /// Decrypts an existing file. Caches the key on success.
    fn open(&self, state: &mut State, bytes: &[u8]) -> Result<Vault, PortError> {
        let parsed = parse(bytes)?;
        let key = self.unlock(state, &parsed.salt, parsed.iterations, false)?;
        let plaintext = decrypt(&key, &parsed)?;
        let secrets: BTreeMap<String, String> =
            serde_json::from_slice(&plaintext).map_err(|_| corrupted())?;
        let vault = Vault {
            salt: parsed.salt,
            iterations: parsed.iterations,
            key,
            secrets,
        };
        remember(state, &vault);
        Ok(vault)
    }

    /// Starts an empty vault for a file that does not exist yet.
    fn create(&self, state: &State) -> Result<Vault, PortError> {
        let salt: [u8; SALT_LEN] = random()?;
        let key = self.unlock(state, &salt, self.iterations, true)?;
        Ok(Vault {
            salt,
            iterations: self.iterations,
            key,
            secrets: BTreeMap::new(),
        })
    }

    /// Encrypts the vault under a fresh nonce and replaces the file atomically.
    fn save(&self, state: &mut State, vault: &Vault) -> Result<(), PortError> {
        let nonce: [u8; NONCE_LEN] = random()?;
        let header = encode_header(&vault.salt, vault.iterations, &nonce);
        let plaintext = Zeroizing::new(
            serde_json::to_vec(&vault.secrets)
                .map_err(|err| PortError::Failed(format!("cannot serialise secrets: {err}")))?,
        );
        let ciphertext = encrypt(&vault.key, &nonce, &header, &plaintext)?;
        let mut contents = header;
        contents.extend_from_slice(&ciphertext);
        write_atomic(&self.path, &contents)?;
        remember(state, vault);
        Ok(())
    }
}

impl std::fmt::Debug for EncryptedFileSecrets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EncryptedFileSecrets")
            .field("path", &self.path)
            .field("iterations", &self.iterations)
            .finish_non_exhaustive()
    }
}

impl SecretStore for EncryptedFileSecrets {
    fn get(&self, key: &str) -> Result<Option<String>, PortError> {
        let mut state = self.lock();
        let Some(bytes) = read_optional(&self.path)? else {
            return Ok(None);
        };
        let vault = self.open(&mut state, &bytes)?;
        Ok(vault.secrets.get(key).cloned())
    }

    fn set(&self, key: &str, value: &str) -> Result<(), PortError> {
        let mut state = self.lock();
        let _file_lock = self.file_lock()?;
        let mut vault = match read_optional(&self.path)? {
            Some(bytes) => self.open(&mut state, &bytes)?,
            None => self.create(&state)?,
        };
        vault.secrets.insert(key.to_owned(), value.to_owned());
        self.save(&mut state, &vault)
    }

    fn delete(&self, key: &str) -> Result<(), PortError> {
        let mut state = self.lock();
        let _file_lock = self.file_lock()?;
        let Some(bytes) = read_optional(&self.path)? else {
            return Ok(());
        };
        let mut vault = self.open(&mut state, &bytes)?;
        if vault.secrets.remove(key).is_none() {
            return Ok(());
        }
        self.save(&mut state, &vault)
    }
}

fn corrupted() -> PortError {
    PortError::Failed(DECRYPT_FAILED.into())
}

fn io_failed(context: &str, err: io::Error) -> PortError {
    PortError::Failed(format!("{context}: {err}"))
}

fn random<const N: usize>() -> Result<[u8; N], PortError> {
    let mut buf = [0u8; N];
    getrandom::fill(&mut buf)
        .map_err(|err| PortError::Failed(format!("no secure random source: {err}")))?;
    Ok(buf)
}

/// Options for files holding secrets: created 0600 on unix.
fn private_options() -> OpenOptions {
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    options.mode(0o600);
    options
}

fn parent_dir(path: &Path) -> &Path {
    match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir,
        _ => Path::new("."),
    }
}

/// Creates `dir` (and missing parents) with mode 0700 on unix. An existing directory is
/// left alone.
fn ensure_dir(dir: &Path) -> Result<(), PortError> {
    if dir.is_dir() {
        return Ok(());
    }
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    builder.mode(0o700);
    builder
        .create(dir)
        .map_err(|err| io_failed("cannot create secrets directory", err))
}

fn derive_key(passphrase: &[u8], salt: &[u8], iterations: u32) -> Zeroizing<[u8; KEY_LEN]> {
    let mut key = Zeroizing::new([0u8; KEY_LEN]);
    pbkdf2_hmac::<Sha256>(passphrase, salt, iterations, &mut key[..]);
    key
}

fn remember(state: &mut State, vault: &Vault) {
    state.key = Some(CachedKey {
        salt: vault.salt,
        iterations: vault.iterations,
        key: Zeroizing::new(*vault.key),
    });
}

fn encode_header(salt: &[u8; SALT_LEN], iterations: u32, nonce: &[u8; NONCE_LEN]) -> Vec<u8> {
    let mut header = Vec::with_capacity(HEADER_LEN);
    header.extend_from_slice(MAGIC);
    header.extend_from_slice(salt);
    header.extend_from_slice(&iterations.to_be_bytes());
    header.extend_from_slice(nonce);
    header
}

/// Splits a file into header fields and body. Every check runs before any key
/// derivation: length, magic, and the iteration range.
fn parse(bytes: &[u8]) -> Result<Parsed<'_>, PortError> {
    if bytes.len() < HEADER_LEN + TAG_LEN || !bytes.starts_with(MAGIC) {
        return Err(corrupted());
    }
    let (header, ciphertext) = bytes.split_at(HEADER_LEN);
    let salt = header[SALT_AT..ITER_AT]
        .try_into()
        .map_err(|_| corrupted())?;
    let iter_bytes: [u8; ITER_LEN] = header[ITER_AT..NONCE_AT]
        .try_into()
        .map_err(|_| corrupted())?;
    let iterations = u32::from_be_bytes(iter_bytes);
    if iterations == 0 || iterations > MAX_ITERATIONS {
        return Err(corrupted());
    }
    let nonce = header[NONCE_AT..HEADER_LEN]
        .try_into()
        .map_err(|_| corrupted())?;
    Ok(Parsed {
        salt,
        iterations,
        nonce,
        header,
        ciphertext,
    })
}

fn encrypt(
    key: &[u8; KEY_LEN],
    nonce: &[u8; NONCE_LEN],
    header: &[u8],
    plaintext: &[u8],
) -> Result<Vec<u8>, PortError> {
    let cipher = ChaCha20Poly1305::new(key.into());
    cipher
        .encrypt(
            &Nonce::from(*nonce),
            Payload {
                msg: plaintext,
                aad: header,
            },
        )
        .map_err(|err| PortError::Failed(format!("cannot encrypt secrets: {err}")))
}

fn decrypt(key: &[u8; KEY_LEN], parsed: &Parsed<'_>) -> Result<Zeroizing<Vec<u8>>, PortError> {
    let cipher = ChaCha20Poly1305::new(key.into());
    cipher
        .decrypt(
            &Nonce::from(parsed.nonce),
            Payload {
                msg: parsed.ciphertext,
                aad: parsed.header,
            },
        )
        .map(Zeroizing::new)
        .map_err(|_| corrupted())
}

/// Reads the file; `None` when it does not exist. Files over [`MAX_FILE_LEN`] are
/// refused before reading.
fn read_optional(path: &Path) -> Result<Option<Vec<u8>>, PortError> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(io_failed("cannot read secrets file", err)),
    };
    let len = file
        .metadata()
        .map_err(|err| io_failed("cannot read secrets file", err))?
        .len();
    if len > MAX_FILE_LEN {
        return Err(corrupted());
    }
    let mut bytes = Vec::new();
    file.take(MAX_FILE_LEN + 1)
        .read_to_end(&mut bytes)
        .map_err(|err| io_failed("cannot read secrets file", err))?;
    if bytes.len() as u64 > MAX_FILE_LEN {
        return Err(corrupted());
    }
    Ok(Some(bytes))
}

/// Writes `contents` to a temporary file next to `path`, then renames it over `path`.
/// The temporary file is removed if anything fails after it was created.
fn write_atomic(path: &Path, contents: &[u8]) -> Result<(), PortError> {
    let dir = parent_dir(path);
    ensure_dir(dir)?;
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "secrets".to_owned());
    let suffix = u64::from_le_bytes(random()?);
    let tmp = dir.join(format!(".{name}.{suffix:016x}.tmp"));

    // Nothing is removed if this fails: `create_new` did not create the path.
    let file = create_temp(&tmp)?;
    let result = write_and_sync(file, contents).and_then(|()| {
        fs::rename(&tmp, path).map_err(|err| io_failed("cannot replace secrets file", err))
    });
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

fn create_temp(tmp: &Path) -> Result<File, PortError> {
    let mut options = private_options();
    options.write(true).create_new(true);
    options
        .open(tmp)
        .map_err(|err| io_failed("cannot create secrets temp file", err))
}

fn write_and_sync(mut file: File, contents: &[u8]) -> Result<(), PortError> {
    file.write_all(contents)
        .map_err(|err| io_failed("cannot write secrets temp file", err))?;
    file.sync_all()
        .map_err(|err| io_failed("cannot sync secrets temp file", err))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    use super::*;

    type TestResult = Result<(), Box<dyn Error>>;

    const ITERATIONS: u32 = 1_000;

    /// Fixed passphrase.
    #[derive(Clone)]
    struct StaticPassphrase(String);

    impl PassphraseProvider for StaticPassphrase {
        fn passphrase(&self, _creating: bool) -> Option<Zeroizing<String>> {
            Some(Zeroizing::new(self.0.clone()))
        }
    }

    /// Passphrase provider that counts its calls.
    struct CountingPassphrase {
        passphrase: Option<String>,
        calls: AtomicUsize,
    }

    impl CountingPassphrase {
        fn new(passphrase: Option<&str>) -> Arc<Self> {
            Arc::new(Self {
                passphrase: passphrase.map(str::to_owned),
                calls: AtomicUsize::new(0),
            })
        }
    }

    impl PassphraseProvider for CountingPassphrase {
        fn passphrase(&self, _creating: bool) -> Option<Zeroizing<String>> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.passphrase.clone().map(Zeroizing::new)
        }
    }

    fn store(path: &Path, passphrase: &str) -> EncryptedFileSecrets {
        EncryptedFileSecrets::with_iterations(
            path.to_path_buf(),
            Arc::new(StaticPassphrase(passphrase.to_owned())),
            ITERATIONS,
        )
    }

    fn counted(
        path: &Path,
        passphrase: Option<&str>,
    ) -> (EncryptedFileSecrets, Arc<CountingPassphrase>) {
        let provider = CountingPassphrase::new(passphrase);
        let secrets =
            EncryptedFileSecrets::with_iterations(path.to_path_buf(), provider.clone(), ITERATIONS);
        (secrets, provider)
    }

    /// Writes a real file holding `key = value` and returns its bytes.
    fn sample(path: &Path) -> Result<Vec<u8>, Box<dyn Error>> {
        store(path, "pass").set("key", "value")?;
        Ok(fs::read(path)?)
    }

    fn file_error() -> PortError {
        PortError::Failed(DECRYPT_FAILED.into())
    }

    #[test]
    fn roundtrip_set_get_delete() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("nested").join("secrets.bin");
        let secrets = store(&path, "correct horse");

        secrets.set("alice/token", "one")?;
        secrets.set("bob/token", "two")?;
        assert_eq!(secrets.get("alice/token")?.as_deref(), Some("one"));
        assert_eq!(secrets.get("bob/token")?.as_deref(), Some("two"));
        assert_eq!(secrets.get("carol/token")?, None);

        secrets.set("alice/token", "updated")?;
        assert_eq!(secrets.get("alice/token")?.as_deref(), Some("updated"));

        secrets.delete("alice/token")?;
        assert_eq!(secrets.get("alice/token")?, None);
        assert_eq!(secrets.get("bob/token")?.as_deref(), Some("two"));
        secrets.delete("alice/token")?;
        secrets.delete("never/existed")?;
        Ok(())
    }

    #[test]
    fn get_missing_file_does_not_ask_passphrase() -> TestResult {
        let dir = tempfile::tempdir()?;
        let provider = CountingPassphrase::new(Some("pass"));
        let secrets = EncryptedFileSecrets::with_iterations(
            dir.path().join("secrets.bin"),
            provider.clone(),
            ITERATIONS,
        );
        assert_eq!(secrets.get("key")?, None);
        secrets.delete("key")?;
        assert_eq!(provider.calls.load(Ordering::SeqCst), 0);
        Ok(())
    }

    #[test]
    fn wrong_passphrase_fails_and_keeps_file() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("secrets.bin");
        store(&path, "right").set("key", "value")?;
        let before = fs::read(&path)?;

        let wrong = store(&path, "wrong");
        assert_eq!(wrong.get("key"), Err(file_error()));
        assert_eq!(wrong.set("other", "x"), Err(file_error()));
        assert_eq!(wrong.delete("key"), Err(file_error()));
        assert_eq!(fs::read(&path)?, before);

        assert_eq!(store(&path, "right").get("key")?.as_deref(), Some("value"));
        Ok(())
    }

    #[test]
    fn tampered_ciphertext_fails() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("secrets.bin");
        store(&path, "pass").set("key", "value")?;

        let mut bytes = fs::read(&path)?;
        let last = bytes.len() - 1;
        bytes[last] ^= 0x01;
        fs::write(&path, &bytes)?;
        assert_eq!(store(&path, "pass").get("key"), Err(file_error()));

        let mut bytes = fs::read(&path)?;
        bytes[last] ^= 0x01;
        bytes[HEADER_LEN] ^= 0x80;
        fs::write(&path, &bytes)?;
        assert_eq!(store(&path, "pass").get("key"), Err(file_error()));
        Ok(())
    }

    #[test]
    fn tampered_header_fails() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("secrets.bin");
        let original = sample(&path)?;

        let mut salt_flipped = original.clone();
        salt_flipped[SALT_AT] ^= 0x01;
        fs::write(&path, &salt_flipped)?;
        assert_eq!(store(&path, "pass").get("key"), Err(file_error()));

        let mut iterations_flipped = original.clone();
        iterations_flipped[ITER_AT + ITER_LEN - 1] ^= 0x01;
        fs::write(&path, &iterations_flipped)?;
        assert_eq!(store(&path, "pass").get("key"), Err(file_error()));

        let mut magic_flipped = original.clone();
        magic_flipped[0] ^= 0x01;
        fs::write(&path, &magic_flipped)?;
        assert_eq!(store(&path, "pass").get("key"), Err(file_error()));

        fs::write(&path, &original)?;
        assert_eq!(store(&path, "pass").get("key")?.as_deref(), Some("value"));
        Ok(())
    }

    #[test]
    fn nonce_flip_fails() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("secrets.bin");
        let original = sample(&path)?;

        let mut flipped = original.clone();
        flipped[NONCE_AT] ^= 0x01;
        fs::write(&path, &flipped)?;
        assert_eq!(store(&path, "pass").get("key"), Err(file_error()));

        fs::write(&path, &original)?;
        assert_eq!(store(&path, "pass").get("key")?.as_deref(), Some("value"));
        Ok(())
    }

    #[test]
    fn truncated_and_garbage_files_fail_without_kdf() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("secrets.bin");
        let original = sample(&path)?;

        let mut cases: Vec<Vec<u8>> = vec![
            Vec::new(),
            original[..HEADER_LEN - 1].to_vec(),
            original[..HEADER_LEN].to_vec(),
        ];
        cases.extend((1..TAG_LEN).map(|n| original[..HEADER_LEN + n].to_vec()));
        cases.push(vec![0xAB; 200]);
        cases.push(vec![0u8; 100]);

        for case in cases {
            let len = case.len();
            fs::write(&path, &case)?;
            let (secrets, provider) = counted(&path, Some("pass"));
            assert_eq!(secrets.get("key"), Err(file_error()), "length {len}");
            assert_eq!(provider.calls.load(Ordering::SeqCst), 0, "length {len}");
        }
        Ok(())
    }

    #[test]
    fn iterations_out_of_range_fail_before_kdf() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("secrets.bin");
        for iterations in [0, MAX_ITERATIONS + 1, u32::MAX] {
            let mut forged = encode_header(&[7; SALT_LEN], iterations, &[9; NONCE_LEN]);
            forged.extend_from_slice(&[0u8; 48]);
            fs::write(&path, &forged)?;

            let (secrets, provider) = counted(&path, Some("pass"));
            let started = Instant::now();
            assert_eq!(secrets.get("key"), Err(file_error()));
            assert_eq!(secrets.set("key", "value"), Err(file_error()));
            assert!(started.elapsed() < Duration::from_secs(1));
            assert_eq!(provider.calls.load(Ordering::SeqCst), 0);
            assert_eq!(fs::read(&path)?, forged);
        }
        Ok(())
    }

    #[test]
    fn oversized_file_is_refused() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("secrets.bin");
        fs::File::create(&path)?.set_len(MAX_FILE_LEN + 1)?;

        let (secrets, provider) = counted(&path, Some("pass"));
        assert_eq!(secrets.get("key"), Err(file_error()));
        assert_eq!(provider.calls.load(Ordering::SeqCst), 0);
        Ok(())
    }

    #[test]
    fn rewritten_file_with_other_passphrase_fails() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("secrets.bin");
        store(&path, "one").set("key", "value")?;

        let cached = store(&path, "one");
        assert_eq!(cached.get("key")?.as_deref(), Some("value"));

        fs::remove_file(&path)?;
        store(&path, "two").set("key", "other")?;
        assert_eq!(cached.get("key"), Err(file_error()));
        assert_eq!(store(&path, "two").get("key")?.as_deref(), Some("other"));
        Ok(())
    }

    #[test]
    fn no_temp_file_left_after_failed_rename() -> TestResult {
        let dir = tempfile::tempdir()?;
        let target = dir.path().join("secrets.bin");
        // Renaming a file onto a directory fails.
        fs::create_dir(&target)?;

        assert!(write_atomic(&target, b"contents").is_err());
        let leftovers: Vec<_> = fs::read_dir(dir.path())?
            .filter_map(Result::ok)
            .map(|entry| entry.file_name())
            .filter(|name| name.to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
        Ok(())
    }

    #[test]
    fn two_instances_same_file_see_each_other_after_reopen() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("secrets.bin");
        let first = store(&path, "pass");
        let second = store(&path, "pass");

        first.set("from-first", "1")?;
        assert_eq!(second.get("from-first")?.as_deref(), Some("1"));
        second.set("from-second", "2")?;
        assert_eq!(first.get("from-second")?.as_deref(), Some("2"));

        drop(first);
        drop(second);
        let reopened = store(&path, "pass");
        assert_eq!(reopened.get("from-first")?.as_deref(), Some("1"));
        assert_eq!(reopened.get("from-second")?.as_deref(), Some("2"));
        Ok(())
    }

    #[test]
    fn lock_file_prevents_lost_updates_between_instances() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("secrets.bin");

        // Separate instances have separate in-process mutexes: only the file lock
        // keeps their read-modify-write cycles apart.
        let handles: Vec<_> = (0..2)
            .map(|i| {
                let secrets = store(&path, "pass");
                std::thread::spawn(move || -> Result<(), String> {
                    for j in 0..10 {
                        secrets
                            .set(&format!("instance-{i}/key-{j}"), "v")
                            .map_err(|err| err.to_string())?;
                    }
                    Ok(())
                })
            })
            .collect();
        for handle in handles {
            handle.join().map_err(|_| "thread panicked")??;
        }

        assert!(dir.path().join("secrets.bin.lock").exists());
        let reopened = store(&path, "pass");
        for i in 0..2 {
            for j in 0..10 {
                assert_eq!(
                    reopened.get(&format!("instance-{i}/key-{j}"))?.as_deref(),
                    Some("v")
                );
            }
        }
        Ok(())
    }

    #[test]
    fn provider_none_is_unavailable() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("secrets.bin");
        let unavailable = PortError::Unavailable("passphrase required".into());

        let none = EncryptedFileSecrets::with_iterations(
            path.clone(),
            CountingPassphrase::new(None),
            ITERATIONS,
        );
        assert_eq!(none.set("key", "value"), Err(unavailable.clone()));
        assert!(!path.exists());

        store(&path, "pass").set("key", "value")?;
        assert_eq!(none.get("key"), Err(unavailable.clone()));
        assert_eq!(none.delete("key"), Err(unavailable));
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn file_is_user_only_on_unix() -> TestResult {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir()?;
        let nested = dir.path().join("nested");
        let path = nested.join("secrets.bin");
        store(&path, "pass").set("key", "value")?;

        let mode = |p: &Path| -> Result<u32, Box<dyn Error>> {
            Ok(fs::metadata(p)?.permissions().mode() & 0o777)
        };
        assert_eq!(mode(&path)?, 0o600);
        assert_eq!(mode(&nested.join("secrets.bin.lock"))?, 0o600);
        assert_eq!(mode(&nested)?, 0o700);
        Ok(())
    }

    #[test]
    fn concurrent_sets_keep_all_keys() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("secrets.bin");
        let secrets = Arc::new(store(&path, "pass"));

        let handles: Vec<_> = (0..8)
            .map(|i| {
                let secrets = Arc::clone(&secrets);
                std::thread::spawn(move || {
                    for j in 0..5 {
                        secrets
                            .set(&format!("thread-{i}/key-{j}"), &format!("{i}-{j}"))
                            .map_err(|err| err.to_string())?;
                    }
                    Ok::<(), String>(())
                })
            })
            .collect();
        for handle in handles {
            handle.join().map_err(|_| "thread panicked")??;
        }

        let reopened = store(&path, "pass");
        for i in 0..8 {
            for j in 0..5 {
                assert_eq!(
                    reopened.get(&format!("thread-{i}/key-{j}"))?,
                    Some(format!("{i}-{j}"))
                );
            }
        }
        Ok(())
    }
}
