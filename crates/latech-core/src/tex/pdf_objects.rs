use super::boxes::BoxNode;
use super::images::{MAX_REGISTRATIONS, Registration};
use super::token_lists::MAX_WHATSIT_TOKENS;
use super::{MAX_TOKEN_BUDGET, PdfStreamCompression, TexEngine, TexToken};
use crate::pdf_objects::{PdfEntries, PdfObject};
use crate::{CompileError, Origin};
use std::collections::BTreeMap;
use std::rc::Rc;

#[derive(Clone)]
pub(super) enum Object {
    Reserved,
    Pending(ObjectBody),
    Shipped,
}

#[derive(Clone)]
pub(super) struct ObjectBody {
    pub(super) tokens: Vec<TexToken>,
    pub(super) stream: Option<Vec<TexToken>>,
    pub(super) file: bool,
    parent: usize,
    origin: Origin,
}

/// One emitted object. Its TeX number is independent of the writer's PDF allocation.
#[derive(Clone, Debug)]
pub struct ShippedPdfObject {
    pub id: u32,
    pub origin: Origin,
    pub body: PdfObject,
    pub compression: PdfStreamCompression,
}

impl TexEngine<'_> {
    pub fn take_pdf_objects(&mut self) -> Vec<ShippedPdfObject> {
        std::mem::take(&mut self.images.shipped_objects)
    }

    pub fn take_pdf_font_attributes(&mut self) -> BTreeMap<u16, PdfEntries> {
        std::mem::take(&mut self.images.font_attributes)
    }

    pub(super) fn execute_pdf_font_attr(&mut self, origin: Origin) -> Result<(), CompileError> {
        let font = self.read_pdf_font_identity("pdffontattr", origin)?;
        let bytes = self.pdf_text(origin, r"\pdffontattr")?;
        let entries =
            PdfEntries::parse_with_budget(&bytes, &mut self.pdf_input_budget, Some(origin))
                .map_err(|detail| {
                    self.source_map
                        .error(origin, format!(r"\pdffontattr: {detail}"))
                })?;
        if entries.keys().next().is_none() {
            self.images.font_attributes.remove(&font);
        } else {
            self.retain_special_trace(origin, origin)?;
            self.images.font_attributes.insert(font, entries);
        }
        Ok(())
    }

    fn pdf_object(&self, id: u32) -> Option<&Object> {
        match &self.images.registered[self.images.registration_index(id)?].1 {
            Registration::Object(object) => Some(object),
            Registration::Graphic(_) => None,
        }
    }

    pub(super) fn pdf_object_tokens(&self, id: u32) -> Option<&ObjectBody> {
        match self.pdf_object(id)? {
            Object::Pending(body) => Some(body),
            Object::Reserved | Object::Shipped => None,
        }
    }

    fn reserve_pdf_object(&mut self, origin: Origin) -> Result<u32, CompileError> {
        let id = self.images.next_id();
        let entries = &mut self.images.registered;
        if entries.len() >= MAX_REGISTRATIONS {
            return Err(self
                .source_map
                .error(origin, "PDF object registration limit exceeded"));
        }
        entries.try_reserve(1).map_err(|_| {
            self.source_map
                .error(origin, "could not allocate PDF object registration")
        })?;
        entries.push((id, Registration::Object(Object::Reserved)));
        Ok(id)
    }

    pub(super) fn register_pdf_object(
        &mut self,
        origin: Origin,
        immediate: bool,
    ) -> Result<(), CompileError> {
        self.check_pdf_output("pdfobj", origin)?;
        if self.measurement_keyword("reserveobjnum", origin)? {
            if immediate {
                return Err(self.source_map.error(
                    origin,
                    r"\pdfobj reserveobjnum cannot be used with \immediate",
                ));
            }
            // Expand one optional space while \pdflastobj still names the previous object.
            self.consume_optional_space()?;
            self.images.last_object = self.reserve_pdf_object(origin)?;
            return Ok(());
        }
        let id = if self.measurement_keyword("useobjnum", origin)? {
            let number = self.read_integer(origin)?;
            if let Ok(id) = u32::try_from(number)
                && matches!(self.pdf_object(id), Some(Object::Reserved))
            {
                id
            } else {
                self.queue_execution_warning(
                    origin,
                    format!(r"\pdfobj: invalid object number being ignored ({number})"),
                )?;
                self.reserve_pdf_object(origin)?
            }
        } else {
            self.reserve_pdf_object(origin)?
        };
        let parent = self.physical_source_index();
        let stream = if self.measurement_keyword("stream", origin)? {
            Some(if self.measurement_keyword("attr", origin)? {
                self.scan_pdf_object_tokens(origin, r"\pdfobj stream attr")?
            } else {
                Vec::new()
            })
        } else {
            None
        };
        let file = self.measurement_keyword("file", origin)?;
        let tokens = self.scan_pdf_object_tokens(origin, r"\pdfobj")?;
        let body = ObjectBody {
            tokens,
            stream,
            file,
            parent,
            origin,
        };
        let index = self
            .images
            .registration_index(id)
            .expect("registered PDF object");
        self.images.registered[index].1 = Registration::Object(Object::Pending(body));
        // Both the stream attributes and the body expand against the preceding value.
        self.images.last_object = id;
        if immediate {
            self.ship_pdf_object(id, origin)?;
        }
        Ok(())
    }

    pub(super) fn scan_pdf_object_tokens(
        &mut self,
        origin: Origin,
        operand: &str,
    ) -> Result<Vec<TexToken>, CompileError> {
        self.retain_special_trace(origin, origin)?;
        let limit = MAX_WHATSIT_TOKENS.min(MAX_TOKEN_BUDGET - self.images.object_tokens);
        let tokens = self.scan_braced_whatsit_tokens(origin, operand, limit)?;
        for token in &tokens {
            self.retain_special_trace(token.origin, origin)?;
        }
        self.images.object_tokens += tokens.len();
        Ok(tokens)
    }

    pub(super) fn reference_pdf_object(&mut self, origin: Origin) -> Result<(), CompileError> {
        self.check_pdf_output("pdfrefobj", origin)?;
        let number = self.read_integer(origin)?;
        let id = u32::try_from(number)
            .ok()
            .filter(|&id| self.pdf_object(id).is_some())
            .ok_or_else(|| {
                self.source_map.error(
                    origin,
                    format!(r"\pdfrefobj cannot find referenced object {number}"),
                )
            })?;
        self.retain_special_trace(origin, origin)?;
        let node = BoxNode::PdfObject { id, origin };
        if self.in_source_math() {
            self.append_source_math_passthrough(node, origin)
        } else {
            self.append_box_node(node, origin)
        }
    }

    pub(super) fn ship_pdf_object(&mut self, id: u32, origin: Origin) -> Result<(), CompileError> {
        self.check_pdf_output("pdfrefobj", origin)?;
        self.start_pdf_output(origin)?;
        let body = match self.pdf_object(id) {
            Some(Object::Shipped) => return Ok(()),
            Some(Object::Pending(body)) => body,
            Some(Object::Reserved) | None => {
                return Err(self.source_map.error(
                    origin,
                    format!(r"\pdfrefobj {id} has no defined PDF object at shipout"),
                ));
            }
        };
        let origin = body.origin;
        let attributes = body
            .stream
            .as_deref()
            .map(|tokens| self.whatsit_bytes(tokens, origin))
            .transpose()?;
        let file;
        let inline;
        let data = if body.file {
            let requested = self.pdf_object_filename(&body.tokens, origin)?;
            file = self.pdf_object_file(&requested, body.parent, origin)?;
            file.as_ref()
        } else {
            inline = self.whatsit_bytes(&body.tokens, origin)?;
            inline.as_slice()
        };
        let compression = self.pdf_stream_compression();
        let body = match attributes {
            Some(attributes) => PdfObject::stream_with_budget(
                &attributes,
                data,
                compression,
                &mut self.pdf_input_budget,
            ),
            None => PdfObject::parse_with_budget(data, &mut self.pdf_input_budget),
        }
        .map_err(|detail| {
            self.source_map
                .error(origin, format!(r"\pdfobj {id}: {detail}"))
        })?;
        self.images.shipped_objects.try_reserve(1).map_err(|_| {
            self.source_map
                .error(origin, "could not retain shipped PDF object")
        })?;
        self.images.shipped_objects.push(ShippedPdfObject {
            id,
            origin,
            body,
            compression,
        });
        let index = self
            .images
            .registration_index(id)
            .expect("registered PDF object");
        self.images.registered[index].1 = Registration::Object(Object::Shipped);
        Ok(())
    }

    fn pdf_object_filename(
        &self,
        tokens: &[TexToken],
        origin: Origin,
    ) -> Result<String, CompileError> {
        let mut name = String::new();
        for token in tokens {
            self.append_write_token(&mut name, token.kind, true, true);
            if name.len() > 4096 {
                return Err(self
                    .source_map
                    .error(origin, r"\pdfobj filename exceeds 4096 bytes"));
            }
        }
        name.retain(|ch| ch != '"');
        if name.is_empty() || name.contains('\0') {
            return Err(self.source_map.error(
                origin,
                r"\pdfobj filename must be nonempty and contain no NUL",
            ));
        }
        self.host_filename(name, origin)
    }

    fn pdf_object_file(
        &mut self,
        name: &str,
        parent: usize,
        origin: Origin,
    ) -> Result<Rc<[u8]>, CompileError> {
        let with_extension = name
            .rsplit(['/', '\\'])
            .next()
            .filter(|part| !part.contains('.'))
            .map(|_| format!("{name}.tex"));
        for candidate in with_extension
            .as_deref()
            .into_iter()
            .chain(std::iter::once(name))
        {
            if let Some(bytes) = self.staged_output_bytes(candidate, origin)? {
                return Ok(Rc::from(bytes));
            }
            let parent = &self.source_map.sources[parent].path;
            if let Some(provider) = self.provider.as_mut()
                && let Some(input) = provider
                    .try_load_file_bytes(parent, candidate)
                    .map_err(|message| self.source_map.error(origin, message))?
            {
                self.record_pdf_input(&input, "PDF object", origin)?;
                return Ok(input.data);
            }
        }
        Err(self.source_map.error(
            origin,
            format!(r"\pdfobj cannot open file {name:?} for embedding"),
        ))
    }
}
