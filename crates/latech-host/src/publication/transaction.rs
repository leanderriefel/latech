use super::{NEXT, PublicationError, Recovery, platform};
use crate::{output_identity, same_identity};
use std::{
    fs::{self, File, Metadata, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::Ordering,
    time::SystemTime,
};

pub(super) struct Destination {
    pub(super) requested: PathBuf,
    path: PathBuf,
    directory: Directory,
    original: Option<FileStamp>,
}

impl Destination {
    pub(super) fn new(requested: PathBuf, protected_as: &Path) -> Result<Self, String> {
        let (path, directory, original) = Self::inspect(&requested, protected_as)
            .map_err(|error| format!("cannot prepare output {}: {error}", requested.display()))?;
        Ok(Self {
            requested,
            path,
            directory,
            original,
        })
    }

    fn inspect(
        requested: &Path,
        protected_as: &Path,
    ) -> io::Result<(PathBuf, Directory, Option<FileStamp>)> {
        let absolute = std::path::absolute(requested)?;
        let name = absolute.as_os_str().as_encoded_bytes();
        if name.ends_with(b"/")
            || name.ends_with(b"/.")
            || (cfg!(windows) && (name.ends_with(b"\\") || name.ends_with(b"\\.")))
        {
            return Err(conflict("output path does not name a file"));
        }
        let leaf = absolute
            .file_name()
            .ok_or_else(|| conflict("output has no filename"))?;
        if cfg!(windows) && leaf.as_encoded_bytes().contains(&b':') {
            return Err(conflict("multi-file output requires an ordinary file name"));
        }
        let parent = absolute
            .parent()
            .ok_or_else(|| conflict("output has no parent"))?;
        let directory = Directory::new(parent)?;
        let path = directory.canonical.join(leaf);
        let original = current_file(&path)?;
        let identity = output_identity(&path).map_err(io::Error::other)?;
        if !same_identity(&identity, protected_as) {
            return Err(conflict("output no longer has the validated path identity"));
        }
        Ok((path, directory, original))
    }

    pub(super) fn original_id(&self) -> Option<platform::FileId> {
        self.original.and_then(|file| file.id)
    }

    fn check_original(&self) -> io::Result<()> {
        self.directory.check()?;
        match (self.original, current_file(&self.path)?) {
            (None, None) => Ok(()),
            (Some(expected), Some(found)) if expected.unchanged(found) => Ok(()),
            _ => Err(conflict("destination changed since validation")),
        }
    }

    fn move_to_sibling(&self, role: &str) -> io::Result<PathBuf> {
        for _ in 0..64 {
            self.directory.check()?;
            let sibling = self.directory.sibling(role);
            match platform::rename_vacant(&self.path, &sibling) {
                Ok(()) => return Ok(sibling),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
        Err(conflict(
            "could not allocate an unused output recovery name",
        ))
    }

    fn restore(&self, file: &Scratch, recovery: &mut Recovery) -> io::Result<()> {
        self.directory.check()?;
        let found = require_file(&file.path)?;
        if !file
            .stamp
            .is_some_and(|expected| expected.same_object(found) || expected.unchanged(found))
        {
            return Err(conflict("recovery file changed"));
        }
        #[cfg(not(windows))]
        if found.id.is_none() {
            return Err(conflict(
                "cannot confirm the recovery file identity for linking",
            ));
        }
        if let Some(path) = platform::restore_vacant(&file.path, &self.path)? {
            self.directory.check()?;
            if !found.same_object(require_file(&self.path)?) {
                return Err(conflict("recovery destination changed after linking"));
            }
            recovery.links.push(format!(
                "Recovery link retained at {} for {}.",
                path.display(),
                self.requested.display(),
            ));
        }
        Ok(())
    }
}

struct Directory {
    requested: PathBuf,
    canonical: PathBuf,
    id: Option<platform::FileId>,
    created: Option<SystemTime>,
}

impl Directory {
    fn new(requested: &Path) -> io::Result<Self> {
        let canonical = fs::canonicalize(requested)?;
        let (metadata, id) = platform::inspect(&canonical)?;
        if !metadata.is_dir() {
            return Err(conflict("output parent is not a directory"));
        }
        Ok(Self {
            requested: requested.to_owned(),
            canonical,
            id,
            created: metadata.created().ok(),
        })
    }

    fn check(&self) -> io::Result<()> {
        let canonical = fs::canonicalize(&self.requested)?;
        let (metadata, id) = platform::inspect(&canonical)?;
        if !same_identity(&canonical, &self.canonical)
            || !metadata.is_dir()
            || self.id != id
            || (id.is_none() && self.created != metadata.created().ok())
        {
            return Err(conflict("output directory changed since validation"));
        }
        Ok(())
    }

    fn sibling(&self, role: &str) -> PathBuf {
        self.canonical.join(format!(
            ".latech-output-{}-{}.{role}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed),
        ))
    }

    fn create_stage(&self) -> io::Result<(PathBuf, File)> {
        self.check()?;
        for _ in 0..64 {
            let path = self.sibling("stage");
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(file) => return Ok((path, file)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
        Err(conflict("could not allocate an output stage"))
    }
}

#[derive(Clone, Copy)]
struct FileStamp {
    id: Option<platform::FileId>,
    len: u64,
    modified: Option<SystemTime>,
    created: Option<SystemTime>,
    attributes: platform::FileAttributes,
}

impl FileStamp {
    fn new(metadata: &Metadata, id: Option<platform::FileId>) -> Self {
        Self {
            id,
            len: metadata.len(),
            modified: metadata.modified().ok(),
            created: metadata.created().ok(),
            attributes: platform::FileAttributes::from_metadata(metadata),
        }
    }

    fn same_object(self, found: Self) -> bool {
        self.id.is_some() && self.id == found.id
    }

    fn unchanged(self, found: Self) -> bool {
        self.id == found.id
            && (self.id.is_some() || self.created == found.created)
            && self.len == found.len
            && self.modified == found.modified
            && self.attributes == found.attributes
    }
}

fn current_file(path: &Path) -> io::Result<Option<FileStamp>> {
    match platform::inspect(path) {
        Ok((metadata, id)) if platform::is_regular(&metadata) => {
            Ok(Some(FileStamp::new(&metadata, id)))
        }
        Ok(_) => Err(conflict(
            "multi-file publication requires regular output files",
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn require_file(path: &Path) -> io::Result<FileStamp> {
    current_file(path)?.ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "file is missing"))
}

fn conflict(message: &'static str) -> io::Error {
    io::Error::other(message)
}

struct Scratch {
    path: PathBuf,
    stamp: Option<FileStamp>,
}

impl Scratch {
    fn discard(&self, directory: &Directory) -> io::Result<()> {
        directory.check()?;
        if let Some(found) = current_file(&self.path)? {
            if !self.stamp.is_some_and(|expected| expected.unchanged(found)) {
                return Err(conflict("temporary file changed"));
            }
            fs::remove_file(&self.path)?;
        }
        Ok(())
    }

    fn cleanup(&self, destination: &Destination, issues: &mut Vec<String>) {
        if let Err(error) = self.discard(&destination.directory) {
            issues.push(format!(
                "Could not remove {} for {}: {error}. The file was left for recovery.",
                self.path.display(),
                destination.requested.display(),
            ));
        }
    }
}

struct Entry<'a> {
    destination: Destination,
    bytes: &'a [u8],
    stage: Scratch,
    stage_handle: File,
    change: Change,
}

enum Change {
    Staged,
    OriginalMoved(Scratch),
    Installed(Option<Scratch>),
}

impl<'a> Entry<'a> {
    fn stage(
        destination: Destination,
        bytes: &'a [u8],
        issues: &mut Vec<String>,
    ) -> Result<Self, PublicationError> {
        let at = |error| PublicationError::at("stage", &destination.requested, error);
        destination.check_original().map_err(at)?;
        let (path, mut file) = destination.directory.create_stage().map_err(at)?;
        let write = file.write_all(bytes).and_then(|()| file.sync_all());
        let mut stage = Scratch { path, stamp: None };
        let held = platform::stage_handle(file, &stage.path).and_then(|held| {
            destination.directory.check()?;
            let found = require_file(&stage.path)?;
            if found.id != platform::identity(&held)? {
                return Err(conflict("staged output changed identity"));
            }
            stage.stamp = Some(found);
            Ok(held)
        });
        let stage_handle = match (write, held) {
            (Ok(()), Ok(held)) => held,
            (Err(error), _) | (_, Err(error)) => {
                stage.cleanup(&destination, issues);
                return Err(at(error));
            }
        };
        Ok(Self {
            destination,
            bytes,
            stage,
            stage_handle,
            change: Change::Staged,
        })
    }

    fn install(&mut self) -> Result<(), PublicationError> {
        let target = &self.destination;
        target
            .check_original()
            .map_err(|error| PublicationError::at("verify", &target.requested, error))?;
        if let Some(original) = target.original {
            let fail = |error| PublicationError::at("move previous", &target.requested, error);
            #[cfg(windows)]
            if original.attributes.is_readonly() {
                return Err(fail(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "previous output is read-only",
                )));
            }
            let path = target.move_to_sibling("original").map_err(fail)?;
            self.change = Change::OriginalMoved(Scratch { path, stamp: None });
            let Change::OriginalMoved(saved) = &mut self.change else {
                unreachable!("just recorded the saved original")
            };
            target.directory.check().map_err(fail)?;
            let found = require_file(&saved.path).map_err(fail)?;
            saved.stamp = Some(found);
            if !original.unchanged(found) {
                return Err(fail(conflict(
                    "destination changed while moving the previous output",
                )));
            }
        }
        let fail = |error| PublicationError::at("install", &target.requested, error);
        target.directory.check().map_err(fail)?;
        let found = require_file(&self.stage.path).map_err(fail)?;
        if !self
            .stage
            .stamp
            .is_some_and(|expected| expected.unchanged(found))
        {
            return Err(fail(conflict("staged output changed before installation")));
        }
        platform::rename_vacant(&self.stage.path, &target.path).map_err(fail)?;
        self.change = match std::mem::replace(&mut self.change, Change::Staged) {
            Change::Staged => Change::Installed(None),
            Change::OriginalMoved(saved) => Change::Installed(Some(saved)),
            Change::Installed(_) => unreachable!("an output is installed once"),
        };
        let found = require_file(&target.path).map_err(fail)?;
        if !self
            .stage
            .stamp
            .is_some_and(|expected| expected.unchanged(found))
        {
            return Err(fail(conflict("destination changed during installation")));
        }
        Ok(())
    }

    fn rollback(&self, recovery: &mut Recovery) {
        let target = &self.destination;
        match &self.change {
            Change::Staged => self.stage.cleanup(target, &mut recovery.issues),
            Change::OriginalMoved(saved) => {
                if let Err(error) = target.restore(saved, recovery) {
                    self.recovery_issue(error, &[saved], &mut recovery.issues);
                }
                self.stage.cleanup(target, &mut recovery.issues);
            }
            Change::Installed(saved) => self.rollback_install(saved.as_ref(), recovery),
        }
    }

    fn rollback_install(&self, saved: Option<&Scratch>, recovery: &mut Recovery) {
        let target = &self.destination;
        let mut captured = None;
        let result = (|| {
            target.directory.check()?;
            let Some(found) = current_file(&target.path)? else {
                return if saved.is_none() {
                    Ok(())
                } else {
                    Err(conflict("installed file was removed"))
                };
            };
            let expected = self
                .stage
                .stamp
                .expect("complete output has a stage observation");
            if platform::identity(&self.stage_handle)? != expected.id
                || !expected.same_object(found)
                || !expected.unchanged(found)
            {
                return Err(conflict(
                    "installed file was changed or its identity is uncertain",
                ));
            }

            let path = target.move_to_sibling("rollback")?;
            captured = Some(Scratch { path, stamp: None });
            let displaced = captured.as_mut().expect("just moved the destination");
            target.directory.check()?;
            let found = require_file(&displaced.path)?;
            displaced.stamp = Some(found);
            if let Err(error) = verify_payload(displaced, expected, self.bytes) {
                target.restore(displaced, recovery)?;
                captured = None;
                return Err(error);
            }
            if let Some(saved) = saved {
                target.restore(saved, recovery)?;
            } else if current_file(&target.path)?.is_some() {
                return Err(conflict("destination became occupied during recovery"));
            }
            Ok(())
        })();
        if let Err(error) = result {
            let retained = [saved, captured.as_ref()];
            let retained: Vec<_> = retained.into_iter().flatten().collect();
            self.recovery_issue(error, &retained, &mut recovery.issues);
        } else if let Some(displaced) = captured {
            displaced.cleanup(target, &mut recovery.issues);
        }
    }

    fn recovery_issue(&self, error: io::Error, retained: &[&Scratch], issues: &mut Vec<String>) {
        let mut message = format!(
            "Could not restore {}: {error}.",
            self.destination.requested.display()
        );
        for file in retained {
            use std::fmt::Write as _;
            let _ = write!(message, " Recovery file: {}.", file.path.display());
        }
        issues.push(message);
    }
}

fn verify_payload(file: &Scratch, expected: FileStamp, mut bytes: &[u8]) -> io::Result<()> {
    let changed = || conflict("a concurrent edit changed the installed output");
    let found = file.stamp.expect("captured file was inspected");
    if !expected.same_object(found) || !expected.unchanged(found) {
        return Err(changed());
    }
    let mut read = File::open(&file.path)?;
    if platform::identity(&read)? != expected.id {
        return Err(changed());
    }
    let mut buffer = [0; 16 * 1024];
    while !bytes.is_empty() {
        let count = buffer.len().min(bytes.len());
        let (next, remainder) = bytes.split_at(count);
        read.read_exact(&mut buffer[..count])?;
        if &buffer[..count] != next {
            return Err(changed());
        }
        bytes = remainder;
    }
    if read.read(&mut buffer[..1])? != 0 {
        return Err(changed());
    }
    Ok(())
}

pub(super) fn publish(
    payloads: Vec<(Destination, &[u8])>,
) -> Result<Vec<String>, PublicationError> {
    let mut entries = Vec::with_capacity(payloads.len());
    let mut recovery = Recovery::default();
    for (destination, bytes) in payloads {
        match Entry::stage(destination, bytes, &mut recovery.issues) {
            Ok(entry) => entries.push(entry),
            Err(mut failure) => {
                for entry in entries.iter().rev() {
                    entry.rollback(&mut recovery);
                }
                if !recovery.issues.is_empty() {
                    failure.recovery = Some(recovery);
                }
                return Err(failure);
            }
        }
    }

    for entry in &mut entries {
        if let Err(mut failure) = entry.install() {
            for entry in entries.iter().rev() {
                entry.rollback(&mut recovery);
            }
            failure.recovery = Some(recovery);
            return Err(failure);
        }
    }

    for entry in &entries {
        if let Change::Installed(Some(saved)) = &entry.change {
            saved.cleanup(&entry.destination, &mut recovery.issues);
        }
    }
    Ok(recovery.issues)
}
