//! Expand the TeX MD5 conversion using RFC 1321 block processing.

use super::super::{
    CatCode, MAX_BINARY_INPUT_FILES, MAX_INPUT_BYTES, TexEngine, TexInputMode, TexToken,
    TexTokenKind,
};
use super::{MAX_FILENAME_BYTES, StringArgument};
use crate::{BinaryInputSource, BinarySource, CompileError, Origin};
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Clone, Default)]
pub(in super::super) struct FileDigests(HashMap<String, FileDigest>);

#[derive(Clone)]
struct FileDigest {
    input: Rc<[u8]>,
    sum: [u8; 16],
}

impl TexEngine<'_> {
    /// Immutable file inputs whose checksums this TeX job computed.
    pub fn checksummed_file_inputs(&self) -> impl Iterator<Item = (&str, &Rc<[u8]>, [u8; 16])> {
        self.md5_digests
            .0
            .iter()
            .map(|(path, file)| (path.as_str(), &file.input, file.sum))
    }

    pub(super) fn expand_md5(&mut self, origin: Origin) -> Result<(), CompileError> {
        let file = self.scan_keyword("file", origin, |_| true)?;
        let text = self.utility_string(origin, StringArgument::Md5)?;
        let sum = if file {
            let Some(sum) = self.md5_file(text, origin)? else {
                return Ok(());
            };
            sum
        } else {
            match self.input_mode {
                TexInputMode::ClassicBytes => {
                    let bytes = text
                        .chars()
                        .map(|ch| u8::try_from(u32::from(ch)))
                        .collect::<Result<Vec<_>, _>>()
                        .map_err(|_| {
                            self.source_map
                                .error(origin, "classic MD5 string contains a non-byte character")
                        })?;
                    digest(&bytes)
                }
                TexInputMode::Unicode => digest(before_nul(&text).as_bytes()),
            }
        };
        const HEX: &[u8; 16] = b"0123456789ABCDEF";
        let tokens = sum
            .into_iter()
            .flat_map(|byte| [HEX[usize::from(byte >> 4)], HEX[usize::from(byte & 15)]])
            .map(|byte| TexToken {
                kind: TexTokenKind::Character(char::from(byte), CatCode::Other),
                origin,
            })
            .collect();
        self.push_replay(tokens, false, origin)
    }

    fn md5_file(&mut self, text: String, origin: Origin) -> Result<Option<[u8; 16]>, CompileError> {
        let name = before_nul(&text);
        let name = match self.input_mode {
            TexInputMode::ClassicBytes => self.host_filename(name.replace('"', ""), origin)?,
            TexInputMode::Unicode => name.to_owned(),
        };
        if name.len() > MAX_FILENAME_BYTES {
            return Err(self
                .source_map
                .error(origin, "MD5 filename exceeds 4096 bytes"));
        }
        let with_extension = name
            .rsplit(['/', '\\'])
            .next()
            .filter(|part| !part.contains('.'))
            .map(|_| format!("{name}.tex"));
        for candidate in with_extension
            .as_deref()
            .into_iter()
            .chain(std::iter::once(name.as_str()).filter(|name| !name.is_empty()))
        {
            if let Some(bytes) = self.staged_output_bytes(candidate, origin)? {
                return Ok(Some(digest(bytes)));
            }
            let root = &self.source_map.sources[self.source_map.main_source].path;
            if let Some(provider) = self.provider.as_mut()
                && let Some(input) = provider
                    .try_load_file_bytes(root, candidate)
                    .map_err(|message| self.source_map.error(origin, message))?
            {
                return self.md5_dependency(input, origin).map(Some);
            }
        }
        Ok(None)
    }

    fn md5_dependency(
        &mut self,
        input: BinaryInputSource,
        origin: Origin,
    ) -> Result<[u8; 16], CompileError> {
        if let Some(known) = self.md5_digests.0.get(&input.path)
            && known.input == input.data
        {
            return Ok(known.sum);
        }

        let byte_len = input.data.len();
        if byte_len > MAX_INPUT_BYTES.saturating_sub(self.input_bytes) {
            return Err(self
                .source_map
                .error(origin, "MD5 binary input byte budget exceeded"));
        }
        let map = &mut self.source_map;
        let metadata = map.metadata_sources.iter().copied().find(|&index| {
            index >= map.binary_main && map.binary_sources[index].path == input.path
        });
        let dependency = BinarySource {
            path: input.path.clone(),
            byte_len,
            loaded_from: origin,
        };
        let index = if let Some(index) = metadata {
            map.binary_sources[index] = dependency;
            index
        } else {
            if map.binary_sources.len() >= MAX_BINARY_INPUT_FILES {
                return Err(map.error(origin, "binary input file count exceeded"));
            }
            let index = map.binary_sources.len();
            map.binary_sources.push(dependency);
            index
        };
        map.mark_checksum_source(index);
        self.input_bytes += byte_len;
        let sum = digest(&input.data);
        self.md5_digests.0.insert(
            input.path,
            FileDigest {
                input: input.data,
                sum,
            },
        );
        Ok(sum)
    }
}

