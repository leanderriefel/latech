use std::{
    ffi::{OsStr, OsString},
    io,
    path::Path,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Aux,
    Database,
    Style,
}

impl Kind {
    pub fn extension(self) -> Option<&'static str> {
        match self {
            Self::Aux => None,
            Self::Database => Some("bib"),
            Self::Style => Some("bst"),
        }
    }

    /// Apply the implicit suffix to a name from the AUX file.
    pub fn requested_name(self, name: &[u8]) -> io::Result<OsString> {
        with_suffix(filename(name)?, self.extension())
    }
}

/// Classic AUX database names accept the implicit .bib suffix. BibLaTeX
/// resource names already specify the filename.
#[derive(Clone, Copy)]
pub enum DatabaseName<'a> {
    Classic(&'a OsStr),
    Explicit(&'a OsStr),
}

impl DatabaseName<'_> {
    pub fn requested_name(self) -> io::Result<OsString> {
        match self {
            Self::Classic(name) => with_suffix(name, Kind::Database.extension()),
            Self::Explicit(name) => with_suffix(name, None),
        }
    }
}

fn with_suffix(name: &OsStr, suffix: Option<&str>) -> io::Result<OsString> {
    if name.is_empty() || name.as_encoded_bytes().contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid bibliography filename",
        ));
    }
    let mut name = name.to_os_string();
    if let Some(suffix) = suffix
        && !Path::new(&name)
            .extension()
            .is_some_and(|value| value.eq_ignore_ascii_case(suffix))
    {
        name.push(".");
        name.push(suffix);
    }
    Ok(name)
}

fn filename(name: &[u8]) -> io::Result<&OsStr> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        Ok(OsStr::from_bytes(name))
    }
    #[cfg(not(unix))]
    {
        std::str::from_utf8(name)
            .map(OsStr::new)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))
    }
}
