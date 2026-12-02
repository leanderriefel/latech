use super::{
    DirectOrNamed, IdTreeContents, IdTreeNode, ObjectName, RoleMap, RoleTarget, StructureObject,
    StructureTree, string, write_references,
};
use crate::pdfmark::text::PdfTextString;
use std::{
    collections::{BTreeMap, HashSet},
    io::Write,
    num::NonZeroU32,
};

pub(crate) struct NumberTreeNode {
    pub limits: Option<[u32; 2]>,
    pub contents: NumberTreeContents,
}

pub(crate) enum NumberTreeContents {
    Nums(BTreeMap<u32, NumberTreeValue>),
    Kids(Vec<ObjectName>),
}

pub(crate) enum NumberTreeValue {
    PageOwners(Vec<Option<ObjectName>>),
    Reference(ObjectName),
    Label(Box<PageLabel>),
}

pub(crate) struct PageLabel {
    pub has_type: bool,
    pub style: Option<PageLabelStyle>,
    pub prefix: Option<PdfTextString>,
    pub start: Option<NonZeroU32>,
}

#[derive(Clone, Copy)]
pub(crate) enum PageLabelStyle {
    Decimal,
    UpperRoman,
    LowerRoman,
    UpperLetters,
    LowerLetters,
}

impl PageLabelStyle {
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        [
            Self::Decimal,
            Self::UpperRoman,
            Self::LowerRoman,
            Self::UpperLetters,
            Self::LowerLetters,
        ]
        .into_iter()
        .find(|style| style.name() == name)
    }

    fn name(self) -> &'static str {
        match self {
            Self::Decimal => "D",
            Self::UpperRoman => "R",
            Self::LowerRoman => "r",
            Self::UpperLetters => "A",
            Self::LowerLetters => "a",
        }
    }
}

impl PageLabel {
    pub(super) fn write(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(b"<<");
        if self.has_type {
            out.extend_from_slice(b" /Type /PageLabel");
        }
        if let Some(style) = self.style {
            put!(out, " /S /{}", style.name());
        }
        if let Some(prefix) = &self.prefix {
            out.extend_from_slice(b" /P ");
            let bytes = prefix.as_bytes();
            if bytes.starts_with(b"\xEF\xBB\xBF") {
                // UTF-16BE preserves the prefix in PDF 1.7 as well as PDF 2.0.
                let mut utf16 = b"\xFE\xFF".to_vec();
                utf16.extend(prefix.as_str().encode_utf16().flat_map(u16::to_be_bytes));
                string(out, &utf16);
            } else {
                string(out, bytes);
            }
        }
        if let Some(start) = self.start {
            put!(out, " /St {start}");
        }
    }
}

impl NumberTreeNode {
    pub(super) fn write(&self, body: &mut Vec<u8>, id: impl Fn(&ObjectName) -> u32) {
        body.extend_from_slice(b"<<");
        if let Some([first, last]) = self.limits {
            put!(body, " /Limits [{first} {last}]");
        }
        match &self.contents {
            NumberTreeContents::Kids(kids) => {
                body.extend_from_slice(b" /Kids ");
                write_references(body, kids.iter(), id);
            }
            NumberTreeContents::Nums(entries) => {
                body.extend_from_slice(b" /Nums [");
                for (key, entry) in entries {
                    put!(body, " {key}");
                    match entry {
                        NumberTreeValue::PageOwners(slots) => {
                            body.extend_from_slice(b" [");
                            for owner in slots {
                                match owner {
                                    Some(owner) => put!(body, " {} 0 R", id(owner)),
                                    None => body.extend_from_slice(b" null"),
                                }
                            }
                            body.extend_from_slice(b" ]");
                        }
                        NumberTreeValue::Reference(name) => put!(body, " {} 0 R", id(name)),
                        NumberTreeValue::Label(label) => {
                            body.push(b' ');
                            label.write(body);
                            body.extend_from_slice(b" >>");
                        }
                    }
                }
                body.extend_from_slice(b" ]");
            }
        }
    }
}

#[derive(Clone, Copy)]
enum LabelNode<'a> {
    Nums(Option<[u32; 2]>, &'a BTreeMap<u32, NumberTreeValue>),
    Kids(Option<[u32; 2]>, &'a [ObjectName]),
}

impl LabelNode<'_> {
    fn limits(self) -> Option<[u32; 2]> {
        match self {
            Self::Nums(limits, _) | Self::Kids(limits, _) => limits,
        }
    }
}

