use super::syntax::{Dictionary, SourceRef, Value};
use super::{Budget, PdfResult};
use crate::deflate::{InflateError, OutputSize, inflate_zlib};
use std::borrow::Cow;

pub(super) fn check_local(dictionary: &Dictionary<SourceRef>) -> PdfResult<()> {
    for name in [b"F".as_slice(), b"FFilter", b"FDecodeParms"] {
        if dictionary.get(name).and_then(Value::optional).is_some() {
            return Err("external PDF streams are unsupported".into());
        }
    }
    Ok(())
}

pub(super) enum Filter {
    Flate(Dictionary<SourceRef>),
    Opaque,
}

pub(super) fn filters(
    dictionary: &Dictionary<SourceRef>,
    mut resolve: impl FnMut(&Value) -> PdfResult<Value>,
) -> PdfResult<Vec<Filter>> {
    check_local(dictionary)?;
    let names = match resolve(dictionary.get(b"Filter").unwrap_or(&Value::Null))? {
        Value::Null => return Ok(Vec::new()),
        name @ Value::Name(_) => RcNameList::One(name),
        Value::Array(values) if !values.is_empty() && values.len() <= 8 => RcNameList::Many(values),
        _ => return Err("invalid or oversized PDF stream /Filter".into()),
    };
    let parameters = resolve(dictionary.get(b"DecodeParms").unwrap_or(&Value::Null))?;
    let parameters = match (&names, &parameters) {
        (_, Value::Null) => &[][..],
        (RcNameList::One(_), Value::Dict(_)) => std::slice::from_ref(&parameters),
        (RcNameList::Many(names), Value::Array(values)) if names.len() == values.len() => values,
        _ => return Err("PDF stream /DecodeParms do not match /Filter".into()),
    };
    names
        .as_slice()
        .iter()
        .enumerate()
        .map(|(index, name)| {
            let Value::Name(name) = resolve(name)? else {
                return Err("expected a PDF stream filter name".into());
            };
            let parameters = match resolve(parameters.get(index).unwrap_or(&Value::Null))? {
                Value::Null => Dictionary::from_ordered(Vec::new()),
                Value::Dict(dictionary) => dictionary,
                _ => return Err("PDF stream filter parameters must be a dictionary or null".into()),
            };
            match name.as_ref() {
                b"FlateDecode" => Ok(Filter::Flate(parameters)),
                b"ASCIIHexDecode" | b"ASCII85Decode" | b"LZWDecode" | b"RunLengthDecode"
                | b"CCITTFaxDecode" | b"JBIG2Decode" | b"DCTDecode" | b"JPXDecode" => {
                    Ok(Filter::Opaque)
                }
                _ => Err(format!(
                    "unsupported PDF stream filter /{}",
                    String::from_utf8_lossy(&name)
                )),
            }
        })
        .collect()
}

enum RcNameList {
    One(Value),
    Many(std::rc::Rc<[Value]>),
}

impl RcNameList {
    fn as_slice(&self) -> &[Value] {
        match self {
            Self::One(value) => std::slice::from_ref(value),
            Self::Many(values) => values,
        }
    }
}

pub(super) fn decode<'a>(
    data: &'a [u8],
    filters: &[Filter],
    expected: Option<usize>,
    budget: &mut Budget,
    mut resolve: impl FnMut(&Value, &mut Budget) -> PdfResult<Value>,
) -> PdfResult<Cow<'a, [u8]>> {
    let mut decoded = Cow::Borrowed(data);
    for (index, filter) in filters.iter().enumerate() {
        let Filter::Flate(parameters) = filter else {
            return Err(
                "this PDF stream requires a structural filter other than FlateDecode".into(),
            );
        };
        let mut parameter = |key: &[u8], default: i64| -> PdfResult<i64> {
            let Some(value) = parameters.get(key) else {
                return Ok(default);
            };
            resolve(value, budget)?
                .integer()
                .ok_or_else(|| format!("invalid PDF Flate /{}", String::from_utf8_lossy(key)))
        };
        let predictor = parameter(b"Predictor", 1)?;
        let columns = if predictor == 1 {
            None
        } else if (10..=15).contains(&predictor)
            && parameter(b"Colors", 1)? == 1
            && parameter(b"BitsPerComponent", 8)? == 8
        {
            Some(
                usize::try_from(parameter(b"Columns", 1)?)
                    .ok()
                    .filter(|&value| (1..=MAX_PREDICTOR_COLUMNS).contains(&value))
                    .ok_or("PDF PNG predictor column count out of range")?,
            )
        } else {
            return Err(
                "unsupported PDF Flate predictor; expected none or 8-bit grayscale PNG".into(),
            );
        };

        let size = if let Some(expected) = expected.filter(|_| index + 1 == filters.len()) {
            let encoded_rows = if let Some(columns) = columns {
                if !expected.is_multiple_of(columns) {
                    return Err("PDF xref length does not match the PNG predictor columns".into());
                }
                expected
                    .checked_add(expected / columns)
                    .ok_or("PDF decoded stream byte budget exceeded")?
            } else {
                expected
            };
            if encoded_rows > budget.decode_limit() {
                return Err("PDF decoded stream byte budget exceeded".into());
            }
            OutputSize::exact(encoded_rows)
        } else {
            OutputSize::bounded(budget.decode_limit())
        };
        let mut bytes = inflate_zlib(&decoded, size, false).map_err(|error| match error {
            InflateError::Invalid(reason) => format!("invalid PDF Flate stream ({reason})"),
            InflateError::Header => "invalid PDF Flate zlib header".into(),
            InflateError::Checksum => "PDF Flate zlib Adler-32 mismatch".into(),
            InflateError::Overrun => "PDF decoded stream byte budget exceeded".into(),
            InflateError::Allocation => "could not allocate PDF decoded stream".into(),
            InflateError::Short => "short PDF Flate stream".into(),
        })?;
        budget.decoded(bytes.len())?;
        if let Some(columns) = columns {
            reverse_png_rows(&mut bytes, columns)?;
        }
        decoded = Cow::Owned(bytes);
    }
    if expected.is_some_and(|expected| decoded.len() != expected) {
        return Err("PDF xref stream length does not match /Index and /W".into());
    }
    Ok(decoded)
}

const MAX_PREDICTOR_COLUMNS: usize = 65_536;

fn reverse_png_rows(bytes: &mut Vec<u8>, columns: usize) -> PdfResult<()> {
    let stride = columns + 1;
    if !bytes.len().is_multiple_of(stride) {
        return Err("truncated PDF PNG predictor row".into());
    }
    let rows = bytes.len() / stride;
    for row in 0..rows {
        let input = row * stride;
        let output = row * columns;
        let filter = bytes[input];
        if filter > 4 {
            return Err("invalid PDF PNG predictor row filter".into());
        }
        for col in 0..columns {
            let left = if col > 0 { bytes[output + col - 1] } else { 0 };
            let up = if row > 0 {
                bytes[output + col - columns]
            } else {
                0
            };
            let corner = if col > 0 && row > 0 {
                bytes[output + col - columns - 1]
            } else {
                0
            };
            let guess = match filter {
                0 => 0,
                1 => left,
                2 => up,
                3 => ((u16::from(left) + u16::from(up)) / 2) as u8,
                _ => crate::raster_png::paeth(left, up, corner),
            };
            bytes[output + col] = bytes[input + col + 1].wrapping_add(guess);
        }
    }
    bytes.truncate(rows * columns);
    Ok(())
}
