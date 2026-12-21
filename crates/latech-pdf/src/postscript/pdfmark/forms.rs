use super::{Value, Vm, name};
use crate::MAX_PAGE_POINTS;
use crate::pdfmark::forms::{
    FormStreamAttributes, MAX_ACRO_FORM_FIELDS, MAX_FORM_APPEARANCE_STATES, PostScriptAcroForm,
    PostScriptAcroFormSource, PostScriptAppearance, PostScriptFont, PostScriptFormFields,
    PostScriptResources,
};
use crate::pdfmark::structure::ObjectName;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

type Dictionary = BTreeMap<Rc<str>, Value>;

const RESOURCE_CATEGORIES: &[&str] = &[
    "ExtGState",
    "ColorSpace",
    "Pattern",
    "Shading",
    "XObject",
    "Font",
    "Properties",
];
const ACRO_FORM_KEYS: &[&str] = &[
    "Type",
    "Fields",
    "CO",
    "DR",
    "DA",
    "NeedAppearances",
    "SigFlags",
    "Q",
];

impl Vm {
    pub(super) fn parse_postscript_acro_form_source(
        &self,
        value: &Value,
    ) -> Result<(PostScriptAcroFormSource, usize), String> {
        match value {
            Value::Dict(id) => {
                let (form, bytes) = self.parse_postscript_acro_form_dictionary(
                    &self.dictionaries[*id].value,
                    "pdfmark /AcroForm",
                )?;
                Ok((PostScriptAcroFormSource::Direct(Box::new(form)), bytes))
            }
            Value::Array(_, true) => {
                let name = self.structure_object_name(value).map_err(|_| {
                    "pdfmark /AcroForm requires a dictionary or {name} reference".to_string()
                })?;
                let bytes = name.len() + 16;
                Ok((PostScriptAcroFormSource::Named(name), bytes))
            }
            _ => Err("pdfmark /AcroForm requires a dictionary or {name} reference".into()),
        }
    }

    pub(super) fn is_postscript_acro_form_dictionary(&self, fields: &Dictionary) -> bool {
        matches!(
            fields.get("Type"),
            Some(Value::Name(kind, false)) if kind.as_ref() == "AcroForm"
        ) || (!fields.contains_key("Type")
            && fields.contains_key("Fields")
            && fields
                .keys()
                .all(|key| ACRO_FORM_KEYS.contains(&key.as_ref())))
    }

