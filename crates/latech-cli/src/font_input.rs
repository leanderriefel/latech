use latech_core::{BinarySource, Origin, SourceMap, Span};
use std::{
    error::Error,
    fs::{self, File},
    io::Read,
    path::Path,
};

const MAX_BYTES: u64 = 64 * 1024 * 1024;

pub(super) struct FontInput {
    pub data: Vec<u8>,
    path: String,
}

impl FontInput {
    pub fn read(path: &Path) -> Result<Self, Box<dyn Error>> {
        let path = fs::canonicalize(path)?;
        let file = File::open(&path)?;
        let metadata = file.metadata()?;
        if !metadata.is_file() || metadata.len() > MAX_BYTES {
            return Err("font must be a regular file within the 64 MiB font budget".into());
        }
        let mut data = Vec::new();
        data.try_reserve_exact(usize::try_from(metadata.len())?)?;
        file.take(MAX_BYTES + 1).read_to_end(&mut data)?;
        if data.len() as u64 > MAX_BYTES {
            return Err("font grew beyond the 64 MiB font budget".into());
        }
        Ok(Self {
            data,
            path: path.to_str().ok_or("font path is not UTF-8")?.to_owned(),
        })
    }

    pub fn record(&self, map: &mut SourceMap) {
        map.binary_sources.push(BinarySource {
            path: self.path.clone(),
            byte_len: self.data.len(),
            loaded_from: Origin {
                span: Span { start: 0, end: 0 },
                expansion: None,
            },
        });
    }
}
