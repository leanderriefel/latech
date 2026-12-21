use super::{
    Destination, MarkWriter, View, string,
    structure::{
        CatalogLinks, DirectOrNamed, NumberTreeContents, NumberTreeNode, NumberTreeValue,
        ObjectName, PageLabel, PageLabelStyle,
    },
    text::{PdfTextString, decode_text_string},
    validate_ocg_object,
};
use crate::source::allocate_id;
use crate::source_objects::NumberedObjects;
use latech_core::pdf_catalog::{
    GoToSourceDestination, OpenAction as NativeAction, PdfAcroForm, PdfAcroFormFields,
    PdfAcroFormSource, PdfAcroFormXfa, PdfCatalog, PdfOcConfiguration, PdfOcConfigurationSource,
    PdfOcIntent, PdfOcOrderEntry, PdfOcOrderList, PdfOcProperties, PdfOcPropertiesSource,
    PdfOcRadioGroups, PdfOcReferenceList, PdfOcUsageApplication, PdfOcUsageList,
};
use latech_core::pdf_objects::{PdfAcroFormXfaObject, PdfEntries};
use latech_core::{PdfAction, PdfActionStructureDestination};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::Write;

pub(crate) use latech_core::pdf_catalog::PageMode;

pub(crate) enum OpenAction {
    Page(Destination),
    GoTo(Box<GoToAction>),
    GoToObject(Box<GoToAction>),
    Action { has_type: bool, action: PdfAction },
    ActionObject(u32),
    PostScriptActionObject(ObjectName),
}

pub(crate) struct GoToAction {
    pub has_type: bool,
    pub destination: GoToDestination,
    pub structure: Option<StructureDestination>,
    pub next: Vec<latech_core::PdfActionStep>,
}

pub(crate) enum GoToDestination {
    Page(Destination),
    Named(Vec<u8>),
    Number(u32),
    Object(u32),
}

pub(crate) enum StructureTarget {
    Named(ObjectName),
    Resolved(u32),
}

pub(crate) enum StructureDestination {
    Inline { target: StructureTarget, view: View },
    Object(u32),
}