    pub(super) fn parse_postscript_acro_form_dictionary(
        &self,
        fields: &Dictionary,
        context: &str,
    ) -> Result<(PostScriptAcroForm, usize), String> {
        let mut form_fields = None;
        let mut calculation_order = None;
        let mut default_resources = None;
        let mut default_appearance = None;
        let mut need_appearances = None;
        let mut sig_flags = None;
        let mut quadding = None;
        let mut bytes = 0usize;
        for (key, value) in fields {
            match key.as_ref() {
                "Type" => {
                    if name(value)
                        .map_err(|_| format!("{context} /Type requires a literal name"))?
                        != "AcroForm"
                    {
                        return Err(format!("{context} /Type requires /AcroForm"));
                    }
                }
                "Fields" => {
                    if form_fields.is_some() {
                        return Err(format!("duplicate {context} /Fields"));
                    }
                    let (list, list_bytes) =
                        self.parse_form_fields_value(value, &format!("{context} /Fields"))?;
                    bytes = bytes.saturating_add(list_bytes);
                    form_fields = Some(list);
                }
                "CO" => {
                    if calculation_order.is_some() {
                        return Err(format!("duplicate {context} /CO"));
                    }
                    let (list, list_bytes) =
                        self.parse_form_fields_value(value, &format!("{context} /CO"))?;
                    bytes = bytes.saturating_add(list_bytes);
                    calculation_order = Some(list);
                }
                "DR" => {
                    if default_resources.is_some() {
                        return Err(format!("duplicate {context} /DR"));
                    }
                    let (resources, resource_bytes) =
                        self.parse_postscript_resources(value, &format!("{context} /DR"))?;
                    bytes = bytes.saturating_add(resource_bytes);
                    default_resources = Some(resources);
                }
                "DA" => {
                    if default_appearance.is_some() {
                        return Err(format!("duplicate {context} /DA"));
                    }
                    let raw = self
                        .pdfmark_string(value)
                        .map_err(|_| format!("{context} /DA requires a string"))?;
                    bytes = bytes.saturating_add(raw.len());
                    self.check_allocation(bytes)?;
                    default_appearance = Some(raw.to_vec());
                }
                "NeedAppearances" => {
                    if need_appearances.is_some() {
                        return Err(format!("duplicate {context} /NeedAppearances"));
                    }
                    let Value::Bool(flag) = value else {
                        return Err(format!("{context} /NeedAppearances requires a boolean"));
                    };
                    need_appearances = Some(*flag);
                }
                "SigFlags" => {
                    if sig_flags.is_some() {
                        return Err(format!("duplicate {context} /SigFlags"));
                    }
                    let Value::Int(flags) = value else {
                        return Err(format!("{context} /SigFlags requires an integer 0..=3"));
                    };
                    if !(0..=3).contains(flags) {
                        return Err(format!("{context} /SigFlags requires an integer 0..=3"));
                    }
                    sig_flags = Some(*flags as u8);
                }
                "Q" => {
                    if quadding.is_some() {
                        return Err(format!("duplicate {context} /Q"));
                    }
                    let Value::Int(quadding_value) = value else {
                        return Err(format!("{context} /Q requires 0, 1 or 2"));
                    };
                    if !(0..=2).contains(quadding_value) {
                        return Err(format!("{context} /Q requires 0, 1 or 2"));
                    }
                    quadding = Some(*quadding_value as u8);
                }
                _ => {
                    return Err(format!("unsupported or invalid {context} entry /{key}"));
                }
            }
        }
        let fields = form_fields.ok_or_else(|| format!("{context} requires /Fields"))?;
        self.check_allocation(bytes)?;
        Ok((
            PostScriptAcroForm {
                fields,
                calculation_order,
                default_resources,
                default_appearance,
                need_appearances,
                sig_flags,
                quadding,
            },
            bytes,
        ))
    }

    fn parse_form_fields_value(
        &self,
        value: &Value,
        field: &str,
    ) -> Result<(PostScriptFormFields, usize), String> {
        match value {
            Value::Array(_, true) => {
                let name = self.structure_object_name(value).map_err(|_| {
                    format!("{field} requires an array or {{name}} array reference")
                })?;
                let bytes = name.len() + 16;
                Ok((PostScriptFormFields::Named(name), bytes))
            }
            Value::Array(id, false) => {
                let values = &self.arrays[*id].value;
                if values.is_empty() || values.len() > MAX_ACRO_FORM_FIELDS {
                    return Err(format!(
                        "{field} requires 1..={MAX_ACRO_FORM_FIELDS} field references"
                    ));
                }
                let bytes = values.len() * size_of::<ObjectName>();
                self.check_allocation(bytes)?;
                let mut seen = BTreeSet::new();
                let mut names = Vec::with_capacity(values.len());
                for value in values {
                    let name = self.structure_object_name(value).map_err(|_| {
                        format!("{field} entries require {{name}} field references")
                    })?;
                    if !seen.insert(name.clone()) {
                        return Err(format!("{field} repeats field reference {name}"));
                    }
                    names.push(name);
                }
                Ok((PostScriptFormFields::Direct(names), bytes))
            }
            _ => Err(format!(
                "{field} requires an array or {{name}} array reference"
            )),
        }
    }

