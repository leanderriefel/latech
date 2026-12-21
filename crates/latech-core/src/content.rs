//! Compact styled inline content and native math objects.
use crate::article_parse::push_run;
use crate::math::MathBox;
use crate::{
    CatCode, CompileError, Font, Origin, SourceMap, SourceRun, Span, TexToken, TexTokenKind,
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Style {
    pub scale: f32,
    pub bold: bool,
    pub italic: bool,
}
impl Default for Style {
    fn default() -> Self {
        Self {
            scale: 1.0,
            bold: false,
            italic: false,
        }
    }
}
#[derive(Debug, Clone)]
pub(crate) struct Styled {
    pub range: Span,
    pub style: Style,
}
#[derive(Debug, Clone)]
pub(crate) struct InlineMath {
    pub range: Span,
    pub value: MathBox,
}
#[derive(Debug, Clone)]
pub(crate) struct Reference {
    pub offset: usize,
    pub name: String,
    pub origin: Origin,
}
#[derive(Debug, Default, Clone)]
pub(crate) struct Content {
    pub text: String,
    pub sources: Vec<SourceRun>,
    pub styles: Vec<Styled>,
    pub math: Vec<InlineMath>,
    pub refs: Vec<Reference>,
    dash: bool,
}

impl Content {
    pub fn character(
        &mut self,
        c: char,
        origin: Origin,
        style: Style,
        _source: &str,
        font: &Font<'_>,
        map: &SourceMap,
    ) -> Result<(), CompileError> {
        if font.glyph(c).is_none() || c.is_control() || matches!(c as u32, 0x590..=0x8ff) {
            return Err(map.error(
                origin,
                format!(
                    "unsupported text glyph U+{:04X}; normalization/shaping is not implemented",
                    c as u32
                ),
            ));
        }
        if crate::shaping::is_combining_mark(c) {
            if !font.has_mark_positioning() {
                return Err(map.error(
                    origin,
                    format!(
                        "unsupported text glyph U+{:04X}; normalization/shaping is not implemented",
                        c as u32
                    ),
                ));
            }
            if self
                .math
                .last()
                .is_some_and(|math| math.range.end == self.text.len())
                || self.styles.last().map(|run| run.style) != Some(style)
            {
                return Err(map.error(
                    origin,
                    format!(
                        "combining mark U+{:04X} requires a preceding base",
                        c as u32
                    ),
                ));
            }
            let base = self
                .text
                .chars()
                .rev()
                .find(|&character| !crate::shaping::is_combining_mark(character))
                .filter(|character| !character.is_whitespace());
            let Some(base) = base else {
                return Err(map.error(
                    origin,
                    format!(
                        "combining mark U+{:04X} requires a preceding base",
                        c as u32
                    ),
                ));
            };
            if !font.can_attach_mark(base, c) {
                return Err(map.error(
                    origin,
                    format!(
                        "combining mark U+{:04X} has no GPOS mark attachment for base U+{:04X}",
                        c as u32, base as u32
                    ),
                ));
            }
        }
        let replacement = if c == '-' && self.dash {
            Some(('—', 3))
        } else if c == '-' && self.text.ends_with('-') {
            Some(('–', 1))
        } else if c == '`' && self.text.ends_with('`') {
            Some(('“', 1))
        } else if c == '\'' && self.text.ends_with('\'') {
            Some(('”', 1))
        } else {
            None
        };
        let mut origin = origin;
        self.dash = false;
        if let Some((character, bytes)) = replacement {
            let start = self.text.len() - bytes;
            if let Some(run) = self.sources.last() {
                let mut previous = run.origin;
                if run.linear {
                    previous.span.start += start - run.output.start;
                }
                if previous.expansion == origin.expansion && previous.span.end == origin.span.start
                {
                    previous.span.end = origin.span.end;
                }
                origin = previous;
            }
            self.text.truncate(start);
            while self
                .sources
                .last()
                .is_some_and(|run| run.output.start >= start)
            {
                self.sources.pop();
            }
            if let Some(run) = self.sources.last_mut()
                && run.output.end > start
            {
                if run.linear {
                    run.origin.span.end -= run.output.end - start;
                }
                run.output.end = start;
            }
            while self
                .styles
                .last()
                .is_some_and(|run| run.range.start >= start)
            {
                self.styles.pop();
            }
            if let Some(run) = self.styles.last_mut() {
                run.range.end = run.range.end.min(start);
            }
            self.append_char(character, origin, style, false);
            self.dash = character == '–';
        } else {
            let linear = map
                .source_slice(origin.span)
                .is_some_and(|s| s.chars().count() == 1 && s.starts_with(c));
            self.append_char(c, origin, style, linear);
        }
        Ok(())
    }
    fn append_char(&mut self, c: char, origin: Origin, style: Style, linear: bool) {
        let start = self.text.len();
        self.text.push(c);
        let end = self.text.len();
        push_run(
            &mut self.sources,
            SourceRun {
                output: Span { start, end },
                origin,
                linear,
            },
        );
        if let Some(run) = self.styles.last_mut()
            && run.range.end == start
            && run.style == style
        {
            run.range.end = end;
        } else {
            self.styles.push(Styled {
                range: Span { start, end },
                style,
            });
        }
    }
    pub fn math_box(&mut self, value: MathBox) {
        self.dash = false;
        let start = self.text.len();
        self.text.push_str(&value.text);
        let end = self.text.len();
        for run in &value.sources {
            let mut run = *run;
            run.output.start += start;
            run.output.end += start;
            push_run(&mut self.sources, run);
        }
        self.math.push(InlineMath {
            range: Span { start, end },
            value,
        });
    }
    pub fn resolve(
        &mut self,
        labels: &std::collections::HashMap<String, String>,
        map: &SourceMap,
    ) -> Result<(), CompileError> {
        for reference in std::mem::take(&mut self.refs).into_iter().rev() {
            let value = labels.get(&reference.name).ok_or_else(|| {
                map.error(
                    reference.origin,
                    format!("undefined label {:?}", reference.name),
                )
            })?;
            let offset = reference.offset;
            self.text.replace_range(offset..offset + 1, value);
            let delta = value.len() as isize - 1;
            for run in &mut self.sources {
                if run.output.start == offset && run.output.end == offset + 1 {
                    run.output.end = offset + value.len();
                } else {
                    shift(&mut run.output, offset, delta);
                }
            }
            for run in &mut self.styles {
                shift(&mut run.range, offset, delta);
            }
            for math in &mut self.math {
                shift(&mut math.range, offset, delta);
            }
        }
        Ok(())
    }
}
fn shift(span: &mut Span, offset: usize, delta: isize) {
    if span.start > offset {
        span.start = span.start.saturating_add_signed(delta);
    }
    if span.end > offset {
        span.end = span.end.saturating_add_signed(delta);
    }
}

pub(crate) fn styled_command(name: &str, style: Style) -> Option<Style> {
    let mut value = style;
    match name {
        "textbf" | "bfseries" => value.bold = true,
        "textit" | "itshape" => value.italic = true,
        "emph" => value.italic = !value.italic,
        "textrm" | "textnormal" | "normalfont" => {
            value.bold = false;
            value.italic = false;
        }
        "small" => value.scale = 0.9,
        "normalsize" => value.scale = 1.0,
        "tiny" => value.scale = 0.6,
        "large" => value.scale = 1.2,
        "Large" => value.scale = 1.44,
        "huge" => value.scale = 2.0,
        _ => return None,
    }
    Some(value)
}

// Callers validate inline math with NativeMathCapture while executing these
// tokens. Re-reading character tables here would lose assignments whose source
// group has already closed by the time a heading, label, or cell is decoded.
pub(crate) fn decode(
    tokens: &[TexToken],
    source: &str,
    font: &Font<'_>,
    map: &SourceMap,
    initial: Style,
) -> Result<Content, CompileError> {
    let mut content = Content::default();
    let mut style = initial;
    let mut groups = Vec::new();
    let mut pending = None;
    let mut cursor = 0;
    while let Some(token) = tokens.get(cursor).copied() {
        cursor += 1;
        match token.kind {
            TexTokenKind::Space => {
                pending.get_or_insert(token.origin);
            }
            TexTokenKind::Character(_, CatCode::BeginGroup) => groups.push(style),
            TexTokenKind::Character(_, CatCode::EndGroup) => {
                style = groups
                    .pop()
                    .ok_or_else(|| map.error(token.origin, "unmatched inline group"))?;
            }
            TexTokenKind::Character('$', CatCode::MathShift) => {
                if let Some(origin) = pending.take()
                    && !content.text.is_empty()
                {
                    content.character(' ', origin, style, source, font, map)?;
                }
                let start = cursor;
                let mut has_explicit_groups = false;
                while cursor < tokens.len()
                    && !matches!(
                        tokens[cursor].kind,
                        TexTokenKind::Character('$', CatCode::MathShift)
                    )
                {
                    has_explicit_groups |= crate::math::is_explicit_group(tokens[cursor], map);
                    cursor += 1;
                }
                if cursor == tokens.len() {
                    return Err(map.error(token.origin, "unclosed inline math"));
                }
                content.math_box(
                    crate::math::parse(&tokens[start..cursor], map, font, has_explicit_groups)?
                        .scaled(style.scale),
                );
                cursor += 1;
            }
            kind => {
                let c = match kind {
                    TexTokenKind::Character(' ', CatCode::Other | CatCode::Letter) => '\u{a0}',
                    TexTokenKind::Character(c, CatCode::Other | CatCode::Letter) => c,
                    TexTokenKind::Active('~') => '\u{a0}',
                    TexTokenKind::Control(id) => {
                        let name = map.names[id as usize].as_str();
                        if matches!(name, "ref" | "eqref") {
                            while tokens
                                .get(cursor)
                                .is_some_and(|t| t.kind == TexTokenKind::Space)
                            {
                                cursor += 1;
                            }
                            if !matches!(
                                tokens.get(cursor).map(|t| t.kind),
                                Some(TexTokenKind::Character(_, CatCode::BeginGroup))
                            ) {
                                return Err(
                                    map.error(token.origin, "reference requires a braced label")
                                );
                            }
                            cursor += 1;
                            let mut label = String::new();
                            let mut closed = false;
                            while let Some(next) = tokens.get(cursor) {
                                cursor += 1;
                                match next.kind {
                                    TexTokenKind::Character(_, CatCode::EndGroup) => {
                                        closed = true;
                                        break;
                                    }
                                    TexTokenKind::Character(
                                        c,
                                        CatCode::Letter | CatCode::Other,
                                    ) => label.push(c),
                                    TexTokenKind::Space => label.push(' '),
                                    _ => {
                                        return Err(map.error(
                                            next.origin,
                                            "reference label must be literal text",
                                        ));
                                    }
                                }
                            }
                            if !closed {
                                return Err(map.error(token.origin, "unclosed reference label"));
                            }
                            if let Some(origin) = pending.take()
                                && !content.text.is_empty()
                            {
                                content.character(' ', origin, style, source, font, map)?;
                            }
                            if name == "eqref" {
                                content.character('(', token.origin, style, source, font, map)?;
                            }
                            let offset = content.text.len();
                            content.character('?', token.origin, style, source, font, map)?;
                            content.refs.push(Reference {
                                offset,
                                name: label.trim().to_owned(),
                                origin: token.origin,
                            });
                            if name == "eqref" {
                                content.character(')', token.origin, style, source, font, map)?;
                            }
                            continue;
                        }
                        if let Some(next_style) = styled_command(name, style) {
                            if name.starts_with("text") || name == "emph" {
                                while tokens
                                    .get(cursor)
                                    .is_some_and(|t| t.kind == TexTokenKind::Space)
                                {
                                    cursor += 1;
                                }
                                if !matches!(
                                    tokens.get(cursor).map(|t| t.kind),
                                    Some(TexTokenKind::Character(_, CatCode::BeginGroup))
                                ) {
                                    return Err(
                                        map.error(token.origin, "format command requires a group")
                                    );
                                }
                                groups.push(style);
                                cursor += 1;
                            }
                            style = next_style;
                            continue;
                        }
                        match name {
                            " " => {
                                pending.get_or_insert(token.origin);
                                continue;
                            }
                            "%" => '%',
                            "$" => '$',
                            "#" => '#',
                            "&" => '&',
                            "_" => '_',
                            "{" => '{',
                            "}" => '}',
                            "textbackslash" => '\\',
                            "textasciitilde" => '~',
                            "textasciicircum" => '^',
                            "ldots" | "dots" => '…',
                            _ => {
                                return Err(map.error(
                                    token.origin,
                                    format!("unsupported inline command \\{name}"),
                                ));
                            }
                        }
                    }
                    _ => return Err(map.error(token.origin, "unsupported inline token")),
                };
                if let Some(origin) = pending.take()
                    && !content.text.is_empty()
                {
                    content.character(' ', origin, style, source, font, map)?;
                }
                content.character(c, token.origin, style, source, font, map)?;
            }
        }
    }
    if !groups.is_empty() {
        return Err(map.error(
            tokens
                .last()
                .expect("nonempty grouped inline tokens")
                .origin,
            "unclosed inline group",
        ));
    }
    Ok(content)
}
