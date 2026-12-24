use super::TexEngine;
use super::parameters::{
    PDF_COMPRESS_LEVEL, PDF_MAJOR_VERSION, PDF_MINOR_VERSION, PDF_OBJ_COMPRESS_LEVEL, PDF_OUTPUT,
    PDF_PAGES_ATTR,
};
use crate::pdf_objects::PdfEntries;
use crate::{CompileError, Origin, PdfVersion};

/// Output explicitly selected by the source or its format.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TexOutputMode {
    Dvi,
    Pdf,
}

/// Trailer identifier policy requested by `\pdftrailerid`.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum PdfTrailerId {
    #[default]
    Default,
    Suppressed,
    Seeded([u8; 16]),
}

pub(crate) const MAX_PDF_TRAILER_SEED_BYTES: usize = 1024 * 1024;

/// Cumulative eligibility of non-stream objects for PDF object streams.
#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub enum PdfObjectCompression {
    #[default]
    Disabled,
    Native,
    Imported,
    DocumentInfo,
}

/// Compression requested at a particular PDF stream write.
#[derive(Clone, Copy, Debug, Default)]
pub struct PdfStreamCompression(i64);

impl PdfStreamCompression {
    pub(super) fn validate(self) -> Result<(), String> {
        if self.0 > 9 {
            return Err(format!(
                "invalid \\pdfcompresslevel {}. PDF stream compression supports levels 1 through 9",
                self.0
            ));
        }
        Ok(())
    }

    /// Encode a generated payload, returning None when the writer should keep it raw.
    pub fn encode(self, bytes: &[u8]) -> Result<Option<Vec<u8>>, String> {
        self.validate()?;
        let level = self.0 as u8;
        let encode = || crate::deflate::encode_zlib_level(bytes, level);
        Ok((self.0 > 0).then(|| crate::stream_memo::compress(bytes, level, encode)))
    }

    /// Encode a Type 1 program whose encrypted section starts after its clear text.
    pub fn encode_type1(self, bytes: &[u8], clear_len: usize) -> Result<Option<Vec<u8>>, String> {
        self.validate()?;
        Ok((self.0 > 0)
            .then(|| crate::deflate::encode_zlib_with_random_tail(bytes, clear_len, self.0 as u8)))
    }
}

#[derive(Clone)]
pub(super) struct OutputLock {
    // An unset register reads as zero while retaining the legacy host choice.
    selected: Option<i64>,
    origin: Origin,
    pdf_header: Option<PdfHeader>,
}

#[derive(Clone, Copy)]
struct PdfHeader {
    version: Option<PdfVersion>,
    object_compression: PdfObjectCompression,
}

