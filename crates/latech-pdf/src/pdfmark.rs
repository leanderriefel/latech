//! Native PDF data shared by the bounded pdfmark operator and the source writer.

use crate::Pdf;
use crate::source::allocate_id;
use std::{collections::BTreeMap, io::Write};

#[derive(Default)]
#[doc(hidden)]
pub struct SourcePdfMarks(pub(super) Vec<PdfMark>);

pub(super) enum PdfMark {
    Link(Link),
    Destination(Vec<u8>, Destination),
    Outline(Outline),
    Info(BTreeMap<&'static str, Vec<u8>>),
    DocumentView(DocumentView),
}

pub(super) struct Link {
    pub rect: [f64; 4],
    pub border: Option<[f64; 3]>,
    pub color: Option<[f64; 3]>,
    pub highlight: Option<&'static str>,
    pub target: LinkTarget,
}

pub(super) enum LinkTarget {
    Named(Vec<u8>),
    Uri(Vec<u8>),
}

pub(super) struct Destination {
    pub page_index: usize,
    pub view: View,
}

pub(super) enum View {
    Fit,
    Xyz([Option<f64>; 3]),
}

pub(super) struct Outline {
    pub title: Vec<u8>,
    pub target: Vec<u8>,
}

#[derive(Default)]
pub(super) struct DocumentView {
    pub mode: Option<&'static str>,
    pub destination: Option<Destination>,
}

#[derive(Default)]
pub(super) struct MarkWriter {
    links: Vec<(u32, Link)>,
    destinations: BTreeMap<Vec<u8>, Destination>,
    outlines: Vec<Outline>,
    info: BTreeMap<&'static str, Vec<u8>>,
    view: DocumentView,
}

impl MarkWriter {
    pub(super) fn collect(
        &mut self,
        marks: SourcePdfMarks,
        next: &mut u32,
        page_body: Option<&mut Vec<u8>>,
    ) -> Result<(), String> {
        let first = self.links.len();
        for mark in marks.0 {
            match mark {
                PdfMark::Link(link) => self.links.push((allocate_id(next)?, link)),
                PdfMark::Destination(name, destination) => {
                    if self.destinations.len() >= 4095 {
                        return Err("PDF /Dests exceeds the 4095-name limit".into());
                    }
                    if self.destinations.insert(name, destination).is_some() {
                        return Err("duplicate pdfmark /DEST name".into());
                    }
                }
                PdfMark::Outline(outline) => self.outlines.push(outline),
                PdfMark::Info(info) => self.info.extend(info),
                PdfMark::DocumentView(view) => {
                    if view.mode.is_some() {
                        self.view.mode = view.mode;
                    }
                    if view.destination.is_some() {
                        self.view.destination = view.destination;
                    }
                }
            }
        }

        let links = &self.links[first..];
        if !links.is_empty() {
            if links.len() > 8191 {
                return Err("PDF /Annots exceeds the 8191-link page limit".into());
            }
            let body = page_body.ok_or("PDF link emitted outside a native page")?;
            body.extend_from_slice(b" /Annots [");
            for (id, _) in links {
                put!(body, " {id} 0 R");
            }
            body.extend_from_slice(b" ]");
        }
        Ok(())
    }

