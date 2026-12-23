//! Paths consulted while preparing one job, for callers that reuse results.
//!
//! Host modules reach the disk through [`disk`]. While a watch is active on
//! this thread, each call records whether its path was there. The contents and
//! identities are the caller's concern.
use std::{
    cell::RefCell,
    collections::{HashMap, hash_map::Entry},
    io,
    path::{Path, PathBuf},
};

/// How a consulted path answered. Every probe of one path must agree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presence {
    Present,
    Missing,
    /// A parent component is an ordinary file.
    NotADirectory,
}

const MAX_PATHS: usize = 65_536;

enum Watch {
    Idle,
    Active(Watched),
    /// An error or contradictory answer cannot be described by a path list.
    Failed,
}

thread_local! {
    static WATCH: RefCell<Watch> = const { RefCell::new(Watch::Idle) };
}

/// Start recording on this thread and discard any earlier recording.
pub fn start_watching() {
    WATCH.set(Watch::Active(HashMap::new()));
}

pub type Watched = HashMap<PathBuf, Presence>;

/// Add the record of another thread that worked on the same job.
pub fn join_watched(other: Option<Watched>) {
    WATCH.with_borrow_mut(|watch| {
        let Watch::Active(paths) = watch else { return };
        let agrees = other.is_some_and(|other| {
            other.into_iter().all(|(path, now)| {
                let known = paths.len();
                match paths.entry(path) {
                    Entry::Occupied(before) => *before.get() == now,
                    Entry::Vacant(entry) if known < MAX_PATHS => {
                        entry.insert(now);
                        true
                    }
                    Entry::Vacant(_) => false,
                }
            })
        });
        if !agrees {
            *watch = Watch::Failed;
        }
    });
}

/// Stop recording. `None` means that no complete record exists.
pub fn finish_watching() -> Option<Watched> {
    match WATCH.replace(Watch::Idle) {
        Watch::Active(paths) => Some(paths),
        Watch::Idle | Watch::Failed => None,
    }
}

/// Run publication checks that inspect this job's own destination.
pub(crate) fn unwatched<T>(run: impl FnOnce() -> T) -> T {
    let saved = WATCH.replace(Watch::Idle);
    let result = run();
    WATCH.set(saved);
    result
}

fn note<T>(path: &Path, result: io::Result<T>) -> io::Result<T> {
    WATCH.with_borrow_mut(|watch| {
        let Watch::Active(paths) = watch else { return };
        let presence = match &result {
            Ok(_) => Some(Presence::Present),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Some(Presence::Missing),
            Err(error) if error.kind() == io::ErrorKind::NotADirectory => {
                Some(Presence::NotADirectory)
            }
            Err(_) => None,
        };
        let agrees = match (presence, paths.get(path)) {
            (Some(now), Some(before)) => now == *before,
            (Some(now), None) if paths.len() < MAX_PATHS => {
                paths.insert(path.to_owned(), now);
                true
            }
            _ => false,
        };
        if !agrees {
            *watch = Watch::Failed;
        }
    });
    result
}

/// The subset of `std::fs` used to look up and read inputs.
pub(crate) mod disk {
    use super::note;
    use std::{
        fs, io,
        path::{Path, PathBuf},
    };

    pub fn canonicalize(path: impl AsRef<Path>) -> io::Result<PathBuf> {
        note(path.as_ref(), fs::canonicalize(&path))
    }
    pub fn metadata(path: impl AsRef<Path>) -> io::Result<fs::Metadata> {
        note(path.as_ref(), fs::metadata(&path))
    }
    pub fn symlink_metadata(path: impl AsRef<Path>) -> io::Result<fs::Metadata> {
        note(path.as_ref(), fs::symlink_metadata(&path))
    }
    pub fn read(path: impl AsRef<Path>) -> io::Result<Vec<u8>> {
        note(path.as_ref(), fs::read(&path))
    }
    pub fn read_to_string(path: impl AsRef<Path>) -> io::Result<String> {
        note(path.as_ref(), fs::read_to_string(&path))
    }

    pub struct File;
    impl File {
        pub fn open(path: impl AsRef<Path>) -> io::Result<fs::File> {
            note(path.as_ref(), fs::File::open(&path))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_answers_and_rejects_contradictions() {
        let root = std::env::temp_dir().join(format!("latech-watch-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let file = root.join("file");
        std::fs::write(&file, "text").unwrap();
        disk::metadata(&file).unwrap();
        assert_eq!(finish_watching(), None);

        start_watching();
        disk::read(&file).unwrap();
        disk::metadata(root.join("absent")).unwrap_err();
        disk::canonicalize(file.join("child")).unwrap_err();
        unwatched(|| disk::metadata(&root)).unwrap();
        let paths = finish_watching().unwrap();
        assert_eq!(paths.len(), 3);
        assert_eq!(paths[&file], Presence::Present);
        assert_eq!(paths[&root.join("absent")], Presence::Missing);
        assert_eq!(paths[&file.join("child")], Presence::NotADirectory);

        start_watching();
        disk::metadata(&file).unwrap();
        join_watched(Some(paths.clone()));
        assert_eq!(finish_watching(), Some(paths.clone()));
        start_watching();
        disk::metadata(&root).unwrap();
        join_watched(Some([(root.clone(), Presence::Missing)].into()));
        assert_eq!(finish_watching(), None);

        start_watching();
        disk::metadata(&file).unwrap();
        std::fs::remove_file(&file).unwrap();
        disk::metadata(&file).unwrap_err();
        assert_eq!(finish_watching(), None);
        std::fs::remove_dir(&root).unwrap();
    }
}
