//! Native styled paragraph, table and mathematical box layout.
use crate::article_parse::{Align, Block, Config, copy_runs, parse};
use crate::content::{Content, Style};
use crate::{CompileError, Font, Origin, RgbColor, SourceMap, SourceRun, Span};

#[derive(Debug)]
pub struct Document<'font> {
    pub(crate) paint_face: PaintFace<'font>,
    pub pages: Vec<Page>,
    pub font_size: f32,
    pub page_width: f32,
    pub page_height: f32,
    pub source_map: SourceMap,
}
pub(crate) struct PaintFace<'font>(pub(crate) &'font [u8]);

impl std::fmt::Debug for PaintFace<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PaintFace")
            .field("bytes", &self.0.len())
            .finish()
    }
}

impl Document<'_> {
    /// Check that physical glyph IDs and metrics refer to this font program.
    pub fn matches_paint_font(&self, font: &Font<'_>) -> bool {
        std::ptr::eq(self.paint_face.0, font.data()) || self.paint_face.0 == font.data()
    }
}

#[derive(Debug, Default)]
pub struct Page {
    pub lines: Vec<Line>,
    pub rules: Vec<Rule>,
}
#[derive(Debug, Clone, Copy)]
pub struct Rule {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub color: Option<RgbColor>,
}
#[derive(Debug)]
pub struct TextRun {
    pub range: Span,
    /// A physical glyph from the document's paint face. Consecutive glyphs
    /// with the same range represent one character's assembled outline; a lone
    /// run with a multi-character range is a GSUB ligature.
    pub glyph_id: Option<u16>,
    pub x: f32,
    pub y: f32,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub x_scale: f32,
    pub y_scale: f32,
    pub color: Option<RgbColor>,
}
#[derive(Debug)]
pub struct Line {
    pub x: f32,
    pub y: f32,
    pub text: String,
    pub extra_space: f32,
    pub sources: Vec<SourceRun>,
    /// True when only the explicit runs/rules are visible. A phantom or native
    /// composite may contain source text while having no visible glyph runs.
    pub positioned: bool,
    /// Positioned runs. Ordinary unpositioned lines use the single-style fast path.
    pub runs: Vec<TextRun>,
    pub rules: Vec<Rule>,
    pub height: f32,
    pub depth: f32,
}
impl Line {
    pub fn origin_at(&self, offset: usize) -> Option<Origin> {
        let c = self.text.get(offset..)?.chars().next()?;
        let index = self.sources.partition_point(|run| run.output.end <= offset);
        let run = self.sources.get(index)?;
        let mut origin = run.origin_at(offset)?;
        if run.linear {
            origin.span.end = origin.span.start + c.len_utf8();
        }
        Some(origin)
    }
}
fn style_at(content: &Content, offset: usize) -> Style {
    let index = content
        .styles
        .partition_point(|run| run.range.end <= offset);
    content
        .styles
        .get(index)
        .filter(|run| run.range.start <= offset)
        .map_or_else(Style::default, |run| run.style)
}
struct PlacedGlyph {
    byte_start: usize,
    byte_len: usize,
    x: f32,
    y: f32,
    glyph_id: Option<u16>,
}

struct TextLayout {
    glyphs: Vec<PlacedGlyph>,
    width: f32,
    adjusted: bool,
}

fn text_chunk_end(content: &Content, start: usize, limit: usize, style: Style) -> usize {
    let mut cursor = start;
    while cursor < limit {
        if content.math.iter().any(|math| math.range.start == cursor)
            || style_at(content, cursor) != style
        {
            break;
        }
        let character = content.text[cursor..]
            .chars()
            .next()
            .expect("character exists");
        cursor += character.len_utf8();
    }
    cursor
}

fn layout_text(text: &str, style: Style, size: f32, font: &Font<'_>) -> TextLayout {
    let shaped = font.shape_text(text);
    let scale = size * style.scale / f32::from(font.units_per_em());
    let mut glyphs = Vec::with_capacity(shaped.glyphs.len());
    let mut pen = 0_i64;
    let mut covered = vec![false; text.len()];
    for shaped_glyph in &shaped.glyphs {
        debug_assert!(shaped_glyph.byte_len > 0);
        let end = shaped_glyph.byte_start + shaped_glyph.byte_len;
        debug_assert!(end <= text.len());
        debug_assert!(text.is_char_boundary(shaped_glyph.byte_start));
        debug_assert!(text.is_char_boundary(end));
        covered[shaped_glyph.byte_start..end].fill(true);
        glyphs.push(PlacedGlyph {
            byte_start: shaped_glyph.byte_start,
            byte_len: shaped_glyph.byte_len,
            x: (pen + shaped_glyph.x_offset) as f32 * scale,
            y: shaped_glyph.y_offset as f32 * scale,
            glyph_id: shaped_glyph.glyph_id,
        });
        pen += shaped_glyph.advance;
    }
    debug_assert!(covered.iter().all(|&covered| covered));
    debug_assert_eq!(pen, shaped.width);
    TextLayout {
        glyphs,
        width: shaped.width as f32 * scale,
        adjusted: shaped.adjusted,
    }
}