impl TexEngine<'_> {
    /// An unset register reads as 9 in TeX but preserves the host's raw output.
    pub fn pdf_stream_compression(&self) -> PdfStreamCompression {
        if matches!(self.fixed_output_mode(), Some((TexOutputMode::Dvi, _))) {
            return PdfStreamCompression::default();
        }
        PdfStreamCompression(
            self.counts
                .get(&PDF_COMPRESS_LEVEL)
                .copied()
                .unwrap_or_default(),
        )
    }

    /// Return the explicit output mode and the operation that fixed it.
    /// With no selection, the caller's configured renderer can handle legacy source.
    pub fn fixed_output_mode(&self) -> Option<(TexOutputMode, Origin)> {
        let lock = self.output_lock.as_ref()?;
        let mode = if lock.selected? > 0 {
            TexOutputMode::Pdf
        } else {
            TexOutputMode::Dvi
        };
        Some((mode, lock.origin))
    }

    /// Return the exact version selected when the job started writing PDF output.
    pub fn fixed_pdf_version(&self) -> Option<PdfVersion> {
        self.output_lock.as_ref()?.pdf_header?.version
    }

    /// Effective policy at first PDF output, independent of later register assignments.
    pub fn fixed_pdf_object_compression(&self) -> PdfObjectCompression {
        self.output_lock
            .as_ref()
            .and_then(|lock| lock.pdf_header)
            .map(|header| header.object_compression)
            .unwrap_or_default()
    }

    /// Requested trailer identifier policy, retained independently of the catalog.
    pub fn pdf_trailer_id(&self) -> PdfTrailerId {
        match &self.pdf_trailer_seed {
            None => PdfTrailerId::Default,
            Some(seed) if seed.is_empty() => PdfTrailerId::Suppressed,
            Some(seed) => PdfTrailerId::Seeded(super::utilities::md5_digest(seed)),
        }
    }

    /// Bitmask of pdfTeX automatic information fields suppressed from the PDF.
    pub fn pdf_suppress_ptex_info(&self) -> i64 {
        self.count_value(super::parameters::PDF_SUPPRESS_PTEX_INFO)
    }

    /// Parse the final scoped page-tree attributes for the job.
    pub fn parse_pdf_pages_attr(&mut self) -> Result<Option<PdfEntries>, CompileError> {
        let explicit_dvi = matches!(self.fixed_output_mode(), Some((TexOutputMode::Dvi, _)))
            || (self.output_lock.is_none()
                && self
                    .counts
                    .get(&PDF_OUTPUT)
                    .is_some_and(|value| *value <= 0));
        if explicit_dvi {
            return Ok(None);
        }
        let Some(tokens) = self.toks.get(&PDF_PAGES_ATTR).cloned() else {
            return Ok(None);
        };
        let Some(first) = tokens.first() else {
            return Ok(None);
        };
        let bytes = self.whatsit_bytes(&tokens, first.origin)?;
        PdfEntries::parse_with_budget(&bytes, &mut self.pdf_input_budget, Some(first.origin))
            .map(Some)
            .map_err(|detail| {
                self.source_map
                    .error(first.origin, format!(r"\pdfpagesattr: {detail}"))
            })
    }

    pub(super) fn check_pdf_output(
        &self,
        command: &str,
        origin: Origin,
    ) -> Result<(), CompileError> {
        if self
            .counts
            .get(&PDF_OUTPUT)
            .is_some_and(|value| *value <= 0)
        {
            return Err(self.source_map.error(
                origin,
                format!("\\{command} is unavailable in DVI mode (\\pdfoutput <= 0)"),
            ));
        }
        Ok(())
    }

    pub(super) fn start_pdf_output(&mut self, origin: Origin) -> Result<(), CompileError> {
        self.fix_output_mode(true, origin)
    }

    pub(super) fn fix_shipout_mode(&mut self, origin: Origin) -> Result<(), CompileError> {
        let writes_pdf_header = self.counts.get(&PDF_OUTPUT).is_none_or(|value| *value > 0);
        self.fix_output_mode(writes_pdf_header, origin)
    }

    pub(super) fn finish_pdf_output(&mut self, origin: Origin) -> Result<(), CompileError> {
        self.finish_pdf_links()?;
        if let Some(reference) = self
            .pdf_catalog
            .as_ref()
            .and_then(|catalog| catalog.metadata)
        {
            let id = reference.object;
            self.images
                .shipped_objects
                .iter()
                .find(|object| object.id == id)
                .ok_or("has no emitted source object")
                .and_then(|object| object.body.check_metadata())
                .map_err(|detail| {
                    self.source_map.error(
                        reference.origin,
                        format!(r"\pdfcatalog: /Metadata {id} 0 R {detail}"),
                    )
                })?;
        }
        if !self.shipped_pages().is_empty()
            && let Some(header) = self.output_lock.as_ref().and_then(|lock| lock.pdf_header)
        {
            self.check_pdf_version(header, origin)?;
        }
        Ok(())
    }

    fn fix_output_mode(
        &mut self,
        writes_pdf_header: bool,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let selected = self.counts.get(&PDF_OUTPUT).copied();
        if let Some(lock) = &self.output_lock
            && lock.selected.unwrap_or_default() != selected.unwrap_or_default()
        {
            return Err(self.source_map.error(
                origin,
                "\\pdfoutput can only be changed before anything is written to the output",
            ));
        }
        let previous_header = self.output_lock.as_ref().and_then(|lock| lock.pdf_header);
        let pdf_header = if !writes_pdf_header {
            previous_header
        } else if let Some(header) = previous_header {
            self.check_pdf_version(header, origin)?;
            Some(header)
        } else {
            let level = self.count_value(PDF_OBJ_COMPRESS_LEVEL);
            // Object streams force the TeX version defaults even if neither
            // register was assigned. Otherwise the host may choose its version.
            let version = if self.has_pdf_version() || level > 0 {
                Some(self.pdf_version().ok_or_else(|| {
                    let major = self.count_value(PDF_MAJOR_VERSION);
                    let minor = self.count_value(PDF_MINOR_VERSION);
                    self.source_map.error(
                        origin,
                        format!("unsupported \\pdfminorversion {minor} with \\pdfmajorversion {major}. Native output supports PDF 1.4 through 1.7 or 2.0"),
                    )
                })?)
            } else {
                None
            };
            let object_compression = match level {
                ..=0 => PdfObjectCompression::Disabled,
                _ if version < Some(PdfVersion::V1_5) => {
                    self.queue_execution_warning(
                        origin,
                        "\\pdfobjcompresslevel > 0 requires PDF-1.5 or greater. Object streams disabled now.".into(),
                    )?;
                    PdfObjectCompression::Disabled
                }
                1 => PdfObjectCompression::Native,
                2 => PdfObjectCompression::Imported,
                _ => PdfObjectCompression::DocumentInfo,
            };
            Some(PdfHeader {
                version,
                object_compression,
            })
        };
        self.output_lock
            .get_or_insert(OutputLock {
                selected,
                origin,
                pdf_header: None,
            })
            .pdf_header = pdf_header;
        Ok(())
    }

    fn has_pdf_version(&self) -> bool {
        self.counts.contains_key(&PDF_MAJOR_VERSION) || self.counts.contains_key(&PDF_MINOR_VERSION)
    }

    fn pdf_version(&self) -> Option<PdfVersion> {
        match (
            self.count_value(PDF_MAJOR_VERSION),
            self.count_value(PDF_MINOR_VERSION),
        ) {
            (1, minor @ 4..=7) => PdfVersion::from_pdf1_minor(minor),
            (2, 0) => Some(PdfVersion::V2_0),
            _ => None,
        }
    }

    fn check_pdf_version(&self, header: PdfHeader, origin: Origin) -> Result<(), CompileError> {
        let unchanged = match header.version {
            Some(version) => self.pdf_version() == Some(version),
            None => !self.has_pdf_version(),
        };
        if !unchanged {
            return Err(self.source_map.error(
                origin,
                "PDF version cannot be changed after data is written to the PDF file",
            ));
        }
        Ok(())
    }
}

