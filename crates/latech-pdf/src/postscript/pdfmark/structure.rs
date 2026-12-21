use super::{Fields, PdfMark, Value, Vm, name, page_mode, page_number, view_operands};
use crate::pdfmark::structure::{
    BeadDictionary, CatalogLinks, DirectOrNamed, ElementRole, FormField, FormFieldValue,
    IdTreeContents, IdTreeNode, MAX_NAMESPACE_ENTRIES, NamedObjectKind, NamespaceDictionary,
    ObjectName, RoleMap, RoleTarget, StructureId, StructureKid, StructureMark, StructureObject,
    StructureRole,
};
use crate::pdfmark::text::PdfTextString;
use crate::pdfmark::{
    CatalogMark, Destination, DocumentLanguage, DocumentView, GoToAction, GoToDestination,
    OpenAction, StructureDestination, StructureTarget, View,
};
use std::{collections::BTreeMap, rc::Rc};

mod associated_files;
mod class_map;
mod number_tree;

type Dictionary = BTreeMap<Rc<str>, Value>;

// Reusing a PostScript array for several /Nums values must not expand it without bound.
const MAX_PARENT_TREE_SLOTS: usize = 65_536;

impl Vm {
    pub(super) fn structure_define(&self, args: &[Value]) -> Result<(PdfMark, usize), String> {
        let mut fields = Fields::new(args)?;
        let object = self.structure_object_name(fields.require("_objdef")?)?;
        let kind = match name(fields.require("type")?)? {
            "dict" => NamedObjectKind::Dictionary,
            "stream" => NamedObjectKind::Stream,
            "array" => NamedObjectKind::Array,
            _ => {
                return Err(
                    "unsupported /OBJ pdfmark type: expected /dict, /array, or /stream".into(),
                );
            }
        };
        fields.finish()?;
        Ok((PdfMark::Structure(StructureMark::Define(object, kind)), 0))
    }

    pub(super) fn structure_put_interval(
        &self,
        args: &[Value],
    ) -> Result<(PdfMark, usize), String> {
        let [target, offset, values] = args else {
            return Err(
                "/PUTINTERVAL pdfmark requires a named reference, an index, and an array".into(),
            );
        };
        let name = self.structure_object_name(target)?;
        let index = nonnegative(offset, "PUTINTERVAL index")? as usize;
        let values = self.pdfmark_array(values)?;
        let end = index
            .checked_add(values.len())
            .filter(|&end| end <= MAX_NAMESPACE_ENTRIES)
            .ok_or("pdfmark /PUTINTERVAL exceeds 65536 named array entries")?;
        // Reserve budget for the snapshot and any gaps the interval can allocate.
        let bytes = end * size_of::<Option<ObjectName>>() + values.len() * size_of::<ObjectName>();
        self.check_allocation(bytes)?;
        let references = self.structure_references(values)?;
        Ok((
            PdfMark::Structure(StructureMark::PutInterval {
                name,
                index,
                references,
            }),
            bytes,
        ))
    }

    pub(super) fn structure_put(
        &self,
        args: &[Value],
        current_page: Option<usize>,
    ) -> Result<Option<(PdfMark, usize)>, String> {
        let [target, value] = args else {
            return Err(
                "/PUT pdfmark requires a named reference and a dictionary, byte string or checked file".into(),
            );
        };
        let target = self.structure_reference(target)?;
        let fields = match value {
            Value::Dict(id) => &self.dictionaries[*id].value,
            Value::String(..) => {
                let target = user_object_name(target)?;
                let data = self.pdfmark_string(value)?;
                return Ok(Some((
                    PdfMark::Structure(StructureMark::StreamData(target, data.to_vec())),
                    data.len(),
                )));
            }
            Value::PdfmarkFile(filename) => {
                let target = user_object_name(target)?;
                let input = self
                    .pdf_marks
                    .as_ref()
                    .expect("native document transport")
                    .attachment_inputs
                    .get(filename)?;
                return Ok(Some((
                    PdfMark::Structure(StructureMark::EmbeddedFileData(target, input.clone())),
                    input.bytes.len(),
                )));
            }
            _ => {
                return Err(
                    "/PUT pdfmark requires a dictionary, byte string or checked file".into(),
                );
            }
        };
        let (mark, bytes) = match target.as_ref() {
            "Catalog" if fields.is_empty() => return Ok(None),
            "Catalog" => return self.catalog_put(fields).map(Some),
            "ThisPage" => {
                let index = current_page.ok_or("{ThisPage} /PUT must run on an active page")?;
                check_keys(fields, &["StructParents", "Tabs"])?;
                let parents = nonnegative(required(fields, "StructParents")?, "StructParents")?;
                let tabs = match fields.get("Tabs") {
                    Some(value) if name(value)? == "S" => true,
                    Some(_) => return Err("unsupported /PUT pdfmark /Tabs: expected /S".into()),
                    None => false,
                };
                (
                    StructureMark::Page {
                        index,
                        parents,
                        tabs,
                    },
                    0,
                )
            }
            _ => self.named_dictionary_put(user_object_name(target)?, fields)?,
        };
        Ok(Some((PdfMark::Structure(mark), bytes)))
    }