fn width(content: &Content, range: Span, size: f32, font: &Font<'_>) -> f32 {
    if content.math.is_empty()
        && content.styles.len() <= 1
        && !font.has_pair_kerning()
        && !font.has_gsub_shaping()
        && !font.has_mark_positioning()
    {
        let scale = content.styles.first().map_or(1.0, |run| run.style.scale);
        let units: u64 = content.text[range.start..range.end]
            .chars()
            .map(|c| u64::from(font.glyph(c).expect("frontend validated glyph").advance))
            .sum();
        return units as f32 * size * scale / f32::from(font.units_per_em());
    }
    let mut x = 0.0;
    let mut cursor = range.start;
    while cursor < range.end {
        let math_index = content
            .math
            .partition_point(|math| math.range.end <= cursor);
        if let Some(math) = content.math.get(math_index)
            && math.range.start == cursor
        {
            x += math.value.width * size;
            cursor = math.range.end;
            continue;
        }
        let style = style_at(content, cursor);
        let end = text_chunk_end(content, cursor, range.end, style);
        x += layout_text(&content.text[cursor..end], style, size, font).width;
        cursor = end;
    }
    x
}
fn display_line(
    content: &Content,
    range: Span,
    x: f32,
    extra: f32,
    size: f32,
    font: &Font<'_>,
) -> Line {
    let text = content.text[range.start..range.end].to_owned();
    let mut source_cursor = content
        .sources
        .partition_point(|run| run.output.end <= range.start);
    let sources = copy_runs(&content.sources, range, 0, &mut source_cursor);
    let plain = content.math.is_empty()
        && content.styles.len() == 1
        && content.styles[0].style == Style::default();
    let mut line = Line {
        x,
        y: 0.0,
        text,
        extra_space: extra,
        sources,
        positioned: !plain,
        runs: Vec::new(),
        rules: Vec::new(),
        height: size * 0.9,
        depth: size * 0.25,
    };
    let mut cursor = range.start;
    let mut pen = 0.0;
    let mut adjusted = false;
    while cursor < range.end {
        let math_index = content
            .math
            .partition_point(|math| math.range.end <= cursor);
        if let Some(math) = content.math.get(math_index)
            && math.range.start == cursor
        {
            for piece in &math.value.pieces {
                line.runs.push(TextRun {
                    glyph_id: Some(piece.glyph_id),
                    range: Span {
                        start: cursor - range.start + piece.range.start,
                        end: cursor - range.start + piece.range.end,
                    },
                    x: pen + piece.x * size,
                    y: piece.y * size,
                    size: piece.size * size,
                    bold: piece.bold,
                    italic: piece.italic,
                    x_scale: piece.x_scale,
                    y_scale: piece.y_scale,
                    color: piece.color,
                });
            }
            for rule in &math.value.rules {
                line.rules.push(Rule {
                    x: pen + rule.x * size,
                    y: rule.y * size,
                    width: rule.width * size,
                    height: (size * rule.height).max(0.02),
                    color: rule.color,
                });
            }
            line.height = line.height.max(math.value.height * size);
            line.depth = line.depth.max(math.value.depth * size);
            pen += math.value.width * size;
            cursor = math.range.end;
            continue;
        }
        let style = style_at(content, cursor);
        let start = cursor;
        let end = text_chunk_end(content, cursor, range.end, style);
        let chunk = &content.text[start..end];
        let layout = layout_text(chunk, style, size, font);
        let run_size = size * style.scale;
        if layout.adjusted {
            adjusted = true;
            let mut spaces_before = 0_usize;
            for placed in &layout.glyphs {
                let run_start = start + placed.byte_start;
                line.runs.push(TextRun {
                    glyph_id: placed.glyph_id,
                    range: Span {
                        start: run_start - range.start,
                        end: run_start + placed.byte_len - range.start,
                    },
                    x: pen + placed.x + spaces_before as f32 * extra,
                    y: placed.y,
                    size: run_size,
                    bold: style.bold,
                    italic: style.italic,
                    x_scale: 1.0,
                    y_scale: 1.0,
                    color: None,
                });
                if &chunk[placed.byte_start..placed.byte_start + placed.byte_len] == " " {
                    spaces_before += 1;
                }
            }
            pen += layout.width + spaces_before as f32 * extra;
        } else {
            let run_x = pen;
            let spaces = chunk.chars().filter(|&character| character == ' ').count();
            pen += layout.width + spaces as f32 * extra;
            line.runs.push(TextRun {
                glyph_id: None,
                range: Span {
                    start: start - range.start,
                    end: end - range.start,
                },
                x: run_x,
                y: 0.0,
                size: run_size,
                bold: style.bold,
                italic: style.italic,
                x_scale: 1.0,
                y_scale: 1.0,
                color: None,
            });
        }
        line.height = line.height.max(run_size * 0.9);
        line.depth = line.depth.max(run_size * 0.25);
        cursor = end;
    }
    if plain {
        if adjusted {
            line.positioned = true;
        } else {
            line.positioned = false;
            line.runs.clear();
        }
    }
    line
}
fn paragraph(
    content: &Content,
    config: Config,
    page_width: f32,
    base: f32,
    font: &Font<'_>,
    map: &SourceMap,
) -> Result<Vec<Line>, CompileError> {
    let size = base * config.factor;
    let left = 72.0 + config.left * base;
    let available = page_width - 144.0 - (config.left + config.right) * base;
    if available <= 0.0 {
        return Err(map.error(
            content.sources[0].origin,
            "paragraph indentation exceeds the page",
        ));
    }
    // Math is an indivisible inline box, including spaces in \\text arguments.
    let mut words = Vec::new();
    let mut offset = 0;
    let mut start = 0;
    let mut math_index = 0;
    if content.math.is_empty() {
        for word in content.text.split(' ') {
            if !word.is_empty() {
                let range = Span {
                    start: offset,
                    end: offset + word.len(),
                };
                words.push((range, width(content, range, size, font)));
            }
            offset += word.len() + 1;
        }
    } else {
        while offset < content.text.len() {
            if let Some(math) = content.math.get(math_index)
                && math.range.start == offset
            {
                offset = math.range.end;
                math_index += 1;
                continue;
            }
            let c = content.text[offset..]
                .chars()
                .next()
                .expect("character exists");
            if c == ' ' {
                if start < offset {
                    let range = Span { start, end: offset };
                    words.push((range, width(content, range, size, font)));
                }
                start = offset + 1;
            }
            offset += c.len_utf8();
        }
        if start < offset {
            let range = Span { start, end: offset };
            words.push((range, width(content, range, size, font)));
        }
    }
    let natural_space = f32::from(font.glyph(' ').expect("space glyph exists").advance) * size
        / f32::from(font.units_per_em());
    let mut result = Vec::new();
    let mut start = 0;
    while start < words.len() {
        let indent = if result.is_empty() {
            config.indent * base
        } else {
            0.0
        };
        let mut end = start;
        let mut used = 0.0;
        while end < words.len() {
            let gap = if end > start {
                let previous = words[end - 1].0.end;
                let current = words[end].0.start;
                width(
                    content,
                    Span {
                        start: previous,
                        end: current,
                    },
                    size,
                    font,
                )
            } else {
                0.0
            };
            let next = words[end].1 + gap;
            if used + next > available - indent + 0.0001 {
                break;
            }
            used += next;
            end += 1;
        }
        if end == start {
            let run = content
                .sources
                .iter()
                .find(|run| (run.output.start..run.output.end).contains(&words[start].0.start))
                .expect("word is mapped");
            return Err(map.error(
                run.origin_at(words[start].0.start).expect("word is mapped"),
                format!(
                    "word or mathematical box exceeds line width: {:?}",
                    content.text[words[start].0.start..words[start].0.end]
                        .chars()
                        .take(48)
                        .collect::<String>()
                ),
            ));
        }
        let range = Span {
            start: words[start].0.start,
            end: words[end - 1].0.end,
        };
        let spaces = end - start - 1;
        let mut extra = 0.0;
        if config.align == Align::Justify && end < words.len() && spaces > 0 {
            let value = (available - indent - used) / spaces as f32;
            if value <= natural_space * 2.0 {
                extra = value.max(0.0);
            }
        }
        let x = match config.align {
            Align::Center => left + (available - used) / 2.0,
            Align::Right => left + available - used,
            _ => left + indent,
        };
        let mut line = display_line(content, range, x, extra, size, font);
        // Different paragraph sizes must use explicit positioned runs.
        if !line.positioned && line.runs.is_empty() && config.factor != 1.0 {
            line.runs.push(TextRun {
                glyph_id: None,
                range: Span {
                    start: 0,
                    end: line.text.len(),
                },
                x: 0.0,
                y: 0.0,
                size,
                bold: false,
                italic: false,
                x_scale: 1.0,
                y_scale: 1.0,
                color: None,
            });
        }
        result.push(line);
        start = end;
    }
    Ok(result)
}
struct Layout<'f> {
    doc: Document<'f>,
    font: &'f Font<'f>,
    y: f32,
    top: f32,
    bottom: f32,
    base: f32,
    ceiling: f32,
}
impl Layout<'_> {
    fn new_page(&mut self) {
        if !self.doc.pages.last().expect("page exists").lines.is_empty()
            || !self.doc.pages.last().expect("page exists").rules.is_empty()
        {
            self.doc.pages.push(Page::default());
        }
        self.y = self.top;
        self.ceiling = self.doc.page_height - 72.0;
    }
    fn place(&mut self, mut line: Line) {
        // A tall incoming formula must clear the preceding line's descenders.
        self.y = self.y.min(self.ceiling - line.height);
        if self.y - line.depth < self.bottom {
            self.new_page();
            self.y = self.y.min(self.ceiling - line.height);
        }
        line.y = self.y;
        self.ceiling = self.y - line.depth - self.base * 0.15;
        let leading = (self.base * 1.35).max(line.height + line.depth + 0.15 * self.base);
        self.doc
            .pages
            .last_mut()
            .expect("page exists")
            .lines
            .push(line);
        self.y -= leading;
    }
    fn block(&mut self, block: Block) -> Result<(), CompileError> {
        match block {
            Block::PageBreak => self.new_page(),
            Block::Gap(em) => self.y -= em * self.base,
            Block::Paragraph { content, config } => {
                let lines = paragraph(
                    &content,
                    config,
                    self.doc.page_width,
                    self.base,
                    self.font,
                    &self.doc.source_map,
                )?;
                if let Some(line) = lines
                    .iter()
                    .find(|line| line.height + line.depth > self.doc.page_height - 144.0)
                {
                    let origin = line
                        .sources
                        .first()
                        .map_or_else(|| self.doc.source_map.main_origin(), |run| run.origin);
                    return Err(self.doc.source_map.error(
                        origin,
                        "line or mathematical box exceeds the printable page height",
                    ));
                }
                self.y -= config.before * self.base;
                if let Some(first) = lines.first() {
                    if self.y + first.height > self.doc.page_height - 72.0 {
                        self.y = self.doc.page_height - 72.0 - first.height;
                    }
                    let need = first.depth
                        + if config.keep {
                            self.base * 3.0
                        } else if lines.len() > 1 {
                            self.base * 1.35
                        } else {
                            0.0
                        };
                    if self.y - need < self.bottom {
                        self.new_page();
                        self.y = (self.doc.page_height - 72.0 - first.height).min(self.top);
                    }
                }
                for line in lines {
                    if self.y + line.height > self.doc.page_height - 72.0 {
                        self.y = self.doc.page_height - 72.0 - line.height;
                    }
                    self.place(line);
                }
                self.y -= config.after * self.base;
            }
            Block::Table {
                cells,
                columns,
                rules,
                vertical,
                origin,
                config,
            } => {
                let padding = self.base * 0.6;
                let mut widths = vec![self.base; columns.len()];
                for row in &cells {
                    for (i, cell) in row.iter().enumerate() {
                        widths[i] = widths[i].max(width(
                            cell,
                            Span {
                                start: 0,
                                end: cell.text.len(),
                            },
                            self.base,
                            self.font,
                        ));
                    }
                }
                let total: f32 = widths.iter().sum::<f32>() + padding * 2.0 * columns.len() as f32;
                if total > self.doc.page_width - 144.0 - (config.left + config.right) * self.base {
                    return Err(self
                        .doc
                        .source_map
                        .error(origin, "table exceeds the available page width"));
                }
                let math_height = cells
                    .iter()
                    .flatten()
                    .flat_map(|cell| &cell.math)
                    .map(|math| math.value.height)
                    .fold(0.9_f32, f32::max);
                let math_depth = cells
                    .iter()
                    .flatten()
                    .flat_map(|cell| &cell.math)
                    .map(|math| math.value.depth)
                    .fold(0.25_f32, f32::max);
                let row_height =
                    (self.base * 1.8).max((math_height + math_depth + 0.6) * self.base);
                let height = row_height * cells.len() as f32 + self.base * 0.5;
                if height > self.top - self.bottom {
                    return Err(self
                        .doc
                        .source_map
                        .error(origin, "table is taller than a page; split it explicitly"));
                }
                if self.y - height < self.bottom {
                    self.new_page();
                }
                let left = 72.0
                    + config.left * self.base
                    + (self.doc.page_width
                        - 144.0
                        - (config.left + config.right) * self.base
                        - total)
                        / 2.0;
                let top = self.y + self.base;
                let bottom = top - row_height * cells.len() as f32;
                self.y = top - (math_height + 0.3) * self.base;
                for index in vertical {
                    let x =
                        left + widths[..index].iter().sum::<f32>() + padding * 2.0 * index as f32;
                    self.doc
                        .pages
                        .last_mut()
                        .expect("page exists")
                        .rules
                        .push(Rule {
                            x,
                            y: bottom,
                            width: 0.4,
                            height: top - bottom,
                            color: None,
                        });
                }
                for index in rules {
                    self.doc
                        .pages
                        .last_mut()
                        .expect("page exists")
                        .rules
                        .push(Rule {
                            x: left,
                            y: top - index as f32 * row_height,
                            width: total,
                            height: 0.4,
                            color: None,
                        });
                }
                for row in cells {
                    let mut x = left;
                    for (i, cell) in row.into_iter().enumerate() {
                        let used = width(
                            &cell,
                            Span {
                                start: 0,
                                end: cell.text.len(),
                            },
                            self.base,
                            self.font,
                        );
                        let offset = match columns[i] {
                            'c' => (widths[i] - used) / 2.0,
                            'r' => widths[i] - used,
                            _ => 0.0,
                        };
                        if !cell.text.is_empty() {
                            let mut line = display_line(
                                &cell,
                                Span {
                                    start: 0,
                                    end: cell.text.len(),
                                },
                                x + padding + offset,
                                0.0,
                                self.base,
                                self.font,
                            );
                            line.y = self.y;
                            self.doc
                                .pages
                                .last_mut()
                                .expect("page exists")
                                .lines
                                .push(line);
                        }
                        x += widths[i] + padding * 2.0;
                    }
                    self.y -= row_height;
                }
                self.y -= self.base;
                self.ceiling = bottom - self.base * 0.15;
            }
        }
        Ok(())
    }
}
pub fn compile<'font>(
    source: &str,
    font: &'font Font<'font>,
) -> Result<Document<'font>, CompileError> {
    let (blocks, doc) = parse(source, font)?;
    layout(blocks, doc, font).map_err(|failure| failure.error)
}