impl OpenAction {
    pub(super) fn structure_target(&self) -> Option<&ObjectName> {
        match self {
            Self::GoTo(action) => match &action.structure {
                Some(StructureDestination::Inline {
                    target: StructureTarget::Named(name),
                    ..
                }) => Some(name),
                Some(StructureDestination::Inline {
                    target: StructureTarget::Resolved(_),
                    ..
                })
                | Some(StructureDestination::Object(_))
                | None => None,
            },
            Self::Page(_)
            | Self::GoToObject(_)
            | Self::Action { .. }
            | Self::ActionObject(_)
            | Self::PostScriptActionObject(_) => None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn write(
        &self,
        out: &mut Vec<u8>,
        pages: &[(u32, u32)],
        names: &BTreeMap<Vec<u8>, Destination>,
        numeric_objects: &BTreeMap<u32, u32>,
        structure_id: Option<u32>,
        threads: &super::ThreadTable,
        objects: &NumberedObjects<'_>,
        named_targets: &BTreeMap<ObjectName, u32>,
        next: &mut u32,
        pdf: &mut crate::Pdf,
    ) -> Result<(), String> {
        match self {
            Self::Page(page) => page.write(out, pages),
            Self::GoTo(action) => action.write_dict(
                out,
                pages,
                names,
                numeric_objects,
                structure_id,
                threads,
                objects,
            ),
            Self::GoToObject(action) => {
                let id = allocate_id(next)?;
                let mut body = Vec::new();
                action.write_dict(
                    &mut body,
                    pages,
                    names,
                    numeric_objects,
                    None,
                    threads,
                    objects,
                )?;
                body.push(b'\n');
                pdf.object(id, &body);
                put!(out, "{id} 0 R");
                Ok(())
            }
            Self::Action { has_type, action } => {
                let target = super::LinkTarget::from_core(&action.target);
                if matches!(target, super::LinkTarget::ActionObject(_)) {
                    return Err("PDF nested indirect action reference is unsupported".into());
                }
                let mut stack = std::collections::BTreeSet::new();
                super::write_action_dict(
                    out,
                    &target,
                    pages,
                    names,
                    numeric_objects,
                    None,
                    action.structure.as_ref(),
                    &action.next,
                    threads,
                    objects,
                    &BTreeMap::new(),
                    &mut stack,
                    *has_type,
                )
            }
            Self::ActionObject(source) => {
                super::validate_action_object(
                    *source,
                    pages,
                    names,
                    numeric_objects,
                    threads,
                    objects,
                )?;
                let id = objects.resolve(*source)?;
                put!(out, "{id} 0 R");
                Ok(())
            }
            Self::PostScriptActionObject(name) => {
                let id = named_targets.get(name).copied().ok_or_else(|| {
                    format!("undefined pdfmark /OpenAction action object reference {name}")
                })?;
                put!(out, "{id} 0 R");
                Ok(())
            }
        }
    }
}

impl GoToAction {
    #[allow(clippy::too_many_arguments)]
    fn write_dict(
        &self,
        out: &mut Vec<u8>,
        pages: &[(u32, u32)],
        names: &BTreeMap<Vec<u8>, Destination>,
        numeric_objects: &BTreeMap<u32, u32>,
        structure_id: Option<u32>,
        threads: &super::ThreadTable,
        objects: &NumberedObjects<'_>,
    ) -> Result<(), String> {
        out.extend_from_slice(b"<<");
        if self.has_type {
            out.extend_from_slice(b" /Type /Action");
        }
        out.extend_from_slice(b" /S /GoTo /D ");
        match &self.destination {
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
            GoToDestination::Object(source) => {
                super::validate_destination_object(*source, names, objects, "")?;
                let id = objects.resolve(*source)?;
                put!(out, "{id} 0 R");
            }
        }
        if let Some(structure) = &self.structure {
            match structure {
                StructureDestination::Inline { target, view } => {
                    out.extend_from_slice(b" /SD ");
                    let id = match target {
                        StructureTarget::Named(_) => {
                            structure_id.expect("validated /OpenAction structure destination")
                        }
                        StructureTarget::Resolved(id) => *id,
                    };
                    view.write_on(out, id);
                }
                StructureDestination::Object(source) => {
                    let id = objects.resolve(*source)?;
                    put!(out, " /SD {id} 0 R");
                }
            }
        }
        let mut stack = std::collections::BTreeSet::new();
        super::write_action_next(
            out,
            &self.next,
            pages,
            names,
            numeric_objects,
            threads,
            objects,
            &BTreeMap::new(),
            &mut stack,
        )?;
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
                NativeAction::Page { index, view } => {
                    OpenAction::GoToObject(Box::new(GoToAction {
                        has_type: false,
                        destination: GoToDestination::Page(Destination {
                            page_index: *index,
                            view: View::Start(view.clone()),
                        }),
                        structure: None,
                        next: Vec::new(),
                    }))
                }
                NativeAction::Named(name) => OpenAction::GoToObject(Box::new(GoToAction {
                    has_type: false,
                    destination: GoToDestination::Named(name.to_vec()),
                    structure: None,
                    next: Vec::new(),
                })),
                NativeAction::Numeric(number) => OpenAction::GoToObject(Box::new(GoToAction {
                    has_type: false,
                    destination: GoToDestination::Number(*number),
                    structure: None,
                    next: Vec::new(),
                })),
                NativeAction::PageSource { source, view } => OpenAction::Page(Destination {
                    page_index: source_page_index(*source, objects)?,
                    view: View::Start(view.clone()),
                }),
                NativeAction::GoToSource {
                    has_type,
                    destination,
                    structure,
                    next,
                } => OpenAction::GoTo(Box::new(GoToAction {
                    has_type: *has_type,
                    destination: source_destination(destination, objects)?,
                    structure: structure
                        .as_ref()
                        .map(|structure| source_structure(structure, objects))
                        .transpose()?,
                    next: next.clone(),
                })),
                NativeAction::Action { has_type, action } => OpenAction::Action {
                    has_type: *has_type,
                    action: action.clone(),
                },
                NativeAction::ActionObject(source) => OpenAction::ActionObject(*source),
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
        if let Some(properties) = &catalog.optional_content {
            if self.optional_content.is_some() {
                return Err("duplicate catalog /OCProperties".into());
            }
            self.optional_content = Some(encode_oc_properties(properties, objects)?);
        }
        if let Some(form) = &catalog.acro_form {
            if self.acro_form.is_some() || self.structure.has_acro_form() {
                return Err("duplicate catalog /AcroForm".into());
            }
            self.acro_form = Some(encode_acro_form(form, objects)?);
        }
        Ok(())
    }
}

const MAX_ACRO_FORM_TREE_NODES: usize = 4096;
const MAX_ACRO_FORM_FIELD_DEPTH: usize = 32;

fn encode_acro_form(
    source: &PdfAcroFormSource,
    objects: &NumberedObjects<'_>,
) -> Result<Vec<u8>, String> {
    let prefix = r"\pdfcatalog: /AcroForm ";
    match source {
        PdfAcroFormSource::Direct(form) => {
            validate_acro_form(form, objects, prefix)?;
            let mut out = Vec::new();
            write_acro_form(&mut out, form, objects, prefix)?;
            Ok(out)
        }
        PdfAcroFormSource::Object(source) => {
            let object = objects.source_object(*source).ok_or_else(|| {
                format!("{prefix}reference {source} 0 R has no emitted source PDF object")
            })?;
            let form = object
                .acro_form()
                .map_err(|error| format!("{prefix}reference {source} 0 R: {error}"))?;
            validate_acro_form(&form, objects, &format!("{prefix}reference {source} 0 R: "))?;
            let id = objects
                .resolve(*source)
                .map_err(|error| format!("{prefix}reference {source} 0 R: {error}"))?;
            let mut out = Vec::new();
            put!(out, "{id} 0 R");
            Ok(out)
        }
    }
}

fn resolve_acro_form_array(
    field: &str,
    values: &PdfAcroFormFields,
    objects: &NumberedObjects<'_>,
    prefix: &str,
) -> Result<Vec<u32>, String> {
    match values {
        PdfAcroFormFields::Direct(values) => Ok(values.clone()),
        PdfAcroFormFields::Object(source) => {
            let object = objects.source_object(*source).ok_or_else(|| {
                format!("{prefix}{field} reference {source} 0 R has no emitted source PDF object")
            })?;
            let values = match field {
                "/Fields" => object.acro_form_fields(),
                "/CO" => object.acro_form_calculation_order(),
                _ => unreachable!("supported AcroForm reference array field"),
            };
            values.map_err(|error| format!("{prefix}{field} reference {source} 0 R: {error}"))
        }
    }
}

#[derive(Default)]
struct AcroFormFieldValidation {
    active: BTreeSet<u32>,
    nodes: BTreeMap<u32, Option<bool>>,
}

fn validate_acro_form_fields(
    values: &[u32],
    objects: &NumberedObjects<'_>,
    prefix: &str,
) -> Result<BTreeMap<u32, Option<bool>>, String> {
    let mut state = AcroFormFieldValidation::default();
    for &source in values {
        validate_acro_form_field(source, None, objects, prefix, 0, &mut state)?;
    }
    Ok(state.nodes)
}

fn validate_acro_form_field(
    source: u32,
    expected_parent: Option<u32>,
    objects: &NumberedObjects<'_>,
    prefix: &str,
    depth: usize,
    state: &mut AcroFormFieldValidation,
) -> Result<bool, String> {
    if depth >= MAX_ACRO_FORM_FIELD_DEPTH {
        return Err(format!(
            "{prefix}/Fields tree depth exceeds {MAX_ACRO_FORM_FIELD_DEPTH} levels"
        ));
    }
    if state.active.contains(&source) {
        return Err(format!(
            "{prefix}/Fields field tree contains a cycle at reference {source} 0 R"
        ));
    }
    if state.nodes.contains_key(&source) {
        return Err(format!(
            "{prefix}/Fields repeats field reference {source} 0 R"
        ));
    }
    if state.nodes.len() >= MAX_ACRO_FORM_TREE_NODES {
        return Err(format!(
            "{prefix}/Fields exceeds {MAX_ACRO_FORM_TREE_NODES} field tree nodes"
        ));
    }
    state.active.insert(source);
    state.nodes.insert(source, None);
    let result = (|| {
        if objects.is_annotation(source) {
            validate_acro_form_parent(
                source,
                expected_parent,
                objects.annotation_parent(source),
                prefix,
            )?;
            return Ok(true);
        }
        let missing = || {
            format!(
                "{prefix}PDF reference {source} 0 R does not describe an emitted annotation or field dictionary"
            )
        };
        let object = objects.source_object(source).ok_or_else(missing)?;
        let field = match object.acro_form_field() {
            Ok(field) => field,
            Err(error) if error == "PDF AcroForm field object requires a dictionary" => {
                return Err(missing());
            }
            Err(error) => {
                return Err(format!(
                    "{prefix}PDF reference {source} 0 R does not describe a valid field dictionary: {error}"
                ));
            }
        };
        validate_acro_form_parent(source, expected_parent, field.parent, prefix)?;
        for &kid in &field.kids {
            validate_acro_form_field(kid, Some(source), objects, prefix, depth + 1, state)?;
        }
        Ok(field.kids.is_empty())
    })();
    state.active.remove(&source);
    match result {
        Ok(terminal) => {
            state.nodes.insert(source, Some(terminal));
            Ok(terminal)
        }
        Err(error) => {
            state.nodes.remove(&source);
            Err(error)
        }
    }
}

fn validate_acro_form_parent(
    source: u32,
    expected: Option<u32>,
    actual: Option<u32>,
    prefix: &str,
) -> Result<(), String> {
    match (expected, actual) {
        (None, None) => Ok(()),
        (None, Some(parent)) => Err(format!(
            "{prefix}/Fields top-level reference {source} 0 R must not have /Parent {parent} 0 R"
        )),
        (Some(parent), None) => Err(format!(
            "{prefix}/Fields child field {source} 0 R requires /Parent {parent} 0 R"
        )),
        (Some(expected), Some(actual)) if expected == actual => Ok(()),
        (Some(expected), Some(actual)) => Err(format!(
            "{prefix}/Fields child field {source} 0 R /Parent {actual} 0 R does not match containing field {expected} 0 R"
        )),
    }
}

fn validate_acro_form_calculation_order(
    order: &[u32],
    fields: &BTreeMap<u32, Option<bool>>,
    objects: &NumberedObjects<'_>,
    prefix: &str,
) -> Result<(), String> {
    for &source in order {
        let Some(Some(terminal)) = fields.get(&source) else {
            if !objects.is_annotation(source) {
                let valid = objects
                    .source_object(source)
                    .and_then(|object| object.acro_form_field().ok())
                    .is_some();
                if !valid {
                    return Err(format!(
                        "{prefix}/CO reference {source} 0 R does not describe an emitted annotation or field dictionary"
                    ));
                }
            }
            return Err(format!(
                "{prefix}/CO field reference {source} 0 R is not in the /Fields tree"
            ));
        };
        if !terminal {
            return Err(format!(
                "{prefix}/CO entry {source} 0 R must reference a terminal field"
            ));
        }
        objects
            .resolve(source)
            .map_err(|error| format!("{prefix}/CO {error}"))?;
    }
    Ok(())
}

fn validate_acro_form_xfa(
    xfa: &PdfAcroFormXfa,
    objects: &NumberedObjects<'_>,
    prefix: &str,
) -> Result<(), String> {
    match xfa {
        PdfAcroFormXfa::Packets(packets) => {
            for (index, packet) in packets.iter().enumerate() {
                validate_acro_form_xfa_stream(
                    packet.stream,
                    objects,
                    prefix,
                    &format!("/XFA packet {index}"),
                )?;
            }
        }
        PdfAcroFormXfa::Object(source) => {
            let object = objects.source_object(*source).ok_or_else(|| {
                format!("{prefix}/XFA reference {source} 0 R has no emitted source PDF object")
            })?;
            match object
                .acro_form_xfa()
                .map_err(|error| format!("{prefix}/XFA reference {source} 0 R: {error}"))?
            {
                PdfAcroFormXfaObject::Stream => {}
                PdfAcroFormXfaObject::Packets(streams) => {
                    for (index, stream) in streams.into_iter().enumerate() {
                        validate_acro_form_xfa_stream(
                            stream,
                            objects,
                            prefix,
                            &format!("/XFA reference {source} 0 R packet {index}"),
                        )?;
                    }
                }
            }
            objects
                .resolve(*source)
                .map_err(|error| format!("{prefix}/XFA reference {source} 0 R: {error}"))?;
        }
    }
    Ok(())
}

fn validate_acro_form_xfa_stream(
    stream: u32,
    objects: &NumberedObjects<'_>,
    prefix: &str,
    label: &str,
) -> Result<(), String> {
    let object = objects.source_object(stream).ok_or_else(|| {
        format!("{prefix}{label} reference {stream} 0 R does not describe an emitted PDF stream")
    })?;
    if !object.is_stream() {
        return Err(format!(
            "{prefix}{label} reference {stream} 0 R does not describe an emitted PDF stream"
        ));
    }
    objects
        .resolve(stream)
        .map_err(|error| format!("{prefix}{label} reference {stream} 0 R: {error}"))?;
    Ok(())
}

fn validate_acro_form_resources(
    resources: &PdfEntries,
    objects: &NumberedObjects<'_>,
    prefix: &str,
) -> Result<(), String> {
    for source in resources.references() {
        objects
            .resolve(source)
            .map_err(|error| format!("{prefix}/DR {error}"))?;
    }
    for key in resources.keys() {
        let Some(source) = resources.indirect_reference(key) else {
            continue;
        };
        let object = objects.source_object(source).ok_or_else(|| {
            format!(
                "{prefix}/DR /{} reference {source} 0 R has no emitted source PDF object",
                String::from_utf8_lossy(key)
            )
        })?;
        object.acro_form_resource_category(key).map_err(|error| {
            format!(
                "{prefix}/DR /{} reference {source} 0 R: {error}",
                String::from_utf8_lossy(key)
            )
        })?;
    }
    Ok(())
}

fn validate_acro_form(
    form: &PdfAcroForm,
    objects: &NumberedObjects<'_>,
    prefix: &str,
) -> Result<(), String> {
    let fields = resolve_acro_form_array("/Fields", &form.fields, objects, prefix)?;
    let tree = validate_acro_form_fields(&fields, objects, prefix)?;
    if let Some(order) = &form.calculation_order {
        let order = resolve_acro_form_array("/CO", order, objects, prefix)?;
        validate_acro_form_calculation_order(&order, &tree, objects, prefix)?;
    }
    if let Some(xfa) = &form.xfa {
        validate_acro_form_xfa(xfa, objects, prefix)?;
    }
    if let Some(resources) = &form.default_resources {
        validate_acro_form_resources(resources, objects, prefix)?;
    }
    Ok(())
}

fn write_acro_form_array(
    out: &mut Vec<u8>,
    field: &str,
    values: &PdfAcroFormFields,
    objects: &NumberedObjects<'_>,
    prefix: &str,
) -> Result<(), String> {
    let resolved = resolve_acro_form_array(field, values, objects, prefix)?;
    put!(out, " {field} ");
    match values {
        PdfAcroFormFields::Direct(_) => {
            out.push(b'[');
            for &source in &resolved {
                let id = objects
                    .resolve(source)
                    .map_err(|error| format!("{prefix}{field} {error}"))?;
                put!(out, " {id} 0 R");
            }
            out.extend_from_slice(b" ]");
        }
        PdfAcroFormFields::Object(source) => {
            let id = objects
                .resolve(*source)
                .map_err(|error| format!("{prefix}{field} reference {source} 0 R: {error}"))?;
            put!(out, "{id} 0 R");
        }
    }
    Ok(())
}

fn write_acro_form_xfa(
    out: &mut Vec<u8>,
    xfa: &PdfAcroFormXfa,
    objects: &NumberedObjects<'_>,
    prefix: &str,
) -> Result<(), String> {
    out.extend_from_slice(b" /XFA ");
    match xfa {
        PdfAcroFormXfa::Packets(packets) => {
            out.push(b'[');
            for packet in packets {
                let id = objects.resolve(packet.stream).map_err(|error| {
                    format!(
                        "{prefix}/XFA stream reference {} 0 R: {error}",
                        packet.stream
                    )
                })?;
                out.push(b' ');
                string(out, &packet.name);
                put!(out, " {id} 0 R");
            }
            out.extend_from_slice(b" ]");
        }
        PdfAcroFormXfa::Object(source) => {
            let id = objects
                .resolve(*source)
                .map_err(|error| format!("{prefix}/XFA reference {source} 0 R: {error}"))?;
            put!(out, "{id} 0 R");
        }
    }
    Ok(())
}

fn write_acro_form(
    out: &mut Vec<u8>,
    form: &PdfAcroForm,
    objects: &NumberedObjects<'_>,
    prefix: &str,
) -> Result<(), String> {
    out.extend_from_slice(b"<<");
    write_acro_form_array(out, "/Fields", &form.fields, objects, prefix)?;
    if let Some(order) = &form.calculation_order {
        write_acro_form_array(out, "/CO", order, objects, prefix)?;
    }
    if let Some(resources) = &form.default_resources {
        validate_acro_form_resources(resources, objects, prefix)?;
        out.extend_from_slice(b" /DR <<");
        let entries = resources
            .encode(|source| objects.resolve(source))
            .map_err(|error| format!("{prefix}/DR {error}"))?;
        out.extend_from_slice(&entries);
        out.extend_from_slice(b" >>");
    }
    if let Some(appearance) = &form.default_appearance {
        out.extend_from_slice(b" /DA ");
        string(out, appearance);
    }
    if let Some(need_appearances) = form.need_appearances {
        put!(out, " /NeedAppearances {need_appearances}");
    }
    if let Some(flags) = form.sig_flags {
        put!(out, " /SigFlags {flags}");
    }
    if let Some(quadding) = form.quadding {
        put!(out, " /Q {quadding}");
    }
    if let Some(xfa) = &form.xfa {
        write_acro_form_xfa(out, xfa, objects, prefix)?;
    }
    out.extend_from_slice(b" >>");
    Ok(())
}

fn encode_oc_properties(
    properties: &PdfOcPropertiesSource,
    objects: &NumberedObjects<'_>,
) -> Result<Vec<u8>, String> {
    let prefix = r"\pdfcatalog: /OCProperties ";
    match properties {
        PdfOcPropertiesSource::Direct(properties) => {
            let mut out = Vec::new();
            write_oc_properties(&mut out, properties, objects, prefix)?;
            Ok(out)
        }
        PdfOcPropertiesSource::Object(source) => {
            let object = oc_source_object(*source, objects, prefix)?;
            let properties = object
                .oc_properties()
                .map_err(|error| format!("{prefix}reference {source} 0 R: {error}"))?;
            validate_oc_properties(
                &properties,
                objects,
                &format!("{prefix}reference {source} 0 R: "),
            )?;
            let id = objects
                .resolve(*source)
                .map_err(|error| format!("{prefix}reference {source} 0 R: {error}"))?;
            let mut out = Vec::new();
            put!(out, "{id} 0 R");
            Ok(out)
        }
    }
}

fn oc_source_object<'a>(
    source: u32,
    objects: &'a NumberedObjects<'_>,
    prefix: &str,
) -> Result<&'a latech_core::pdf_objects::PdfObject, String> {
    objects
        .source_object(source)
        .ok_or_else(|| format!("{prefix}reference {source} 0 R has no emitted source PDF object"))
}

