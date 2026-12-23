use super::store::{Reader, Record};
use latech_core::{
    BinaryFileInfo, BinaryInputSource, InputProvider, InputSnapshot, InputSource, JobClock,
    SourceFile, SourceMap, Span,
};
use latech_host::LocalFiles;
use latech_pdf::{IndexedPdfResource, PdfResource};
use std::{cell::RefCell, collections::HashSet, path::Path};

#[derive(Clone, Default)]
pub(super) struct Observations {
    pub data: Record,
    count: usize,
    bytes: usize,
}

impl Observations {
    fn request(&mut self, tag: u8, parent: &str, name: &str) -> Option<()> {
        self.count += 1;
        if self.count > 16_384 {
            return None;
        }
        self.data.raw(&[tag])?;
        self.data.text(parent)?;
        self.data.text(name)
    }

    fn file(
        &mut self,
        files: &LocalFiles,
        path: &str,
        len: usize,
        bytes: Option<&[u8]>,
    ) -> Option<()> {
        self.bytes = self.bytes.checked_add(len)?;
        if self.bytes > 32 * 1024 * 1024 {
            return None;
        }
        self.data.text(path)?;
        self.data.number(len)?;
        let path = Path::new(path);
        if files.is_overlay(path) || path == Path::new("latech:device/unix/null") {
            self.data.raw(&[0])?;
        } else {
            self.data.raw(&[1])?;
            self.data.identity(&path.metadata().ok()?)?;
            if bytes.is_none() {
                self.data.disk(path)?;
            }
        }
        if let Some(bytes) = bytes {
            self.data.content(bytes)?;
        }
        Some(())
    }
}

trait Answer {
    fn record(&self, files: &LocalFiles, log: &mut Observations) -> Option<()>;
}
impl<T: Answer> Answer for Option<T> {
    fn record(&self, files: &LocalFiles, log: &mut Observations) -> Option<()> {
        log.data.raw(&[self.is_some() as u8])?;
        if let Some(answer) = self {
            answer.record(files, log)?;
        }
        Some(())
    }
}
impl Answer for String {
    fn record(&self, _: &LocalFiles, log: &mut Observations) -> Option<()> {
        log.data.text(self)
    }
}
impl Answer for bool {
    fn record(&self, _: &LocalFiles, log: &mut Observations) -> Option<()> {
        log.data.raw(&[*self as u8])
    }
}
impl Answer for InputSource {
    fn record(&self, files: &LocalFiles, log: &mut Observations) -> Option<()> {
        log.file(
            files,
            &self.path,
            self.text.len(),
            Some(self.text.as_bytes()),
        )
    }
}
impl Answer for InputSnapshot {
    fn record(&self, files: &LocalFiles, log: &mut Observations) -> Option<()> {
        log.file(
            files,
            &self.path,
            self.text.len(),
            Some(self.text.as_bytes()),
        )
    }
}
impl Answer for BinaryInputSource {
    fn record(&self, files: &LocalFiles, log: &mut Observations) -> Option<()> {
        log.file(files, &self.path, self.data.len(), Some(&self.data))
    }
}
impl Answer for BinaryFileInfo {
    fn record(&self, files: &LocalFiles, log: &mut Observations) -> Option<()> {
        log.file(files, &self.path, self.byte_len, None)
    }
}

pub(in crate::source) struct Trace(pub(super) RefCell<Option<Observations>>);
impl Trace {
    pub fn bytes(&self) -> Option<Vec<u8>> {
        Some(self.0.borrow().as_ref()?.data.0.clone())
    }

    pub fn provider<'a>(&'a self, files: &'a mut LocalFiles) -> Provider<'a> {
        Provider { files, trace: self }
    }

    fn observe<T: Answer>(
        &self,
        files: &LocalFiles,
        tag: u8,
        parent: &str,
        name: &str,
        value: Option<&T>,
    ) {
        let mut current = self.0.borrow_mut();
        let Some(log) = current.as_mut() else { return };
        if log
            .request(tag, parent, name)
            .and_then(|_| value?.record(files, log))
            .is_none()
        {
            *current = None;
        }
    }

    pub fn pdf(
        &self,
        files: &mut LocalFiles,
        map: &mut SourceMap,
        resource: PdfResource<'_>,
        limit: Option<usize>,
    ) -> Result<Option<BinaryInputSource>, String> {
        let result = files.read_pdf_resource(map, resource, limit);
        if limit.is_some() {
            self.0.replace(None);
        } else {
            let tag = match resource {
                PdfResource::Explicit(_) => 16,
                PdfResource::Indexed(kind) => 17 + indexed_tag(kind),
                PdfResource::LocalOrIndexed(kind) => 25 + indexed_tag(kind),
            };
            self.observe(files, tag, "", resource.filename(), result.as_ref().ok());
        }
        result
    }
}

