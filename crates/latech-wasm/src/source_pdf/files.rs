//! Virtual names and staged artifacts are request-local. In particular, paths
//! retained in a restored native format grant no new input or output access.

use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};

use latech_core::{
    BinaryFileInfo, BinaryInputSource, BinarySource, CompileError, InputProvider, InputSnapshot,
    InputSource, JobClock, MemoryFiles, SourceMap, TexInputMode,
};

use super::{
    MAX_MANAGED_OUTPUTS, MAX_SEARCH_ROOTS, Upload, object_field, path_field, virtual_path,
};
use crate::engine::{MAX_FILES, job_clock};
use crate::{BridgeError, Object, failure};

#[derive(Clone)]
pub(super) struct ProjectFiles {
    files: MemoryFiles,
    roots: Vec<String>,
    input_bytes: usize,
    input_count: usize,
    // True for text files eligible for an explicit managed-output grant.
    supplied: BTreeMap<String, bool>,
}

impl ProjectFiles {
    pub(super) fn new(
        options: &Object,
        input: &mut Upload<'_>,
        main: &str,
        format: &str,
        mode: TexInputMode,
    ) -> Result<(Self, InputSnapshot), BridgeError> {
        let text = object_field(options, "files")?;
        let binary = object_field(options, "binaryFiles")?;
        if text.map_or(0, Object::len) + binary.map_or(0, Object::len) > MAX_FILES {
            return Err(failure(
                "options",
                "files and binaryFiles exceed the combined 1024 file limit",
            ));
        }
        let mut project = Self {
            files: MemoryFiles::new(),
            roots: Vec::new(),
            input_bytes: 0,
            input_count: 0,
            supplied: BTreeMap::new(),
        };
        if let Some(clock) = job_clock(options)? {
            project.files.set_job_clock(clock);
        }

        // The format identity participates in collision checking and provenance.
        // The format's bytes are not a dependency that TeX can open or read.
        project.register(format, false)?;
        project.register(main, false)?;
        let source = options.get("source").ok_or_else(|| {
            failure(
                "request",
                "source must be text or describe an uploaded byte range",
            )
        })?;
        let mut insert = |files: &mut MemoryFiles, path: &str, value: &crate::Value| {
            if mode == TexInputMode::ClassicBytes && value.as_str().is_none() {
                files.insert_bytes(path, input.file(value, path)?)
            } else {
                files.insert(path, input.text(value, path)?)
            }
            .map_err(|error| failure("files", error))
        };
        insert(&mut project.files, main, source)?;
        let snapshot = project
            .files
            .try_load_source("", main)
            .map_err(|error| failure("files", error))?
            .ok_or_else(|| failure("files", "Missing main source"))?;
        for (name, value) in text.into_iter().flat_map(Object::iter) {
            let path = project.register(name, true)?;
            insert(&mut project.files, &path, value)?;
        }
        for (name, value) in binary.into_iter().flat_map(Object::iter) {
            let path = project.register(name, false)?;
            project
                .files
                .insert_binary(&path, input.file(value, &path)?)
                .map_err(|error| failure("files", error))?;
        }
        if let Some(values) = options.get("searchRoots") {
            let roots = values
                .as_array()
                .filter(|roots| roots.len() <= MAX_SEARCH_ROOTS)
                .ok_or_else(|| {
                    failure(
                        "options",
                        "searchRoots must be an array of at most 64 paths",
                    )
                })?;
            for value in roots {
                let root = path_field(value, "searchRoots entry")?;
                project.roots.push(if root == "." || root == "/" {
                    String::new()
                } else {
                    format!("{}/", virtual_path(root)?)
                });
            }
        }
        if let Some(values) = options.get("managedOutputs") {
            let outputs = values
                .as_array()
                .filter(|outputs| outputs.len() <= MAX_MANAGED_OUTPUTS)
                .ok_or_else(|| {
                    failure(
                        "options",
                        format!(
                            "managedOutputs must be an array of at most {MAX_MANAGED_OUTPUTS} paths"
                        ),
                    )
                })?;
            for value in outputs {
                let path = virtual_path(path_field(value, "managedOutputs entry")?)?;
                if project.supplied.get(&path) == Some(&false) {
                    return Err(failure(
                        "files",
                        format!("Managed output {path:?} refers to a protected input"),
                    ));
                }
                project
                    .files
                    .manage_output(&path)
                    .map_err(|error| failure("files", error))?;
            }
        }
        project.input_bytes = super::MAX_SOURCE_INPUT - input.remaining;
        project.input_count = text.map_or(0, Object::len) + binary.map_or(0, Object::len);
        Ok((project, snapshot))
    }

