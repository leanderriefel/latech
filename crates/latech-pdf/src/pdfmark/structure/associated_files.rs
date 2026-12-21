use super::{NamedObject, ObjectName, StructureObject, StructureTree, string};
use crate::pdfmark::{
    date::PdfDate,
    forms::{FormStreamAttributes, write_form_stream_entries},
    text::PdfTextString,
};
use crate::{MAX_DVIPS_RESOURCE_BYTES, Pdf, pdf_name};
use std::{
    collections::{BTreeMap, HashSet},
    io::Write,
    rc::Rc,
};

#[derive(Clone)]
pub(crate) struct AttachmentInput {
    pub(crate) bytes: Rc<[u8]>,
    checksum: [u8; 16],
}

#[derive(Clone, Default)]
pub(crate) struct AttachmentInputs(Option<Rc<BTreeMap<String, Option<AttachmentInput>>>>);

impl AttachmentInputs {
    pub(crate) fn new<'a>(inputs: impl Iterator<Item = (&'a str, &'a Rc<[u8]>, [u8; 16])>) -> Self {
        let mut files = BTreeMap::new();
        for (path, bytes, checksum) in inputs {
            let name = path
                .rsplit(['/', '\\'])
                .next()
                .expect("path has a final part");
            files
                .entry(name.to_owned())
                .and_modify(|entry| *entry = None)
                .or_insert_with(|| {
                    Some(AttachmentInput {
                        bytes: bytes.clone(),
                        checksum,
                    })
                });
        }
        Self((!files.is_empty()).then(|| Rc::new(files)))
    }

    pub(crate) fn get(&self, name: &str) -> Result<&AttachmentInput, String> {
        match self.0.as_ref().and_then(|files| files.get(name)) {
            Some(Some(input)) if input.bytes.len() <= MAX_DVIPS_RESOURCE_BYTES => Ok(input),
            Some(Some(_)) => Err(format!("pdfmark attachment {name:?} exceeds 4 MiB")),
            Some(None) => Err(format!(
                "pdfmark attachment {name:?} matches multiple checked inputs"
            )),
            None => Err(format!(
                "pdfmark attachment {name:?} was not checksummed by this TeX job"
            )),
        }
    }
}

pub(crate) struct EmbeddedFileAttributes {
    pub subtype: Rc<str>,
    pub modified: PdfDate,
    pub size: usize,
    pub checksum: [u8; 16],
}

pub(crate) struct FileSpec {
    pub filename: Vec<u8>,
    pub unicode_filename: PdfTextString,
    pub relationship: &'static str,
    pub stream: ObjectName,
}

impl FileSpec {
    pub(super) fn write(self, out: &mut Vec<u8>, id: impl Fn(&ObjectName) -> u32) {
        put!(
            out,
            "<< /Type /Filespec /AFRelationship /{} /F ",
            self.relationship
        );
        string(out, &self.filename);
        out.extend_from_slice(b" /UF ");
        string(out, self.unicode_filename.as_bytes());
        let stream = id(&self.stream);
        put!(out, " /EF << /F {stream} 0 R /UF {stream} 0 R >>");
    }
}

pub(super) enum StreamObject {
    Undeclared(Vec<u8>),
    Metadata(Vec<u8>),
    Form {
        attributes: FormStreamAttributes,
        data: Vec<u8>,
    },
    Embedded {
        attributes: EmbeddedFileAttributes,
        bytes: Option<Rc<[u8]>>,
    },
}

impl StreamObject {
    pub(super) fn append(&mut self, name: &str, bytes: Vec<u8>) -> Result<(), String> {
        match self {
            Self::Undeclared(data) | Self::Metadata(data) => {
                if data.is_empty() {
                    *data = bytes;
                } else {
                    data.extend_from_slice(&bytes);
                }
            }
            Self::Form { data, .. } => data.extend_from_slice(&bytes),
            Self::Embedded { .. } => {
                return Err(format!(
                    "byte-string /PUT is unsupported for embedded file {name}"
                ));
            }
        }
        Ok(())
    }

    pub(super) fn set_metadata(&mut self, name: &str) -> Result<(), String> {
        match self {
            Self::Undeclared(data) => *self = Self::Metadata(std::mem::take(data)),
            Self::Metadata(_) => {
                return Err(format!("duplicate metadata attribute /PUT for {name}"));
            }
            Self::Form { .. } => {
                return Err(format!(
                    "form XObject {name} cannot have metadata stream attributes"
                ));
            }
            Self::Embedded { .. } => {
                return Err(format!(
                    "embedded file {name} cannot have metadata stream attributes"
                ));
            }
        }
        Ok(())
    }

