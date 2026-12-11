//! Reruns use fresh engines and a fresh overlay on the original project.
//! Neither virtual output nor the bibliography survives a failed request.
use std::{collections::BTreeSet, io, path::Path};

use latech_core::{
    GeneratedFile, InputProvider, SourceMap,
    bibtex::{InputFile, JobStatus, Kind, Reference, Severity, prepare_job},
};
use latech_pdf::SourcePasses;

use super::ProjectFiles;
use crate::{BridgeError, Object, Value, failure, record, string};

pub(super) struct Passes {
    state: SourcePasses,
    protected: BTreeSet<String>,
    bibtex: Option<Bibliography>,
}

impl Passes {
    pub fn new(
        options: &Object,
        path: &str,
        files: &mut ProjectFiles,
    ) -> Result<Option<Self>, BridgeError> {
        let flag = |name| match options.get(name) {
            None => Ok(false),
            Some(value) => value
                .as_bool()
                .ok_or_else(|| failure("options", format!("{name} must be a boolean"))),
        };
        let rerun = flag("rerun")?;
        let bibtex = flag("bibtex")?;
        let limit = options
            .get("maxPasses")
            .map(|v| {
                v.as_u64()
                    .and_then(|n| usize::try_from(n).ok())
                    .ok_or_else(|| failure("options", "maxPasses must be an integer in 2..16"))
            })
            .transpose()?;
        if !rerun && !bibtex && limit.is_none() {
            return Ok(None);
        }
        let bibtex = bibtex.then(|| Bibliography::new(path));
        if let Some(bib) = &bibtex {
            files.check_feedback(&bib.bbl)?;
            files.check_feedback(&bib.blg)?;
        }
        Ok(Some(Self {
            protected: BTreeSet::new(),
            state: SourcePasses::new(limit)
                .map_err(|error| failure("options", format!("maxPasses: {error}")))?,
            bibtex,
        }))
    }

    pub fn stable(&self, number: usize, map: &SourceMap) -> Result<bool, BridgeError> {
        if let Some(file) = map
            .generated_files
            .iter()
            .find(|f| self.protected.contains(&f.path))
        {
            return Err(failure(
                "files",
                format!(
                    "Generated output {:?} refers to a previous pass input",
                    file.path
                ),
            ));
        }
        if let Some(bib) = &self.bibtex {
            if !map.generated_files.iter().any(|file| file.path == bib.aux) {
                return Err(failure(
                    "bibtex",
                    format!("BibTeX needs the generated AUX file {}", bib.aux),
                ));
            }
            if let Some(file) = map
                .generated_files
                .iter()
                .find(|f| bib.inputs.contains(&f.path))
            {
                return Err(failure(
                    "files",
                    format!(
                        "Generated output {:?} refers to a bibliography input",
                        file.path
                    ),
                ));
            }
        }
        self.state
            .stable(number, &map.generated_files, |a, b| a == b)
            .map_err(|error| failure("passLimit", error))
    }

    pub fn advance(
        &mut self,
        base: &ProjectFiles,
        map: &mut SourceMap,
    ) -> Result<ProjectFiles, BridgeError> {
        let mut next = base.clone();
        // A later pass may no longer load an input used on an earlier one.
        // Grants only cover text or file queries, never ordinary byte loads.
        for (i, source) in map.sources.iter().enumerate().skip(map.main_source + 1) {
            if !map.generated_sources.contains(&i)
                && !map.stream_sources.contains(&i)
                && !next
                    .managed_output(&source.path)
                    .map_err(|e| failure("files", e))?
            {
                self.protected.insert(source.path.clone());
            }
        }
        for (i, source) in map.binary_sources.iter().enumerate().skip(map.binary_main) {
            if !map.is_binary_query(i)
                || !next
                    .managed_output(&source.path)
                    .map_err(|e| failure("files", e))?
            {
                self.protected.insert(source.path.clone());
            }
        }
        next.stage(
            map.generated_files
                .iter()
                .map(|f| (f.path.as_str(), f.text.as_str())),
        )?;
        if let Some(bib) = &mut self.bibtex {
            bib.validate(&mut next, map)?;
            bib.prepare(&mut next, &map.generated_files)?;
        }
        self.state.retain(std::mem::take(&mut map.generated_files));
        Ok(next)
    }

    pub fn finish(
        self,
        number: usize,
        files: &mut ProjectFiles,
        map: &SourceMap,
        result: &mut Object,
    ) -> Result<(), BridgeError> {
        result.insert("passCount".into(), number.into())?;
        if let Some(bib) = self.bibtex {
            bib.validate(files, map)?;
            result.insert(
                "bibliography".into(),
                bib.output
                    .ok_or_else(|| failure("bibtex", "Missing bibliography output"))?,
            )?;
        }
        Ok(())
    }
}

