//! Bounded native interpretation of dvips color and background specials.
use crate::source_graphics::Decimal;
use std::io::Write;

const MAX_STACK: usize = 128;
const MAX_PROGRAM_BYTES: usize = 65_536;
const MAX_BACKGROUND_BYTES: usize = 120;
const MAX_PLAN_BYTES: usize = 16 * 1024 * 1024;
const DEFAULT_BLACK: [f64; 4] = [0., 0., 0., 1.];

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum DeviceColor {
    Gray(f64),
    Rgb([f64; 3]),
    Cmyk([f64; 4]),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Literal {
    Black,
    White,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Program {
    color: DeviceColor,
    literal: Literal,
}

impl Program {
    fn default_black() -> Self {
        Self {
            color: DeviceColor::Cmyk(DEFAULT_BLACK),
            literal: Literal::Black,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Background {
    Keep,
    Clear,
    Color(Program),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Action {
    Push(Program),
    Pop,
    Reset(Program),
    Background(Background),
}

struct Page {
    index: usize,
    entry: Vec<Program>,
    exit: Vec<Program>,
    background: Option<Program>,
}

pub(super) struct NativeColors {
    default: Program,
    prescan: Vec<Program>,
    runtime: Vec<Program>,
    background: Option<Program>,
    pages: Vec<Page>,
    bytes: usize,
}

impl Default for NativeColors {
    fn default() -> Self {
        let default = Program::default_black();
        Self {
            default,
            prescan: vec![default],
            runtime: vec![default],
            background: None,
            pages: Vec::new(),
            bytes: 0,
        }
    }
}

impl NativeColors {
    fn charge(&mut self, bytes: usize) -> Result<(), String> {
        self.bytes = self
            .bytes
            .checked_add(bytes)
            .ok_or("source-page color plan allocation overflow")?;
        if self.bytes > MAX_PLAN_BYTES {
            return Err(
                "source-page color plan exceeds 16 MiB cumulative allocation budget".into(),
            );
        }
        Ok(())
    }

    pub(super) fn visit(&mut self, index: usize) -> Result<(), String> {
        if let Some(page) = self.pages.last() {
            if page.index == index {
                return Ok(());
            }
            if page.index > index {
                return Err("source-page color prescan pages are out of order".into());
            }
            self.finish_page()?;
        }
        self.charge(
            std::mem::size_of::<Page>() + self.prescan.len() * std::mem::size_of::<Program>(),
        )?;
        self.pages.push(Page {
            index,
            entry: self.prescan.clone(),
            exit: Vec::new(),
            background: self.background,
        });
        Ok(())
    }

    fn finish_page(&mut self) -> Result<(), String> {
        if self.pages.is_empty() {
            return Ok(());
        }
        self.charge(self.prescan.len() * std::mem::size_of::<Program>())?;
        let exit = self.prescan.clone();
        self.pages.last_mut().expect("checked page").exit = exit;
        Ok(())
    }

    pub(super) fn preflight(&mut self, payload: &[u8]) -> Result<(), String> {
        let Some(action) = parse(payload)? else {
            return Ok(());
        };
        match action {
            Action::Background(background) => {
                let value = match background {
                    Background::Keep => return Ok(()),
                    Background::Clear => None,
                    Background::Color(program) if program.literal == Literal::White => None,
                    Background::Color(program) => Some(program),
                };
                self.background = value;
                if let Some(page) = self.pages.last_mut() {
                    page.background = value;
                }
            }
            Action::Pop => {
                if self.prescan.len() > 1 {
                    self.prescan.pop();
                }
            }
            Action::Push(program) => {
                if self.prescan.len() == MAX_STACK {
                    return Err("source-page color stack exceeds 128 entries".into());
                }
                self.prescan.push(program);
            }
            Action::Reset(program) => {
                self.prescan.clear();
                self.prescan.push(program);
            }
        }
        Ok(())
    }

    pub(super) fn finish(&mut self) -> Result<(), String> {
        self.finish_page()
    }

    pub(super) fn paint_page(
        &mut self,
        index: usize,
        width_bp: f64,
        height_bp: f64,
        content: &mut Vec<u8>,
    ) -> Result<(), String> {
        let (stack, background) = match self.pages.binary_search_by_key(&index, |page| page.index) {
            Ok(i) => (self.pages[i].entry.clone(), self.pages[i].background),
            Err(0) => {
                self.runtime.clear();
                self.runtime.push(self.default);
                return Ok(());
            }
            Err(i) => (self.pages[i - 1].exit.clone(), self.pages[i - 1].background),
        };
        self.runtime = stack;
        if let Some(background) = background {
            content.extend_from_slice(b"q\n");
            write_color(content, background.color, false);
            put!(
                content,
                "0 0 {} {} re f\nQ\n",
                Decimal(width_bp),
                Decimal(height_bp)
            );
        }
        if let Some(foreground) = self
            .runtime
            .last()
            .filter(|program| program.literal != Literal::Black)
        {
            write_color(content, foreground.color, false);
            write_color(content, foreground.color, true);
        }
        Ok(())
    }

    /// Returns whether `payload` was a bounded color special and was handled.
    pub(super) fn render(&mut self, payload: &[u8], content: &mut Vec<u8>) -> Result<bool, String> {
        let Some(action) = parse(payload)? else {
            return Ok(false);
        };
        let color = match action {
            Action::Background(_) => return Ok(true),
            Action::Pop => {
                if self.runtime.len() <= 1 {
                    return Ok(true);
                }
                self.runtime.pop();
                self.runtime.last().expect("baseline color").color
            }
            Action::Push(program) => {
                if self.runtime.len() == MAX_STACK {
                    return Err("source-page color stack exceeds 128 entries".into());
                }
                self.runtime.push(program);
                program.color
            }
            Action::Reset(program) => {
                self.runtime.clear();
                self.runtime.push(program);
                program.color
            }
        };
        write_color(content, color, false);
        write_color(content, color, true);
        Ok(true)
    }
}

fn write_color(content: &mut Vec<u8>, color: DeviceColor, stroke: bool) {
    match color {
        DeviceColor::Gray(g) => put!(
            content,
            "{} {}\n",
            Decimal(g),
            if stroke { "G" } else { "g" }
        ),
        DeviceColor::Rgb(rgb) => {
            let [r, g, b] = rgb.map(Decimal);
            put!(
                content,
                "{r} {g} {b} {}\n",
                if stroke { "RG" } else { "rg" }
            );
        }
        DeviceColor::Cmyk(cmyk) => {
            let [c, m, y, k] = cmyk.map(Decimal);
            put!(
                content,
                "{c} {m} {y} {k} {}\n",
                if stroke { "K" } else { "k" }
            );
        }
    }
}

fn parse(payload: &[u8]) -> Result<Option<Action>, String> {
    let payload = trim(payload);
    if let Some(tail) = payload.strip_prefix(b"background")
        && (tail.is_empty() || tail[0] <= b' ')
    {
        let arguments = trim(tail);
        if arguments.is_empty() {
            return Ok(Some(Action::Background(Background::Keep)));
        }
        if arguments.len() > MAX_BACKGROUND_BYTES {
            return Err("source-page background exceeds 120 bytes".into());
        }
        return Ok(Some(Action::Background(parse_background(arguments)?)));
    }
    let Some(tail) = payload.strip_prefix(b"color") else {
        return Ok(None);
    };
    if !(tail.is_empty() || tail[0] <= b' ') {
        return Ok(None);
    }
    let rest = trim(tail);
    if rest == b"pop" {
        return Ok(Some(Action::Pop));
    }
    if let Some(arguments) = rest.strip_prefix(b"push")
        && (arguments.is_empty() || arguments[0] <= b' ')
    {
        let arguments = trim(arguments);
        if arguments.is_empty() {
            return Err("color push requires a color".into());
        }
        return Ok(Some(Action::Push(parse_program(arguments)?)));
    }
    if rest.is_empty() {
        return Err("color special requires push, pop or a color".into());
    }
    Ok(Some(Action::Reset(parse_program(rest)?)))
}

fn parse_background(arguments: &[u8]) -> Result<Background, String> {
    if let Some(code) = arguments.strip_prefix(b"\"") {
        let code = trim(code);
        let words: Vec<&[u8]> = code
            .split(|byte| byte.is_ascii_whitespace())
            .filter(|word| !word.is_empty())
            .collect();
        if words == [b"newpath".as_slice(), b"clip".as_slice()] {
            return Ok(Background::Clear);
        }
        return Ok(Background::Color(parse_raw(code)?));
    }
    Ok(Background::Color(parse_program(arguments)?))
}

fn parse_program(bytes: &[u8]) -> Result<Program, String> {
    if bytes.len() > MAX_PROGRAM_BYTES {
        return Err("source-page color program exceeds 64 KiB".into());
    }
    if let Some(code) = bytes.strip_prefix(b"\"") {
        return parse_raw(trim(code));
    }
    if let Some(program) = named_color(bytes) {
        return Ok(program);
    }
    let text = std::str::from_utf8(bytes)
        .map_err(|_| "source-page color program must be ASCII".to_string())?;
    let mut words = text.split_ascii_whitespace();
    let model = words.next().ok_or("source-page color program is empty")?;
    let numbers: Vec<&str> = words.collect();
    match model {
        "gray" | "grey" => {
            require_count(model, &numbers, 1)?;
            Ok(Program {
                color: DeviceColor::Gray(number(numbers[0])?),
                literal: Literal::Other,
            })
        }
        "rgb" => {
            require_count(model, &numbers, 3)?;
            Ok(Program {
                color: DeviceColor::Rgb([
                    number(numbers[0])?,
                    number(numbers[1])?,
                    number(numbers[2])?,
                ]),
                literal: Literal::Other,
            })
        }
        "cmyk" => {
            require_count(model, &numbers, 4)?;
            Ok(Program {
                color: DeviceColor::Cmyk([
                    number(numbers[0])?,
                    number(numbers[1])?,
                    number(numbers[2])?,
                    number(numbers[3])?,
                ]),
                literal: Literal::Other,
            })
        }
        "hsb" => Err("source-page HSB colors are unsupported".into()),
        other => Err(format!(
            "unsupported source-page color model or name {other:?}"
        )),
    }
}

fn parse_raw(code: &[u8]) -> Result<Program, String> {
    if code.is_empty() {
        return Err("source-page color program is empty".into());
    }
    if let Some(program) = named_color(code) {
        return Ok(program);
    }
    let text = std::str::from_utf8(code)
        .map_err(|_| "source-page color program must be ASCII".to_string())?;
    let words: Vec<&str> = text.split_ascii_whitespace().collect();
    let Some((operator, operands)) = words.split_last() else {
        return Err("source-page color program is empty".into());
    };
    let color = match *operator {
        "setgray" => {
            if operands.len() != 1 {
                return Err("source-page setgray expects 1 component".into());
            }
            DeviceColor::Gray(number(operands[0])?)
        }
        "setrgbcolor" => {
            if operands.len() != 3 {
                return Err("source-page setrgbcolor expects 3 components".into());
            }
            DeviceColor::Rgb([
                number(operands[0])?,
                number(operands[1])?,
                number(operands[2])?,
            ])
        }
        "setcmykcolor" => {
            if operands.len() != 4 {
                return Err("source-page setcmykcolor expects 4 components".into());
            }
            DeviceColor::Cmyk([
                number(operands[0])?,
                number(operands[1])?,
                number(operands[2])?,
                number(operands[3])?,
            ])
        }
        "sethsbcolor" => return Err("source-page HSB colors are unsupported".into()),
        other => {
            return Err(format!("unsupported source-page color operator {other:?}"));
        }
    };
    Ok(Program {
        color,
        literal: Literal::Other,
    })
}

fn require_count(model: &str, numbers: &[&str], expected: usize) -> Result<(), String> {
    if numbers.len() != expected {
        return Err(format!(
            "source-page {model} color expects {expected} components"
        ));
    }
    Ok(())
}

fn number(text: &str) -> Result<f64, String> {
    if text.is_empty() || text.len() > 64 {
        return Err("invalid source-page color component".into());
    }
    let value: f64 = text
        .parse()
        .map_err(|_| format!("invalid source-page color component {text:?}"))?;
    if !value.is_finite() {
        return Err("source-page color component must be finite".into());
    }
    Ok(value.clamp(0., 1.))
}

fn named_color(name: &[u8]) -> Option<Program> {
    let (cmyk, literal) = match name {
        b"GreenYellow" => ([0.15, 0.0, 0.69, 0.0], Literal::Other),
        b"Yellow" => ([0.0, 0.0, 1.0, 0.0], Literal::Other),
        b"Goldenrod" => ([0.0, 0.1, 0.84, 0.0], Literal::Other),
        b"Dandelion" => ([0.0, 0.29, 0.84, 0.0], Literal::Other),
        b"Apricot" => ([0.0, 0.32, 0.52, 0.0], Literal::Other),
        b"Peach" => ([0.0, 0.5, 0.7, 0.0], Literal::Other),
        b"Melon" => ([0.0, 0.46, 0.5, 0.0], Literal::Other),
        b"YellowOrange" => ([0.0, 0.42, 1.0, 0.0], Literal::Other),
        b"Orange" => ([0.0, 0.61, 0.87, 0.0], Literal::Other),
        b"BurntOrange" => ([0.0, 0.51, 1.0, 0.0], Literal::Other),
        b"Bittersweet" => ([0.0, 0.75, 1.0, 0.24], Literal::Other),
        b"RedOrange" => ([0.0, 0.77, 0.87, 0.0], Literal::Other),
        b"Mahogany" => ([0.0, 0.85, 0.87, 0.35], Literal::Other),
        b"Maroon" => ([0.0, 0.87, 0.68, 0.32], Literal::Other),
        b"BrickRed" => ([0.0, 0.89, 0.94, 0.28], Literal::Other),
        b"Red" => ([0.0, 1.0, 1.0, 0.0], Literal::Other),
        b"OrangeRed" => ([0.0, 1.0, 0.5, 0.0], Literal::Other),
        b"RubineRed" => ([0.0, 1.0, 0.13, 0.0], Literal::Other),
        b"WildStrawberry" => ([0.0, 0.96, 0.39, 0.0], Literal::Other),
        b"Salmon" => ([0.0, 0.53, 0.38, 0.0], Literal::Other),
        b"CarnationPink" => ([0.0, 0.63, 0.0, 0.0], Literal::Other),
        b"Magenta" => ([0.0, 1.0, 0.0, 0.0], Literal::Other),
        b"VioletRed" => ([0.0, 0.81, 0.0, 0.0], Literal::Other),
        b"Rhodamine" => ([0.0, 0.82, 0.0, 0.0], Literal::Other),
        b"Mulberry" => ([0.34, 0.9, 0.0, 0.02], Literal::Other),
        b"RedViolet" => ([0.07, 0.9, 0.0, 0.34], Literal::Other),
        b"Fuchsia" => ([0.47, 0.91, 0.0, 0.08], Literal::Other),
        b"Lavender" => ([0.0, 0.48, 0.0, 0.0], Literal::Other),
        b"Thistle" => ([0.12, 0.59, 0.0, 0.0], Literal::Other),
        b"Orchid" => ([0.32, 0.64, 0.0, 0.0], Literal::Other),
        b"DarkOrchid" => ([0.4, 0.8, 0.2, 0.0], Literal::Other),
        b"Purple" => ([0.45, 0.86, 0.0, 0.0], Literal::Other),
        b"Plum" => ([0.5, 1.0, 0.0, 0.0], Literal::Other),
        b"Violet" => ([0.79, 0.88, 0.0, 0.0], Literal::Other),
        b"RoyalPurple" => ([0.75, 0.9, 0.0, 0.0], Literal::Other),
        b"BlueViolet" => ([0.86, 0.91, 0.0, 0.04], Literal::Other),
        b"Periwinkle" => ([0.57, 0.55, 0.0, 0.0], Literal::Other),
        b"CadetBlue" => ([0.62, 0.57, 0.23, 0.0], Literal::Other),
        b"CornflowerBlue" => ([0.65, 0.13, 0.0, 0.0], Literal::Other),
        b"MidnightBlue" => ([0.98, 0.13, 0.0, 0.43], Literal::Other),
        b"NavyBlue" => ([0.94, 0.54, 0.0, 0.0], Literal::Other),
        b"RoyalBlue" => ([1.0, 0.5, 0.0, 0.0], Literal::Other),
        b"Blue" => ([1.0, 1.0, 0.0, 0.0], Literal::Other),
        b"Cerulean" => ([0.94, 0.11, 0.0, 0.0], Literal::Other),
        b"Cyan" => ([1.0, 0.0, 0.0, 0.0], Literal::Other),
        b"ProcessBlue" => ([0.96, 0.0, 0.0, 0.0], Literal::Other),
        b"SkyBlue" => ([0.62, 0.0, 0.12, 0.0], Literal::Other),
        b"Turquoise" => ([0.85, 0.0, 0.2, 0.0], Literal::Other),
        b"TealBlue" => ([0.86, 0.0, 0.34, 0.02], Literal::Other),
        b"Aquamarine" => ([0.82, 0.0, 0.3, 0.0], Literal::Other),
        b"BlueGreen" => ([0.85, 0.0, 0.33, 0.0], Literal::Other),
        b"Emerald" => ([1.0, 0.0, 0.5, 0.0], Literal::Other),
        b"JungleGreen" => ([0.99, 0.0, 0.52, 0.0], Literal::Other),
        b"SeaGreen" => ([0.69, 0.0, 0.5, 0.0], Literal::Other),
        b"Green" => ([1.0, 0.0, 1.0, 0.0], Literal::Other),
        b"ForestGreen" => ([0.91, 0.0, 0.88, 0.12], Literal::Other),
        b"PineGreen" => ([0.92, 0.0, 0.59, 0.25], Literal::Other),
        b"LimeGreen" => ([0.5, 0.0, 1.0, 0.0], Literal::Other),
        b"YellowGreen" => ([0.44, 0.0, 0.74, 0.0], Literal::Other),
        b"SpringGreen" => ([0.26, 0.0, 0.76, 0.0], Literal::Other),
        b"RawSienna" => ([0.0, 0.72, 1.0, 0.45], Literal::Other),
        b"Sepia" => ([0.0, 0.83, 1.0, 0.7], Literal::Other),
        b"Brown" => ([0.0, 0.81, 1.0, 0.6], Literal::Other),
        b"Tan" => ([0.14, 0.42, 0.56, 0.0], Literal::Other),
        b"Gray" => ([0.0, 0.0, 0.0, 0.5], Literal::Other),
        b"Black" => ([0.0, 0.0, 0.0, 1.0], Literal::Black),
        b"White" => ([0.0, 0.0, 0.0, 0.0], Literal::White),
        _ => return None,
    };
    Some(Program {
        color: DeviceColor::Cmyk(cmyk),
        literal,
    })
}

fn trim(mut bytes: &[u8]) -> &[u8] {
    while bytes.first().is_some_and(|byte| *byte <= b' ') {
        bytes = &bytes[1..];
    }
    while bytes.last().is_some_and(|byte| *byte <= b' ') {
        bytes = &bytes[..bytes.len() - 1];
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program(payload: &[u8]) -> Program {
        match parse(payload).unwrap().unwrap() {
            Action::Push(program) | Action::Reset(program) => program,
            Action::Background(Background::Color(program)) => program,
            action => panic!("expected color program, got {action:?}"),
        }
    }

    #[test]
    fn numeric_named_and_raw_programs_are_bounded() {
        assert_eq!(program(b"color push gray .4").color, DeviceColor::Gray(0.4));
        assert_eq!(
            program(b"color push grey 0.4").color,
            DeviceColor::Gray(0.4)
        );
        assert_eq!(
            program(b"color push rgb 1 0 .5").color,
            DeviceColor::Rgb([1., 0., 0.5])
        );
        assert_eq!(
            program(b"color push cmyk .1 .2 .3 .4").color,
            DeviceColor::Cmyk([0.1, 0.2, 0.3, 0.4])
        );
        assert_eq!(
            program(b"color push  Black").color,
            DeviceColor::Cmyk([0., 0., 0., 1.])
        );
        assert_eq!(
            program(b"color push White").color,
            DeviceColor::Cmyk([0., 0., 0., 0.])
        );
        assert_eq!(
            program(b"color push Red").color,
            DeviceColor::Cmyk([0., 1., 1., 0.])
        );
        assert_eq!(
            program(b"color push \"0.25 setgray").color,
            DeviceColor::Gray(0.25)
        );
        assert_eq!(
            program(b"color push \"0.1 0.2 0.3 setrgbcolor").color,
            DeviceColor::Rgb([0.1, 0.2, 0.3])
        );
        assert_eq!(
            program(b"color push \"0.1 0.2 0.3 0.4 setcmykcolor").color,
            DeviceColor::Cmyk([0.1, 0.2, 0.3, 0.4])
        );
        assert_eq!(
            program(b"color push rgb 2 -1 .5").color,
            DeviceColor::Rgb([1., 0., 0.5])
        );
        assert_eq!(
            parse(b" color   rgb 0 .5 0 \n").unwrap(),
            Some(Action::Reset(Program {
                color: DeviceColor::Rgb([0., 0.5, 0.]),
                literal: Literal::Other,
            }))
        );
        assert_eq!(parse(b"color pop").unwrap(), Some(Action::Pop));
        assert_eq!(
            parse(b"color rgb 1 0 0").unwrap(),
            Some(Action::Reset(program(b"color push rgb 1 0 0")))
        );
        assert_eq!(parse(b"driver:\\relax").unwrap(), None);
        assert_eq!(parse(b"colorful").unwrap(), None);
    }

    #[test]
    fn background_declarations_distinguish_keep_colors_and_clear() {
        assert_eq!(
            parse(b"background").unwrap(),
            Some(Action::Background(Background::Keep))
        );
        assert_eq!(
            parse(b"background rgb .9 .95 1").unwrap(),
            Some(Action::Background(Background::Color(Program {
                color: DeviceColor::Rgb([0.9, 0.95, 1.]),
                literal: Literal::Other,
            })))
        );
        assert_eq!(
            parse(b"background \"newpath clip").unwrap(),
            Some(Action::Background(Background::Clear))
        );
        assert_eq!(
            parse(b"background White").unwrap(),
            Some(Action::Background(Background::Color(Program {
                color: DeviceColor::Cmyk([0., 0., 0., 0.]),
                literal: Literal::White,
            })))
        );
    }

    #[test]
    fn malformed_and_unsupported_color_programs_fail() {
        for payload in [
            b"color push".as_slice(),
            b"color push hsb 0 0 0",
            b"color push rgb 1 0",
            b"color push rgb 1 x 0",
            b"color push rgb NaN 0 0",
            b"color push setgray .5",
            b"color push \"0.5 setlinewidth",
            b"color push \"1 setgray 2 setgray",
            b"background \"0.5 setgray extra",
            b"background UnknownColor",
        ] {
            assert!(parse(payload).is_err(), "accepted {payload:?}");
        }
        assert!(parse(&[b' '; MAX_BACKGROUND_BYTES + 2]).is_ok());
        let mut long = b"background ".to_vec();
        long.extend(std::iter::repeat_n(b'0', MAX_BACKGROUND_BYTES + 1));
        assert!(parse(&long).unwrap_err().contains("120"));
        let mut program = b"color push ".to_vec();
        program.extend(std::iter::repeat_n(b'x', MAX_PROGRAM_BYTES + 1));
        assert!(parse(&program).unwrap_err().contains("64 KiB"));
    }

    #[test]
    fn plan_persists_nested_and_background_state_across_pages() {
        let mut colors = NativeColors::default();
        colors.visit(0).unwrap();
        colors.preflight(b"color push rgb 1 0 0").unwrap();
        colors.visit(1).unwrap();
        colors.preflight(b"background rgb .9 .95 1").unwrap();
        colors.preflight(b"color push rgb 0 .5 0").unwrap();
        colors.preflight(b"color pop").unwrap();
        colors.visit(2).unwrap();
        colors.preflight(b"background \"newpath clip").unwrap();
        colors.preflight(b"color pop").unwrap();
        colors.finish().unwrap();

        let mut page = Vec::new();
        colors.paint_page(0, 612., 792., &mut page).unwrap();
        assert!(
            page.is_empty(),
            "default Black and no background paint nothing"
        );
        page.clear();
        colors.paint_page(1, 612., 792., &mut page).unwrap();
        assert_eq!(
            page,
            b"q\n0.9 0.95 1 rg\n0 0 612 792 re f\nQ\n1 0 0 rg\n1 0 0 RG\n"
        );
        page.clear();
        colors.paint_page(2, 612., 792., &mut page).unwrap();
        assert_eq!(
            page, b"1 0 0 rg\n1 0 0 RG\n",
            "entry color persists across the page while nopagecolor clears the background"
        );
        page.clear();
        colors.render(b"color pop", &mut page).unwrap();
        assert_eq!(page, b"0 0 0 1 k\n0 0 0 1 K\n");

        let mut page = Vec::new();
        let mut colors = NativeColors::default();
        colors.visit(0).unwrap();
        colors.finish().unwrap();
        colors.paint_page(0, 612., 792., &mut page).unwrap();
        assert!(page.is_empty());
        colors.render(b"color push rgb 1 0 0", &mut page).unwrap();
        colors
            .render(b"color push cmyk 1 0 0 0", &mut page)
            .unwrap();
        colors.render(b"color pop", &mut page).unwrap();
        assert_eq!(
            String::from_utf8(page).unwrap(),
            "1 0 0 rg\n1 0 0 RG\n1 0 0 0 k\n1 0 0 0 K\n1 0 0 rg\n1 0 0 RG\n"
        );
    }

    #[test]
    fn stack_depth_is_bounded() {
        let mut colors = NativeColors::default();
        colors.visit(0).unwrap();
        for _ in 1..MAX_STACK {
            colors.preflight(b"color push gray 0").unwrap();
        }
        assert!(
            colors
                .preflight(b"color push gray 0")
                .unwrap_err()
                .contains("128")
        );
    }
}
