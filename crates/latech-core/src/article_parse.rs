//! Streaming document frontend over the lazy TeX executor.
use crate::article::PaintFace;
use crate::content::{Content, Reference, Style, decode, styled_command};
use crate::tex::NativeMathCapture;
use crate::{
    CatCode, CompileError, Document, Font, Origin, Page, SourceRun, Span, TexEngine, TexToken,
    TexTokenKind,
};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Align {
    Justify,
    Left,
    Center,
    Right,
}
#[derive(Debug, Clone, Copy)]
pub(crate) struct Config {
    pub factor: f32,
    pub indent: f32,
    pub left: f32,
    pub right: f32,
    pub before: f32,
    pub after: f32,
    pub align: Align,
    pub keep: bool,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            factor: 1.0,
            indent: 1.5,
            left: 0.0,
            right: 0.0,
            before: 0.0,
            after: 0.5,
            align: Align::Justify,
            keep: false,
        }
    }
}
pub(crate) enum Block {
    Paragraph {
        content: Content,
        config: Config,
    },
    Table {
        cells: Vec<Vec<Content>>,
        columns: Vec<char>,
        rules: Vec<usize>,
        vertical: Vec<usize>,
        origin: Origin,
        config: Config,
    },
    PageBreak,
    Gap(f32),
}
struct Environment {
    name: String,
    origin: Origin,
    config: Config,
    count: usize,
    depth: usize,
    custom: bool,
    closing: bool,
}
struct Parser<'a, 'f> {
    source: &'a str,
    font: &'f Font<'f>,
    font_size_pt: f64,
    measurement_size: i64,
    measurement_scale: f32,
    measurement_font_size: f64,
    last_measurement_size: Option<i64>,
    box_paint_nodes: usize,
    engine: TexEngine<'a>,
    lookahead: Option<TexToken>,
    content: Content,
    pending_space: Option<Origin>,
    style: Style,
    styles: Vec<(usize, Style)>,
    config: Config,
    configs: Vec<(usize, Config)>,
    indent_override: Option<f32>,
    blocks: Vec<Block>,
    environments: Vec<Environment>,
    title: Option<Content>,
    author: Option<Content>,
    date: Option<Content>,
    sections: [usize; 3],
    equation: usize,
    current_label: String,
    labels: HashMap<String, String>,
}
impl<'font> Parser<'_, 'font> {
    fn error(&self, origin: Origin, message: impl Into<String>) -> CompileError {
        self.engine.source_map().error(origin, message)
    }
    fn eof(&self, message: &str) -> CompileError {
        let end = self
            .engine
            .source_map()
            .main_source()
            .map_or(self.source.len(), |file| file.span.end);
        self.error(
            Origin {
                span: Span { start: end, end },
                expansion: None,
            },
            message,
        )
    }
    #[inline]
    fn next(&mut self) -> Result<Option<TexToken>, CompileError> {
        self.next_with_explicit_groups(false)
    }

    #[inline(never)]
    fn refresh_measurement_size(&mut self) {
        self.measurement_size =
            (self.font_size_pt * f64::from(self.style.scale) * 65536.0).round() as i64;
        self.measurement_scale = self.style.scale;
        self.measurement_font_size = self.font_size_pt;
    }

    #[inline(never)]
    fn select_measurement_font(&mut self) -> Result<(), CompileError> {
        let size = self.measurement_size;
        let ex = self.font.x_height().map(|height| {
            (size as f64 * f64::from(height) / f64::from(self.font.units_per_em())).round() as i64
        });
        self.engine.select_measurement_font(size, ex)?;
        self.last_measurement_size = Some(size);
        Ok(())
    }

    #[inline]
    fn next_with_explicit_groups(
        &mut self,
        keep_groups: bool,
    ) -> Result<Option<TexToken>, CompileError> {
        if self.style.scale != self.measurement_scale
            || self.font_size_pt != self.measurement_font_size
        {
            self.refresh_measurement_size();
        }
        if self.last_measurement_size != Some(self.measurement_size) {
            self.select_measurement_font()?;
        }
        let token = if self.lookahead.is_some() {
            self.lookahead.take()
        } else {
            self.engine.next_with_explicit_groups(keep_groups)?
        };
        self.restore_scopes();
        Ok(token)
    }
    #[inline]
    fn restore_scopes(&mut self) {
        while self
            .styles
            .last()
            .is_some_and(|(depth, _)| *depth > self.engine.group_depth())
        {
            self.style = self.styles.pop().expect("style scope exists").1;
        }
        while self
            .configs
            .last()
            .is_some_and(|(depth, _)| *depth > self.engine.group_depth())
        {
            self.config = self.configs.pop().expect("config scope exists").1;
        }
        while self
            .environments
            .last()
            .is_some_and(|env| env.closing && env.depth > self.engine.group_depth())
        {
            self.config = self
                .environments
                .pop()
                .expect("closing environment exists")
                .config;
        }
    }
    fn significant(&mut self) -> Result<TexToken, CompileError> {
        loop {
            let token = self
                .next()?
                .ok_or_else(|| self.eof("unexpected end of document"))?;
            if token.kind != TexTokenKind::Space {
                return Ok(token);
            }
        }
    }
    fn arguments(&mut self) -> Result<Vec<TexToken>, CompileError> {
        self.arguments_with_math(false)
    }
    fn arguments_with_math(&mut self, capture_math: bool) -> Result<Vec<TexToken>, CompileError> {
        let open = self.significant()?;
        if !matches!(open.kind, TexTokenKind::Character(_, CatCode::BeginGroup)) {
            return Err(self.error(open.origin, "expected a braced argument"));
        }
        let mut depth = 0;
        let mut tokens = Vec::new();
        let mut capture = capture_math.then(NativeMathCapture::inline);
        loop {
            let token = self
                .next_with_explicit_groups(
                    capture
                        .as_ref()
                        .is_some_and(NativeMathCapture::keeps_explicit_groups),
                )?
                .ok_or_else(|| self.error(open.origin, "unclosed argument"))?;
            if let Some(capture) = &mut capture {
                capture.validate(&self.engine, token)?;
            }
            match token.kind {
                TexTokenKind::Character(_, CatCode::BeginGroup) => depth += 1,
                TexTokenKind::Character(_, CatCode::EndGroup) if depth == 0 => return Ok(tokens),
                TexTokenKind::Character(_, CatCode::EndGroup) => depth -= 1,
                _ => {}
            }
            tokens.push(token);
        }
    }
    fn argument(&mut self) -> Result<String, CompileError> {
        let tokens = self.arguments()?;
        let mut text = String::new();
        for token in tokens {
            match token.kind {
                TexTokenKind::Character(c, CatCode::Letter | CatCode::Other) => text.push(c),
                TexTokenKind::Space => text.push(' '),
                _ => return Err(self.error(token.origin, "argument must expand to a literal name")),
            }
        }
        Ok(text.trim().to_owned())
    }
    fn argument_content(&mut self) -> Result<Content, CompileError> {
        let tokens = self.arguments_with_math(true)?;
        decode(
            &tokens,
            self.source,
            self.font,
            self.engine.source_map(),
            self.style,
        )
    }
    fn optional(&mut self, capture_math: bool) -> Result<Option<Vec<TexToken>>, CompileError> {
        let token = self.significant()?;
        if !matches!(token.kind, TexTokenKind::Character('[', CatCode::Other)) {
            self.lookahead = Some(token);
            return Ok(None);
        }
        let mut tokens = Vec::new();
        let mut depth = 0;
        let mut capture = capture_math.then(NativeMathCapture::inline);
        loop {
            let next = self
                .next_with_explicit_groups(
                    capture
                        .as_ref()
                        .is_some_and(NativeMathCapture::keeps_explicit_groups),
                )?
                .ok_or_else(|| self.error(token.origin, "unclosed optional argument"))?;
            if let Some(capture) = &mut capture {
                capture.validate(&self.engine, next)?;
            }
            match next.kind {
                TexTokenKind::Character(_, CatCode::BeginGroup) => depth += 1,
                TexTokenKind::Character(_, CatCode::EndGroup) => depth -= 1,
                TexTokenKind::Character(']', CatCode::Other) if depth == 0 => {
                    return Ok(Some(tokens));
                }
                _ => {}
            }
            tokens.push(next);
        }
    }
    fn emit(&mut self, c: char, origin: Origin) -> Result<(), CompileError> {
        if self.content.text.is_empty() {
            self.engine
                .check_native_callback_boundary(origin, "paragraph entry")?;
        }
        if !self
            .engine
            .font_character_present(self.engine.selected_font_identity(), c, origin)?
        {
            return Ok(());
        }
        if !self
            .engine
            .validate_resident_paint(self.engine.selected_font_identity(), origin)?
        {
            return Ok(());
        }
        if let Some(space) = self.pending_space.take()
            && !self.content.text.is_empty()
        {
            self.content.character(
                ' ',
                space,
                self.style,
                self.source,
                self.font,
                self.engine.source_map(),
            )?;
        }
        self.content.character(
            c,
            origin,
            self.style,
            self.source,
            self.font,
            self.engine.source_map(),
        )
    }
    fn finish(&mut self) {
        self.pending_space = None;
        let mut config = self.config;
        if let Some(indent) = self.indent_override.take() {
            config.indent = indent;
        }
        if !self.content.text.is_empty() {
            self.blocks.push(Block::Paragraph {
                content: std::mem::take(&mut self.content),
                config,
            });
        }
    }
    fn restore_style(&mut self, style: Style) {
        if self.engine.globalize_frontend_font() {
            for (_, saved) in &mut self.styles {
                *saved = style;
            }
        } else {
            self.styles.push((self.engine.group_depth(), self.style));
        }
        self.style = style;
    }
    fn font_output(&mut self, origin: Origin) -> Result<(), CompileError> {
        let (id, global) = self.engine.take_font_output().ok_or_else(|| {
            self.error(origin, "font output marker has no executed font selection")
        })?;
        let mut style = self.style;
        style.scale =
            self.engine.selected_font_size() as f32 / (65536.0 * self.font_size_pt) as f32;
        if global {
            for (_, saved) in &mut self.styles {
                *saved = style;
            }
            self.style = style;
        } else {
            self.restore_style(style);
        }
        // Metric-only fonts may be used in definitions and measured boxes;
        // validate their visual face when actual glyphs are painted.
        debug_assert_eq!(id, self.engine.selected_font_identity());
        self.last_measurement_size = None;
        Ok(())
    }
    fn native_box(&mut self, origin: Origin) -> Result<(), CompileError> {
        if self.content.text.is_empty() {
            self.engine
                .check_native_callback_boundary(origin, "paragraph entry")?;
        }
        let value = self
            .engine
            .take_box_output()
            .ok_or_else(|| self.error(origin, "box output marker has no executed list"))?;
        if let Some(space) = self.pending_space.take()
            && !self.content.text.is_empty()
        {
            self.content.character(
                ' ',
                space,
                self.style,
                self.source,
                self.font,
                self.engine.source_map(),
            )?;
        }
        self.content.math_box(crate::tex_box_render::render(
            &value,
            &self.engine,
            self.font,
            self.font_size_pt,
            &mut self.box_paint_nodes,
        )?);
        Ok(())
    }
    fn metadata(&mut self, name: &str) -> Result<(), CompileError> {
        let content = self.argument_content()?;
        match name {
            "title" => self.title = Some(content),
            "author" => self.author = Some(content),
            _ => self.date = Some(content),
        }
        Ok(())
    }
    fn heading(&mut self, level: usize, origin: Origin) -> Result<(), CompileError> {
        self.finish();
        let token = self.significant()?;
        let starred = matches!(token.kind, TexTokenKind::Character('*', CatCode::Other));
        if !starred {
            self.lookahead = Some(token);
        }
        if self.optional(false)?.is_some() {
            return Err(self.error(origin, "short heading titles are unsupported"));
        }
        let mut content = self.argument_content()?;
        if !starred {
            self.sections[level] += 1;
            for item in &mut self.sections[level + 1..] {
                *item = 0;
            }
            self.current_label = self.sections[..=level]
                .iter()
                .map(usize::to_string)
                .collect::<Vec<_>>()
                .join(".");
            let mut numbered = Content::default();
            for c in format!("{}  ", self.current_label).chars() {
                numbered.character(
                    c,
                    origin,
                    self.style,
                    self.source,
                    self.font,
                    self.engine.source_map(),
                )?;
            }
            append_content(&mut numbered, content);
            content = numbered;
        }
        for run in &mut content.styles {
            run.style.bold = true;
        }
        let config = Config {
            factor: match level {
                0 => 1.44,
                1 => 1.2,
                _ => 1.0,
            },
            indent: 0.0,
            before: 1.2,
            after: 0.65,
            align: Align::Left,
            keep: true,
            ..self.config
        };
        self.blocks.push(Block::Paragraph { content, config });
        Ok(())
    }
    fn math(&mut self, origin: Origin, closing: &str, display: bool) -> Result<(), CompileError> {
        self.engine
            .check_native_callback_boundary(origin, "math entry")?;
        if display {
            self.finish();
        }
        let mut tokens = Vec::new();
        let mut capture = NativeMathCapture::bare();
        loop {
            let token = self
                .next_with_explicit_groups(true)?
                .ok_or_else(|| self.error(origin, "unclosed mathematical expression"))?;
            let close = match token.kind {
                TexTokenKind::Character('$', CatCode::MathShift) => {
                    closing == "$" || closing == "$$"
                }
                TexTokenKind::Control(id) => self.engine.name(id) == closing,
                _ => false,
            };
            if close {
                if closing == "$$" {
                    let second = self
                        .next()?
                        .ok_or_else(|| self.error(origin, "expected closing $$"))?;
                    if !matches!(
                        second.kind,
                        TexTokenKind::Character('$', CatCode::MathShift)
                    ) {
                        return Err(self.error(second.origin, "display math must close with $$"));
                    }
                }
                break;
            }
            capture.validate(&self.engine, token)?;
            tokens.push(token);
        }
        let value = crate::math::parse_with_display(
            &tokens,
            self.engine.source_map(),
            self.font,
            display,
            capture.has_explicit_groups(),
        )?
        .scaled(self.style.scale);
        if display {
            let mut content = Content::default();
            content.math_box(value);
            self.blocks.push(Block::Paragraph {
                content,
                config: Config {
                    align: Align::Center,
                    indent: 0.0,
                    before: 0.75,
                    after: 0.75,
                    ..self.config
                },
            });
        } else {
            if let Some(space) = self.pending_space.take()
                && !self.content.text.is_empty()
            {
                self.content.character(
                    ' ',
                    space,
                    self.style,
                    self.source,
                    self.font,
                    self.engine.source_map(),
                )?;
            }
            self.content.math_box(value);
        }
        Ok(())
    }
    fn math_environment(&mut self, name: &str, origin: Origin) -> Result<(), CompileError> {
        self.finish();
        if name == "equation" {
            self.equation += 1;
            self.current_label = self.equation.to_string();
        }
        let mut tokens = Vec::new();
        let mut nested = Vec::<String>::new();
        let mut capture = NativeMathCapture::bare();
        loop {
            let token = self
                .next_with_explicit_groups(true)?
                .ok_or_else(|| self.error(origin, "unclosed math environment"))?;
            capture.validate(&self.engine, token)?;
            if let TexTokenKind::Control(id) = token.kind
                && matches!(self.engine.name(id), "begin" | "end")
            {
                let opening = self.engine.name(id) == "begin";
                let open = self.significant()?;
                capture.validate(&self.engine, open)?;
                if !matches!(open.kind, TexTokenKind::Character(_, CatCode::BeginGroup)) {
                    return Err(self.error(open.origin, "math environment requires a braced name"));
                }
                let mut argument = vec![open];
                let mut environment = String::new();
                loop {
                    let next = self
                        .next()?
                        .ok_or_else(|| self.error(open.origin, "unclosed math environment name"))?;
                    capture.validate(&self.engine, next)?;
                    argument.push(next);
                    match next.kind {
                        TexTokenKind::Character(_, CatCode::EndGroup) => break,
                        TexTokenKind::Character(c, CatCode::Letter | CatCode::Other) => {
                            environment.push(c)
                        }
                        TexTokenKind::Space => environment.push(' '),
                        _ => {
                            return Err(self.error(
                                next.origin,
                                "math environment name must expand to literal text",
                            ));
                        }
                    }
                }
                let environment = environment.trim().to_owned();
                if opening {
                    if nested.len() == 128 {
                        return Err(
                            self.error(token.origin, "math environment nesting limit exceeded")
                        );
                    }
                    nested.push(environment);
                } else if let Some(expected) = nested.pop() {
                    if environment != expected {
                        return Err(self.error(
                            token.origin,
                            format!("expected end{{{expected}}}, found {environment:?}"),
                        ));
                    }
                } else {
                    if environment != name {
                        return Err(self.error(token.origin, "mismatched mathematical environment"));
                    }
                    break;
                }
                tokens.push(token);
                tokens.extend(argument);
                continue;
            }
            if matches!(token.kind, TexTokenKind::Control(id) if self.engine.name(id)=="label") {
                let label = self.argument()?;
                if self.current_label.is_empty() || name != "equation" {
                    return Err(self.error(
                        token.origin,
                        "labels in unnumbered equations are unsupported",
                    ));
                }
                if self
                    .labels
                    .insert(label.clone(), self.current_label.clone())
                    .is_some()
                {
                    return Err(self.error(token.origin, format!("duplicate label {label:?}")));
                }
                continue;
            }
            tokens.push(token);
        }
        if matches!(name, "align*" | "gather*") {
            let environment = if name == "align*" {
                "aligned"
            } else {
                "gathered"
            };
            let wrapper = |command: &str| -> Vec<TexToken> {
                let id = self
                    .engine
                    .source_map()
                    .names
                    .iter()
                    .position(|name| name == command)
                    .expect("registered environment control") as u32;
                std::iter::once(TexToken {
                    kind: TexTokenKind::Control(id),
                    origin,
                })
                .chain(std::iter::once(TexToken {
                    kind: TexTokenKind::Character('{', CatCode::BeginGroup),
                    origin,
                }))
                .chain(environment.chars().map(|c| TexToken {
                    kind: TexTokenKind::Character(c, CatCode::Letter),
                    origin,
                }))
                .chain(std::iter::once(TexToken {
                    kind: TexTokenKind::Character('}', CatCode::EndGroup),
                    origin,
                }))
                .collect()
            };
            let mut wrapped = wrapper("begin");
            wrapped.extend(tokens);
            wrapped.extend(wrapper("end"));
            tokens = wrapped;
        }
        let value = crate::math::parse_with_display(
            &tokens,
            self.engine.source_map(),
            self.font,
            true,
            capture.has_explicit_groups(),
        )?
        .scaled(self.style.scale);
        let mut content = Content::default();
        content.math_box(value);
        if name == "equation" {
            for c in format!("\u{a0}\u{a0}({})", self.equation).chars() {
                content.character(
                    c,
                    origin,
                    Style::default(),
                    self.source,
                    self.font,
                    self.engine.source_map(),
                )?;
            }
        }
        self.blocks.push(Block::Paragraph {
            content,
            config: Config {
                align: Align::Center,
                indent: 0.0,
                before: 0.75,
                after: 0.75,
                ..self.config
            },
        });
        Ok(())
    }
    fn table(&mut self, origin: Origin) -> Result<(), CompileError> {
        self.finish();
        let spec = self.argument()?;
        let mut columns = Vec::new();
        let mut vertical = Vec::new();
        for c in spec.chars() {
            match c {
                'l' | 'c' | 'r' => columns.push(c),
                '|' => vertical.push(columns.len()),
                c if c.is_whitespace() => {}
                _ => {
                    return Err(
                        self.error(origin, "tabular supports only l/c/r columns and | rules")
                    );
                }
            }
        }
        if columns.is_empty() {
            return Err(self.error(origin, "tabular needs columns"));
        }
        let mut rows: Vec<Vec<Content>> = Vec::new();
        let mut cells = Vec::new();
        let mut tokens = Vec::new();
        let mut depth = 0;
        let mut rules = Vec::new();
        let mut capture = NativeMathCapture::inline();
        loop {
            let token = self
                .next_with_explicit_groups(capture.keeps_explicit_groups())?
                .ok_or_else(|| self.error(origin, "unclosed tabular"))?;
            capture.validate(&self.engine, token)?;
            match token.kind {
                TexTokenKind::Character(_, CatCode::BeginGroup) => {
                    depth += 1;
                    tokens.push(token);
                }
                TexTokenKind::Character(_, CatCode::EndGroup) => {
                    depth -= 1;
                    tokens.push(token);
                }
                TexTokenKind::Character(_, CatCode::AlignmentTab) if depth == 0 => {
                    cells.push(decode(
                        &tokens,
                        self.source,
                        self.font,
                        self.engine.source_map(),
                        self.style,
                    )?);
                    tokens.clear();
                }
                TexTokenKind::Control(id) if depth == 0 && self.engine.name(id) == "\\" => {
                    cells.push(decode(
                        &tokens,
                        self.source,
                        self.font,
                        self.engine.source_map(),
                        self.style,
                    )?);
                    tokens.clear();
                    if cells.len() != columns.len() {
                        return Err(
                            self.error(token.origin, "tabular row has wrong number of cells")
                        );
                    }
                    rows.push(std::mem::take(&mut cells));
                }
                TexTokenKind::Control(id) if depth == 0 && self.engine.name(id) == "hline" => {
                    if !tokens.iter().all(|t| t.kind == TexTokenKind::Space) || !cells.is_empty() {
                        return Err(self.error(token.origin, "hline must occur between table rows"));
                    }
                    tokens.clear();
                    rules.push(rows.len());
                }
                TexTokenKind::Control(id) if depth == 0 && self.engine.name(id) == "end" => {
                    if self.argument()? != "tabular" {
                        return Err(self.error(token.origin, "mismatched tabular end"));
                    }
                    break;
                }
                _ => tokens.push(token),
            }
        }
        if !cells.is_empty() || !tokens.iter().all(|t| t.kind == TexTokenKind::Space) {
            cells.push(decode(
                &tokens,
                self.source,
                self.font,
                self.engine.source_map(),
                self.style,
            )?);
            if cells.len() != columns.len() {
                return Err(self.error(origin, "tabular row has wrong number of cells"));
            }
            rows.push(cells);
        }
        self.blocks.push(Block::Table {
            cells: rows,
            columns,
            rules,
            vertical,
            origin,
            config: self.config,
        });
        Ok(())
    }
    fn begin(&mut self, origin: Origin) -> Result<(), CompileError> {
        let name = self.argument()?;
        if self.engine.invoke_frontend_macro(&name, origin)? {
            self.finish();
            self.engine.begin_frontend_group(origin);
            self.environments.push(Environment {
                name,
                origin,
                config: self.config,
                count: 0,
                depth: self.engine.group_depth(),
                custom: true,
                closing: false,
            });
            return Ok(());
        }
        match name.as_str() {
            "tabular" => {
                self.engine.begin_frontend_group(origin);
                self.table(origin)?;
                self.engine.end_frontend_group(origin)?;
                self.restore_scopes();
                return Ok(());
            }
            "equation" | "equation*" | "displaymath" | "align*" | "gather*" => {
                self.engine.begin_frontend_group(origin);
                self.math_environment(&name, origin)?;
                self.engine.end_frontend_group(origin)?;
                self.restore_scopes();
                return Ok(());
            }
            "center" | "flushleft" | "flushright" | "quote" | "quotation" | "abstract"
            | "itemize" | "enumerate" | "description" => {}
            _ => {
                return Err(self.error(origin, format!("undefined environment {name:?}")));
            }
        }
        self.finish();
        self.engine.begin_frontend_group(origin);
        let previous = self.config;
        match name.as_str() {
            "center" => {
                self.config.align = Align::Center;
                self.config.indent = 0.0;
            }
            "flushleft" => {
                self.config.align = Align::Left;
                self.config.indent = 0.0;
            }
            "flushright" => {
                self.config.align = Align::Right;
                self.config.indent = 0.0;
            }
            "quote" | "quotation" => {
                self.config.left += 2.0;
                self.config.right += 2.0;
                self.config.indent = if name == "quotation" { 1.5 } else { 0.0 };
            }
            "abstract" => {
                let mut heading = Content::default();
                for c in "Abstract".chars() {
                    heading.character(
                        c,
                        origin,
                        Style {
                            bold: true,
                            ..Style::default()
                        },
                        self.source,
                        self.font,
                        self.engine.source_map(),
                    )?;
                }
                self.blocks.push(Block::Paragraph {
                    content: heading,
                    config: Config {
                        align: Align::Center,
                        indent: 0.0,
                        ..self.config
                    },
                });
                self.config.left += 1.5;
                self.config.right += 1.5;
                self.config.factor = 0.9;
            }
            _ => {
                self.config.left += 2.0;
                self.config.indent = -1.2;
                self.config.align = Align::Left;
            }
        }
        self.environments.push(Environment {
            name,
            origin,
            config: previous,
            count: 0,
            depth: self.engine.group_depth(),
            custom: false,
            closing: false,
        });
        Ok(())
    }
    fn item(&mut self, origin: Origin) -> Result<(), CompileError> {
        self.finish();
        let Some(environment) = self.environments.last_mut() else {
            return Err(self.error(origin, "item outside a list"));
        };
        let name = environment.name.clone();
        environment.count += 1;
        let count = environment.count;
        if !matches!(name.as_str(), "itemize" | "enumerate" | "description") {
            return Err(self.error(origin, "item outside a list"));
        }
        let optional = self.optional(true)?;
        let label = if let Some(tokens) = optional {
            decode(
                &tokens,
                self.source,
                self.font,
                self.engine.source_map(),
                Style {
                    bold: name == "description",
                    ..self.style
                },
            )?
        } else {
            let text = if name == "enumerate" {
                self.current_label = count.to_string();
                format!("{count}.")
            } else if name == "itemize" {
                "•".into()
            } else {
                return Err(self.error(origin, "description item requires [label]"));
            };
            let mut value = Content::default();
            for c in text.chars() {
                value.character(
                    c,
                    origin,
                    self.style,
                    self.source,
                    self.font,
                    self.engine.source_map(),
                )?;
            }
            value
        };
        append_content(&mut self.content, label);
        self.emit('\u{a0}', origin)?;
        Ok(())
    }
    fn end_environment(&mut self, origin: Origin) -> Result<bool, CompileError> {
        let name = self.argument()?;
        if name == "document" {
            if let Some(env) = self.environments.last() {
                return Err(self.error(env.origin, "environment is not closed before document end"));
            }
            if let Some(group) = self.engine.group_origin() {
                return Err(self.error(group, "group is not closed before document end"));
            }
            self.engine
                .queue_frontend_token("latech@enddocument", origin)?;
            self.engine.queue_latex_hook("enddocument", origin)?;
            return Ok(false);
        }
        let Some(index) = self.environments.iter().rposition(|env| env.name == name) else {
            return Err(self.error(origin, "end without begin"));
        };
        let env = &self.environments[index];
        if index + 1 != self.environments.len() && !env.custom {
            return Err(self.error(
                origin,
                format!(
                    "expected end{{{}}}, found {name:?}",
                    self.environments.last().expect("environment exists").name
                ),
            ));
        }
        if !env.custom && self.engine.group_depth() != env.depth {
            return Err(self.error(origin, "group is not closed before environment end"));
        }
        if env.custom {
            if env.closing {
                return Err(self.error(origin, "environment is already closing"));
            }
            self.engine
                .end_frontend_environment_at(&name, origin, env.depth)?;
            self.environments[index].closing = true;
        } else {
            self.finish();
            self.engine.end_frontend_group(origin)?;
            self.restore_scopes();
            self.config = self.environments.pop().expect("environment exists").config;
        }
        Ok(false)
    }
    fn body_command(&mut self, name: &str, origin: Origin) -> Result<bool, CompileError> {
        if let Some(style) = styled_command(name, self.style) {
            if name.starts_with("text") || name == "emph" {
                let open = self.significant()?;
                if !matches!(open.kind, TexTokenKind::Character(_, CatCode::BeginGroup)) {
                    return Err(self.error(open.origin, "formatting command requires a group"));
                }
            }
            self.restore_style(style);
            return Ok(false);
        }
        match name {
            "latech@enddocument" => {
                if let Some(env) = self.environments.last() {
                    return Err(self.error(
                        env.origin,
                        "environment opened by an end-document hook was not closed",
                    ));
                }
                self.finish();
                self.engine.finish_document()?;
                return Ok(true);
            }
            "end" => return self.end_environment(origin),
            "begin" => self.begin(origin)?,
            "par" => {
                if !self.content.text.is_empty() {
                    self.engine
                        .check_native_callback_boundary(origin, "paragraph end")?;
                }
                self.finish();
            }
            "smallskip" | "medskip" | "bigskip" => {
                self.finish();
                self.blocks.push(Block::Gap(match name {
                    "smallskip" => 0.25,
                    "medskip" => 0.5,
                    _ => 1.0,
                }));
            }
            "newpage" | "clearpage" => {
                self.finish();
                self.blocks.push(Block::PageBreak);
            }
            "\\" | "newline" | "linebreak" => {
                self.finish();
                if let Some(Block::Paragraph { config, .. }) = self.blocks.last_mut() {
                    config.after = 0.0;
                }
                self.indent_override = Some(0.0);
            }
            "maketitle" => {
                self.finish();
                let title = self
                    .title
                    .take()
                    .ok_or_else(|| self.error(origin, "maketitle needs title"))?;
                for (content, factor) in [
                    (Some(title), 1.8),
                    (self.author.take(), 1.2),
                    (self.date.take(), 1.0),
                ] {
                    if let Some(content) = content {
                        self.blocks.push(Block::Paragraph {
                            content,
                            config: Config {
                                factor,
                                align: Align::Center,
                                indent: 0.0,
                                before: 0.5,
                                after: 0.75,
                                ..self.config
                            },
                        });
                    }
                }
                self.blocks.push(Block::Gap(1.0));
            }
            "title" | "author" | "date" => self.metadata(name)?,
            "section" => self.heading(0, origin)?,
            "subsection" => self.heading(1, origin)?,
            "subsubsection" => self.heading(2, origin)?,
            "item" => self.item(origin)?,
            "centering" => {
                self.configs.push((self.engine.group_depth(), self.config));
                self.config.align = Align::Center;
                self.config.indent = 0.0;
            }
            "noindent" => {
                if self.content.text.is_empty() {
                    self.engine
                        .check_native_callback_boundary(origin, "paragraph entry")?;
                }
                self.indent_override = Some(0.0);
            }
            "label" => {
                let label = self.argument()?;
                if self.current_label.is_empty() {
                    return Err(self.error(
                        origin,
                        "label has no preceding numbered section/item/equation",
                    ));
                }
                if self
                    .labels
                    .insert(label.clone(), self.current_label.clone())
                    .is_some()
                {
                    return Err(self.error(origin, format!("duplicate label {label:?}")));
                }
            }
            "ref" | "eqref" => {
                let parenthesized = name == "eqref";
                let name = self.argument()?;
                if let Some(space) = self.pending_space.take()
                    && !self.content.text.is_empty()
                {
                    self.content.character(
                        ' ',
                        space,
                        self.style,
                        self.source,
                        self.font,
                        self.engine.source_map(),
                    )?;
                }
                if parenthesized {
                    self.emit('(', origin)?;
                }
                let offset = self.content.text.len();
                self.content.refs.push(Reference {
                    offset,
                    name,
                    origin,
                });
                self.emit('?', origin)?;
                if parenthesized {
                    self.emit(')', origin)?;
                }
            }
            "(" => self.math(origin, ")", false)?,
            "[" => self.math(origin, "]", true)?,
            "%" => self.emit('%', origin)?,
            "$" => self.emit('$', origin)?,
            "#" => self.emit('#', origin)?,
            "&" => self.emit('&', origin)?,
            "_" => self.emit('_', origin)?,
            "{" => self.emit('{', origin)?,
            "}" => self.emit('}', origin)?,
            " " => {
                self.pending_space.get_or_insert(origin);
            }
            "textbackslash" => self.emit('\\', origin)?,
            "textasciitilde" => self.emit('~', origin)?,
            "textasciicircum" => self.emit('^', origin)?,
            "ldots" | "dots" => self.emit('…', origin)?,
            _ => {
                return Err(
                    self.error(origin, format!("undefined or unsupported command \\{name}"))
                );
            }
        }
        Ok(false)
    }
    fn parse_inner(&mut self) -> Result<(Vec<Block>, Document<'font>), CompileError> {
        self.engine.configure_resident_font(self.font, 10 * 65536)?;
        self.engine.enable_latex()?;
        let mut font_size = 10.0;
        let (mut page_width, mut page_height) = (612.0, 792.0);
        loop {
            let token = self.significant()?;
            match token.kind {
                TexTokenKind::Control(id) if self.engine.name(id) == "latech@classloaded" => {
                    break;
                }
                TexTokenKind::Control(id) if self.engine.name(id) == "latech@articleconfig" => {
                    let size = self.argument()?;
                    let paper = self.argument()?;
                    let orientation = self.argument()?;
                    font_size = match size.as_str() {
                        "10" => 10.0,
                        "11" => 11.0,
                        "12" => 12.0,
                        _ => {
                            return Err(self.error(
                                token.origin,
                                "native article font size must be 10, 11, or 12",
                            ));
                        }
                    };
                    self.font_size_pt = f64::from(font_size);
                    (page_width, page_height) = match paper.as_str() {
                        "a4paper" => (595.2756, 841.8898),
                        "a5paper" => (419.5276, 595.2756),
                        "b5paper" => (500.7874, 708.6614),
                        "letterpaper" => (612.0, 792.0),
                        "legalpaper" => (612.0, 1008.0),
                        "executivepaper" => (522.0, 756.0),
                        _ => {
                            return Err(
                                self.error(token.origin, "unsupported native article paper size")
                            );
                        }
                    };
                    match orientation.as_str() {
                        "landscape" => std::mem::swap(&mut page_width, &mut page_height),
                        "portrait" => {}
                        _ => {
                            return Err(self.error(
                                token.origin,
                                "native article orientation must be portrait or landscape",
                            ));
                        }
                    }
                }
                TexTokenKind::Control(id)
                    if matches!(self.engine.name(id), "title" | "author" | "date") =>
                {
                    let name = self.engine.name(id).to_owned();
                    self.metadata(&name)?;
                }
                TexTokenKind::Control(id) if self.engine.name(id) == "par" => {}
                TexTokenKind::Control(id) if self.engine.name(id) == "latech@fontoutput" => {
                    self.font_output(token.origin)?
                }
                TexTokenKind::Character(_, CatCode::BeginGroup | CatCode::EndGroup) => {}
                TexTokenKind::Control(id) => {
                    return Err(self.error(
                        token.origin,
                        format!(
                            "unsupported command while executing class or kernel: \\{}",
                            self.engine.name(id)
                        ),
                    ));
                }
                _ => return Err(self.error(
                    token.origin,
                    "expected a document class; class/kernel emitted unsupported preamble content",
                )),
            }
        }
        loop {
            let token = self.significant()?;
            match token.kind {
                TexTokenKind::Control(id)
                    if matches!(self.engine.name(id), "title" | "author" | "date") =>
                {
                    let name = self.engine.name(id).to_owned();
                    self.metadata(&name)?;
                }
                TexTokenKind::Control(id) if self.engine.name(id) == "begin" => {
                    if self.argument()? != "document" {
                        return Err(self.error(token.origin, "expected document environment"));
                    }
                    self.engine
                        .queue_frontend_token("latech@documentsettings", token.origin)?;
                    self.engine
                        .queue_latex_hook("begindocument", token.origin)?;
                    break;
                }
                TexTokenKind::Control(id) if self.engine.name(id) == "par" => {}
                TexTokenKind::Control(id) if self.engine.name(id) == "latech@fontoutput" => {
                    self.font_output(token.origin)?
                }
                TexTokenKind::Character(_, CatCode::BeginGroup | CatCode::EndGroup) => {}
                TexTokenKind::Control(id) => {
                    return Err(self.error(
                        token.origin,
                        format!(
                            "unsupported command in native preamble or package: \\{}",
                            self.engine.name(id)
                        ),
                    ));
                }
                _ => {
                    return Err(self.error(
                        token.origin,
                        "unsupported content in native preamble or package",
                    ));
                }
            }
        }
        loop {
            let token = self
                .next()?
                .ok_or_else(|| self.eof("missing end{document}"))?;
            match token.kind {
                TexTokenKind::Space => {
                    self.pending_space.get_or_insert(token.origin);
                }
                TexTokenKind::Character(_, CatCode::BeginGroup | CatCode::EndGroup) => {}
                TexTokenKind::Character('$', CatCode::MathShift) => {
                    // Check before lookahead can execute an assignment inside
                    // the formula and consume the pending callback.
                    self.engine
                        .check_native_callback_boundary(token.origin, "math entry")?;
                    let next = self
                        .next_with_explicit_groups(true)?
                        .ok_or_else(|| self.error(token.origin, "unclosed math"))?;
                    let display =
                        matches!(next.kind, TexTokenKind::Character('$', CatCode::MathShift));
                    if !display {
                        self.lookahead = Some(next);
                    }
                    self.math(token.origin, if display { "$$" } else { "$" }, display)?;
                }
                TexTokenKind::Character(' ', CatCode::Letter | CatCode::Other) => {
                    self.emit('\u{a0}', token.origin)?
                }
                TexTokenKind::Character(c, CatCode::Letter | CatCode::Other) => {
                    self.emit(c, token.origin)?
                }
                TexTokenKind::Active('~') => self.emit('\u{a0}', token.origin)?,
                TexTokenKind::Control(id) => {
                    let name = self.engine.name(id).to_owned();
                    if name == "latech@fontoutput" {
                        self.font_output(token.origin)?;
                        continue;
                    }
                    if name == "latech@boxoutput" {
                        self.native_box(token.origin)?;
                        continue;
                    }
                    if name == "latech@documentsettings" {
                        let width = self
                            .engine
                            .named_measurement_width("paperwidth")
                            .ok_or_else(|| {
                                self.error(
                                    token.origin,
                                    "paperwidth must be a dimension or length register",
                                )
                            })?;
                        let height = self
                            .engine
                            .named_measurement_width("paperheight")
                            .ok_or_else(|| {
                                self.error(
                                    token.origin,
                                    "paperheight must be a dimension or length register",
                                )
                            })?;
                        if width <= 0 || height <= 0 {
                            return Err(
                                self.error(token.origin, "paper dimensions must be positive")
                            );
                        }
                        page_width = (width as f64 / 65536.0 * 72.0 / 72.27) as f32;
                        page_height = (height as f64 / 65536.0 * 72.0 / 72.27) as f32;
                        continue;
                    }
                    if self.body_command(&name, token.origin)? {
                        break;
                    }
                }
                _ => {
                    return Err(self.error(
                        token.origin,
                        "unsupported text token (scripts/alignment require math/tabular)",
                    ));
                }
            }
        }
        for block in &mut self.blocks {
            match block {
                Block::Paragraph { content, .. } => {
                    content.resolve(&self.labels, self.engine.source_map())?
                }
                Block::Table { cells, .. } => {
                    for row in cells {
                        for content in row {
                            content.resolve(&self.labels, self.engine.source_map())?;
                        }
                    }
                }
                _ => {}
            }
        }
        Ok((
            std::mem::take(&mut self.blocks),
            Document {
                paint_face: PaintFace(self.font.data()),
                pages: vec![Page::default()],
                font_size: font_size * 72.0 / 72.27,
                page_width,
                page_height,
                source_map: self.engine.take_source_map(),
            },
        ))
    }
}
fn append_content(target: &mut Content, mut other: Content) {
    let offset = target.text.len();
    target.text.push_str(&other.text);
    for mut run in other.sources {
        run.output.start += offset;
        run.output.end += offset;
        push_run(&mut target.sources, run);
    }
    for run in &mut other.styles {
        run.range.start += offset;
        run.range.end += offset;
    }
    target.styles.extend(other.styles);
    for object in &mut other.math {
        object.range.start += offset;
        object.range.end += offset;
    }
    target.math.extend(other.math);
    for reference in &mut other.refs {
        reference.offset += offset;
    }
    target.refs.extend(other.refs);
}
pub(crate) fn parse<'font>(
    source: &str,
    font: &'font Font<'font>,
) -> Result<(Vec<Block>, Document<'font>), CompileError> {
    parser(source, font, TexEngine::new(source)).parse_inner()
}

