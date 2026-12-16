use super::sha256::digest;
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

const HEADER: &[u8] = b"LTAUX\0\x01\0";
pub(super) const MAX_BYTES: usize = 8 * 1024 * 1024;

#[derive(Default, Clone)]
pub(super) struct Record(pub Vec<u8>);

impl Record {
    pub fn raw(&mut self, data: &[u8]) -> Option<()> {
        if data.len() > MAX_BYTES.saturating_sub(self.0.len()) {
            return None;
        }
        self.0.extend_from_slice(data);
        Some(())
    }
    pub fn number(&mut self, n: usize) -> Option<()> {
        self.raw(&u32::try_from(n).ok()?.to_le_bytes())
    }
    pub fn bytes(&mut self, value: &[u8]) -> Option<()> {
        self.number(value.len())?;
        self.raw(value)
    }
    pub fn text(&mut self, value: &str) -> Option<()> {
        self.bytes(value.as_bytes())
    }
    pub fn content(&mut self, data: &[u8]) -> Option<()> {
        self.number(data.len())?;
        self.raw(&digest(data))
    }
    pub fn disk(&mut self, path: &Path) -> Option<()> {
        let metadata = match path.symlink_metadata() {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return self.raw(&[0]),
            Ok(metadata) if metadata.is_file() => metadata,
            _ => return None,
        };
        self.raw(&[1])?;
        self.identity(&metadata)?;
        self.content(&bounded_read(path, 32 * 1024 * 1024)?)
    }
    pub fn identity(&mut self, meta: &fs::Metadata) -> Option<()> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            self.raw(&meta.dev().to_le_bytes())?;
            self.raw(&meta.ino().to_le_bytes())?;
            self.raw(&meta.mode().to_le_bytes())?;
            self.raw(&meta.uid().to_le_bytes())?;
            self.raw(&meta.gid().to_le_bytes())?;
        }
        self.raw(&meta.len().to_le_bytes())
    }
}

pub(super) struct Reader<'a>(pub &'a [u8]);
impl<'a> Reader<'a> {
    pub fn raw(&mut self, n: usize) -> Option<&'a [u8]> {
        self.0.split_off(..n)
    }
    pub fn number(&mut self) -> Option<usize> {
        Some(u32::from_le_bytes(self.raw(4)?.try_into().ok()?) as usize)
    }
    pub fn bytes(&mut self) -> Option<&'a [u8]> {
        let n = self.number()?;
        self.raw(n)
    }
    pub fn text(&mut self) -> Option<&'a str> {
        std::str::from_utf8(self.bytes()?).ok()
    }
}

fn bounded_read(path: &Path, limit: usize) -> Option<Vec<u8>> {
    let file = fs::File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > limit as u64 {
        return None;
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(limit as u64 + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 == meta.len()).then_some(bytes)
}

pub(super) struct Store {
    path: PathBuf,
    key: [u8; 32],
}

#[cfg(target_os = "linux")]
fn private(meta: &fs::Metadata, mask: u32) -> bool {
    use std::os::unix::fs::MetadataExt;
    meta.mode() & mask == 0 && fs::metadata("/proc/self").is_ok_and(|me| me.uid() == meta.uid())
}

impl Store {
    #[cfg(target_os = "linux")]
    pub fn open(root: PathBuf, input: &str, key: [u8; 32]) -> Option<Self> {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&root)
            .ok()?;
        let meta = root.symlink_metadata().ok()?;
        if !meta.is_dir() || !private(&meta, 0o022) {
            return None;
        }
        let dir = root.join("build");
        match fs::DirBuilder::new().mode(0o700).create(&dir) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return None,
            _ => {}
        }
        let meta = dir.symlink_metadata().ok()?;
        if !meta.is_dir() || !private(&meta, 0o077) {
            return None;
        }
        // Direct mapping bounds the number of entries even with concurrent writers.
        let slot = digest(input.as_bytes())[0] % 64;
        Some(Self {
            path: dir.join(format!("{slot:02}.aux-cache")),
            key,
        })
    }

    #[cfg(not(target_os = "linux"))]
    pub fn open(_: PathBuf, _: &str, _: [u8; 32]) -> Option<Self> {
        None
    }

    pub fn read(&self) -> Option<Vec<u8>> {
        let meta = self.path.symlink_metadata().ok()?;
        if !meta.is_file() {
            return None;
        }
        #[cfg(target_os = "linux")]
        if !private(&meta, 0o077) {
            return None;
        }
        let mut bytes = bounded_read(&self.path, MAX_BYTES)?;
        let (body, checksum) = bytes.split_last_chunk::<32>()?;
        if !body.starts_with(HEADER)
            || body.get(HEADER.len()..)?.get(..32)? != self.key
            || digest(body) != *checksum
        {
            return None;
        }
        bytes.truncate(bytes.len() - 32);
        bytes.drain(..HEADER.len() + 32);
        Some(bytes)
    }

    pub fn save(&self, data: &[u8]) -> Option<()> {
        let mut entry = Record::default();
        entry.raw(HEADER)?;
        entry.raw(&self.key)?;
        entry.raw(data)?;
        entry.raw(&digest(&entry.0))?;
        let temporary = self
            .path
            .with_extension(format!("{}.tmp", std::process::id()));
        let mut options = fs::OpenOptions::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.write(true).create_new(true).open(&temporary).ok()?;
        let result = file.write_all(&entry.0).and_then(|_| file.sync_all());
        drop(file);
        if result
            .and_then(|_| fs::rename(&temporary, &self.path))
            .is_err()
        {
            let _ = fs::remove_file(temporary);
            return None;
        }
        Some(())
    }
}
