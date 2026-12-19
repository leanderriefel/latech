//! PDF values supplied by TeX, with references in the job's object namespace.
use super::syntax::{Dictionary, Entry, SourceRef, Value};
use super::{Budget, PdfResult, form, links, xref};
use crate::{Origin, PdfStreamCompression};
use std::rc::Rc;

mod catalog;

/// A complete object body, without the indirect object header or endobj.
#[derive(Clone, Debug)]
pub struct PdfObject {
    body: Body,
    encoding: Encoding,
}

#[derive(Clone, Debug)]
enum Body {
    Plain(Value),
    Stream {
        dictionary: Dictionary<SourceRef>,
        bytes: Rc<[u8]>,
        empty: bool,
    },
}

/// A named operation in a source content stream. Names omit the leading slash.
#[derive(Clone, Copy, Debug)]
pub enum LiteralResource<'a> {
    /// An optional named property resource such as a marked-content `/OC` group.
    Properties(&'a [u8]),
    ExtGState(&'a [u8]),
    Shading(&'a [u8]),
    Pattern {
        space: &'a [u8],
        components: usize,
        pattern: &'a [u8],
    },
}

/// Dictionary fields without the enclosing PDF dictionary delimiters.
#[derive(Clone, Debug)]
pub struct PdfEntries {
    dictionary: Dictionary<SourceRef>,
    ordered: Option<Rc<[Entry<SourceRef>]>>,
    encoding: Encoding,
    origin: Option<Origin>,
}

#[derive(Clone, Debug)]
struct Encoding {
    references: Rc<[u32]>,
    size_bound: usize,
}

/// A local destination object body: a named destination string or a
/// `[<page-ref> <view>]` array.
#[derive(Clone, Debug)]
pub enum DestinationObject {
    Named(Rc<[u8]>),
    Page {
        source: u32,
        view: crate::pdf_catalog::StartView,
    },
}

/// A non-widget AcroForm field dictionary referenced by a field tree.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PdfAcroFormField {
    pub partial_name: Option<Rc<[u8]>>,
    pub field_type: Option<Rc<[u8]>>,
    pub parent: Option<u32>,
    pub kids: Vec<u32>,
}

/// A validated indirect AcroForm `/XFA` object body.
#[derive(Clone, Debug)]
pub enum PdfAcroFormXfaObject {
    Stream,
    Packets(Vec<u32>),
}

/// A remote destination object body: a named destination string or a
/// `[<page-index> <view>]` array.
#[derive(Clone, Debug)]
pub enum RemoteDestinationObject {
    Named(Rc<[u8]>),
    Page {
        index: u32,
        view: crate::pdf_catalog::StartView,
    },
}

impl PdfObject {
    /// Parse one value or a stream with a direct, byte-exact /Length.
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        Self::parse_with_budget(bytes, &mut Budget::default())
    }

    pub(crate) fn parse_with_budget(bytes: &[u8], budget: &mut Budget) -> PdfResult<Self> {
        let mut syntax = budget.object_syntax(bytes)?;
        let value = syntax.value(budget)?;
        if syntax.at_end() {
            if matches!(value, Value::Ref(_)) {
                return Err(
                    syntax.error("an indirect reference cannot be the entire PDF object body")
                );
            }
            let encoding = Encoding::new([&value], form::value_size(&value), budget)?;
            return Ok(Self {
                body: Body::Plain(value),
                encoding,
            });
        }
        if !syntax.exact_keyword(b"stream") {
            return Err(syntax.error("unexpected data after PDF value"));
        }
        let Value::Dict(dictionary) = value else {
            return Err(syntax.error("PDF stream requires a dictionary"));
        };
        let length = dictionary
            .get(b"Length")
            .and_then(Value::integer)
            .and_then(|length| usize::try_from(length).ok())
            .ok_or_else(|| syntax.error("PDF stream requires a direct nonnegative /Length"))?;
        let data = &bytes[xref::stream_range(&mut syntax, length)?];
        if !syntax.at_end() {
            return Err(syntax.error("unexpected data after PDF stream"));
        }
        Self::from_stream(dictionary, data, data.is_empty(), budget)
    }

    /// Keep the payload verbatim and derive /Length from its bytes.
    pub fn stream(attributes: &[u8], data: &[u8]) -> Result<Self, String> {
        Self::stream_with_budget(
            attributes,
            data,
            PdfStreamCompression::default(),
            &mut Budget::default(),
        )
    }

    pub(crate) fn stream_with_budget(
        attributes: &[u8],
        data: &[u8],
        compression: PdfStreamCompression,
        budget: &mut Budget,
    ) -> PdfResult<Self> {
        let dictionary = budget
            .object_syntax(attributes)?
            .attribute_entries(budget)?;
        if dictionary.get(b"Length").is_some() {
            return Err("PDF stream /Length is generated automatically".into());
        }
        budget.decoded(data.len())?;
        let compressed = compression.encode(data)?;
        let mut entries = dictionary.entries().to_vec();
        if compressed.is_some() {
            if dictionary.get(b"Filter").is_some() || dictionary.get(b"DecodeParms").is_some() {
                return Err(
                    "PDF stream compression conflicts with explicit /Filter or /DecodeParms".into(),
                );
            }
            budget
                .retain(size_of::<Entry<SourceRef>>() + b"Filter".len() + b"FlateDecode".len())?;
            entries.push((
                Rc::from(b"Filter".as_slice()),
                Value::Name(Rc::from(b"FlateDecode".as_slice())),
            ));
        }
        let bytes = compressed.as_deref().unwrap_or(data);
        budget.retain(size_of::<Entry<SourceRef>>() + b"Length".len())?;
        entries.push((
            Rc::from(b"Length".as_slice()),
            Value::Integer(bytes.len() as i64),
        ));
        entries.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        Self::from_stream(
            Dictionary::from_ordered(entries),
            bytes,
            data.is_empty(),
            budget,
        )
    }

    fn from_stream(
        dictionary: Dictionary<SourceRef>,
        bytes: &[u8],
        empty: bool,
        budget: &mut Budget,
    ) -> PdfResult<Self> {
        budget.retain(bytes.len())?;
        let size =
            form::entries_size(&dictionary) + bytes.len() + b"<< >>\nstream\n\nendstream".len();
        let encoding = Encoding::new(dictionary.entries().iter().map(|(_, v)| v), size, budget)?;
        Ok(Self {
            body: Body::Stream {
                dictionary,
                bytes: Rc::from(bytes),
                empty,
            },
            encoding,
        })
    }

    pub(crate) fn check_metadata(&self) -> Result<(), &'static str> {
        let Body::Stream {
            dictionary, empty, ..
        } = &self.body
        else {
            return Err("must reference a stream");
        };
        if !dictionary.is_name(b"Type", b"Metadata") || !dictionary.is_name(b"Subtype", b"XML") {
            return Err("requires /Type /Metadata and /Subtype /XML");
        }
        if *empty {
            return Err("has no data");
        }
        Ok(())
    }

    pub fn is_stream(&self) -> bool {
        matches!(self.body, Body::Stream { .. })
    }

    /// Whether this object is a directly emitted PDF structure element.
    pub fn is_structure_element(&self) -> bool {
        let Body::Plain(Value::Dict(dictionary)) = &self.body else {
            return false;
        };
        dictionary.is_name(b"Type", b"StructElem")
            && matches!(dictionary.get(b"S"), Some(Value::Name(_)))
            && matches!(dictionary.get(b"P"), Some(Value::Ref(_)))
    }

    pub fn references(&self) -> impl Iterator<Item = u32> + '_ {
        self.encoding.references.iter().copied()
    }

    /// Parse a bounded local GoTo `/D` destination object.
    pub fn destination(&self) -> Result<DestinationObject, String> {
        let Body::Plain(value) = &self.body else {
            return Err(
                "PDF destination object requires a non-empty string or page destination array"
                    .into(),
            );
        };
        match value {
            Value::String(name) if !name.is_empty() => {
                Ok(DestinationObject::Named(Rc::clone(name)))
            }
            Value::Array(values) => {
                let Some((page, operands)) = values.split_first() else {
                    return Err("PDF destination object requires a page reference and view".into());
                };
                let Value::Ref(reference) = page else {
                    return Err("PDF destination object requires a page reference".into());
                };
                if reference.generation != 0 {
                    return Err(
                        "PDF destination object page reference requires generation zero".into(),
                    );
                }
                if reference.number == 0 {
                    return Err("PDF destination object page reference must be positive".into());
                }
                let view =
                    crate::pdf_catalog::StartView::from_values(operands, "PDF destination object")?;
                Ok(DestinationObject::Page {
                    source: reference.number,
                    view,
                })
            }
            _ => Err(
                "PDF destination object requires a non-empty string or page destination array"
                    .into(),
            ),
        }
    }

    /// Parse a bounded remote GoToR `/D` destination object.
    pub fn remote_destination(&self) -> Result<RemoteDestinationObject, String> {
        let Body::Plain(value) = &self.body else {
            return Err(
                "PDF remote destination object requires a non-empty string or page destination array"
                    .into(),
            );
        };
        match value {
            Value::String(name) if !name.is_empty() => {
                Ok(RemoteDestinationObject::Named(Rc::clone(name)))
            }
            Value::Array(values) => {
                let Some((page, operands)) = values.split_first() else {
                    return Err(
                        "PDF remote destination object requires a page index and view".into(),
                    );
                };
                let Value::Integer(index) = page else {
                    return Err(
                        "PDF remote destination object requires an integer page index".into(),
                    );
                };
                let index = u32::try_from(*index).map_err(|_| {
                    "PDF remote destination object page index must be nonnegative"
                })?;
                let view = crate::pdf_catalog::StartView::from_values(
                    operands,
                    "PDF remote destination object",
                )?;
                Ok(RemoteDestinationObject::Page { index, view })
            }
            _ => Err(
                "PDF remote destination object requires a non-empty string or page destination array"
                    .into(),
            ),
        }
    }

    /// Parse a bounded action dictionary referenced indirectly by a link.
    pub fn action(&self) -> Result<links::PdfAction, String> {
        let Body::Plain(Value::Dict(action)) = &self.body else {
            return Err("PDF indirect action object requires a dictionary".into());
        };
        links::action_target(action)
    }

    /// Validate an indirect JavaScript action script body.
    pub fn javascript(&self) -> Result<(), String> {
        match &self.body {
            Body::Plain(Value::String(_)) | Body::Stream { .. } => Ok(()),
            _ => Err("PDF JavaScript object requires a string or stream".into()),
        }
    }

    /// Parse a bounded optional-content catalog `/OCProperties` dictionary.
    pub fn oc_properties(&self) -> Result<crate::pdf_catalog::PdfOcProperties, String> {
        let Body::Plain(Value::Dict(dictionary)) = &self.body else {
            return Err("PDF OCProperties object requires a dictionary".into());
        };
        super::catalog::parse_oc_properties(dictionary)
    }

    /// Minimum PDF version required by this object's own dictionary entries.
    pub fn minimum_version(&self) -> Option<crate::PdfVersion> {
        self.version_requirement().map(|(version, _)| version)
    }

    /// Minimum PDF version and feature label required by this object body.
    pub fn version_requirement(&self) -> Option<(crate::PdfVersion, &'static str)> {
        match &self.body {
            Body::Plain(Value::Dict(dictionary))
                if dictionary.is_name(b"Type", b"OCMD") && dictionary.get(b"VE").is_some() =>
            {
                Some((crate::PdfVersion::V1_6, "PDF optional content /VE"))
            }
            Body::Plain(Value::Dict(dictionary))
                if dictionary.get(b"Fields").is_some() && dictionary.get(b"XFA").is_some() =>
            {
                Some((crate::PdfVersion::V1_5, "PDF AcroForm /XFA"))
            }
            _ => None,
        }
    }

    /// Validate an optional content group referenced by a SetOCGState action.
    pub fn ocg(&self) -> Result<(), String> {
        let Body::Plain(Value::Dict(entries)) = &self.body else {
            return Err("PDF OCG object requires a dictionary".into());
        };
        super::catalog::validate_ocg_dictionary(entries)
    }

    /// Parse a bounded optional content membership dictionary.
    pub fn ocmd(&self) -> Result<crate::pdf_catalog::PdfOcMembership, String> {
        let Body::Plain(Value::Dict(dictionary)) = &self.body else {
            return Err("PDF OCMD object requires a dictionary".into());
        };
        super::catalog::parse_ocmd_dictionary(dictionary, true, "PDF OCMD object")
    }

    /// Parse an indirect optional content configuration dictionary object.
    pub fn oc_configuration(&self) -> Result<crate::pdf_catalog::PdfOcConfiguration, String> {
        let Body::Plain(Value::Dict(dictionary)) = &self.body else {
            return Err("PDF OC configuration object requires a dictionary".into());
        };
        super::catalog::parse_oc_configuration_dictionary(dictionary)
    }

    /// Parse an indirect optional content registry array.
    pub fn oc_registry_array(&self) -> Result<Vec<u32>, String> {
        let Body::Plain(Value::Array(values)) = &self.body else {
            return Err("PDF OC array object requires an array".into());
        };
        super::catalog::parse_oc_reference_array(values, "PDF OC array object", true)
    }

    /// Parse an indirect optional content group reference array.
    pub fn oc_reference_array(&self) -> Result<Vec<u32>, String> {
        let Body::Plain(Value::Array(values)) = &self.body else {
            return Err("PDF OC array object requires an array".into());
        };
        super::catalog::parse_oc_reference_array(values, "PDF OC array object", false)
    }

    /// Parse an indirect optional content order array.
    pub fn oc_order_array(&self) -> Result<Vec<crate::pdf_catalog::PdfOcOrderEntry>, String> {
        let Body::Plain(Value::Array(values)) = &self.body else {
            return Err("PDF OC order object requires an array".into());
        };
        super::catalog::parse_oc_order_array(values, "PDF OC order object")
    }

    /// Parse an indirect optional content radio-button group array.
    pub fn oc_rb_groups(&self) -> Result<Vec<Vec<u32>>, String> {
        let Body::Plain(Value::Array(values)) = &self.body else {
            return Err("PDF OC RBGroups object requires an array".into());
        };
        super::catalog::parse_oc_rb_groups_array(values, "PDF OC RBGroups object")
    }

    /// Parse an indirect optional content usage application array.
    pub fn oc_usage_applications(
        &self,
    ) -> Result<Vec<crate::pdf_catalog::PdfOcUsageApplication>, String> {
        let Body::Plain(Value::Array(values)) = &self.body else {
            return Err("PDF OC usage application object requires an array".into());
        };
        super::catalog::parse_oc_usage_array(values, "PDF OC usage application object")
    }

    /// Parse an indirect AcroForm dictionary object.
    pub fn acro_form(&self) -> Result<crate::pdf_catalog::PdfAcroForm, String> {
        let Body::Plain(Value::Dict(dictionary)) = &self.body else {
            return Err("PDF AcroForm object requires a dictionary".into());
        };
        super::catalog::parse_acro_form(dictionary, &mut Budget::default())
    }

    /// Validate an indirect AcroForm `/DR` category dictionary object.
    pub fn acro_form_resource_category(&self, category: &[u8]) -> Result<(), String> {
        let Body::Plain(Value::Dict(dictionary)) = &self.body else {
            return Err(format!(
                "PDF AcroForm /DR /{} object requires a dictionary",
                String::from_utf8_lossy(category)
            ));
        };
        super::catalog::validate_acro_form_resource_category(category, dictionary)
    }

    fn acro_form_reference_array(&self, field: &str) -> Result<Vec<u32>, String> {
        let Body::Plain(Value::Array(values)) = &self.body else {
            return Err(format!("PDF AcroForm {field} object requires an array"));
        };
        super::catalog::parse_acro_form_references(values, field)
    }

    /// Parse an indirect AcroForm `/Fields` array object.
    pub fn acro_form_fields(&self) -> Result<Vec<u32>, String> {
        self.acro_form_reference_array("/Fields")
    }

    /// Parse an indirect AcroForm `/CO` array object.
    pub fn acro_form_calculation_order(&self) -> Result<Vec<u32>, String> {
        self.acro_form_reference_array("/CO")
    }

    /// Validate an AcroForm field dictionary body that is not an emitted annotation.
    pub fn acro_form_field(&self) -> Result<PdfAcroFormField, String> {
        let Body::Plain(Value::Dict(dictionary)) = &self.body else {
            return Err("PDF AcroForm field object requires a dictionary".into());
        };
        if let Some(kind) = dictionary.get(b"Type") {
            let valid = matches!(kind, Value::Name(name) if name.as_ref() == b"Annot");
            if valid {
                return Err(
                    "PDF AcroForm field /Type /Annot requires an emitted widget annotation".into(),
                );
            }
            return Err("PDF AcroForm field object must not contain /Type".into());
        }
        let partial_name = match dictionary.get(b"T") {
            None => None,
            Some(Value::String(name)) if !name.is_empty() => Some(Rc::clone(name)),
            Some(Value::String(_)) => {
                return Err("PDF AcroForm field /T requires a nonempty string".into());
            }
            Some(_) => return Err("PDF AcroForm field /T requires a string".into()),
        };
        let field_type = match dictionary.get(b"FT") {
            None => None,
            Some(Value::Name(name)) if matches!(name.as_ref(), b"Btn" | b"Tx" | b"Ch" | b"Sig") => {
                Some(Rc::clone(name))
            }
            Some(Value::Name(_)) => {
                return Err("PDF AcroForm field /FT requires /Btn, /Tx, /Ch or /Sig".into());
            }
            Some(_) => return Err("PDF AcroForm field /FT requires a name".into()),
        };
        let parent = match dictionary.get(b"Parent") {
            None => None,
            Some(Value::Ref(reference)) if reference.generation == 0 && reference.number != 0 => {
                Some(reference.number)
            }
            Some(_) => {
                return Err(
                    "PDF AcroForm field /Parent requires a positive generation-zero reference"
                        .into(),
                );
            }
        };
        let kids = match dictionary.get(b"Kids") {
            None => Vec::new(),
            Some(Value::Array(values)) => {
                if values.is_empty() || values.len() > 4096 {
                    return Err("PDF AcroForm field /Kids requires 1..=4096 references".into());
                }
                let mut kids = Vec::with_capacity(values.len());
                let mut seen = std::collections::BTreeSet::new();
                for value in values.iter() {
                    let Value::Ref(reference) = value else {
                        return Err(
                            "PDF AcroForm field /Kids entries require indirect references".into(),
                        );
                    };
                    if reference.generation != 0 {
                        return Err(
                            "PDF AcroForm field /Kids entry requires generation zero".into()
                        );
                    }
                    if reference.number == 0 {
                        return Err("PDF AcroForm field /Kids entry must be positive".into());
                    }
                    if !seen.insert(reference.number) {
                        return Err(format!(
                            "PDF AcroForm field /Kids repeats reference {} 0 R",
                            reference.number
                        ));
                    }
                    kids.push(reference.number);
                }
                kids
            }
            Some(_) => return Err("PDF AcroForm field /Kids requires an array".into()),
        };
        if partial_name.is_none() && field_type.is_none() && kids.is_empty() {
            return Err("PDF AcroForm field dictionary requires /T, /FT or /Kids".into());
        }
        Ok(PdfAcroFormField {
            partial_name,
            field_type,
            parent,
            kids,
        })
    }

    /// Validate an indirect AcroForm `/XFA` stream or packet-array object.
    pub fn acro_form_xfa(&self) -> Result<PdfAcroFormXfaObject, String> {
        match &self.body {
            Body::Stream { .. } => Ok(PdfAcroFormXfaObject::Stream),
            Body::Plain(Value::Array(values)) => {
                let packets = super::catalog::parse_acro_form_xfa_packets(
                    values,
                    "PDF AcroForm /XFA object",
                )?;
                Ok(PdfAcroFormXfaObject::Packets(
                    packets.into_iter().map(|packet| packet.stream).collect(),
                ))
            }
            _ => Err(
                "PDF AcroForm /XFA object requires a stream or an array of name/stream pairs"
                    .into(),
            ),
        }
    }

    /// Parse a structure destination array `[<StructElem-ref> <view>]`.
    pub fn structure_destination(
        &self,
    ) -> Result<crate::pdf_catalog::SourceStructureDestination, String> {
        let Body::Plain(Value::Array(values)) = &self.body else {
            return Err("PDF structure destination object requires an array".into());
        };
        let Some((element, operands)) = values.split_first() else {
            return Err(
                "PDF structure destination object requires a structure element and view".into(),
            );
        };
        let Value::Ref(reference) = element else {
            return Err(
                "PDF structure destination object requires a structure element reference".into(),
            );
        };
        if reference.generation != 0 {
            return Err(
                "PDF structure destination object reference requires generation zero".into(),
            );
        }
        if reference.number == 0 {
            return Err("PDF structure destination object reference must be positive".into());
        }
        let view = crate::pdf_catalog::StartView::from_values(
            operands,
            "PDF structure destination object",
        )?;
        Ok(crate::pdf_catalog::SourceStructureDestination {
            source: reference.number,
            view,
        })
    }

    /// Validate an indirect SubmitForm URL file specification dictionary.
    pub fn submit_form_url(&self) -> Result<Rc<[u8]>, String> {
        let Body::Plain(Value::Dict(dictionary)) = &self.body else {
            return Err(
                "PDF SubmitForm URL file specification object requires a dictionary".into(),
            );
        };
        super::links::parse_submit_form_file_spec(dictionary)
    }

    /// Validate an indirect source thread dictionary body.
    pub fn thread(&self) -> Result<(), String> {
        let Body::Plain(Value::Dict(dictionary)) = &self.body else {
            return Err("PDF thread object requires a dictionary".into());
        };
        if let Some(kind) = dictionary.get(b"Type")
            && !matches!(kind, Value::Name(name) if name.as_ref() == b"Thread")
        {
            return Err("PDF thread object /Type requires /Thread".into());
        }
        let Some(Value::Ref(first)) = dictionary.get(b"F") else {
            return Err("PDF thread object requires a first bead /F reference".into());
        };
        if first.generation != 0 || first.number == 0 {
            return Err(
                "PDF thread object /F reference requires generation zero and a positive object number"
                    .into(),
            );
        }
        Ok(())
    }

    /// Validate an indirect source bead dictionary body.
    pub fn bead(&self) -> Result<(), String> {
        let Body::Plain(Value::Dict(dictionary)) = &self.body else {
            return Err("PDF bead object requires a dictionary".into());
        };
        if let Some(kind) = dictionary.get(b"Type")
            && !matches!(kind, Value::Name(name) if name.as_ref() == b"Bead")
        {
            return Err("PDF bead object /Type requires /Bead".into());
        }
        for key in ["V", "N", "P"] {
            let valid = matches!(
                dictionary.get(key.as_bytes()),
                Some(Value::Ref(reference)) if reference.generation == 0 && reference.number != 0
            );
            if !valid {
                return Err(format!(
                    "PDF bead object requires a generation-zero /{key} reference"
                ));
            }
        }
        if let Some(Value::Ref(reference)) = dictionary.get(b"T")
            && (reference.generation != 0 || reference.number == 0)
        {
            return Err("PDF bead object /T reference requires generation zero".into());
        }
        let rect = match dictionary.get(b"R") {
            Some(Value::Array(values)) => {
                values.len() == 4
                    && values
                        .iter()
                        .all(|value| value.numeric().is_some_and(f64::is_finite))
            }
            Some(Value::Ref(reference)) => reference.generation == 0 && reference.number != 0,
            _ => false,
        };
        if !rect {
            return Err("PDF bead object requires a four-number /R array or reference".into());
        }
        Ok(())
    }

    /// Validate a FileSpec object and return its non-empty `/F` file name.
    pub fn filespec_name(&self) -> Result<Rc<[u8]>, String> {
        let Body::Plain(Value::Dict(entries)) = &self.body else {
            return Err("PDF FileSpec object requires a dictionary".into());
        };
        match entries.get(b"Type") {
            None => {}
            Some(Value::Name(kind)) if kind.as_ref() == b"Filespec" => {}
            Some(_) => return Err("PDF FileSpec object /Type requires /Filespec".into()),
        }
        let Some(Value::String(name)) = entries.get(b"F") else {
            return Err("PDF FileSpec object requires a non-empty file string /F".into());
        };
        if name.is_empty() {
            return Err("PDF FileSpec object requires a non-empty file string /F".into());
        }
        Ok(Rc::clone(name))
    }

    /// Relocate logical references, leaving string contents and stream data opaque.
    pub fn encode(&self, resolve: impl Fn(u32) -> Result<u32, String>) -> Result<Vec<u8>, String> {
        let mut out = self.encoding.buffer()?;
        let relocate = |reference: &SourceRef| destination(reference, &resolve);
        match &self.body {
            Body::Plain(value) => form::encode_value(value, relocate, &mut out)?,
            Body::Stream {
                dictionary, bytes, ..
            } => {
                out.extend_from_slice(b"<<");
                form::encode_entries(dictionary, relocate, &mut out)?;
                out.extend_from_slice(b" >>\nstream\n");
                out.extend_from_slice(bytes);
                out.extend_from_slice(b"\nendstream");
            }
        }
        Ok(out)
    }
}