    pub(super) fn set_form_attributes(
        &mut self,
        name: &str,
        attributes: FormStreamAttributes,
    ) -> Result<(), String> {
        match self {
            Self::Undeclared(data) => {
                *self = Self::Form {
                    attributes,
                    data: std::mem::take(data),
                };
            }
            Self::Metadata(_) => {
                return Err(format!(
                    "metadata stream {name} cannot have Form XObject attributes"
                ));
            }
            Self::Form { .. } => {
                return Err(format!("duplicate form XObject attribute /PUT for {name}"));
            }
            Self::Embedded { .. } => {
                return Err(format!(
                    "embedded file {name} cannot have Form XObject attributes"
                ));
            }
        }
        Ok(())
    }

    pub(super) fn set_embedded_attributes(
        &mut self,
        name: &str,
        attributes: EmbeddedFileAttributes,
    ) -> Result<(), String> {
        if !matches!(self, Self::Undeclared(data) if data.is_empty()) {
            return Err(format!(
                "embedded file attributes for {name} require a stream without attributes or byte-string data"
            ));
        }
        *self = Self::Embedded {
            attributes,
            bytes: None,
        };
        Ok(())
    }

    pub(super) fn set_embedded_data(
        &mut self,
        name: &str,
        input: AttachmentInput,
    ) -> Result<(), String> {
        let Self::Embedded { attributes, bytes } = self else {
            return Err(format!(
                "file /PUT for {name} requires /EmbeddedFile stream attributes"
            ));
        };
        if bytes.is_some() {
            return Err(format!("duplicate file /PUT for embedded file {name}"));
        }
        if input.bytes.len() != attributes.size {
            return Err(format!(
                "embedded file {name} /Size does not match the checked TeX input"
            ));
        }
        if input.checksum != attributes.checksum {
            return Err(format!(
                "embedded file {name} /CheckSum does not match the checked TeX input"
            ));
        }
        *bytes = Some(input.bytes);
        Ok(())
    }

    pub(super) fn write(
        self,
        pdf: &mut Pdf,
        id: u32,
        resolve: &impl Fn(&ObjectName) -> u32,
        entries: &mut Vec<u8>,
    ) {
        match self {
            Self::Metadata(data) => {
                pdf.stream_with_entries(id, &data, None, b" /Type /Metadata /Subtype /XML")
            }
            Self::Form { attributes, data } => {
                write_form_stream_entries(entries, &attributes, |name| resolve(name));
                pdf.stream_with_entries(id, &data, None, entries);
            }
            Self::Embedded {
                attributes,
                bytes: Some(bytes),
            } => {
                put!(
                    entries,
                    " /Type /EmbeddedFile /Subtype /{} /Params << /ModDate ",
                    pdf_name(&attributes.subtype)
                );
                string(entries, attributes.modified.as_bytes());
                put!(entries, " /Size {} /CheckSum ", attributes.size);
                string(entries, &attributes.checksum);
                entries.extend_from_slice(b" >>");
                pdf.stream_with_entries(id, &bytes, None, entries);
            }
            _ => unreachable!("all reachable stream objects validated"),
        }
    }
}

impl StructureTree {
    pub(super) fn associated_objects(&self) -> Result<HashSet<&ObjectName>, String> {
        let mut seen = HashSet::new();
        let Some(name) = &self.associated_files else {
            return Ok(seen);
        };
        let NamedObject::Array(slots) = self.named_object(name)? else {
            return Err("catalog /AF must reference a named array".into());
        };
        if slots.is_empty() {
            return Err("catalog /AF array must contain a file specification".into());
        }
        seen.insert(name);
        for slot in slots {
            let file = slot
                .as_ref()
                .ok_or("catalog /AF array contains an unset entry")?;
            let StructureObject::FileSpec(spec) = self.object(file)? else {
                return Err(format!(
                    "catalog /AF entry {file} must reference a /Filespec"
                ));
            };
            if !seen.insert(file) {
                return Err(format!("catalog /AF repeats file specification {file}"));
            }
            let NamedObject::Stream(StreamObject::Embedded { bytes, .. }) =
                self.named_object(&spec.stream)?
            else {
                return Err(format!(
                    "/Filespec {file} must reference an /EmbeddedFile stream"
                ));
            };
            if bytes.is_none() {
                return Err(format!("embedded file {} has no file data", spec.stream));
            }
            seen.insert(&spec.stream);
        }
        Ok(seen)
    }
}