    pub(super) fn parse_postscript_resources(
        &self,
        value: &Value,
        field: &str,
    ) -> Result<(PostScriptResources, usize), String> {
        let Value::Dict(id) = value else {
            return Err(format!("{field} requires a dictionary"));
        };
        let dictionary = &self.dictionaries[*id].value;
        let mut resources = PostScriptResources::default();
        let mut bytes = 0usize;
        for (key, value) in dictionary {
            if key.as_ref() == "ProcSet" {
                if resources.proc_set.is_some() {
                    return Err(format!("duplicate {field} /ProcSet"));
                }
                let Value::Array(array_id, false) = value else {
                    return Err(format!("{field} /ProcSet requires an array of names"));
                };
                let names = &self.arrays[*array_id].value;
                if names.is_empty() || names.len() > 64 {
                    return Err(format!("{field} /ProcSet requires 1..=64 names"));
                }
                let mut proc_set = Vec::with_capacity(names.len());
                for name_value in names {
                    let Value::Name(name, false) = name_value else {
                        return Err(format!("{field} /ProcSet requires 1..=64 non-empty names"));
                    };
                    checked_name(name, &format!("{field} /ProcSet"))?;
                    bytes = bytes.saturating_add(name.len());
                    proc_set.push(Rc::clone(name));
                }
                resources.proc_set = Some(proc_set);
                continue;
            }
            if !RESOURCE_CATEGORIES.contains(&key.as_ref()) {
                return Err(format!("unsupported or invalid {field} entry /{key}"));
            }
            let Value::Dict(category_id) = value else {
                return Err(format!("{field} /{key} requires a dictionary"));
            };
            let category = &self.dictionaries[*category_id].value;
            if key.as_ref() == "Font" {
                if !category.is_empty() {
                    let mut fonts = BTreeMap::new();
                    for (resource_name, value) in category {
                        checked_name(resource_name, &format!("{field} /Font resource name"))?;
                        let font = match value {
                            Value::Array(_, true) => {
                                self.structure_object_name(value).map_err(|_| {
                                    format!(
                                        "{field} /Font /{resource_name} requires a {{name}} font reference"
                                    )
                                })?
                            }
                            _ => {
                                return Err(format!(
                                    "{field} /Font /{resource_name} requires a {{name}} font reference"
                                ));
                            }
                        };
                        bytes = bytes.saturating_add(resource_name.len() + font.len() + 16);
                        fonts.insert(Rc::clone(resource_name), font);
                    }
                    resources.fonts = fonts;
                }
            } else {
                let encoded = self.encode_resource_dictionary(
                    category,
                    &format!("{field} /{key}"),
                    &mut bytes,
                )?;
                resources.categories.insert(Rc::clone(key), encoded);
            }
            self.check_allocation(bytes)?;
        }
        self.check_allocation(bytes)?;
        Ok((resources, bytes))
    }

    fn encode_resource_dictionary(
        &self,
        fields: &Dictionary,
        field: &str,
        bytes: &mut usize,
    ) -> Result<Vec<u8>, String> {
        const MAX_VALUE_BYTES: usize = 64 * 1024;
        let base = *bytes;
        let mut out = b"<<".to_vec();
        for (key, value) in fields {
            if key.is_empty() || key.len() > 127 || key.as_bytes().contains(&0) {
                return Err(format!(
                    "{field} dictionary key requires 1..=127 bytes without NUL"
                ));
            }
            out.push(b' ');
            out.push(b'/');
            out.extend_from_slice(crate::pdf_name_bytes(key.as_bytes()).as_bytes());
            out.push(b' ');
            let child = self.encode_resource_value(value, field, 1, bytes)?;
            out.extend_from_slice(&child);
        }
        out.extend_from_slice(b" >>");
        *bytes = base
            .checked_add(out.len())
            .filter(|&total| total <= MAX_VALUE_BYTES)
            .ok_or_else(|| format!("{field} entries exceed 64 KiB"))?;
        self.check_allocation(*bytes)?;
        Ok(out)
    }

