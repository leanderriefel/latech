//! Document-level pdfTeX catalog entries. Incoming PDF syntax never passes
//! through to the writer without validation and re-encoding.
use super::syntax::{Dictionary, SourceRef, Syntax, Value};
use super::{Budget, PdfResult, form};
use crate::{Origin, PdfVersion};
use std::num::NonZeroU32;
use std::rc::Rc;

#[derive(Clone, Copy)]
pub enum PageMode {
    UseNone,
    UseOutlines,
    UseThumbs,
    FullScreen,
    UseOc,
    UseAttachments,
}

impl PageMode {
    pub fn from_name(name: &str) -> Option<Self> {
        [
            Self::UseNone,
            Self::UseOutlines,
            Self::UseThumbs,
            Self::FullScreen,
            Self::UseOc,
            Self::UseAttachments,
        ]
        .into_iter()
        .find(|mode| mode.name() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::UseNone => "UseNone",
            Self::UseOutlines => "UseOutlines",
            Self::UseThumbs => "UseThumbs",
            Self::FullScreen => "FullScreen",
            Self::UseOc => "UseOC",
            Self::UseAttachments => "UseAttachments",
        }
    }
}

#[derive(Clone, Default)]
pub struct PdfCatalog {
    pub page_mode: Option<PageMode>,
    pub language: Option<Rc<[u8]>>,
    pub metadata: Option<MetadataRef>,
    pub page_labels: Option<Vec<PageLabel>>,
    pub open_action: Option<OpenAction>,
    direct: Vec<Dictionary<SourceRef>>,
    pub(super) linked: Vec<(CatalogKey, u32)>,
    minimum_version: Option<PdfVersion>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CatalogKey {
    AssociatedFiles,
    MarkInfo,
    StructTreeRoot,
}

impl CatalogKey {
    pub fn name(self) -> &'static str {
        match self {
            Self::AssociatedFiles => "AF",
            Self::MarkInfo => "MarkInfo",
            Self::StructTreeRoot => "StructTreeRoot",
        }
    }
}

#[derive(Clone, Copy)]
pub struct MetadataRef {
    pub object: u32,
    pub(crate) origin: Origin,
}

#[derive(Clone)]
pub struct PageLabel {
    pub index: u32,
    pub has_type: bool,
    pub style: Option<Box<str>>,
    pub prefix: Option<Rc<[u8]>>,
    pub start: Option<NonZeroU32>,
}

#[derive(Clone)]
pub enum OpenAction {
    Page { index: usize, view: StartView },
    Named(Rc<[u8]>),
    Numeric(u32),
}

#[derive(Clone)]
pub struct StartView(Rc<[u8]>);

impl StartView {
    pub fn encoded(&self) -> &[u8] {
        &self.0
    }

    pub(crate) fn parse(text: &[u8], budget: &mut Budget) -> PdfResult<Self> {
        let mut syntax = Syntax::new(text, 0);
        let kind = syntax.value(budget)?;
        let Value::Name(name) = &kind else {
            return Err("expected a PDF view name".into());
        };
        let count = match name.as_ref() {
            b"Fit" | b"FitB" => 0,
            b"FitH" | b"FitV" | b"FitBH" | b"FitBV" => 1,
            b"XYZ" => 3,
            b"FitR" => 4,
            _ => {
                return Err(format!(
                    "unsupported PDF opening view /{}",
                    String::from_utf8_lossy(name)
                ));
            }
        };
        let mut view = Vec::new();
        form::encode_value(&kind, no_reference, &mut view)?;
        for index in 0..count {
            let operand = syntax.value(budget)?;
            let valid = match operand {
                Value::Null => name.as_ref() != b"FitR",
                _ => operand.numeric().is_some_and(|number| {
                    let zoom = name.as_ref() == b"XYZ" && index == 2;
                    number.abs() <= f64::from(f32::MAX) && (!zoom || number >= 0.0)
                }),
            };
            if !valid {
                return Err("invalid PDF opening view coordinate or zoom".into());
            }
            view.push(b' ');
            form::encode_value(&operand, no_reference, &mut view)?;
        }
        if !syntax.at_end() {
            return Err(syntax.error("unexpected text after PDF opening view"));
        }
        Ok(Self(view.into()))
    }
}

fn no_reference(_: &SourceRef) -> PdfResult<u32> {
    Err("indirect object references are unsupported in PDF catalog attributes".into())
}

