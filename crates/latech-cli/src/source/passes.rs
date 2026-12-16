use super::{Config, auxiliary_cache::BibInputs, same_path};
use latech_core::{GeneratedFile, InputSnapshot, SourceMap, SourceText};
use latech_host::{
    BuildInputs, LocalFiles, ValidatedOutputs,
    bibtex::{
        BibliographyLookup, JobStatus, Severity, bibliography_requested,
        prepare_bibliography_observed,
    },
};
use latech_pdf::SourcePasses;
use std::{
    error::Error,
    io::{self, Write},
    path::{Path, PathBuf},
};

#[derive(Default)]
pub(super) struct Options {
    pub rerun: bool,
    pub bibtex: bool,
    pub auto_bibtex: bool,
    pub limit: Option<usize>,
}

impl Options {
    pub fn set_limit(&mut self, value: &str) -> Result<(), &'static str> {
        self.limit = Some(
            value
                .parse::<usize>()
                .ok()
                .filter(|n| (2..=SourcePasses::MAX).contains(n))
                .ok_or("--max-passes requires an integer from 2 through 16")?,
        );
        Ok(())
    }
}

pub(super) struct Passes<'a> {
    state: SourcePasses,
    inputs: BuildInputs,
    bibliography: Option<Bibliography<'a>>,
}

struct Bibliography<'a> {
    auxiliary: PathBuf,
    config: &'a Config,
    mode: Mode,
    outputs: Vec<InputSnapshot>,
    warnings: Vec<String>,
    messages: Vec<Vec<u8>>,
    pending: Option<Vec<String>>,
    observations: BibInputs,
}

enum Mode {
    Explicit(BibliographyLookup),
    Automatic(Option<BibliographyLookup>),
    Supplied,
}

impl<'a> Passes<'a> {
    pub fn new(config: &'a Config, files: &LocalFiles) -> Result<Option<Self>, Box<dyn Error>> {
        let options = &config.passes;
        let enable_bibtex = options.bibtex || options.auto_bibtex;
        if !options.rerun && !enable_bibtex && options.limit.is_none() {
            return Ok(None);
        }
        let feedback = options.bibtex.then(|| config.input.with_extension("bbl"));
        let mut inputs = BuildInputs::new(files, feedback);
        for tree in &config.trees {
            inputs.protect(&tree.root().join("ls-R"))?;
        }
        let bibliography = if enable_bibtex {
            Some(Bibliography {
                auxiliary: config.input.with_extension("aux"),
                config,
                mode: if options.bibtex {
                    Mode::Explicit(Bibliography::lookup(config)?)
                } else {
                    Mode::Automatic(None)
                },
                outputs: Vec::new(),
                warnings: Vec::new(),
                messages: Vec::new(),
                pending: None,
                observations: BibInputs::default(),
            })
        } else {
            None
        };
        Ok(Some(Self {
            state: SourcePasses::new(options.limit)?,
            inputs,
            bibliography,
        }))
    }

    pub fn observe_bibliography(&mut self, speculative: bool) {
        if let Some(bib) = &mut self.bibliography {
            bib.observations = BibInputs::recording();
            if speculative {
                bib.pending = Some(Vec::new());
            }
        }
    }

    pub fn bibliography_inputs(&self) -> Option<&[u8]> {
        self.bibliography.as_ref()?.observations.bytes()
    }

    pub fn effective(&self, files: &[GeneratedFile]) -> Vec<GeneratedFile> {
        self.state.effective(files, same_path)
    }

    pub fn stable(&self, number: usize, files: &[GeneratedFile]) -> Result<bool, String> {
        if files.is_empty()
            && self
                .bibliography
                .as_ref()
                .is_some_and(|bib| matches!(bib.mode, Mode::Explicit(_)))
        {
            return Ok(false);
        }
        self.state.stable(number, files, same_path)
    }

    pub fn report(&self) -> Result<(), String> {
        if let Some(bib) = &self.bibliography {
            for notice in bib.pending.iter().flatten() {
                eprintln!("{notice}");
            }
            for warning in &bib.warnings {
                eprintln!("{warning}");
            }
            write_messages(&bib.messages).map_err(|error| error.to_string())?;
        }
        Ok(())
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
        base: &LocalFiles,
        map: &mut SourceMap,
        primary: &Path,
        initialization: Option<(&SourceMap, usize)>,
    ) -> Result<LocalFiles, Box<dyn Error>> {
        let count = initialization.map_or(map.generated_files.len(), |(_, count)| count);
        let files = &map.generated_files[..count];
        let mut next = base.for_pass(files)?;
        if let Some(bib) = &mut self.bibliography {
            bib.prepare(files, &mut next, &mut self.inputs)?;
        }
        self.validate(map, primary, initialization)?;
        self.inputs.start_pass(&next);
        map.generated_files.truncate(count);
        self.state.retain(std::mem::take(&mut map.generated_files));
        Ok(next)
    }
}

