//! Unix transport: a stream socket at `<runtime dir>/<APP_ID>-<profile>.sock`. The bind
//! is the lock: whoever binds the socket is the first instance.

use std::fs::{DirBuilder, OpenOptions};
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use directories::ProjectDirs;
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{Semaphore, mpsc, oneshot};

use super::{
    Acquired, ForwardedArgs, InstanceError, InstanceGuard, MAX_CLIENTS, endpoint_stem, forward,
    read_message,
};

/// The bound socket of the first instance.
#[derive(Debug)]
pub(super) struct Endpoint {
    path: PathBuf,
    /// Inode of the socket file we bound. Drop only removes the file while it still has
    /// this inode, so a newer instance's socket is never removed.
    ino: u64,
    listener: Option<UnixListener>,
    /// Dropping this sender stops the accept loop.
    stop: Option<oneshot::Sender<()>>,
}

impl Endpoint {
    pub(super) fn incoming(&mut self) -> mpsc::UnboundedReceiver<ForwardedArgs> {
        let (tx, rx) = mpsc::unbounded_channel();
        let Some(listener) = self.listener.take() else {
            // `tx` is dropped on return: the receiver is already closed.
            tracing::warn!("single-instance: incoming() called twice");
            return rx;
        };
        let (stop_tx, stop_rx) = oneshot::channel();
        self.stop = Some(stop_tx);
        tokio::spawn(accept_loop(listener, tx, stop_rx));
        rx
    }
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        match std::fs::metadata(&self.path) {
            Ok(meta) if meta.ino() == self.ino => {
                if let Err(err) = std::fs::remove_file(&self.path)
                    && err.kind() != io::ErrorKind::NotFound
                {
                    tracing::warn!("single-instance: cannot remove socket: {err}");
                }
            }
            // Replaced by a newer instance, or already gone: not ours to remove.
            _ => {}
        }
    }
}

pub(super) async fn acquire(
    profile: Option<&str>,
    args: &ForwardedArgs,
) -> Result<Acquired, InstanceError> {
    let path = endpoint_name(profile, &runtime_dir()?)?;
    acquire_at(&path, args).await
}

/// The acquire logic for an explicit socket path (tests use a temporary directory).
async fn acquire_at(path: &Path, args: &ForwardedArgs) -> Result<Acquired, InstanceError> {
    if let Some(acquired) = try_forward(path, args).await? {
        return Ok(acquired);
    }
    // Nothing answered. Check once more right before removing the file: another starter
    // may have bound since the first attempt.
    if let Some(acquired) = try_forward(path, args).await? {
        return Ok(acquired);
    }
    // Still nothing: the socket file, if any, is stale. Remove it and bind.
    // Remaining window: a starter that binds between the check above and the removal
    // loses its socket file (it stays bound, but unreachable). Closing this needs a lock
    // file or flock, which is not used (the bind is the lock).
    remove_stale(path)?;
    match UnixListener::bind(path) {
        Ok(listener) => first_instance(path, listener),
        Err(err) if err.kind() == io::ErrorKind::AddrInUse => {
            // Another starter bound between our check and our bind: forward to it.
            let stream = UnixStream::connect(path).await?;
            forward(stream, args).await?;
            Ok(Acquired::Forwarded)
        }
        Err(err) => Err(err.into()),
    }
}

/// Forwards `args` to the instance listening on `path`. `Ok(None)` when nothing answers
/// (refused or missing), which means the caller may become the first instance.
async fn try_forward(path: &Path, args: &ForwardedArgs) -> Result<Option<Acquired>, InstanceError> {
    match UnixStream::connect(path).await {
        Ok(stream) => {
            forward(stream, args).await?;
            Ok(Some(Acquired::Forwarded))
        }
        Err(err)
            if matches!(
                err.kind(),
                io::ErrorKind::ConnectionRefused | io::ErrorKind::NotFound
            ) =>
        {
            Ok(None)
        }
        Err(err) => Err(err.into()),
    }
}