impl PdfCatalog {
    pub fn minimum_version(&self) -> PdfVersion {
        self.minimum_version.unwrap_or(PdfVersion::V1_4)
    }

    /// The remaining keys cannot overlap backend-managed catalog objects.
    pub fn encode_direct_entries(&self, out: &mut Vec<u8>) -> Result<(), String> {
        for dictionary in &self.direct {
            form::encode_entries(dictionary, no_reference, out)?;
        }
        Ok(())
    }

    pub(crate) fn append(
        &mut self,
        text: &[u8],
        origin: Origin,
        budget: &mut Budget,
    ) -> PdfResult<()> {
        let entries = Syntax::new(text, 0).attribute_entries(budget)?;
        let mut direct = Vec::new();
        for (key, value) in entries.entries() {
            let name = String::from_utf8_lossy(key);
            let duplicate = || format!("duplicate PDF catalog /{name}");
            let invalid = || format!("unsupported or invalid PDF catalog /{name}");
            match (key.as_ref(), value) {
                (b"PageMode", Value::Name(mode)) => {
                    let mode =
                        PageMode::from_name(&String::from_utf8_lossy(mode)).ok_or_else(invalid)?;
                    if self.page_mode.replace(mode).is_some() {
                        return Err(duplicate());
                    }
                    match mode {
                        PageMode::UseOc => self.require(PdfVersion::V1_5),
                        PageMode::UseAttachments => self.require(PdfVersion::V1_6),
                        _ => {}
                    }
                    continue;
                }
                (b"Lang", Value::String(language)) => {
                    if self.language.replace(Rc::clone(language)).is_some() {
                        return Err(duplicate());
                    }
                    continue;
                }
                (b"Metadata", Value::Ref(reference)) => {
                    if reference.generation != 0 {
                        return Err("PDF catalog /Metadata requires generation zero".into());
                    }
                    if self.metadata.is_some() {
                        return Err(duplicate());
                    }
                    self.metadata = Some(MetadataRef {
                        object: reference.number,
                        origin,
                    });
                    continue;
                }
                (b"AF" | b"MarkInfo" | b"StructTreeRoot", Value::Ref(reference)) => {
                    let field = match key.as_ref() {
                        b"AF" => CatalogKey::AssociatedFiles,
                        b"MarkInfo" => CatalogKey::MarkInfo,
                        _ => CatalogKey::StructTreeRoot,
                    };
                    if reference.generation != 0 {
                        return Err(format!("PDF catalog /{name} requires generation zero"));
                    }
                    if self.linked.iter().any(|&(existing, _)| existing == field) {
                        return Err(duplicate());
                    }
                    if field == CatalogKey::AssociatedFiles {
                        self.require(PdfVersion::V2_0);
                    }
                    self.linked.push((field, reference.number));
                    continue;
                }
                (b"PageLabels", Value::Dict(labels)) => {
                    if self.page_labels.is_some() {
                        return Err(duplicate());
                    }
                    self.page_labels = Some(page_labels(labels)?);
                    continue;
                }
                (b"PageLayout", Value::Name(layout)) => match layout.as_ref() {
                    b"SinglePage" | b"OneColumn" | b"TwoColumnLeft" | b"TwoColumnRight" => {}
                    b"TwoPageLeft" | b"TwoPageRight" => self.require(PdfVersion::V1_5),
                    _ => return Err(invalid()),
                },
                (b"URI", Value::Dict(uri)) => {
                    let [(base, Value::String(text))] = uri.entries() else {
                        return Err(invalid());
                    };
                    if **base != *b"Base"
                        || !text.is_ascii()
                        || text.iter().any(u8::is_ascii_control)
                    {
                        return Err(invalid());
                    }
                }
                (b"ViewerPreferences", Value::Dict(preferences)) => {
                    for (field, setting) in preferences.entries() {
                        self.require(viewer_preference(field, setting)?);
                    }
                }
                _ => return Err(invalid()),
            }
            if self.direct.iter().any(|d| d.get(key).is_some()) {
                return Err(duplicate());
            }
            direct.push((Rc::clone(key), value.clone()));
        }
        if !direct.is_empty() {
            self.direct.push(Dictionary::from_ordered(direct));
        }
        Ok(())
    }

