# Rules — crates/platform and packaging/

- Each OS concern is a trait in `platform/src/<concern>/mod.rs` with one impl file per
  OS (`linux.rs`, `macos.rs`, `windows.rs`) and a `Memory`/`Noop` impl for tests.
  Other crates use the trait only. `#[cfg(target_os = "…")]` lives here and nowhere else.
- `unsafe` is allowed here only, each block with a `// SAFETY:` comment.
- Branding comes from `brand::{APP_NAME, APP_ID, APP_SCHEME}` (the `brand` crate); never literals
  (`docs/decisions.md` D17).
- Code for another OS can't be compiled here (C dependencies such as `aws-lc-sys` need
  that OS's toolchain), so it is only checked by CI on Windows/macOS runners. Keep each
  OS file small and plain, mirror the Linux impl's structure, and say in your report
  which OS files are uncompiled and untested.
- Reference: `reference/element-web/apps/desktop/src/` for what Element Desktop does on
  each OS (see `docs/reference-map.md`).
