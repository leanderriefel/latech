//! Replay a recorded pass against the local files of the next one.

use super::LocalFiles;
use latech_core::{InputProvider, PrefixInputs, RemainingInputs};

/// Validate recorded answers without leaving traces of a failed attempt.
pub trait MatchInputs {
    /// For a prefix, use the same fresh pass provider for validation and
    /// subsequent execution. The remaining inputs continue on a provider that
    /// already matched the prefix. Success leaves the provider as a repeated
    /// execution would. Failure leaves its input caches and read budgets alone.
    fn matches(&self, provider: &mut LocalFiles) -> bool;
}

impl MatchInputs for PrefixInputs {
    fn matches(&self, provider: &mut LocalFiles) -> bool {
        provider.cache.is_empty()
            && provider.binary_cache.is_empty()
            && commit(provider, |next| self.replay(next))
    }
}

impl MatchInputs for RemainingInputs {
    fn matches(&self, provider: &mut LocalFiles) -> bool {
        commit(provider, |next| self.replay(next))
    }
}

fn commit(provider: &mut LocalFiles, replay: impl Fn(&mut dyn InputProvider) -> bool) -> bool {
    let mut next = provider.clone();
    let matched = replay(&mut next);
    if matched {
        *provider = next;
    }
    matched
}

#[test]
fn remaining_inputs_continue_from_the_prefix_or_leave_it_unchanged() {
    use latech_core::{GeneratedFile, InputJournal};
    use std::fs;

    let root = std::env::temp_dir().join(format!("latech-journal-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let main = root.join("main.tex");
    let main = main.to_str().unwrap();
    for name in ["prefix.tex", "body.tex", "main.aux"] {
        fs::write(root.join(name), "same").unwrap();
    }
    let record = |names: [&str; 2]| {
        let journal = InputJournal::default();
        let mut files = LocalFiles::new(&root);
        let mut recording = journal.record(&mut files);
        recording.try_load_source(main, "prefix.tex").unwrap();
        let prefix = journal.checkpoint().unwrap();
        for name in names {
            recording.try_load_source(main, name).unwrap();
        }
        (prefix, journal.remaining().unwrap())
    };
    let output = |text: &str| GeneratedFile {
        path: root.join("main.aux").to_str().unwrap().to_owned(),
        text: text.to_owned(),
        origin: latech_core::SourceMap::default().main_origin(),
    };
    let next = |text: &str| LocalFiles::new(&root).for_pass(&[output(text)]).unwrap();

    let (prefix, rest) = record(["main.aux", "body.tex"]);
    assert!(rest.may_match(&[output("same")]) && !rest.may_match(&[output("new")]));
    let mut files = next("same");
    assert!(prefix.matches(&mut files) && rest.matches(&mut files));
    assert_eq!(files.cache.len(), 2);

    let mut files = next("new");
    assert!(prefix.matches(&mut files) && !rest.matches(&mut files));
    assert_eq!(files.cache.len(), 1);

    fs::write(root.join("body.tex"), "later").unwrap();
    let mut files = next("same");
    assert!(prefix.matches(&mut files) && !rest.matches(&mut files));
    assert_eq!(files.cache.len(), 1);

    fs::remove_file(root.join("main.aux")).unwrap();
    let (_, rest) = record(["main.aux", "body.tex"]);
    assert!(!rest.may_match(&[output("same")]));
    assert!(!rest.matches(&mut next("same")));
    fs::remove_dir_all(root).unwrap();
}
