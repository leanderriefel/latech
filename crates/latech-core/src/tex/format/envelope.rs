//! Compatibility and integrity for native snapshot envelopes.

use std::fmt::Write;

use super::super::format_io::{Decoder, MAX_NATIVE_FORMAT_BYTES, OpcodeOrder};
use super::CaptureProfile;

const MAGIC: &[u8; 8] = b"LTFMT\0\r\n";
const LEGACY_WIRE_VERSION: u32 = 4;
const WIRE_VERSION: u32 = 6;

// All ready snapshots replay with the current runtime. The capture profile
// still determines the decoder's state invariants and records its history.
const REPLAY_PROFILE: u32 = 3;
const LEGACY_REPLAY_PROFILE: u32 = 2;
const LEGACY_CAPTURE_PROFILE: u32 = CaptureProfile::Profile2 as u32;
const CURRENT_CAPTURE_PROFILE: u32 = CaptureProfile::Profile3 as u32;
const LEGACY_PRODUCER: &[u8; 32] = b"4164d810463daf2ac36b919b7fc6d630";
const LEGACY_WITHOUT_SAVED_HYPH_CODES: [&[u8; 32]; 2] = [
    b"fd1777e64a3fd41351d911e4a13799fb",
    b"a47eacd5805544ce65449a58451b306e",
];
const PRODUCER: &[u8; 32] = env!("LATECH_NATIVE_FORMAT_PRODUCER")
    .as_bytes()
    .first_chunk()
    .expect("32-byte native format producer stamp");

pub(super) const CHECKSUM_OFFSET: usize = 8 + 4 + 4 + 4 + 32 + 8;
pub(super) const HEADER_BYTES: usize = CHECKSUM_OFFSET + 16;

pub(super) enum LoadIntent {
    Replay,
    Upgrade,
}

#[derive(Clone, Copy)]
pub(super) struct Metadata {
    capture: CaptureProfile,
    producer: [u8; 32],
    stored: Option<StoredEnvelope>,
}

#[derive(Clone, Copy)]
struct StoredEnvelope {
    payload_length: u64,
    checksum: [u8; 16],
}

impl Metadata {
    pub(super) const fn captured() -> Self {
        Self {
            capture: CaptureProfile::Profile3,
            producer: *PRODUCER,
            stored: None,
        }
    }

    pub(super) fn capture_profile(self) -> CaptureProfile {
        self.capture
    }

    pub(super) fn identity(&self) -> Option<String> {
        let stored = self.stored?;
        let profiles = [
            (self.capture as u32).to_le_bytes(),
            REPLAY_PROFILE.to_le_bytes(),
        ];
        let mut identity = String::with_capacity((HEADER_BYTES - 12) * 2);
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
        header[12..16].copy_from_slice(&(self.capture as u32).to_le_bytes());
        header[16..20].copy_from_slice(&REPLAY_PROFILE.to_le_bytes());
        header[20..52].copy_from_slice(&self.producer);
        header[52..60].copy_from_slice(&(payload.len() as u64).to_le_bytes());
        let hash = checksum(&header[..CHECKSUM_OFFSET], payload);
        header[CHECKSUM_OFFSET..].copy_from_slice(&hash);
    }
}

pub(super) fn read(
    bytes: &[u8],
    intent: LoadIntent,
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
        LEGACY_WIRE_VERSION => (
            LEGACY_CAPTURE_PROFILE,
            LEGACY_REPLAY_PROFILE,
            OpcodeOrder::LegacyV4,
        ),
        5 | WIRE_VERSION => (header.u32()?, header.u32()?, OpcodeOrder::Durable),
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
    let actual = match version {
        LEGACY_WIRE_VERSION => legacy_checksum(&[], payload),
        5 => legacy_checksum(&bytes[..CHECKSUM_OFFSET], payload),
        _ => checksum(&bytes[..CHECKSUM_OFFSET], payload),
    };
    if actual != expected {
        return header.fail("native format checksum mismatch");
    }
    let capture = match capture {
        LEGACY_CAPTURE_PROFILE => CaptureProfile::Profile2,
        CURRENT_CAPTURE_PROFILE => CaptureProfile::Profile3,
        _ => {
            return header.fail(&format!(
                "unsupported native format capture profile {capture}"
            ));
        }
    };
    let stored = match (intent, capture, replay) {
        (LoadIntent::Replay, _, REPLAY_PROFILE)
        | (LoadIntent::Upgrade, CaptureProfile::Profile2, REPLAY_PROFILE) => Some(StoredEnvelope {
            payload_length: length as u64,
            checksum: expected,
        }),
        (LoadIntent::Upgrade, CaptureProfile::Profile2, LEGACY_REPLAY_PROFILE) => None,
        (LoadIntent::Replay, CaptureProfile::Profile2, LEGACY_REPLAY_PROFILE) => {
            return header.fail(
                "native format replay profile 2 requires upgrade-format, a fresh capture, or a profile 2 engine",
            );
        }
        (LoadIntent::Upgrade, CaptureProfile::Profile3, REPLAY_PROFILE) => {
            return header.fail("native format already uses capture and replay profile 3");
        }
        _ => {
            return header.fail(&format!(
                "unsupported native format replay profile {replay}"
            ));
        }
    };
    Ok((
        Metadata {
            capture,
            producer,
            stored,
        },
        Decoder::new(payload, opcode_order).with_allocation_limit(allocation_limit),
    ))
}

