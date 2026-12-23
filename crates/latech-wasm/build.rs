//! Drop function names from optimized WASM. They are about half a megabyte,
//! enough to push the module past the 8 MiB that Chromium accepts for
//! synchronous compilation on the main thread. Set the profile's debug option
//! to keep them for profiling.

use std::env::var;

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    let is = |name, value| var(name).is_ok_and(|actual| actual == value);
    if is("CARGO_CFG_TARGET_ARCH", "wasm32") && is("DEBUG", "false") {
        println!("cargo::rustc-link-arg-cdylib=--strip-all");
    }
}
