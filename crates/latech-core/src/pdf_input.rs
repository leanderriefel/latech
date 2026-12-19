pub(crate) mod annotations;
pub mod catalog;
mod filters;
mod form;
mod info;
pub(crate) mod links;
pub mod objects;
mod page;
mod syntax;
#[cfg(test)]
mod tests;
pub(crate) mod threads;
mod xref;

pub use form::{EncodedBody, ImportObjectKey, ImportObjectView, ImportSlot, PdfPageImage};
pub use info::PdfInfo;
pub(crate) use page::PageBox;
pub use page::PageGeometry;

use self::syntax::{Syntax, Value};
use self::xref::{Objects, object_error};
use crate::RasterImage;
use std::collections::HashMap;
use std::fmt;
use std::num::NonZeroU32;
use std::rc::Rc;

type PdfResult<T> = Result<T, String>;

const MAX_JOB_DECODED_BYTES: usize = 64 * 1024 * 1024;
const MAX_JOB_STRUCTURE_BYTES: usize = 64 * 1024 * 1024;
const MAX_DECODED_STREAM_BYTES: usize = 16 * 1024 * 1024;
const MAX_JOB_EXPANDED_BYTES: usize = 128 * 1024 * 1024;

#[derive(Clone, Debug)]
pub enum SourceImage {
    Raster(RasterImage),
    RasterWithInterpolation {
        image: RasterImage,
        interpolate: bool,
    },
    Pdf(Rc<PdfPageImage>),
    Form(Rc<crate::ShippedForm>),
}

impl SourceImage {
    pub fn raster_interpolation(&self) -> Option<bool> {
        match self {
            Self::RasterWithInterpolation { interpolate, .. } => Some(*interpolate),
            _ => None,
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct Budget {
    object_input: usize,
    retained: usize,
    decoded: usize,
    expanded: usize,
}

impl Budget {
    fn object_syntax<'a>(&mut self, bytes: &'a [u8]) -> PdfResult<Syntax<'a>> {
        if bytes.len() > MAX_JOB_STRUCTURE_BYTES - self.object_input {
            return Err("PDF object input byte budget exceeded".into());
        }
        self.object_input += bytes.len();
        Ok(Syntax::new(bytes, 0))
    }

    fn can_retain(&self, bytes: usize) -> bool {
        bytes <= MAX_JOB_STRUCTURE_BYTES - self.retained
    }

    fn retain(&mut self, bytes: usize) -> PdfResult<()> {
        if !self.can_retain(bytes) {
            return Err("PDF object and resource budget exceeded".into());
        }
        self.retained += bytes;
        Ok(())
    }

    fn decode_limit(&self) -> usize {
        (MAX_JOB_DECODED_BYTES - self.decoded).min(MAX_DECODED_STREAM_BYTES)
    }

    fn decoded(&mut self, bytes: usize) -> PdfResult<()> {
        if bytes > self.decode_limit() {
            return Err("PDF decoded stream byte budget exceeded".into());
        }
        self.decoded += bytes;
        Ok(())
    }

    fn expand(&mut self, bytes: usize) -> PdfResult<()> {
        if bytes > MAX_JOB_EXPANDED_BYTES - self.expanded {
            return Err("PDF object output budget exceeded".into());
        }
        self.expanded += bytes;
        Ok(())
    }
}

pub(crate) fn destination_name(bytes: &[u8], budget: &mut Budget) -> PdfResult<Rc<[u8]>> {
    let literal = [b"(".as_slice(), bytes, b")"].concat();
    let mut syntax = Syntax::new(&literal, 0);
    let Value::String(name) = syntax.value(budget)? else {
        unreachable!("literal string")
    };
    if syntax.offset != literal.len() || name.is_empty() {
        return Err("invalid or empty PDF destination name".into());
    }
    Ok(name)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct ImageAttributes {
    pub(crate) interpolate: Option<bool>,
    pub(crate) transparency: bool,
}

impl ImageAttributes {
    pub(crate) fn parse(text: &str, budget: &mut Budget) -> Result<Self, InputError> {
        Self::parse_entries(text, budget).map_err(InputError::Attributes)
    }

    fn parse_entries(text: &str, budget: &mut Budget) -> PdfResult<Self> {
        let entries = budget
            .object_syntax(text.as_bytes())?
            .attribute_entries(budget)?;
        let mut attributes = Self::default();
        for (key, value) in entries.entries() {
            match (key.as_ref(), value) {
                (b"Interpolate", Value::Bool(flag)) => attributes.interpolate = Some(*flag),
                (b"Interpolate", _) => {
                    return Err(r"\pdfximage attr /Interpolate requires true or false".into());
                }
                (b"Group", Value::Dict(group)) if Self::valid_group(group) => {
                    attributes.transparency = true
                }
                (b"Group", _) => {
                    return Err(
                        r"unsupported \pdfximage attr /Group, expected non-isolated transparency"
                            .into(),
                    );
                }
                _ => {
                    return Err(
                        r"expected only /Interpolate or a transparency /Group in \pdfximage attr"
                            .into(),
                    );
                }
            }
        }
        Ok(attributes)
    }

    fn valid_group(group: &syntax::Dictionary<syntax::SourceRef>) -> bool {
        group.is_name(b"S", b"Transparency")
            && group
                .entries()
                .iter()
                .all(|(name, value)| match name.as_ref() {
                    b"S" => true,
                    b"Type" => group.is_name(b"Type", b"Group"),
                    b"I" | b"K" => matches!(value, Value::Bool(false)),
                    _ => false,
                })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct PageRequest {
    pub(crate) number: NonZeroU32,
    pub(crate) page_box: PageBox,
    pub(crate) attributes: ImageAttributes,
}

#[derive(Debug)]
pub(crate) enum InputError {
    Read(String),
    Attributes(String),
    Page { number: NonZeroU32, reason: String },
}

impl fmt::Display for InputError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read(reason) | Self::Attributes(reason) => out.write_str(reason),
            Self::Page { number, reason } => write!(out, "page {number}: {reason}"),
        }
    }
}

#[derive(Clone)]
pub(crate) struct PdfInput {
    snapshot: Rc<()>,
    version: crate::PdfVersion,
    objects: Objects,
    pages: Vec<page::PageRecord>,
    imports: form::ImportSources,
    plans: HashMap<PageRequest, Rc<PdfPageImage>>,
}

impl PdfInput {
    pub(crate) fn read(bytes: Rc<[u8]>, budget: &mut Budget) -> Result<Self, InputError> {
        let (mut objects, root, header_version) =
            Objects::open(bytes, budget).map_err(InputError::Read)?;
        let (pages, version) = page::read_tree(&mut objects, root, header_version, budget)
            .map_err(InputError::Read)?;
        Ok(Self {
            snapshot: Rc::new(()),
            version,
            objects,
            pages,
            imports: form::ImportSources::default(),
            plans: HashMap::new(),
        })
    }

