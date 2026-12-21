use crate::{
    Pdf,
    source::{PdfNumber, allocate_id},
};
use latech_core::{EncodedBody, ImportObjectKey, PdfPageImage};
use std::collections::{BTreeSet, HashMap, hash_map::Entry};
use std::io::Write;
use std::rc::Rc;

#[derive(Default)]
pub(super) struct FormImports {
    indices: HashMap<*const PdfPageImage, usize>,
    pages: Vec<Rc<PdfPageImage>>,
}

impl FormImports {
    pub(super) fn register(&mut self, page: &Rc<PdfPageImage>) {
        if let Entry::Vacant(entry) = self.indices.entry(Rc::as_ptr(page)) {
            entry.insert(self.pages.len());
            self.pages.push(Rc::clone(page));
        }
    }

    pub(super) fn allocate(self, next_id: &mut u32) -> Result<PdfForms, String> {
        let mut sources = HashMap::<ImportObjectKey, u32>::new();
        let mut forms = Vec::with_capacity(self.pages.len());
        for page in self.pages {
            let first_id = *next_id;
            let objects = page.objects();
            let mut destinations = Vec::with_capacity(objects.len());
            for object in objects {
                let id = match object.source_identity() {
                    Some(key) => match sources.entry(key) {
                        Entry::Occupied(entry) => *entry.get(),
                        Entry::Vacant(entry) => *entry.insert(allocate_id(next_id)?),
                    },
                    None => allocate_id(next_id)?,
                };
                destinations.push(id);
            }
            forms.push(NumberedForm {
                page,
                first_id,
                destinations,
            });
        }
        Ok(PdfForms {
            indices: self.indices,
            forms,
        })
    }
}

struct NumberedForm {
    page: Rc<PdfPageImage>,
    first_id: u32,
    destinations: Vec<u32>,
}

pub(super) struct PdfForms {
    indices: HashMap<*const PdfPageImage, usize>,
    forms: Vec<NumberedForm>,
}

impl PdfForms {
    pub(super) fn resource(&self, page: &Rc<PdfPageImage>) -> Result<ImageResource, String> {
        let index = self
            .indices
            .get(&Rc::as_ptr(page))
            .ok_or("source PDF Form was not registered")?;
        let form = &self.forms[*index];
        Ok(ImageResource {
            id: form.destinations[page.form_slot().index()],
            group: page
                .source_group_slot()
                .map(|slot| ImageGroup::Imported(form.destinations[slot.index()])),
        })
    }

    pub(super) fn write(&self, pdf: &mut Pdf, pdftex_compatibility: bool) -> Result<(), String> {
        let mut body = Vec::new();
        for form in &self.forms {
            if pdftex_compatibility {
                if !pdf.exact_version {
                    pdf.version = pdf.version.max(form.page.version());
                }
            } else {
                pdf.require_version(form.page.version(), "included PDF")?;
            }
            for object in form.page.objects() {
                let id = form.destinations[object.slot().index()];
                // Earlier Forms already emitted shared source objects.
                if id < form.first_id {
                    continue;
                }
                body.clear();
                match object.encode(&form.destinations, &mut body)? {
                    EncodedBody::Plain => {
                        pdf.object_at_level(id, &body, latech_core::PdfObjectCompression::Imported)
                    }
                    EncodedBody::Stream(bytes) => pdf.stream_with_entries(id, bytes, None, &body),
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub(super) struct ImageResource {
    pub(super) id: u32,
    pub(super) group: Option<ImageGroup>,
}

#[derive(Clone, Copy)]
pub(super) enum ImageGroup {
    RasterSoftMask,
    Imported(u32),
}

#[derive(Default)]
pub(super) struct PageImages {
    resources: BTreeSet<u32>,
    forms: BTreeSet<u32>,
    group: Option<ImageGroup>,
}

impl PageImages {
    pub(super) fn has_xobjects(&self) -> bool {
        !self.resources.is_empty() || !self.forms.is_empty()
    }

    pub(super) fn has_group(&self) -> bool {
        self.group.is_some()
    }

    pub(super) fn paint(
        &mut self,
        resource: ImageResource,
        [a, d, x, y]: [PdfNumber; 4],
        content: &mut Vec<u8>,
    ) {
        let id = resource.id;
        self.resources.insert(id);
        self.group = self.group.or(resource.group);
        put!(content, "q\n{a} 0 0 {d} {x} {y} cm\n/Im{id} Do\nQ\n");
    }

    pub(super) fn paint_form(
        &mut self,
        id: u32,
        x: PdfNumber,
        y: PdfNumber,
        content: &mut Vec<u8>,
    ) {
        self.forms.insert(id);
        put!(content, "q\n1 0 0 1 {x} {y} cm\n/Fm{id} Do\nQ\n");
    }

    pub(super) fn write_resources(&self, body: &mut Vec<u8>) {
        if !self.has_xobjects() {
            return;
        }
        body.extend_from_slice(b" /XObject <<");
        for id in &self.resources {
            put!(body, " /Im{id} {id} 0 R");
        }
        for id in &self.forms {
            put!(body, " /Fm{id} {id} 0 R");
        }
        body.extend_from_slice(b" >>");
    }

    pub(super) fn write_group(&self, body: &mut Vec<u8>) {
        match self.group {
            Some(ImageGroup::RasterSoftMask) => body.extend_from_slice(
                b" /Group << /Type /Group /S /Transparency /CS /DeviceRGB /I true >>",
            ),
            Some(ImageGroup::Imported(id)) => put!(body, " /Group {id} 0 R"),
            None => {}
        }
    }
}
