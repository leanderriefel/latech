//! pdfTeX expands color operands during construction. Push, pop and set run
//! for each shipped copy, independently of TeX grouping and box ownership.

use super::{Decoder, Encoder, PdfGraphicsOperand, TexEngine, TexToken, TexTokenKind};
use crate::{CompileError, Origin};
use std::rc::Rc;

const MAX_STACKS: usize = 32_768;
const MAX_COLOR_TOKENS: usize = 256;
const MAX_COLOR_WORK: usize = 16 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PdfDeviceColor {
    Gray(f32),
    Rgb([f32; 3]),
    Cmyk([f32; 4]),
}

type StateName = Rc<[u8]>;

/// Device color channels and ordered named graphics states from a color stack.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PdfColor {
    pub fill: Option<PdfDeviceColor>,
    pub stroke: Option<PdfDeviceColor>,
    states: Option<Rc<[StateName]>>,
}

impl PdfColor {
    /// Names omit the leading slash and must resolve in the painted page or form.
    pub fn graphics_states(&self) -> impl Iterator<Item = &[u8]> {
        self.states
            .as_deref()
            .unwrap_or_default()
            .iter()
            .map(AsRef::as_ref)
    }

    fn state_bytes(&self) -> usize {
        self.graphics_states().map(|name| name.len() + 5).sum()
    }
}

#[derive(Clone)]
struct Value {
    paint: PdfColor,
    skip_page_start: bool,
}

impl Value {
    const BLACK: Self = Self {
        paint: PdfColor {
            fill: Some(PdfDeviceColor::Gray(0.0)),
            stroke: Some(PdfDeviceColor::Gray(0.0)),
            states: None,
        },
        skip_page_start: true,
    };

    // Never pass token text through to the PDF stream. For device colors,
    // a literal's origin and its position inside a text object are immaterial.
    fn parse(tokens: &[TexToken]) -> Result<Self, &'static str> {
        const INVALID: &str = "unsupported PDF color stack operand (expected device gray, RGB, CMYK or named gs operators)";
        let mut bytes = [0; MAX_COLOR_TOKENS];
        for (byte, token) in bytes.iter_mut().zip(tokens) {
            *byte = match token.kind {
                TexTokenKind::Character(ch, _) if ch.is_ascii() => ch as u8,
                TexTokenKind::Space => b' ',
                _ => return Err(INVALID),
            };
        }
        let text = std::str::from_utf8(&bytes[..tokens.len()]).expect("ASCII color text");
        let mut paint = PdfColor::default();
        let mut operands = [0.0; 4];
        let mut count = 0;
        let mut states = Vec::new();
        let mut words = text.split_ascii_whitespace();
        while let Some(word) = words.next() {
            if count == 0 && word.starts_with('/') {
                let name = super::literal::resource_name(word).ok_or(INVALID)?;
                if words.next() != Some("gs") {
                    return Err(INVALID);
                }
                states.push(StateName::from(name));
                continue;
            }
            if word
                .bytes()
                .all(|c| c.is_ascii_digit() || matches!(c, b'+' | b'-' | b'.'))
            {
                let value: f32 = word.parse().map_err(|_| INVALID)?;
                if !value.is_finite() || count == operands.len() {
                    return Err(INVALID);
                }
                operands[count] = value.clamp(0.0, 1.0);
                count += 1;
                continue;
            }
            let color = match (word, count) {
                ("g" | "G", 1) => PdfDeviceColor::Gray(operands[0]),
                ("rg" | "RG", 3) => PdfDeviceColor::Rgb([operands[0], operands[1], operands[2]]),
                ("k" | "K", 4) => PdfDeviceColor::Cmyk(operands),
                _ => return Err(INVALID),
            };
            if word.as_bytes()[0].is_ascii_uppercase() {
                paint.stroke = Some(color);
            } else {
                paint.fill = Some(color);
            }
            count = 0;
        }
        if count != 0 {
            return Err(INVALID);
        }
        if !states.is_empty() {
            paint.states = Some(states.into());
        }
        Ok(Self {
            paint,
            // pdfTeX skips exactly its default literal, even on custom stacks.
            skip_page_start: text == "0 g 0 G",
        })
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Node {
    pub(in crate::tex) stack: u16,
    pub(in crate::tex) action: Action,
}

#[derive(Clone, Debug)]
pub(in crate::tex) enum Action {
    Set(Rc<[TexToken]>),
    Push(Rc<[TexToken]>),
    Pop,
    Current,
}

impl Node {
    pub(super) fn encode(&self, writer: &mut Encoder) -> Result<(), String> {
        writer.u8(5)?;
        writer.u16(self.stack)?;
        match &self.action {
            Action::Set(tokens) | Action::Push(tokens) => {
                writer.u8(u8::from(matches!(self.action, Action::Push(_))))?;
                writer.tokens(tokens)
            }
            Action::Pop => writer.u8(2),
            Action::Current => writer.u8(3),
        }
    }