fn resolve_ocg_list(
    list: &PdfOcReferenceList,
    objects: &NumberedObjects<'_>,
    prefix: &str,
    field: &str,
    unique: bool,
) -> Result<Vec<u32>, String> {
    match list {
        PdfOcReferenceList::Direct(values) => Ok(values.clone()),
        PdfOcReferenceList::Object(source) => {
            let object = oc_source_object(*source, objects, prefix)?;
            let result = if unique {
                object.oc_registry_array()
            } else {
                object.oc_reference_array()
            };
            result.map_err(|error| format!("{prefix}{field} reference {source} 0 R: {error}"))
        }
    }
}

fn resolve_oc_order_list(
    order: &PdfOcOrderList,
    objects: &NumberedObjects<'_>,
    prefix: &str,
    field: &str,
) -> Result<Vec<PdfOcOrderEntry>, String> {
    match order {
        PdfOcOrderList::Direct(entries) => Ok(entries.clone()),
        PdfOcOrderList::Object(source) => {
            let object = oc_source_object(*source, objects, prefix)?;
            object
                .oc_order_array()
                .map_err(|error| format!("{prefix}{field} reference {source} 0 R: {error}"))
        }
    }
}

fn resolve_oc_rb_groups(
    groups: &PdfOcRadioGroups,
    objects: &NumberedObjects<'_>,
    prefix: &str,
    field: &str,
) -> Result<Vec<Vec<u32>>, String> {
    match groups {
        PdfOcRadioGroups::Direct(groups) => Ok(groups.clone()),
        PdfOcRadioGroups::Object(source) => {
            let object = oc_source_object(*source, objects, prefix)?;
            object
                .oc_rb_groups()
                .map_err(|error| format!("{prefix}{field} reference {source} 0 R: {error}"))
        }
    }
}

