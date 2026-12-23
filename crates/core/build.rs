//! Windows only (D41): builds SQLCipher with its bundled libtomcrypt as `sqlcipher.lib`, which
//! libsqlite3-sys (feature `sqlcipher`, not bundled) links by name. Other targets use
//! libsqlite3-sys's `bundled-sqlcipher` and their system crypto, so this does nothing there.
//!
//! Why not OpenSSL: livekit's prebuilt libwebrtc carries a static BoringSSL whose `EVP_*`,
//! `HMAC_*`… symbols clash with a static libcrypto (LNK2005), and an OpenSSL DLL would bind
//! part of SQLCipher's calls to BoringSSL and part to the DLL. libtomcrypt has none of those
//! names, so SQLCipher's crypto stays self-contained with or without `calls`.

use std::env;
use std::error::Error;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return Ok(());
    }
    let dir = sqlcipher_src::source_dir();
    let ltc_include = dir.join(sqlcipher_src::LIBTOMCRYPT_INCLUDE_DIR);

    // libtomcrypt with its default algorithm set; SQLCipher uses AES-CBC, SHA-1/256/512, HMAC,
    // PBKDF2 and Fortuna seeded from the OS RNG (CryptGenRandom).
    let mut ltc = cc::Build::new();
    ltc.include(&ltc_include).warnings(false);
    ltc_switches(&mut ltc);
    ltc.define("LTC_SOURCE", None);
    for source in sqlcipher_src::LIBTOMCRYPT_SOURCES {
        ltc.file(dir.join(source));
    }
    let ltc_objects = ltc.compile_intermediates();

    // The same SQLite/SQLCipher switches as libsqlite3-sys's bundled-sqlcipher build.
    let mut sqlcipher = cc::Build::new();
    sqlcipher
        .file(dir.join(sqlcipher_src::SOURCE_FILE))
        .include(dir)
        .include(&ltc_include)
        .objects(ltc_objects)
        .warnings(false)
        .cargo_metadata(false);
    ltc_switches(&mut sqlcipher);
    for define in [
        "SQLITE_CORE",
        "SQLITE_DEFAULT_FOREIGN_KEYS=1",
        "SQLITE_ENABLE_API_ARMOR",
        "SQLITE_ENABLE_COLUMN_METADATA",
        "SQLITE_ENABLE_DBSTAT_VTAB",
        "SQLITE_ENABLE_FTS3",
        "SQLITE_ENABLE_FTS3_PARENTHESIS",
        "SQLITE_ENABLE_FTS5",
        "SQLITE_ENABLE_JSON1",
        "SQLITE_ENABLE_LOAD_EXTENSION=1",
        "SQLITE_ENABLE_RTREE",
        "SQLITE_ENABLE_STAT4",
        "SQLITE_SOUNDEX",
        "SQLITE_THREADSAFE=1",
        "SQLITE_USE_URI",
        "HAVE_USLEEP=1",
        "HAVE_ISNAN",
        "SQLITE_HAS_CODEC",
        "SQLITE_TEMP_STORE=2",
        "SQLITE_EXTRA_INIT=sqlcipher_extra_init",
        "SQLITE_EXTRA_SHUTDOWN=sqlcipher_extra_shutdown",
        "HAVE_STDINT_H=1",
        "SQLCIPHER_CRYPTO_LIBTOMCRYPT",
    ] {
        match define.split_once('=') {
            Some((name, value)) => sqlcipher.define(name, value),
            None => sqlcipher.define(define, None),
        };
    }
    sqlcipher.compile("sqlcipher");

    let out_dir = PathBuf::from(env::var("OUT_DIR")?);
    println!("cargo:rustc-link-search=native={}", out_dir.display());
    // rng_get_bytes uses CryptGenRandom.
    println!("cargo:rustc-link-lib=advapi32");
    Ok(())
}

/// libtomcrypt switches shared by its sources and SQLCipher (both include `tomcrypt.h`).
fn ltc_switches(build: &mut cc::Build) {
    build
        .define("LTC_NO_TEST", None)
        .define("LTC_NO_FILE", None);
}
