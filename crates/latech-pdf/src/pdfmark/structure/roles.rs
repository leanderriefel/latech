use super::ObjectName;
use super::namespaces::{
    MATHML_NAMESPACE, NamespaceIdentity, NamespaceRegistry, PDF17_NAMESPACE, PDF20_NAMESPACE,
};
use crate::pdf_name;
use std::{
    borrow::Borrow,
    collections::{BTreeMap, HashMap, HashSet},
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

    fn is_pdf17(&self) -> bool {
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

    fn is_pdf20(&self) -> bool {
        match self.as_str() {
            "Art" | "BibEntry" | "BlockQuote" | "Code" | "Index" | "Note" | "Private" | "Quote"
            | "Reference" | "TOC" | "TOCI" => false,
            "Artifact" | "Aside" | "DocumentFragment" | "Em" | "FENote" | "Strong" | "Sub"
            | "Title" => true,
            role => {
                self.is_pdf17()
                    || matches!(
                        role.as_bytes(),
                        [b'H', b'1'..=b'9', digits @ ..] if digits.iter().all(u8::is_ascii_digit)
                    )
            }
        }
    }
}

impl Borrow<str> for StructureRole {
    fn borrow(&self) -> &str {
        self.as_str()
    }
}

pub(crate) struct ElementRole {
    pub name: StructureRole,
    pub namespace: Option<ObjectName>,
}

pub(crate) enum RoleTarget {
    Name(StructureRole),
    Qualified(StructureRole, ObjectName),
}

pub(crate) struct RoleMap(pub(super) BTreeMap<StructureRole, RoleTarget>);

impl RoleMap {
    pub(crate) fn new(mappings: BTreeMap<StructureRole, RoleTarget>) -> Self {
        Self(mappings)
    }

    pub(super) fn write(&self, body: &mut Vec<u8>, id: impl Fn(&ObjectName) -> u32) {
        body.extend_from_slice(b"<<");
        for (role, target) in &self.0 {
            put!(body, " /{}", pdf_name(role.as_str()));
            match target {
                RoleTarget::Name(role) => put!(body, " /{}", pdf_name(role.as_str())),
                RoleTarget::Qualified(role, namespace) => {
                    put!(
                        body,
                        " [/{} {} 0 R]",
                        pdf_name(role.as_str()),
                        id(namespace)
                    );
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum RoleDomain<'a> {
    Unspecified,
    DefaultStandard,
    Namespace(&'a ObjectName),
}

impl RoleDomain<'_> {
    fn map_key(self) -> &'static str {
        match self {
            Self::Unspecified => "/RoleMap",
            _ => "/RoleMapNS",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct RoleKey<'a> {
    domain: RoleDomain<'a>,
    role: &'a StructureRole,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum StandardNamespace {
    Pdf17,
    Pdf20,
}

#[derive(Clone, Copy)]
pub(super) struct ResolvedRole<'a> {
    pub(super) namespace: StandardNamespace,
    pub(super) role: &'a StructureRole,
}

pub(super) struct RoleResolver<'a> {
    namespaces: NamespaceRegistry<'a>,
    resolved: HashMap<RoleKey<'a>, ResolvedRole<'a>>,
}

enum Visit<'a> {
    Enter(RoleKey<'a>),
    Leave(NamespaceIdentity),
}

impl<'a> RoleResolver<'a> {
    pub(super) fn link(
        legacy: Option<&'a RoleMap>,
        namespaces: NamespaceRegistry<'a>,
    ) -> Result<Self, String> {
        let mut resolver = Self {
            namespaces,
            resolved: HashMap::new(),
        };
        let mut targets = Vec::new();
        let mut mapped = HashSet::new();
        let mut predecessors = HashMap::<_, Vec<_>>::new();
        let maps = legacy
            .into_iter()
            .map(|map| (RoleDomain::Unspecified, map))
            .chain(
                resolver
                    .namespaces
                    .entries
                    .iter()
                    .filter_map(|(&name, entry)| {
                        entry.role_map.map(|map| (RoleDomain::Namespace(name), map))
                    }),
            );
        for (domain, map) in maps {
            for (role, target) in &map.0 {
                let source = RoleKey { domain, role };
                let (domain, role) = match (domain, target) {
                    (RoleDomain::Unspecified, RoleTarget::Name(role)) => (domain, role),
                    (RoleDomain::Unspecified, RoleTarget::Qualified(..)) => {
                        return Err("pdfmark /RoleMap values must be literal names".into());
                    }
                    (_, RoleTarget::Name(role)) => (RoleDomain::DefaultStandard, role),
                    (_, RoleTarget::Qualified(role, ns)) => (RoleDomain::Namespace(ns), role),
                };
                let target = RoleKey { domain, role };
                if let Some(identity) = resolver.identity(source.domain)
                    && resolver.identity(target.domain) == Some(identity)
                {
                    return Err(format!(
                        "pdfmark /RoleMapNS /{} maps within its namespace",
                        source.role.as_str()
                    ));
                }
                targets.push((source, target));
                mapped.insert(source);
                predecessors.entry(target).or_default().push(source);
            }
        }

        // Each mapped role has one outgoing edge. Walk backwards from the
        // terminals so every chain is checked once, including shared tails.
        let mut pending = Vec::new();
        let mut active_namespaces = HashSet::new();
        for &(source, target) in &targets {
            if mapped.contains(&target) || resolver.resolved.contains_key(&target) {
                continue;
            }
            let terminal = resolver.terminal(target).map_err(|detail| {
                format!(
                    "pdfmark {} /{} ends at {detail}",
                    source.domain.map_key(),
                    source.role.as_str()
                )
            })?;
            pending.push(Visit::Enter(target));
            while let Some(visit) = pending.pop() {
                let key = match visit {
                    Visit::Enter(key) => key,
                    Visit::Leave(identity) => {
                        active_namespaces.remove(&identity);
                        continue;
                    }
                };
                if let Some(identity) = resolver.identity(key.domain) {
                    if !active_namespaces.insert(identity) {
                        return Err(format!(
                            "unsupported pdfmark /RoleMapNS chain revisits the namespace of /{}",
                            key.role.as_str()
                        ));
                    }
                    pending.push(Visit::Leave(identity));
                }
                resolver.resolved.insert(key, terminal);
                if let Some(roles) = predecessors.get(&key) {
                    pending.extend(roles.iter().rev().copied().map(Visit::Enter));
                }
            }
        }
        if let Some((source, _)) = targets
            .iter()
            .find(|(source, _)| !resolver.resolved.contains_key(source))
        {
            return Err(format!(
                "cycle in pdfmark {} at /{}",
                source.domain.map_key(),
                source.role.as_str()
            ));
        }
        Ok(resolver)
    }

    pub(super) fn resolve(&self, role: &'a ElementRole) -> Result<ResolvedRole<'a>, String> {
        let domain = match &role.namespace {
            None => RoleDomain::Unspecified,
            Some(name) if self.namespaces.registered.contains(name) => RoleDomain::Namespace(name),
            Some(name) => {
                return Err(format!(
                    "/NS {name} is missing from /StructTreeRoot /Namespaces"
                ));
            }
        };
        let key = RoleKey {
            domain,
            role: &role.name,
        };
        if let Some(role) = self.resolved.get(&key) {
            return Ok(*role);
        }
        self.terminal(key).map_err(|detail| {
            if domain == RoleDomain::Unspecified {
                format!(
                    "unsupported pdfmark /StructElem role /{} without a standard /RoleMap target",
                    key.role.as_str()
                )
            } else {
                format!("pdfmark /StructElem has {detail}")
            }
        })
    }

    fn identity(&self, domain: RoleDomain<'a>) -> Option<NamespaceIdentity> {
        match domain {
            RoleDomain::Unspecified => None,
            RoleDomain::DefaultStandard => Some(NamespaceIdentity::DEFAULT),
            RoleDomain::Namespace(name) => Some(self.namespaces.entries[name].identity),
        }
    }

    fn terminal(&self, key: RoleKey<'a>) -> Result<ResolvedRole<'a>, String> {
        let identifier = match key.domain {
            RoleDomain::Namespace(name) => self.namespaces.entries[name].identifier,
            _ => PDF17_NAMESPACE,
        };
        let namespace = match identifier {
            PDF17_NAMESPACE if key.role.is_pdf17() => StandardNamespace::Pdf17,
            PDF20_NAMESPACE if key.role.is_pdf20() => StandardNamespace::Pdf20,
            MATHML_NAMESPACE => {
                return Err(format!(
                    "unsupported MathML structure role /{}",
                    key.role.as_str()
                ));
            }
            _ => {
                return Err(format!(
                    "nonstandard role /{} in namespace {identifier:?}",
                    key.role.as_str()
                ));
            }
        };
        Ok(ResolvedRole {
            namespace,
            role: key.role,
        })
    }
}