fn resolve_oc_usage_list(
    usage: &PdfOcUsageList,
    objects: &NumberedObjects<'_>,
    prefix: &str,
    field: &str,
) -> Result<Vec<PdfOcUsageApplication>, String> {
    match usage {
        PdfOcUsageList::Direct(applications) => Ok(applications.clone()),
        PdfOcUsageList::Object(source) => {
            let object = oc_source_object(*source, objects, prefix)?;
            object
                .oc_usage_applications()
                .map_err(|error| format!("{prefix}{field} reference {source} 0 R: {error}"))
        }
    }
}

fn validate_oc_properties(
    properties: &PdfOcProperties,
    objects: &NumberedObjects<'_>,
    prefix: &str,
) -> Result<(), String> {
    let groups = resolve_ocg_list(&properties.groups, objects, prefix, "/OCGs", true)?;
    validate_ocg_list(&groups, objects, prefix)?;
    let members: HashSet<u32> = groups.into_iter().collect();
    validate_oc_configuration_source(&properties.default_config, objects, prefix, "/D", &members)?;
    if let Some(configs) = &properties.configs {
        for (index, configuration) in configs.iter().enumerate() {
            validate_oc_configuration_source(
                configuration,
                objects,
                prefix,
                &format!("/Configs[{index}]"),
                &members,
            )?;
        }
    }
    Ok(())
}

