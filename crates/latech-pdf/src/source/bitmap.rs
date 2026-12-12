//! A Type 3 font draws PK pixels in the current text color using image masks.
use super::{
    GlyphKey, HUNDRED_BP, MAX_FONT_BYTES, Pdf, PdfEntries, TextMetrics, allocate_id, scaled_ratio,
};
use crate::paint::{bitmap::BitmapFont, pk::PkGlyph};
use latech_core::ScaledTfm;
use std::{fmt::Write as _, io::Write as _};

struct CharProc<'a> {
    id: u32,
    code: u8,
    glyph: &'a PkGlyph,
    width: f64,
    advance_sp: i64,
}

pub(super) struct PreparedBitmap<'a> {
    scale: f64,
    procs: Vec<CharProc<'a>>,
}

pub(super) fn prepare<'a>(
    font: &'a BitmapFont,
    metrics: &ScaledTfm,
    keys: &[GlyphKey<'_>],
    digits: u8,
    next_id: &mut u32,
    font_bytes: &mut usize,
) -> Result<PreparedBitmap<'a>, String> {
    // pdfTeX measures one device pixel relative to the font size at the
    // document's coordinate precision. The matrix itself has five decimals.
    let units = 10_i64.pow(u32::from(digits));
    let size = scaled_ratio(metrics.size_sp(), HUNDRED_BP, 100 * units).0;
    if size <= 0 {
        return Err("PK font size rounds to zero at the selected PDF precision".into());
    }
    let scale = scaled_ratio(72 * units, size * i64::from(font.resolution), 100_000).0;
    if scale <= 0 {
        return Err("PK font matrix rounds to zero".into());
    }
    let (_, font_sp) = TextMetrics::size(metrics.size_sp())?;
    let mut procs = Vec::with_capacity(keys.len());
    for key in keys {
        let code = key
            .tex_slot
            .ok_or("PK fonts require byte-sized TeX slots")?;
        let glyph = font
            .program
            .glyphs
            .get(&u32::from(code))
            .ok_or_else(|| format!("PK font has no glyph for TeX slot {code}"))?;
        let metric = metrics.glyph(code).ok_or("missing PK font TFM width")?;
        if metrics
            .tfm()
            .glyph(code)
            .is_none_or(|m| m.width_fix != glyph.tfm_width_fix)
        {
            return Err(format!("PK width disagrees with TFM for TeX slot {code}"));
        }
        let width = scaled_ratio(metric.width_sp, metrics.size_sp() * scale, 10_000_000).0;
        *font_bytes = font_bytes.saturating_add(glyph.bitmap.len() + 256);
        if *font_bytes > MAX_FONT_BYTES {
            return Err("source PDF embedded font programs exceed 256 MiB".into());
        }
        procs.push(CharProc {
            id: allocate_id(next_id)?,
            code,
            glyph,
            width: width as f64 / 100.,
            // TJ follows the actual two-decimal Type 3 width through the
            // five-decimal matrix, truncating to TeX scaled points.
            advance_sp: width * scale * font_sp / 10_000_000,
        });
    }
    Ok(PreparedBitmap {
        scale: scale as f64 / 100_000.,
        procs,
    })
}

impl PreparedBitmap<'_> {
    pub(super) fn advance(&self, index: usize) -> f64 {
        self.width(index) * self.scale
    }

    pub(super) fn advance_sp(&self, index: usize) -> i64 {
        self.procs[index].advance_sp
    }

    pub(super) fn width(&self, index: usize) -> f64 {
        self.procs[index].width
    }

    pub(super) fn write(
        &self,
        pdf: &mut Pdf,
        attributes: Option<&PdfEntries>,
    ) -> Result<String, String> {
        if let Some(key) = attributes.and_then(|attrs| {
            attrs.keys().find(|&key| {
                matches!(
                    key,
                    b"Name" | b"FontMatrix" | b"FontBBox" | b"CharProcs" | b"Resources"
                )
            })
        }) {
            return Err(format!(
                "\\pdffontattr conflicts with Type 3 /{}",
                String::from_utf8_lossy(key)
            ));
        }
        let mut bbox = [i64::MAX, i64::MAX, i64::MIN, i64::MIN];
        let mut names = String::new();
        let mut body = Vec::new();
        for proc in &self.procs {
            let glyph = proc.glyph;
            let w = glyph.width as i64;
            let h = glyph.height as i64;
            let left = -i64::from(glyph.x_offset);
            let top = i64::from(glyph.y_offset) + 1;
            let bottom = top - h;
            let right = left + w + 1;
            if [left, top, bottom, right]
                .iter()
                .any(|n| n.abs() > 1_000_000_000)
            {
                return Err("PK glyph exceeds PDF geometry limits".into());
            }
            bbox[0] = bbox[0].min(left);
            bbox[1] = bbox[1].min(bottom);
            bbox[2] = bbox[2].max(right);
            bbox[3] = bbox[3].max(top);
            body.clear();
            put!(body, "{} 0 {left} {bottom} {right} {top} d1\n", proc.width);
            if !glyph.bitmap.is_empty() {
                put!(
                    body,
                    "q\n{w} 0 0 {h} {left} {bottom} cm\nBI\n/W {w}\n/H {h}\n/IM true\n/BPC 1\n/D [1 0]\nID "
                );
                body.extend_from_slice(&glyph.bitmap);
                body.extend_from_slice(b"\nEI\nQ\n");
            }
            pdf.generated_stream(proc.id, &body, None, b"", pdf.final_compression)?;
            put!(names, " /a{} {} 0 R", proc.code, proc.id);
        }
        let [left, bottom, right, top] = bbox;
        let scale = self.scale;
        Ok(format!(
            "/Subtype /Type3 /FontMatrix [{scale} 0 0 {scale} 0 0] /FontBBox [{left} {bottom} {right} {top}] /Resources << /ProcSet [/PDF /ImageB] >> /CharProcs <<{names} >>"
        ))
    }
}