impl PdfEntries {
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        Self::parse_with_budget(bytes, &mut Budget::default(), None)
    }

    pub(crate) fn parse_with_budget(
        bytes: &[u8],
        budget: &mut Budget,
        origin: Option<Origin>,
    ) -> PdfResult<Self> {
        let dictionary = budget.object_syntax(bytes)?.attribute_entries(budget)?;
        Self::from_dictionary(dictionary, origin, budget)
    }

    pub(super) fn from_dictionary(
        dictionary: Dictionary<SourceRef>,
        origin: Option<Origin>,
        budget: &mut Budget,
    ) -> PdfResult<Self> {
        let encoding = Encoding::new(
            dictionary.entries().iter().map(|(_, v)| v),
            form::entries_size(&dictionary),
            budget,
        )?;
        Ok(Self {
            dictionary,
            ordered: None,
            encoding,
            origin,
        })
    }

    pub(super) fn from_ordered_entries(
        entries: Vec<Entry<SourceRef>>,
        origin: Option<Origin>,
        budget: &mut Budget,
    ) -> PdfResult<Self> {
        let mut latest = std::collections::BTreeMap::new();
        for (key, value) in &entries {
            latest.insert(Rc::clone(key), value.clone());
        }
        let dictionary = Dictionary::from_ordered(latest.into_iter().collect());
        let encoding = Encoding::new(
            entries.iter().map(|(_, value)| value),
            form::entry_slice_size(&entries),
            budget,
        )?;
        Ok(Self {
            dictionary,
            ordered: Some(entries.into()),
            encoding,
            origin,
        })
    }

    /// First source token of a TeX operand, absent for standalone byte input.
    pub fn origin(&self) -> Option<Origin> {
        self.origin
    }

    pub fn keys(&self) -> impl Iterator<Item = &[u8]> {
        self.dictionary
            .entries()
            .iter()
            .map(|(key, _)| key.as_ref())
    }

    pub fn encoded_size_bound(&self) -> usize {
        self.encoding.size_bound
    }

    pub fn same_fields(&self, other: &Self) -> bool {
        self.dictionary == other.dictionary && self.ordered == other.ordered
    }

    pub fn indirect_reference(&self, key: &[u8]) -> Option<u32> {
        match self.dictionary.get(key)? {
            Value::Ref(reference) => Some(reference.number),
            _ => None,
        }
    }

    pub fn contains(&self, key: &[u8]) -> bool {
        self.dictionary.get(key).is_some()
    }

    pub fn references(&self) -> impl Iterator<Item = u32> + '_ {
        self.encoding.references.iter().copied()
    }

    /// PGF populates reserved dictionaries after shipout. Resolve only the
    /// category, its named entry, and the directly referenced object bodies.
    pub fn check_literal<'a>(
        &'a self,
        resource: LiteralResource<'_>,
        resolve: impl Fn(u32) -> Option<&'a PdfObject>,
        form_attributes: impl Fn(u32) -> Option<&'a PdfEntries>,
    ) -> Result<(), String> {
        self.check_literal_version(resource, resolve, form_attributes)
            .map(|_| ())
    }

    /// Validate a literal resource and report any PDF version it requires.
    pub fn check_literal_version<'a>(
        &'a self,
        resource: LiteralResource<'_>,
        resolve: impl Fn(u32) -> Option<&'a PdfObject>,
        form_attributes: impl Fn(u32) -> Option<&'a PdfEntries>,
    ) -> Result<Option<crate::PdfVersion>, String> {
        let mut required_version = None;
        fn plain<'a>(
            value: &'a Value,
            resolve: &impl Fn(u32) -> Option<&'a PdfObject>,
        ) -> Option<&'a Value> {
            let Value::Ref(id) = value else {
                return Some(value);
            };
            match &resolve(id.number)?.body {
                Body::Plain(value) => Some(value),
                Body::Stream { .. } => None,
            }
        }
        let entry = |category: &[u8], name: &[u8]| {
            let group = plain(self.dictionary.get(category)?, &resolve)?;
            group.dictionary()?.get(name)
        };
        let invalid_oc = |detail: Option<String>| {
            match detail {
            Some(detail) => format!(
                "PDF literal /OC marked content requires an OCG /Properties resource or OCMD /Properties resource: {detail}"
            ),
            None => {
                "PDF literal /OC marked content requires an OCG /Properties resource or OCMD /Properties resource"
                    .to_string()
            }
        }
        };
        match resource {
            LiteralResource::Properties(name) => {
                let Some(property) = entry(b"Properties", name) else {
                    return Err("missing PDF literal /Properties resource".into());
                };
                match property {
                    Value::Ref(id) => {
                        let Some(object) = resolve(id.number) else {
                            return Err(invalid_oc(None));
                        };
                        if let Err(error) = object.ocg() {
                            if matches!(&object.body, Body::Plain(Value::Dict(dictionary))
                                if dictionary.is_name(b"Type", b"OCG"))
                            {
                                return Err(invalid_oc(Some(error)));
                            }
                        } else {
                            return Ok(None);
                        }
                        let membership = object.ocmd().map_err(|error| invalid_oc(Some(error)))?;
                        if membership.visibility.is_some() {
                            required_version = Some(crate::PdfVersion::V1_6);
                        }
                        for source in membership.group_references() {
                            let valid = resolve(source).is_some_and(|object| object.ocg().is_ok());
                            if !valid {
                                return Err(invalid_oc(Some(format!(
                                    "PDF OCMD references invalid OCG object {source} 0 R"
                                ))));
                            }
                        }
                    }
                    value => {
                        let Some(dictionary) = value.dictionary() else {
                            return Err(invalid_oc(None));
                        };
                        match super::catalog::parse_oc_property_list(
                            dictionary,
                            true,
                            "PDF literal /OC property resource",
                        )
                        .map_err(|error| invalid_oc(Some(error)))?
                        {
                            crate::pdf_catalog::PdfOcPropertyList::Group => {}
                            crate::pdf_catalog::PdfOcPropertyList::Membership(membership) => {
                                if membership.visibility.is_some() {
                                    required_version = Some(crate::PdfVersion::V1_6);
                                }
                                for source in membership.group_references() {
                                    let valid =
                                        resolve(source).is_some_and(|object| object.ocg().is_ok());
                                    if !valid {
                                        return Err(invalid_oc(Some(format!(
                                            "PDF OCMD references invalid OCG object {source} 0 R"
                                        ))));
                                    }
                                }
                            }
                        }
                    }
                }
            }
            LiteralResource::ExtGState(name) => {
                let state = entry(b"ExtGState", name)
                    .and_then(|v| plain(v, &resolve))
                    .and_then(Value::dictionary)
                    .ok_or("missing or invalid PDF literal /ExtGState resource")?;
                if !valid_graphics_state(state, &form_attributes) {
                    return Err("unsupported or invalid PDF literal /ExtGState resource".into());
                }
            }
            LiteralResource::Shading(name) => {
                let shading = entry(b"Shading", name)
                    .and_then(|v| plain(v, &resolve))
                    .and_then(Value::dictionary)
                    .ok_or("missing or invalid PDF literal /Shading resource")?;
                let count = match shading.get(b"ShadingType").and_then(Value::integer) {
                    Some(2) => 4,
                    Some(3) => 6,
                    _ => return Err("unsupported PDF literal shading type".into()),
                };
                if !numeric_array(shading.get(b"Coords"), count)
                    || !matches!(shading.get(b"ColorSpace"), Some(Value::Name(_)))
                    || !matches!(
                        shading.get(b"Function"),
                        Some(Value::Dict(_) | Value::Ref(_) | Value::Array(_))
                    )
                {
                    return Err("invalid PDF literal shading parameters".into());
                }
            }
            LiteralResource::Pattern {
                space,
                components,
                pattern,
            } => {
                let paint = if space == b"Pattern" && components == 0 {
                    1
                } else {
                    let colors = entry(b"ColorSpace", space).and_then(|v| plain(v, &resolve));
                    if !pattern_space(colors, components) {
                        return Err(
                            "missing or incompatible PDF literal pattern color space".into()
                        );
                    }
                    2
                };
                let Some(Value::Ref(id)) = entry(b"Pattern", pattern) else {
                    return Err("missing PDF literal /Pattern resource".into());
                };
                let Some(Body::Stream { dictionary, .. }) =
                    resolve(id.number).map(|object| &object.body)
                else {
                    return Err("PDF literal tiling pattern must be a stream".into());
                };
                if !dictionary.is_name(b"Type", b"Pattern")
                    || dictionary.get(b"PatternType").and_then(Value::integer) != Some(1)
                    || dictionary.get(b"PaintType").and_then(Value::integer) != Some(paint)
                    || !matches!(
                        dictionary.get(b"TilingType").and_then(Value::integer),
                        Some(1..=3)
                    )
                    || !numeric_array(dictionary.get(b"BBox"), 4)
                    || ![b"XStep", b"YStep"].iter().all(|key| {
                        dictionary
                            .get(*key)
                            .and_then(Value::numeric)
                            .is_some_and(|n| n.is_finite() && n != 0.)
                    })
                    || dictionary
                        .get(b"Resources")
                        .and_then(|v| plain(v, &resolve))
                        .and_then(Value::dictionary)
                        .is_none()
                    || dictionary
                        .get(b"Matrix")
                        .is_some_and(|m| !numeric_array(Some(m), 6))
                {
                    return Err("unsupported or incompatible PDF literal tiling pattern".into());
                }
            }
        }
        Ok(required_version)
    }

    /// Each encoded field begins with one space.
    pub fn encode(&self, resolve: impl Fn(u32) -> Result<u32, String>) -> Result<Vec<u8>, String> {
        let mut out = self.encoding.buffer()?;
        if let Some(entries) = &self.ordered {
            form::encode_entry_slice(
                entries,
                |reference| destination(reference, &resolve),
                &mut out,
            )?;
        } else {
            form::encode_entries(
                &self.dictionary,
                |reference| destination(reference, &resolve),
                &mut out,
            )?;
        }
        Ok(out)
    }
}

