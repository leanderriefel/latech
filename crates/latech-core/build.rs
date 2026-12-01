//! Native format compatibility follows the complete compiled core source.
//! This deliberately invalidates formats after source edits, including edits
//! which do not change Rust's package version or object layout.
use std::{
    env, fs,
    path::{Path, PathBuf},
};

fn files(directory: &Path, output: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(directory).expect("read core source directory") {
        let path = entry.expect("read core source entry").path();
        if path.is_dir() {
            files(&path, output);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            output.push(path);
        }
    }
}

fn update(state: &mut [u64; 2], bytes: &[u8]) {
    for &byte in bytes {
        state[0] = (state[0] ^ u64::from(byte)).wrapping_mul(0x100000001b3);
        state[1] = (state[1] ^ u64::from(byte))
            .rotate_left(7)
            .wrapping_mul(0x9e3779b185ebca87);
    }
}

fn main() {
    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("manifest directory"));
    let mut paths = Vec::new();
    files(&root.join("src"), &mut paths);
    paths.push(root.join("build.rs"));
    paths.push(root.join("Cargo.toml"));
    paths.push(root.join("../../assets/fonts/LibertinusSerif-Regular.ttf"));
    paths.sort();
    let mut state = [0xcbf29ce484222325, 0x84222325cbf29ce4];
    for path in paths {
        println!("cargo:rerun-if-changed={}", path.display());
        let relative = path
            .strip_prefix(&root)
            .expect("source below crate")
            .to_string_lossy()
            .replace('\\', "/");
        update(&mut state, relative.as_bytes());
        update(&mut state, &[0]);
        update(
            &mut state,
            &fs::read(&path).expect("read core compatibility input"),
        );
        update(&mut state, &[0xff]);
    }
    println!(
        "cargo:rustc-env=LATECH_NATIVE_FORMAT_ABI={:016x}{:016x}",
        state[0], state[1]
    );
}
