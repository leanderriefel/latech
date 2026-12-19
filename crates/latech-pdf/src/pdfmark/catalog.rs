use super::{
    Destination, MarkWriter, View, string,
    structure::{
        CatalogLinks, DirectOrNamed, NumberTreeContents, NumberTreeNode, NumberTreeValue,
        ObjectName, PageLabel, PageLabelStyle,
    },
    text::{PdfTextString, decode_text_string},
};
use crate::source_objects::NumberedObjects;
use latech_core::pdf_catalog::{
    GoToSourceDestination, OpenAction as NativeAction, PdfCatalog, SourceStructureDestination,
};
use std::collections::{BTreeMap, HashSet};
use std::io::Write;

pub(crate) use latech_core::pdf_catalog::PageMode;

pub(crate) enum OpenAction {
    Page(Destination),
    GoTo(Box<GoToAction>),
}

pub(crate) struct GoToAction {
    pub has_type: bool,
    pub destination: GoToDestination,
    pub structure: Option<StructureDestination>,
}

pub(crate) enum GoToDestination {
    Page(Destination),
    Named(Vec<u8>),
    Number(u32),
}

pub(crate) enum StructureTarget {
    Named(ObjectName),
    Resolved(u32),
}

pub(crate) struct StructureDestination {
    pub target: StructureTarget,
    pub view: View,
}

impl OpenAction {
    pub(super) fn structure_target(&self) -> Option<&ObjectName> {
        match self {
            Self::Page(_) => None,
            Self::GoTo(action) => {
                action
                    .structure
                    .as_ref()
                    .and_then(|destination| match &destination.target {
                        StructureTarget::Named(name) => Some(name),
                        StructureTarget::Resolved(_) => None,
                    })
            }
        }
    }

    pub(super) fn write(
        &self,
        out: &mut Vec<u8>,
        pages: &[(u32, u32)],
        names: &BTreeMap<Vec<u8>, Destination>,
        numeric_objects: &BTreeMap<u32, u32>,
        structure_id: Option<u32>,
    ) -> Result<(), String> {
        let action = match self {
            Self::Page(page) => return page.write(out, pages),
            Self::GoTo(action) => action,
        };
        out.extend_from_slice(b"<<");
        if action.has_type {
            out.extend_from_slice(b" /Type /Action");
        }
        out.extend_from_slice(b" /S /GoTo /D ");
        match &action.destination {
            GoToDestination::Page(page) => page.write(out, pages)?,
            GoToDestination::Named(name) => {
                if !names.contains_key(name) {
                    return Err(format!(
                        "undefined pdfmark /OpenAction /D destination {:?}",
                        String::from_utf8_lossy(name)
                    ));
                }
                string(out, name);
            }
            GoToDestination::Number(number) => {
                let id = numeric_objects.get(number).ok_or_else(|| {
                    format!("undefined pdfmark /OpenAction /D numeric destination num{number}")
                })?;
                put!(out, "{id} 0 R");
            }
        }
        if let Some(structure) = &action.structure {
            out.extend_from_slice(b" /SD ");
            let id = match &structure.target {
                StructureTarget::Named(_) => {
                    structure_id.expect("validated /OpenAction structure destination")
                }
                StructureTarget::Resolved(id) => *id,
            };
            structure.view.write_on(out, id);
        }
        out.extend_from_slice(b" >>");
        Ok(())
    }
}

pub(crate) struct DocumentLanguage(Box<str>);

impl DocumentLanguage {
    pub(crate) fn from_pdf_text(bytes: &[u8]) -> Result<Self, String> {
        let tag = decode_text_string(bytes, "pdfmark catalog /Lang")?;
        if !tag.is_empty() && !well_formed_tag(&tag) {
            return Err("pdfmark catalog /Lang requires a well-formed language tag".into());
        }
        Ok(Self(tag.into_boxed_str()))
    }

