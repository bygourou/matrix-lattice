//! `lattice --drive <dir>` (feature `drive`, W15): the real app without a window, driven over a
//! Unix socket `<dir>/sock` (one command line per connection, text reply).
//!
//! The UI runs in a headless emulator (`ui::drive::emulator`) with real cores, tasks and
//! subscriptions. Everything under `<dir>`: profile data, logs, shots. Secrets are an encrypted
//! file under `<dir>` (no keyring), so a restarted instance restores its session. The host is faked: notifications are
//! recorded, there is no tray, file dialogs are answered from a queue, the camera and the
//! screen are test patterns (`pattern`), and the microphone and the speaker use no device (`audio`).

#[cfg(feature = "audio")]
mod audio;
mod commands;
mod host;
mod pattern;

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Context as _;
use iced::{Size, Theme};
use tokio::net::UnixListener;
use tokio::sync::mpsc;
use ui::drive::emulator::Emulator;
use ui::drive::iced_test::futures::futures::StreamExt as _;
use ui::drive::iced_test::futures::futures::channel::mpsc as fmpsc;
use ui::drive::iced_test::program::Program;

use crate::glue;

/// What `--drive` was given.
pub struct Options {
    /// The directory of this instance.
    pub dir: PathBuf,
    /// The window size, in logical pixels.
    pub size: Size,
}

/// The options when the command line has `--drive <dir>` (and `--size WxH`).
pub fn options(args: &[String]) -> Option<Options> {
    let value = |flag: &str| {
        args.iter()
            .position(|arg| arg == flag)
            .and_then(|at| args.get(at + 1))
    };
    let dir = PathBuf::from(value("--drive")?);
    let size = value("--size")
        .and_then(|text| text.split_once('x'))
        .and_then(|(w, h)| Some(Size::new(w.parse().ok()?, h.parse().ok()?)))
        .unwrap_or(Size::new(1280.0, 800.0));
    Some(Options { dir, size })
}

/// Runs the app headless until `quit`.
pub fn run(options: Options) -> anyhow::Result<()> {
    let Options { dir, size } = options;
    std::fs::create_dir_all(dir.join("shots")).context("creating the drive directory")?;
    std::fs::create_dir_all(dir.join("logs")).context("creating the log directory")?;
    let _log = platform::logging::init(&dir.join("logs"))?;
    ui::drive::load_fonts();

    let runtime = tokio::runtime::Runtime::new()?;
    let _enter = runtime.enter();
    platform::memory::trim_periodically();
    let (host_tx, host_rx) = mpsc::unbounded_channel();
    let fakes = host::Fakes::default();
    let registry = Arc::new(glue::CoreRegistry::new(runtime.handle().clone()));
    let built = host::build(&dir, size, &registry, &fakes, host_rx);
    let program = ui::app::application(built.cores, built.host);

    // The emulator creates its renderer with a blocking call: not inside the runtime's block_on.
    let (sender, events) = fmpsc::channel(4096);
    let emulator = Emulator::new(sender, &program, size).context("starting the emulator")?;
    let socket = dir.join("sock");
    let _ = std::fs::remove_file(&socket);
    let listener = {
        let _guard = runtime.enter();
        UnixListener::bind(&socket).context("binding the socket")?
    };
    tracing::info!(socket = %socket.display(), "drive ready");
    let mut driver = commands::Driver::new(
        emulator,
        program,
        events,
        fakes,
        host_tx.clone(),
        dir.join("shots"),
    );
    runtime.block_on(serve(&mut driver, listener));
    drop(host_tx);
    runtime.block_on(registry.drain_all());
    // The emulator's executor owns a runtime: it is dropped here, outside any async context.
    drop(driver);
    let _ = std::fs::remove_file(&socket);
    Ok(())
}

/// Pumps the emulator and answers the socket until a command asks to quit.
async fn serve<P>(driver: &mut commands::Driver<P>, listener: UnixListener)
where
    P: Program<Theme = Theme> + 'static,
{
    // Events change the state; like a window, redraw once they stop coming (see `Emulator::frames`).
    let mut dirty = false;
    loop {
        tokio::select! {
            event = driver.events.next() => match event {
                Some(event) => {
                    driver.perform(event);
                    dirty = true;
                }
                None => break,
            },
            () = tokio::time::sleep(std::time::Duration::from_millis(20)), if dirty => {
                driver.frames();
                dirty = false;
            }
            accepted = listener.accept() => {
                let Ok((stream, _)) = accepted else { continue };
                if driver.serve_connection(stream).await {
                    break;
                }
            }
        }
        if driver.exited() {
            break;
        }
    }
}