fn validate_oc_configuration_source(
    source: &PdfOcConfigurationSource,
    objects: &NumberedObjects<'_>,
    prefix: &str,
    field: &str,
    members: &HashSet<u32>,
) -> Result<(), String> {
    match source {
        PdfOcConfigurationSource::Direct(configuration) => {
            validate_oc_configuration(configuration, objects, prefix, field, members)
        }
        PdfOcConfigurationSource::Object(source) => {
            let object = oc_source_object(*source, objects, prefix)?;
            let configuration = object
                .oc_configuration()
                .map_err(|error| format!("{prefix}{field} reference {source} 0 R: {error}"))?;
            validate_oc_configuration(&configuration, objects, prefix, field, members)
        }
    }
}

fn validate_oc_group_field(
    list: &PdfOcReferenceList,
    objects: &NumberedObjects<'_>,
    prefix: &str,
    field: &str,
    members: &HashSet<u32>,
) -> Result<(), String> {
    let values = resolve_ocg_list(list, objects, prefix, field, false)?;
    validate_ocg_list(&values, objects, prefix)?;
    check_oc_members(&values, members, field)
}

fn validate_oc_configuration(
    configuration: &PdfOcConfiguration,
    objects: &NumberedObjects<'_>,
    prefix: &str,
    field: &str,
    members: &HashSet<u32>,
) -> Result<(), String> {
    if let Some(values) = &configuration.on {
        validate_oc_group_field(values, objects, prefix, &format!("{field} /ON"), members)?;
    }
    if let Some(values) = &configuration.off {
        validate_oc_group_field(values, objects, prefix, &format!("{field} /OFF"), members)?;
    }
    if let Some(values) = &configuration.locked {
        validate_oc_group_field(
            values,
            objects,
            prefix,
            &format!("{field} /Locked"),
            members,
        )?;
    }
    if let Some(order) = &configuration.order {
        let entries = resolve_oc_order_list(order, objects, prefix, &format!("{field} /Order"))?;
        validate_oc_order(
            &entries,
            objects,
            prefix,
            &format!("{field} /Order"),
            members,
        )?;
    }
    if let Some(groups) = &configuration.rb_groups {
        let groups = resolve_oc_rb_groups(groups, objects, prefix, &format!("{field} /RBGroups"))?;
        for group in &groups {
            validate_ocg_list(group, objects, prefix)?;
            check_oc_members(group, members, &format!("{field} /RBGroups group"))?;
        }
    }
    if let Some(usage) = &configuration.usage {
        let applications = resolve_oc_usage_list(usage, objects, prefix, &format!("{field} /AS"))?;
        for application in &applications {
            let groups = resolve_ocg_list(
                &application.groups,
                objects,
                prefix,
                &format!("{field} /AS /OCGs"),
                false,
            )?;
            validate_ocg_list(&groups, objects, prefix)?;
            check_oc_members(&groups, members, &format!("{field} /AS /OCGs"))?;
        }
    }
    Ok(())
}

