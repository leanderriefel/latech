use std::{borrow::Cow, collections::BTreeMap};

use latech_core::Font;

const TRUETYPE: u32 = 0x0001_0000;
const UNMAPPED: u16 = u16::MAX;
const NO_SUBSETTING: u16 = 0x0100;
// The subset tag adds seven characters to each of the three PDF font names.
const PDF_NAME_GROWTH: usize = 3 * 7;

const COPIED: &[[u8; 4]] = &[*b"OS/2", *b"cvt ", *b"fpgm", *b"prep", *b"gasp", *b"VDMX"];
const REBUILT: &[[u8; 4]] = &[
    *b"glyf", *b"head", *b"hhea", *b"hmtx", *b"loca", *b"maxp", *b"name", *b"post", *b"hdmx",
    *b"LTSH",
];
// PDF supplies character mapping and placement. A source signature no longer
// describes the emitted bytes.
const OMITTED: &[[u8; 4]] = &[
    *b"cmap", *b"GDEF", *b"GPOS", *b"GSUB", *b"JSTF", *b"BASE", *b"MATH", *b"kern", *b"DSIG",
    *b"PCLT", *b"meta", *b"FFTM",
];

pub(super) struct Program<'a> {
    font: &'a Font<'a>,
    subset: Option<Subset>,
}

impl<'a> Program<'a> {
    pub(super) fn for_document(
        font: &'a Font<'a>,
        roots: impl Iterator<Item = u16>,
    ) -> Result<Self, String> {
        let subset = if font.is_variable() {
            Some(Subset::build_variable(font, roots)?)
        } else {
            Subset::build(font, roots)
        };
        Ok(Self { font, subset })
    }

    pub(super) fn name(&self) -> &str {
        self.subset
            .as_ref()
            .map_or_else(|| self.font.postscript_name(), |subset| &subset.name)
    }

    pub(super) fn data(&self) -> &[u8] {
        self.subset
            .as_ref()
            .map_or_else(|| self.font.data(), |subset| &subset.data)
    }

    pub(super) fn glyph_id(&self, original: u16) -> u16 {
        self.subset.as_ref().map_or(original, |subset| {
            let mapped = subset.glyph_ids[usize::from(original)];
            debug_assert_ne!(mapped, UNMAPPED);
            mapped
        })
    }

    pub(super) fn bbox(&self) -> Option<[i16; 4]> {
        let subset = self.subset.as_ref()?;
        let tables = raw_tables(&subset.data).ok()?;
        let head = tables.get(b"head")?;
        if head.len() < 44 {
            return None;
        }
        let mut bbox = [0_i16; 4];
        for (index, value) in bbox.iter_mut().enumerate() {
            *value = i16::from_be_bytes(bytes_at(head, 36 + 2 * index)?);
        }
        Some(bbox)
    }
}

struct Subset {
    data: Vec<u8>,
    name: String,
    glyph_ids: Vec<u16>,
}

type Tables<'a> = BTreeMap<[u8; 4], &'a [u8]>;
type SubsetTables<'a> = BTreeMap<[u8; 4], Cow<'a, [u8]>>;

