use super::{ArticleInfoValue, numbers, string};
use crate::Pdf;
use crate::source::allocate_id;
use crate::source_objects::NumberedObjects;
use latech_core::pdf_objects::PdfEntries;
use latech_core::{PdfThreadAction, PdfThreadDestination, PdfThreadKey};
use std::collections::BTreeMap;
use std::io::Write;
use std::rc::Rc;

#[derive(Clone, Copy)]
pub(super) enum ThreadSlot {
    Thread(usize),
    Bead(usize, usize),
    Rect(usize, usize),
}

struct ThreadBead {
    id: u32,
    rect_id: Option<u32>,
    page_index: usize,
    rect: [f64; 4],
}

struct ThreadEntry {
    id: u32,
    key: PdfThreadKey,
    attributes: Option<PdfEntries>,
    article_info: BTreeMap<String, ArticleInfoValue>,
    beads: Vec<ThreadBead>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum ThreadOrder {
    #[default]
    Unset,
    Native,
    Article,
}

#[derive(Default)]
pub(super) struct ThreadTable {
    entries: Vec<ThreadEntry>,
    indices: BTreeMap<PdfThreadKey, usize>,
    order: ThreadOrder,
}

fn write_article_title(body: &mut Vec<u8>, key: &PdfThreadKey) {
    body.extend_from_slice(b" /Title ");
    match key {
        PdfThreadKey::Named(name) => string(body, name),
        PdfThreadKey::Numeric(number) => string(body, number.to_string().as_bytes()),
    }
}

impl ThreadTable {
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn require_order(&mut self, article: bool) -> Result<(), String> {
        match (self.order, article) {
            (ThreadOrder::Unset, true) => self.order = ThreadOrder::Article,
            (ThreadOrder::Unset, false) => self.order = ThreadOrder::Native,
            (ThreadOrder::Article, true) | (ThreadOrder::Native, false) => {}
            (ThreadOrder::Article, false) | (ThreadOrder::Native, true) => {
                return Err("cannot mix pdfTeX threads and pdfmark articles".into());
            }
        }
        Ok(())
    }

    pub fn reserve_key(&mut self, key: PdfThreadKey, next: &mut u32) -> Result<(), String> {
        self.require_order(false)?;
        if self.indices.contains_key(&key) {
            return Ok(());
        }
        let id = allocate_id(next)?;
        let index = self.entries.len();
        self.indices.insert(key.clone(), index);
        self.entries.push(ThreadEntry {
            id,
            key,
            attributes: None,
            article_info: BTreeMap::new(),
            beads: Vec::new(),
        });
        Ok(())
    }

    pub fn add_bead(
        &mut self,
        key: PdfThreadKey,
        attributes: Option<PdfEntries>,
        page_index: usize,
        rect: [f64; 4],
        next: &mut u32,
    ) -> Result<u32, String> {
        self.reserve_key(key.clone(), next)?;
        let index = self.indices[&key];
        let entry = &mut self.entries[index];
        if attributes.is_some() {
            entry.attributes = attributes;
        }
        let id = allocate_id(next)?;
        let rect_id = allocate_id(next)?;
        entry.beads.push(ThreadBead {
            id,
            rect_id: Some(rect_id),
            page_index,
            rect,
        });
        Ok(id)
    }

    pub fn add_article_bead(
        &mut self,
        key: PdfThreadKey,
        metadata: Option<BTreeMap<String, ArticleInfoValue>>,
        page_index: usize,
        rect: [f64; 4],
        next: &mut u32,
    ) -> Result<u32, String> {
        self.require_order(true)?;
        let existing = self.indices.get(&key).copied();
        if let Some(index) = existing {
            if let Some(metadata) = metadata {
                self.entries[index].article_info.extend(metadata);
            }
            let id = allocate_id(next)?;
            let rect_id = allocate_id(next)?;
            self.entries[index].beads.push(ThreadBead {
                id,
                rect_id: Some(rect_id),
                page_index,
                rect,
            });
            return Ok(id);
        }
        let id = allocate_id(next)?;
        let bead_id = allocate_id(next)?;
        let rect_id = allocate_id(next)?;
        let index = self.entries.len();
        self.indices.insert(key.clone(), index);
        self.entries.push(ThreadEntry {
            id,
            key,
            attributes: None,
            article_info: metadata.unwrap_or_default(),
            beads: vec![ThreadBead {
                id: bead_id,
                rect_id: Some(rect_id),
                page_index,
                rect,
            }],
        });
        Ok(bead_id)
    }

    pub fn article_id_at(&self, index: u32) -> Option<u32> {
        if self.order != ThreadOrder::Article {
            return None;
        }
        self.entries.get(index as usize).map(|entry| entry.id)
    }

    pub fn article_bead_count_at(&self, index: u32) -> Option<usize> {
        if self.order != ThreadOrder::Article {
            return None;
        }
        self.entries
            .get(index as usize)
            .map(|entry| entry.beads.len())
    }

    pub fn article_bead_count_by_title(&self, title: &[u8]) -> Option<usize> {
        if self.order != ThreadOrder::Article {
            return None;
        }
        self.indices
            .get(&PdfThreadKey::Named(Rc::from(title)))
            .and_then(|&index| self.entries.get(index))
            .map(|entry| entry.beads.len())
    }

