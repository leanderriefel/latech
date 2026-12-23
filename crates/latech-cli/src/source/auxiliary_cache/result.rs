//! Published results of unchanged builds.
//!
//! An entry holds the PDF, the messages and the identity of every path the
//! build consulted, including paths that were absent. Linux updates a file's
//! ctime on each change and offers no call to set it, so a matching identity
//! implies matching bytes. A reused result starts no engine and reads no format.

use super::{
    CreationDate, Forecasts, Timestamp,
    sha256::digest,
    store::{Kind, Reader, Record, Store},
};
use crate::{
    source::{Config, Initialized, Target, build::Stock},
    texmf::TreePaths,
    transcript::{self, Transcript},
};
use latech_core::{JobClock, TexFormat};
use latech_host::Presence;
use latech_pdf::SourceBackend;
use std::{
    collections::{BTreeMap, HashMap},
    env,
    ffi::OsStr,
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const MISSING: u8 = 0;
const NOT_A_DIRECTORY: u8 = 1;
const PLAIN: u8 = 2;
const LINK: u8 = 3;

/// Kernel timestamps advance in ticks of up to 10 ms.
const TICK: Duration = Duration::from_millis(50);
/// Some filesystems store whole or even seconds.
const COARSE_TICK: Duration = Duration::from_secs(3);

pub(in crate::source) struct Results {
    store: Store,
    started: SystemTime,
    output: PathBuf,
}

impl Results {
    /// Start recording if this configuration can reuse a finished build.
    pub fn open(
        config: &Config,
        paths: &TreePaths,
        stock: Option<&Stock>,
    ) -> Option<(Self, Forecasts)> {
        if !cfg!(target_os = "linux")
            || !config.build
            || config.fresh
            || config.verbose
            || config.interaction.is_some()
            || config.passes.bibtex
            || config.passes.biber
            || env::var_os("LATECH_BUILD_CACHE")? != "1"
            || !matches!(&config.target, Target::Pdf(p) if matches!(p.backend, SourceBackend::Native))
        {
            return None;
        }
        let started = SystemTime::now();
        let root = crate::texmf::cache_root()?;
        let format = match stock {
            Some(stock) => stock.cache_file()?,
            None => config.format.as_deref()?,
        };
        let input = config.input.canonicalize().ok()?;
        let mut key = Record::default();
        key.text(env!("CARGO_PKG_VERSION"))?;
        key.text(TexFormat::producer_id())?;
        key.text(env::consts::ARCH)?;
        for path in [&env::current_dir().ok()?, &config.input, &input] {
            key.path(path)?;
        }
        key.path(format)?;
        key.raw(&[stock.is_some() as u8])?;
        key.raw(&paths.identity().to_le_bytes())?;
        key.number(config.limits.tokens?)?;
        key.environment()?;
        // Every option, including the output path, search roots and grants.
        key.number(env::args_os().skip(1).len())?;
        for arg in env::args_os().skip(1) {
            key.bytes(arg.as_encoded_bytes())?;
        }
        let key = digest(&key.0);
        let input = input.to_str()?;
        let forecasts = Store::open(root.clone(), input, key, Kind::Forecast)?;
        let store = Store::open(root, input, key, Kind::Result)?;
        let output = std::path::absolute(&config.output).ok()?;
        latech_host::start_watching();
        transcript::start();
        let results = Self {
            store,
            started,
            output,
        };
        Some((results, Forecasts::new(forecasts)))
    }

    /// Publish the stored PDF if nothing the build consulted has changed.
    pub fn reuse(&self, started: Option<Instant>) -> Option<()> {
        let bytes = self.store.read()?;
        let mut reader = Reader(&bytes);
        let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
        let clock = JobClock::from_unix_seconds(now.as_secs()).ok()?;
        for value in [clock.year(), clock.month(), clock.day(), clock.time()] {
            let required = i64::from_le_bytes(reader.raw(8)?.try_into().ok()?);
            if required != -1 && required != value {
                return None;
            }
        }
        let checked = Instant::now();
        let paths = check(&mut reader)?;
        if resolved_parent(&self.output)?
            .as_os_str()
            .as_encoded_bytes()
            != reader.bytes()?
        {
            return None;
        }
        // Only an unshared ordinary file can be replaced without knowing
        // which inputs it might alias.
        match self.output.symlink_metadata() {
            Ok(meta) if meta.is_file() && links(&meta) == 1 => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            _ => return None,
        }
        let messages = Transcript {
            stderr: reader.text()?.to_owned(),
            stdout: reader.text()?.to_owned(),
        };
        let checked = checked.elapsed();
        latech_host::write_output(&self.output, reader.0).ok()?;
        eprint!("{}", messages.stderr);
        if let Some(started) = started {
            eprintln!(
                "Build result reused, {paths} paths checked in {:.2} ms, build total {:.2} ms",
                checked.as_secs_f64() * 1000.,
                started.elapsed().as_secs_f64() * 1000.
            );
        }
        print!("{}", messages.stdout);
        Some(())
    }

    /// Store a published build. Its messages have already been printed.
    #[allow(clippy::too_many_arguments)]
    pub fn save(
        self,
        config: &Config,
        paths: &TreePaths,
        stock: Option<&Stock>,
        init: &Initialized,
        dependency: Timestamp,
        pdf: &[u8],
        timings: bool,
    ) -> Option<()> {
        let start = Instant::now();
        let mut watched = latech_host::finish_watching()?;
        let messages = transcript::finish()?;
        // Only the stock kernel is known to store its startup date without
        // acting on it. Another format could branch on the date in \everyjob.
        let usable = match dependency.date {
            CreationDate::Unread => true,
            CreationDate::Startup(_) => stock.is_some(),
            CreationDate::Exact => false,
        };
        if !usable {
            return None;
        }
        let mut present = |path: &Path| {
            // A lookup may already have found this path absent.
            *watched.entry(path.to_owned()).or_insert(Presence::Present) == Presence::Present
        };
        let mut complete = present(&env::current_exe().ok()?)
            && present(&config.input)
            && present(Path::new(&init.format_input.as_ref()?.0));
        for root in &config.roots {
            complete &= present(root);
        }
        for root in paths.paths() {
            complete &= present(root) && present(&root.join("ls-R"));
        }
        if let Some(stock) = stock {
            for path in stock.inputs(init.format.source_map()) {
                complete &= present(path);
            }
        }
        let parent = resolved_parent(&self.output)?;
        if !complete {
            return None;
        }
        let mut entry = Record::default();
        for register in dependency.registers {
            entry.raw(&register.unwrap_or(-1).to_le_bytes())?;
        }
        self.write_paths(&mut entry, watched, &parent.join(self.output.file_name()?))?;
        entry.path(&parent)?;
        entry.text(&messages.stderr)?;
        entry.text(&messages.stdout)?;
        self.store.save_result(&entry.0, pdf)?;
        if timings {
            eprintln!(
                "Build result saved in {:.2} ms",
                start.elapsed().as_secs_f64() * 1000.
            );
        }
        Some(())
    }

    fn write_paths(
        &self,
        out: &mut Record,
        paths: HashMap<PathBuf, Presence>,
        output: &Path,
    ) -> Option<()> {
        let mut parents = BTreeMap::new();
        let mut entries = Record::default();
        let count = paths.len();
        for (path, presence) in paths {
            let path = std::path::absolute(path).ok()?;
            if path.file_name() == output.file_name()
                && resolved_parent(&path).as_deref() == output.parent()
            {
                return None;
            }
            entries.path(&path)?;
            match (presence, path.symlink_metadata()) {
                (Presence::Missing, Err(e)) if e.kind() == io::ErrorKind::NotFound => {
                    entries.raw(&[MISSING])?;
                }
                (Presence::NotADirectory, Err(e)) if e.kind() == io::ErrorKind::NotADirectory => {
                    entries.raw(&[NOT_A_DIRECTORY])?;
                }
                (Presence::Present, Ok(meta)) => {
                    let link = meta.is_symlink();
                    entries.raw(&[if link { LINK } else { PLAIN }])?;
                    self.settled(&meta)?;
                    entries.raw(&stamp(&meta)?)?;
                    if link {
                        let target = path.metadata().ok()?;
                        self.settled(&target)?;
                        entries.raw(&stamp(&target)?)?;
                        entries.path(&path.canonicalize().ok()?)?;
                    } else if let Some(parent) = path.parent()
                        && !parents.contains_key(parent)
                    {
                        parents.insert(parent.to_owned(), parent.canonicalize().ok()?);
                    }
                }
                _ => return None,
            }
        }
        out.number(parents.len())?;
        for (path, canonical) in &parents {
            out.path(path)?;
            out.path(canonical)?;
        }
        out.number(count)?;
        out.raw(&entries.0)
    }

    /// A file changed during the build, or so shortly before it that a later
    /// change could share its timestamp, has no usable identity.
    fn settled(&self, meta: &fs::Metadata) -> Option<()> {
        if !meta.is_file() {
            return Some(());
        }
        let (seconds, nanos) = changed(meta)?;
        let slack = if nanos == 0 { COARSE_TICK } else { TICK };
        let changed = UNIX_EPOCH + Duration::new(seconds, nanos);
        (changed.checked_add(slack)? < self.started).then_some(())
    }
}

fn check(reader: &mut Reader<'_>) -> Option<usize> {
    for _ in 0..reader.number()? {
        let path = reader.path()?;
        let expected = reader.path()?;
        if path.canonicalize().ok()? != expected {
            return None;
        }
    }
    let count = reader.number()?;
    for _ in 0..count {
        let path = reader.path()?;
        let kind = reader.raw(1)?[0];
        let current = path.symlink_metadata();
        let same = match kind {
            MISSING => matches!(current, Err(e) if e.kind() == io::ErrorKind::NotFound),
            NOT_A_DIRECTORY => {
                matches!(current, Err(e) if e.kind() == io::ErrorKind::NotADirectory)
            }
            PLAIN => stamp(&current.ok()?)? == reader.raw(STAMP)?,
            LINK => {
                stamp(&current.ok()?)? == reader.raw(STAMP)?
                    && stamp(&path.metadata().ok()?)? == reader.raw(STAMP)?
                    && path.canonicalize().ok()? == reader.path()?
            }
            _ => false,
        };
        if !same {
            return None;
        }
    }
    Some(count)
}

fn resolved_parent(path: &Path) -> Option<PathBuf> {
    path.parent()?.canonicalize().ok()
}

const STAMP: usize = 80;

#[cfg(unix)]
fn stamp(meta: &fs::Metadata) -> Option<[u8; STAMP]> {
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    let kind = meta.file_type();
    // A directory's times follow its other entries. Lookups in it are listed
    // separately. The null device changes its times on every write.
    let null = kind.is_char_device() && meta.rdev() == NULL_DEVICE;
    let timed = meta.is_file() || meta.is_symlink();
    if !timed && !meta.is_dir() && !null {
        return None;
    }
    let mut out = [0; STAMP];
    let (words, _) = out.as_chunks_mut::<8>();
    let fields = [
        meta.dev(),
        meta.ino(),
        u64::from(meta.mode()),
        u64::from(meta.uid()) << 32 | u64::from(meta.gid()),
        if null { meta.rdev() } else { 0 },
    ];
    for (word, field) in words.iter_mut().zip(fields) {
        *word = field.to_le_bytes();
    }
    if timed {
        words[5] = meta.size().to_le_bytes();
        for (word, field) in words[6..].iter_mut().zip([
            meta.mtime(),
            meta.mtime_nsec(),
            meta.ctime(),
            meta.ctime_nsec(),
        ]) {
            *word = field.to_le_bytes();
        }
    }
    Some(out)
}

/// Linux `makedev(1, 3)`.
#[cfg(unix)]
const NULL_DEVICE: u64 = 0x103;

#[cfg(unix)]
fn changed(meta: &fs::Metadata) -> Option<(u64, u32)> {
    use std::os::unix::fs::MetadataExt;
    Some((
        meta.ctime().try_into().ok()?,
        meta.ctime_nsec().try_into().ok()?,
    ))
}

#[cfg(unix)]
fn links(meta: &fs::Metadata) -> u64 {
    std::os::unix::fs::MetadataExt::nlink(meta)
}

#[cfg(not(unix))]
fn stamp(_: &fs::Metadata) -> Option<[u8; STAMP]> {
    None
}
#[cfg(not(unix))]
fn changed(_: &fs::Metadata) -> Option<(u64, u32)> {
    None
}
#[cfg(not(unix))]
fn links(_: &fs::Metadata) -> u64 {
    0
}

impl Record {
    fn path(&mut self, path: &Path) -> Option<()> {
        self.bytes(path.as_os_str().as_encoded_bytes())
    }
}

impl<'a> Reader<'a> {
    fn path(&mut self) -> Option<&'a Path> {
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            Some(Path::new(OsStr::from_bytes(self.bytes()?)))
        }
        #[cfg(not(unix))]
        {
            Some(Path::new(OsStr::new(self.text()?)))
        }
    }
}
