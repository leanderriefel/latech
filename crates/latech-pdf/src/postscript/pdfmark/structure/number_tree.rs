use super::{Dictionary, MAX_PARENT_TREE_SLOTS, Value, Vm, check_keys, name, nonnegative};
use crate::pdfmark::{
    structure::{
        DirectOrNamed, MAX_NAMESPACE_ENTRIES, NumberTreeContents, NumberTreeNode, NumberTreeValue,
        ObjectName, PageLabel, PageLabelStyle,
    },
    text::PdfTextString,
};
use std::{cmp::Ordering, collections::BTreeMap, num::NonZeroU32};

impl Vm {
    pub(super) fn page_labels_source(
        &self,
        source: &Value,
    ) -> Result<(Box<DirectOrNamed<NumberTreeNode>>, usize), String> {
        let (tree, bytes) = if let Value::Dict(id) = source {
            let (node, bytes) = self.number_tree(&self.dictionaries[*id].value)?;
            (DirectOrNamed::Direct(node), bytes)
        } else {
            let name = self.structure_object_name(source).map_err(|detail| {
                format!("pdfmark /PageLabels requires a number tree dictionary: {detail}")
            })?;
            (DirectOrNamed::Named(name), 0)
        };
        let bytes = bytes + size_of::<DirectOrNamed<NumberTreeNode>>();
        self.check_allocation(bytes)?;
        Ok((Box::new(tree), bytes))
    }

    pub(super) fn is_number_tree(&self, fields: &Dictionary) -> bool {
        fields.contains_key("Nums")
            || fields
                .get("Limits")
                .is_some_and(|limits| matches!(self.pdfmark_array(limits), Ok([Value::Int(_), ..])))
    }

    pub(super) fn number_tree(
        &self,
        fields: &Dictionary,
    ) -> Result<(NumberTreeNode, usize), String> {
        check_keys(fields, &["Nums", "Kids", "Limits"])?;
        let limits = if let Some(value) = fields.get("Limits") {
            let [lower, upper] = self.pdfmark_array(value)? else {
                return Err("pdfmark number tree /Limits requires two integer keys".into());
            };
            let lower = nonnegative(lower, "Limits lower key")?;
            let upper = nonnegative(upper, "Limits upper key")?;
            if lower > upper {
                return Err("pdfmark number tree /Limits must be in ascending order".into());
            }
            Some([lower, upper])
        } else {
            None
        };
        let (contents, bytes) = match (fields.get("Nums"), fields.get("Kids")) {
            (Some(nums), None) => self.number_tree_entries(nums)?,
            (None, Some(kids)) => {
                let kids = self.pdfmark_array(kids)?;
                if kids.is_empty() || kids.len() > MAX_NAMESPACE_ENTRIES {
                    return Err(
                        "pdfmark number tree /Kids requires 1..65536 child references".into(),
                    );
                }
                let bytes = kids.len() * size_of::<ObjectName>();
                self.check_allocation(bytes)?;
                (
                    NumberTreeContents::Kids(self.structure_references(kids)?),
                    bytes,
                )
            }
            _ => return Err("pdfmark number tree requires exactly one of /Nums and /Kids".into()),
        };
        Ok((NumberTreeNode { limits, contents }, bytes))
    }

    pub(super) fn page_label(
        &self,
        fields: &Dictionary,
        reserved: usize,
    ) -> Result<(PageLabel, usize), String> {
        check_keys(fields, &["Type", "S", "P", "St"])?;
        let has_type = match fields.get("Type") {
            None => false,
            Some(Value::Name(kind, false)) if kind.as_ref() == "PageLabel" => true,
            _ => {
                return Err("pdfmark page label /Type requires the literal name /PageLabel".into());
            }
        };
        let style = fields
            .get("S")
            .map(|value| {
                let style =
                    name(value).map_err(|_| "pdfmark page label /S requires a literal name")?;
                PageLabelStyle::from_name(style)
                    .ok_or_else(|| format!("unsupported pdfmark page label /S /{style}"))
            })
            .transpose()?;
        let start = match fields.get("St") {
            None => None,
            Some(Value::Int(value)) if *value > 0 => NonZeroU32::new(*value as u32),
            _ => return Err("pdfmark page label /St requires a positive integer".into()),
        };
        let (prefix, bytes) = if let Some(value) = fields.get("P") {
            let raw = self
                .pdfmark_string(value)
                .map_err(|_| "pdfmark page label /P requires a PDF text string")?;
            let bytes = raw.len() * 4;
            self.check_allocation(reserved + bytes)?;
            (
                Some(PdfTextString::new(raw, "pdfmark page label /P")?),
                bytes,
            )
        } else {
            (None, 0)
        };
        Ok((
            PageLabel {
                has_type,
                style,
                prefix,
                start,
            },
            bytes,
        ))
    }

    fn number_tree_entries(&self, nums: &Value) -> Result<(NumberTreeContents, usize), String> {
        let (pairs, remainder) = self.pdfmark_array(nums)?.as_chunks::<2>();
        if !remainder.is_empty() {
            return Err("pdfmark /Nums requires key and value pairs".into());
        }
        let mut rows = BTreeMap::new();
        let mut previous_key = None;
        let mut slots = 0;
        let mut bytes = pairs.len() * 96;
        self.check_allocation(bytes)?;
        for [key, value] in pairs {
            let key = nonnegative(key, "Nums key")?;
            match previous_key.map(|previous| key.cmp(&previous)) {
                Some(Ordering::Equal) => return Err(format!("duplicate pdfmark /Nums key {key}")),
                Some(Ordering::Less) => {
                    return Err("pdfmark /Nums keys must be in ascending order".into());
                }
                _ => {}
            }
            previous_key = Some(key);
            let entry = match value {
                Value::Dict(id) => {
                    bytes += size_of::<PageLabel>();
                    self.check_allocation(bytes)?;
                    let (label, prefix_bytes) =
                        self.page_label(&self.dictionaries[*id].value, bytes)?;
                    bytes += prefix_bytes;
                    NumberTreeValue::Label(Box::new(label))
                }
                Value::Array(id, false) => {
                    let values = &self.arrays[*id].value;
                    slots += values.len();
                    if slots > MAX_PARENT_TREE_SLOTS {
                        return Err("pdfmark /Nums exceeds 65536 parent array entries".into());
                    }
                    bytes += values.len() * size_of::<Option<ObjectName>>();
                    self.check_allocation(bytes)?;
                    let owners = values
                        .iter()
                        .map(|value| match value {
                            Value::Null => Ok(None),
                            _ => self.structure_object_name(value).map(Some),
                        })
                        .collect::<Result<_, _>>()?;
                    NumberTreeValue::PageOwners(owners)
                }
                _ => NumberTreeValue::Reference(self.structure_object_name(value)?),
            };
            rows.insert(key, entry);
        }
        Ok((NumberTreeContents::Nums(rows), bytes))
    }
}