/// Validate a direct optional-content property dictionary embedded in a
/// content stream. Content streams cannot resolve indirect references.
pub fn validate_inline_oc_dictionary(bytes: &[u8]) -> Result<(), String> {
    validate_inline_oc_dictionary_version(bytes).map(|_| ())
}

/// Validate an inline optional-content dictionary and report its PDF version.
pub fn validate_inline_oc_dictionary_version(
    bytes: &[u8],
) -> Result<Option<crate::PdfVersion>, String> {
    let mut budget = Budget::default();
    let mut syntax = budget.object_syntax(bytes)?;
    let value = syntax.value(&mut budget)?;
    if !syntax.at_end() {
        return Err("unexpected text after inline PDF optional-content dictionary".into());
    }
    if contains_reference(&value) {
        return Err(
            "inline PDF optional-content dictionary cannot contain indirect references".into(),
        );
    }
    let Value::Dict(dictionary) = &value else {
        return Err("inline PDF optional-content dictionary requires a dictionary".into());
    };
    let parsed = super::catalog::parse_oc_property_list(
        dictionary,
        false,
        "inline PDF optional-content dictionary",
    )?;
    Ok(match parsed {
        crate::pdf_catalog::PdfOcPropertyList::Membership(membership)
            if membership.visibility.is_some() =>
        {
            Some(crate::PdfVersion::V1_6)
        }
        crate::pdf_catalog::PdfOcPropertyList::Group
        | crate::pdf_catalog::PdfOcPropertyList::Membership(_) => None,
    })
}

