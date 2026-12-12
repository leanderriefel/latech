//! Catalog links are checked against emitted TeX objects before renumbering.
use super::{Body, Dictionary, PdfObject, SourceRef, Value};
use crate::pdf_catalog::{CatalogKey, PdfCatalog};
use std::collections::BTreeSet;

impl PdfCatalog {
    pub fn checked_links<'a>(
        &self,
        lookup: impl Fn(u32) -> Option<&'a PdfObject>,
    ) -> Result<&[(CatalogKey, u32)], String> {
        let has_root = self
            .linked
            .iter()
            .any(|&(key, _)| key == CatalogKey::StructTreeRoot);
        for &(key, id) in &self.linked {
            let check = || {
                let body = &lookup(id).ok_or("has no emitted source object")?.body;
                match (key, body) {
                    (CatalogKey::AssociatedFiles, Body::Plain(Value::Array(entries))) => {
                        associated_files(entries, &lookup)
                    }
                    (CatalogKey::AssociatedFiles, _) => Err("must reference an array"),
                    (CatalogKey::MarkInfo, Body::Plain(Value::Dict(info))) => {
                        mark_info(info, has_root)
                    }
                    (CatalogKey::MarkInfo, _) => Err("must reference a /Marked dictionary"),
                    (CatalogKey::StructTreeRoot, Body::Plain(Value::Dict(root))) => {
                        structure_root(root, id, &lookup)
                    }
                    (CatalogKey::StructTreeRoot, _) => {
                        Err("must reference a /StructTreeRoot dictionary")
                    }
                }
            };
            check().map_err(|detail| format!(r"\pdfcatalog: /{} {id} 0 R {detail}", key.name()))?;
        }
        Ok(&self.linked)
    }
}

fn mark_info(info: &Dictionary<SourceRef>, has_root: bool) -> Result<(), &'static str> {
    match info.entries() {
        [(name, Value::Bool(marked))] if name.as_ref() == b"Marked" => {
            if *marked && !has_root {
                return Err("requires /StructTreeRoot when /Marked is true");
            }
            Ok(())
        }
        _ => Err("requires a /Marked boolean"),
    }
}

fn structure_root<'a>(
    root: &'a Dictionary<SourceRef>,
    id: u32,
    lookup: &impl Fn(u32) -> Option<&'a PdfObject>,
) -> Result<(), &'static str> {
    if !root.is_name(b"Type", b"StructTreeRoot") {
        return Err("requires /Type /StructTreeRoot");
    }
    let resolve = |value: &'a Value| match value {
        Value::Ref(reference) => match &lookup(reference.number)?.body {
            Body::Plain(body) => Some(body),
            Body::Stream { .. } => None,
        },
        _ => Some(value),
    };
    let Some(tree @ Value::Ref(_)) = root.get(b"ParentTree") else {
        return Err("requires a /ParentTree reference");
    };
    check_index(tree, b"Nums", &resolve)?;
    if let Some(tree) = root.get(b"IDTree") {
        check_index(tree, b"Names", &resolve)?;
    }
    for key in [b"RoleMap".as_slice(), b"ClassMap"] {
        if let Some(value) = root.get(key)
            && !matches!(resolve(value), Some(Value::Dict(_)))
        {
            return Err("requires dictionaries for /RoleMap and /ClassMap");
        }
    }
    if let Some(namespaces) = root.get(b"Namespaces") {
        let Some(Value::Array(entries)) = resolve(namespaces) else {
            return Err("requires a /Namespaces array");
        };
        for entry in entries.iter() {
            let Some(Value::Dict(ns)) = resolve(entry) else {
                return Err("requires namespace dictionaries");
            };
            if !ns.is_name(b"Type", b"Namespace")
                || !matches!(ns.get(b"NS"), Some(Value::String(uri)) if !uri.is_empty())
                || ns
                    .get(b"RoleMapNS")
                    .is_some_and(|map| !matches!(resolve(map), Some(Value::Dict(_))))
            {
                return Err("requires a valid /Namespace dictionary");
            }
        }
    }
    let kids = match root.get(b"K") {
        Some(single @ Value::Ref(_)) => std::slice::from_ref(single),
        Some(Value::Array(children)) if !children.is_empty() => children.as_ref(),
        _ => return Err("requires /K structure element references"),
    };
    for kid in kids {
        let Value::Ref(child) = kid else {
            return Err("requires indirect /K children");
        };
        let Some(Body::Plain(Value::Dict(element))) = lookup(child.number).map(|p| &p.body) else {
            return Err("has a non-dictionary /K child");
        };
        if !element.is_name(b"Type", b"StructElem")
            || !matches!(element.get(b"S"), Some(Value::Name(_)))
            || !matches!(element.get(b"P"), Some(Value::Ref(parent)) if parent.number == id)
        {
            return Err("requires a /StructElem child with /S and a matching /P");
        }
    }
    Ok(())
}