    fn catalog_put(&self, fields: &Dictionary) -> Result<(PdfMark, usize), String> {
        check_keys(
            fields,
            &[
                "StructTreeRoot",
                "MarkInfo",
                "Metadata",
                "AF",
                "Lang",
                "PageMode",
                "OpenAction",
                "PageLabels",
                "OCProperties",
                "AcroForm",
            ],
        )?;
        let reference = |key: &str| {
            fields
                .get(key)
                .map(|value| self.structure_object_name(value))
                .transpose()
        };
        let (page_labels, label_bytes) = fields
            .get("PageLabels")
            .map(|value| self.page_labels_source(value))
            .transpose()?
            .map_or((None, 0), |(labels, bytes)| (Some(labels), bytes));
        let links = CatalogLinks {
            root: reference("StructTreeRoot")?,
            mark_info: reference("MarkInfo")?,
            metadata: reference("Metadata")?,
            associated_files: reference("AF")?,
            page_labels,
        };
        let mode = fields.get("PageMode").map(page_mode).transpose()?;
        let (open_action, mut bytes) = fields
            .get("OpenAction")
            .map(|value| self.catalog_open_action(value))
            .transpose()?
            .map_or((None, 0), |(action, bytes)| (Some(action), bytes));
        bytes += label_bytes;
        let language = if let Some(value) = fields.get("Lang") {
            let raw = self
                .pdfmark_string(value)
                .map_err(|_| "pdfmark catalog /Lang requires a PDF text string")?;
            bytes += raw.len() * 4;
            self.check_allocation(bytes)?;
            Some(DocumentLanguage::from_pdf_text(raw)?)
        } else {
            None
        };
        let view = DocumentView { mode, open_action };
        let (oc_properties, properties_bytes) = fields
            .get("OCProperties")
            .map(|value| self.parse_oc_properties_source(value))
            .transpose()?
            .map_or((None, 0), |(source, bytes)| (Some(source), bytes));
        bytes = bytes.saturating_add(properties_bytes);
        let (acro_form, acro_bytes) = fields
            .get("AcroForm")
            .map(|value| self.parse_postscript_acro_form_source(value))
            .transpose()?
            .map_or((None, 0), |(form, bytes)| (Some(form), bytes));
        bytes = bytes.saturating_add(acro_bytes);
        self.check_allocation(bytes)?;
        Ok((
            PdfMark::Catalog(CatalogMark {
                links,
                language,
                view,
                oc_properties,
                acro_form,
            }),
            bytes,
        ))
    }

    fn catalog_open_action(&self, value: &Value) -> Result<(OpenAction, usize), String> {
        let fields = match value {
            Value::Array(_, true) => {
                let name = self.structure_object_name(value)?;
                let bytes = name.len() + 16;
                return Ok((OpenAction::PostScriptActionObject(name), bytes));
            }
            Value::Array(_, false) => {
                let page = self.open_page_destination(value, "pdfmark /OpenAction")?;
                return Ok((OpenAction::Page(page), 0));
            }
            Value::Dict(id) => &self.dictionaries[*id].value,
            _ => return Err(
                "pdfmark /OpenAction requires a page destination array, a local /GoTo action dictionary or a {name} action reference".into(),
            ),
        };
        let action = name(required(fields, "S")?)
            .map_err(|_| "pdfmark /OpenAction /S requires the literal name /GoTo")?;
        if action != "GoTo" {
            return Err(format!("unsupported pdfmark /OpenAction action /{action}"));
        }
        check_keys(fields, &["Type", "S", "D", "SD"])?;
        let has_type = match fields.get("Type") {
            None => false,
            Some(Value::Name(kind, false)) if kind.as_ref() == "Action" => true,
            _ => return Err("pdfmark /OpenAction /Type requires the literal name /Action".into()),
        };
        let destination = required(fields, "D")?;
        let (destination, name_bytes) =
            match destination {
                Value::Array(_, false) => (
                    GoToDestination::Page(
                        self.open_page_destination(destination, "pdfmark /OpenAction /D")?,
                    ),
                    0,
                ),
                Value::Name(_, false) | Value::String(..) => {
                    let name = self.destination_name(destination)?;
                    let len = name.len();
                    (GoToDestination::Named(name), len)
                }
                _ => return Err(
                    "pdfmark /OpenAction /D requires a page destination array or named destination"
                        .into(),
                ),
            };
        let structure = fields
            .get("SD")
            .map(|value| {
                let (target, view) = self.explicit_destination(value, "pdfmark /OpenAction /SD")?;
                Ok::<_, String>(StructureDestination::Inline {
                    target: StructureTarget::Named(self.structure_object_name(target)?),
                    view,
                })
            })
            .transpose()?;
        let bytes = size_of::<GoToAction>() + name_bytes;
        self.check_allocation(bytes)?;
        Ok((
            OpenAction::GoTo(Box::new(GoToAction {
                has_type,
                destination,
                structure,
                next: Vec::new(),
            })),
            bytes,
        ))
    }