    pub(super) fn decode(reader: &mut Decoder<'_>) -> Result<Self, String> {
        let stack = reader.u16()?;
        if usize::from(stack) >= MAX_STACKS {
            return reader.fail("invalid PDF color stack number");
        }
        let action = match reader.u8()? {
            tag @ (0 | 1) => {
                let tokens = reader.tokens()?;
                if tokens.len() > MAX_COLOR_TOKENS {
                    return reader.fail("saved PDF color operand exceeds token limit");
                }
                if tag == 0 {
                    Action::Set(tokens)
                } else {
                    Action::Push(tokens)
                }
            }
            2 => Action::Pop,
            3 => Action::Current,
            _ => return reader.fail("invalid PDF color stack action"),
        };
        Ok(Self { stack, action })
    }
}

#[derive(Clone)]
struct Stack {
    page_start: bool,
    initial: Value,
    page: ColorState,
    form: ColorState,
}

#[derive(Clone)]
struct ColorState {
    current: Value,
    saved: Vec<Value>,
}

#[derive(Clone, Default)]
pub(in crate::tex) struct Stacks {
    stacks: Vec<Stack>,
    work: usize,
}

impl Stacks {
    fn allocate(&mut self, page_start: bool, current: Value) -> Result<(), &'static str> {
        self.stacks
            .try_reserve(1)
            .map_err(|_| "could not allocate PDF color stack")?;
        self.stacks.push(Stack {
            page_start,
            initial: current.clone(),
            page: ColorState {
                current: current.clone(),
                saved: Vec::new(),
            },
            form: ColorState {
                current,
                saved: Vec::new(),
            },
        });
        Ok(())
    }

    fn ensure_default(&mut self) -> Result<(), &'static str> {
        if self.stacks.is_empty() {
            self.allocate(true, Value::BLACK)?;
        }
        Ok(())
    }

    fn charge(&mut self, count: usize) -> Result<(), &'static str> {
        self.work += count;
        if self.work > MAX_COLOR_WORK {
            return Err("PDF color stack work limit exceeded");
        }
        Ok(())
    }

    pub(in crate::tex) fn begin_form(&mut self) -> Result<(), &'static str> {
        self.charge(self.stacks.len())?;
        for stack in &mut self.stacks {
            stack.form.current = stack.initial.clone();
            stack.form.saved.clear();
        }
        Ok(())
    }

    pub(in crate::tex) fn page_start(&mut self) -> Result<PdfColor, &'static str> {
        self.charge(self.stacks.len())?;
        let mut result = PdfColor::default();
        let mut states = Vec::new();
        for stack in &self.stacks {
            if stack.page_start && !stack.page.current.skip_page_start {
                let paint = &stack.page.current.paint;
                if let Some(names) = &paint.states {
                    // Independent stacks can set different entries of the graphics state.
                    states
                        .try_reserve(names.len())
                        .map_err(|_| "could not allocate PDF page graphics states")?;
                    states.extend_from_slice(names);
                }
                result.fill = paint.fill.or(result.fill);
                result.stroke = paint.stroke.or(result.stroke);
            }
        }
        if !states.is_empty() {
            result.states = Some(states.into());
            self.charge(result.state_bytes())?;
        }
        Ok(result)
    }
}

