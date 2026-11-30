//! Process-wide memory tuning: how many allocator arenas and runtime worker threads the process
//! keeps. Measured on the drive harness (`tools/perf mem`, `docs/perf-readme.md`).
//!
//! glibc gives each thread that contends on `malloc` its own arena, up to 8 per core, and keeps the
//! free memory of each one. A tokio runtime starts one worker per core, and the app has two
//! runtimes (its own and iced's executor), so an idle process held about 10 MB of freed memory in
//! dozens of arenas. Two arenas, and four workers per runtime, cost no visible speed (nothing
//! here is CPU-bound) and the memory stays in a few well-packed arenas.

/// Arenas glibc may create (its default is 8 per core).
pub const ARENA_MAX: i32 = 2;

/// Upper bound of the worker threads of a tokio runtime.
pub const WORKER_THREADS_MAX: usize = 4;

/// Worker threads of a runtime on a machine with `cores` cores: one per core, at least 2 (a task
/// that blocks must not stall the only worker) and at most [`WORKER_THREADS_MAX`].
pub fn worker_threads_for(cores: usize) -> usize {
    cores.clamp(2, WORKER_THREADS_MAX)
}

/// Worker threads of a runtime on this machine, see [`worker_threads_for`].
pub fn worker_threads() -> usize {
    worker_threads_for(std::thread::available_parallelism().map_or(2, usize::from))
}

/// Environment variable tokio reads for the worker count of `Runtime::new()`.
const TOKIO_WORKERS_VAR: &str = "TOKIO_WORKER_THREADS";

/// Applies the memory limits of this module to the process: the allocator arenas and, through
/// the environment, the worker threads of every default tokio runtime (the app's and iced's
/// executor). A value the user set in the environment wins.
///
/// Must be called at the very start of `main`, before any other thread exists: it changes the
/// environment, which is only sound while no other thread can read or write it, and glibc
/// creates arenas as threads start.
pub fn apply() {
    set_arena_max(ARENA_MAX);
    if std::env::var_os(TOKIO_WORKERS_VAR).is_none() {
        // SAFETY: the caller runs this at the start of `main`, before any other thread exists, so
        // no other thread can read or write the environment at the same time.
        unsafe { std::env::set_var(TOKIO_WORKERS_VAR, worker_threads().to_string()) };
    }
}

/// Caps the allocator arenas at `max`. Returns whether the allocator took the limit (always
/// `false` where the allocator is not glibc's: Windows, macOS, musl).
#[cfg(all(target_os = "linux", target_env = "gnu"))]
pub fn set_arena_max(max: i32) -> bool {
    /// `M_ARENA_MAX` of `<malloc.h>`.
    const M_ARENA_MAX: i32 = -8;
    // SAFETY: `mallopt` only stores the setting, and may be called at any time.
    unsafe { mallopt(M_ARENA_MAX, max) == 1 }
}

/// Caps the allocator arenas (nothing to do off glibc).
#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
pub fn set_arena_max(_max: i32) -> bool {
    false
}

/// Gives the memory the allocator holds free back to the system. Call it when the process is idle
/// (sync done, nothing to show): it takes the arena locks for a moment. Returns whether memory
/// was released (`false` off glibc).
#[cfg(all(target_os = "linux", target_env = "gnu"))]
pub fn trim() -> bool {
    // SAFETY: `malloc_trim` is safe to call from any thread at any time.
    unsafe { malloc_trim(0) == 1 }
}

/// Gives free memory back to the system (nothing to do off glibc).
#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
pub fn trim() -> bool {
    false
}

/// Seconds before the first trim (the start-up sync is done by then).
pub const TRIM_FIRST_SECS: u64 = 30;

/// Seconds between two trims.
pub const TRIM_EVERY_SECS: u64 = 60;

/// Starts a task on the current runtime that trims the allocator [`TRIM_FIRST_SECS`] seconds after
/// the start, then every [`TRIM_EVERY_SECS`] seconds (see [`trim`]). Does nothing off glibc. Must be called inside a runtime.
pub fn trim_periodically() {
    if !cfg!(all(target_os = "linux", target_env = "gnu")) {
        return;
    }
    tokio::spawn(async {
        let first = tokio::time::Instant::now() + std::time::Duration::from_secs(TRIM_FIRST_SECS);
        let mut tick =
            tokio::time::interval_at(first, std::time::Duration::from_secs(TRIM_EVERY_SECS));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            // `malloc_trim` walks the arenas under their locks: not on a worker.
            let _ = tokio::task::spawn_blocking(trim).await;
        }
    });
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
unsafe extern "C" {
    fn mallopt(param: i32, value: i32) -> i32;
    fn malloc_trim(pad: usize) -> i32;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workers_follow_the_cores_within_bounds() {
        assert_eq!(worker_threads_for(1), 2);
        assert_eq!(worker_threads_for(2), 2);
        assert_eq!(worker_threads_for(3), 3);
        assert_eq!(worker_threads_for(16), WORKER_THREADS_MAX);
        assert!((2..=WORKER_THREADS_MAX).contains(&worker_threads()));
    }

    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    #[test]
    fn glibc_takes_the_arena_limit_and_trims() {
        assert!(set_arena_max(ARENA_MAX));
        // Frees a block big enough to leave something to give back, then trims.
        drop(vec![1u8; 4 << 20]);
        trim();
    }
}
