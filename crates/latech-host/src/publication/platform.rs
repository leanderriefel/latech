#[cfg(not(windows))]
use std::fs;
use std::{
    fs::{File, Metadata},
    io,
    path::Path,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct FileAttributes {
    #[cfg(windows)]
    flags: u32,
    #[cfg(unix)]
    mode: u32,
    #[cfg(unix)]
    uid: u32,
    #[cfg(unix)]
    gid: u32,
    #[cfg(not(any(windows, unix)))]
    readonly: bool,
}

impl FileAttributes {
    pub(super) fn from_metadata(metadata: &Metadata) -> Self {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        #[cfg(windows)]
        use std::os::windows::fs::MetadataExt;

        Self {
            #[cfg(windows)]
            flags: metadata.file_attributes(),
            // Unix renames change ctime even when these attributes survive.
            #[cfg(unix)]
            mode: metadata.mode(),
            #[cfg(unix)]
            uid: metadata.uid(),
            #[cfg(unix)]
            gid: metadata.gid(),
            #[cfg(not(any(windows, unix)))]
            readonly: metadata.permissions().readonly(),
        }
    }

    #[cfg(windows)]
    pub(super) fn is_readonly(self) -> bool {
        const FILE_ATTRIBUTE_READONLY: u32 = 0x0001;
        self.flags & FILE_ATTRIBUTE_READONLY != 0
    }
}

#[cfg(windows)]
pub(super) use windows::{FileId, identity, inspect, is_regular, rename_vacant, stage_handle};

#[cfg(not(windows))]
pub(super) fn inspect(path: &Path) -> io::Result<(Metadata, Option<FileId>)> {
    let metadata = fs::symlink_metadata(path)?;
    let id = metadata_identity(&metadata);
    Ok((metadata, id))
}

#[cfg(not(windows))]
pub(super) fn identity(file: &File) -> io::Result<Option<FileId>> {
    Ok(metadata_identity(&file.metadata()?))
}

#[cfg(not(windows))]
pub(super) fn stage_handle(file: File, _: &Path) -> io::Result<File> {
    Ok(file)
}

#[cfg(not(windows))]
pub(super) fn is_regular(metadata: &Metadata) -> bool {
    metadata.is_file()
}

#[cfg(unix)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct FileId(u64, u64);

#[cfg(unix)]
fn metadata_identity(metadata: &Metadata) -> Option<FileId> {
    use std::os::unix::fs::MetadataExt;
    let inode = metadata.ino();
    (inode != 0).then(|| FileId(metadata.dev(), inode))
}

#[cfg(not(any(unix, windows)))]
pub(super) type FileId = ();

#[cfg(not(any(unix, windows)))]
fn metadata_identity(_: &Metadata) -> Option<FileId> {
    None
}

#[cfg(not(windows))]
pub(super) fn rename_vacant(source: &Path, destination: &Path) -> io::Result<()> {
    // Stable std has no no-clobber rename. A non-cooperating writer can still
    // occupy this name between the check and the replacing rename.
    match fs::symlink_metadata(destination) {
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "destination is occupied",
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => fs::rename(source, destination),
        Err(error) => Err(error),
    }
}

/// Publish a restored file only if the destination is vacant. Return the
/// recovery name when linking leaves a second name for the file. Keep that
/// name so a later replacement of the destination leaves a recovery copy.
pub(super) fn restore_vacant<'a>(
    source: &'a Path,
    destination: &Path,
) -> io::Result<Option<&'a Path>> {
    #[cfg(windows)]
    {
        rename_vacant(source, destination)?;
        Ok(None)
    }
    #[cfg(not(windows))]
    {
        fs::hard_link(source, destination)?;
        Ok(Some(source))
    }
}

#[cfg(windows)]
mod windows {
    use super::{File, Metadata, Path, io};
    use std::{
        ffi::c_void,
        fs,
        os::windows::{
            ffi::OsStrExt,
            fs::{MetadataExt, OpenOptionsExt},
            io::AsRawHandle,
        },
    };

    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
    const FILE_ID_INFO_CLASS: i32 = 18;

    #[repr(C)]
    #[derive(Clone, Copy, PartialEq, Eq)]
    pub(crate) struct FileId {
        volume: u64,
        id: [u8; 16],
    }

    #[allow(unsafe_code)]
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFileInformationByHandleEx(
            file: *mut c_void,
            class: i32,
            information: *mut c_void,
            size: u32,
        ) -> i32;
        fn MoveFileExW(source: *const u16, destination: *const u16, flags: u32) -> i32;
    }

    pub(crate) fn inspect(path: &Path) -> io::Result<(Metadata, Option<FileId>)> {
        // Attribute queries need no read access to the file data. Resolve a
        // directory's identity too, and inspect a reparse point as a leaf.
        let file = metadata_handle(path)?;
        Ok((file.metadata()?, identity(&file)?))
    }

    fn metadata_handle(path: &Path) -> io::Result<File> {
        fs::OpenOptions::new()
            .access_mode(0)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
            .open(path)
    }

    pub(crate) fn stage_handle(writer: File, path: &Path) -> io::Result<File> {
        // Keep the object live across renames while letting Windows finalize
        // its write time when the writer closes.
        let held = metadata_handle(path)?;
        if identity(&held)? != identity(&writer)? {
            return Err(io::Error::other("staged output changed identity"));
        }
        Ok(held)
    }

    pub(crate) fn is_regular(metadata: &Metadata) -> bool {
        metadata.is_file() && metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
    }

    #[allow(unsafe_code)]
    pub(crate) fn identity(file: &File) -> io::Result<Option<FileId>> {
        let mut info = FileId {
            volume: 0,
            id: [0; 16],
        };
        // SAFETY: File keeps the Win32 handle live and info is an initialized,
        // writable FILE_ID_INFO buffer of the size required by FileIdInfo.
        let result = unsafe {
            GetFileInformationByHandleEx(
                file.as_raw_handle(),
                FILE_ID_INFO_CLASS,
                (&raw mut info).cast(),
                size_of::<FileId>() as u32,
            )
        };
        if result != 0 {
            return Ok((info.id != [0; 16]).then_some(info));
        }
        let error = io::Error::last_os_error();
        // These filesystems can support rename without supporting FileIdInfo.
        const ERROR_INVALID_FUNCTION: i32 = 1;
        const ERROR_NOT_SUPPORTED: i32 = 50;
        const ERROR_INVALID_PARAMETER: i32 = 87;
        match error.raw_os_error() {
            Some(ERROR_INVALID_FUNCTION | ERROR_NOT_SUPPORTED | ERROR_INVALID_PARAMETER) => {
                Ok(None)
            }
            _ => Err(error),
        }
    }

    #[allow(unsafe_code)]
    pub(crate) fn rename_vacant(source: &Path, destination: &Path) -> io::Result<()> {
        fn wide_path(path: &Path) -> io::Result<Vec<u16>> {
            let mut wide: Vec<_> = path.as_os_str().encode_wide().collect();
            if wide.contains(&0) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "path contains NUL",
                ));
            }
            wide.push(0);
            Ok(wide)
        }
        let source = wide_path(source)?;
        let destination = wide_path(destination)?;
        // SAFETY: Both pointers address live, NUL-terminated UTF-16 paths.
        // Zero flags prohibit replacing an existing name and cross-volume copy.
        if unsafe { MoveFileExW(source.as_ptr(), destination.as_ptr(), 0) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}
