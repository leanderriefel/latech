//! Filesystem-independent compiler inputs. Hosts own file access and policy.
use crate::{CompileError, SourceMap, SourceText};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

const TEX_INPUT_EXTENSIONS: &[&str] =
    &["tex", "fd", "cls", "sty", "ldf", "clo", "def", "bbl", "aux"];

/// Filename candidates for TeX text input lookup, matching kpathsea's default
/// extension search. A final component with a known TeX input suffix is
/// searched only as written; other names try `<name>.tex` before `<name>`.
pub fn tex_input_candidates<'a>(name: &'a str) -> impl Iterator<Item = Cow<'a, str>> + 'a {
    let basename = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let known_suffix = basename
        .rsplit_once('.')
        .is_some_and(|(_, extension)| TEX_INPUT_EXTENSIONS.contains(&extension));
    let appended = (!known_suffix).then(|| Cow::Owned(format!("{name}.tex")));
    let exact = (!name.is_empty()).then_some(Cow::Borrowed(name));
    appended.into_iter().chain(exact)
}

/// Host-provided civil date and minute of day, captured once for a job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JobClock {
    year: i64,
    month: i64,
    day: i64,
    time: i64,
    detail: Option<(u8, i16)>,
}
impl JobClock {
    pub fn new(year: i64, month: i64, day: i64, time: i64) -> Result<Self, String> {
        if !(1..=9999).contains(&year) || !(1..=12).contains(&month) || !(0..1440).contains(&time) {
            return Err("clock requires year1..9999,month1..12,time0..1439".into());
        }
        let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        let limit = match month {
            2 => {
                if leap {
                    29
                } else {
                    28
                }
            }
            4 | 6 | 9 | 11 => 30,
            _ => 31,
        };
        if !(1..=limit).contains(&day) {
            return Err("clock day is invalid for its month".into());
        }
        Ok(Self {
            year,
            month,
            day,
            time,
            detail: None,
        })
    }

    /// Attach the sub-minute time and local UTC offset to the same clock reading.
    /// Positive offsets are east of UTC, as in a PDF date.
    pub fn with_seconds_and_offset(
        mut self,
        second: i64,
        utc_offset_minutes: i64,
    ) -> Result<Self, String> {
        if !(0..60).contains(&second) || !(-1439..=1439).contains(&utc_offset_minutes) {
            return Err("clock requires second 0..59 and UTC offset in -1439..1439 minutes".into());
        }
        self.detail = Some((second as u8, utc_offset_minutes as i16));
        Ok(self)
    }

    pub(crate) fn pdf_date(self) -> String {
        use std::fmt::Write;
        let mut date = format!(
            "D:{:04}{:02}{:02}{:02}{:02}",
            self.year,
            self.month,
            self.day,
            self.time / 60,
            self.time % 60
        );
        if let Some((second, offset)) = self.detail {
            if offset == 0 {
                write!(date, "{second:02}Z").unwrap();
            } else {
                let sign = if offset < 0 { '-' } else { '+' };
                let minutes = offset.unsigned_abs();
                write!(
                    date,
                    "{second:02}{sign}{:02}'{:02}'",
                    minutes / 60,
                    minutes % 60
                )
                .unwrap();
            }
        }
        date
    }

    pub fn year(self) -> i64 {
        self.year
    }
    pub fn month(self) -> i64 {
        self.month
    }
    pub fn day(self) -> i64 {
        self.day
    }
    pub fn time(self) -> i64 {
        self.time
    }
}

#[derive(Debug, Clone)]
pub struct InputSource {
    pub path: String,
    pub text: Rc<str>,
}

/// A physical TeX text snapshot. Raw bytes are available only to an explicitly
/// selected classic-byte execution profile; legacy text loading stays UTF-8.
#[derive(Debug, Clone)]
pub struct InputSnapshot {
    pub path: String,
    pub text: SourceText,
}

impl From<InputSource> for InputSnapshot {
    fn from(source: InputSource) -> Self {
        Self {
            path: source.path,
            text: SourceText::utf8(source.text),
        }
    }
}

#[derive(Debug, Clone)]
pub struct BinaryInputSource {
    pub path: String,
    pub data: Rc<[u8]>,
}

/// Identity and raw byte length of a file, without requiring its contents.
#[derive(Debug, Clone)]
pub struct BinaryFileInfo {
    pub path: String,
    pub byte_len: usize,
}

