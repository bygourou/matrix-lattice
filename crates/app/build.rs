//! Link options of the `lattice` binary.
//!
//! Linux (glibc): relative relocations are packed (`DT_RELR`, `-z pack-relative-relocs`). A
//! position-independent Rust binary has hundreds of thousands of them (vtables, string tables):
//! as `.rela.dyn` entries they took 7.6 MB of the 156 MB release binary, read in full by the
//! dynamic loader at every start. Packed, they take a few hundred kB. glibc reads `DT_RELR` since
//! 2.36, and the binary already needs 2.39 (built on Ubuntu 24.04). Only the binaries get the
//! flag: tests and build scripts link as before.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if os == "linux" && env == "gnu" {
        println!("cargo::rustc-link-arg-bins=-Wl,-z,pack-relative-relocs");
    }
}