fn validate_ocg_list(
    values: &[u32],
    objects: &NumberedObjects<'_>,
    prefix: &str,
) -> Result<(), String> {
    for &source in values {
        validate_ocg_object(source, objects, prefix)?;
    }
    Ok(())
}

fn check_oc_members(values: &[u32], members: &HashSet<u32>, field: &str) -> Result<(), String> {
    for source in values {
        if !members.contains(source) {
            return Err(format!(
                "{field} references OCG {source} 0 R not listed in /OCGs"
            ));
        }
    }
    Ok(())
}

fn validate_oc_order(
    entries: &[PdfOcOrderEntry],
    objects: &NumberedObjects<'_>,
    prefix: &str,
    field: &str,
    members: &HashSet<u32>,
) -> Result<(), String> {
    for entry in entries {
        match entry {
            PdfOcOrderEntry::Group(source) => {
                validate_ocg_object(*source, objects, prefix)?;
                check_oc_members(&[*source], members, field)?;
            }
            PdfOcOrderEntry::Array(nested) => {
                validate_oc_order(nested, objects, prefix, field, members)?;
            }
        }
    }
    Ok(())
}

fn write_oc_properties(
    out: &mut Vec<u8>,
    properties: &PdfOcProperties,
    objects: &NumberedObjects<'_>,
    prefix: &str,
) -> Result<(), String> {
    validate_oc_properties(properties, objects, prefix)?;
    out.extend_from_slice(b"<< /OCGs ");
    write_ocg_reference_list(out, &properties.groups, objects, prefix, "/OCGs")?;
    out.extend_from_slice(b" /D ");
    write_oc_configuration_source(out, &properties.default_config, objects, prefix, "/D")?;
    if let Some(configs) = &properties.configs {
        out.extend_from_slice(b" /Configs [");
        for configuration in configs {
            out.push(b' ');
            write_oc_configuration_source(out, configuration, objects, prefix, "/Configs entry")?;
        }
        out.extend_from_slice(b" ]");
    }
    out.extend_from_slice(b" >>");
    Ok(())
}