    fn encode_resource_value(
        &self,
        value: &Value,
        field: &str,
        depth: usize,
        bytes: &mut usize,
    ) -> Result<Vec<u8>, String> {
        const MAX_DEPTH: usize = 8;
        const MAX_VALUE_BYTES: usize = 64 * 1024;
        if depth >= MAX_DEPTH {
            return Err(format!("{field} value nesting exceeds {MAX_DEPTH} levels"));
        }
        let base = *bytes;
        let mut out = Vec::new();
        match value {
            Value::Null => out.extend_from_slice(b"null"),
            Value::Bool(true) => out.extend_from_slice(b"true"),
            Value::Bool(false) => out.extend_from_slice(b"false"),
            Value::Int(number) => out.extend_from_slice(number.to_string().as_bytes()),
            Value::Real(number) => {
                if !number.is_finite() || number.abs() > f64::from(MAX_PAGE_POINTS) * 2. {
                    return Err(format!("{field} number exceeds PDF bounds"));
                }
                out.extend_from_slice(number.to_string().as_bytes());
            }
            Value::Name(name, false) => {
                checked_name(name, field)?;
                out.push(b'/');
                out.extend_from_slice(crate::pdf_name_bytes(name.as_bytes()).as_bytes());
            }
            Value::String(id, start, len) => {
                push_pdf_hex_string(&mut out, &self.strings[*id].value[*start..*start + *len]);
            }
            Value::Array(id, false) => {
                let values = &self.arrays[*id].value;
                out.push(b'[');
                for value in values {
                    out.push(b' ');
                    let child = self.encode_resource_value(value, field, depth + 1, bytes)?;
                    out.extend_from_slice(&child);
                }
                out.extend_from_slice(b" ]");
            }
            Value::Dict(id) => {
                out.extend_from_slice(b"<<");
                for (key, value) in &self.dictionaries[*id].value {
                    if key.is_empty() || key.len() > 127 || key.as_bytes().contains(&0) {
                        return Err(format!(
                            "{field} dictionary key requires 1..=127 bytes without NUL"
                        ));
                    }
                    out.push(b' ');
                    out.push(b'/');
                    out.extend_from_slice(crate::pdf_name_bytes(key.as_bytes()).as_bytes());
                    out.push(b' ');
                    let child = self.encode_resource_value(value, field, depth + 1, bytes)?;
                    out.extend_from_slice(&child);
                }
                out.extend_from_slice(b" >>");
            }
            Value::Array(_, true) => {
                return Err(format!(
                    "{field} direct values cannot contain {{name}} object references"
                ));
            }
            Value::Name(_, true)
            | Value::Operator(_)
            | Value::PdfmarkFile(_)
            | Value::PageDevice(_)
            | Value::Save(_)
            | Value::Mark => {
                return Err(format!("unsupported {field} value"));
            }
        }
        *bytes = base
            .checked_add(out.len())
            .filter(|&total| total <= MAX_VALUE_BYTES)
            .ok_or_else(|| format!("{field} entries exceed 64 KiB"))?;
        Ok(out)
    }