impl Subset {
    fn build_variable(font: &Font<'_>, roots: impl Iterator<Item = u16>) -> Result<Self, String> {
        let original = raw_tables(font.data())?;
        let head_source = original
            .get(b"head")
            .ok_or("variable font is missing head table")?;
        let hhea_source = original
            .get(b"hhea")
            .ok_or("variable font is missing hhea table")?;
        let maxp_source = original
            .get(b"maxp")
            .ok_or("variable font is missing maxp table")?;
        let post_source = original
            .get(b"post")
            .ok_or("variable font is missing post table")?;
        let name_source = original
            .get(b"name")
            .ok_or("variable font is missing name table")?;
        let os2_source = original
            .get(b"OS/2")
            .ok_or("variable font is missing OS/2 table")?;
        if head_source.len() < 54
            || hhea_source.len() < 36
            || maxp_source.len() < 32
            || post_source.len() < 32
        {
            return Err("variable font has a truncated required table".into());
        }
        if u16_at(os2_source, 8).ok_or("truncated variable font OS/2 table")? & NO_SUBSETTING != 0 {
            return Err(
                "variable font forbids subsetting required for static PDF embedding".into(),
            );
        }
        let mut retained_set = std::collections::BTreeSet::new();
        retained_set.insert(0_u16);
        for root in roots {
            if usize::from(root) >= font.glyph_count() as usize {
                return Err("variable font glyph identifier outside font".into());
            }
            retained_set.insert(root);
        }
        if retained_set.len() > usize::from(u16::MAX) {
            return Err("variable font static instance glyph limit exceeded".into());
        }
        let retained: Vec<u16> = retained_set.into_iter().collect();
        let mut glyph_ids = vec![UNMAPPED; usize::from(font.glyph_count())];
        for (index, &original_id) in retained.iter().enumerate() {
            glyph_ids[usize::from(original_id)] = index as u16;
        }

        let mut glyf = Vec::new();
        let mut offsets = Vec::with_capacity(retained.len() + 1);
        let mut hmtx = Vec::with_capacity(retained.len() * 4);
        let mut advance_max = 0_u16;
        let mut min_lsb = i16::MAX;
        let mut min_rsb = i16::MAX;
        let mut max_extent = i16::MIN;
        let mut font_bbox = [i16::MAX, i16::MAX, i16::MIN, i16::MIN];
        let mut any_bbox = false;
        let mut max_points = 0_u16;
        let mut max_contours = 0_u16;
        for &original_id in &retained {
            let outline = font
                .outline(original_id)
                .map_err(|error| format!("variable font glyph {original_id} outline: {error}"))?;
            let advance = font
                .glyph_by_id(original_id)
                .ok_or("variable font glyph identifier outside font")?
                .advance;
            advance_max = advance_max.max(advance);
            let raw = encode_static_glyph(&outline)?;
            let start = glyf.len();
            offsets.push(start as u32);
            glyf.extend_from_slice(&raw);
            if glyf.len() % 2 != 0 {
                glyf.push(0);
            }
            let lsb = if raw.is_empty() {
                0
            } else {
                i16::from_be_bytes([raw[2], raw[3]])
            };
            hmtx.extend_from_slice(&advance.to_be_bytes());
            hmtx.extend_from_slice(&lsb.to_be_bytes());
            if !raw.is_empty() {
                let x_min = i16::from_be_bytes([raw[2], raw[3]]);
                let y_min = i16::from_be_bytes([raw[4], raw[5]]);
                let x_max = i16::from_be_bytes([raw[6], raw[7]]);
                let y_max = i16::from_be_bytes([raw[8], raw[9]]);
                font_bbox[0] = font_bbox[0].min(x_min);
                font_bbox[1] = font_bbox[1].min(y_min);
                font_bbox[2] = font_bbox[2].max(x_max);
                font_bbox[3] = font_bbox[3].max(y_max);
                any_bbox = true;
                let width = i32::from(x_max) - i32::from(x_min);
                let extent = i32::from(lsb) + width;
                let rsb = i16::try_from(i32::from(advance) - extent)
                    .map_err(|_| "variable font static instance side bearing out of range")?;
                let extent = i16::try_from(extent)
                    .map_err(|_| "variable font static instance glyph extent out of range")?;
                min_lsb = min_lsb.min(lsb);
                min_rsb = min_rsb.min(rsb);
                max_extent = max_extent.max(extent);
                let points = u16::try_from(
                    outline
                        .contours
                        .iter()
                        .map(|contour| contour.points.len())
                        .sum::<usize>(),
                )
                .map_err(|_| "variable font static instance point count out of range")?;
                let contours = u16::try_from(outline.contours.len())
                    .map_err(|_| "variable font static instance contour count out of range")?;
                max_points = max_points.max(points);
                max_contours = max_contours.max(contours);
            }
        }
        offsets.push(glyf.len() as u32);
        if glyf.is_empty() {
            return Err("variable font static instance has no glyph data".into());
        }
        if !any_bbox {
            font_bbox = [0, 0, 0, 0];
        }
        let long_loca = glyf.len() > usize::from(u16::MAX) * 2;
        let mut loca = Vec::with_capacity(offsets.len() * if long_loca { 4 } else { 2 });
        for offset in offsets {
            if long_loca {
                loca.extend_from_slice(&offset.to_be_bytes());
            } else {
                loca.extend_from_slice(&((offset / 2) as u16).to_be_bytes());
            }
        }
        let count = retained.len() as u16;
        let mut head = head_source[..54].to_vec();
        head[8..12].fill(0);
        head[16] |= 0x0002;
        for (index, value) in font_bbox.iter().enumerate() {
            head[36 + 2 * index..38 + 2 * index].copy_from_slice(&value.to_be_bytes());
        }
        head[50..52].copy_from_slice(&u16::from(long_loca).to_be_bytes());
        let mut hhea = hhea_source[..36].to_vec();
        hhea[4..6].copy_from_slice(&font.ascender().to_be_bytes());
        hhea[6..8].copy_from_slice(&font.descender().to_be_bytes());
        hhea[8..10].copy_from_slice(&font.line_gap().to_be_bytes());
        hhea[10..12].copy_from_slice(&advance_max.to_be_bytes());
        if any_bbox {
            hhea[12..14].copy_from_slice(&min_lsb.to_be_bytes());
            hhea[14..16].copy_from_slice(&min_rsb.to_be_bytes());
            hhea[16..18].copy_from_slice(&max_extent.to_be_bytes());
        }
        hhea[18..20].copy_from_slice(&font.caret_slope_rise().to_be_bytes());
        hhea[20..22].copy_from_slice(&font.caret_slope_run().to_be_bytes());
        hhea[22..24].copy_from_slice(&font.caret_offset().to_be_bytes());
        hhea[34..36].copy_from_slice(&count.to_be_bytes());
        let mut maxp = maxp_source[..32].to_vec();
        if u32_at(&maxp, 0) != Some(0x0001_0000) {
            return Err("variable font requires a TrueType maxp 1.0 table".into());
        }
        let zones = [maxp_source[14], maxp_source[15]];
        maxp[4..6].copy_from_slice(&count.to_be_bytes());
        maxp[6..8].copy_from_slice(&max_points.to_be_bytes());
        maxp[8..10].copy_from_slice(&max_contours.to_be_bytes());
        maxp[10..32].fill(0);
        maxp[14..16].copy_from_slice(&zones);
        let mut post = post_source[..32].to_vec();
        post[..4].copy_from_slice(&0x0003_0000_u32.to_be_bytes());
        post[8..10].copy_from_slice(&font.underline_position().to_be_bytes());
        post[10..12].copy_from_slice(&font.underline_thickness().to_be_bytes());
        let mut seed = Vec::new();
        for value in font.variation_coordinates() {
            seed.extend_from_slice(&value.to_bits().to_be_bytes());
        }
        let name = subset_name_seed(font.postscript_name(), head_source, &retained, &seed);
        let mut tables: SubsetTables<'_> = BTreeMap::new();
        tables.insert(*b"glyf", glyf.into());
        tables.insert(*b"head", Cow::Owned(head));
        tables.insert(*b"hhea", hhea.into());
        tables.insert(*b"hmtx", hmtx.into());
        tables.insert(*b"loca", loca.into());
        tables.insert(*b"maxp", maxp.into());
        tables.insert(*b"post", post.into());
        if let Some(data) = original.get(b"OS/2") {
            let mut os2 = data.to_vec();
            if os2.len() >= 30 {
                let fields = [
                    (10, font.subscript_x_size()),
                    (12, font.subscript_y_size()),
                    (14, font.subscript_x_offset()),
                    (16, font.subscript_y_offset()),
                    (18, font.superscript_x_size()),
                    (20, font.superscript_y_size()),
                    (22, font.superscript_x_offset()),
                    (24, font.superscript_y_offset()),
                    (26, font.strikeout_size()),
                    (28, font.strikeout_position()),
                ];
                for (offset, value) in fields {
                    os2[offset..offset + 2].copy_from_slice(&value.to_be_bytes());
                }
            }
            if os2.len() >= 78 {
                os2[68..70].copy_from_slice(&font.ascender().to_be_bytes());
                os2[70..72].copy_from_slice(&font.descender().to_be_bytes());
                os2[72..74].copy_from_slice(&font.line_gap().to_be_bytes());
                os2[74..76].copy_from_slice(&font.clipping_ascent().to_be_bytes());
                os2[76..78].copy_from_slice(&font.clipping_descent().to_be_bytes());
            }
            if u16_at(&os2, 0).is_some_and(|version| version >= 2) && os2.len() >= 90 {
                if let Some(height) = font.x_height() {
                    os2[86..88].copy_from_slice(&height.to_be_bytes());
                }
                os2[88..90].copy_from_slice(&font.cap_height().to_be_bytes());
            }
            tables.insert(*b"OS/2", Cow::Owned(os2));
        }
        tables.insert(
            *b"name",
            Cow::Owned(
                subset_name_table(name_source, &name)
                    .ok_or("variable font name table lacks a subsettable name record")?,
            ),
        );
        let data = write_sfnt(&tables, usize::MAX)
            .ok_or("variable font static instance serialization failed")?;
        Ok(Self {
            data,
            name,
            glyph_ids,
        })
    }