    fn open_page_destination(&self, value: &Value, field: &str) -> Result<Destination, String> {
        let (page, view) = self.explicit_destination(value, field)?;
        Ok(Destination {
            page_index: self.page_reference(page, field)?,
            view,
        })
    }

    fn explicit_destination(&self, value: &Value, field: &str) -> Result<(&Value, View), String> {
        let Some((target, view)) = self
            .pdfmark_array(value)
            .ok()
            .and_then(|values| values.split_first())
        else {
            return Err(format!("{field} requires a destination array"));
        };
        let view = view_operands(view).map_err(|error| format!("{field}: {error}"))?;
        Ok((target, view))
    }

    fn named_dictionary_put(
        &self,
        target: ObjectName,
        fields: &Dictionary,
    ) -> Result<(StructureMark, usize), String> {
        if fields.contains_key("FS") {
            let (spec, bytes) = self.submit_form_url_file_spec(fields)?;
            return Ok((StructureMark::Put(target, spec), bytes));
        }
        if matches!(
            fields.get("Type"),
            Some(Value::Name(kind, false)) if kind.as_ref() == "OCMD"
        ) {
            let (membership, bytes) = self.parse_ocmd_dictionary(fields, "pdfmark /OCMD")?;
            self.check_allocation(bytes)?;
            return Ok((
                StructureMark::Put(target, StructureObject::Ocmd(Box::new(membership))),
                bytes,
            ));
        }
        if self.is_oc_properties_dictionary(fields) {
            let (properties, bytes) =
                self.parse_oc_properties_dictionary(fields, "pdfmark /OCProperties")?;
            self.check_allocation(bytes)?;
            return Ok((
                StructureMark::Put(target, StructureObject::OcProperties(Box::new(properties))),
                bytes,
            ));
        }
        if self.is_oc_configuration_dictionary(fields) {
            let (configuration, bytes) =
                self.parse_oc_configuration(fields, "pdfmark /OCProperties configuration")?;
            self.check_allocation(bytes)?;
            return Ok((
                StructureMark::Put(
                    target,
                    StructureObject::OcConfiguration(Box::new(configuration)),
                ),
                bytes,
            ));
        }
        if self.is_postscript_acro_form_dictionary(fields) {
            let (form, bytes) =
                self.parse_postscript_acro_form_dictionary(fields, "pdfmark /AcroForm")?;
            self.check_allocation(bytes)?;
            return Ok((
                StructureMark::Put(target, StructureObject::AcroForm(Box::new(form))),
                bytes,
            ));
        }
        if self.is_form_stream_dictionary(fields) {
            let (attributes, bytes) =
                self.parse_form_stream_attributes(fields, "pdfmark form XObject")?;
            self.check_allocation(bytes)?;
            return Ok((
                StructureMark::Put(target, StructureObject::FormStream(Box::new(attributes))),
                bytes,
            ));
        }
        if self.is_postscript_font_dictionary(fields) {
            let (font, bytes) = self.parse_postscript_font(fields, "pdfmark font")?;
            self.check_allocation(bytes)?;
            return Ok((
                StructureMark::Put(target, StructureObject::Font(font)),
                bytes,
            ));
        }
        if let Some((classes, bytes)) = self.structure_class_map(fields)? {
            return Ok((
                StructureMark::Put(target, StructureObject::ClassMap(classes)),
                bytes,
            ));
        }
        if self.is_form_field_dictionary(fields) {
            let (field, bytes) = self.form_field_dictionary(fields)?;
            return Ok((
                StructureMark::Put(target, StructureObject::FormField(field)),
                bytes,
            ));
        }
        if self.is_action_dictionary(fields) {
            let (action, bytes) = self.parse_action_fields(fields, 0)?;
            self.check_allocation(bytes)?;
            return Ok((
                StructureMark::Put(target, StructureObject::Action(Box::new(action))),
                bytes,
            ));
        }
        // A map key can have the same spelling as a dictionary field.
        if fields.values().all(|value| match value {
            Value::Name(_, false) => true,
            Value::Array(id, false) => {
                matches!(self.arrays[*id].value.first(), Some(Value::Name(_, false)))
            }
            _ => false,
        }) {
            let (map, bytes) = self.structure_role_map(fields)?;
            return Ok((
                StructureMark::Put(target, StructureObject::RoleMap(map)),
                bytes,
            ));
        }
        let kind = fields.get("Type").map(name).transpose()?;
        let (object, bytes) = match kind {
            Some("EmbeddedFile") => return self.embedded_file_attributes(target, fields),
            Some("Filespec") => self.file_spec(fields)?,
            Some("OCG") => self.ocg_dictionary(fields)?,
            Some("PageLabel") => {
                let (label, bytes) = self.page_label(fields, 0)?;
                (StructureObject::PageLabel(label), bytes)
            }
            Some("Namespace") => self.namespace_dictionary(fields)?,
            None if matches!(fields.get("NS"), Some(Value::String(..))) => {
                self.namespace_dictionary(fields)?
            }
            Some("StructTreeRoot") => {
                check_keys(
                    fields,
                    &[
                        "Type",
                        "K",
                        "ParentTree",
                        "IDTree",
                        "RoleMap",
                        "ClassMap",
                        "Namespaces",
                    ],
                )?;
                let parent_tree = self.structure_object_name(required(fields, "ParentTree")?)?;
                let id_tree = fields
                    .get("IDTree")
                    .map(|value| self.structure_object_name(value))
                    .transpose()?;
                let (role_map, role_bytes) = self.role_map_source(fields.get("RoleMap"))?;
                let class_map = fields
                    .get("ClassMap")
                    .map(|value| self.structure_object_name(value))
                    .transpose()?;
                let (namespaces, namespace_bytes) = fields
                    .get("Namespaces")
                    .map(|value| self.namespace_array(value))
                    .transpose()?
                    .map_or((None, 0), |(array, bytes)| (Some(array), bytes));
                let kids =
                    self.structure_references(self.structure_children(required(fields, "K")?))?;
                let bytes =
                    kids.capacity() * size_of::<ObjectName>() + role_bytes + namespace_bytes;
                (
                    StructureObject::Root {
                        kids,
                        parent_tree,
                        id_tree,
                        role_map,
                        class_map,
                        namespaces,
                    },
                    bytes,
                )
            }
            Some("StructElem") => {
                check_keys(fields, &["Type", "S", "P", "K", "ID", "C", "NS"])?;
                let Value::Name(role, false) = required(fields, "S")? else {
                    return Err("pdfmark /StructElem /S requires a literal name".into());
                };
                let role = ElementRole {
                    name: StructureRole::new(role)?,
                    namespace: fields
                        .get("NS")
                        .map(|value| self.structure_object_name(value))
                        .transpose()?,
                };
                let parent = self.structure_object_name(required(fields, "P")?)?;
                let identifier = fields
                    .get("ID")
                    .map(|value| self.pdfmark_string(value).map(StructureId::from))
                    .transpose()?;
                let mut kids = Vec::new();
                if let Some(value) = fields.get("K") {
                    kids = self
                        .structure_children(value)
                        .iter()
                        .map(|value| self.structure_kid(value))
                        .collect::<Result<_, _>>()?;
                }
                let classes = fields
                    .get("C")
                    .map(|value| self.structure_classes(value))
                    .transpose()?;
                let bytes = kids.capacity() * size_of::<StructureKid>()
                    + identifier.as_ref().map_or(0, |id| id.len())
                    + classes
                        .as_ref()
                        .map_or(0, |classes| classes.allocated_bytes());
                (
                    StructureObject::Element {
                        role,
                        parent,
                        kids,
                        identifier,
                        classes,
                    },
                    bytes,
                )
            }
            Some("OBJR") => {
                check_keys(fields, &["Type", "Obj", "Pg"])?;
                let annotation = self.structure_object_name(required(fields, "Obj")?)?;
                let page = self.page_reference(required(fields, "Pg")?, "pdfmark /OBJR /Pg")?;
                (StructureObject::ObjectReference { annotation, page }, 0)
            }
            Some("Bead") => self.bead_dictionary(fields)?,
            Some(kind) => return Err(format!("unsupported /PUT pdfmark dictionary /Type /{kind}")),
            None if self.is_number_tree(fields) => {
                let (tree, bytes) = self.number_tree(fields)?;
                (StructureObject::NumberTree(tree), bytes)
            }
            None if fields.contains_key("Names") || fields.contains_key("Kids") => {
                self.structure_id_tree(fields)?
            }
            None if fields.contains_key("Marked") => {
                check_keys(fields, &["Marked"])?;
                let Value::Bool(marked) = required(fields, "Marked")? else {
                    return Err("/PUT pdfmark /MarkInfo /Marked requires a boolean".into());
                };
                (StructureObject::MarkInfo { marked: *marked }, 0)
            }
            None if fields.contains_key("P") || fields.contains_key("St") => {
                let (label, bytes) = self.page_label(fields, 0)?;
                (StructureObject::PageLabel(label), bytes)
            }
            None => return Err("unsupported /PUT pdfmark named dictionary".into()),
        };
        Ok((StructureMark::Put(target, object), bytes))
    }

