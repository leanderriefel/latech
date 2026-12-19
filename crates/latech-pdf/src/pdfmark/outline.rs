//! pdfTeX counts immediate children in preorder. PDF counts the descendants
//! visible when an item opens, including the sign of its initial open state.
use super::{
    ActionStep, Destination, LinkTarget, MarkWriter, Outline, OutlineStructureElement, Pdf,
    RemoteTarget, allocate_id, destination_label, numbers, string,
};
use latech_core::{PdfDestinationKey, PdfOutlineStructureElement, PdfOutlineTarget};
use std::collections::BTreeMap;
use std::io::Write;

impl MarkWriter {
    pub(crate) fn add_outlines(&mut self, entries: &[latech_core::PdfOutline]) {
        self.outlines.extend(entries.iter().map(|entry| {
            Outline {
                title: entry.title.to_vec(),
                target: match &entry.target {
                    PdfOutlineTarget::Named(name) => LinkTarget::GoTo(name.to_vec()),
                    PdfOutlineTarget::Numeric(number) => LinkTarget::GoToNumber(*number),
                    PdfOutlineTarget::Page(destination) => {
                        LinkTarget::GoToPage(destination.clone())
                    }
                    PdfOutlineTarget::GoToSourcePage { source, view } => {
                        LinkTarget::GoToSourcePage {
                            source: *source,
                            view: view.clone(),
                        }
                    }
                    PdfOutlineTarget::GoToDestinationObject(source) => {
                        LinkTarget::GoToDestinationObject(*source)
                    }
                    PdfOutlineTarget::Remote(remote) => {
                        LinkTarget::GoToRemote(RemoteTarget::from_core(remote))
                    }
                    PdfOutlineTarget::Uri(uri) => LinkTarget::Uri(uri.clone()),
                    PdfOutlineTarget::Launch(launch) => LinkTarget::Launch(launch.clone()),
                    PdfOutlineTarget::JavaScript(action) => LinkTarget::JavaScript(action.clone()),
                    PdfOutlineTarget::SetOcgState(action) => {
                        LinkTarget::SetOcgState(action.clone())
                    }
                    PdfOutlineTarget::ResetForm(action) => LinkTarget::ResetForm(action.clone()),
                    PdfOutlineTarget::SubmitForm(action) => LinkTarget::SubmitForm(action.clone()),
                    PdfOutlineTarget::Thread(action) => LinkTarget::Thread(action.clone()),
                    PdfOutlineTarget::Viewer(action) => LinkTarget::Viewer(*action),
                },
                structure: entry.structure.clone(),
                action_structure: entry.action_structure.clone(),
                named_action_structure: None,
                action_has_type: false,
                action_next: entry
                    .action_next
                    .iter()
                    .cloned()
                    .map(ActionStep::Core)
                    .collect(),
                count: entry.count,
                validate_count: false,
                color: entry.color,
                flags: entry.flags,
                structure_element: entry
                    .structure_element
                    .as_ref()
                    .map(|element| match element {
                        PdfOutlineStructureElement::Reference(source) => {
                            OutlineStructureElement::Reference(*source)
                        }
                        PdfOutlineStructureElement::Direct(entries) => {
                            OutlineStructureElement::Direct(entries.clone())
                        }
                    }),
            }
        }));
    }
}

#[derive(Default)]
struct Node {
    parent: usize,
    prev: Option<usize>,
    next: Option<usize>,
    first: Option<usize>,
    last: Option<usize>,
    remaining: u32,
    visible: i32,
}