fn contains_reference(value: &Value) -> bool {
    match value {
        Value::Ref(_) => true,
        Value::Array(values) => values.iter().any(contains_reference),
        Value::Dict(dictionary) => dictionary
            .entries()
            .iter()
            .any(|(_, field)| contains_reference(field)),
        Value::Null
        | Value::Bool(_)
        | Value::Integer(_)
        | Value::Real(_)
        | Value::Name(_)
        | Value::String(_) => false,
    }
}

fn numeric_array(value: Option<&Value>, count: usize) -> bool {
    matches!(value, Some(Value::Array(items)) if items.len() == count &&
        items.iter().all(|v| v.numeric().is_some_and(|n| n.abs() <= f64::from(f32::MAX))))
}

fn pattern_space(value: Option<&Value>, components: usize) -> bool {
    let Some(Value::Array(array)) = value else {
        return false;
    };
    let [Value::Name(pattern), Value::Name(base)] = array.as_ref() else {
        return false;
    };
    pattern.as_ref() == b"Pattern"
        && matches!(
            (base.as_ref(), components),
            (b"DeviceGray", 1) | (b"DeviceRGB", 3) | (b"DeviceCMYK", 4)
        )
}

fn valid_mask_group(group: &Dictionary<SourceRef>, luminosity: bool) -> bool {
    group.is_name(b"S", b"Transparency")
        && matches!(group.get(b"I"), None | Some(Value::Bool(_)))
        && matches!(group.get(b"K"), None | Some(Value::Bool(_)))
        && match group.get(b"CS") {
            None => !luminosity,
            Some(Value::Name(space)) => {
                matches!(space.as_ref(), b"DeviceGray" | b"DeviceRGB" | b"DeviceCMYK")
            }
            _ => false,
        }
}

