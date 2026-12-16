#![cfg(unix)]

use latech_core::InputProvider;
use latech_host::LocalFiles;
use std::path::Path;

#[test]
fn unix_null_device_matches_pdftex_metadata_and_checksum_probes() {
    let mut files = LocalFiles::new(Path::new("/tmp"));
    let info = files
        .file_size("/tmp/job.tex", "/dev/null")
        .unwrap()
        .unwrap();
    assert_eq!(info.path, "latech:device/unix/null");
    assert_eq!(info.byte_len, 0);
    let bytes = files
        .try_load_file_bytes("/tmp/job.tex", "/dev/null")
        .unwrap()
        .unwrap();
    assert_eq!(bytes.path, "latech:device/unix/null");
    assert!(bytes.data.is_empty());
    let text = files
        .try_load("/tmp/job.tex", "/dev/null")
        .unwrap()
        .unwrap();
    assert_eq!(text.path, "latech:device/unix/null");
    assert!(text.text.as_ref().is_empty());
    assert!(
        files
            .file_size("/tmp/job.tex", "/dev/null-not-a-device")
            .unwrap()
            .is_none()
    );
}