fn before_nul(text: &str) -> &str {
    text.split_once('\0').map_or(text, |(prefix, _)| prefix)
}

const ROTATIONS: [[u32; 4]; 4] = [
    [7, 12, 17, 22],
    [5, 9, 14, 20],
    [4, 11, 16, 23],
    [6, 10, 15, 21],
];

#[rustfmt::skip]
const SINE_CONSTANTS: [u32; 64] = [
    0xd76a_a478, 0xe8c7_b756, 0x2420_70db, 0xc1bd_ceee,
    0xf57c_0faf, 0x4787_c62a, 0xa830_4613, 0xfd46_9501,
    0x6980_98d8, 0x8b44_f7af, 0xffff_5bb1, 0x895c_d7be,
    0x6b90_1122, 0xfd98_7193, 0xa679_438e, 0x49b4_0821,
    0xf61e_2562, 0xc040_b340, 0x265e_5a51, 0xe9b6_c7aa,
    0xd62f_105d, 0x0244_1453, 0xd8a1_e681, 0xe7d3_fbc8,
    0x21e1_cde6, 0xc337_07d6, 0xf4d5_0d87, 0x455a_14ed,
    0xa9e3_e905, 0xfcef_a3f8, 0x676f_02d9, 0x8d2a_4c8a,
    0xfffa_3942, 0x8771_f681, 0x6d9d_6122, 0xfde5_380c,
    0xa4be_ea44, 0x4bde_cfa9, 0xf6bb_4b60, 0xbebf_bc70,
    0x289b_7ec6, 0xeaa1_27fa, 0xd4ef_3085, 0x0488_1d05,
    0xd9d4_d039, 0xe6db_99e5, 0x1fa2_7cf8, 0xc4ac_5665,
    0xf429_2244, 0x432a_ff97, 0xab94_23a7, 0xfc93_a039,
    0x655b_59c3, 0x8f0c_cc92, 0xffef_f47d, 0x8584_5dd1,
    0x6fa8_7e4f, 0xfe2c_e6e0, 0xa301_4314, 0x4e08_11a1,
    0xf753_7e82, 0xbd3a_f235, 0x2ad7_d2bb, 0xeb86_d391,
];

fn digest(input: &[u8]) -> [u8; 16] {
    let mut state = [0x6745_2301, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476];
    let (blocks, tail) = input.as_chunks::<64>();
    for block in blocks {
        compress(&mut state, block);
    }

    let mut last = [0; 64];
    last[..tail.len()].copy_from_slice(tail);
    last[tail.len()] = 0x80;
    if tail.len() >= 56 {
        compress(&mut state, &last);
        last.fill(0);
    }
    let bit_len = (input.len() as u64).wrapping_mul(8);
    last[56..].copy_from_slice(&bit_len.to_le_bytes());
    compress(&mut state, &last);

    let mut result = [0; 16];
    for (bytes, word) in result.as_chunks_mut::<4>().0.iter_mut().zip(state) {
        *bytes = word.to_le_bytes();
    }
    result
}

fn compress(state: &mut [u32; 4], block: &[u8; 64]) {
    let mut words = [0; 16];
    for (word, bytes) in words.iter_mut().zip(block.as_chunks::<4>().0) {
        *word = u32::from_le_bytes(*bytes);
    }

    let [mut a, mut b, mut c, mut d] = *state;
    for (i, constant) in SINE_CONSTANTS.into_iter().enumerate() {
        let (mixed, word) = match i {
            0..16 => ((b & c) | (!b & d), i),
            16..32 => ((b & d) | (c & !d), (5 * i + 1) % 16),
            32..48 => (b ^ c ^ d, (3 * i + 5) % 16),
            _ => (c ^ (b | !d), (7 * i) % 16),
        };
        let rotated = a
            .wrapping_add(mixed)
            .wrapping_add(words[word])
            .wrapping_add(constant)
            .rotate_left(ROTATIONS[i / 16][i % 4]);
        [a, b, c, d] = [d, b.wrapping_add(rotated), b, c];
    }
    for (accumulator, word) in state.iter_mut().zip([a, b, c, d]) {
        *accumulator = accumulator.wrapping_add(word);
    }
}