    fn bead_dictionary(&self, fields: &Dictionary) -> Result<(StructureObject, usize), String> {
        check_keys(fields, &["Type", "T", "V", "N", "P", "R"])?;
        let thread = fields
            .get("T")
            .map(|value| {
                self.structure_object_name(value)
                    .map_err(|_| "pdfmark /Bead /T requires a {name} object reference".to_string())
            })
            .transpose()?;
        let previous = self
            .structure_object_name(required(fields, "V")?)
            .map_err(|_| "pdfmark /Bead /V requires a {name} object reference".to_string())?;
        let next = self
            .structure_object_name(required(fields, "N")?)
            .map_err(|_| "pdfmark /Bead /N requires a {name} object reference".to_string())?;
        let page = self.page_reference(required(fields, "P")?, "pdfmark /Bead /P")?;
        let rect = self.numeric_array::<4>(required(fields, "R")?)?;
        if rect.iter().any(|value| !value.is_finite()) {
            return Err("pdfmark /Bead /R requires four finite numbers".into());
        }
        let bytes = std::mem::size_of::<BeadDictionary>()
            + thread.as_ref().map_or(0, |name| name.len())
            + previous.len()
            + next.len()
            + 64;
        self.check_allocation(bytes)?;
        Ok((
            StructureObject::Bead(BeadDictionary {
                thread,
                previous,
                next,
                page,
                rect,
            }),
            bytes,
        ))
    }