    pub(super) fn as_bytes(&self) -> &[u8] {
        self.0.as_bytes()
    }
}

fn well_formed_tag(tag: &str) -> bool {
    // RFC 5646 defines this closed set independently of its subtag grammar.
    const GRANDFATHERED: &[&str] = &[
        "en-GB-oed",
        "i-ami",
        "i-bnn",
        "i-default",
        "i-enochian",
        "i-hak",
        "i-klingon",
        "i-lux",
        "i-mingo",
        "i-navajo",
        "i-pwn",
        "i-tao",
        "i-tay",
        "i-tsu",
        "sgn-BE-FR",
        "sgn-BE-NL",
        "sgn-CH-DE",
        "art-lojban",
        "cel-gaulish",
        "no-bok",
        "no-nyn",
        "zh-guoyu",
        "zh-hakka",
        "zh-min",
        "zh-min-nan",
        "zh-xiang",
    ];
    if GRANDFATHERED
        .iter()
        .any(|entry| tag.eq_ignore_ascii_case(entry))
    {
        return true;
    }

    let mut subtags = tag.split('-').peekable();
    let primary = subtags.next().expect("split yields an initial subtag");
    if primary.eq_ignore_ascii_case("x") {
        return private_use(subtags);
    }
    if !(2..=8).contains(&primary.len()) || !letters(primary) {
        return false;
    }
    if primary.len() <= 3 {
        for _ in 0..3 {
            if subtags
                .next_if(|tag| tag.len() == 3 && letters(tag))
                .is_none()
            {
                break;
            }
        }
    }
    subtags.next_if(|tag| tag.len() == 4 && letters(tag));
    subtags.next_if(|tag| {
        (tag.len() == 2 && letters(tag))
            || (tag.len() == 3 && tag.bytes().all(|byte| byte.is_ascii_digit()))
    });

    let mut variants = HashSet::new();
    while let Some(variant) = subtags.next_if(|tag| {
        ((5..=8).contains(&tag.len()) || (tag.len() == 4 && tag.as_bytes()[0].is_ascii_digit()))
            && alphanumeric(tag, 4)
    }) {
        let mut key = [0; 8];
        for (byte, lower) in variant.bytes().zip(&mut key) {
            *lower = byte.to_ascii_lowercase();
        }
        if !variants.insert(key) {
            return false;
        }
    }

    let mut extensions = HashSet::new();
    while let Some(singleton) = subtags.next() {
        if singleton.eq_ignore_ascii_case("x") {
            return private_use(subtags);
        }
        let [letter] = singleton.as_bytes() else {
            return false;
        };
        if !letter.is_ascii_alphanumeric()
            || !extensions.insert(letter.to_ascii_lowercase())
            || subtags.next_if(|tag| alphanumeric(tag, 2)).is_none()
        {
            return false;
        }
        while subtags.next_if(|tag| alphanumeric(tag, 2)).is_some() {}
    }
    true
}

fn letters(tag: &str) -> bool {
    tag.bytes().all(|byte| byte.is_ascii_alphabetic())
}

fn alphanumeric(tag: &str, minimum: usize) -> bool {
    (minimum..=8).contains(&tag.len()) && tag.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

fn private_use<'a>(mut subtags: impl Iterator<Item = &'a str>) -> bool {
    subtags.next().is_some_and(|tag| alphanumeric(tag, 1))
        && subtags.all(|tag| alphanumeric(tag, 1))
}

