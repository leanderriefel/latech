use super::{
    FileIndex, HEADER, MAX_DIRECTORIES, MAX_ENTRIES, MAX_PATH_BYTES, TexLiveTree, add_directory,
    component, namespace, plain_name, relative_path,
};
use std::{
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    io::Read,
    path::{Path, PathBuf},
};

const MAGIC: &[u8] = b"LTLSR\x01";
const DIRECTORY: u16 = 1 << 15;
const INDEXED: u16 = 1 << 14;
const MAX_RECORD_BYTES: usize = 2 * (MAX_DIRECTORIES + MAX_ENTRIES);

// Each nonblank row is a tagged length into the live database. No paths,
// bucket chains or filesystem observations come from the cache.
pub(super) struct Index {
    path: PathBuf,
    bytes: Vec<u8>,
}

fn digest(value: impl Hash) -> u64 {
    let mut hash = DefaultHasher::new();
    value.hash(&mut hash);
    hash.finish()
}

impl Index {
    pub(super) fn new(dir: &Path, root: &Path, len: usize, digest_ls_r: u64) -> Option<Self> {
        let dir = dir.join("texmf");
        if !dir.exists() {
            let mut builder = fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            builder.recursive(true).create(&dir).ok()?;
        }
        let meta = dir.symlink_metadata().ok()?;
        if !meta.is_dir() {
            return None;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if meta.permissions().mode() & 0o077 != 0 {
                return None;
            }
        }
        let path = dir.join(format!("ls-R-{:016x}.idx", digest(root)));
        let mut bytes = MAGIC.to_vec();
        bytes.extend_from_slice(&digest((env!("CARGO_PKG_VERSION"), root)).to_le_bytes());
        bytes.extend_from_slice(&(len as u32).to_le_bytes());
        bytes.extend_from_slice(&digest_ls_r.to_le_bytes());
        Some(Self { path, bytes })
    }

    pub(super) fn directory(&mut self, line: &str) {
        self.bytes
            .extend_from_slice(&(DIRECTORY | line.len() as u16).to_le_bytes());
    }

    pub(super) fn filename(&mut self, line: &str, indexed: bool) {
        let kind = if indexed { INDEXED } else { 0 };
        self.bytes
            .extend_from_slice(&(kind | line.len() as u16).to_le_bytes());
    }

    pub(super) fn save(mut self) {
        let checksum = digest(&self.bytes);
        self.bytes.extend_from_slice(&checksum.to_le_bytes());
        let _ = crate::publication::write_private(&self.path, &self.bytes);
    }