    fn build(font: &Font<'_>, roots: impl Iterator<Item = u16>) -> Option<Self> {
        let mut roots = roots.peekable();
        roots.peek()?;
        let original = source_tables(font.data())?;
        let permissions = u16_at(original.get(b"OS/2")?, 8)?;
        if permissions & NO_SUBSETTING != 0 || font.postscript_name().len() > 56 {
            return None;
        }
        let source = GlyphSource::new(&original, font.glyph_count())?;
        let missing_glyph = 0;
        font.outline(missing_glyph).ok()?;
        let (retained, glyph_ids) = source.closure(std::iter::once(missing_glyph).chain(roots))?;
        if retained.len() == source.count {
            return None;
        }

        let name = subset_name(font.postscript_name(), source.head, &retained);
        let mut tables = source.rebuild(&retained, &glyph_ids)?;
        tables.insert(
            *b"name",
            subset_name_table(original.get(b"name")?, &name)?.into(),
        );
        let mut post = original.get(b"post")?.get(..32)?.to_vec();
        post[..4].copy_from_slice(&0x0003_0000_u32.to_be_bytes());
        tables.insert(*b"post", post.into());

        for tag in COPIED {
            if let Some(&data) = original.get(tag) {
                tables.insert(*tag, data.into());
            }
        }
        if let Some(data) = original.get(b"LTSH") {
            tables.insert(*b"LTSH", subset_ltsh(data, source.count, &retained)?.into());
        }
        if let Some(data) = original.get(b"hdmx") {
            tables.insert(*b"hdmx", subset_hdmx(data, source.count, &retained)?.into());
        }

        let data = write_sfnt(&tables, font.data().len().checked_sub(PDF_NAME_GROWTH)?)?;
        Some(Self {
            data,
            name,
            glyph_ids,
        })
    }
}