    pub(super) fn finish(
        self,
        mut pdf: Pdf,
        pages: &[(u32, u32)],
        next: &mut u32,
    ) -> Result<Vec<u8>, String> {
        let mut body = Vec::new();
        for (id, link) in self.links {
            body.clear();
            body.extend_from_slice(b"<< /Type /Annot /Subtype /Link /Rect ");
            numbers(&mut body, link.rect);
            if let Some(border) = link.border {
                body.extend_from_slice(b" /Border ");
                numbers(&mut body, border);
            }
            if let Some(color) = link.color {
                body.extend_from_slice(b" /C ");
                numbers(&mut body, color);
            }
            if let Some(highlight) = link.highlight {
                put!(body, " /H /{highlight}");
            }
            match link.target {
                LinkTarget::Named(name) => {
                    body.extend_from_slice(b" /Dest ");
                    string(&mut body, &name);
                }
                LinkTarget::Uri(uri) => {
                    body.extend_from_slice(b" /A << /S /URI /URI ");
                    string(&mut body, &uri);
                    body.extend_from_slice(b" >>");
                }
            }
            body.extend_from_slice(b" >>\n");
            pdf.object(id, &body);
        }

        let mut catalog = Vec::new();
        if !self.destinations.is_empty() {
            let id = allocate_id(next)?;
            body.clear();
            body.extend_from_slice(b"<< /Names [");
            for (name, destination) in self.destinations {
                body.push(b' ');
                string(&mut body, &name);
                body.push(b' ');
                destination.write(&mut body, pages)?;
            }
            body.extend_from_slice(b" ] >>\n");
            pdf.object(id, &body);
            put!(catalog, " /Names << /Dests {id} 0 R >>");
        }

        if !self.outlines.is_empty() {
            let root = allocate_id(next)?;
            let first = *next;
            let count = self.outlines.len() as u32;
            let last = first
                .checked_add(count - 1)
                .ok_or("source PDF outline numbering overflow")?;
            body.clear();
            put!(
                body,
                "<< /Type /Outlines /Count {count} /First {first} 0 R /Last {last} 0 R >>\n"
            );
            pdf.object(root, &body);
            for outline in self.outlines {
                let id = allocate_id(next)?;
                body.clear();
                put!(body, "<< /Parent {root} 0 R /Title ");
                string(&mut body, &outline.title);
                body.extend_from_slice(b" /Dest ");
                string(&mut body, &outline.target);
                if id > first {
                    put!(body, " /Prev {} 0 R", id - 1);
                }
                if id < last {
                    put!(body, " /Next {} 0 R", id + 1);
                }
                body.extend_from_slice(b" >>\n");
                pdf.object(id, &body);
            }
            put!(catalog, " /Outlines {root} 0 R");
        }
        if let Some(mode) = self.view.mode {
            put!(catalog, " /PageMode /{mode}");
        }
        if let Some(destination) = self.view.destination {
            catalog.extend_from_slice(b" /OpenAction ");
            destination.write(&mut catalog, pages)?;
        }

        let info_id = if self.info.is_empty() {
            None
        } else {
            let id = allocate_id(next)?;
            body.clear();
            body.extend_from_slice(b"<<");
            for (key, value) in self.info {
                put!(body, " /{key} ");
                string(&mut body, &value);
            }
            body.extend_from_slice(b" >>\n");
            pdf.object(id, &body);
            Some(id)
        };
        pdf.extend_catalog(&catalog);
        pdf.finish_with_info(info_id)
    }
}

impl Destination {
    fn write(&self, out: &mut Vec<u8>, pages: &[(u32, u32)]) -> Result<(), String> {
        let &(page_id, _) = pages
            .get(self.page_index)
            .ok_or_else(|| format!("pdfmark references missing page {}", self.page_index + 1))?;
        put!(out, "[{page_id} 0 R");
        match self.view {
            View::Fit => out.extend_from_slice(b" /Fit"),
            View::Xyz(components) => {
                out.extend_from_slice(b" /XYZ");
                for v in components {
                    if let Some(v) = v {
                        put!(out, " {v:.10}");
                    } else {
                        out.extend_from_slice(b" null");
                    }
                }
            }
        }
        out.push(b']');
        Ok(())
    }
}

fn numbers<const N: usize>(out: &mut Vec<u8>, values: [f64; N]) {
    out.push(b'[');
    for value in values {
        put!(out, " {value:.10}");
    }
    out.extend_from_slice(b" ]");
}

fn string(out: &mut Vec<u8>, bytes: &[u8]) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    out.push(b'<');
    for &byte in bytes {
        out.extend_from_slice(&[HEX[(byte >> 4) as usize], HEX[(byte & 15) as usize]]);
    }
    out.push(b'>');
}