/// MurmurHash3_x64_128 with seed zero, in little-endian lane order.
pub(super) fn checksum(prefix: &[u8], payload: &[u8]) -> [u8; 16] {
    fn lanes(block: &[u8; 16]) -> (u64, u64) {
        const C1: u64 = 0x87c37b91114253d5;
        const C2: u64 = 0x4cf5ad432745937f;
        let lo = u64::from_le_bytes(block[..8].try_into().expect("low lane"));
        let hi = u64::from_le_bytes(block[8..].try_into().expect("high lane"));
        (
            lo.wrapping_mul(C1).rotate_left(31).wrapping_mul(C2),
            hi.wrapping_mul(C2).rotate_left(33).wrapping_mul(C1),
        )
    }

    fn finish(mut word: u64) -> u64 {
        word = (word ^ (word >> 33)).wrapping_mul(0xff51afd7ed558ccd);
        word = (word ^ (word >> 33)).wrapping_mul(0xc4ceb9fe1a85ec53);
        word ^ (word >> 33)
    }

    // Complete the block crossing the checksum field without copying the payload.
    let mut start = [0; CHECKSUM_OFFSET.next_multiple_of(16)];
    let (head, rest) = payload.split_at(payload.len().min(start.len() - CHECKSUM_OFFSET));
    start[..CHECKSUM_OFFSET].copy_from_slice(prefix);
    start[CHECKSUM_OFFSET..][..head.len()].copy_from_slice(head);
    let mut a = 0u64;
    let mut b = 0u64;
    for bytes in [&start[..CHECKSUM_OFFSET + head.len()], rest] {
        let (blocks, tail) = bytes.as_chunks::<16>();
        let mut mix = |block: &[u8; 16]| {
            let (lo, hi) = lanes(block);
            a = (a ^ lo)
                .rotate_left(27)
                .wrapping_add(b)
                .wrapping_mul(5)
                .wrapping_add(0x52dce729);
            b = (b ^ hi)
                .rotate_left(31)
                .wrapping_add(a)
                .wrapping_mul(5)
                .wrapping_add(0x38495ab5);
        };
        // Expose independent lane multiplies while keeping the hash updates in order.
        let (groups, rest) = blocks.as_chunks::<8>();
        for group in groups {
            for block in group {
                mix(block);
            }
        }
        for block in rest {
            mix(block);
        }
        if !tail.is_empty() {
            let mut last = [0; 16];
            last[..tail.len()].copy_from_slice(tail);
            let (lo, hi) = lanes(&last);
            a ^= lo;
            b ^= hi;
        }
    }
    let length = (prefix.len() + payload.len()) as u64;
    a ^= length;
    b ^= length;
    a = a.wrapping_add(b);
    b = b.wrapping_add(a);
    a = finish(a);
    b = finish(b);
    a = a.wrapping_add(b);
    b = b.wrapping_add(a);
    let mut output = [0; 16];
    output[..8].copy_from_slice(&a.to_le_bytes());
    output[8..].copy_from_slice(&b.to_le_bytes());
    output
}

fn legacy_checksum(prefix: &[u8], payload: &[u8]) -> [u8; 16] {
    let mut a = 0xcbf29ce484222325u64;
    let mut b = 0x84222325cbf29ce4u64;
    for bytes in [prefix, payload] {
        for &byte in bytes {
            a = (a ^ u64::from(byte)).wrapping_mul(0x100000001b3);
            b = (b ^ u64::from(byte))
                .rotate_left(7)
                .wrapping_mul(0x9e3779b185ebca87);
        }
    }
    let mut output = [0; 16];
    output[..8].copy_from_slice(&a.to_le_bytes());
    output[8..].copy_from_slice(&b.to_le_bytes());
    output
}

#[cfg(test)]
mod tests;
