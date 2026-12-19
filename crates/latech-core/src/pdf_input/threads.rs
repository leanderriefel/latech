//! PdfTeX article-thread identifiers, beads, and bounded thread actions.

use super::links::PdfRemoteFile;
use super::objects::PdfEntries;
use std::rc::Rc;

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum PdfThreadKey {
    Named(Rc<[u8]>),
    Numeric(u32),
}

impl PdfThreadKey {
    pub fn payload_len(&self) -> usize {
        match self {
            Self::Named(name) => name.len(),
            Self::Numeric(number) => format!("num{number}").len(),
        }
    }
}

#[derive(Clone, Debug)]
pub enum PdfThreadDestination {
    /// A thread referenced by its PDF name string.
    Named(Rc<[u8]>),
    /// A local numeric thread identifier, or a remote numeric index when `/F` is present.
    Numeric(u32),
    /// A generation-zero reference to an emitted source thread dictionary.
    Object(u32),
}

impl PdfThreadDestination {
    pub(crate) fn payload_len(&self) -> usize {
        match self {
            Self::Named(name) => name.len(),
            Self::Numeric(number) => format!("num{number}").len(),
            Self::Object(source) => format!("{source} 0 R").len(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct PdfThreadAction {
    pub destination: PdfThreadDestination,
    /// A remote PDF file containing the article thread.
    pub file: Option<PdfRemoteFile>,
    /// An optional generation-zero reference to an emitted bead dictionary.
    pub bead: Option<u32>,
}

impl PdfThreadAction {
    pub(crate) fn payload_len(&self) -> usize {
        self.destination.payload_len()
            + match &self.file {
                None => 0,
                Some(PdfRemoteFile::Direct(file)) => file.len(),
                Some(PdfRemoteFile::Object(source)) => format!("{source} 0 R").len(),
            }
            + self
                .bead
                .map_or(0, |source| format!(" /B {source} 0 R").len())
    }
}

#[derive(Clone, Debug)]
pub struct PdfThreadBead {
    pub key: PdfThreadKey,
    /// Raw pdfTeX thread dictionary entries, overriding the default
    /// `/I << /Title (...) >>` entry when present.
    pub attributes: Option<PdfEntries>,
}

impl PdfThreadBead {
    pub(crate) fn payload_len(&self) -> usize {
        self.key.payload_len()
            + self
                .attributes
                .as_ref()
                .map_or(0, PdfEntries::encoded_size_bound)
    }
}