    pub fn ensure_action(
        &mut self,
        action: &PdfThreadAction,
        first_page_rect: Option<[f64; 4]>,
        next: &mut u32,
    ) -> Result<(), String> {
        if action.file.is_some() {
            return Ok(());
        }
        let key = match &action.destination {
            PdfThreadDestination::Named(name) => PdfThreadKey::Named(name.clone()),
            PdfThreadDestination::Numeric(number) => PdfThreadKey::Numeric(*number),
            PdfThreadDestination::Object(_) => return Ok(()),
        };
        if self.indices.contains_key(&key) {
            return Ok(());
        }
        self.require_order(false)?;
        let rect = first_page_rect.ok_or("PDF thread action requires a shipped page")?;
        let id = allocate_id(next)?;
        let bead_id = allocate_id(next)?;
        let index = self.entries.len();
        self.indices.insert(key.clone(), index);
        self.entries.push(ThreadEntry {
            id,
            key,
            attributes: None,
            article_info: BTreeMap::new(),
            beads: vec![ThreadBead {
                id: bead_id,
                rect_id: None,
                page_index: 0,
                rect,
            }],
        });
        Ok(())
    }

    pub fn id_for(&self, key: &PdfThreadKey) -> Option<u32> {
        self.indices
            .get(key)
            .and_then(|&index| self.entries.get(index))
            .map(|entry| entry.id)
    }

    pub fn slots(&self) -> Vec<(u32, ThreadSlot)> {
        let mut slots = Vec::new();
        for (thread_index, entry) in self.entries.iter().enumerate() {
            slots.push((entry.id, ThreadSlot::Thread(thread_index)));
            for (bead_index, bead) in entry.beads.iter().enumerate() {
                slots.push((bead.id, ThreadSlot::Bead(thread_index, bead_index)));
                if let Some(rect_id) = bead.rect_id {
                    slots.push((rect_id, ThreadSlot::Rect(thread_index, bead_index)));
                }
            }
        }
        slots
    }

    pub fn write_slot(
        &self,
        slot: ThreadSlot,
        pdf: &mut Pdf,
        pages: &[(u32, u32)],
        objects: &NumberedObjects<'_>,
    ) -> Result<(), String> {
        let mut body = Vec::new();
        match slot {
            ThreadSlot::Thread(index) => {
                let entry = &self.entries[index];
                body.extend_from_slice(b"<<");
                if let Some(attributes) = &entry.attributes {
                    let encoded = attributes
                        .encode(|source| objects.resolve(source))
                        .map_err(|error| format!(r"\pdfthread attr: {error}"))?;
                    body.extend_from_slice(&encoded);
                } else {
                    body.extend_from_slice(b" /I <<");
                    let mut title_written = false;
                    for (key, value) in &entry.article_info {
                        if !title_written && key.as_str() > "Title" {
                            write_article_title(&mut body, &entry.key);
                            title_written = true;
                        }
                        body.push(b' ');
                        body.push(b'/');
                        body.extend_from_slice(key.as_bytes());
                        body.push(b' ');
                        match value {
                            ArticleInfoValue::Text(bytes) => string(&mut body, bytes),
                            ArticleInfoValue::Name(name) => {
                                body.push(b'/');
                                body.extend_from_slice(name.as_bytes());
                            }
                        }
                    }
                    if !title_written {
                        write_article_title(&mut body, &entry.key);
                    }
                    body.extend_from_slice(b" >>");
                }
                let first = entry
                    .beads
                    .first()
                    .ok_or("PDF article thread has no beads")?;
                put!(body, " /F {} 0 R >>\n", first.id);
                pdf.object(entry.id, &body);
            }
            ThreadSlot::Bead(thread_index, bead_index) => {
                let entry = &self.entries[thread_index];
                let bead = entry
                    .beads
                    .get(bead_index)
                    .ok_or("PDF article thread bead is missing")?;
                let count = entry.beads.len();
                let previous = entry.beads[(bead_index + count - 1) % count].id;
                let following = entry.beads[(bead_index + 1) % count].id;
                let &(page_id, _) = pages.get(bead.page_index).ok_or_else(|| {
                    format!(
                        "PDF article thread bead references missing page {}",
                        bead.page_index + 1
                    )
                })?;
                body.extend_from_slice(b"<<");
                if bead_index == 0 {
                    put!(body, " /T {} 0 R", entry.id);
                }
                put!(
                    body,
                    " /V {previous} 0 R /N {following} 0 R /P {page_id} 0 R /R "
                );
                if let Some(rect_id) = bead.rect_id {
                    put!(body, "{rect_id} 0 R");
                } else {
                    numbers(&mut body, bead.rect);
                }
                body.extend_from_slice(b" >>\n");
                pdf.object(bead.id, &body);
            }
            ThreadSlot::Rect(thread_index, bead_index) => {
                let bead = &self.entries[thread_index].beads[bead_index];
                let rect_id = bead.rect_id.expect("rect slot holds a rect id");
                numbers(&mut body, bead.rect);
                body.push(b'\n');
                pdf.object(rect_id, &body);
            }
        }
        Ok(())
    }

    pub fn write_array(&self, id: u32, pdf: &mut Pdf) {
        let mut body = b"[".to_vec();
        if self.order == ThreadOrder::Article {
            for entry in &self.entries {
                put!(body, " {} 0 R", entry.id);
            }
        } else {
            for entry in self.entries.iter().rev() {
                put!(body, " {} 0 R", entry.id);
            }
        }
        body.extend_from_slice(b" ]\n");
        pdf.object(id, &body);
    }
}