    pub(super) fn parse_widget_appearances(
        &self,
        value: &Value,
        field: &str,
    ) -> Result<(BTreeMap<ObjectName, PostScriptAppearance>, usize), String> {
        let Value::Dict(id) = value else {
            return Err(format!("{field} requires a dictionary"));
        };
        let dictionary = &self.dictionaries[*id].value;
        if dictionary.is_empty() {
            return Err(format!("{field} requires /N, /R or /D"));
        }
        let mut appearances = BTreeMap::new();
        let mut bytes = 0usize;
        for (key, value) in dictionary {
            if !matches!(key.as_ref(), "N" | "R" | "D") {
                return Err(format!("unsupported {field} entry /{key}"));
            }
            let appearance = match value {
                Value::Array(_, true) => {
                    let stream = self.structure_object_name(value).map_err(|_| {
                        format!("{field} /{key} requires a {{name}} stream reference")
                    })?;
                    bytes = bytes.saturating_add(stream.len() + 16);
                    PostScriptAppearance::Stream(stream)
                }
                Value::Dict(states_id) => {
                    let states = &self.dictionaries[*states_id].value;
                    if states.is_empty() || states.len() > MAX_FORM_APPEARANCE_STATES {
                        return Err(format!(
                            "{field} /{key} requires 1..={MAX_FORM_APPEARANCE_STATES} appearance states"
                        ));
                    }
                    let mut map = BTreeMap::new();
                    for (state, value) in states {
                        checked_name(state, &format!("{field} /{key} state name"))?;
                        let stream = match value {
                            Value::Array(_, true) => {
                                self.structure_object_name(value).map_err(|_| {
                                    format!(
                                        "{field} /{key} state /{state} requires a {{name}} stream reference"
                                    )
                                })?
                            }
                            _ => {
                                return Err(format!(
                                    "{field} /{key} state /{state} requires a {{name}} stream reference"
                                ));
                            }
                        };
                        bytes = bytes.saturating_add(state.len() + stream.len() + 16);
                        map.insert(Rc::clone(state), stream);
                    }
                    PostScriptAppearance::States(map)
                }
                _ => {
                    return Err(format!(
                        "{field} /{key} requires a {{name}} stream reference or state dictionary"
                    ));
                }
            };
            self.check_allocation(bytes)?;
            appearances.insert(Rc::clone(key), appearance);
        }
        Ok((appearances, bytes))
    }

    pub(super) fn parse_widget_page_reference(
        &self,
        value: &Value,
        current_page: usize,
        field: &str,
    ) -> Result<usize, String> {
        let Value::Array(id, true) = value else {
            return Err(format!("{field} requires {{ThisPage}} or {{PageN}}"));
        };
        let [Value::Name(name, true)] = self.arrays[*id].value.as_slice() else {
            return Err(format!("{field} requires {{ThisPage}} or {{PageN}}"));
        };
        if name.as_ref() == "ThisPage" {
            return Ok(current_page);
        }
        if let Some(digits) = name.strip_prefix("Page")
            && let Ok(number) = digits.parse::<usize>()
            && (1..=10_000).contains(&number)
        {
            let page = number - 1;
            if page != current_page {
                return Err(format!(
                    "{field} reference {name} does not match active page {}",
                    current_page + 1
                ));
            }
            return Ok(page);
        }
        Err(format!("{field} requires {{ThisPage}} or {{PageN}}"))
    }

    pub(super) fn is_form_stream_dictionary(&self, fields: &Dictionary) -> bool {
        matches!(
            fields.get("Type"),
            Some(Value::Name(kind, false)) if kind.as_ref() == "XObject"
        ) || matches!(
            fields.get("Subtype"),
            Some(Value::Name(kind, false)) if kind.as_ref() == "Form"
        ) || (fields.contains_key("BBox")
            && !fields.contains_key("S")
            && !fields.contains_key("NS"))
    }

