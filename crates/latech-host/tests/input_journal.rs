use latech_core::InputProvider;
use latech_host::{InputJournal, LocalFiles, MatchInputs};
use std::{fs, path::PathBuf};

struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("latech-prefix-{}-{name}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path.canonicalize().unwrap())
    }

    fn main(&self) -> String {
        self.0.join("main.tex").to_str().unwrap().to_owned()
    }

    fn files(&self) -> LocalFiles {
        LocalFiles::new(&self.0)
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn repeated_misses_are_rechecked_between_passes_and_after_output_creation() {
    let project = Project::new("missing");
    let parent = project.main();
    let mut files = project.files();
    let journal = InputJournal::default();
    let mut recording = journal.record(&mut files);
    for _ in 0..2 {
        assert!(
            recording
                .try_load_source(&parent, "part")
                .unwrap()
                .is_none()
        );
        assert!(recording.file_size(&parent, "part").unwrap().is_none());
    }
    let inputs = journal.finish().unwrap();
    let mut next = project.files();
    assert!(inputs.matches(&mut next));
    fs::write(project.0.join("part.tex"), "new").unwrap();
    assert!(!inputs.matches(&mut next));
    assert_eq!(&*next.load(&parent, "part").unwrap().text, "new");
    fs::remove_file(project.0.join("part.tex")).unwrap();
    assert!(inputs.matches(&mut project.files()));
    let mut staged = project.files();
    staged.overlay(&project.0.join("part"), "staged").unwrap();
    assert!(!inputs.matches(&mut staged));
}

#[test]
fn replay_commits_both_caches_only_after_the_last_match() {
    let project = Project::new("commit");
    let parent = project.main();
    let source = project.0.join("part.tex");
    let binary = project.0.join("image.bin");
    fs::write(&source, [0xff]).unwrap();
    fs::write(&binary, [1]).unwrap();
    let journal = InputJournal::default();
    let mut files = project.files();
    let mut recording = journal.record(&mut files);
    recording.try_load_source(&parent, "part").unwrap().unwrap();
    recording.load_binary(&parent, "image.bin").unwrap();
    recording
        .try_load_read_stream(&parent, "part")
        .unwrap()
        .unwrap();
    recording
        .try_load_file_bytes(&parent, "image.bin")
        .unwrap()
        .unwrap();
    recording.file_size(&parent, "image.bin").unwrap().unwrap();
    let inputs = journal.finish().unwrap();
    assert!(!inputs.matches(&mut files));
    let mut committed = project.files();
    assert!(inputs.matches(&mut committed));
    fs::write(&binary, [2]).unwrap();
    let mut rejected = project.files();
    assert!(!inputs.matches(&mut rejected));
    fs::write(&binary, [3, 4]).unwrap();
    fs::write(&source, [0xfe]).unwrap();
    for (provider, text, data) in [
        (&mut committed, 0xff, &[1][..]),
        (&mut rejected, 0xfe, &[3, 4][..]),
    ] {
        let snapshot = provider.try_load_source(&parent, "part").unwrap().unwrap();
        assert_eq!(snapshot.text.as_bytes(), [text]);
        assert_eq!(
            &*provider.load_binary(&parent, "image.bin").unwrap().data,
            data
        );
    }
    fs::write(&binary, [1]).unwrap();
    assert!(!inputs.matches(&mut project.files()));
    fs::remove_file(source).unwrap();
    assert!(!inputs.matches(&mut project.files()));
}

#[test]
fn repeated_size_probes_check_each_observation() {
    let project = Project::new("size");
    let path = project.0.join("data");
    let mut files = project.files();
    let journal = InputJournal::default();
    let mut recording = journal.record(&mut files);
    fs::write(&path, "x").unwrap();
    recording
        .file_size(&project.main(), "data")
        .unwrap()
        .unwrap();
    fs::write(&path, "yy").unwrap();
    recording
        .file_size(&project.main(), "data")
        .unwrap()
        .unwrap();
    let inputs = journal.finish().unwrap();
    assert!(!inputs.matches(&mut project.files()));
    fs::write(&path, "x").unwrap();
    assert!(!inputs.matches(&mut project.files()));
}

#[test]
fn errors_discard_the_recording_without_changing_later_lookups() {
    let project = Project::new("error");
    let mut files = project.files();
    let journal = InputJournal::default();
    let mut recording = journal.record(&mut files);
    let parent = project.main();
    recording.job_clock();
    assert_eq!(
        recording.load(&parent, "missing").unwrap_err(),
        project.files().load(&parent, "missing").unwrap_err()
    );
    fs::write(project.0.join("missing.tex"), "found").unwrap();
    assert_eq!(&*recording.load(&parent, "missing").unwrap().text, "found");
    assert!(journal.finish().is_none());
}

#[test]
fn request_limit_counts_even_identical_empty_probes() {
    let mut files = latech_core::MemoryFiles::new();
    for count in [16_384, 16_385] {
        let journal = InputJournal::default();
        let recording = journal.record(&mut files);
        for _ in 0..count {
            recording.job_clock();
        }
        assert_eq!(journal.finish().is_some(), count == 16_384);
    }
}

#[test]
fn byte_limit_charges_each_shared_name_and_snapshot() {
    let mut files = latech_core::MemoryFiles::new();
    let parent = "main.tex";
    let name = "part.tex";
    let path_bytes = parent.len() + name.len() + name.len();
    files.insert(name, "a".repeat(65_536 - path_bytes)).unwrap();
    for extra in [false, true] {
        let journal = InputJournal::default();
        let mut recording = journal.record(&mut files);
        for _ in 0..512 {
            recording.try_load_source(parent, name).unwrap().unwrap();
        }
        if extra {
            recording.same_output_identity("", "x");
        }
        assert_eq!(journal.finish().is_some(), !extra);
    }
}

#[test]
fn validation_refuses_either_nonempty_cache() {
    let project = Project::new("fresh");
    let parent = project.main();
    fs::write(project.0.join("part.tex"), "old").unwrap();
    let inputs = InputJournal::default().finish().unwrap();
    let mut text = project.files();
    let mut binary = project.files();
    text.load(&parent, "part.tex").unwrap();
    binary.load_binary(&parent, "part.tex").unwrap();
    fs::write(project.0.join("part.tex"), "new").unwrap();
    assert!(!inputs.matches(&mut text));
    assert!(!inputs.matches(&mut binary));
    assert_eq!(&*text.load(&parent, "part.tex").unwrap().text, "old");
    assert_eq!(
        &*binary.load_binary(&parent, "part.tex").unwrap().data,
        b"old"
    );
}

#[test]
fn same_contents_at_a_higher_priority_path_invalidate_the_prefix() {
    let project = Project::new("order");
    let parent = project.main();
    let lower = project.0.join("lower");
    fs::create_dir(&lower).unwrap();
    fs::write(lower.join("item.tex"), "text").unwrap();
    let mut files = project.files();
    files.add_root(lower);
    let journal = InputJournal::default();
    journal.record(&mut files).load(&parent, "item").unwrap();
    let inputs = journal.finish().unwrap();
    assert!(inputs.matches(&mut files.for_pass(&[]).unwrap()));
    fs::write(project.0.join("item"), "text").unwrap();
    assert!(!inputs.matches(&mut files.for_pass(&[]).unwrap()));
}

#[cfg(unix)]
#[test]
fn symlinked_parents_preserve_overlay_identity_and_output_policy() {
    use std::os::unix::fs::symlink;
    let project = Project::new("alias");
    let parent = project.main();
    let dir = project.0.join("dir");
    fs::create_dir(&dir).unwrap();
    symlink(&dir, project.0.join("alias")).unwrap();
    let output = dir.join("job.aux");
    let mut files = project.files();
    files.overlay(&output, "staged").unwrap();
    files.manage_output(&output).unwrap();
    let journal = InputJournal::default();
    let mut recording = journal.record(&mut files);
    let path = recording
        .managed_output_path(&parent, "alias/job.aux")
        .unwrap()
        .unwrap();
    assert!(recording.managed_output(&path).unwrap());
    assert_eq!(
        &*recording.load(&parent, "alias/job.aux").unwrap().text,
        "staged"
    );
    let inputs = journal.finish().unwrap();
    assert!(inputs.matches(&mut files.for_pass(&[]).unwrap()));
    let mut denied = project.files();
    denied.overlay(&output, "staged").unwrap();
    assert!(!inputs.matches(&mut denied));
    symlink("target", &output).unwrap();
    assert!(!inputs.matches(&mut files.for_pass(&[]).unwrap()));
}

#[cfg(unix)]
#[test]
fn missing_candidates_still_allow_lexical_fallback_and_staged_aliases() {
    use latech_core::{GeneratedFile, Origin, Span};
    use std::os::unix::fs::symlink;
    let project = Project::new("fallback");
    let parent = project.main();
    let dir = project.0.join("chapter");
    fs::create_dir(&dir).unwrap();
    symlink("chapter", project.0.join("link")).unwrap();
    fs::write(project.0.join("part.tex"), [0xff, b'\n']).unwrap();
    let mut files = project.files();
    files.keep_intermediates_in_memory();
    let output = GeneratedFile {
        path: dir.join("part.aux").to_str().unwrap().to_owned(),
        text: "staged".into(),
        origin: Origin {
            span: Span { start: 0, end: 0 },
            expansion: None,
        },
    };
    let pass = || files.for_pass(std::slice::from_ref(&output)).unwrap();
    let mut provider = pass();
    let journal = InputJournal::default();
    let mut recording = journal.record(&mut provider);
    let stream = recording
        .try_load_read_stream(&parent, "absent/../part")
        .unwrap()
        .unwrap();
    assert_eq!(stream.text.as_bytes(), [0xff, b'\n']);
    for name in ["link/part.aux", "chapter/part.aux", &output.path] {
        let source = recording.try_load_source(&parent, name).unwrap().unwrap();
        assert_eq!(source.path, output.path);
        assert_eq!(source.text.as_bytes(), b"staged");
        let info = recording.file_size(&parent, name).unwrap().unwrap();
        assert_eq!(info.path, output.path);
        assert_eq!(info.byte_len, 6);
        let binary = recording.load_binary(&parent, name).unwrap();
        assert_eq!(binary.path, output.path);
        assert_eq!(&*binary.data, b"staged");
    }
    assert!(recording.managed_output(&output.path).unwrap());
    let prefix = journal.finish().unwrap();
    assert!(prefix.matches(&mut pass()));
    fs::remove_file(project.0.join("link")).unwrap();
    assert!(!prefix.matches(&mut pass()));
}

#[cfg(unix)]
#[test]
fn local_symlink_shadows_tree_even_when_contents_match() {
    use latech_host::TexLiveTree;
    use std::{os::unix::fs::symlink, rc::Rc};
    let project = Project::new("shadow");
    let root = project.0.join("tree");
    let package = root.join("tex/latex/pkg");
    fs::create_dir_all(&package).unwrap();
    let header = "% ls-R -- filename database for kpathsea; do not change this line.";
    fs::write(
        root.join("ls-R"),
        format!("{header}\n./tex/latex/pkg:\npart.sty\n"),
    )
    .unwrap();
    fs::write(package.join("part.sty"), "same").unwrap();
    let mut files = project.files();
    files.add_texmf_tree(Rc::new(TexLiveTree::from_directory(&root).unwrap()));
    let parent = project.main();
    let journal = InputJournal::default();
    let mut recording = journal.record(&mut files);
    let stream = recording
        .try_load_read_stream(&parent, "part.sty")
        .unwrap()
        .unwrap();
    assert_eq!(PathBuf::from(stream.path), package.join("part.sty"));
    let prefix = journal.finish().unwrap();
    assert!(prefix.matches(&mut files.for_pass(&[]).unwrap()));
    let link = project.0.join("part.sty");
    symlink("other", &link).unwrap();
    assert!(prefix.matches(&mut files.for_pass(&[]).unwrap()));
    fs::write(project.0.join("other"), "same").unwrap();
    assert!(!prefix.matches(&mut files.for_pass(&[]).unwrap()));
    assert_eq!(
        PathBuf::from(files.load(&parent, "part.sty").unwrap().path),
        project.0.join("other")
    );
    fs::remove_file(&link).unwrap();
    fs::create_dir(&link).unwrap();
    assert!(files.try_load_source(&parent, "part.sty").is_err());
    assert!(!prefix.matches(&mut files.for_pass(&[]).unwrap()));
}

#[test]
fn cached_inputs_still_resolve_after_removal_and_enforce_fresh_read_limits() {
    let project = Project::new("cached");
    let parent = project.main();
    let name = "part.tex";
    let path = project.0.join(name);
    let mut files = project.files();
    fs::write(&path, "small").unwrap();
    let journal = InputJournal::default();
    let mut recording = journal.record(&mut files);
    recording.load(&parent, name).unwrap();
    recording.load_binary(&parent, name).unwrap();
    let prefix = journal.finish().unwrap();
    fs::remove_file(&path).unwrap();
    assert!(files.try_load_source(&parent, name).unwrap().is_none());
    assert!(files.try_load_binary(&parent, name).unwrap().is_none());
    assert!(files.file_size(&parent, name).unwrap().is_none());

    let bytes = 16 * 1024 * 1024 + 1;
    fs::File::create(path).unwrap().set_len(bytes).unwrap();
    let mut fresh = files.for_pass(&[]).unwrap();
    assert!(!prefix.matches(&mut fresh));
    let info = fresh.file_size(&parent, name).unwrap().unwrap();
    assert_eq!(info.byte_len, bytes as usize);
    assert_eq!(
        fresh.try_load_source(&parent, name).unwrap_err(),
        "input file exceeds 16 MiB"
    );
    assert_eq!(
        fresh.load_binary(&parent, name).unwrap_err(),
        "binary input exceeds 16 MiB"
    );
}