fn write_oc_configuration_source(
    out: &mut Vec<u8>,
    source: &PdfOcConfigurationSource,
    objects: &NumberedObjects<'_>,
    prefix: &str,
    field: &str,
) -> Result<(), String> {
    match source {
        PdfOcConfigurationSource::Direct(configuration) => {
            write_oc_configuration(out, configuration, objects, prefix)
        }
        PdfOcConfigurationSource::Object(source) => {
            let id = objects
                .resolve(*source)
                .map_err(|error| format!("{prefix}{field} reference {source} 0 R: {error}"))?;
            put!(out, "{id} 0 R");
            Ok(())
        }
    }
}

fn write_oc_configuration(
    out: &mut Vec<u8>,
    configuration: &PdfOcConfiguration,
    objects: &NumberedObjects<'_>,
    prefix: &str,
) -> Result<(), String> {
    out.extend_from_slice(b"<<");
    if let Some(name) = &configuration.name {
        out.extend_from_slice(b" /Name ");
        string(out, name);
    }
    if let Some(intent) = &configuration.intent {
        write_oc_intent(out, intent);
    }
    if let Some(base_state) = configuration.base_state {
        put!(out, " /BaseState /{}", base_state.name());
    }
    if let Some(values) = &configuration.on {
        out.extend_from_slice(b" /ON ");
        write_ocg_reference_list(out, values, objects, prefix, "/ON")?;
    }
    if let Some(values) = &configuration.off {
        out.extend_from_slice(b" /OFF ");
        write_ocg_reference_list(out, values, objects, prefix, "/OFF")?;
    }
    if let Some(order) = &configuration.order {
        out.extend_from_slice(b" /Order ");
        write_oc_order_list(out, order, objects, prefix, "/Order")?;
    }
    if let Some(groups) = &configuration.rb_groups {
        out.extend_from_slice(b" /RBGroups ");
        write_oc_rb_groups(out, groups, objects, prefix, "/RBGroups")?;
    }
    if let Some(values) = &configuration.locked {
        out.extend_from_slice(b" /Locked ");
        write_ocg_reference_list(out, values, objects, prefix, "/Locked")?;
    }
    if let Some(list_mode) = configuration.list_mode {
        put!(out, " /ListMode /{}", list_mode.name());
    }
    if let Some(usage) = &configuration.usage {
        out.extend_from_slice(b" /AS ");
        write_oc_usage_list(out, usage, objects, prefix, "/AS")?;
    }
    out.extend_from_slice(b" >>");
    Ok(())
}

fn write_oc_intent(out: &mut Vec<u8>, intent: &PdfOcIntent) {
    match intent {
        PdfOcIntent::Name(name) => {
            out.extend_from_slice(b" /Intent /");
            out.extend_from_slice(crate::pdf_name_bytes(name).as_bytes());
        }
        PdfOcIntent::Array(names) => {
            out.extend_from_slice(b" /Intent [");
            for name in names {
                out.extend_from_slice(b" /");
                out.extend_from_slice(crate::pdf_name_bytes(name).as_bytes());
            }
            out.extend_from_slice(b" ]");
        }
    }
}

fn write_ocg_reference_list(
    out: &mut Vec<u8>,
    list: &PdfOcReferenceList,
    objects: &NumberedObjects<'_>,
    prefix: &str,
    field: &str,
) -> Result<(), String> {
    match list {
        PdfOcReferenceList::Direct(values) => {
            out.push(b'[');
            write_ocg_refs(out, values, objects, prefix)?;
            out.extend_from_slice(b" ]");
        }
        PdfOcReferenceList::Object(source) => {
            let id = objects
                .resolve(*source)
                .map_err(|error| format!("{prefix}{field} reference {source} 0 R: {error}"))?;
            put!(out, "{id} 0 R");
        }
    }
    Ok(())
}

