use latech_core::InputProvider;
use latech_host::{LocalFiles, TexLiveTree};
use std::{
    fs,
    path::{Path, PathBuf},
    process,
    rc::Rc,
};

const KNOWN_SUFFIXES: &[&str] = &["tex", "fd", "cls", "sty", "ldf", "clo", "def", "bbl", "aux"];

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("latech-input-ext-{name}-{}", process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write(path: &Path, text: &str) {
    fs::write(path, text).unwrap();
}

fn main_path(directory: &Path) -> String {
    directory.join("main.tex").to_string_lossy().into_owned()
}

#[test]
fn local_lookup_uses_kpathsea_tex_extension_rule() {
    let temp = TempDir::new("local");
    let directory = &temp.0;
    write(&directory.join("foo.tex"), "plain-tex");
    write(&directory.join("foo"), "plain-exact");
    write(&directory.join("bar.ltd.tex"), "ltd-tex");
    write(&directory.join("baz.ltd.tex"), "ltd-tex-first");
    write(&directory.join("baz.ltd"), "ltd-exact-second");
    write(&directory.join("qux.ltd"), "ltd-exact-only");
    let mut files = LocalFiles::new(directory);
    let parent = main_path(directory);
    assert_eq!(
        files
            .try_load(&parent, "foo")
            .unwrap()
            .unwrap()
            .text
            .as_ref(),
        "plain-tex"
    );
    assert_eq!(
        files
            .try_load(&parent, "bar.ltd")
            .unwrap()
            .unwrap()
            .text
            .as_ref(),
        "ltd-tex"
    );
    assert_eq!(
        files
            .try_load(&parent, "baz.ltd")
            .unwrap()
            .unwrap()
            .text
            .as_ref(),
        "ltd-tex-first"
    );
    assert_eq!(
        files
            .try_load(&parent, "qux.ltd")
            .unwrap()
            .unwrap()
            .text
            .as_ref(),
        "ltd-exact-only"
    );
    assert_eq!(
        files
            .try_load_read_stream(&parent, "bar.ltd")
            .unwrap()
            .unwrap()
            .text
            .as_utf8()
            .unwrap(),
        "ltd-tex"
    );
    for extension in KNOWN_SUFFIXES {
        let name = format!("only.{extension}");
        write(&directory.join(format!("{name}.tex")), "must-not-load");
        assert!(
            files.try_load(&parent, &name).unwrap().is_none(),
            "known suffix .{extension} must not append .tex"
        );
        let exact = format!("both-{extension}.{extension}");
        write(&directory.join(format!("{exact}.tex")), "appended");
        write(&directory.join(&exact), "exact");
        assert_eq!(
            files
                .try_load(&parent, &exact)
                .unwrap()
                .unwrap()
                .text
                .as_ref(),
            "exact"
        );
        let fallback = format!("fallback-{extension}.{extension}");
        write(&directory.join(format!("{fallback}.tex")), "must-not-load");
        assert!(
            files.try_load(&parent, &fallback).unwrap().is_none(),
            "known suffix .{extension} must not append .tex"
        );
    }
}

#[test]
fn local_lookup_prefers_earlier_roots_even_for_exact_names() {
    let temp = TempDir::new("roots");
    let first = temp.0.join("first");
    let second = temp.0.join("second");
    fs::create_dir_all(&first).unwrap();
    fs::create_dir_all(&second).unwrap();
    write(&first.join("order.ltd"), "first-exact");
    write(&second.join("order.ltd.tex"), "second-tex");
    write(&first.join("prefer.ltd.tex"), "first-tex");
    write(&second.join("prefer.ltd"), "second-exact");
    let mut files = LocalFiles::new(&first);
    files.add_root(second.clone());
    let parent = main_path(&first);
    assert_eq!(
        files
            .try_load(&parent, "order.ltd")
            .unwrap()
            .unwrap()
            .text
            .as_ref(),
        "first-exact"
    );
    assert_eq!(
        files
            .try_load(&parent, "prefer.ltd")
            .unwrap()
            .unwrap()
            .text
            .as_ref(),
        "first-tex"
    );
}

#[test]
fn indexed_tree_resolve_uses_tex_extension_rule_without_appending_binary_kinds() {
    let temp = TempDir::new("tree");
    let root = temp.0.join("tree");
    let package = root.join("tex/latex/pkg");
    let font_package = root.join("fonts/tfm/pkg");
    fs::create_dir_all(&package).unwrap();
    fs::create_dir_all(&font_package).unwrap();
    let header = "% ls-R -- filename database for kpathsea; do not change this line.\n";
    let entries = [
        "foo.ltd.tex",
        "z.sty.tex",
        "both",
        "both.tex",
        "img.png",
        "img.png.tex",
    ];
    let mut database = String::from(header);
    database.push_str("./tex/latex/pkg:\n");
    for entry in entries {
        database.push_str(entry);
        database.push('\n');
        let text = match entry {
            "both" => "exact",
            "both.tex" => "tex-first",
            "img.png" => "image-exact",
            "img.png.tex" => "image-tex",
            _ => "tree-text",
        };
        write(&package.join(entry), text);
    }
    database.push_str("./fonts/tfm/pkg:\n");
    for (entry, text) in [
        ("metric.tfm", "metric-exact"),
        ("metric.tfm.tex", "metric-tex"),
        ("font.tfm.tex", "font-tex"),
    ] {
        database.push_str(entry);
        database.push('\n');
        write(&font_package.join(entry), text);
    }
    write(&root.join("ls-R"), &database);
    let tree = Rc::new(TexLiveTree::from_directory(&root).unwrap());
    let empty = temp.0.join("empty");
    fs::create_dir_all(&empty).unwrap();
    let mut files = LocalFiles::new(&empty);
    files.add_texmf_tree(tree);
    let parent = main_path(&empty);
    assert_eq!(
        files
            .try_load(&parent, "foo.ltd")
            .unwrap()
            .unwrap()
            .text
            .as_ref(),
        "tree-text"
    );
    assert!(files.try_load(&parent, "z.sty").unwrap().is_none());
    assert_eq!(
        files
            .try_load(&parent, "both")
            .unwrap()
            .unwrap()
            .text
            .as_ref(),
        "tex-first"
    );
    assert_eq!(
        files
            .try_load_read_stream(&parent, "img.png")
            .unwrap()
            .unwrap()
            .text
            .as_utf8()
            .unwrap(),
        "image-exact"
    );
    let image = files.try_load_binary(&parent, "img.png").unwrap().unwrap();
    assert_eq!(image.data.as_ref(), b"image-exact");
    assert!(
        files
            .try_load_binary(&parent, "font.tfm")
            .unwrap()
            .is_none()
    );
    let metric = files
        .try_load_binary(&parent, "metric.tfm")
        .unwrap()
        .unwrap();
    assert_eq!(metric.data.as_ref(), b"metric-exact");
}