    pub(super) fn load(&self, root: &Path, source: &str) -> Option<TexLiveTree> {
        let meta = self.path.symlink_metadata().ok()?;
        let limit = self.bytes.len() + MAX_RECORD_BYTES.min(source.len()) + 8;
        if !meta.is_file() || meta.len() > limit as u64 {
            return None;
        }
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(meta.len() as usize + 1).ok()?;
        fs::File::open(&self.path)
            .ok()?
            .take(meta.len() + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() as u64 != meta.len() {
            return None;
        }
        let (payload, checksum) = bytes.split_last_chunk::<8>()?;
        let records = payload.strip_prefix(self.bytes.as_slice())?;
        if records.len() % 2 != 0 || digest(payload) != u64::from_le_bytes(*checksum) {
            return None;
        }
        Self::decode(root, source, records)
    }

    fn decode(root: &Path, source: &str, records: &[u8]) -> Option<TexLiveTree> {
        let mut rest = source.strip_prefix(HEADER)?;
        let mut directories = Vec::new();
        let mut files = FileIndex::new(source.len());
        files
            .entries
            .try_reserve_exact((records.len() / 2).min(MAX_ENTRIES))
            .ok()?;
        let mut current = None;
        let mut sections = 0;
        let mut entries = 0;
        for pair in records.chunks_exact(2) {
            let record = u16::from_le_bytes([pair[0], pair[1]]);
            let len = (record & !(DIRECTORY | INDEXED)) as usize;
            if len == 0 || len > MAX_PATH_BYTES {
                return None;
            }
            rest = skip_newlines(rest)?;
            let (line, tail) = rest.split_at_checked(len)?;
            rest = tail;
            if record & DIRECTORY != 0 {
                let path = if line == ".:" {
                    ""
                } else {
                    line.strip_prefix("./")?.strip_suffix(':')?
                };
                sections += 1;
                if record & INDEXED != 0
                    || sections > MAX_DIRECTORIES
                    || (!path.is_empty() && !relative_path(path))
                {
                    return None;
                }
                let id = add_directory(&mut directories, path, namespace);
                current = Some((path.len(), id));
            } else {
                let (prefix, id) = current?;
                entries += 1;
                if entries > MAX_ENTRIES
                    || prefix + 1 + len > MAX_PATH_BYTES
                    || (!plain_name(line) && !component(line))
                {
                    return None;
                }
                let indexed = id.filter(|&id| directories[id as usize].namespace.indexes(line));
                if indexed.is_some() != (record & INDEXED != 0) {
                    return None;
                }
                if let Some(id) = indexed {
                    files.insert(line, id, &directories).ok()?;
                }
            }
        }
        if sections == 0 || (!rest.is_empty() && !skip_newlines(rest)?.is_empty()) {
            return None;
        }
        Some(TexLiveTree::parsed(
            root.to_owned(),
            directories,
            files,
            source.len(),
            sections,
            entries,
        ))
    }
}

fn skip_newlines(mut rest: &str) -> Option<&str> {
    let original = rest;
    while let Some(tail) = rest
        .strip_prefix('\n')
        .or_else(|| rest.strip_prefix("\r\n"))
    {
        rest = tail;
    }
    (rest.len() < original.len()).then_some(rest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::texmf::TreeInputKind;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Tree(PathBuf);

    impl Tree {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let dir = std::env::temp_dir().join(format!(
                "latech-index-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&dir).unwrap();
            Self(dir.canonicalize().unwrap())
        }

        fn write(&self, rows: &str) {
            fs::write(self.0.join("ls-R"), format!("{HEADER}\n{rows}")).unwrap();
        }

        fn load(&self, ordered: bool) -> Result<TexLiveTree, String> {
            TexLiveTree::from_cached_directory(
                &self.0,
                ordered,
                &self.0.join("cache"),
                &mut DefaultHasher::new(),
            )
        }

        fn index(&self) -> Index {
            let bytes = fs::read(self.0.join("ls-R")).unwrap();
            Index::new(&self.0.join("cache"), &self.0, bytes.len(), digest(&bytes)).unwrap()
        }
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn cached_order_case_and_live_candidates() {
        let t = Tree::new();
        t.write(".:\r\n\n./tex/latex/b:\r\nX.tex\r\nx.tex\r\nx.tex\r\n./tex/latex/a:\nx.tex\n./tex/latex/b:\nx.tex\n./tex/generic:\nx.tex\np.png\n./fonts/tfm:\nx.tfm\n./fonts/vf:\nx.vf\nx.tex\n./doc:\nignored.tex");
        t.load(false).unwrap();
        let source = fs::read_to_string(t.0.join("ls-R")).unwrap();
        let hit = t.index().load(&t.0, &source).unwrap();
        let parsed = TexLiveTree::from_directory(&t.0).unwrap();
        for name in ["x.tex", "X.tex", "x.tfm", "p.png", "x.vf", "ignored.tex"] {
            assert!(
                hit.files
                    .directories(name)
                    .eq(parsed.files.directories(name))
            );
        }
        assert!(hit.files.directories("x.tex").eq([0, 1, 3]));
        assert!(hit.files.directories("X.tex").eq([0]));
        let ordered = t.load(true).unwrap();
        let lookup = || ordered.resolve("x.tex", TreeInputKind::Text).unwrap();
        assert_eq!(lookup(), None);
        let b = t.0.join("tex/latex/b/x.tex");
        let a = t.0.join("tex/latex/a/x.tex");
        for file in [&a, &b] {
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, "input").unwrap();
        }
        assert_eq!(lookup().as_ref(), Some(&b));
        assert_eq!(
            hit.resolve("x.tex", TreeInputKind::Text),
            parsed.resolve("x.tex", TreeInputKind::Text)
        );
        assert!(hit.resolve("x.tex", TreeInputKind::Text).is_err());
        fs::remove_file(b).unwrap();
        assert_eq!(lookup(), Some(a));
        fs::remove_file(t.0.join("ls-R")).unwrap();
        assert_eq!(t.load(true).err(), TexLiveTree::from_directory(&t.0).err());
    }

    #[test]
    fn corrupt_truncated_and_forged_records_are_replaced() {
        let t = Tree::new();
        t.write("./tex/latex:\nx.tex\n");
        t.load(false).unwrap();
        let index = t.index();
        let bytes = fs::read(&index.path).unwrap();
        let source = fs::read_to_string(t.0.join("ls-R")).unwrap();
        for end in [0, index.bytes.len(), bytes.len() - 1] {
            fs::write(&index.path, &bytes[..end]).unwrap();
            assert!(index.load(&t.0, &source).is_none());
            assert!(t.load(false).unwrap().files.directories("x.tex").eq([0]));
        }
        for pos in [
            0,
            MAGIC.len() - 1,
            index.bytes.len(),
            bytes.len() - 9,
            bytes.len() - 1,
        ] {
            let mut damaged = bytes.clone();
            damaged[pos] ^= 0x40;
            if pos < bytes.len() - 8 {
                let (payload, checksum) = damaged.split_at_mut(bytes.len() - 8);
                checksum.copy_from_slice(&digest(&*payload).to_le_bytes());
            }
            fs::write(&index.path, damaged).unwrap();
            assert!(index.load(&t.0, &source).is_none());
            t.load(false).unwrap();
            assert_eq!(fs::read(&index.path).unwrap(), bytes);
        }
        fs::File::create(&index.path)
            .unwrap()
            .set_len(MAX_RECORD_BYTES as u64 + 100)
            .unwrap();
        assert!(index.load(&t.0, &source).is_none());
        t.load(false).unwrap();
        assert_eq!(fs::read(&index.path).unwrap(), bytes);
    }

    #[test]
    fn same_length_and_timestamp_changes_and_invalid_databases() {
        let t = Tree::new();
        t.write("./tex/latex:\nx.tex\n");
        let database = t.0.join("ls-R");
        let modified = database.metadata().unwrap().modified().unwrap();
        t.load(false).unwrap();
        let old = t.index();
        t.write("./tex/latex:\ny.tex\n");
        fs::File::options()
            .write(true)
            .open(&database)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        assert_ne!(old.bytes, t.index().bytes);
        let updated = t.load(false).unwrap();
        assert!(updated.files.directories("y.tex").eq([0]));
        assert!(updated.files.directories("x.tex").next().is_none());
        for rows in [
            "./tex/latex:\n../xy\n",
            "./tex/latex:\nx:tex\n",
            "a.tex\n",
            "./../:\nx.tex\n",
            "",
        ] {
            t.write(rows);
            let expected = TexLiveTree::from_directory(&t.0).err().unwrap();
            assert_eq!(t.load(false).err(), Some(expected));
        }
    }

    #[test]
    fn unusable_cache_does_not_change_results() {
        let t = Tree::new();
        t.write("./tex/latex:\nx.tex\n");
        let cache = t.0.join("cache");
        fs::write(&cache, "occupied").unwrap();
        assert!(t.load(false).unwrap().files.directories("x.tex").eq([0]));
        assert_eq!(fs::read_to_string(&cache).unwrap(), "occupied");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::remove_file(cache).unwrap();
            t.load(false).unwrap();
            let index = t.index();
            assert_eq!(
                index.path.metadata().unwrap().permissions().mode() & 0o777,
                0o600
            );
            let dir = index.path.parent().unwrap();
            assert_eq!(dir.metadata().unwrap().permissions().mode() & 0o777, 0o700);
            fs::remove_file(&index.path).unwrap();
            fs::set_permissions(dir, fs::Permissions::from_mode(0o755)).unwrap();
            assert!(t.load(false).unwrap().files.directories("x.tex").eq([0]));
            assert!(!index.path.exists());
        }
    }
}
