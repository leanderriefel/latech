use super::{Budget, PdfResult, Syntax, Value};
use std::collections::BTreeMap;
use std::rc::Rc;

/// Expanded document information for this job, independent of the catalog.
#[derive(Default)]
pub struct PdfInfo {
    strings: BTreeMap<Rc<[u8]>, Rc<[u8]>>,
    trapped: Option<&'static str>,
}

impl PdfInfo {
    pub(crate) const BANNER: &'static str = concat!(
        "This is Latech ",
        env!("CARGO_PKG_VERSION"),
        " (pdfTeX compatibility target 1.40.29)"
    );

    pub(crate) fn append(&mut self, text: &[u8], budget: &mut Budget) -> PdfResult<()> {
        let fields = Syntax::new(text, 0).attribute_entries(budget)?;
        for (key, value) in fields.entries() {
            if !(1..=127).contains(&key.len()) {
                return Err("information key requires 1..127 bytes".into());
            }
            if key.as_ref() == b"Trapped" {
                if self.trapped.is_some() {
                    return Err("duplicate /Trapped".into());
                }
                self.trapped = ["True", "False", "Unknown"]
                    .into_iter()
                    .find(|state| fields.is_name(key, state.as_bytes()));
                if self.trapped.is_none() {
                    return Err("/Trapped requires /True, /False or /Unknown".into());
                }
                continue;
            }
            let name = String::from_utf8_lossy(key);
            let Value::String(bytes) = value else {
                return Err(format!("/{name} requires a PDF string"));
            };
            if self.strings.contains_key(key) {
                return Err(format!("duplicate /{name}"));
            }
            if self.strings.len() >= 4095 {
                return Err("PDF information dictionary exceeds 4095 entries".into());
            }
            self.strings.insert(Rc::clone(key), Rc::clone(bytes));
        }
        Ok(())
    }

    pub fn strings(&self) -> impl ExactSizeIterator<Item = (&[u8], &[u8])> {
        self.strings
            .iter()
            .map(|(key, value)| (key.as_ref(), value.as_ref()))
    }

    /// The caller can supply dates explicitly. No ambient clock enters the PDF here.
    pub fn defaults(&self) -> impl Iterator<Item = (&'static str, &'static str)> {
        [
            ("Creator", "TeX"),
            ("Producer", concat!("Latech-", env!("CARGO_PKG_VERSION"))),
            ("PTEX.Fullbanner", Self::BANNER),
        ]
        .into_iter()
        .filter(|(key, _)| !self.strings.contains_key(key.as_bytes()))
    }

    pub fn trapped(&self) -> &'static str {
        self.trapped.unwrap_or("False")
    }
}
