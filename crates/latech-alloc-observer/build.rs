fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        // The default 1 MiB reserve can run out before the TeX box-depth
        // guard in an unoptimized build. Windows commits stack pages on demand.
        println!("cargo::rustc-link-arg-bin=latech-alloc-observer=/STACK:8388608");
    }
}