    fn submit_form_url_file_spec(
        &self,
        fields: &Dictionary,
    ) -> Result<(StructureObject, usize), String> {
        check_keys(fields, &["Type", "FS", "F"])?;
        if let Some(kind) = fields.get("Type")
            && name(kind)? != "Filespec"
        {
            return Err(
                "pdfmark /SubmitForm /F URL file specification /Type requires /Filespec".into(),
            );
        }
        let Value::Name(fs, false) = required(fields, "FS")? else {
            return Err("pdfmark /SubmitForm /F file specification requires /FS /URL".into());
        };
        if fs.as_ref() != "URL" {
            return Err("pdfmark /SubmitForm /F file specification requires /FS /URL".into());
        }
        let file = self
            .pdfmark_string(required(fields, "F")?)
            .map_err(|_| "pdfmark /SubmitForm /F URL file specification requires a string /F")?;
        if file.is_empty() {
            return Err(
                "pdfmark /SubmitForm /F URL file specification requires a non-empty string /F"
                    .into(),
            );
        }
        self.check_allocation(file.len())?;
        Ok((
            StructureObject::UrlFileSpec {
                file: file.to_vec(),
            },
            file.len(),
        ))
    }

    fn is_form_field_dictionary(&self, fields: &Dictionary) -> bool {
        if fields.is_empty() || fields.contains_key("Type") {
            return false;
        }
        if !["T", "FT", "Ff", "V", "DV", "DA", "Q", "MaxLen"]
            .iter()
            .any(|key| fields.contains_key(*key))
        {
            return false;
        }
        if matches!(
            fields.get("FT"),
            Some(Value::Name(name, false)) if matches!(name.as_ref(), "Btn" | "Tx" | "Ch" | "Sig")
        ) {
            return true;
        }
        !fields.values().all(|value| match value {
            Value::Name(_, false) => true,
            Value::Array(id, false) => {
                matches!(self.arrays[*id].value.first(), Some(Value::Name(_, false)))
            }
            _ => false,
        })
    }

    fn is_oc_properties_dictionary(&self, fields: &Dictionary) -> bool {
        fields.contains_key("OCGs")
            || fields.contains_key("Configs")
            || matches!(
                fields.get("D"),
                Some(Value::Dict(_) | Value::Array(_, true))
            )
    }

    fn is_action_dictionary(&self, fields: &Dictionary) -> bool {
        if matches!(
            fields.get("Type"),
            Some(Value::Name(kind, false)) if kind.as_ref() == "Action"
        ) {
            return true;
        }
        if fields.contains_key("Type") {
            return false;
        }
        if fields.contains_key("S") && fields.contains_key("Subtype") {
            return true;
        }
        matches!(
            fields.get("S").or_else(|| fields.get("Subtype")),
            Some(Value::Name(kind, false))
                if matches!(
                    kind.as_ref(),
                    "GoTo"
                        | "URI"
                        | "GoToR"
                        | "Launch"
                        | "Named"
                        | "JavaScript"
                        | "SetOCGState"
                        | "ResetForm"
                        | "SubmitForm"
                        | "Thread"
                )
        )
    }