fn parser<'a, 'f>(source: &'a str, font: &'f Font<'f>, engine: TexEngine<'a>) -> Parser<'a, 'f> {
    Parser {
        source,
        font,
        font_size_pt: 10.0,
        measurement_size: 10 * 65536,
        measurement_scale: 1.0,
        measurement_font_size: 10.0,
        last_measurement_size: None,
        box_paint_nodes: 0,
        engine,
        lookahead: None,
        content: Content::default(),
        pending_space: None,
        style: Style::default(),
        styles: Vec::new(),
        config: Config::default(),
        configs: Vec::new(),
        indent_override: None,
        blocks: Vec::new(),
        environments: Vec::new(),
        title: None,
        author: None,
        date: None,
        sections: [0; 3],
        equation: 0,
        current_label: String::new(),
        labels: HashMap::new(),
    }
}

pub(crate) fn parse_with_engine<'a, 'font>(
    source: &'a str,
    font: &'font Font<'font>,
    engine: TexEngine<'a>,
) -> Result<(Vec<Block>, Document<'font>), crate::ProjectError> {
    let mut parser = parser(source, font, engine);
    parser.parse_inner().map_err(|error| crate::ProjectError {
        error,
        source_map: Box::new(parser.engine.take_source_map()),
    })
}

pub(crate) fn push_run(runs: &mut Vec<SourceRun>, run: SourceRun) {
    if let Some(last) = runs.last_mut()
        && last.linear
        && run.linear
        && last.output.end == run.output.start
        && last.origin.span.end == run.origin.span.start
        && last.origin.expansion == run.origin.expansion
    {
        last.output.end = run.output.end;
        last.origin.span.end = run.origin.span.end;
    } else {
        runs.push(run);
    }
}

/// Copy a mapped range, adjusting byte-linear source spans and display offsets.
pub(crate) fn copy_runs(
    runs: &[SourceRun],
    range: Span,
    output_start: usize,
    cursor: &mut usize,
) -> Vec<SourceRun> {
    while *cursor < runs.len() && runs[*cursor].output.end <= range.start {
        *cursor += 1;
    }
    let mut result = Vec::new();
    for run in &runs[*cursor..] {
        if run.output.start >= range.end {
            break;
        }
        let start = run.output.start.max(range.start);
        let end = run.output.end.min(range.end);
        let mut origin = run.origin;
        if run.linear {
            origin.span.start += start - run.output.start;
            origin.span.end = origin.span.start + end - start;
        }
        push_run(
            &mut result,
            SourceRun {
                output: Span {
                    start: output_start + start - range.start,
                    end: output_start + end - range.start,
                },
                origin,
                linear: run.linear,
            },
        );
    }
    result
}
