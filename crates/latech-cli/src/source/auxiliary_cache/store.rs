use super::sha256::digest;
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

const HEADER: &[u8] = b"LTAUX\0\x03\0";
const MAX_RESULT_BYTES: usize = 32 * 1024 * 1024;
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
    /// Variables that change the messages or files of a document job.
    pub fn environment(&mut self) -> Option<()> {
        let width = std::env::var_os("max_print_line");
        self.raw(&[width.is_some() as u8])?;
        self.bytes(width.unwrap_or_default().as_encoded_bytes())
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    History,
    Preamble,
    Result,
    Forecast,
}

pub(super) struct Store {
    path: PathBuf,
    pub key: [u8; 32],
    kind: Kind,
    limit: usize,
    header: &'static [u8],
}

#[cfg(target_os = "linux")]
fn private(meta: &fs::Metadata, mask: u32) -> bool {
    use std::os::unix::fs::MetadataExt;
    meta.mode() & mask == 0 && fs::metadata("/proc/self").is_ok_and(|me| me.uid() == meta.uid())
}

impl Store {
    #[cfg(target_os = "linux")]
    pub fn open(root: PathBuf, input: &str, key: [u8; 32], kind: Kind) -> Option<Self> {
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
        let (name, extension, slots, limit, header) = match kind {
            Kind::Preamble => (
                "preamble",
                "checkpoint",
                16,
                96 * 1024 * 1024,
                b"LTPRE\0\x01\0" as &[u8],
            ),
            Kind::History => ("build", "aux-cache", 64, MAX_BYTES, HEADER),
            Kind::Result => (
                "result",
                "pdf-cache",
                32,
                MAX_RESULT_BYTES,
                b"LTRES\0\x01\0" as &[u8],
            ),
            Kind::Forecast => (
                "forecast",
                "aux-cache",
                64,
                MAX_BYTES,
                b"LTFOR\0\x01\0" as &[u8],
            ),
        };
        let dir = root.join(name);
        match fs::DirBuilder::new().mode(0o700).create(&dir) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return None,
            _ => {}
        }
        let meta = dir.symlink_metadata().ok()?;
        if !meta.is_dir() || !private(&meta, 0o077) {
            return None;
        }
        // Direct mapping bounds the number of entries even with concurrent writers.
        let slot = digest(input.as_bytes())[0] % slots;
        Some(Self {
            path: dir.join(format!("{slot:02}.{extension}")),
            kind,
            limit,
            header,
            key,
        })
    }

    #[cfg(not(target_os = "linux"))]
    pub fn open(_: PathBuf, _: &str, _: [u8; 32], _: Kind) -> Option<Self> {
        None
    }

    fn checksum(&self, body: &[u8]) -> Option<[u8; 32]> {
        // Checkpoint payloads have their own bounded, checksummed envelope.
        // Bind the key, journal and that complete header together.
        let protected = if self.kind != Kind::Preamble {
            body
        } else {
            let mut reader = Reader(body);
            reader.raw(self.header.len() + 32)?;
            reader.bytes()?;
            reader.raw(latech_core::TexPreamble::CHECKPOINT_HEADER_BYTES)?;
            &body[..body.len() - reader.0.len()]
        };
        Some(digest(protected))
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
        let mut bytes = bounded_read(&self.path, self.limit)?;
        let (body, checksum) = bytes.split_last_chunk::<32>()?;
        if !body.starts_with(self.header)
            || body.get(HEADER.len()..)?.get(..32)? != self.key
            || self.checksum(body)? != *checksum
        {
            return None;
        }
        bytes.truncate(bytes.len() - 32);
        bytes.drain(..HEADER.len() + 32);
        Some(bytes)
    }

    pub fn save(&self, data: &[u8]) -> Option<()> {
        self.write(data, &[])
    }

    pub fn save_checkpoint(&self, journal: &[u8], state: &[u8]) -> Option<()> {
        self.write(journal, state)
    }

    pub fn save_result(&self, manifest: &[u8], pdf: &[u8]) -> Option<()> {
        if pdf.len() > self.limit {
            return None;
        }
        self.write(&[manifest, pdf].concat(), &[])
    }

    // A crash can leave an incomplete entry under its final name. The checksum
    // turns that into a miss, so saving does not wait for the disk.
    fn write(&self, data: &[u8], state: &[u8]) -> Option<()> {
        let size = data
            .len()
            .checked_add(HEADER.len() + 64)?
            .checked_add(state.len())?;
        if size > self.limit {
            return None;
        }
        let mut entry = Vec::with_capacity(
            data.len() + HEADER.len() + 32 + latech_core::TexPreamble::CHECKPOINT_HEADER_BYTES,
        );
        entry.extend_from_slice(self.header);
        entry.extend_from_slice(&self.key);
        entry.extend_from_slice(data);
        let payload = if state.is_empty() {
            state
        } else {
            let (header, payload) =
                state.split_at_checked(latech_core::TexPreamble::CHECKPOINT_HEADER_BYTES)?;
            entry.extend_from_slice(header);
            payload
        };
        let checksum = self.checksum(&entry)?;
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
        let result = file
            .write_all(&entry)
            .and_then(|_| file.write_all(payload))
            .and_then(|_| file.write_all(&checksum));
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