fn source_tables(data: &[u8]) -> Option<Tables<'_>> {
    if u32_at(data, 0)? != TRUETYPE {
        return None;
    }
    let count = usize::from(u16_at(data, 4)?);
    let mut tables = BTreeMap::new();
    for record in data.get(12..12 + 16 * count)?.chunks_exact(16) {
        let tag = bytes_at(record, 0)?;
        if !COPIED.contains(&tag) && !REBUILT.contains(&tag) && !OMITTED.contains(&tag) {
            // A table with an alternate outline or unknown glyph references
            // can affect rendering when its GIDs are changed.
            return None;
        }
        let start = u32_at(record, 8)? as usize;
        let length = u32_at(record, 12)? as usize;
        let table = data.get(start..start.checked_add(length)?)?;
        if tables.insert(tag, table).is_some() {
            return None;
        }
    }
    Some(tables)
}

fn raw_tables(data: &[u8]) -> Result<Tables<'_>, String> {
    if u32_at(data, 0) != Some(TRUETYPE) {
        return Err("variable font is not a TrueType sfnt".into());
    }
    let count = usize::from(u16_at(data, 4).ok_or("truncated sfnt directory")?);
    let directory = data
        .get(12..12 + 16 * count)
        .ok_or("truncated sfnt directory")?;
    let mut tables = BTreeMap::new();
    for record in directory.chunks_exact(16) {
        let tag = bytes_at(record, 0).ok_or("truncated sfnt table tag")?;
        let start = u32_at(record, 8).ok_or("truncated sfnt table offset")? as usize;
        let length = u32_at(record, 12).ok_or("truncated sfnt table length")? as usize;
        let table = data
            .get(
                start
                    ..start
                        .checked_add(length)
                        .ok_or("sfnt table range overflow")?,
            )
            .ok_or("sfnt table outside font")?;
        if tables.insert(tag, table).is_some() {
            return Err("duplicate sfnt table".into());
        }
    }
    Ok(tables)
}