fn first_instance(path: &Path, listener: UnixListener) -> Result<Acquired, InstanceError> {
    match restrict_socket(path) {
        Ok(ino) => Ok(Acquired::First(InstanceGuard {
            endpoint: Endpoint {
                path: path.to_path_buf(),
                ino,
                listener: Some(listener),
                stop: None,
            },
        })),
        Err(err) => {
            // The file is ours (just bound): remove it so the next launch does not find it.
            let _ = std::fs::remove_file(path);
            Err(err.into())
        }
    }
}

/// Sets the socket to 0600 and returns its inode. Between bind and chmod the socket has
/// the umask's mode for a moment. That window is covered by the directory: the runtime
/// dir is 0700 (XDG_RUNTIME_DIR), and the fallback dir is our own 0700 directory (see
/// `private_dir`), so no other user can reach the path during it.
fn restrict_socket(path: &Path) -> io::Result<u64> {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    Ok(std::fs::metadata(path)?.ino())
}

fn remove_stale(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

/// Accepts connections until the guard is dropped. Each client is read on its own task,
/// so a client that connects and stays silent never delays the others. At most
/// `MAX_CLIENTS` client tasks run at once: a slot is taken before each accept.
async fn accept_loop(
    listener: UnixListener,
    tx: mpsc::UnboundedSender<ForwardedArgs>,
    mut stop: oneshot::Receiver<()>,
) {
    let clients = Arc::new(Semaphore::new(MAX_CLIENTS));
    loop {
        if tx.is_closed() {
            break;
        }
        let permit = tokio::select! {
            biased;
            _ = &mut stop => break,
            permit = Arc::clone(&clients).acquire_owned() => permit,
        };
        let Ok(permit) = permit else {
            break;
        };
        let accepted = tokio::select! {
            biased;
            _ = &mut stop => break,
            res = listener.accept() => res,
        };
        match accepted {
            Ok((stream, _)) => {
                let tx = tx.clone();
                tokio::spawn(async move {
                    let _permit = permit;
                    if let Some(args) = read_message(stream).await {
                        let _ = tx.send(args);
                    }
                });
            }
            Err(err) => {
                tracing::warn!("single-instance: accept failed, no longer listening: {err}");
                break;
            }
        }
    }
}

/// `$XDG_RUNTIME_DIR/<app>` when available. Otherwise (macOS, Windows) a private
/// `instance` subdirectory of the app cache dir.
fn runtime_dir() -> Result<PathBuf, InstanceError> {
    let dirs = ProjectDirs::from(brand::ORG_QUALIFIER, brand::ORG_NAME, brand::APP_NAME)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no home directory"))?;
    if let Some(dir) = dirs.runtime_dir() {
        // XDG_RUNTIME_DIR is 0700 and owned by the user, by specification.
        std::fs::create_dir_all(dir)?;
        return Ok(dir.to_path_buf());
    }
    // The cache dir is shared with the app's other files (default permissions), so only
    // our own subdirectory is created and checked.
    let base = dirs.cache_dir();
    std::fs::create_dir_all(base)?;
    let dir = base.join("instance");
    private_dir(&dir)?;
    Ok(dir)
}

/// Creates `dir` with mode 0700, or checks that an existing `dir` is a real directory
/// owned by this user and not accessible to group or others.
fn private_dir(dir: &Path) -> Result<(), InstanceError> {
    match DirBuilder::new().mode(0o700).create(dir) {
        Ok(()) => {}
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
        Err(err) => return Err(err.into()),
    }
    let meta = std::fs::symlink_metadata(dir)?;
    let owned = owned_by_us(dir).unwrap_or(false);
    if !meta.is_dir() || meta.mode() & 0o077 != 0 || !owned {
        return Err(InstanceError::UnsafeDir(dir.to_path_buf()));
    }
    Ok(())
}

/// True when `dir` belongs to this user. A file created now belongs to our effective
/// uid, so the probe file's owner is compared with the directory's owner (no libc call).
fn owned_by_us(dir: &Path) -> io::Result<bool> {
    let probe = dir.join(format!(".probe-{}", std::process::id()));
    let _ = std::fs::remove_file(&probe);
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)?;
    let our_uid = file.metadata()?.uid();
    drop(file);
    std::fs::remove_file(&probe)?;
    Ok(our_uid == std::fs::metadata(dir)?.uid())
}