fn hierarchy(entries: &[Outline]) -> Result<Vec<Node>, String> {
    let mut nodes = Vec::with_capacity(entries.len() + 1);
    nodes.push(Node::default());
    let mut parent = 0;
    for entry in entries {
        let index = nodes.len();
        let prev = nodes[parent].last;
        if let Some(prev) = prev {
            nodes[prev].next = Some(index);
        } else {
            nodes[parent].first = Some(index);
        }
        nodes[parent].last = Some(index);
        if parent != 0 {
            nodes[parent].remaining -= 1;
        }
        nodes.push(Node {
            parent,
            prev,
            remaining: entry.count.unsigned_abs(),
            ..Default::default()
        });
        if entry.count != 0 {
            parent = index;
        }
        while parent != 0 && nodes[parent].remaining == 0 {
            parent = nodes[parent].parent;
        }
    }
    if nodes
        .iter()
        .skip(1)
        .enumerate()
        .any(|(index, node)| entries[index].validate_count && node.remaining != 0)
    {
        return Err("pdfmark /OUT /Count expects more child bookmarks".into());
    }
    for i in (1..nodes.len()).rev() {
        if entries[i - 1].count < 0 {
            nodes[i].visible = -nodes[i].visible;
        }
        let parent = nodes[i].parent;
        nodes[parent].visible += 1 + nodes[i].visible.max(0);
    }
    Ok(nodes)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn write(
    pdf: &mut Pdf,
    next: &mut u32,
    entries: &[Outline],
    pages: &[(u32, u32)],
    destinations: &BTreeMap<Vec<u8>, Destination>,
    numeric_objects: &BTreeMap<u32, u32>,
    structure_destinations: &BTreeMap<PdfDestinationKey, u32>,
    named_targets: &BTreeMap<super::ObjectName, u32>,
    threads: &super::ThreadTable,
    objects: &crate::source_objects::NumberedObjects<'_>,
) -> Result<u32, String> {
    if entries
        .iter()
        .any(|entry| entry.structure_element.is_some())
    {
        pdf.require_version(crate::PdfVersion::V1_6, "PDF outline /SE")?;
    }
    let nodes = hierarchy(entries)?;
    let ids = (0..nodes.len())
        .map(|_| allocate_id(next))
        .collect::<Result<Vec<_>, _>>()?;
    let mut body = Vec::new();
    for (index, node) in nodes.iter().enumerate() {
        body.clear();
        if index == 0 {
            body.extend_from_slice(b"<< /Type /Outlines");
        } else {
            let entry = &entries[index - 1];
            put!(body, "<< /Parent {} 0 R /Title ", ids[node.parent]);
            string(&mut body, &entry.title);
            let structure_id = entry
                .structure
                .as_ref()
                .map(|key| {
                    structure_destinations.get(key).copied().ok_or_else(|| {
                        format!(
                            "undefined PDF structure destination {}",
                            destination_label(key)
                        )
                    })
                })
                .transpose()?;
            entry.target.write(
                &mut body,
                pages,
                destinations,
                numeric_objects,
                structure_id,
                entry.action_structure.as_ref(),
                entry.named_action_structure.as_ref(),
                entry.action_has_type,
                &entry.action_next,
                threads,
                objects,
                named_targets,
            )?;
            if let Some(flags) = entry.flags {
                put!(body, " /F {flags}");
            }
            if let Some(element) = &entry.structure_element {
                match element {
                    OutlineStructureElement::Reference(source) => {
                        let id = objects
                            .resolve_structure_element(*source)
                            .map_err(|error| {
                                format!("PDF outline /SE reference {source} 0 R: {error}")
                            })?;
                        put!(body, " /SE {id} 0 R");
                    }
                    OutlineStructureElement::Direct(entries) => {
                        let encoded = entries
                            .encode(|source| objects.resolve(source))
                            .map_err(|error| format!("PDF outline /SE dictionary: {error}"))?;
                        body.extend_from_slice(b" /SE <<");
                        body.extend_from_slice(&encoded);
                        body.extend_from_slice(b" >>");
                    }
                    OutlineStructureElement::Named(name) => {
                        let id = named_targets.get(name).ok_or_else(|| {
                            format!("undefined pdfmark outline /SE structure element {name}")
                        })?;
                        put!(body, " /SE {id} 0 R");
                    }
                }
            }
            if let Some(color) = entry.color {
                body.extend_from_slice(b" /C ");
                numbers(&mut body, color);
            }
        }
        if node.visible != 0 {
            put!(body, " /Count {}", node.visible);
        }
        for (key, link) in [
            ("First", node.first),
            ("Last", node.last),
            ("Prev", node.prev),
            ("Next", node.next),
        ] {
            if let Some(link) = link {
                put!(body, " /{key} {} 0 R", ids[link]);
            }
        }
        body.extend_from_slice(b" >>\n");
        pdf.object(ids[index], &body);
    }
    Ok(ids[0])
}