fn encode_static_glyph(outline: &latech_core::GlyphOutline) -> Result<Vec<u8>, String> {
    let mut points = Vec::new();
    let mut ends = Vec::new();
    for contour in &outline.contours {
        if contour.points.is_empty() {
            continue;
        }
        for point in &contour.points {
            let x = point.x.round();
            let y = point.y.round();
            if !(-32768.0..=32767.0).contains(&x) || !(-32768.0..=32767.0).contains(&y) {
                return Err("variable font static instance glyph coordinate out of range".into());
            }
            points.push((x as i32, y as i32, point.on_curve));
        }
        ends.push(
            u16::try_from(points.len() - 1)
                .map_err(|_| "variable font static instance point limit exceeded")?,
        );
    }
    if points.is_empty() {
        return Ok(Vec::new());
    }
    let x_min = points.iter().map(|point| point.0).min().expect("points");
    let y_min = points.iter().map(|point| point.1).min().expect("points");
    let x_max = points.iter().map(|point| point.0).max().expect("points");
    let y_max = points.iter().map(|point| point.1).max().expect("points");
    let mut output = Vec::new();
    output.extend_from_slice(
        &i16::try_from(ends.len())
            .expect("contour limit")
            .to_be_bytes(),
    );
    for value in [x_min, y_min, x_max, y_max] {
        output.extend_from_slice(&(value as i16).to_be_bytes());
    }
    for end in &ends {
        output.extend_from_slice(&end.to_be_bytes());
    }
    output.extend_from_slice(&0_u16.to_be_bytes());
    for &(_, _, on_curve) in &points {
        output.push(u8::from(on_curve));
    }
    let mut previous = 0_i32;
    for &(x, _, _) in &points {
        let delta = x - previous;
        let delta = i16::try_from(delta)
            .map_err(|_| "variable font static instance x delta out of range")?;
        output.extend_from_slice(&delta.to_be_bytes());
        previous = x;
    }
    let mut previous = 0_i32;
    for &(_, y, _) in &points {
        let delta = y - previous;
        let delta = i16::try_from(delta)
            .map_err(|_| "variable font static instance y delta out of range")?;
        output.extend_from_slice(&delta.to_be_bytes());
        previous = y;
    }
    Ok(output)
}

struct GlyphSource<'a> {
    count: usize,
    glyf: &'a [u8],
    loca: &'a [u8],
    head: &'a [u8],
    hhea: &'a [u8],
    hmtx: &'a [u8],
    maxp: &'a [u8],
    long_loca: bool,
    metric_count: usize,
}

impl<'a> GlyphSource<'a> {
    fn new(tables: &Tables<'a>, count: u16) -> Option<Self> {
        let head = tables.get(b"head")?.get(..54)?;
        let hhea = tables.get(b"hhea")?.get(..36)?;
        let maxp = tables.get(b"maxp")?.get(..32)?;
        if u32_at(head, 12)? != 0x5F0F_3CF5 || u32_at(maxp, 0)? != TRUETYPE {
            return None;
        }
        Some(Self {
            count: usize::from(count),
            glyf: tables.get(b"glyf")?,
            loca: tables.get(b"loca")?,
            head,
            hhea,
            hmtx: tables.get(b"hmtx")?,
            maxp,
            long_loca: u16_at(head, 50)? == 1,
            metric_count: usize::from(u16_at(hhea, 34)?),
        })
    }

