use super::{Dictionary, Value, Vm, check_keys, nonnegative, required};
use crate::MAX_DVIPS_RESOURCE_BYTES;
use crate::pdfmark::{
    date::PdfDate,
    structure::{EmbeddedFileAttributes, FileSpec, ObjectName, StructureMark, StructureObject},
    text::PdfTextString,
};
use std::rc::Rc;

impl Vm {
    pub(in crate::postscript) fn pdfmark_file_operand(&mut self) -> Result<(), String> {
        let Some([Value::Mark, target, filename, mode]) = self.stack.last_chunk::<4>() else {
            return Err(
                "unsupported executed PostScript operator \"file\" outside a named pdfmark write"
                    .into(),
            );
        };
        if self.pdf_marks.is_none() {
            return Err("PostScript file operands require native pdfmark transport".into());
        }
        self.structure_object_name(target)?;
        if self.pdfmark_string(mode)? != b"r" {
            return Err("pdfmark file operand requires read mode (r)".into());
        }
        let filename: Rc<str> = Rc::from(attachment_name(self.pdfmark_string(filename)?)?);
        self.charge(filename.len())?;
        self.stack.truncate(self.stack.len() - 2);
        self.push(Value::PdfmarkFile(filename))
    }

    pub(super) fn embedded_file_attributes(
        &self,
        target: ObjectName,
        fields: &Dictionary,
    ) -> Result<(StructureMark, usize), String> {
        check_keys(fields, &["Type", "Subtype", "Params"])?;
        let Value::Name(subtype, false) = required(fields, "Subtype")? else {
            return Err("pdfmark /EmbeddedFile /Subtype requires a literal MIME name".into());
        };
        if !subtype
            .split_once('/')
            .is_some_and(|(kind, format)| mime_token(kind) && mime_token(format))
        {
            return Err("pdfmark /EmbeddedFile /Subtype requires a MIME type and subtype".into());
        }
        let Value::Dict(id) = required(fields, "Params")? else {
            return Err("pdfmark /EmbeddedFile /Params requires a dictionary".into());
        };
        let params = &self.dictionaries[*id].value;
        check_keys(params, &["ModDate", "Size", "CheckSum"])?;
        let modified = self
            .pdfmark_string(required(params, "ModDate")?)
            .map_err(|_| "pdfmark /EmbeddedFile /ModDate requires a PDF date string")?;
        let size = nonnegative(required(params, "Size")?, "Size")? as usize;
        if size > MAX_DVIPS_RESOURCE_BYTES {
            return Err("pdfmark /EmbeddedFile /Size exceeds 4 MiB".into());
        }
        let checksum = self
            .pdfmark_string(required(params, "CheckSum")?)?
            .try_into()
            .map_err(|_| "pdfmark /EmbeddedFile /CheckSum requires a 16-byte digest")?;
        let bytes = modified.len();
        self.check_allocation(bytes)?;
        Ok((
            StructureMark::EmbeddedFileAttributes(
                target,
                EmbeddedFileAttributes {
                    subtype: subtype.clone(),
                    modified: PdfDate::new(modified, "pdfmark /EmbeddedFile /ModDate")?,
                    size,
                    checksum,
                },
            ),
            bytes,
        ))
    }

    pub(super) fn file_spec(
        &self,
        fields: &Dictionary,
    ) -> Result<(StructureObject, usize), String> {
        check_keys(fields, &["Type", "AFRelationship", "F", "UF", "EF"])?;
        let relationship =
            super::super::choice(required(fields, "AFRelationship")?, &["Supplement"])?;
        let filename = self.pdfmark_string(required(fields, "F")?)?;
        attachment_name(filename)?;
        let unicode_filename = self
            .pdfmark_string(required(fields, "UF")?)
            .map_err(|_| "pdfmark /Filespec /UF requires a PDF text string")?;
        let Value::Dict(id) = required(fields, "EF")? else {
            return Err("pdfmark /Filespec /EF requires a dictionary".into());
        };
        let entries = &self.dictionaries[*id].value;
        check_keys(entries, &["F", "UF"])?;
        let stream = self.structure_object_name(required(entries, "F")?)?;
        if stream != self.structure_object_name(required(entries, "UF")?)? {
            return Err("pdfmark /Filespec /EF /F and /UF must reference the same stream".into());
        }
        let bytes = filename.len() + unicode_filename.len() * 4;
        self.check_allocation(bytes)?;
        let unicode_filename = PdfTextString::new(unicode_filename, "pdfmark /Filespec /UF")?;
        attachment_name(unicode_filename.as_str().as_bytes())
            .map_err(|error| format!("/Filespec /UF: {error}"))?;
        Ok((
            StructureObject::FileSpec(FileSpec {
                filename: filename.to_vec(),
                unicode_filename,
                relationship,
                stream,
            }),
            bytes,
        ))
    }
}

fn attachment_name(bytes: &[u8]) -> Result<&str, String> {
    let name = std::str::from_utf8(bytes).map_err(|_| "pdfmark attachment name requires UTF-8")?;
    if matches!(name, "" | "." | "..")
        || name.contains(['/', '\\', ':'])
        || name.chars().any(char::is_control)
    {
        return Err("pdfmark attachment name must be a basename".into());
    }
    Ok(name)
}

fn mime_token(part: &str) -> bool {
    !part.is_empty()
        && part
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$&^_.+-".contains(&b))
}