    pub(super) fn parse_form_stream_attributes(
        &self,
        fields: &Dictionary,
        context: &str,
    ) -> Result<(FormStreamAttributes, usize), String> {
        let mut has_type = false;
        let mut has_subtype = false;
        let mut bbox = None;
        let mut matrix = None;
        let mut form_type = None;
        let mut resources = None;
        let mut bytes = 0usize;
        for (key, value) in fields {
            match key.as_ref() {
                "Type" => {
                    if name(value).map_err(|_| format!("{context} /Type requires /XObject"))?
                        != "XObject"
                    {
                        return Err(format!("{context} /Type requires /XObject"));
                    }
                    has_type = true;
                }
                "Subtype" => {
                    if name(value).map_err(|_| format!("{context} /Subtype requires /Form"))?
                        != "Form"
                    {
                        return Err(format!("{context} /Subtype requires /Form"));
                    }
                    has_subtype = true;
                }
                "BBox" => {
                    let rect = self
                        .numeric_array::<4>(value)
                        .map_err(|error| format!("{context} /BBox: {error}"))?;
                    if rect.iter().any(|value| !value.is_finite())
                        || rect[0] >= rect[2]
                        || rect[1] >= rect[3]
                    {
                        return Err(format!(
                            "{context} /BBox requires four numbers with positive extents"
                        ));
                    }
                    bbox = Some(rect);
                }
                "Matrix" => {
                    let values = self
                        .numeric_array::<6>(value)
                        .map_err(|error| format!("{context} /Matrix: {error}"))?;
                    if values.iter().any(|value| !value.is_finite()) {
                        return Err(format!("{context} /Matrix requires six finite numbers"));
                    }
                    matrix = Some(values);
                }
                "FormType" => {
                    if !matches!(value, Value::Int(1)) {
                        return Err(format!("{context} /FormType requires 1"));
                    }
                    form_type = Some(1);
                }
                "Resources" => {
                    let (parsed, resource_bytes) =
                        self.parse_postscript_resources(value, &format!("{context} /Resources"))?;
                    bytes = bytes.saturating_add(resource_bytes);
                    resources = Some(parsed);
                }
                _ => return Err(format!("unsupported {context} key /{key}")),
            }
        }
        if !has_type {
            return Err(format!("{context} requires /Type /XObject"));
        }
        if !has_subtype {
            return Err(format!("{context} requires /Subtype /Form"));
        }
        let bbox = bbox.ok_or_else(|| format!("{context} requires /BBox"))?;
        let bytes = bytes.saturating_add(std::mem::size_of::<FormStreamAttributes>() + 64);
        self.check_allocation(bytes)?;
        Ok((
            FormStreamAttributes {
                bbox,
                matrix,
                form_type,
                resources,
            },
            bytes,
        ))
    }

    pub(super) fn is_postscript_font_dictionary(&self, fields: &Dictionary) -> bool {
        matches!(
            fields.get("Type"),
            Some(Value::Name(kind, false)) if kind.as_ref() == "Font"
        )
    }

    pub(super) fn parse_postscript_font(
        &self,
        fields: &Dictionary,
        context: &str,
    ) -> Result<(PostScriptFont, usize), String> {
        let mut has_type = false;
        let mut has_subtype = false;
        let mut name_value = None;
        let mut base_font = None;
        let mut encoding = None;
        let mut bytes = 0usize;
        for (key, value) in fields {
            match key.as_ref() {
                "Type" => {
                    if name(value).map_err(|_| format!("{context} /Type requires /Font"))? != "Font"
                    {
                        return Err(format!("{context} /Type requires /Font"));
                    }
                    has_type = true;
                }
                "Subtype" => {
                    if name(value).map_err(|_| format!("{context} /Subtype requires /Type1"))?
                        != "Type1"
                    {
                        return Err(format!("{context} /Subtype requires /Type1"));
                    }
                    has_subtype = true;
                }
                "Name" => {
                    let parsed = name(value)
                        .map_err(|_| format!("{context} /Name requires a literal name"))?;
                    checked_name(parsed, &format!("{context} /Name"))?;
                    bytes = bytes.saturating_add(parsed.len());
                    name_value = Some(Rc::from(parsed));
                }
                "BaseFont" => {
                    let parsed = name(value)
                        .map_err(|_| format!("{context} /BaseFont requires a literal name"))?;
                    checked_name(parsed, &format!("{context} /BaseFont"))?;
                    bytes = bytes.saturating_add(parsed.len());
                    base_font = Some(Rc::from(parsed));
                }
                "Encoding" => {
                    let parsed = name(value)
                        .map_err(|_| format!("{context} /Encoding requires a literal name"))?;
                    checked_name(parsed, &format!("{context} /Encoding"))?;
                    bytes = bytes.saturating_add(parsed.len());
                    encoding = Some(Rc::from(parsed));
                }
                _ => return Err(format!("unsupported pdfmark font key /{key}")),
            }
        }
        if !has_type {
            return Err(format!("{context} requires /Type /Font"));
        }
        if !has_subtype {
            return Err(format!("{context} requires /Subtype /Type1"));
        }
        let base_font = base_font.ok_or_else(|| format!("{context} requires /BaseFont"))?;
        let bytes = bytes.saturating_add(std::mem::size_of::<PostScriptFont>() + 32);
        self.check_allocation(bytes)?;
        Ok((
            PostScriptFont {
                name: name_value,
                base_font,
                encoding,
            },
            bytes,
        ))
    }