pub fn compile_with_provider<'a, 'font>(
    source: &'a str,
    path: &str,
    font: &'font Font<'font>,
    provider: &'a mut dyn crate::InputProvider,
) -> Result<Document<'font>, crate::ProjectError> {
    compile_with_cancellation(source, path, font, provider, None)
}

/// Compile an article with an optional host cancellation check during TeX execution.
pub fn compile_with_cancellation<'a, 'font>(
    source: &'a str,
    path: &str,
    font: &'font Font<'font>,
    provider: &'a mut dyn crate::InputProvider,
    cancelled: Option<&'a dyn Fn() -> bool>,
) -> Result<Document<'font>, crate::ProjectError> {
    let mut engine = crate::TexEngine::with_provider(source, path, provider);
    if let Some(cancelled) = cancelled {
        engine.set_cancellation_check(cancelled);
    }
    let (blocks, doc) = crate::article_parse::parse_with_engine(source, font, engine)?;
    layout(blocks, doc, font)
}

fn layout<'font>(
    blocks: Vec<Block>,
    doc: Document<'font>,
    font: &'font Font<'font>,
) -> Result<Document<'font>, crate::ProjectError> {
    let base = doc.font_size;
    let scale = base / f32::from(font.units_per_em());
    let bbox = font.bbox();
    let top = doc.page_height - 72.0 - f32::from(font.ascender().max(bbox[3])) * scale;
    let bottom = 72.0 - f32::from(font.descender().min(bbox[1])) * scale;
    let ceiling = doc.page_height - 72.0;
    let mut layout = Layout {
        doc,
        font,
        y: top,
        top,
        bottom,
        base,
        ceiling,
    };
    for block in blocks {
        if let Err(error) = layout.block(block) {
            return Err(crate::ProjectError {
                error,
                source_map: Box::new(layout.doc.source_map),
            });
        }
    }
    Ok(layout.doc)
}