    fn register(&mut self, name: &str, can_manage: bool) -> Result<String, BridgeError> {
        let path = virtual_path(name)?;
        match self.supplied.entry(path.clone()) {
            Entry::Occupied(_) => Err(failure(
                "files",
                format!("Duplicate virtual input path {path:?}"),
            )),
            Entry::Vacant(entry) => {
                entry.insert(can_manage);
                Ok(path)
            }
        }
    }

    fn find<T>(
        &mut self,
        parent: &str,
        requested: &str,
        read: impl Fn(&mut MemoryFiles, &str, &str) -> Result<Option<T>, String>,
    ) -> Result<Option<T>, String> {
        let direct = read(&mut self.files, parent, requested)?;
        if direct.is_some() || self.roots.is_empty() || requested.starts_with(['/', '\\']) {
            return Ok(direct);
        }
        // A parent-relative path may walk up within the virtual project. A
        // fallback lookup must stay inside the explicitly selected search root.
        let Ok(relative) = MemoryFiles::normalize_path(requested) else {
            return Ok(None);
        };
        for root in &self.roots {
            if let Some(file) = read(&mut self.files, root, &relative)? {
                return Ok(Some(file));
            }
        }
        Ok(None)
    }

    pub(super) fn for_pass(&self, map: &SourceMap) -> Result<Self, BridgeError> {
        let mut next = self.clone();
        next.stage(
            map.generated_files
                .iter()
                .map(|f| (f.path.as_str(), f.text.as_str())),
        )?;
        // Only validated TeX outputs created by this request are replaceable.
        for file in &map.generated_files {
            if !self.supplied.contains_key(&file.path) {
                next.files
                    .manage_output(&file.path)
                    .map_err(|e| failure("files", e))?;
            }
        }
        Ok(next)
    }

    /// Keep the original file and byte limits across passes. Replacing an
    /// existing managed file charges only the change in its size.
    pub(super) fn stage<'a>(
        &mut self,
        entries: impl Iterator<Item = (&'a str, &'a str)> + Clone,
    ) -> Result<(), BridgeError> {
        let mut bytes = self.input_bytes;
        let mut count = self.input_count;
        for (path, text) in entries.clone() {
            if let Some(info) = self
                .files
                .file_size("", path)
                .map_err(|e| failure("files", e))?
            {
                bytes = bytes
                    .checked_sub(info.byte_len)
                    .ok_or_else(|| failure("files", "Duplicate staged file"))?;
            } else {
                count += 1;
            }
            bytes += text.len();
        }
        if count > MAX_FILES || bytes > super::MAX_SOURCE_INPUT {
            return Err(failure(
                "inputLimit",
                "Staged files exceed the 1024 file or 64 MiB job limit",
            ));
        }
        self.input_bytes = bytes;
        self.input_count = count;
        for (path, text) in entries {
            self.files
                .insert(path, text)
                .map_err(|e| failure("files", e))?;
        }
        Ok(())
    }

    pub(super) fn check_feedback(&mut self, path: &str) -> Result<(), BridgeError> {
        if self.supplied.contains_key(path)
            && !self
                .files
                .managed_output(path)
                .map_err(|e| failure("files", e))?
        {
            return Err(failure(
                "files",
                format!("Bibliography output {path:?} refers to an unmanaged input"),
            ));
        }
        Ok(())
    }

    pub(super) fn validate_bibliography_path(
        &mut self,
        path: &str,
        map: &SourceMap,
    ) -> Result<(), BridgeError> {
        let aliases = |name: &str| MemoryFiles::normalize_path(name).is_ok_and(|p| p == path);
        if map.generated_files.iter().any(|file| file.path == path)
            || map.sources[..=map.main_source]
                .iter()
                .any(|file| aliases(&file.path))
            || map.binary_sources.iter().enumerate().any(|(i, file)| {
                (i < map.binary_main || !map.is_binary_query(i)) && aliases(&file.path)
            })
        {
            return Err(failure(
                "files",
                format!("Bibliography output {path:?} collides with an input or a TeX output"),
            ));
        }
        Ok(())
    }

    /// Virtual and bitmap fonts share TeX's job-relative metric search.
    pub(super) fn local_font_resource(
        &mut self,
        map: &mut SourceMap,
        name: &str,
    ) -> Result<Option<BinaryInputSource>, String> {
        let main = map
            .main_source()
            .ok_or("job source map has no main input")?;
        let source = self.try_load_binary(&main.path, name)?;
        if let Some(resource) = &source {
            Self::record_resource(map, resource);
        }
        Ok(source)
    }

    /// Font programs and PostScript resources use explicit virtual paths.
    /// No source-controlled directory or fallback search participates.
    pub(super) fn read_resource(
        &mut self,
        map: &mut SourceMap,
        path: &str,
        max_bytes: usize,
    ) -> Result<BinaryInputSource, String> {
        if self
            .files
            .file_size("", path)?
            .is_some_and(|info| info.byte_len > max_bytes)
        {
            return Err(format!(
                "Virtual resource {path:?} exceeds {max_bytes} bytes"
            ));
        }
        let resource = self.files.load_binary("", path)?;
        Self::record_resource(map, &resource);
        Ok(resource)
    }

    fn record_resource(map: &mut SourceMap, resource: &BinaryInputSource) {
        if !map
            .binary_sources
            .iter()
            .enumerate()
            .skip(map.binary_main)
            .any(|(index, source)| source.path == resource.path && !map.is_binary_query(index))
        {
            map.binary_sources.push(BinarySource {
                path: resource.path.clone(),
                byte_len: resource.data.len(),
                loaded_from: map.main_origin(),
            });
        }
    }

    /// Only successful jobs expose staged writes. A virtual path can alias an
    /// unread project file or a retained format dependency, including an
    /// initialization path spelled with native separators.
    pub(super) fn validate_outputs(&mut self, map: &SourceMap) -> Result<(), CompileError> {
        if map.generated_files.is_empty() {
            return Ok(());
        }
        let text = map
            .sources
            .iter()
            .enumerate()
            .filter(|(index, _)| {
                *index <= map.main_source
                    || (!map.stream_sources.contains(index)
                        && !map.generated_sources.contains(index)
                        && !map.managed_sources.contains(index))
            })
            .map(|(_, file)| file.path.as_str());
        let binary = map
            .binary_sources
            .iter()
            .enumerate()
            .filter(|(index, _)| *index < map.binary_main || !map.is_managed_binary_source(*index))
            .map(|(_, file)| file.path.as_str());
        let protected: BTreeSet<_> = text
            .chain(binary)
            .filter_map(|path| MemoryFiles::normalize_path(path).ok())
            .collect();
        for file in &map.generated_files {
            let supplied = self.supplied.contains_key(&file.path);
            let managed = self
                .files
                .managed_output(&file.path)
                .map_err(|error| map.error(file.origin, error))?;
            if protected.contains(&file.path) || (supplied && !managed) {
                return Err(map.error(
                    file.origin,
                    format!(
                        "Generated output {:?} refers to an input dependency",
                        file.path
                    ),
                ));
            }
        }
        Ok(())
    }
}

