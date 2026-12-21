use super::{
    NamedObject, ObjectName, StreamObject, StructureObject, StructureTree,
    forms::MAX_ACRO_FORM_FIELDS,
};
use crate::pdfmark::forms::{
    PostScriptAcroForm, PostScriptAcroFormSource, PostScriptFormFields, PostScriptResources,
};
use std::collections::BTreeSet;

impl StructureTree {
    pub(super) fn validate_postscript_forms(
        &self,
        page_count: usize,
        named_form_streams: &BTreeSet<ObjectName>,
        extra_targets: &mut BTreeSet<ObjectName>,
    ) -> Result<(), String> {
        for name in named_form_streams {
            self.validate_form_stream(name, extra_targets)?;
        }
        if let Some(source) = &self.acro_form {
            match source {
                PostScriptAcroFormSource::Direct(form) => {
                    self.validate_acro_form(form, "pdfmark /AcroForm", page_count, extra_targets)?;
                }
                PostScriptAcroFormSource::Named(name) => {
                    match self.object(name) {
                        Ok(StructureObject::AcroForm(form)) => {
                            self.validate_acro_form(
                                form,
                                &format!("pdfmark /AcroForm reference {name}"),
                                page_count,
                                extra_targets,
                            )?;
                        }
                        Ok(_) => {
                            return Err(format!(
                                "pdfmark /AcroForm reference {name} must be an AcroForm dictionary"
                            ));
                        }
                        Err(error) => {
                            return Err(format!("pdfmark /AcroForm reference {name}: {error}"));
                        }
                    }
                    extra_targets.insert(name.clone());
                }
            }
        }
        Ok(())
    }

    fn validate_form_stream(
        &self,
        name: &ObjectName,
        extra_targets: &mut BTreeSet<ObjectName>,
    ) -> Result<(), String> {
        match self.named_object(name) {
            Ok(NamedObject::Stream(StreamObject::Form { attributes, data })) => {
                if data.is_empty() {
                    return Err(format!("pdfmark form XObject {name} has no data"));
                }
                if let Some(resources) = &attributes.resources {
                    self.validate_resources(
                        resources,
                        &format!("pdfmark form XObject {name} /Resources"),
                        extra_targets,
                    )?;
                }
                extra_targets.insert(name.clone());
                Ok(())
            }
            Ok(NamedObject::Stream(StreamObject::Undeclared(_))) => Err(format!(
                "pdfmark form XObject {name} requires /Type /XObject /Subtype /Form /BBox attributes"
            )),
            Ok(_) => Err(format!(
                "pdfmark widget appearance reference {name} must be a Form XObject stream"
            )),
            Err(error) => Err(format!(
                "pdfmark widget appearance reference {name}: {error}"
            )),
        }
    }

    fn validate_acro_form(
        &self,
        form: &PostScriptAcroForm,
        context: &str,
        page_count: usize,
        extra_targets: &mut BTreeSet<ObjectName>,
    ) -> Result<(), String> {
        let fields_context = format!("{context} /Fields");
        let fields =
            self.resolve_form_fields(&form.fields, &fields_context, false, extra_targets)?;
        let mut seen = BTreeSet::new();
        for name in &fields {
            self.validate_widget_field(name, &fields_context, page_count, extra_targets)?;
            if !seen.insert(name.clone()) {
                return Err(format!("{fields_context} repeats field reference {name}"));
            }
        }
        if let Some(order) = &form.calculation_order {
            let order_context = format!("{context} /CO");
            let order = self.resolve_form_fields(order, &order_context, false, extra_targets)?;
            let mut seen_order = BTreeSet::new();
            for name in &order {
                if !seen_order.insert(name.clone()) {
                    return Err(format!("{order_context} repeats field reference {name}"));
                }
                if !seen.contains(name) {
                    return Err(format!(
                        "{order_context} field reference {name} is not in the /Fields tree"
                    ));
                }
            }
        }
        if let Some(resources) = &form.default_resources {
            self.validate_resources(resources, &format!("{context} /DR"), extra_targets)?;
        }
        Ok(())
    }

    fn resolve_form_fields(
        &self,
        fields: &PostScriptFormFields,
        context: &str,
        allow_empty: bool,
        extra_targets: &mut BTreeSet<ObjectName>,
    ) -> Result<Vec<ObjectName>, String> {
        match fields {
            PostScriptFormFields::Direct(names) => {
                if !allow_empty && names.is_empty() {
                    return Err(format!(
                        "{context} requires 1..={MAX_ACRO_FORM_FIELDS} field references"
                    ));
                }
                Ok(names.clone())
            }
            PostScriptFormFields::Named(name) => {
                let NamedObject::Array(slots) = self
                    .named_object(name)
                    .map_err(|error| format!("{context} reference {name}: {error}"))?
                else {
                    return Err(format!(
                        "{context} reference {name} must be an array of field references"
                    ));
                };
                if (slots.is_empty() && !allow_empty) || slots.len() > MAX_ACRO_FORM_FIELDS {
                    return Err(format!(
                        "{context} array {name} requires 1..={MAX_ACRO_FORM_FIELDS} field references"
                    ));
                }
                let mut names = Vec::with_capacity(slots.len());
                let mut seen = BTreeSet::new();
                for slot in slots {
                    let value = slot
                        .as_ref()
                        .ok_or_else(|| format!("{context} array {name} has an empty slot"))?;
                    if !seen.insert(value.clone()) {
                        return Err(format!(
                            "{context} array {name} repeats field reference {value}"
                        ));
                    }
                    names.push(value.clone());
                }
                extra_targets.insert(name.clone());
                Ok(names)
            }
        }
    }

    fn validate_widget_field(
        &self,
        name: &ObjectName,
        context: &str,
        page_count: usize,
        extra_targets: &mut BTreeSet<ObjectName>,
    ) -> Result<(), String> {
        match self.named_object(name) {
            Ok(NamedObject::Annotation {
                widget: true,
                page,
                struct_parent,
                ..
            }) => {
                if *page >= page_count {
                    return Err(format!(
                        "{context} reference {name} belongs to a missing page"
                    ));
                }
                if struct_parent.is_some() && self.root.is_none() {
                    return Err(format!(
                        "linked pdfmark annotation {name} requires a catalog /StructTreeRoot"
                    ));
                }
                extra_targets.insert(name.clone());
                Ok(())
            }
            Ok(_) => Err(format!(
                "{context} reference {name} must be a named /Subtype /Widget annotation"
            )),
            Err(error) => Err(format!("{context} reference {name}: {error}")),
        }
    }

    fn validate_resources(
        &self,
        resources: &PostScriptResources,
        context: &str,
        extra_targets: &mut BTreeSet<ObjectName>,
    ) -> Result<(), String> {
        for name in resources.font_references() {
            match self.object(name) {
                Ok(StructureObject::Font(_)) => {}
                Ok(_) => {
                    return Err(format!(
                        "{context} /Font reference {name} must be a /Type /Font dictionary"
                    ));
                }
                Err(error) => {
                    return Err(format!("{context} /Font reference {name}: {error}"));
                }
            }
            extra_targets.insert(name.clone());
        }
        Ok(())
    }
}