fn indexed_tag(resource: IndexedPdfResource<'_>) -> u8 {
    use IndexedPdfResource::*;
    match resource {
        PdftexMap => 0,
        DvipsMap => 1,
        VirtualFont(_) => 2,
        FontMetric(_) => 3,
        FontProgram(_) => 4,
        BitmapFont(_) => 5,
        Encoding(_) => 6,
        DvipsHeader(_) => 7,
    }
}

pub(in crate::source) struct Provider<'a> {
    files: &'a mut LocalFiles,
    trace: &'a Trace,
}

macro_rules! lookups {
    ($($tag:literal => $method:ident: $answer:ty),*) => {
        impl InputProvider for Provider<'_> {
            fn job_clock(&self) -> Option<JobClock> {
                let value = self.files.job_clock();
                if value.is_some() {
                    self.trace.0.replace(None);
                }
                self.trace.observe(self.files, 0, "", "", Some(&value.is_none()));
                value
            }
            fn output_path(&mut self, parent: &str, name: &str) -> Result<String, String> {
                let value = self.files.output_path(parent, name);
                self.trace.observe(self.files, 3, parent, name, value.as_ref().ok());
                value
            }
            fn managed_output(&mut self, name: &str) -> Result<bool, String> {
                let value = self.files.managed_output(name);
                self.trace.observe(self.files, 1, "", name, value.as_ref().ok());
                value
            }
            fn same_output_identity(&self, left: &str, right: &str) -> bool {
                let value = self.files.same_output_identity(left, right);
                self.trace.observe(self.files, 2, left, right, Some(&value));
                value
            }
            $(fn $method(&mut self, parent: &str, name: &str) -> Result<$answer, String> {
                let value = self.files.$method(parent, name);
                self.trace.observe(self.files, $tag, parent, name, value.as_ref().ok());
                value
            })*
        }

        pub(super) fn replay(files: &mut LocalFiles, main: &str, expected: &[u8]) -> Option<HashSet<String>> {
            Some(replay_requests(files, main, expected, None)?.0)
        }

        pub(super) fn replay_prefix(
            files: &mut LocalFiles,
            main: &str,
            expected: &[u8],
        ) -> Option<(Observations, latech_host::PrefixInputs)> {
            let journal = latech_host::InputJournal::default();
            let (_, trace) = replay_requests(files, main, expected, Some(&journal))?;
            Some((trace, journal.finish()?))
        }

        fn replay_requests(
            files: &mut LocalFiles,
            main: &str,
            expected: &[u8],
            journal: Option<&latech_host::InputJournal>,
        ) -> Option<(HashSet<String>, Observations)> {
            let mut destinations = HashSet::new();
            let mut map = SourceMap::default();
            map.sources.push(SourceFile {
                path: main.to_owned(), text: "".into(), span: Span { start: 0, end: 0 }, included_from: None,
            });
            let trace = Trace(RefCell::new(Some(Observations::default())));
            let mut reader = Reader(expected);
            while !reader.0.is_empty() {
                let offset = expected.len() - reader.0.len();
                let tag = reader.raw(1)?[0];
                let parent = reader.text()?;
                let name = reader.text()?;
                let mut observed = trace.provider(files);
                let mut recording;
                let provider: &mut dyn InputProvider = if let Some(journal) = journal {
                    recording = journal.record(&mut observed);
                    &mut recording
                } else {
                    &mut observed
                };
                match tag {
                    0 => { provider.job_clock(); }
                    1 => { provider.managed_output(name).ok()?; }
                    2 => { provider.same_output_identity(parent, name); }
                    3 => { destinations.insert(provider.output_path(parent, name).ok()?); }
                    $($tag => { provider.$method(parent, name).ok()?; })*
                    16..=32 if journal.is_none() => {
                        use IndexedPdfResource::*;
                        let kind = [PdftexMap, DvipsMap, VirtualFont(name), FontMetric(name),
                            FontProgram(name), BitmapFont(name), Encoding(name), DvipsHeader(name)];
                        let resource = match tag {
                            16 => PdfResource::Explicit(name),
                            17..=24 => PdfResource::Indexed(kind[usize::from(tag - 17)]),
                            _ => PdfResource::LocalOrIndexed(kind[usize::from(tag - 25)]),
                        };
                        trace.pdf(files, &mut map, resource, None).ok()?;
                    }
                    _ => return None,
                }
                let current = trace.0.borrow();
                let actual = &current.as_ref()?.data.0;
                if expected.get(offset..actual.len())? != actual.get(offset..)? {
                    return None;
                }
                reader = Reader(expected.get(actual.len()..)?);
            }
            Some((destinations, trace.0.into_inner()?))
        }
    };
}

lookups! {
    4 => managed_output_path: Option<String>,
    5 => load: InputSource,
    6 => try_load: Option<InputSource>,
    7 => try_load_source: Option<InputSnapshot>,
    8 => try_load_read_stream: Option<InputSnapshot>,
    9 => load_binary: BinaryInputSource,
    10 => try_load_binary: Option<BinaryInputSource>,
    11 => try_load_file_bytes: Option<BinaryInputSource>,
    12 => file_size: Option<BinaryFileInfo>
}