    fn glyph(&self, id: u16) -> Option<&'a [u8]> {
        let offset = |index| {
            if self.long_loca {
                u32_at(self.loca, index * 4).map(|value| value as usize)
            } else {
                u16_at(self.loca, index * 2).map(|value| usize::from(value) * 2)
            }
        };
        let index = usize::from(id);
        self.glyf.get(offset(index)?..offset(index + 1)?)
    }

    fn metrics(&self, id: u16) -> Option<(u16, i16)> {
        let index = usize::from(id);
        let advance = u16_at(self.hmtx, 4 * index.min(self.metric_count - 1))?;
        let bearing = if index < self.metric_count {
            4 * index + 2
        } else {
            4 * self.metric_count + 2 * (index - self.metric_count)
        };
        Some((advance, i16::from_be_bytes(bytes_at(self.hmtx, bearing)?)))
    }

    fn closure(&self, roots: impl Iterator<Item = u16>) -> Option<(Vec<u16>, Vec<u16>)> {
        let mut pending = roots.collect::<Vec<_>>();
        let mut seen = vec![false; self.count];
        while let Some(id) = pending.pop() {
            if !std::mem::replace(seen.get_mut(usize::from(id))?, true) {
                components(self.glyph(id)?, |_, child| pending.push(child))?;
            }
        }

        let mut retained = Vec::new();
        let mut glyph_ids = vec![UNMAPPED; self.count];
        for (original, retained_here) in seen.into_iter().enumerate() {
            if retained_here {
                glyph_ids[original] = retained.len() as u16;
                retained.push(original as u16);
            }
        }
        Some((retained, glyph_ids))
    }

    fn rebuild(&self, retained: &[u16], glyph_ids: &[u16]) -> Option<SubsetTables<'a>> {
        let count = retained.len() as u16;
        let mut offsets = Vec::with_capacity(retained.len() + 1);
        let mut glyf = Vec::new();
        let mut hmtx = Vec::with_capacity(retained.len() * 4);
        let mut advance_max = 0;
        let mut horizontal_extents = None;
        for &id in retained {
            let raw = self.glyph(id)?;
            let start = glyf.len();
            offsets.push(u32::try_from(start).ok()?);
            glyf.extend_from_slice(raw);
            components(raw, |offset, child| {
                let remapped = glyph_ids[usize::from(child)];
                debug_assert_ne!(remapped, UNMAPPED);
                glyf[start + offset..start + offset + 2].copy_from_slice(&remapped.to_be_bytes());
            })?;
            if !glyf.len().is_multiple_of(2) {
                glyf.push(0);
            }

            let (advance, lsb) = self.metrics(id)?;
            hmtx.extend_from_slice(&advance.to_be_bytes());
            hmtx.extend_from_slice(&lsb.to_be_bytes());
            advance_max = advance_max.max(advance);
            if !raw.is_empty() && u16_at(raw, 0)? != 0 {
                let x_min = i16::from_be_bytes(bytes_at(raw, 2)?);
                let x_max = i16::from_be_bytes(bytes_at(raw, 6)?);
                let glyph_width = i32::from(x_max) - i32::from(x_min);
                HorizontalExtents::include(&mut horizontal_extents, glyph_width, advance, lsb)?;
            }
        }
        if glyf.is_empty() {
            return None;
        }
        offsets.push(u32::try_from(glyf.len()).ok()?);
        let long_loca = glyf.len() > usize::from(u16::MAX) * 2;
        let mut loca = Vec::with_capacity(offsets.len() * if long_loca { 4 } else { 2 });
        for offset in offsets {
            if long_loca {
                loca.extend_from_slice(&offset.to_be_bytes());
            } else {
                loca.extend_from_slice(&((offset / 2) as u16).to_be_bytes());
            }
        }

        // Some PDF rasterizers use the source bounds when scaling hinted glyphs.
        let mut head = self.head.to_vec();
        head[8..12].fill(0);
        head[50..52].copy_from_slice(&u16::from(long_loca).to_be_bytes());
        let mut hhea = self.hhea.to_vec();
        hhea[10..12].copy_from_slice(&advance_max.to_be_bytes());
        hhea[34..36].copy_from_slice(&count.to_be_bytes());
        horizontal_extents.unwrap_or_default().write(&mut hhea);
        let mut maxp = self.maxp.to_vec();
        // Removing glyphs leaves the original interpreter limits as upper bounds.
        maxp[4..6].copy_from_slice(&count.to_be_bytes());

        Some(BTreeMap::from([
            (*b"glyf", glyf.into()),
            (*b"head", head.into()),
            (*b"hhea", hhea.into()),
            (*b"hmtx", hmtx.into()),
            (*b"loca", loca.into()),
            (*b"maxp", maxp.into()),
        ]))
    }
}

#[derive(Default)]
struct HorizontalExtents {
    min_lsb: i16,
    min_rsb: i16,
    max_extent: i16,
}

impl HorizontalExtents {
    fn include(state: &mut Option<Self>, glyph_width: i32, advance: u16, lsb: i16) -> Option<()> {
        let extent = i32::from(lsb) + glyph_width;
        let rsb = i16::try_from(i32::from(advance) - extent).ok()?;
        let extent = i16::try_from(extent).ok()?;
        let combined = state.get_or_insert(Self {
            min_lsb: lsb,
            min_rsb: rsb,
            max_extent: extent,
        });
        combined.min_lsb = combined.min_lsb.min(lsb);
        combined.min_rsb = combined.min_rsb.min(rsb);
        combined.max_extent = combined.max_extent.max(extent);
        Some(())
    }

    fn write(self, hhea: &mut [u8]) {
        for (field, value) in
            hhea[12..18]
                .chunks_exact_mut(2)
                .zip([self.min_lsb, self.min_rsb, self.max_extent])
        {
            field.copy_from_slice(&value.to_be_bytes());
        }
    }
}

fn components(glyph: &[u8], mut visit: impl FnMut(usize, u16)) -> Option<()> {
    if glyph.is_empty() || i16::from_be_bytes(bytes_at(glyph, 0)?) >= 0 {
        return Some(());
    }
    let mut start = 10;
    loop {
        let flags = u16_at(glyph, start)?;
        visit(start + 2, u16_at(glyph, start + 2)?);
        if flags & 0x0020 == 0 {
            return Some(());
        }
        let arguments = if flags & 0x0001 == 0 { 2 } else { 4 };
        let transform = match flags & 0x00C8 {
            0x0000 => 0,
            0x0008 => 2,
            0x0040 => 4,
            0x0080 => 8,
            _ => return None,
        };
        start += 4 + arguments + transform;
    }
}

fn subset_name(original_name: &str, head: &[u8], retained: &[u16]) -> String {
    subset_name_seed(original_name, head, retained, &[])
}

