//! Compatibility and integrity for native snapshot envelopes.

use std::fmt::Write;

use super::super::format_io::{Decoder, MAX_NATIVE_FORMAT_BYTES, OpcodeOrder};

const MAGIC: &[u8; 8] = b"LTFMT\0\r\n";
const LEGACY_WIRE_VERSION: u32 = 4;
const WIRE_VERSION: u32 = 5;

// These identify the captured state and the engine behavior that replays it.
// Change a profile when its semantics change. The producer stamp identifies
// the capture build for provenance and does not determine V5 compatibility.
const CAPTURE_PROFILE: u32 = 2;
const REPLAY_PROFILE: u32 = 2;
const LEGACY_PROFILE: (u32, u32) = (2, 2);
const LEGACY_PRODUCER: &[u8; 32] = b"4164d810463daf2ac36b919b7fc6d630";
const LEGACY_WITHOUT_SAVED_HYPH_CODES: [&[u8; 32]; 2] = [
    b"fd1777e64a3fd41351d911e4a13799fb",
    b"a47eacd5805544ce65449a58451b306e",
];
const PRODUCER: &[u8; 32] = env!("LATECH_NATIVE_FORMAT_PRODUCER")
    .as_bytes()
    .first_chunk()
    .expect("32-byte native format producer stamp");

const CHECKSUM_OFFSET: usize = 8 + 4 + 4 + 4 + 32 + 8;
pub(super) const HEADER_BYTES: usize = CHECKSUM_OFFSET + 16;

#[derive(Clone, Copy)]
pub(super) struct Metadata {
    capture: u32,
    replay: u32,
    producer: [u8; 32],
    stored: Option<StoredEnvelope>,
}

#[derive(Clone, Copy)]
struct StoredEnvelope {
    version: u32,
    payload_length: u64,
    checksum: [u8; 16],
}

impl Metadata {
    pub(super) const fn captured() -> Self {
        Self {
            capture: CAPTURE_PROFILE,
            replay: REPLAY_PROFILE,
            producer: *PRODUCER,
            stored: None,
        }
    }

    pub(super) fn identity(&self) -> Option<String> {
        let stored = self.stored?;
        let profiles = [self.capture.to_le_bytes(), self.replay.to_le_bytes()];
        let profiles = if stored.version == LEGACY_WIRE_VERSION {
            &[]
        } else {
            profiles.as_slice()
        };
        let mut identity = String::with_capacity((4 * profiles.len() + 56) * 2);
        for &byte in profiles
            .iter()
            .flatten()
            .chain(&self.producer)
            .chain(&stored.payload_length.to_le_bytes())
            .chain(&stored.checksum)
        {
            write!(identity, "{byte:02x}").expect("writing to a String");
        }
        Some(identity)
    }

    pub(super) fn write(self, bytes: &mut [u8]) {
        let (header, payload) = bytes.split_at_mut(HEADER_BYTES);
        header[..8].copy_from_slice(MAGIC);
        header[8..12].copy_from_slice(&WIRE_VERSION.to_le_bytes());
        header[12..16].copy_from_slice(&self.capture.to_le_bytes());
        header[16..20].copy_from_slice(&self.replay.to_le_bytes());
        header[20..52].copy_from_slice(&self.producer);
        header[52..60].copy_from_slice(&(payload.len() as u64).to_le_bytes());
        let hash = checksum(&header[..CHECKSUM_OFFSET], payload);
        header[CHECKSUM_OFFSET..].copy_from_slice(&hash);
    }
}

pub(super) fn read(
    bytes: &[u8],
    allocation_limit: usize,
) -> Result<(Metadata, Decoder<'_>), String> {
    if bytes.len() > MAX_NATIVE_FORMAT_BYTES {
        return Err("native format exceeds 256 MiB".into());
    }
    let mut header = Decoder::new(bytes, OpcodeOrder::Durable);
    if header.raw(8)? != MAGIC {
        return header.fail(
            "unrecognized native format signature. TeX Live .fmt files require a separate importer",
        );
    }
    let version = header.u32()?;
    let (capture, replay, opcode_order) = match version {
        LEGACY_WIRE_VERSION => (LEGACY_PROFILE.0, LEGACY_PROFILE.1, OpcodeOrder::LegacyV4),
        WIRE_VERSION => (header.u32()?, header.u32()?, OpcodeOrder::Durable),
        _ => return header.fail("unsupported native format version"),
    };
    let producer: [u8; 32] = header.raw(32)?.try_into().expect("fixed length");
    if version == LEGACY_WIRE_VERSION && &producer != LEGACY_PRODUCER {
        if LEGACY_WITHOUT_SAVED_HYPH_CODES.contains(&&producer) {
            return header.fail("version 4 native format predates saved per-language hyphenation codes. Recapture it from initialization source");
        }
        return header.fail("native format was built by a different engine revision. Version 4 requires the supported capture build or recapture from initialization source");
    }
    if !producer
        .iter()
        .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    {
        return header.fail("invalid native format producer stamp");
    }
    let length = header.usize()?;
    let expected: [u8; 16] = header.raw(16)?.try_into().expect("fixed length");
    if length != header.remaining() {
        return header.fail("native format payload length mismatch");
    }
    let payload = header.raw(length)?;
    let prefix = if version == LEGACY_WIRE_VERSION {
        &[]
    } else {
        &bytes[..CHECKSUM_OFFSET]
    };
    if checksum(prefix, payload) != expected {
        return header.fail("native format checksum mismatch");
    }
    if capture != CAPTURE_PROFILE {
        return header.fail(&format!(
            "unsupported native format capture profile {capture}"
        ));
    }
    if replay != REPLAY_PROFILE {
        return header.fail(&format!(
            "unsupported native format replay profile {replay}"
        ));
    }
    let stored = StoredEnvelope {
        version,
        payload_length: length as u64,
        checksum: expected,
    };
    Ok((
        Metadata {
            capture,
            replay,
            producer,
            stored: Some(stored),
        },
        Decoder::new(payload, opcode_order).with_allocation_limit(allocation_limit),
    ))
}

/// Detect accidental corruption of the envelope and payload.
fn checksum(prefix: &[u8], payload: &[u8]) -> [u8; 16] {
    let mut a = 0xcbf29ce484222325u64;
    let mut b = 0x84222325cbf29ce4u64;
    for &byte in prefix.iter().chain(payload) {
        a = (a ^ u64::from(byte)).wrapping_mul(0x100000001b3);
        b = (b ^ u64::from(byte))
            .rotate_left(7)
            .wrapping_mul(0x9e3779b185ebca87);
    }
    let mut output = [0; 16];
    output[..8].copy_from_slice(&a.to_le_bytes());
    output[8..].copy_from_slice(&b.to_le_bytes());
    output
}