    pub(super) fn validate_widget_entry(&self, key: &str, value: &Value) -> Result<(), String> {
        match key {
            "FT" => match value {
                Value::Name(kind, false)
                    if matches!(kind.as_ref(), "Btn" | "Tx" | "Ch" | "Sig") =>
                {
                    Ok(())
                }
                _ => Err("pdfmark /ANN /Widget /FT requires /Btn, /Tx, /Ch or /Sig".into()),
            },
            "Ff" | "MaxLen" => match value {
                Value::Int(number) if u32::try_from(*number).is_ok() => Ok(()),
                _ => Err(format!(
                    "pdfmark /ANN /Widget /{key} requires a nonnegative 32-bit integer"
                )),
            },
            "Q" => match value {
                Value::Int(0..=2) => Ok(()),
                _ => Err("pdfmark /ANN /Widget /Q requires 0, 1 or 2".into()),
            },
            "F" => match value {
                Value::Int(number) if *number >= 0 => Ok(()),
                _ => Err("pdfmark /ANN /Widget /F requires a nonnegative 32-bit integer".into()),
            },
            "T" => {
                let raw = self
                    .pdfmark_string(value)
                    .map_err(|_| "pdfmark /ANN /Widget /T requires a nonempty string")?;
                if raw.is_empty() {
                    return Err("pdfmark /ANN /Widget /T requires a nonempty string".into());
                }
                Ok(())
            }
            "TU" | "TM" | "DA" => {
                self.pdfmark_string(value)
                    .map_err(|_| format!("pdfmark /ANN /Widget /{key} requires a string"))?;
                Ok(())
            }
            "V" | "DV" => match value {
                Value::String(..) => {
                    self.pdfmark_string(value)?;
                    Ok(())
                }
                Value::Name(name, false) => {
                    checked_name(name, &format!("pdfmark /ANN /Widget /{key}"))?;
                    Ok(())
                }
                _ => Err(format!(
                    "pdfmark /ANN /Widget /{key} requires a PDF text string or literal name"
                )),
            },
            "AS" => {
                let name = name(value).map_err(
                    |_| "pdfmark /ANN /Widget /AS requires a literal appearance state name",
                )?;
                checked_name(name, "pdfmark /ANN /Widget /AS")?;
                Ok(())
            }
            "H" => match value {
                Value::Name(name, false) if matches!(name.as_ref(), "N" | "I" | "O" | "P") => {
                    Ok(())
                }
                _ => Err("pdfmark /ANN /Widget /H requires /N, /I, /O or /P".into()),
            },
            "BS" | "MK" => match value {
                Value::Dict(_) => Ok(()),
                _ => Err(format!("pdfmark /ANN /Widget /{key} requires a dictionary")),
            },
            _ => Ok(()),
        }
    }
}

fn checked_name<'a>(name: &'a str, field: &str) -> Result<&'a str, String> {
    if name.is_empty() || name.len() > 127 || name.as_bytes().contains(&0) {
        return Err(format!(
            "{field} requires a nonempty name of at most 127 bytes without NUL"
        ));
    }
    Ok(name)
}

fn push_pdf_hex_string(out: &mut Vec<u8>, bytes: &[u8]) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    out.push(b'<');
    for &byte in bytes {
        out.extend_from_slice(&[HEX[usize::from(byte >> 4)], HEX[usize::from(byte & 15)]]);
    }
    out.push(b'>');
}