/// Socket path for `profile` inside `runtime_dir`. Pure, so tests never touch the real
/// runtime dir.
fn endpoint_name(profile: Option<&str>, runtime_dir: &Path) -> Result<PathBuf, InstanceError> {
    Ok(runtime_dir.join(format!("{}.sock", endpoint_stem(profile)?)))
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::os::unix::net::UnixListener as StdUnixListener;
    use std::time::Duration;

    use tokio::io::AsyncWriteExt;

    use super::*;

    type TestResult = Result<(), Box<dyn Error>>;

    const WAIT: Duration = Duration::from_secs(5);

    fn expect_first(acquired: Acquired) -> Result<InstanceGuard, Box<dyn Error>> {
        match acquired {
            Acquired::First(guard) => Ok(guard),
            Acquired::Forwarded => Err("expected the first instance".into()),
        }
    }

    #[test]
    fn endpoint_name_includes_profile_and_default() -> TestResult {
        let dir = Path::new("/run/user/1000");
        assert_eq!(
            endpoint_name(None, dir)?,
            dir.join("io.github.bygourou.lattice-default.sock")
        );
        assert_eq!(
            endpoint_name(Some("work"), dir)?,
            dir.join("io.github.bygourou.lattice-work.sock")
        );
        Ok(())
    }

    #[test]
    fn endpoint_name_rejects_bad_profile() {
        for name in ["", "a b", "../escape", "a/b", "é", "a.b"] {
            assert!(
                matches!(
                    endpoint_name(Some(name), Path::new("/run")),
                    Err(InstanceError::InvalidProfile(_))
                ),
                "profile {name:?} should be rejected"
            );
        }
    }

    #[test]
    fn endpoint_name_caps_profile_length() -> TestResult {
        let dir = Path::new("/run");
        let max = "a".repeat(32);
        assert!(endpoint_name(Some(&max), dir).is_ok());
        let too_long = "a".repeat(33);
        assert!(matches!(
            endpoint_name(Some(&too_long), dir),
            Err(InstanceError::InvalidProfile(_))
        ));
        Ok(())
    }

    #[tokio::test]
    async fn first_acquire_binds_and_second_forwards_args() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("test.sock");
        let mut guard = expect_first(acquire_at(&path, &ForwardedArgs::default()).await?)?;
        let mut rx = guard.incoming();

        let args = ForwardedArgs {
            deep_links: vec!["matrix:roomid/!a:example.org".to_owned()],
            hidden: true,
        };
        assert!(matches!(
            acquire_at(&path, &args).await?,
            Acquired::Forwarded
        ));
        assert_eq!(tokio::time::timeout(WAIT, rx.recv()).await?, Some(args));
        Ok(())
    }

    #[tokio::test]
    async fn stale_socket_file_is_replaced() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("stale.sock");
        // A socket file whose listener is gone: connect is refused.
        drop(StdUnixListener::bind(&path)?);
        assert!(path.exists());

        let _guard = expect_first(acquire_at(&path, &ForwardedArgs::default()).await?)?;
        Ok(())
    }

    #[tokio::test]
    async fn socket_has_user_only_permissions() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("perm.sock");
        let _guard = expect_first(acquire_at(&path, &ForwardedArgs::default()).await?)?;
        let mode = std::fs::metadata(&path)?.permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        Ok(())
    }

    #[tokio::test]
    async fn drop_removes_socket() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("drop.sock");
        let guard = expect_first(acquire_at(&path, &ForwardedArgs::default()).await?)?;
        assert!(path.exists());
        drop(guard);
        assert!(!path.exists());
        Ok(())
    }

    #[tokio::test]
    async fn invalid_json_line_is_ignored_and_loop_continues() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("junk.sock");
        let mut guard = expect_first(acquire_at(&path, &ForwardedArgs::default()).await?)?;
        let mut rx = guard.incoming();

        // A client that connects and sends nothing must not stop the loop.
        let _silent = UnixStream::connect(&path).await?;
        let mut junk = UnixStream::connect(&path).await?;
        junk.write_all(b"this is not json\n").await?;
        junk.shutdown().await?;
        drop(junk);

        let args = ForwardedArgs {
            deep_links: vec!["lattice:/callback?code=1".to_owned()],
            hidden: false,
        };
        assert!(matches!(
            acquire_at(&path, &args).await?,
            Acquired::Forwarded
        ));
        // The junk line produced nothing: the first message out is the valid one.
        assert_eq!(tokio::time::timeout(WAIT, rx.recv()).await?, Some(args));
        Ok(())
    }

    #[tokio::test]
    async fn unterminated_or_oversized_line_is_dropped_and_loop_continues() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("long.sock");
        let mut guard = expect_first(acquire_at(&path, &ForwardedArgs::default()).await?)?;
        let mut rx = guard.incoming();

        // No newline before the client closes.
        let mut unterminated = UnixStream::connect(&path).await?;
        unterminated.write_all(b"{\"hidden\":true}").await?;
        unterminated.shutdown().await?;
        drop(unterminated);

        // More than 64 KiB with no newline. The server reads at most 64 KiB and then
        // closes, so the write may fail part-way: that is expected and ignored.
        let mut oversized = UnixStream::connect(&path).await?;
        let _ = oversized.write_all(&vec![b'a'; 70 * 1024]).await;
        drop(oversized);

        let args = ForwardedArgs {
            deep_links: vec![],
            hidden: true,
        };
        assert!(matches!(
            acquire_at(&path, &args).await?,
            Acquired::Forwarded
        ));
        // Neither bad line produced a message: the first one out is the valid one.
        assert_eq!(tokio::time::timeout(WAIT, rx.recv()).await?, Some(args));
        Ok(())
    }

    #[tokio::test]
    async fn second_incoming_returns_closed_receiver() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("twice.sock");
        let mut guard = expect_first(acquire_at(&path, &ForwardedArgs::default()).await?)?;
        let _first = guard.incoming();
        let mut second = guard.incoming();
        assert_eq!(tokio::time::timeout(WAIT, second.recv()).await?, None);
        Ok(())
    }

    #[test]
    fn private_dir_creates_0700_and_rejects_group_or_world_access() -> TestResult {
        let parent = tempfile::tempdir()?;
        let dir = parent.path().join("instance");
        private_dir(&dir)?;
        assert_eq!(std::fs::metadata(&dir)?.permissions().mode() & 0o777, 0o700);
        private_dir(&dir)?;

        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755))?;
        assert!(matches!(
            private_dir(&dir),
            Err(InstanceError::UnsafeDir(_))
        ));
        Ok(())
    }

    #[tokio::test]
    async fn forwarded_deep_link_roundtrips_json() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("json.sock");
        let mut guard = expect_first(acquire_at(&path, &ForwardedArgs::default()).await?)?;
        let mut rx = guard.incoming();

        let args = ForwardedArgs {
            deep_links: vec![
                "matrix:roomid/!a:example.org?via=x&label=\"quoted\" é".to_owned(),
                "io.github.bygourou.lattice:/callback?code=2".to_owned(),
            ],
            hidden: true,
        };
        assert!(matches!(
            acquire_at(&path, &args).await?,
            Acquired::Forwarded
        ));
        assert_eq!(tokio::time::timeout(WAIT, rx.recv()).await?, Some(args));
        Ok(())
    }
}