pub trait InputProvider {
    fn job_clock(&self) -> Option<JobClock> {
        None
    }
    fn output_path(&mut self, _root: &str, requested: &str) -> Result<String, String> {
        Err(format!(
            "output path {requested:?} is not available from this provider"
        ))
    }
    /// Whether this exact output identity is a caller-declared job artifact.
    /// Source execution may read an earlier immutable snapshot and then stage a
    /// replacement of such a file, including after a size or checksum query.
    /// Main and format inputs and ordinary binary reads stay protected.
    /// A host publishing outputs must also validate aliases of protected inputs.
    fn managed_output(&mut self, _path: &str) -> Result<bool, String> {
        Ok(false)
    }
    /// Resolve a caller-declared managed output relative to the job input.
    fn managed_output_path(
        &mut self,
        _root: &str,
        _requested: &str,
    ) -> Result<Option<String>, String> {
        Ok(None)
    }
    /// Compare two identities returned by this provider's output path resolver.
    fn same_output_identity(&self, left: &str, right: &str) -> bool {
        left == right
    }
    fn load(&mut self, parent: &str, requested: &str) -> Result<InputSource, String>;
    fn try_load(&mut self, parent: &str, requested: &str) -> Result<Option<InputSource>, String> {
        self.load(parent, requested).map(Some)
    }
    /// Physical text lookup for classic-byte execution. Existing providers keep
    /// their exact UTF-8 behavior until they explicitly implement raw snapshots.
    fn try_load_source(
        &mut self,
        parent: &str,
        requested: &str,
    ) -> Result<Option<InputSnapshot>, String> {
        self.try_load(parent, requested)
            .map(|source| source.map(Into::into))
    }
    /// A classic-byte numbered read can open files that are not TeX sources.
    fn try_load_read_stream(
        &mut self,
        parent: &str,
        requested: &str,
    ) -> Result<Option<InputSnapshot>, String> {
        self.try_load_source(parent, requested)
    }
    fn load_binary(&mut self, _parent: &str, requested: &str) -> Result<BinaryInputSource, String> {
        Err(format!(
            "binary input {requested:?} is not available from this provider"
        ))
    }
    fn try_load_binary(
        &mut self,
        parent: &str,
        requested: &str,
    ) -> Result<Option<BinaryInputSource>, String> {
        self.load_binary(parent, requested).map(Some)
    }
    /// Locate the contents of a file query with the host's raw byte policy.
    /// The caller supplies one complete filename candidate at a time.
    fn try_load_file_bytes(
        &mut self,
        parent: &str,
        requested: &str,
    ) -> Result<Option<BinaryInputSource>, String> {
        self.try_load_binary(parent, requested)
    }
    fn file_size(
        &mut self,
        parent: &str,
        requested: &str,
    ) -> Result<Option<BinaryFileInfo>, String> {
        self.try_load_binary(parent, requested).map(|source| {
            source.map(|source| BinaryFileInfo {
                path: source.path,
                byte_len: source.data.len(),
            })
        })
    }
}

/// A portable, deterministic file provider for browser and in-memory projects.
#[derive(Clone, Default)]
pub struct MemoryFiles {
    clock: Option<JobClock>,
    files: HashMap<String, SourceText>,
    binary_files: HashMap<String, Rc<[u8]>>,
    managed_outputs: HashSet<String>,
}

impl MemoryFiles {
    /// Declare an exact virtual path to be a replaceable job artifact. This is
    /// a host policy decision, never inferred from a filename extension.
    pub fn manage_output(&mut self, path: &str) -> Result<(), String> {
        self.managed_outputs.insert(normalize_path(path)?);
        Ok(())
    }
    pub fn set_job_clock(&mut self, clock: JobClock) {
        self.clock = Some(clock);
    }
    pub fn new() -> Self {
        Self::default()
    }
    /// Canonical virtual identity for a main file or inserted dependency.
    pub fn normalize_path(path: &str) -> Result<String, String> {
        normalize_path(path)
    }
    pub fn insert(&mut self, path: &str, text: impl Into<Rc<str>>) -> Result<(), String> {
        let path = normalize_path(path)?;
        self.files.insert(path, SourceText::utf8(text));
        Ok(())
    }
    pub fn insert_bytes(&mut self, path: &str, bytes: impl Into<Vec<u8>>) -> Result<(), String> {
        let path = normalize_path(path)?;
        self.files
            .insert(path, SourceText::from_bytes(bytes.into())?);
        Ok(())
    }
    pub fn insert_binary(&mut self, path: &str, data: impl Into<Rc<[u8]>>) -> Result<(), String> {
        let path = normalize_path(path)?;
        self.binary_files.insert(path, data.into());
        Ok(())
    }
}