    fn form_field_dictionary(&self, fields: &Dictionary) -> Result<(FormField, usize), String> {
        for key in fields.keys() {
            if !matches!(
                key.as_ref(),
                "T" | "FT" | "Ff" | "V" | "DV" | "DA" | "Q" | "MaxLen"
            ) {
                return Err(format!("unsupported pdfmark form field key /{key}"));
            }
        }
        let mut bytes = std::mem::size_of::<FormField>();
        let partial_name = match fields.get("T") {
            None => None,
            Some(value) => {
                let raw = self
                    .pdfmark_string(value)
                    .map_err(|_| "pdfmark form field /T requires a byte string")?;
                if raw.is_empty() {
                    return Err("pdfmark form field /T requires a nonempty string".into());
                }
                bytes += raw.len();
                Some(PdfTextString::new(raw, "pdfmark form field /T")?)
            }
        };
        let field_type = match fields.get("FT") {
            None => None,
            Some(value) => match value {
                Value::Name(name, false) => Some(match name.as_ref() {
                    "Btn" => "Btn",
                    "Tx" => "Tx",
                    "Ch" => "Ch",
                    "Sig" => "Sig",
                    _ => {
                        return Err("pdfmark form field /FT requires /Btn, /Tx, /Ch or /Sig".into());
                    }
                }),
                _ => return Err("pdfmark form field /FT requires a literal name".into()),
            },
        };
        let field_flags = match fields.get("Ff") {
            None => None,
            Some(Value::Int(flags)) => Some(u32::try_from(*flags).map_err(|_| {
                "pdfmark form field /Ff requires a nonnegative 32-bit integer".to_string()
            })?),
            Some(_) => {
                return Err("pdfmark form field /Ff requires a nonnegative 32-bit integer".into());
            }
        };
        let value = fields
            .get("V")
            .map(|value| self.form_field_value(value, "V"))
            .transpose()?;
        let default_value = fields
            .get("DV")
            .map(|value| self.form_field_value(value, "DV"))
            .transpose()?;
        let default_appearance = match fields.get("DA") {
            None => None,
            Some(value) => {
                let raw = self
                    .pdfmark_string(value)
                    .map_err(|_| "pdfmark form field /DA requires a byte string")?;
                bytes += raw.len();
                Some(raw.to_vec())
            }
        };
        let quadding = match fields.get("Q") {
            None => None,
            Some(Value::Int(0)) => Some(0),
            Some(Value::Int(1)) => Some(1),
            Some(Value::Int(2)) => Some(2),
            Some(_) => return Err("pdfmark form field /Q requires 0, 1 or 2".into()),
        };
        let max_len = match fields.get("MaxLen") {
            None => None,
            Some(Value::Int(len)) => Some(u32::try_from(*len).map_err(|_| {
                "pdfmark form field /MaxLen requires a nonnegative 32-bit integer".to_string()
            })?),
            Some(_) => {
                return Err(
                    "pdfmark form field /MaxLen requires a nonnegative 32-bit integer".into(),
                );
            }
        };
        if partial_name.is_none() && field_type.is_none() {
            return Err("pdfmark form field dictionary requires /T or /FT".into());
        }
        for (_, extra) in [value.as_ref(), default_value.as_ref()]
            .into_iter()
            .flatten()
        {
            bytes += *extra;
        }
        self.check_allocation(bytes)?;
        Ok((
            FormField {
                partial_name,
                field_type,
                field_flags,
                value: value.map(|(value, _)| value),
                default_value: default_value.map(|(value, _)| value),
                default_appearance,
                quadding,
                max_len,
            },
            bytes,
        ))
    }

    fn form_field_value(
        &self,
        value: &Value,
        key: &str,
    ) -> Result<(FormFieldValue, usize), String> {
        match value {
            Value::Name(name, false) => {
                if name.is_empty() || name.len() > 127 || name.as_bytes().contains(&0) {
                    return Err(format!(
                        "pdfmark form field /{key} name requires 1..=127 bytes without NUL"
                    ));
                }
                self.check_allocation(name.len())?;
                Ok((FormFieldValue::Name(name.to_string()), name.len() + 1))
            }
            Value::String(..) => {
                let raw = self.pdfmark_string(value)?;
                let text = PdfTextString::new(raw, &format!("pdfmark form field /{key}"))?;
                let len = raw.len();
                self.check_allocation(len)?;
                Ok((FormFieldValue::Text(text), len))
            }
            _ => Err(format!(
                "pdfmark form field /{key} requires a PDF text string or literal name"
            )),
        }
    }

    fn ocg_dictionary(&self, fields: &Dictionary) -> Result<(StructureObject, usize), String> {
        let mut name = None;
        let mut usage = None;
        let mut bytes = 0usize;
        for (key, value) in fields {
            match key.as_ref() {
                "Type" => {}
                "Name" => {
                    let raw = self
                        .pdfmark_string(value)
                        .map_err(|_| "pdfmark /OCG /Name requires a byte string")?;
                    if raw.is_empty() {
                        return Err("pdfmark /OCG /Name requires a non-empty string".into());
                    }
                    self.check_allocation(bytes.saturating_add(raw.len()))?;
                    bytes = bytes.saturating_add(raw.len());
                    name = Some(raw.to_vec());
                }
                "Usage" => {
                    let (parsed, usage_bytes) = self.parse_ocg_usage(value, "pdfmark /OCG")?;
                    self.check_allocation(bytes.saturating_add(usage_bytes))?;
                    bytes = bytes.saturating_add(usage_bytes);
                    usage = Some(parsed);
                }
                _ => {
                    return Err(format!("unsupported /PUT pdfmark dictionary key /{key}"));
                }
            }
        }
        let name = name.ok_or("/PUT pdfmark dictionary requires /Name")?;
        self.check_allocation(bytes)?;
        Ok((StructureObject::Ocg { name, usage }, bytes))
    }

