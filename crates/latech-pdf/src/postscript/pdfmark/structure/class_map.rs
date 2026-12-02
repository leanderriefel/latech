use super::super::choice;
use super::{Dictionary, Value, Vm, check_keys, name, nonnegative, required};
use crate::pdfmark::structure::{ClassAttribute, ClassAttributes, ClassMap, ElementClasses};
use std::{collections::BTreeMap, num::NonZeroU32, rc::Rc};

impl Vm {
    pub(super) fn structure_class_map(
        &self,
        fields: &Dictionary,
    ) -> Result<Option<(ClassMap, usize)>, String> {
        if fields.is_empty() || !fields.values().all(|value| self.is_class_attributes(value)) {
            return Ok(None);
        }

        let mut bytes = fields.len() * 2 * size_of::<(Rc<str>, ClassAttributes)>();
        self.check_allocation(bytes)?;
        let mut classes = BTreeMap::new();
        for (class, value) in fields {
            check_class_name(class)?;
            let attributes = match value {
                Value::Dict(_) => ClassAttributes::Single(self.class_attribute(value)?),
                _ => {
                    let values = self.pdfmark_array(value)?;
                    bytes += values.len() * size_of::<ClassAttribute>();
                    self.check_allocation(bytes)?;
                    let attributes = values
                        .iter()
                        .map(|attribute| self.class_attribute(attribute))
                        .collect::<Result<Vec<_>, _>>()?;
                    ClassAttributes::Array(attributes)
                }
            };
            classes.insert(class.clone(), attributes);
        }
        Ok(Some((ClassMap(classes), bytes)))
    }

    fn is_class_attributes(&self, value: &Value) -> bool {
        match value {
            Value::Dict(_) => true,
            Value::Array(id, false) => {
                matches!(self.arrays[*id].value.first(), Some(Value::Dict(_)))
            }
            _ => false,
        }
    }

    fn class_attribute(&self, value: &Value) -> Result<ClassAttribute, String> {
        let Value::Dict(id) = value else {
            return Err("pdfmark /ClassMap attribute requires a dictionary".into());
        };
        let fields = &self.dictionaries[*id].value;
        match name(required(fields, "O")?)? {
            "Table" => {
                check_keys(fields, &["O", "ColSpan", "Scope"])?;
                let col_span = fields
                    .get("ColSpan")
                    .map(|value| {
                        NonZeroU32::new(nonnegative(value, "ColSpan")?).ok_or_else(|| {
                            "pdfmark /ColSpan requires a positive integer".to_owned()
                        })
                    })
                    .transpose()?;
                let scope = fields
                    .get("Scope")
                    .map(|value| choice(value, &["Row", "Column", "Both"]))
                    .transpose()?;
                Ok(ClassAttribute::Table { col_span, scope })
            }
            "Layout" => {
                check_keys(fields, &["O", "TextAlign"])?;
                let text_align = fields
                    .get("TextAlign")
                    .map(|value| choice(value, &["Start", "Center", "End", "Justify"]))
                    .transpose()?;
                Ok(ClassAttribute::Layout { text_align })
            }
            owner => Err(format!(
                "unsupported pdfmark /ClassMap attribute owner /{owner}"
            )),
        }
    }

    pub(super) fn structure_classes(&self, value: &Value) -> Result<ElementClasses, String> {
        if let Value::Name(class, false) = value {
            check_class_name(class)?;
            return Ok(ElementClasses::Single(class.clone()));
        }
        let classes = self
            .pdfmark_array(value)
            .map_err(|_| "pdfmark /C requires a class name or an array of class names")?;
        if classes.is_empty() {
            return Err("pdfmark /C requires at least one class name".into());
        }
        self.check_allocation(classes.len() * size_of::<Rc<str>>())?;
        let classes = classes
            .iter()
            .map(|value| {
                let Value::Name(class, false) = value else {
                    return Err("pdfmark /C array requires class names".into());
                };
                check_class_name(class)?;
                Ok(class.clone())
            })
            .collect::<Result<Vec<_>, String>>()?;
        Ok(ElementClasses::Array(classes))
    }
}

fn check_class_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name.len() > 127 || name.as_bytes().contains(&0) {
        return Err("pdfmark class names require 1..127 bytes without NUL".into());
    }
    Ok(())
}