    pub(crate) fn page_count(&self) -> u32 {
        self.pages.len() as u32
    }

    pub(crate) fn page(
        self: &mut Rc<Self>,
        request: PageRequest,
        budget: &mut Budget,
    ) -> Result<Rc<PdfPageImage>, InputError> {
        if let Some(page) = self.plans.get(&request) {
            return Ok(Rc::clone(page));
        }
        Rc::make_mut(self)
            .select(request, budget)
            .map_err(|reason| InputError::Page {
                number: request.number,
                reason,
            })
    }

    fn select(&mut self, request: PageRequest, budget: &mut Budget) -> PdfResult<Rc<PdfPageImage>> {
        let record = self
            .pages
            .get(request.number.get() as usize - 1)
            .ok_or_else(|| format!("PDF contains only {} pages", self.page_count()))?;
        let image = form::freeze(
            Rc::clone(&self.snapshot),
            self.version,
            record,
            request,
            &mut self.objects,
            &mut self.imports,
            budget,
        )
        .map_err(|error| object_error(record.reference, error))?;
        budget.retain(size_of::<PageRequest>() + size_of::<Rc<PdfPageImage>>())?;
        let image = Rc::new(image);
        self.plans.insert(request, Rc::clone(&image));
        Ok(image)
    }
}

impl Budget {
    pub(crate) fn checkpoint(&self) -> [usize; 4] {
        [
            self.object_input,
            self.retained,
            self.decoded,
            self.expanded,
        ]
    }

    pub(crate) fn restore_checkpoint(
        &mut self,
        [object_input, retained, decoded, expanded]: [usize; 4],
    ) -> PdfResult<()> {
        if object_input > MAX_JOB_STRUCTURE_BYTES
            || retained > MAX_JOB_STRUCTURE_BYTES
            || decoded > MAX_JOB_DECODED_BYTES
            || expanded > MAX_JOB_EXPANDED_BYTES
            || self.retained > retained
            || self.decoded > decoded
            || self.expanded > expanded
        {
            return Err("invalid restored PDF input budget".into());
        }
        *self = Self {
            object_input,
            retained,
            decoded,
            expanded,
        };
        Ok(())
    }
}

impl PdfInput {
    pub(crate) fn checkpoint_request(&self, image: &Rc<PdfPageImage>) -> Option<PageRequest> {
        self.plans
            .iter()
            .find_map(|(&request, plan)| Rc::ptr_eq(plan, image).then_some(request))
    }
}