fn valid_graphics_state<'a>(
    state: &Dictionary<SourceRef>,
    form_attributes: &impl Fn(u32) -> Option<&'a PdfEntries>,
) -> bool {
    state
        .entries()
        .iter()
        .all(|(key, value)| match key.as_ref() {
            b"Type" => state.is_name(key, b"ExtGState"),
            b"CA" | b"ca" => value.numeric().is_some_and(|n| (0.0..=1.0).contains(&n)),
            b"SMask" => {
                let Some(mask) = value.dictionary() else {
                    return false;
                };
                let Some(Value::Ref(group)) = mask.get(b"G") else {
                    return false;
                };
                let luminosity = mask.is_name(b"S", b"Luminosity");
                mask.entries().len() == 2
                    && (luminosity || mask.is_name(b"S", b"Alpha"))
                    && form_attributes(group.number)
                        .and_then(|attributes| attributes.dictionary.get(b"Group"))
                        .and_then(Value::dictionary)
                        .is_some_and(|group| valid_mask_group(group, luminosity))
            }
            b"BM" => matches!(value, Value::Name(name) if matches!(name.as_ref(),
            b"Normal" | b"Multiply" | b"Screen" | b"Overlay" | b"Darken" | b"Lighten"
            | b"ColorDodge" | b"ColorBurn" | b"HardLight" | b"SoftLight" | b"Difference"
            | b"Exclusion" | b"Hue" | b"Saturation" | b"Color" | b"Luminosity")),
            _ => false,
        })
}

