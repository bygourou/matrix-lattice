//! Log setup: daily-rotated files in the log dir, plus stderr in debug builds.

use std::path::Path;

use tracing_appender::non_blocking::WorkerGuard;
use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

/// Number of daily log files kept (older ones are deleted on rotation).
pub const MAX_LOG_FILES: usize = 7;

/// Default filter when `RUST_LOG` is not set.
pub const DEFAULT_FILTER: &str = "info,matrix_sdk=warn,matrix_sdk_ui=warn";

/// Errors from [`init`].
#[derive(Debug, thiserror::Error)]
pub enum LogError {
    /// The rolling file appender could not be created (log dir not writable…).
    #[error("cannot open log files: {0}")]
    Appender(#[from] tracing_appender::rolling::InitError),
    /// A global subscriber was already installed.
    #[error("logging already initialised: {0}")]
    AlreadySet(#[from] tracing_subscriber::util::TryInitError),
}

/// Lines the log queue holds before it drops new ones (still lossy, like the default). The queue
/// allocates every slot when it is created, and the default of 128 000 lines took 4 MB of memory
/// in an idle app for a writer that keeps up with a few lines a second.
const LOG_QUEUE_LINES: usize = 8_192;

/// Installs the global subscriber writing to `<log_dir>/<APP_ID>.<date>.log`.
/// Keep the returned guard alive for the whole program: dropping it flushes and
/// stops the background writer.
pub fn init(log_dir: &Path) -> Result<WorkerGuard, LogError> {
    let appender = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix(brand::APP_ID)
        .filename_suffix("log")
        .max_log_files(MAX_LOG_FILES)
        .build(log_dir)?;
    let (writer, guard) = tracing_appender::non_blocking::NonBlockingBuilder::default()
        .buffered_lines_limit(LOG_QUEUE_LINES)
        .finish(appender);
    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(DEFAULT_FILTER));
    let file_layer = fmt::layer().with_ansi(false).with_writer(writer);
    let stderr_layer = cfg!(debug_assertions).then(|| fmt::layer().with_writer(std::io::stderr));
    tracing_subscriber::registry()
        .with(filter)
        .with(file_layer)
        .with(stderr_layer)
        .try_init()?;
    Ok(guard)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn init_writes_to_log_dir() {
        let dir = tempfile::tempdir().unwrap();
        let guard = init(dir.path()).unwrap();
        tracing::info!("hello from test");
        drop(guard);
        let files: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|f| f.unwrap().path())
            .collect();
        assert_eq!(files.len(), 1);
        let content = std::fs::read_to_string(&files[0]).unwrap();
        assert!(content.contains("hello from test"), "log was: {content}");
    }
}