    fn namespace_dictionary(
        &self,
        fields: &Dictionary,
    ) -> Result<(StructureObject, usize), String> {
        if fields.contains_key("Schema") {
            return Err("unsupported pdfmark /Namespace /Schema file specification".into());
        }
        check_keys(fields, &["Type", "NS", "RoleMapNS"])?;
        let raw_identifier = self
            .pdfmark_string(required(fields, "NS")?)
            .map_err(|_| "pdfmark namespace /NS requires a text string")?;
        let (role_map, map_bytes) = self.role_map_source(fields.get("RoleMapNS"))?;
        let bytes = raw_identifier.len() * 4 + map_bytes;
        self.check_allocation(bytes)?;
        let namespace = NamespaceDictionary {
            has_type: fields.contains_key("Type"),
            identifier: PdfTextString::new(raw_identifier, "pdfmark namespace /NS")?,
            role_map,
        };
        Ok((StructureObject::Namespace(namespace), bytes))
    }

    fn namespace_array(
        &self,
        value: &Value,
    ) -> Result<(DirectOrNamed<Vec<ObjectName>>, usize), String> {
        if let Value::Array(id, false) = value {
            let values = &self.arrays[*id].value;
            if values.len() > MAX_NAMESPACE_ENTRIES {
                return Err("pdfmark /Namespaces exceeds 65536 array entries".into());
            }
            let bytes = values.len() * size_of::<ObjectName>();
            self.check_allocation(bytes)?;
            Ok((
                DirectOrNamed::Direct(self.structure_references(values)?),
                bytes,
            ))
        } else {
            Ok((DirectOrNamed::Named(self.structure_object_name(value)?), 0))
        }
    }

    fn structure_references(&self, values: &[Value]) -> Result<Vec<ObjectName>, String> {
        values
            .iter()
            .map(|value| self.structure_object_name(value))
            .collect()
    }

    fn role_map_source(
        &self,
        value: Option<&Value>,
    ) -> Result<(Option<DirectOrNamed<RoleMap>>, usize), String> {
        match value {
            None => Ok((None, 0)),
            Some(Value::Dict(id)) => {
                let (map, bytes) = self.structure_role_map(&self.dictionaries[*id].value)?;
                Ok((Some(DirectOrNamed::Direct(map)), bytes))
            }
            Some(value) => Ok((
                Some(DirectOrNamed::Named(self.structure_object_name(value)?)),
                0,
            )),
        }
    }

    fn structure_role_map(&self, fields: &Dictionary) -> Result<(RoleMap, usize), String> {
        let bytes = fields.len() * 2 * size_of::<(StructureRole, RoleTarget)>();
        self.check_allocation(bytes)?;
        let mappings = fields
            .iter()
            .map(|(role, target)| {
                let target = match target {
                    Value::Name(target, false) => RoleTarget::Name(StructureRole::new(target)?),
                    Value::Array(id, false) => {
                        let [Value::Name(target, false), namespace] = self.arrays[*id].value.as_slice() else {
                            return Err("pdfmark /RoleMapNS tuple requires a literal name and a namespace reference".into());
                        };
                        RoleTarget::Qualified(StructureRole::new(target)?, self.structure_object_name(namespace)?)
                    }
                    _ => return Err("pdfmark role map values must be literal names or namespace tuples".into()),
                };
                Ok((StructureRole::new(role)?, target))
            })
            .collect::<Result<_, String>>()?;
        Ok((RoleMap::new(mappings), bytes))
    }

    fn structure_id_tree(&self, fields: &Dictionary) -> Result<(StructureObject, usize), String> {
        check_keys(fields, &["Names", "Kids", "Limits"])?;
        let limits = fields
            .get("Limits")
            .map(|value| {
                let [first, last] = self.pdfmark_array(value)? else {
                    return Err("pdfmark /IDTree /Limits requires two byte strings".to_owned());
                };
                let first = self.pdfmark_string(first)?;
                let last = self.pdfmark_string(last)?;
                if first > last {
                    return Err("pdfmark /IDTree /Limits is in descending order".into());
                }
                Ok([first, last])
            })
            .transpose()?;
        let limit_bytes = limits.map_or(0, |[first, last]| first.len() + last.len());

        let (contents, bytes) = match (fields.get("Names"), fields.get("Kids")) {
            (Some(value), None) => self.structure_id_tree_names(value, limit_bytes)?,
            (None, Some(value)) => {
                let children = self.pdfmark_array(value)?;
                if children.is_empty() {
                    return Err("pdfmark /IDTree /Kids requires at least one child".into());
                }
                let bytes = limit_bytes + children.len() * size_of::<ObjectName>();
                self.check_allocation(bytes)?;
                let children = children
                    .iter()
                    .map(|child| self.structure_object_name(child))
                    .collect::<Result<Vec<_>, _>>()?;
                (IdTreeContents::Kids(children), bytes)
            }
            _ => return Err("pdfmark /IDTree node requires exactly one of /Names or /Kids".into()),
        };
        let node = IdTreeNode {
            limits: limits.map(|limits| limits.map(StructureId::from)),
            contents,
        };
        Ok((StructureObject::IdTree(node), bytes))
    }