fn normalize_path(path: &str) -> Result<String, String> {
    if path.contains('\0') || path.is_empty() {
        return Err("input path must be nonempty and contain no NUL".into());
    }
    let path = path.replace('\\', "/");
    let mut parts = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() {
                    return Err("input path escapes the virtual project root".into());
                }
            }
            part => parts.push(part),
        }
    }
    if parts.is_empty() {
        return Err("input path has no filename".into());
    }
    Ok(parts.join("/"))
}

impl InputProvider for MemoryFiles {
    fn managed_output(&mut self, path: &str) -> Result<bool, String> {
        Ok(self.managed_outputs.contains(&normalize_path(path)?))
    }
    fn managed_output_path(
        &mut self,
        root: &str,
        requested: &str,
    ) -> Result<Option<String>, String> {
        if self.managed_outputs.is_empty() {
            return Ok(None);
        }
        let path = self.output_path(root, requested)?;
        Ok(self.managed_outputs.contains(&path).then_some(path))
    }
    fn job_clock(&self) -> Option<JobClock> {
        self.clock
    }
    fn output_path(&mut self, root: &str, requested: &str) -> Result<String, String> {
        let requested = requested.replace('\\', "/");
        let directory = root.rsplit_once('/').map_or("", |(directory, _)| directory);
        normalize_path(&if requested.starts_with('/') || directory.is_empty() {
            requested.trim_start_matches('/').to_owned()
        } else {
            format!("{directory}/{requested}")
        })
    }
    fn load_binary(&mut self, parent: &str, requested: &str) -> Result<BinaryInputSource, String> {
        self.try_load_binary(parent, requested)?.ok_or_else(|| {
            format!("binary input {requested:?} was not found relative to {parent:?}")
        })
    }
    fn try_load_binary(
        &mut self,
        parent: &str,
        requested: &str,
    ) -> Result<Option<BinaryInputSource>, String> {
        let requested = requested.replace('\\', "/");
        let directory = parent
            .rsplit_once('/')
            .map_or("", |(directory, _)| directory);
        let joined = if requested.starts_with('/') || directory.is_empty() {
            requested.trim_start_matches('/').to_owned()
        } else {
            format!("{directory}/{requested}")
        };
        let path = normalize_path(&joined)?;
        Ok(self
            .binary_files
            .get(&path)
            .map(|data| BinaryInputSource {
                path: path.clone(),
                data: Rc::clone(data),
            })
            .or_else(|| {
                self.files.get(&path).map(|text| BinaryInputSource {
                    path,
                    data: Rc::from(text.as_bytes()),
                })
            }))
    }
    fn file_size(
        &mut self,
        parent: &str,
        requested: &str,
    ) -> Result<Option<BinaryFileInfo>, String> {
        let path = self.output_path(parent, requested)?;
        Ok(self
            .binary_files
            .get(&path)
            .map(|data| data.len())
            .or_else(|| self.files.get(&path).map(|text| text.len()))
            .map(|byte_len| BinaryFileInfo { path, byte_len }))
    }
    fn load(&mut self, parent: &str, requested: &str) -> Result<InputSource, String> {
        self.try_load(parent, requested)?
            .ok_or_else(|| format!("input file {requested:?} was not found relative to {parent:?}"))
    }
    fn try_load(&mut self, parent: &str, requested: &str) -> Result<Option<InputSource>, String> {
        self.try_load_source(parent, requested)?
            .map(|source| {
                if !source.text.is_utf8() {
                    return Err(format!(
                        "input file {:?} is not valid UTF-8; classic byte input is required",
                        source.path
                    ));
                }
                Ok(InputSource {
                    path: source.path,
                    text: Rc::clone(source.text.display_text()),
                })
            })
            .transpose()
    }
    fn try_load_source(
        &mut self,
        parent: &str,
        requested: &str,
    ) -> Result<Option<InputSnapshot>, String> {
        let requested = requested.replace('\\', "/");
        let directory = parent
            .rsplit_once('/')
            .map_or("", |(directory, _)| directory);
        let joined = if requested.starts_with('/') || directory.is_empty() {
            requested.trim_start_matches('/').to_owned()
        } else {
            format!("{directory}/{requested}")
        };
        let path = normalize_path(&joined)?;
        for candidate in crate::tex_input_candidates(&path) {
            if let Some(text) = self.files.get(candidate.as_ref()) {
                return Ok(Some(InputSnapshot {
                    path: candidate.into_owned(),
                    text: text.clone(),
                }));
            }
        }
        Ok(None)
    }
}

#[derive(Debug)]
pub struct ProjectError {
    pub error: CompileError,
    pub source_map: Box<SourceMap>,
}
impl std::fmt::Display for ProjectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.error.fmt(f)
    }
}
impl std::error::Error for ProjectError {}
