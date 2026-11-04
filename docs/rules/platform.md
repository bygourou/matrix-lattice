# Rules — crates/platform and packaging/

- Each OS concern is a trait in `platform/src/<concern>/mod.rs` with one impl file per
  OS (`linux.rs`, `macos.rs`, `windows.rs`) and a `Memory`/`Noop` impl for tests.
  Other crates use the trait only. `#[cfg(target_os = "…")]` lives here and nowhere else.
- `unsafe` is allowed here only, each block with a `// SAFETY:` comment.
- Branding comes from `brand::{APP_NAME, APP_ID, APP_SCHEME}` (the `brand` crate); never literals
  (`docs/decisions.md` D17).
- Code for an OS you can't run must still compile: check it with
  `tools/check -p platform --target <triple>` (clippy only) and say in your report that
  it is untested at runtime; CI runs the 3 OSes.
- Reference: `reference/element-web/apps/desktop/src/` for what Element Desktop does on
  each OS (see `docs/reference-map.md`).