fn subset_name_seed(original_name: &str, head: &[u8], retained: &[u16], extra: &[u8]) -> String {
    let mut seed = Vec::with_capacity(12 + original_name.len() + 2 * retained.len() + extra.len());
    seed.extend_from_slice(&head[..12]);
    seed.extend_from_slice(original_name.as_bytes());
    for id in retained {
        seed.extend_from_slice(&id.to_be_bytes());
    }
    seed.extend_from_slice(extra);
    let mut hash = u128::from_le_bytes(super::file_identifier(&seed));
    let mut tag = [b'A'; 6];
    for letter in &mut tag {
        *letter += (hash % 26) as u8;
        hash /= 26;
    }
    let tag = std::str::from_utf8(&tag).expect("subset tag is ASCII");
    format!("{tag}+{original_name}")
}

fn subset_name_table(data: &[u8], name: &str) -> Option<Vec<u8>> {
    let count = usize::from(u16_at(data, 2)?);
    let storage = usize::from(u16_at(data, 4)?);
    let end = 6 + 12 * count;
    if end > storage {
        return None;
    }
    let offset = u16::try_from(data.len().checked_sub(storage)?).ok()?;
    let unicode_offset = offset.checked_add(name.len() as u16)?;
    let mut subset = data.to_vec();
    let mut found = false;
    for record in subset.get_mut(6..end)?.chunks_exact_mut(12) {
        if u16_at(record, 6)? != 6 {
            continue;
        }
        let (string_offset, length) = match (u16_at(record, 0)?, u16_at(record, 2)?) {
            (1, 0) => (offset, name.len() as u16),
            (0 | 3, _) => (unicode_offset, (name.len() * 2) as u16),
            _ => return None,
        };
        record[8..10].copy_from_slice(&length.to_be_bytes());
        record[10..12].copy_from_slice(&string_offset.to_be_bytes());
        found = true;
    }
    if !found {
        return None;
    }
    subset.extend_from_slice(name.as_bytes());
    subset.extend(name.encode_utf16().flat_map(u16::to_be_bytes));
    Some(subset)
}

fn subset_ltsh(data: &[u8], source_count: usize, retained: &[u16]) -> Option<Vec<u8>> {
    if u16_at(data, 0)? != 0 || usize::from(u16_at(data, 2)?) != source_count {
        return None;
    }
    let sizes = data.get(4..4 + source_count)?;
    let mut output = Vec::with_capacity(4 + retained.len());
    output.extend_from_slice(&[0, 0]);
    output.extend_from_slice(&(retained.len() as u16).to_be_bytes());
    output.extend(retained.iter().map(|&id| sizes[usize::from(id)]));
    Some(output)
}

fn subset_hdmx(data: &[u8], source_count: usize, retained: &[u16]) -> Option<Vec<u8>> {
    let count = usize::from(u16_at(data, 2)?);
    let original_size = u32_at(data, 4)? as usize;
    if u16_at(data, 0)? != 0 || original_size < 2 + source_count || !original_size.is_multiple_of(4)
    {
        return None;
    }
    let source_end = 8_usize.checked_add(original_size.checked_mul(count)?)?;
    let records = data.get(8..source_end)?.chunks_exact(original_size);
    let size = (2 + retained.len()).next_multiple_of(4);
    let mut output = Vec::with_capacity(8 + size * count);
    output.extend_from_slice(&data[..4]);
    output.extend_from_slice(&(size as u32).to_be_bytes());
    for record in records {
        let start = output.len();
        output.extend_from_slice(&[record[0], 0]);
        output.extend(retained.iter().map(|&id| record[2 + usize::from(id)]));
        output[start + 1] = *output[start + 2..].iter().max()?;
        output.resize(start + size, 0);
    }
    Some(output)
}