impl Encoding {
    fn new<'a>(
        values: impl IntoIterator<Item = &'a Value>,
        size_bound: usize,
        budget: &mut Budget,
    ) -> PdfResult<Self> {
        budget.expand(size_bound)?;
        let mut references = Vec::new();
        for value in values {
            collect_references(value, &mut references, budget)?;
        }
        Ok(Self {
            references: references.into(),
            size_bound,
        })
    }

    fn buffer(&self) -> PdfResult<Vec<u8>> {
        let mut out = Vec::new();
        out.try_reserve(self.size_bound)
            .map_err(|_| "could not allocate encoded PDF object")?;
        Ok(out)
    }
}

fn collect_references(value: &Value, out: &mut Vec<u32>, budget: &mut Budget) -> PdfResult<()> {
    match value {
        Value::Ref(reference) => {
            if reference.generation != 0 {
                return Err(format!(
                    "PDF object reference {} {} R requires generation zero",
                    reference.number, reference.generation
                ));
            }
            budget.retain(size_of::<u32>())?;
            out.push(reference.number);
        }
        Value::Array(values) => {
            for item in values.iter() {
                collect_references(item, out, budget)?;
            }
        }
        Value::Dict(dictionary) => {
            for (_, field) in dictionary.entries() {
                collect_references(field, out, budget)?;
            }
        }
        Value::Null
        | Value::Bool(_)
        | Value::Integer(_)
        | Value::Real(_)
        | Value::Name(_)
        | Value::String(_) => {}
    }
    Ok(())
}

fn destination(reference: &SourceRef, resolve: &impl Fn(u32) -> PdfResult<u32>) -> PdfResult<u32> {
    let number = resolve(reference.number)?;
    if number == 0 {
        return Err(format!(
            "invalid destination for PDF object {}",
            reference.number
        ));
    }
    Ok(number)
}
