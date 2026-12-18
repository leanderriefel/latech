use latech_core::{BinarySource, Font, Origin, SourceMap, Span};
use std::{
    error::Error,
    ffi::OsStr,
    fs::{self, File},
    io::Read,
    path::Path,
};

const MAX_BYTES: u64 = 64 * 1024 * 1024;

pub(super) fn parse_variation(value: &OsStr) -> Result<(String, f32), String> {
    let value = value.to_str().ok_or("--variation value is not UTF-8")?;
    let (tag, coordinate) = value
        .split_once('=')
        .ok_or("--variation expects <axis>=<value>")?;
    if tag.is_empty() || tag.len() > 4 || !tag.is_ascii() {
        return Err("--variation axis must be a nonempty ASCII tag of at most four bytes".into());
    }
    let coordinate: f32 = coordinate
        .parse()
        .map_err(|_| "--variation value must be a finite number")?;
    if !coordinate.is_finite() {
        return Err("--variation value must be a finite number".into());
    }
    Ok((tag.to_owned(), coordinate))
}

pub(super) fn parse_font<'a>(
    data: &'a [u8],
    instance: Option<&str>,
    variations: &[(String, f32)],
) -> Result<Font<'a>, String> {
    if instance.is_some() && !variations.is_empty() {
        return Err("--instance and --variation cannot be combined".into());
    }
    let font = Font::parse(data)?;
    if let Some(name) = instance {
        font.with_named_instance(name)
    } else if variations.is_empty() {
        Ok(font)
    } else {
        let location: Vec<(&str, f32)> = variations
            .iter()
            .map(|(tag, value)| (tag.as_str(), *value))
            .collect();
        font.with_variation(&location)
    }
}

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