fn write_sfnt(tables: &SubsetTables<'_>, original_size: usize) -> Option<Vec<u8>> {
    let count = tables.len() as u16;
    let directory_size = 12 + 16 * usize::from(count);
    let size = tables.values().try_fold(directory_size, |size, data| {
        size.checked_add(data.len().checked_add(3)? & !3)
    })?;
    if size >= original_size || u32::try_from(size).is_err() {
        return None;
    }
    let entry_selector = count.ilog2() as u16;
    let search_range = 16 << entry_selector;
    let mut output = Vec::with_capacity(size);
    output.extend_from_slice(&TRUETYPE.to_be_bytes());
    for field in [
        count,
        search_range,
        entry_selector,
        16 * count - search_range,
    ] {
        output.extend_from_slice(&field.to_be_bytes());
    }
    output.resize(directory_size, 0);

    let mut table_sum = 0_u32;
    let mut checksum_adjustment = 0;
    for (index, (tag, data)) in tables.iter().enumerate() {
        let offset = output.len();
        let record = 12 + 16 * index;
        let sum = checksum(data);
        table_sum = table_sum.wrapping_add(sum);
        output[record..record + 4].copy_from_slice(tag);
        output[record + 4..record + 8].copy_from_slice(&sum.to_be_bytes());
        output[record + 8..record + 12].copy_from_slice(&(offset as u32).to_be_bytes());
        output[record + 12..record + 16].copy_from_slice(&(data.len() as u32).to_be_bytes());
        output.extend_from_slice(data);
        output.resize(output.len().next_multiple_of(4), 0);
        if tag == b"head" {
            checksum_adjustment = offset + 8;
        }
    }
    let sum = checksum(&output[..directory_size]).wrapping_add(table_sum);
    output[checksum_adjustment..checksum_adjustment + 4]
        .copy_from_slice(&0xB1B0_AFBA_u32.wrapping_sub(sum).to_be_bytes());
    Some(output)
}

fn bytes_at<const N: usize>(data: &[u8], offset: usize) -> Option<[u8; N]> {
    data.get(offset..offset.checked_add(N)?)?.try_into().ok()
}

fn u16_at(data: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_be_bytes(bytes_at(data, offset)?))
}

fn u32_at(data: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes_at(data, offset)?))
}

fn checksum(data: &[u8]) -> u32 {
    let (words, remainder) = data.as_chunks::<4>();
    let mut last = [0; 4];
    last[..remainder.len()].copy_from_slice(remainder);
    words.iter().fold(u32::from_be_bytes(last), |sum, &word| {
        sum.wrapping_add(u32::from_be_bytes(word))
    })
}

#[cfg(test)]
mod tests {
    #[allow(dead_code)]
    mod support {
        include!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../latech-core/tests/support/variable_font.rs"
        ));
    }

    use latech_core::Font;

    #[test]
    fn variable_static_subset_rebuilds_glyf_metrics_and_drops_variation_tables() {
        let bytes = support::build_font(true, false);
        let font = Font::parse(&bytes).unwrap();
        let bold = font.with_named_instance("Bold").unwrap();
        let subset = super::Subset::build_variable(&bold, [1_u16, 2].into_iter()).unwrap();
        let tables = super::raw_tables(&subset.data).unwrap();
        for tag in [
            b"fvar", b"gvar", b"HVAR", b"cvar", b"fpgm", b"prep", b"cvt ",
        ] {
            assert!(!tables.contains_key(tag), "unexpected table {tag:?}");
        }
        assert_eq!(subset.glyph_ids, vec![0, 1, 2, super::UNMAPPED]);
        let hmtx = tables.get(b"hmtx").unwrap();
        let advances: Vec<u16> = hmtx
            .chunks_exact(4)
            .map(|record| u16::from_be_bytes([record[0], record[1]]))
            .collect();
        assert_eq!(advances, vec![500, 540, 570]);
        let glyf = tables.get(b"glyf").unwrap();
        let loca = tables.get(b"loca").unwrap();
        let head = tables.get(b"head").unwrap();
        let long_loca = i16::from_be_bytes([head[50], head[51]]) == 1;
        let glyph_offset = |index: usize| {
            if long_loca {
                u32::from_be_bytes(loca[4 * index..4 * index + 4].try_into().unwrap()) as usize
            } else {
                u16::from_be_bytes([loca[2 * index], loca[2 * index + 1]]) as usize * 2
            }
        };
        let glyph1 = &glyf[glyph_offset(1)..glyph_offset(2)];
        assert_eq!(i16::from_be_bytes([glyph1[0], glyph1[1]]), 1);
        for (offset, expected) in [(2, 106_i16), (4, -12), (6, 530), (8, 724)] {
            assert_eq!(
                i16::from_be_bytes([glyph1[offset], glyph1[offset + 1]]),
                expected
            );
        }
        let roots_only = super::Subset::build_variable(&bold, [2_u16].into_iter()).unwrap();
        assert_eq!(
            roots_only.glyph_ids,
            vec![0, super::UNMAPPED, 1, super::UNMAPPED]
        );
        let tables = super::raw_tables(&roots_only.data).unwrap();
        let hmtx = tables.get(b"hmtx").unwrap();
        let advances: Vec<u16> = hmtx
            .chunks_exact(4)
            .map(|record| u16::from_be_bytes([record[0], record[1]]))
            .collect();
        assert_eq!(advances, vec![500, 570]);
    }
}
