//! Native format compatibility follows the compiled core and its embedded assets.
//! This deliberately invalidates formats after source edits, including edits
//! which do not change Rust's package version or object layout.
use std::{
    env, fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy)]
enum InputKind {
    Rust,
    Manifest,
    Embedded,
}

fn collect_rust_sources(directory: &Path, inputs: &mut Vec<(PathBuf, InputKind)>) {
    for entry in fs::read_dir(directory).expect("read core source directory") {
        let path = entry.expect("read core source entry").path();
        if path.is_dir() {
            collect_rust_sources(&path, inputs);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            inputs.push((path, InputKind::Rust));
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

fn update_contents(state: &mut [u64; 2], bytes: &[u8], kind: InputKind) {
    if matches!(kind, InputKind::Embedded) {
        update(state, bytes);
        return;
    }

    let text = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    // Cargo can preserve CRLF inside a multiline TOML string. Preserve line
    // endings in manifests with either multiline delimiter.
    if matches!(kind, InputKind::Manifest)
        && text
            .windows(3)
            .any(|window| matches!(window, b"\"\"\"" | b"'''"))
    {
        update(state, text);
        return;
    }

    // Match rustc's one-pass normalization. A bare CR, including the first
    // CR of CRCRLF, remains significant.
    for line in text.split_inclusive(|&byte| byte == b'\n') {
        if let Some(prefix) = line.strip_suffix(b"\r\n") {
            update(state, prefix);
            update(state, b"\n");
        } else {
            update(state, line);
        }
    }
}

fn main() {
    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("manifest directory"));
    let source = root.join("src");
    println!("cargo:rerun-if-changed={}", source.display());
    let mut inputs = Vec::new();
    collect_rust_sources(&source, &mut inputs);
    inputs.extend(
        [
            ("build.rs", InputKind::Rust),
            ("Cargo.toml", InputKind::Manifest),
            ("../../Cargo.toml", InputKind::Manifest),
            // include! compiles Rust. include_bytes! and include_str! embed data.
            (
                "../../assets/fonts/adobe-glyph-list/mapping.rs",
                InputKind::Rust,
            ),
            (
                "../../assets/fonts/LibertinusSerif-Regular.ttf",
                InputKind::Embedded,
            ),
            ("../../assets/latex/article.cls", InputKind::Embedded),
            ("../../assets/latex/latech-kernel.ltx", InputKind::Embedded),
        ]
        .map(|(path, kind)| (root.join(path), kind)),
    );
    inputs.sort_unstable_by(|(left, _), (right, _)| left.cmp(right));
    let mut state = [0xcbf29ce484222325, 0x84222325cbf29ce4];
    for (path, kind) in inputs {
        println!("cargo:rerun-if-changed={}", path.display());
        let relative = path
            .strip_prefix(&root)
            .expect("source below crate")
            .to_string_lossy()
            .replace('\\', "/");
        update(&mut state, relative.as_bytes());
        update(&mut state, &[0]);
        update_contents(
            &mut state,
            &fs::read(&path).expect("read core compatibility input"),
            kind,
        );
        update(&mut state, &[0xff]);
    }
    println!(
        "cargo:rustc-env=LATECH_NATIVE_FORMAT_ABI={:016x}{:016x}",
        state[0], state[1]
    );
}
