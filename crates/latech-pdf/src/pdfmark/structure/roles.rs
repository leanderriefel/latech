use crate::pdf_name;
use std::{
    collections::{BTreeMap, HashMap, hash_map::Entry},
    io::Write,
    rc::Rc,
};

#[derive(PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct StructureRole(Rc<str>);

impl StructureRole {
    pub(crate) fn new(name: &Rc<str>) -> Result<Self, String> {
        if name.is_empty() || name.contains('\0') {
            return Err("pdfmark structure role name must be nonempty and contain no NUL".into());
        }
        Ok(Self(name.clone()))
    }

    pub(super) fn as_str(&self) -> &str {
        &self.0
    }

    pub(super) fn is_standard(&self) -> bool {
        matches!(
            self.as_str(),
            "Document"
                | "Part"
                | "Art"
                | "Sect"
                | "Div"
                | "BlockQuote"
                | "Caption"
                | "TOC"
                | "TOCI"
                | "Index"
                | "NonStruct"
                | "Private"
                | "H"
                | "H1"
                | "H2"
                | "H3"
                | "H4"
                | "H5"
                | "H6"
                | "P"
                | "L"
                | "LI"
                | "Lbl"
                | "LBody"
                | "Table"
                | "TR"
                | "TH"
                | "TD"
                | "THead"
                | "TBody"
                | "TFoot"
                | "Span"
                | "Quote"
                | "Note"
                | "Reference"
                | "BibEntry"
                | "Code"
                | "Link"
                | "Annot"
                | "Ruby"
                | "RB"
                | "RT"
                | "RP"
                | "Warichu"
                | "WT"
                | "WP"
                | "Figure"
                | "Formula"
                | "Form"
        )
    }
}

pub(crate) struct RoleMap(BTreeMap<StructureRole, StructureRole>);

enum Resolution {
    Visiting,
    Resolved,
}

impl RoleMap {
    pub(crate) fn new(mappings: BTreeMap<StructureRole, StructureRole>) -> Result<Self, String> {
        let mut states = HashMap::new();
        let mut path = Vec::new();
        for start in mappings.keys() {
            let mut role = start;
            while let Some(target) = mappings.get(role) {
                match states.entry(role) {
                    Entry::Vacant(slot) => {
                        slot.insert(Resolution::Visiting);
                        path.push(role);
                    }
                    Entry::Occupied(slot) => match slot.get() {
                        Resolution::Resolved => break,
                        Resolution::Visiting => {
                            return Err(format!("cycle in pdfmark /RoleMap at /{}", role.as_str()));
                        }
                    },
                }
                role = target;
            }
            if !states.contains_key(role) && !role.is_standard() {
                return Err(format!(
                    "pdfmark /RoleMap /{} ends at nonstandard role /{}",
                    start.as_str(),
                    role.as_str(),
                ));
            }
            for role in path.drain(..) {
                states.insert(role, Resolution::Resolved);
            }
        }
        Ok(Self(mappings))
    }

    pub(super) fn contains(&self, role: &StructureRole) -> bool {
        self.0.contains_key(role)
    }

    pub(super) fn write(self, body: &mut Vec<u8>) {
        body.extend_from_slice(b"<<");
        for (role, target) in self.0 {
            put!(
                body,
                " /{} /{}",
                pdf_name(role.as_str()),
                pdf_name(target.as_str())
            );
        }
    }
}
