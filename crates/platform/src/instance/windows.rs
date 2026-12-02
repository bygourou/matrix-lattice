//! Windows transport: the named pipe `\\.\pipe\<APP_ID>-<profile>`. The first server
//! instance is created with `first_pipe_instance(true)`, which is the lock.
//!
//! Not compiled or run on Linux. A Windows clippy of the crate needs the Windows SDK for its C
//! dependencies (aws-lc-sys), so only a Windows runner checks this file.

use std::io;
use std::sync::Arc;
use std::time::Duration;

use tokio::net::windows::named_pipe::{
    ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions,
};
use tokio::sync::{Semaphore, mpsc, oneshot};

use super::{
    Acquired, ForwardedArgs, InstanceError, InstanceGuard, MAX_CLIENTS, endpoint_stem, forward,
    read_message,
};

/// `ERROR_PIPE_BUSY`: the pipe exists but every server instance is busy.
const ERROR_PIPE_BUSY: i32 = 231;
/// Retries of a client open that hits `ERROR_PIPE_BUSY`, 50 ms apart.
const PIPE_BUSY_RETRIES: u32 = 5;

/// The first server instance of the pipe, handed to the accept loop by [`Endpoint::incoming`].
#[derive(Debug)]
pub(super) struct Endpoint {
    name: String,
    first: Option<NamedPipeServer>,
    /// Dropping this sender stops the accept loop.
    stop: Option<oneshot::Sender<()>>,
}

impl Endpoint {
    pub(super) fn incoming(&mut self) -> mpsc::UnboundedReceiver<ForwardedArgs> {
        let (tx, rx) = mpsc::unbounded_channel();
        let Some(first) = self.first.take() else {
            // `tx` is dropped on return: the receiver is already closed.
            tracing::warn!("single-instance: incoming() called twice");
            return rx;
        };
        let (stop_tx, stop_rx) = oneshot::channel();
        self.stop = Some(stop_tx);
        tokio::spawn(accept_loop(self.name.clone(), first, tx, stop_rx));
        rx
    }
}

pub(super) async fn acquire(
    profile: Option<&str>,
    args: &ForwardedArgs,
) -> Result<Acquired, InstanceError> {
    let name = pipe_name(profile)?;
    if let Ok(client) = open_client(&name).await {
        forward(client, args).await?;
        return Ok(Acquired::Forwarded);
    }
    match ServerOptions::new().first_pipe_instance(true).create(&name) {
        Ok(server) => Ok(Acquired::First(InstanceGuard {
            endpoint: Endpoint {
                name,
                first: Some(server),
                stop: None,
            },
        })),
        Err(err)
            if matches!(
                err.kind(),
                io::ErrorKind::PermissionDenied | io::ErrorKind::AlreadyExists
            ) =>
        {
            // The first pipe instance already exists: another instance is running.
            let client = open_client(&name).await?;
            forward(client, args).await?;
            Ok(Acquired::Forwarded)
        }
        Err(err) => Err(err.into()),
    }
}

/// Opens the client end of the pipe. Retries briefly while every server instance is busy,
/// as the tokio named-pipe docs suggest.
async fn open_client(name: &str) -> io::Result<NamedPipeClient> {
    for _ in 0..PIPE_BUSY_RETRIES {
        match ClientOptions::new().open(name) {
            Err(err) if err.raw_os_error() == Some(ERROR_PIPE_BUSY) => {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            other => return other,
        }
    }
    ClientOptions::new().open(name)
}

/// Accepts clients until the guard is dropped. A new server instance is created before
/// each client is served, so a new launch never finds the pipe missing. Each client is
/// read on its own task, so a silent client never delays the others. At most
/// `MAX_CLIENTS` client tasks run at once: a slot is taken before each connect.
async fn accept_loop(
    name: String,
    mut server: NamedPipeServer,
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
        let connected = tokio::select! {
            biased;
            _ = &mut stop => break,
            res = server.connect() => res,
        };
        if let Err(err) = connected {
            tracing::warn!("single-instance: pipe connect failed, no longer listening: {err}");
            break;
        }
        let next = match ServerOptions::new().create(&name) {
            Ok(next) => next,
            Err(err) => {
                tracing::warn!("single-instance: cannot create pipe instance: {err}");
                break;
            }
        };
        let connected_server = std::mem::replace(&mut server, next);
        let tx = tx.clone();
        tokio::spawn(async move {
            let _permit = permit;
            if let Some(args) = read_message(connected_server).await {
                let _ = tx.send(args);
            }
        });
    }
}

/// `\\.\pipe\<APP_ID>-<profile>`.
fn pipe_name(profile: Option<&str>) -> Result<String, InstanceError> {
    Ok(format!(r"\\.\pipe\{}", endpoint_stem(profile)?))
}