fn write_messages(messages: &[Vec<u8>]) -> io::Result<()> {
    if !messages.is_empty() {
        let mut out = io::stdout().lock();
        for message in messages {
            out.write_all(message)?;
            out.write_all(b"\n")?;
        }
    }
    Ok(())
}

impl Bibliography<'_> {
    fn lookup(config: &Config) -> io::Result<BibliographyLookup> {
        let trees: Vec<_> = config
            .trees
            .iter()
            .map(|tree| tree.root().to_owned())
            .collect();
        BibliographyLookup::new(&config.roots, &trees)
    }

    fn supplied(
        auxiliary: &Path,
        inputs: &mut BuildInputs,
        pending: &mut Option<Vec<String>>,
    ) -> Result<bool, Box<dyn Error>> {
        let bbl = auxiliary.with_extension("bbl");
        let filename = bbl.file_name().unwrap_or_default().to_string_lossy();
        match std::fs::metadata(&bbl) {
            Ok(info) if info.is_file() => {
                inputs.protect(&bbl)?;
                notice(
                    pending,
                    format!(
                        "Using existing bibliography {filename}. Use --bibtex to regenerate it."
                    ),
                );
                Ok(true)
            }
            Ok(_) => Err(format!("expected a bibliography file at {}", bbl.display()).into()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(format!("cannot inspect {}: {error}", bbl.display()).into()),
        }
    }

    fn prepare(
        &mut self,
        files: &[GeneratedFile],
        next: &mut LocalFiles,
        inputs: &mut BuildInputs,
    ) -> Result<(), Box<dyn Error>> {
        // A subsequent pass can change or remove a citation.
        self.warnings.clear();
        self.messages.clear();
        let name = self.auxiliary.to_string_lossy();
        let generated = files.iter().any(|f| same_path(&f.path, &name));
        let lookup = match &mut self.mode {
            Mode::Supplied => return Ok(()),
            Mode::Explicit(lookup) => {
                if !generated {
                    return Err(format!("--bibtex needs the generated AUX file {name}").into());
                }
                lookup
            }
            Mode::Automatic(lookup) => {
                let config = self.config;
                if !generated || !bibliography_requested(&self.auxiliary, next, &config.roots)? {
                    return Ok(());
                }
                if let Some(lookup) = lookup {
                    lookup
                } else {
                    if Self::supplied(&self.auxiliary, inputs, &mut self.pending)? {
                        self.mode = Mode::Supplied;
                        return Ok(());
                    }
                    let filename = self
                        .auxiliary
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy();
                    notice(
                        &mut self.pending,
                        format!("Running BibTeX in memory for {filename}."),
                    );
                    lookup.insert(Self::lookup(config)?)
                }
            }
        };
        let prepared =
            prepare_bibliography_observed(&self.auxiliary, lookup, next, 2, |name, path, data| {
                self.observations.input(name, path, data);
            })?;
        if self.pending.is_some() && prepared.status != JobStatus::Success {
            return Err("bibliography processing failed".into());
        }
        let automatic = matches!(self.mode, Mode::Automatic(_));
        let defer = self.config.build && prepared.status == JobStatus::Success;
        for diagnostic in prepared.diagnostics {
            let path = diagnostic.location.path.as_ref();
            let text = if !automatic || prepared.inputs.contains(path) {
                diagnostic.to_string()
            } else {
                // Staged input offsets need not correspond to any file on disk.
                let name = self
                    .auxiliary
                    .parent()
                    .and_then(|root| path.strip_prefix(root).ok())
                    .unwrap_or(path);
                let severity = match diagnostic.severity {
                    Severity::Error => "error",
                    Severity::Warning => "warning",
                };
                format!(
                    "BibTeX {severity} (in-memory {}): {}",
                    name.display(),
                    diagnostic.message
                )
            };
            if defer && diagnostic.severity == Severity::Warning {
                self.warnings.push(text);
            } else {
                notice(&mut self.pending, text);
            }
        }
        if self.config.verbose {
            if defer {
                self.messages = prepared.messages;
            } else {
                write_messages(&prepared.messages)?;
            }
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
            self.observations.input(extension.as_ref(), &path, &bytes);
            let text = SourceText::from_bytes(bytes)?;
            next.overlay_source_text(&path, text.clone())?;
            if automatic {
                inputs.protect(&path)?;
                continue;
            }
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

fn notice(pending: &mut Option<Vec<String>>, message: String) {
    if let Some(pending) = pending {
        pending.push(message);
    } else {
        eprintln!("{message}");
    }
}