fn write_oc_order_list(
    out: &mut Vec<u8>,
    order: &PdfOcOrderList,
    objects: &NumberedObjects<'_>,
    prefix: &str,
    field: &str,
) -> Result<(), String> {
    match order {
        PdfOcOrderList::Direct(entries) => {
            out.push(b'[');
            write_oc_order(out, entries, objects, prefix)?;
            out.extend_from_slice(b" ]");
        }
        PdfOcOrderList::Object(source) => {
            let id = objects
                .resolve(*source)
                .map_err(|error| format!("{prefix}{field} reference {source} 0 R: {error}"))?;
            put!(out, "{id} 0 R");
        }
    }
    Ok(())
}

fn write_oc_rb_groups(
    out: &mut Vec<u8>,
    groups: &PdfOcRadioGroups,
    objects: &NumberedObjects<'_>,
    prefix: &str,
    field: &str,
) -> Result<(), String> {
    match groups {
        PdfOcRadioGroups::Direct(groups) => {
            out.push(b'[');
            for group in groups {
                out.extend_from_slice(b" [");
                write_ocg_refs(out, group, objects, prefix)?;
                out.extend_from_slice(b" ]");
            }
            out.extend_from_slice(b" ]");
        }
        PdfOcRadioGroups::Object(source) => {
            let id = objects
                .resolve(*source)
                .map_err(|error| format!("{prefix}{field} reference {source} 0 R: {error}"))?;
            put!(out, "{id} 0 R");
        }
    }
    Ok(())
}

fn write_oc_usage_list(
    out: &mut Vec<u8>,
    usage: &PdfOcUsageList,
    objects: &NumberedObjects<'_>,
    prefix: &str,
    field: &str,
) -> Result<(), String> {
    match usage {
        PdfOcUsageList::Direct(applications) => {
            out.push(b'[');
            for application in applications {
                write_oc_usage_application(out, application, objects, prefix)?;
            }
            out.extend_from_slice(b" ]");
        }
        PdfOcUsageList::Object(source) => {
            let id = objects
                .resolve(*source)
                .map_err(|error| format!("{prefix}{field} reference {source} 0 R: {error}"))?;
            put!(out, "{id} 0 R");
        }
    }
    Ok(())
}

fn write_oc_order(
    out: &mut Vec<u8>,
    entries: &[PdfOcOrderEntry],
    objects: &NumberedObjects<'_>,
    prefix: &str,
) -> Result<(), String> {
    for entry in entries {
        out.push(b' ');
        match entry {
            PdfOcOrderEntry::Group(source) => {
                let id = objects
                    .resolve(*source)
                    .map_err(|error| format!("{prefix}{error}"))?;
                put!(out, "{id} 0 R");
            }
            PdfOcOrderEntry::Array(nested) => {
                out.push(b'[');
                write_oc_order(out, nested, objects, prefix)?;
                out.extend_from_slice(b" ]");
            }
        }
    }
    Ok(())
}

fn write_oc_usage_application(
    out: &mut Vec<u8>,
    application: &PdfOcUsageApplication,
    objects: &NumberedObjects<'_>,
    prefix: &str,
) -> Result<(), String> {
    out.extend_from_slice(b" << /Event /");
    out.extend_from_slice(application.event.name().as_bytes());
    out.extend_from_slice(b" /OCGs ");
    write_ocg_reference_list(out, &application.groups, objects, prefix, "/AS /OCGs")?;
    if let Some(categories) = &application.categories {
        out.extend_from_slice(b" /Category [");
        for name in categories {
            out.push(b' ');
            out.push(b'/');
            out.extend_from_slice(crate::pdf_name_bytes(name).as_bytes());
        }
        out.extend_from_slice(b" ]");
    }
    out.extend_from_slice(b" >>");
    Ok(())
}

fn write_ocg_refs(
    out: &mut Vec<u8>,
    values: &[u32],
    objects: &NumberedObjects<'_>,
    prefix: &str,
) -> Result<(), String> {
    for &source in values {
        let id = objects
            .resolve(source)
            .map_err(|error| format!("{prefix}{error}"))?;
        put!(out, " {id} 0 R");
    }
    Ok(())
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
        GoToSourceDestination::Object(source) => GoToDestination::Object(*source),
    })
}

fn source_structure(
    structure: &PdfActionStructureDestination,
    objects: &NumberedObjects<'_>,
) -> Result<StructureDestination, String> {
    match structure {
        PdfActionStructureDestination::Inline { source, view } => {
            let target = objects
                .resolve_structure_element(*source)
                .map_err(|detail| format!(r"\pdfcatalog: /OpenAction /SD {detail}"))?;
            Ok(StructureDestination::Inline {
                target: StructureTarget::Resolved(target),
                view: View::Start(view.clone()),
            })
        }
        PdfActionStructureDestination::Object(source) => {
            super::validate_structure_destination_object(*source, objects)
                .map_err(|detail| format!(r"\pdfcatalog: /OpenAction /SD {detail}"))?;
            Ok(StructureDestination::Object(*source))
        }
    }
}