impl InputProvider for ProjectFiles {
    fn job_clock(&self) -> Option<JobClock> {
        self.files.job_clock()
    }

    fn output_path(&mut self, root: &str, requested: &str) -> Result<String, String> {
        self.files.output_path(root, requested)
    }

    fn managed_output(&mut self, path: &str) -> Result<bool, String> {
        self.files.managed_output(path)
    }
    fn managed_output_path(
        &mut self,
        root: &str,
        requested: &str,
    ) -> Result<Option<String>, String> {
        self.files.managed_output_path(root, requested)
    }

    fn load(&mut self, parent: &str, requested: &str) -> Result<InputSource, String> {
        self.try_load(parent, requested)?
            .ok_or_else(|| format!("Virtual input {requested:?} was not found from {parent:?}"))
    }

    fn try_load(&mut self, parent: &str, requested: &str) -> Result<Option<InputSource>, String> {
        self.find(parent, requested, MemoryFiles::try_load)
    }

    fn try_load_source(
        &mut self,
        parent: &str,
        requested: &str,
    ) -> Result<Option<InputSnapshot>, String> {
        self.find(parent, requested, MemoryFiles::try_load_source)
    }

    fn load_binary(&mut self, parent: &str, requested: &str) -> Result<BinaryInputSource, String> {
        self.try_load_binary(parent, requested)?.ok_or_else(|| {
            format!("Virtual binary input {requested:?} was not found from {parent:?}")
        })
    }

    fn try_load_binary(
        &mut self,
        parent: &str,
        requested: &str,
    ) -> Result<Option<BinaryInputSource>, String> {
        self.find(parent, requested, MemoryFiles::try_load_binary)
    }

    fn file_size(
        &mut self,
        parent: &str,
        requested: &str,
    ) -> Result<Option<BinaryFileInfo>, String> {
        self.find(parent, requested, MemoryFiles::file_size)
    }
}
