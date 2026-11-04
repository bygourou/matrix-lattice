//! The Lattice binary: OS paths and logs, then the core with real ports, then the UI.

use std::sync::Arc;

use lattice_core::Core;
use lattice_core::ports::CoreConfig;
use platform::open::SystemOpener;
use platform::paths::AppPaths;

fn main() -> anyhow::Result<()> {
    let paths: AppPaths = platform::paths::system()?;
    paths.create_all()?;
    let _log_guard = platform::logging::init(&paths.log_dir)?;

    let runtime = tokio::runtime::Runtime::new()?;
    let _enter = runtime.enter();
    let config = CoreConfig {
        data_dir: paths.data_dir,
        cache_dir: paths.cache_dir,
        secrets: platform::secrets::system_store(),
        url_opener: Arc::new(SystemOpener),
    };
    let core = Core::start(config);
    tracing::info!("{} started", brand::APP_NAME);

    // W0.4 runs the iced `App` here with `core`.
    drop(core);
    Ok(())
}
