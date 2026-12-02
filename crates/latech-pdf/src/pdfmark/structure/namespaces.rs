use super::{NamedObject, ObjectName, RoleMap, RoleTarget, StructureObject, StructureTree, string};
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

pub(crate) struct PdfTextString {
    bytes: Box<[u8]>,
    text: Box<str>,
}

impl PdfTextString {
    pub(crate) fn new(bytes: &[u8]) -> Result<Self, String> {
        let text = if let Some(utf8) = bytes.strip_prefix(b"\xEF\xBB\xBF") {
            std::str::from_utf8(utf8)
                .map_err(|_| "pdfmark namespace /NS contains invalid UTF-8")?
                .to_owned()
        } else if let Some(utf16) = bytes.strip_prefix(b"\xFE\xFF") {
            let (words, tail) = utf16.as_chunks::<2>();
            if !tail.is_empty() {
                return Err(
                    "pdfmark namespace /NS contains an incomplete UTF-16BE code unit".into(),
                );
            }
            char::decode_utf16(words.iter().copied().map(u16::from_be_bytes))
                .collect::<Result<String, _>>()
                .map_err(|_| "pdfmark namespace /NS contains invalid UTF-16BE")?
        } else {
            let mut text = String::with_capacity(bytes.len() * 3);
            for &byte in bytes {
                text.push(pdf_doc_char(byte).ok_or_else(|| {
                    format!(
                        "pdfmark namespace /NS contains undefined PDFDocEncoding byte {byte:#04X}"
                    )
                })?);
            }
            text
        };
        Ok(Self {
            bytes: bytes.into(),
            text: text.into_boxed_str(),
        })
    }
}

fn pdf_doc_char(byte: u8) -> Option<char> {
    // ISO 32000-2 Table D.3 defines the differences from Latin-1.
    const ACCENTS: [char; 8] = ['˘', 'ˇ', 'ˆ', '˙', '˝', '˛', '˚', '˜'];
    const SYMBOLS: [char; 31] = [
        '•', '†', '‡', '…', '—', '–', 'ƒ', '⁄', '‹', '›', '−', '‰', '„', '“', '”', '‘', '’', '‚',
        '™', 'ﬁ', 'ﬂ', 'Ł', 'Œ', 'Š', 'Ÿ', 'Ž', 'ı', 'ł', 'œ', 'š', 'ž',
    ];
    Some(match byte {
        0x18..=0x1F => ACCENTS[usize::from(byte - 0x18)],
        0x80..=0x9E => SYMBOLS[usize::from(byte - 0x80)],
        0xA0 => '€',
        0x00..=0x08 | 0x0B..=0x0C | 0x0E..=0x17 | 0x7F | 0x9F | 0xAD => return None,
        _ => char::from(byte),
    })
}

impl NamespaceDictionary {
    pub(super) fn write(&self, body: &mut Vec<u8>, id: impl Fn(&ObjectName) -> u32) {
        body.extend_from_slice(b"<<");
        if self.has_type {
            body.extend_from_slice(b" /Type /Namespace");
        }
        body.extend_from_slice(b" /NS ");
        string(body, &self.identifier.bytes);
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
            let identifier = namespace.identifier.text.as_ref();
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