fn check_index<'a>(
    root: &'a Value,
    field: &[u8],
    resolve: &impl Fn(&'a Value) -> Option<&'a Value>,
) -> Result<(), &'static str> {
    let element = |v: &'a Value| {
        matches!(v, Value::Ref(_))
            && matches!(resolve(v), Some(Value::Dict(d)) if d.is_name(b"Type", b"StructElem"))
    };
    let mut pending = vec![root];
    let mut seen = BTreeSet::new();
    let mut arrays = BTreeSet::new();
    while let Some(node) = pending.pop() {
        let Some(Value::Dict(dict)) = resolve(node) else {
            return Err("requires structure index dictionaries");
        };
        if let Some(Value::Array(children)) = dict.get(b"Kids") {
            if children.is_empty() || dict.get(field).is_some() {
                return Err("requires either /Kids or structure index entries");
            }
            for child in children.iter() {
                let Value::Ref(reference) = child else {
                    return Err("requires indirect structure index children");
                };
                if !seen.insert(reference.number) {
                    return Err("has a cyclic or repeated structure index child");
                }
                pending.push(child);
            }
            continue;
        }
        let Some(Value::Array(entries)) = dict.get(field) else {
            return Err("requires /ParentTree /Nums or /IDTree /Names entries");
        };
        if !entries.len().is_multiple_of(2) || dict.get(b"Kids").is_some() {
            return Err("requires paired structure index entries");
        }
        for pair in entries.chunks_exact(2) {
            let target = &pair[1];
            if field == b"Names" {
                if !matches!(pair[0], Value::String(_)) || !element(target) {
                    return Err("requires /IDTree names paired with structure elements");
                }
                continue;
            }
            if pair[0].integer().is_none_or(|key| key < 0) {
                return Err("requires nonnegative /ParentTree keys");
            }
            if let Some(Value::Array(slots)) = resolve(target) {
                if let Value::Ref(reference) = target
                    && !arrays.insert(reference.number)
                {
                    return Err("repeats a /ParentTree array");
                }
                if !slots
                    .iter()
                    .all(|slot| matches!(slot, Value::Null) || element(slot))
                {
                    return Err("requires /ParentTree slots to reference structure elements");
                }
            } else if !element(target) {
                return Err("requires /ParentTree arrays or structure element references");
            }
        }
    }
    Ok(())
}

fn associated_files<'a>(
    files: &[Value],
    lookup: &impl Fn(u32) -> Option<&'a PdfObject>,
) -> Result<(), &'static str> {
    if files.is_empty() {
        return Err("requires a nonempty array of file specifications");
    }
    let mut seen = BTreeSet::new();
    for file in files {
        let Value::Ref(reference) = file else {
            return Err("requires indirect file specifications");
        };
        if !seen.insert(reference.number) {
            return Err("repeats a file specification");
        }
        let Some(Body::Plain(Value::Dict(spec))) = lookup(reference.number).map(|p| &p.body) else {
            return Err("requires /Filespec dictionaries");
        };
        if !spec.is_name(b"Type", b"Filespec")
            || !spec.is_name(b"AFRelationship", b"Supplement")
            || spec.entries().len() != 5
        {
            return Err("requires a /Filespec with /AFRelationship /Supplement");
        }
        let (Some(Value::String(name)), Some(Value::String(unicode)), Some(Value::Dict(ef))) =
            (spec.get(b"F"), spec.get(b"UF"), spec.get(b"EF"))
        else {
            return Err("requires /Filespec names /F and /UF and a dictionary /EF");
        };
        if !matching_basename(name, unicode) {
            return Err("requires matching /Filespec basenames");
        }
        let (Some(Value::Ref(f)), Some(Value::Ref(uf))) = (ef.get(b"F"), ef.get(b"UF")) else {
            return Err("requires /EF /F and /UF references");
        };
        if f != uf || ef.entries().len() != 2 {
            return Err("requires /EF /F and /UF to reference the same stream");
        }
        let Some(Body::Stream { dictionary, .. }) = lookup(f.number).map(|p| &p.body) else {
            return Err("requires an embedded file stream");
        };
        if !dictionary.is_name(b"Type", b"EmbeddedFile")
            || !matches!(dictionary.get(b"Subtype"), Some(Value::Name(_)))
            || dictionary.get(b"F").is_some()
        {
            return Err("requires /Type /EmbeddedFile with /Subtype and no external file");
        }
    }
    Ok(())
}

fn matching_basename(name: &[u8], unicode: &[u8]) -> bool {
    let Ok(name) = std::str::from_utf8(name) else {
        return false;
    };
    if matches!(name, "" | "." | "..")
        || name.contains(['/', '\\', ':'])
        || name.chars().any(char::is_control)
    {
        return false;
    }
    if let Some(be) = unicode.strip_prefix(&[0xfe, 0xff]) {
        return name
            .encode_utf16()
            .flat_map(u16::to_be_bytes)
            .eq(be.iter().copied());
    }
    unicode == name.as_bytes()
}