impl TexEngine<'_> {
    pub(in crate::tex) fn expand_color_stack_init(
        &mut self,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let page_start = self.measurement_keyword("page", origin)?;
        if !self.measurement_keyword("direct", origin)? {
            self.measurement_keyword("page", origin)?;
        }
        let tokens =
            self.scan_braced_whatsit_tokens(origin, "\\pdfcolorstackinit", MAX_COLOR_TOKENS)?;
        let initial = Value::parse(&tokens).map_err(|msg| self.source_map.error(origin, msg))?;
        let stacks = &mut self.page.colors;
        stacks
            .ensure_default()
            .map_err(|msg| self.source_map.error(origin, msg))?;
        let index = stacks.stacks.len();
        if index >= MAX_STACKS {
            self.recover_color_stack_error(origin, "Too many color stacks".into(),
                "The number of color stacks is limited to 32768.\nI'll use the default color stack 0 here.")?;
            return self.push_decimal(0, origin);
        }
        stacks
            .allocate(page_start, initial)
            .map_err(|msg| self.source_map.error(origin, msg))?;
        self.push_decimal(index as i64, origin)
    }

    pub(super) fn execute_color_stack(&mut self, origin: Origin) -> Result<(), CompileError> {
        let number = self.read_integer(origin)?;
        let stack = if number < 0 {
            self.recover_color_stack_error(
                origin,
                "Invalid negative color stack number".into(),
                "I'll use default color stack 0 here.\nProceed, with fingers crossed.",
            )?;
            0
        } else if number >= self.page.colors.stacks.len().max(1) as i64 {
            self.recover_color_stack_error(origin, format!("Unknown color stack number {number}"),
                "Allocate and initialize a color stack with \\pdfcolorstackinit.\nI'll use default color stack 0 here.\nProceed, with fingers crossed.")?;
            0
        } else {
            number as u16
        };
        let push = if self.measurement_keyword("set", origin)? {
            false
        } else if self.measurement_keyword("push", origin)? {
            true
        } else {
            let action = if self.measurement_keyword("pop", origin)? {
                Action::Pop
            } else if self.measurement_keyword("current", origin)? {
                Action::Current
            } else {
                return self.recover_color_stack_error(origin, "Color stack action is missing".into(),
                    "The expected actions for \\pdfcolorstack:\n    set, push, pop, current\nI'll ignore the color stack command.");
            };
            return self
                .append_pdf_graphics(PdfGraphicsOperand::Color(Node { stack, action }), origin);
        };
        self.append_pdf_graphics(PdfGraphicsOperand::Scanning, origin)?;
        let tokens =
            self.scan_braced_whatsit_tokens(origin, "\\pdfcolorstack", MAX_COLOR_TOKENS)?;
        for token in &tokens {
            self.retain_special_trace(token.origin, origin)?;
        }
        let action = if push {
            Action::Push(tokens.into())
        } else {
            Action::Set(tokens.into())
        };
        self.seal_pdf_graphics(origin, PdfGraphicsOperand::Color(Node { stack, action }))
    }

    pub(in crate::tex) fn ship_color_stack(
        &mut self,
        node: &Node,
        origin: Origin,
        is_form: bool,
    ) -> Result<PdfColor, CompileError> {
        let stacks = &mut self.page.colors;
        stacks
            .ensure_default()
            .map_err(|msg| self.source_map.error(origin, msg))?;
        if let Action::Set(tokens) | Action::Push(tokens) = &node.action {
            stacks
                .charge(tokens.len())
                .map_err(|msg| self.source_map.error(origin, msg))?;
        }
        let Some(stack) = stacks.stacks.get_mut(usize::from(node.stack)) else {
            self.queue_execution_warning(
                origin,
                format!("Color stack {} is not initialized for use!", node.stack),
            )?;
            return Ok(PdfColor::default());
        };
        let stack = if is_form {
            &mut stack.form
        } else {
            &mut stack.page
        };
        match &node.action {
            Action::Set(tokens) | Action::Push(tokens) => {
                let next =
                    Value::parse(tokens).map_err(|msg| self.source_map.error(origin, msg))?;
                if matches!(node.action, Action::Push(_)) {
                    stack
                        .saved
                        .try_reserve(1)
                        .map_err(|_| self.source_map.error(origin, "could not save PDF color"))?;
                    stack.saved.push(stack.current.clone());
                }
                stack.current = next;
            }
            Action::Pop => {
                let Some(saved) = stack.saved.pop() else {
                    self.queue_execution_warning(
                        origin,
                        format!(
                            "pop empty color {} stack {}",
                            if is_form { "form" } else { "page" },
                            node.stack
                        ),
                    )?;
                    return Ok(PdfColor::default());
                };
                stack.current = saved;
            }
            Action::Current => {}
        }
        let paint = stack.current.paint.clone();
        stacks
            .charge(paint.state_bytes())
            .map_err(|msg| self.source_map.error(origin, msg))?;
        Ok(paint)
    }
}

impl Stacks {
    pub(in crate::tex) fn checkpoint_ready(&self) -> bool {
        self.stacks.is_empty() && self.work == 0
    }
}