impl<'a> From<&'a NumberTreeNode> for LabelNode<'a> {
    fn from(node: &'a NumberTreeNode) -> Self {
        match &node.contents {
            NumberTreeContents::Nums(entries) => Self::Nums(node.limits, entries),
            NumberTreeContents::Kids(children) => Self::Kids(node.limits, children),
        }
    }
}

impl StructureTree {
    pub(super) fn validate_page_labels<'a>(
        &'a self,
        page_count: usize,
        seen: &mut HashSet<&'a ObjectName>,
    ) -> Result<(), String> {
        let Some(tree) = self.page_labels.as_deref() else {
            return Ok(());
        };
        let root = match tree {
            DirectOrNamed::Direct(node) => LabelNode::from(node),
            DirectOrNamed::Named(name) => {
                let node = self.page_label_node(name)?;
                seen.insert(name);
                node
            }
        };
        if root.limits().is_some() {
            return Err("pdfmark /PageLabels root cannot have /Limits".into());
        }
        let mut pending = vec![root];
        let mut first = None;
        while let Some(node) = pending.pop() {
            let range = match node {
                LabelNode::Nums(_, entries) => {
                    let (Some((&first, _)), Some((&last, _))) =
                        (entries.first_key_value(), entries.last_key_value())
                    else {
                        return Err("pdfmark /PageLabels /Nums must contain a page index".into());
                    };
                    if last as usize >= page_count {
                        return Err(format!(
                            "pdfmark /PageLabels index {last} is outside the {page_count}-page document"
                        ));
                    }
                    for (&page, entry) in entries {
                        match entry {
                            NumberTreeValue::Label(_) => {}
                            NumberTreeValue::Reference(name) => {
                                if !is_page_label(self.object(name)?) {
                                    return Err(format!(
                                        "pdfmark /PageLabels index {page} must reference a page label dictionary"
                                    ));
                                }
                                seen.insert(name);
                            }
                            NumberTreeValue::PageOwners(_) => {
                                return Err(format!(
                                    "pdfmark /PageLabels index {page} requires a page label dictionary"
                                ));
                            }
                        }
                    }
                    [first, last]
                }
                LabelNode::Kids(_, children) => {
                    let mut range: Option<[u32; 2]> = None;
                    for child in children {
                        if !seen.insert(child) {
                            return Err(format!(
                                "cycle or repeated pdfmark /PageLabels /Kids reference to {child}"
                            ));
                        }
                        let node = self.page_label_node(child)?;
                        let [lower, upper] = node.limits().ok_or_else(|| {
                            format!("pdfmark /PageLabels child {child} requires /Limits")
                        })?;
                        match &mut range {
                            Some([_, previous]) if *previous >= lower => {
                                return Err("pdfmark /PageLabels /Kids ranges must be ascending and disjoint".into());
                            }
                            Some([_, previous]) => *previous = upper,
                            None => range = Some([lower, upper]),
                        }
                        pending.push(node);
                    }
                    range.ok_or("pdfmark /PageLabels /Kids must contain a node")?
                }
            };
            if node.limits().is_some_and(|limits| limits != range) {
                return Err("pdfmark /PageLabels /Limits disagree with the node range".into());
            }
            first.get_or_insert(range[0]);
        }
        if first != Some(0) {
            return Err("pdfmark /PageLabels must label zero-based page index 0".into());
        }
        Ok(())
    }

    fn page_label_node(&self, name: &ObjectName) -> Result<LabelNode<'_>, String> {
        match self.object(name)? {
            StructureObject::NumberTree(node) => Ok(LabelNode::from(node)),
            // A root containing only /Kids has the same syntax for both tree kinds.
            StructureObject::IdTree(IdTreeNode {
                limits: None,
                contents: IdTreeContents::Kids(kids),
            }) => Ok(LabelNode::Kids(None, kids)),
            _ => Err(format!(
                "pdfmark /PageLabels reference {name} must be a number tree node"
            )),
        }
    }
}

fn is_page_label(object: &StructureObject) -> bool {
    match object {
        StructureObject::PageLabel(_) => true,
        // A named label with only name values also has the role map dictionary shape.
        StructureObject::RoleMap(RoleMap(fields)) => fields.iter().all(|(key, value)| {
            let RoleTarget::Name(value) = value else {
                return false;
            };
            match key.as_str() {
                "Type" => value.as_str() == "PageLabel",
                "S" => PageLabelStyle::from_name(value.as_str()).is_some(),
                _ => false,
            }
        }),
        _ => false,
    }
}