impl MarkWriter {
    pub(super) fn apply_catalog(
        &mut self,
        catalog: &PdfCatalog,
        objects: &NumberedObjects<'_>,
    ) -> Result<(), String> {
        if let Some(mode) = catalog.page_mode
            && self.view.mode.replace(mode).is_some()
        {
            return Err("duplicate catalog /PageMode".into());
        }
        if let Some(language) = &catalog.language {
            if self.language.is_some() {
                return Err("duplicate catalog /Lang".into());
            }
            self.language = Some(DocumentLanguage::from_pdf_text(language)?);
        }
        if let Some(action) = &catalog.open_action {
            if self.view.open_action.is_some() {
                return Err("duplicate catalog /OpenAction".into());
            }
            let action = match action {
                NativeAction::Page { index, view } => OpenAction::GoTo(Box::new(GoToAction {
                    has_type: false,
                    destination: GoToDestination::Page(Destination {
                        page_index: *index,
                        view: View::Start(view.clone()),
                    }),
                    structure: None,
                })),
                NativeAction::Named(name) => OpenAction::GoTo(Box::new(GoToAction {
                    has_type: false,
                    destination: GoToDestination::Named(name.to_vec()),
                    structure: None,
                })),
                NativeAction::Numeric(number) => OpenAction::GoTo(Box::new(GoToAction {
                    has_type: false,
                    destination: GoToDestination::Number(*number),
                    structure: None,
                })),
                NativeAction::PageSource { source, view } => OpenAction::Page(Destination {
                    page_index: source_page_index(*source, objects)?,
                    view: View::Start(view.clone()),
                }),
                NativeAction::GoToSource {
                    has_type,
                    destination,
                    structure,
                } => OpenAction::GoTo(Box::new(GoToAction {
                    has_type: *has_type,
                    destination: source_destination(destination, objects)?,
                    structure: structure
                        .as_ref()
                        .map(|structure| source_structure(structure, objects))
                        .transpose()?,
                })),
            };
            self.view.open_action = Some(action);
        }
        if let Some(labels) = &catalog.page_labels {
            let mut rows = BTreeMap::new();
            for label in labels {
                let style = label
                    .style
                    .as_deref()
                    .map(|name| {
                        PageLabelStyle::from_name(name).ok_or("unsupported PDF page label /S")
                    })
                    .transpose()?;
                let prefix = label
                    .prefix
                    .as_deref()
                    .map(|bytes| PdfTextString::new(bytes, "PDF page label /P"))
                    .transpose()?;
                rows.insert(
                    label.index,
                    NumberTreeValue::Label(Box::new(PageLabel {
                        has_type: label.has_type,
                        style,
                        prefix,
                        start: label.start,
                    })),
                );
            }
            let tree = NumberTreeNode {
                limits: None,
                contents: NumberTreeContents::Nums(rows),
            };
            self.structure.link_catalog(CatalogLinks {
                root: None,
                mark_info: None,
                metadata: None,
                associated_files: None,
                page_labels: Some(Box::new(DirectOrNamed::Direct(tree))),
            })?;
        }
        Ok(())
    }
}

fn source_page_index(source: u32, objects: &NumberedObjects<'_>) -> Result<usize, String> {
    objects.page_index(source).ok_or_else(|| {
        format!(r"\pdfcatalog: /OpenAction page reference {source} 0 R has no shipped page")
    })
}

fn source_destination(
    destination: &GoToSourceDestination,
    objects: &NumberedObjects<'_>,
) -> Result<GoToDestination, String> {
    Ok(match destination {
        GoToSourceDestination::PageSource { source, view } => GoToDestination::Page(Destination {
            page_index: source_page_index(*source, objects)?,
            view: View::Start(view.clone()),
        }),
        GoToSourceDestination::Named(name) => GoToDestination::Named(name.to_vec()),
        GoToSourceDestination::Numeric(number) => GoToDestination::Number(*number),
    })
}

fn source_structure(
    structure: &SourceStructureDestination,
    objects: &NumberedObjects<'_>,
) -> Result<StructureDestination, String> {
    let target = objects
        .resolve_structure_element(structure.source)
        .map_err(|detail| format!(r"\pdfcatalog: /OpenAction /SD {detail}"))?;
    Ok(StructureDestination {
        target: StructureTarget::Resolved(target),
        view: View::Start(structure.view.clone()),
    })
}