struct Bibliography {
    aux: String,
    bbl: String,
    blg: String,
    inputs: BTreeSet<String>,
    output: Option<Value>,
}

impl Bibliography {
    fn new(path: &str) -> Self {
        let job = |ext| {
            Path::new(path)
                .with_extension(ext)
                .to_string_lossy()
                .into_owned()
        };
        Self {
            aux: job("aux"),
            bbl: job("bbl"),
            blg: job("blg"),
            inputs: BTreeSet::new(),
            output: None,
        }
    }

    fn validate(&self, files: &mut ProjectFiles, map: &SourceMap) -> Result<(), BridgeError> {
        for path in [&self.bbl, &self.blg] {
            files.validate_bibliography_path(path, map)?;
        }
        Ok(())
    }

    fn load(
        &mut self,
        files: &mut ProjectFiles,
        staged: &[GeneratedFile],
        reference: &Reference,
        kind: Kind,
        limit: usize,
    ) -> io::Result<InputFile> {
        let name = kind.requested_name(&reference.name)?;
        let name = name
            .to_str()
            .ok_or_else(|| io::Error::other("Bibliography paths must be UTF-8"))?;
        let info = files
            .file_size(&self.aux, name)
            .map_err(io::Error::other)?
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::NotFound, format!("{name} was not found"))
            })?;
        if info.byte_len > limit {
            return Err(io::Error::other(format!(
                "{name} exceeds the bibliography input limit"
            )));
        }
        if info.path == self.bbl || info.path == self.blg {
            return Err(io::Error::other(
                "Bibliography input conflicts with its own output",
            ));
        }
        if staged.iter().any(|file| file.path == info.path) {
            if !matches!(kind, Kind::Aux) {
                return Err(io::Error::other(
                    "Bibliography database or style conflicts with staged TeX output",
                ));
            }
        } else {
            self.inputs.insert(info.path.clone());
        }
        let source = files
            .load_binary("", &info.path)
            .map_err(io::Error::other)?;
        Ok(InputFile::new(source.path, source.data.to_vec()).with_name(name.as_bytes()))
    }

    fn prepare(
        &mut self,
        files: &mut ProjectFiles,
        staged: &[GeneratedFile],
    ) -> Result<(), BridgeError> {
        self.output = None;
        let aux = staged
            .iter()
            .find(|file| file.path == self.aux)
            .ok_or_else(|| failure("bibtex", "Missing job AUX file"))?;
        let filename = self.aux.rsplit('/').next().unwrap_or(&self.aux);
        let main =
            InputFile::new(&self.aux, aux.text.as_bytes().to_vec()).with_name(filename.as_bytes());
        let job = prepare_job(main, 2, |reference, kind, limit| {
            self.load(files, staged, reference, kind, limit)
        });
        if job.status != JobStatus::Success {
            let error = job
                .diagnostics
                .iter()
                .find(|d| d.severity == Severity::Error)
                .map_or_else(
                    || "Bibliography processing failed".to_owned(),
                    ToString::to_string,
                );
            return Err(failure("bibtex", error));
        }
        let utf8 = |bytes: Vec<u8>| {
            String::from_utf8(bytes)
                .map_err(|_| failure("utf8", "Browser bibliography output must be UTF-8"))
        };
        let bbl = utf8(
            job.bbl
                .ok_or_else(|| failure("bibtex", "Bibliography produced no BBL"))?,
        )?;
        let blg = utf8(job.log)?;
        // A path is repeated in every diagnostic. Charge it before retaining
        // each formatted warning, even when the underlying BLG is short.
        let mut remaining = crate::MAX_OUTPUT;
        let mut charge = |len| {
            remaining = remaining.checked_sub(len).ok_or_else(|| {
                failure(
                    "outputLimit",
                    "Bibliography exceeds the 32 MiB bridge limit",
                )
            })?;
            Ok::<_, BridgeError>(())
        };
        charge(self.bbl.len() + bbl.len() + self.blg.len() + blg.len())?;
        let mut warnings = Vec::new();
        for diagnostic in job.diagnostics {
            let warning = diagnostic.to_string();
            charge(warning.len())?;
            warnings.push(Value::String(warning));
        }
        let mut messages = Vec::new();
        for message in job.messages {
            charge(message.len())?;
            messages.push(Value::String(utf8(message)?));
        }
        files.stage(
            [
                (self.bbl.as_str(), bbl.as_str()),
                (self.blg.as_str(), blg.as_str()),
            ]
            .into_iter(),
        )?;
        let artifact = |path: &str, text: String| {
            record([("path", string(path)?), ("text", Value::String(text))])
        };
        self.output = Some(record([
            ("bbl", artifact(&self.bbl, bbl)?),
            ("blg", artifact(&self.blg, blg)?),
            ("warnings", Value::Array(warnings)),
            ("messages", Value::Array(messages)),
        ])?);
        Ok(())
    }
}