impl OutputLock {
    pub(super) fn encode(&self, w: &mut super::format_io::Encoder) -> Result<(), String> {
        w.origin(self.origin)?;
        w.bool(self.selected.is_some())?;
        if let Some(value) = self.selected {
            w.i64(value)?;
        }
        w.bool(self.pdf_header.is_some())?;
        if let Some(header) = self.pdf_header {
            w.string(header.version.map_or("", PdfVersion::as_str))?;
            w.u8(match header.object_compression {
                PdfObjectCompression::Disabled => 0,
                PdfObjectCompression::Native => 1,
                PdfObjectCompression::Imported => 2,
                PdfObjectCompression::DocumentInfo => 3,
            })?;
        }
        Ok(())
    }

    pub(super) fn decode(d: &mut super::format_io::Decoder<'_>) -> Result<Self, String> {
        let origin = d.origin()?;
        let selected = d.bool()?.then(|| d.i64()).transpose()?;
        let pdf_header = if d.bool()? {
            let version = match d.bytes(3)? {
                b"" => None,
                s => Some(PdfVersion::parse(s)?),
            };
            let object_compression = match d.u8()? {
                0 => PdfObjectCompression::Disabled,
                1 => PdfObjectCompression::Native,
                2 => PdfObjectCompression::Imported,
                3 => PdfObjectCompression::DocumentInfo,
                _ => return d.fail("invalid PDF compression"),
            };
            Some(PdfHeader {
                version,
                object_compression,
            })
        } else {
            None
        };
        Ok(Self {
            selected,
            origin,
            pdf_header,
        })
    }
}
