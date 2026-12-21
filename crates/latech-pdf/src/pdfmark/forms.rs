use super::{numbers, string, structure::ObjectName};
use crate::pdf_name_bytes;
use std::collections::BTreeMap;
use std::io::Write;

pub(crate) const MAX_ACRO_FORM_FIELDS: usize = 4096;
pub(crate) const MAX_FORM_APPEARANCE_STATES: usize = 256;

#[derive(Clone, Debug)]
pub(crate) enum PostScriptAcroFormSource {
    Direct(Box<PostScriptAcroForm>),
    Named(ObjectName),
}

#[derive(Clone, Debug)]
pub(crate) enum PostScriptFormFields {
    Direct(Vec<ObjectName>),
    Named(ObjectName),
}

#[derive(Clone, Debug, Default)]
pub(crate) struct PostScriptResources {
    pub(crate) fonts: BTreeMap<ObjectName, ObjectName>,
    pub(crate) categories: BTreeMap<ObjectName, Vec<u8>>,
    pub(crate) proc_set: Option<Vec<ObjectName>>,
}

impl PostScriptResources {
    pub(crate) fn font_references(&self) -> impl Iterator<Item = &ObjectName> {
        self.fonts.values()
    }
}

#[derive(Clone, Debug)]
pub(crate) struct PostScriptAcroForm {
    pub(crate) fields: PostScriptFormFields,
    pub(crate) calculation_order: Option<PostScriptFormFields>,
    pub(crate) default_resources: Option<PostScriptResources>,
    pub(crate) default_appearance: Option<Vec<u8>>,
    pub(crate) need_appearances: Option<bool>,
    pub(crate) sig_flags: Option<u8>,
    pub(crate) quadding: Option<u8>,
}

#[derive(Clone, Debug)]
pub(crate) enum PostScriptAppearance {
    Stream(ObjectName),
    States(BTreeMap<ObjectName, ObjectName>),
}

impl PostScriptAppearance {
    pub(crate) fn collect_streams(&self, out: &mut std::collections::BTreeSet<ObjectName>) {
        match self {
            Self::Stream(name) => {
                out.insert(name.clone());
            }
            Self::States(states) => out.extend(states.values().cloned()),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct FormStreamAttributes {
    pub(crate) bbox: [f64; 4],
    pub(crate) matrix: Option<[f64; 6]>,
    pub(crate) form_type: Option<u8>,
    pub(crate) resources: Option<PostScriptResources>,
}

#[derive(Clone, Debug)]
pub(crate) struct PostScriptFont {
    pub(crate) name: Option<ObjectName>,
    pub(crate) base_font: ObjectName,
    pub(crate) encoding: Option<ObjectName>,
}

pub(crate) fn write_resources(
    out: &mut Vec<u8>,
    resources: &PostScriptResources,
    resolve: impl Fn(&ObjectName) -> u32,
) {
    out.extend_from_slice(b"<<");
    if !resources.fonts.is_empty() {
        out.extend_from_slice(b" /Font <<");
        for (name, font) in &resources.fonts {
            out.extend_from_slice(b" /");
            out.extend_from_slice(pdf_name_bytes(name.as_bytes()).as_bytes());
            put!(out, " {} 0 R", resolve(font));
        }
        out.extend_from_slice(b" >>");
    }
    for (category, entries) in &resources.categories {
        out.extend_from_slice(b" /");
        out.extend_from_slice(pdf_name_bytes(category.as_bytes()).as_bytes());
        out.push(b' ');
        out.extend_from_slice(entries);
    }
    if let Some(proc_set) = &resources.proc_set {
        out.extend_from_slice(b" /ProcSet [");
        for name in proc_set {
            out.extend_from_slice(b" /");
            out.extend_from_slice(pdf_name_bytes(name.as_bytes()).as_bytes());
        }
        out.extend_from_slice(b" ]");
    }
    out.extend_from_slice(b" >>");
}

pub(crate) fn write_form_stream_entries(
    out: &mut Vec<u8>,
    attributes: &FormStreamAttributes,
    resolve: impl Fn(&ObjectName) -> u32,
) {
    out.extend_from_slice(b" /Type /XObject /Subtype /Form /BBox ");
    numbers(out, attributes.bbox);
    if let Some(matrix) = attributes.matrix {
        out.extend_from_slice(b" /Matrix ");
        numbers(out, matrix);
    }
    if let Some(form_type) = attributes.form_type {
        put!(out, " /FormType {form_type}");
    }
    if let Some(resources) = &attributes.resources {
        out.extend_from_slice(b" /Resources ");
        write_resources(out, resources, resolve);
    }
}

pub(crate) fn write_font(out: &mut Vec<u8>, font: &PostScriptFont) {
    out.extend_from_slice(b"<< /Type /Font /Subtype /Type1");
    if let Some(name) = &font.name {
        out.extend_from_slice(b" /Name /");
        out.extend_from_slice(pdf_name_bytes(name.as_bytes()).as_bytes());
    }
    out.extend_from_slice(b" /BaseFont /");
    out.extend_from_slice(pdf_name_bytes(font.base_font.as_bytes()).as_bytes());
    if let Some(encoding) = &font.encoding {
        out.extend_from_slice(b" /Encoding /");
        out.extend_from_slice(pdf_name_bytes(encoding.as_bytes()).as_bytes());
    }
}

pub(crate) fn write_appearance(
    out: &mut Vec<u8>,
    appearance: &PostScriptAppearance,
    resolve: impl Fn(&ObjectName) -> Option<u32>,
) -> Result<(), String> {
    match appearance {
        PostScriptAppearance::Stream(name) => {
            let id = resolve(name)
                .ok_or_else(|| format!("undefined pdfmark widget appearance stream {name}"))?;
            put!(out, "{id} 0 R");
        }
        PostScriptAppearance::States(states) => {
            out.extend_from_slice(b"<<");
            for (state, name) in states {
                let id = resolve(name)
                    .ok_or_else(|| format!("undefined pdfmark widget appearance stream {name}"))?;
                out.extend_from_slice(b" /");
                out.extend_from_slice(pdf_name_bytes(state.as_bytes()).as_bytes());
                put!(out, " {id} 0 R");
            }
            out.extend_from_slice(b" >>");
        }
    }
    Ok(())
}

pub(crate) fn write_acro_form_body(
    out: &mut Vec<u8>,
    form: &PostScriptAcroForm,
    resolve: &impl Fn(&ObjectName) -> u32,
) {
    out.extend_from_slice(b"<<");
    write_form_field_list(out, "/Fields", &form.fields, resolve);
    if let Some(order) = &form.calculation_order {
        write_form_field_list(out, "/CO", order, resolve);
    }
    if let Some(resources) = &form.default_resources {
        out.extend_from_slice(b" /DR ");
        write_resources(out, resources, |name| resolve(name));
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
    out.extend_from_slice(b" >>");
}

fn write_form_field_list(
    out: &mut Vec<u8>,
    key: &str,
    fields: &PostScriptFormFields,
    resolve: &impl Fn(&ObjectName) -> u32,
) {
    match fields {
        PostScriptFormFields::Direct(names) => {
            out.extend_from_slice(b" ");
            out.extend_from_slice(key.as_bytes());
            out.extend_from_slice(b" [");
            for name in names {
                put!(out, " {} 0 R", resolve(name));
            }
            out.extend_from_slice(b" ]");
        }
        PostScriptFormFields::Named(name) => {
            out.extend_from_slice(b" ");
            out.extend_from_slice(key.as_bytes());
            put!(out, " {} 0 R", resolve(name));
        }
    }
}
