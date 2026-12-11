use std::fmt;

/// A recognized PDF file version.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum PdfVersion {
    V1_0,
    V1_1,
    V1_2,
    V1_3,
    V1_4,
    V1_5,
    V1_6,
    V1_7,
    V2_0,
}

impl PdfVersion {
    pub(crate) fn from_pdf1_minor(minor: i64) -> Option<Self> {
        const PDF1_VERSIONS: [PdfVersion; 8] = [
            PdfVersion::V1_0,
            PdfVersion::V1_1,
            PdfVersion::V1_2,
            PdfVersion::V1_3,
            PdfVersion::V1_4,
            PdfVersion::V1_5,
            PdfVersion::V1_6,
            PdfVersion::V1_7,
        ];
        let index = usize::try_from(minor).ok()?;
        PDF1_VERSIONS.get(index).copied()
    }

    pub(crate) fn parse(bytes: &[u8]) -> Result<Self, String> {
        match bytes {
            [b'1', b'.', minor @ b'0'..=b'7'] => {
                Ok(Self::from_pdf1_minor(i64::from(minor - b'0')).expect("valid PDF 1.x version"))
            }
            b"2.0" => Ok(Self::V2_0),
            _ => Err(format!(
                "unsupported PDF version {}; expected PDF 1.0 through 1.7 or 2.0",
                String::from_utf8_lossy(bytes)
            )),
        }
    }

    /// The version string used in PDF headers and catalog declarations.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::V1_0 => "1.0",
            Self::V1_1 => "1.1",
            Self::V1_2 => "1.2",
            Self::V1_3 => "1.3",
            Self::V1_4 => "1.4",
            Self::V1_5 => "1.5",
            Self::V1_6 => "1.6",
            Self::V1_7 => "1.7",
            Self::V2_0 => "2.0",
        }
    }
}

impl fmt::Display for PdfVersion {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(self.as_str())
    }
}
