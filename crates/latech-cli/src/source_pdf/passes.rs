use super::{Config, same_path};
use latech_core::{GeneratedFile, InputSnapshot, SourceMap, SourceText};
use latech_host::{
    BuildInputs, LocalFiles, ValidatedOutputs,
    bibtex::{BibliographyLookup, JobStatus, prepare_bibliography},
};
use std::{
    error::Error,
    io::{self, Write},
    path::{Path, PathBuf},
};

const DEFAULT_PASSES: usize = 6;
const MAX_PASSES: usize = 16;

#[derive(Default)]
pub(super) struct Options {
    pub rerun: bool,
    pub bibtex: bool,
    pub limit: Option<usize>,
}

impl Options {
    pub fn set_limit(&mut self, value: &str) -> Result<(), &'static str> {
        self.limit = Some(
            value
                .parse::<usize>()
                .ok()
                .filter(|n| (2..=MAX_PASSES).contains(n))
                .ok_or("--max-passes requires an integer from 2 through 16")?,
        );
        Ok(())
    }
}

pub(super) struct Passes {
    limit: usize,
    previous: Vec<GeneratedFile>,
    inputs: BuildInputs,
    bibliography: Option<Bibliography>,
}

struct Bibliography {
    auxiliary: PathBuf,
    lookup: BibliographyLookup,
    outputs: Vec<InputSnapshot>,
}

impl Passes {
    pub fn new(config: &Config, files: &LocalFiles) -> Result<Option<Self>, Box<dyn Error>> {
        let options = &config.passes;
        if !options.rerun && !options.bibtex && options.limit.is_none() {
            return Ok(None);
        }
        let feedback = options.bibtex.then(|| config.input.with_extension("bbl"));
        let mut inputs = BuildInputs::new(files, feedback);
        for tree in &config.trees {
            inputs.protect(&tree.root().join("ls-R"))?;
        }
        let bibliography = if options.bibtex {
            let trees: Vec<_> = config
                .trees
                .iter()
                .map(|tree| tree.root().to_owned())
                .collect();
            Some(Bibliography {
                auxiliary: config.input.with_extension("aux"),
                lookup: BibliographyLookup::new(&config.roots, &trees)?,
                outputs: Vec::new(),
            })
        } else {
            None
        };
        Ok(Some(Self {
            limit: options.limit.unwrap_or(DEFAULT_PASSES),
            previous: Vec::new(),
            inputs,
            bibliography,
        }))
    }

    pub fn stable(&self, files: &[GeneratedFile]) -> bool {
        (self.bibliography.is_none() || !files.is_empty())
            && files.len() == self.previous.len()
            && files.iter().all(|file| {
                self.previous
                    .iter()
                    .any(|old| same_path(&old.path, &file.path) && old.text == file.text)
            })
    }

    pub fn validate(
        &mut self,
        map: &SourceMap,
        primary: &Path,
        initialization: Option<(&SourceMap, usize)>,
    ) -> Result<ValidatedOutputs, Box<dyn Error>> {
        let extra = if let Some(bib) = &self.bibliography {
            bib.outputs.as_slice()
        } else {
            &[]
        };
        Ok(self
            .inputs
            .validate_pass(map, primary, initialization, extra)?)
    }

    pub fn advance(
        &mut self,
        number: usize,
        base: &LocalFiles,
        map: &mut SourceMap,
        primary: &Path,
        initialization: Option<(&SourceMap, usize)>,
    ) -> Result<LocalFiles, Box<dyn Error>> {
        let count = initialization.map_or(map.generated_files.len(), |(_, count)| count);
        let files = &map.generated_files[..count];
        if number == self.limit {
            let changed = |file: &GeneratedFile, others: &[GeneratedFile]| {
                !others
                    .iter()
                    .any(|other| same_path(&file.path, &other.path) && file.text == other.text)
            };
            let name = files
                .iter()
                .find(|f| changed(f, &self.previous))
                .or_else(|| self.previous.iter().find(|f| changed(f, files)))
                .map_or("unknown file", |file| file.path.as_str());
            return Err(format!(
                "auxiliary files did not stabilize after {number} passes (changed {name})"
            )
            .into());
        }
        let mut next = base.for_pass(files)?;
        if let Some(bib) = &mut self.bibliography {
            bib.prepare(files, &mut next, &mut self.inputs)?;
        }
        self.validate(map, primary, initialization)?;
        self.previous = std::mem::take(&mut map.generated_files);
        self.previous.truncate(count);
        Ok(next)
    }
}

impl Bibliography {
    fn prepare(
        &mut self,
        files: &[GeneratedFile],
        next: &mut LocalFiles,
        inputs: &mut BuildInputs,
    ) -> Result<(), Box<dyn Error>> {
        if !files
            .iter()
            .any(|f| same_path(&f.path, &self.auxiliary.to_string_lossy()))
        {
            return Err(format!(
                "--bibtex needs the generated AUX file {}",
                self.auxiliary.display()
            )
            .into());
        }
        let prepared = prepare_bibliography(&self.auxiliary, &self.lookup, next, 2)?;
        for diagnostic in prepared.diagnostics {
            eprintln!("{diagnostic}");
        }
        for message in prepared.messages {
            let mut out = io::stdout().lock();
            out.write_all(&message)?;
            out.write_all(b"\n")?;
        }
        if prepared.status != JobStatus::Success {
            return Err("bibliography processing failed".into());
        }
        for input in prepared.inputs {
            inputs.protect(&input)?;
        }
        let bbl = prepared.bbl.ok_or("bibliography produced no BBL")?;
        self.outputs.clear();
        for (extension, bytes) in [("bbl", bbl), ("blg", prepared.log)] {
            let path = self.auxiliary.with_extension(extension);
            let text = SourceText::from_bytes(bytes)?;
            next.overlay_source_text(&path, text.clone())?;
            self.outputs.push(InputSnapshot {
                path: path
                    .to_str()
                    .ok_or("bibliography path must be UTF-8")?
                    .to_owned(),
                text,
            });
        }
        Ok(())
    }
}
