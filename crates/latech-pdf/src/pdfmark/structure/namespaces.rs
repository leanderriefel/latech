use super::{NamedObject, ObjectName, RoleMap, RoleTarget, StructureObject, StructureTree, string};
use crate::pdfmark::text::PdfTextString;
use std::collections::{BTreeMap, HashMap, HashSet, btree_map::Entry};
use std::io::Write;

pub(crate) const MAX_NAMESPACE_ENTRIES: usize = 65_536;
const MAX_NAMESPACE_ROLE_MAPPINGS: usize = 65_536;

pub(super) const PDF17_NAMESPACE: &str = "http://iso.org/pdf/ssn";
pub(super) const PDF20_NAMESPACE: &str = "http://iso.org/pdf2/ssn";
pub(super) const MATHML_NAMESPACE: &str = "http://www.w3.org/1998/Math/MathML";

pub(crate) enum DirectOrNamed<T> {
    Direct(T),
    Named(ObjectName),
}

pub(crate) struct NamespaceDictionary {
    pub has_type: bool,
    pub identifier: PdfTextString,
    pub role_map: Option<DirectOrNamed<RoleMap>>,
}

impl NamespaceDictionary {
    pub(super) fn write(&self, body: &mut Vec<u8>, id: impl Fn(&ObjectName) -> u32) {
        body.extend_from_slice(b"<<");
        if self.has_type {
            body.extend_from_slice(b" /Type /Namespace");
        }
        body.extend_from_slice(b" /NS ");
        string(body, self.identifier.as_bytes());
        if let Some(map) = &self.role_map {
            body.extend_from_slice(b" /RoleMapNS ");
            map.write(body, id);
        }
    }
}

impl DirectOrNamed<RoleMap> {
    pub(super) fn write(&self, body: &mut Vec<u8>, id: impl Fn(&ObjectName) -> u32) {
        match self {
            Self::Direct(map) => {
                map.write(body, id);
                body.extend_from_slice(b" >>");
            }
            Self::Named(map) => put!(body, "{} 0 R", id(map)),
        }
    }

    pub(super) fn bind<'a>(
        &'a self,
        tree: &'a StructureTree,
        reachable: &mut HashSet<&'a ObjectName>,
        owner: &str,
    ) -> Result<&'a RoleMap, String> {
        match self {
            Self::Direct(map) => Ok(map),
            Self::Named(name) => {
                let StructureObject::RoleMap(map) = tree.object(name)? else {
                    return Err(format!(
                        "{owner} reference {name} must be a role map dictionary"
                    ));
                };
                reachable.insert(name);
                Ok(map)
            }
        }
    }
}

pub(super) fn write_references<'a>(
    body: &mut Vec<u8>,
    names: impl IntoIterator<Item = &'a ObjectName>,
    id: impl Fn(&ObjectName) -> u32,
) {
    body.push(b'[');
    for name in names {
        put!(body, " {} 0 R", id(name));
    }
    body.extend_from_slice(b" ]");
}

pub(super) struct NamespaceRegistry<'a> {
    pub(super) registered: HashSet<&'a ObjectName>,
    pub(super) entries: BTreeMap<&'a ObjectName, BoundNamespace<'a>>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct NamespaceIdentity(usize);

impl NamespaceIdentity {
    pub(super) const DEFAULT: Self = Self(0);
}

pub(super) struct BoundNamespace<'a> {
    pub(super) identifier: &'a str,
    pub(super) identity: NamespaceIdentity,
    pub(super) role_map: Option<&'a RoleMap>,
}

impl<'a> NamespaceRegistry<'a> {
    pub(super) fn link(
        tree: &'a StructureTree,
        declarations: Option<&'a DirectOrNamed<Vec<ObjectName>>>,
        reachable: &mut HashSet<&'a ObjectName>,
    ) -> Result<Self, String> {
        let Some(declarations) = declarations else {
            return Ok(Self {
                registered: HashSet::new(),
                entries: BTreeMap::new(),
            });
        };
        let mut pending = match declarations {
            DirectOrNamed::Direct(names) => names.iter().rev().collect(),
            DirectOrNamed::Named(name) => {
                let NamedObject::Array(slots) = tree.named_object(name)? else {
                    return Err(format!("/Namespaces reference {name} must be an array"));
                };
                reachable.insert(name);
                slots.iter().enumerate().rev().map(|(index, slot)| {
                    slot.as_ref().ok_or_else(|| {
                        format!("pdfmark /Namespaces array {name} has an unfilled entry at index {index}")
                    })
                }).collect::<Result<Vec<_>, _>>()?
            }
        };

        let registered = pending.iter().copied().collect();
        let mut entries = BTreeMap::new();
        let mut identities = HashMap::from([(PDF17_NAMESPACE, NamespaceIdentity::DEFAULT)]);
        let mut mappings_left = MAX_NAMESPACE_ROLE_MAPPINGS;
        while let Some(name) = pending.pop() {
            let Entry::Vacant(slot) = entries.entry(name) else {
                continue;
            };
            let StructureObject::Namespace(namespace) = tree.object(name)? else {
                return Err(format!(
                    "/Namespaces or /RoleMapNS reference {name} must be a namespace dictionary"
                ));
            };
            let role_map = namespace
                .role_map
                .as_ref()
                .map(|map| map.bind(tree, reachable, "/RoleMapNS"))
                .transpose()?;
            if let Some(map) = role_map {
                mappings_left = mappings_left
                    .checked_sub(map.0.len())
                    .ok_or("pdfmark namespace role mappings exceed 65536 entries after binding")?;
                for target in map.0.values() {
                    if let RoleTarget::Qualified(_, namespace) = target {
                        pending.push(namespace);
                    }
                }
            }
            reachable.insert(name);
            let identifier = namespace.identifier.as_str();
            let next = NamespaceIdentity(identities.len());
            let identity = *identities.entry(identifier).or_insert(next);
            slot.insert(BoundNamespace {
                identifier,
                identity,
                role_map,
            });
        }
        Ok(Self {
            registered,
            entries,
        })
    }
}