    fn require(&mut self, version: PdfVersion) {
        self.minimum_version = Some(self.minimum_version().max(version));
    }
}

fn viewer_preference(key: &[u8], value: &Value) -> PdfResult<PdfVersion> {
    let choice = match value {
        Value::Name(name) => name.as_ref(),
        _ => b"".as_slice(),
    };
    let version = match (key, value) {
        (
            b"HideToolbar" | b"HideMenubar" | b"HideWindowUI" | b"FitWindow" | b"CenterWindow"
            | b"DisplayDocTitle",
            Value::Bool(_),
        ) => PdfVersion::V1_4,
        (b"NonFullScreenPageMode", _)
            if matches!(choice, b"UseNone" | b"UseOutlines" | b"UseThumbs") =>
        {
            PdfVersion::V1_4
        }
        (b"NonFullScreenPageMode", _) if choice == b"UseOC" => PdfVersion::V1_5,
        (b"Direction", _) if matches!(choice, b"L2R" | b"R2L") => PdfVersion::V1_4,
        (b"ViewArea" | b"ViewClip" | b"PrintArea" | b"PrintClip", _)
            if matches!(
                choice,
                b"MediaBox" | b"CropBox" | b"BleedBox" | b"TrimBox" | b"ArtBox"
            ) =>
        {
            PdfVersion::V1_4
        }
        (b"PrintScaling", _) if matches!(choice, b"None" | b"AppDefault") => PdfVersion::V1_6,
        (b"Duplex", _)
            if matches!(
                choice,
                b"Simplex" | b"DuplexFlipShortEdge" | b"DuplexFlipLongEdge"
            ) =>
        {
            PdfVersion::V1_7
        }
        (b"PickTrayByPDFSize", Value::Bool(_)) | (b"NumCopies", Value::Integer(1..=5)) => {
            PdfVersion::V1_7
        }
        (b"PrintPageRange", Value::Array(values)) if valid_print_ranges(values) => PdfVersion::V1_7,
        _ => {
            return Err(format!(
                "unsupported or invalid PDF viewer preference /{}",
                String::from_utf8_lossy(key)
            ));
        }
    };
    Ok(version)
}

fn valid_print_ranges(values: &[Value]) -> bool {
    let (pairs, tail) = values.as_chunks::<2>();
    !pairs.is_empty()
        && tail.is_empty()
        && pairs.iter().all(|pair| {
            matches!(pair, [Value::Integer(start), Value::Integer(end)]
            if *start > 0 && start <= end && *end <= i64::from(i32::MAX))
        })
}

fn page_labels(labels: &Dictionary<SourceRef>) -> PdfResult<Vec<PageLabel>> {
    let [(key, Value::Array(values))] = labels.entries() else {
        return Err("PDF /PageLabels requires a direct /Nums array".into());
    };
    let (pairs, tail) = values.as_chunks::<2>();
    if **key != *b"Nums" || pairs.is_empty() || !tail.is_empty() {
        return Err("PDF /PageLabels requires index and dictionary pairs in /Nums".into());
    }
    let mut result = Vec::with_capacity(pairs.len());
    let mut previous = None;
    for pair in pairs {
        let [Value::Integer(index), Value::Dict(fields)] = pair else {
            return Err("invalid PDF page label pair".into());
        };
        let index = u32::try_from(*index).map_err(|_| "invalid PDF page label index")?;
        if previous.is_some_and(|last| index <= last) || (previous.is_none() && index != 0) {
            return Err("PDF page label indices must start at zero and increase".into());
        }
        previous = Some(index);
        let mut label = PageLabel {
            index,
            has_type: false,
            style: None,
            prefix: None,
            start: None,
        };
        for (key, value) in fields.entries() {
            match (key.as_ref(), value) {
                (b"Type", Value::Name(name)) if **name == *b"PageLabel" => label.has_type = true,
                (b"S", Value::Name(style)) => {
                    label.style = Some(String::from_utf8_lossy(style).into())
                }
                (b"P", Value::String(prefix)) => label.prefix = Some(Rc::clone(prefix)),
                (b"St", Value::Integer(n)) if *n > 0 && *n <= i64::from(i32::MAX) => {
                    label.start = NonZeroU32::new(*n as u32)
                }
                _ => return Err("unsupported or invalid PDF page label field".into()),
            }
        }
        result.push(label);
    }
    Ok(result)
}
