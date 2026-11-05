//! Single instance. The first launch owns a local endpoint (a Unix socket or a named
//! pipe). A second launch hands its arguments (deep links, `--hidden`) to the first one
//! as one JSON line, then exits. The first instance reads them as a stream.
//!
//! This module holds the shared types and the pure logic (endpoint stem, message
//! framing). Each OS file only provides its transport.

use std::io;
use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(unix)]
use unix as imp;
#[cfg(windows)]
use windows as imp;

/// Longest message accepted from a client, up to the first newline.
const MAX_MESSAGE_BYTES: u64 = 64 * 1024;
/// Time allowed to read a message, and to deliver one to a running instance.
const IO_TIMEOUT: Duration = Duration::from_secs(5);
/// Client connections served at the same time. Further clients wait in the backlog.
const MAX_CLIENTS: usize = 8;
/// Longest accepted profile name, in bytes (ASCII only, so also in characters).
const MAX_PROFILE_LEN: usize = 32;

/// What a launch asks the running instance to do.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForwardedArgs {
    /// Deep links passed on the command line.
    pub deep_links: Vec<String>,
    /// `--hidden` was passed.
    pub hidden: bool,
}

/// Result of [`acquire`].
#[derive(Debug)]
pub enum Acquired {
    /// This launch is the first instance. Keep the guard alive for as long as the app runs.
    First(InstanceGuard),
    /// Another instance is running; the arguments were handed to it. Exit.
    Forwarded,
}

/// Owns the endpoint of the first instance. Dropping it stops the accept loop and
/// removes the socket file (Unix).
#[derive(Debug)]
pub struct InstanceGuard {
    endpoint: imp::Endpoint,
}

impl InstanceGuard {
    /// Starts accepting launches and returns the stream of forwarded arguments. Call it
    /// once: the accept loop is spawned on the current Tokio runtime. A second call
    /// returns a stream that is already closed.
    pub fn incoming(&mut self) -> mpsc::UnboundedReceiver<ForwardedArgs> {
        self.endpoint.incoming()
    }
}

/// Errors from the single-instance check.
#[derive(Debug, thiserror::Error)]
pub enum InstanceError {
    #[error("single-instance I/O: {0}")]
    Io(#[from] io::Error),
    #[error("invalid profile name {0:?}: use 1 to 32 letters, digits, '-' or '_'")]
    InvalidProfile(String),
    /// The private socket directory exists but is not private to this user.
    #[error("socket directory {} is not private to this user (owner or mode)", .0.display())]
    UnsafeDir(PathBuf),
}

/// Makes this launch the first instance, or hands `args` to the running one.
pub async fn acquire(
    profile: Option<&str>,
    args: &ForwardedArgs,
) -> Result<Acquired, InstanceError> {
    imp::acquire(profile, args).await
}

/// `<APP_ID>-<profile>`, or `<APP_ID>-default` without a profile. The OS files add
/// their prefix and suffix. Profile names use the same rule as `paths::for_profile`.
fn endpoint_stem(profile: Option<&str>) -> Result<String, InstanceError> {
    let name = profile.unwrap_or("default");
    let valid = !name.is_empty()
        && name.len() <= MAX_PROFILE_LEN
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if !valid {
        return Err(InstanceError::InvalidProfile(name.to_owned()));
    }
    Ok(format!("{}-{name}", brand::APP_ID))
}

/// Writes `args` as one newline-terminated JSON line to a running instance, then closes
/// the stream. Gives up after [`IO_TIMEOUT`] so a hung instance cannot hang the launch.
async fn forward<S: AsyncWrite + Unpin>(
    stream: S,
    args: &ForwardedArgs,
) -> Result<(), InstanceError> {
    tokio::time::timeout(IO_TIMEOUT, send(stream, args))
        .await
        .map_err(|_| {
            io::Error::new(
                io::ErrorKind::TimedOut,
                "the running instance did not accept the arguments",
            )
        })?
}

async fn send<S: AsyncWrite + Unpin>(
    mut stream: S,
    args: &ForwardedArgs,
) -> Result<(), InstanceError> {
    let mut line = serde_json::to_vec(args).map_err(io::Error::other)?;
    line.push(b'\n');
    stream.write_all(&line).await?;
    stream.flush().await?;
    stream.shutdown().await?;
    Ok(())
}

/// Reads one line of at most [`MAX_MESSAGE_BYTES`] and parses it. A client that sends
/// nothing in time, sends too much, or sends invalid JSON is logged and ignored.
async fn read_message<R: AsyncRead + Unpin>(reader: R) -> Option<ForwardedArgs> {
    let mut reader = BufReader::new(reader.take(MAX_MESSAGE_BYTES));
    let mut line = Vec::new();
    match tokio::time::timeout(IO_TIMEOUT, reader.read_until(b'\n', &mut line)).await {
        Err(_elapsed) => {
            tracing::warn!("single-instance: client sent nothing within 5 s, dropped");
            None
        }
        Ok(Err(err)) => {
            tracing::warn!("single-instance: read failed: {err}");
            None
        }
        Ok(Ok(0)) => None,
        Ok(Ok(_)) if line.last() != Some(&b'\n') => {
            tracing::warn!("single-instance: message without newline within 64 KiB, dropped");
            None
        }
        Ok(Ok(_)) => match serde_json::from_slice::<ForwardedArgs>(&line) {
            Ok(args) => Some(args),
            Err(err) => {
                tracing::warn!("single-instance: invalid message ignored: {err}");
                None
            }
        },
    }
}