    fn structure_id_tree_names(
        &self,
        value: &Value,
        limit_bytes: usize,
    ) -> Result<(IdTreeContents, usize), String> {
        let (pairs, remainder) = self.pdfmark_array(value)?.as_chunks::<2>();
        if !remainder.is_empty() {
            return Err(
                "pdfmark /IDTree /Names requires byte string and element reference pairs".into(),
            );
        }
        let mut bytes = limit_bytes + pairs.len() * size_of::<(StructureId, ObjectName)>();
        self.check_allocation(bytes)?;
        let mut entries = Vec::with_capacity(pairs.len());
        let mut previous_key = None;
        for [key, owner] in pairs {
            let key = self.pdfmark_string(key)?;
            if previous_key.is_some_and(|previous| previous >= key) {
                return Err(
                    "pdfmark /IDTree /Names keys must be in strictly ascending byte order".into(),
                );
            }
            previous_key = Some(key);
            bytes += key.len();
            self.check_allocation(bytes)?;
            entries.push((key.into(), self.structure_object_name(owner)?));
        }
        Ok((IdTreeContents::Names(entries), bytes))
    }

    fn structure_children<'a>(&'a self, value: &'a Value) -> &'a [Value] {
        match value {
            Value::Array(id, false) => &self.arrays[*id].value,
            _ => std::slice::from_ref(value),
        }
    }

    fn structure_kid(&self, value: &Value) -> Result<StructureKid, String> {
        let Value::Dict(id) = value else {
            return Ok(StructureKid::Reference(self.structure_object_name(value)?));
        };
        let fields = &self.dictionaries[*id].value;
        check_keys(fields, &["Type", "Pg", "MCID"])?;
        if name(required(fields, "Type")?)? != "MCR" {
            return Err("unsupported /PUT pdfmark /K dictionary: expected /MCR".into());
        }
        let page = self.page_reference(required(fields, "Pg")?, "pdfmark /MCR /Pg")?;
        let mcid = nonnegative(required(fields, "MCID")?, "MCID")?;
        Ok(StructureKid::Content { page, mcid })
    }

    fn page_reference(&self, value: &Value, field: &str) -> Result<usize, String> {
        self.structure_reference(value)
            .ok()
            .and_then(|page| page_digits(page))
            .filter(|digits| !digits.starts_with('0'))
            .and_then(|digits| digits.parse::<i32>().ok())
            .and_then(|number| page_number(&Value::Int(number)).ok())
            .ok_or_else(|| format!("{field} requires canonical {{PageN}} in 1..10000"))
    }

    fn structure_reference(&self, value: &Value) -> Result<&ObjectName, String> {
        if let Value::Array(id, true) = value
            && let [Value::Name(name, true)] = self.arrays[*id].value.as_slice()
            && !name.is_empty()
            && !name.as_bytes().contains(&0)
        {
            return Ok(name);
        }
        Err("pdfmark requires a {name} object reference".into())
    }

    pub(super) fn structure_object_name(&self, value: &Value) -> Result<ObjectName, String> {
        user_object_name(self.structure_reference(value)?)
    }
}

fn user_object_name(name: &ObjectName) -> Result<ObjectName, String> {
    if matches!(
        name.as_ref(),
        "Catalog" | "DocInfo" | "ThisPage" | "PrevPage" | "NextPage"
    ) || page_digits(name).is_some()
    {
        return Err(format!("reserved pdfmark object name {{{name}}}"));
    }
    Ok(name.clone())
}

fn page_digits(name: &str) -> Option<&str> {
    name.strip_prefix("Page")
        .filter(|digits| !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit()))
}

pub(super) fn nonnegative(value: &Value, key: &str) -> Result<u32, String> {
    if let Value::Int(number) = value
        && let Ok(number) = u32::try_from(*number)
    {
        return Ok(number);
    }
    Err(format!("pdfmark /{key} requires a nonnegative integer"))
}

fn required<'a>(fields: &'a Dictionary, key: &str) -> Result<&'a Value, String> {
    fields
        .get(key)
        .ok_or_else(|| format!("/PUT pdfmark dictionary requires /{key}"))
}

fn check_keys(fields: &Dictionary, allowed: &[&str]) -> Result<(), String> {
    if let Some(key) = fields.keys().find(|key| !allowed.contains(&key.as_ref())) {
        return Err(format!("unsupported /PUT pdfmark dictionary key /{key}"));
    }
    Ok(())
}
