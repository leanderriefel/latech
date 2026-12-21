//! Graphics state and bounded native glyph transport. Device coordinates remain
//! independent of PDF points, so the dvips grid can have scaled-point precision.
use super::{Composite, MAX_DEPTH, Task, Value, Vm, number};
use crate::pdfmark::oc::OcProperty;
use std::{collections::BTreeMap, fmt::Write, rc::Rc};

pub(crate) type Matrix = [f64; 6];
const IDENTITY: Matrix = [1., 0., 0., 1., 0., 0.];
const MAX_PATH: usize = 65_536;

pub(crate) enum Draw {
    Graphics(Vec<u8>),
    Glyph {
        prefix: Vec<u8>,
        matrix: Matrix,
    },
    BeginMarkedContent {
        tag: Rc<str>,
        mcid: Option<u32>,
        property: Option<OcProperty>,
    },
    EndMarkedContent,
}

#[derive(Clone, PartialEq)]
enum Segment {
    Move([f64; 2]),
    Line([f64; 2]),
    Curve([[f64; 2]; 3]),
    Close,
}

#[derive(Clone, PartialEq)]
struct Clip {
    path: Vec<Segment>,
    even_odd: bool,
}

#[derive(Clone, Copy, PartialEq)]
struct NativeGlyph {
    capability: usize,
    slot: u8,
    advance: [f64; 2],
    base: [f64; 2],
}

#[derive(Clone, PartialEq)]
struct Dash {
    // PostScript returns the original array from currentdash, while the
    // stroke pattern uses the numbers captured when setdash executed.
    source: Value,
    lengths: Vec<f64>,
    phase: f64,
}

#[derive(Clone, PartialEq)]
struct State {
    ctm: Matrix,
    point: Option<[f64; 2]>,
    start: Option<[f64; 2]>,
    path: Vec<Segment>,
    clips: Vec<Clip>,
    color: [f64; 4],
    channels: usize,
    font: Option<NativeGlyph>,
    linewidth: f64,
    linecap: i32,
    linejoin: i32,
    miterlimit: f64,
    dash: Dash,
}

impl State {
    fn new(ctm: Matrix) -> Self {
        Self {
            ctm,
            point: None,
            start: None,
            path: Vec::new(),
            clips: Vec::new(),
            color: [0.; 4],
            channels: 1,
            font: None,
            linewidth: 1.,
            linecap: 0,
            linejoin: 0,
            miterlimit: 10.,
            dash: Dash {
                source: Value::Array(0, false),
                lengths: Vec::new(),
                phase: 0.,
            },
        }
    }
}

pub(super) struct Saved {
    global: bool,
    dictionaries: Vec<Composite<BTreeMap<Rc<str>, Value>>>,
    arrays: Vec<Composite<Vec<Value>>>,
    strings: Vec<Composite<Vec<u8>>>,
    page_device_snapshots: usize,
    state: State,
    stack: Vec<State>,
}

pub(super) struct Graphics {
    default: Matrix,
    page: Option<[f64; 2]>,
    state: State,
    stack: Vec<State>,
    output_scale: f64,
    draws: Vec<(usize, Draw)>,
    drew: bool,
    showpages: usize,
    glyph_generation: usize,
    active_glyph: Option<usize>,
    revision: usize,
    encapsulated: bool,
}

pub(super) struct Mask {
    width: usize,
    height: usize,
    polarity: bool,
    image: Matrix,
    ctm: Matrix,
    stack_depth: usize,
    revision: usize,
}

impl Graphics {
    pub(super) fn new() -> Self {
        Self {
            default: IDENTITY,
            page: None,
            state: State::new(IDENTITY),
            stack: Vec::new(),
            output_scale: 1.,
            draws: Vec::new(),
            drew: false,
            showpages: 0,
            glyph_generation: 0,
            active_glyph: None,
            revision: 0,
            encapsulated: false,
        }
    }

    pub(super) fn permits_device_setup(&self) -> bool {
        !self.drew && self.stack.is_empty() && self.state == State::new(self.default)
    }
}

impl Vm {
    pub(crate) fn native_device(&mut self, points_per_unit: f64) {
        self.graphics.output_scale = points_per_unit;
        self.graphics.default = [1. / points_per_unit, 0., 0., 1. / points_per_unit, 0., 0.];
        self.graphics.state.ctm = self.graphics.default;
    }

    pub(crate) fn native_page(&mut self, width: f64, height: f64) -> Result<(), String> {
        finite_point([width, height])?;
        if width <= 0. || height <= 0. {
            return Err("PostScript native page dimensions must be positive".into());
        }
        self.graphics.page = Some([width, height]);
        Ok(())
    }

    pub(crate) fn call(&mut self, name: &str, values: &[f64]) -> Result<(), String> {
        for value in values {
            self.push(Value::Real(*value))?;
        }
        self.token(Value::Name(name.into(), true))
    }

    pub(crate) fn run_eps(&mut self, source: &[u8]) -> Result<(), String> {
        // EPS can define globals or leave extra operands, dictionaries and
        // saves. Only the graphics state and special.pro page shims cross
        // into this VM, and only paint crosses back into the document.
        let mut figure = Vm::new();
        figure.work = self.work;
        figure.bytes = self.bytes;
        figure.steps(source.len().div_ceil(64))?;
        figure.charge(state_bytes(&self.graphics.state))?;
        figure.graphics = Graphics {
            default: self.graphics.default,
            page: self.graphics.page,
            state: self.graphics.state.clone(),
            output_scale: self.graphics.output_scale,
            showpages: self.graphics.showpages,
            encapsulated: true,
            ..Graphics::new()
        };
        figure.graphics.state.font = None;
        let Value::Array(id, executable) = &self.graphics.state.dash.source else {
            unreachable!("dash source is always an array");
        };
        if *id != 0 {
            let dash = &self.arrays[*id];
            if dash.value.iter().any(|value| number(value).is_err()) {
                return Err("EPS requires a numeric inherited dash array".into());
            }
            figure.global = dash.global;
            figure.graphics.state.dash.source = figure.array(dash.value.clone(), *executable)?;
            figure.global = false;
        }
        for name in ["showpage", "erasepage", "copypage", "setpagedevice"] {
            let Some(Value::Array(id, true)) = self.lookup(name) else {
                return Err(format!(
                    "PostScript special.pro must define an EPS {name} procedure"
                ));
            };
            let code = self.arrays[id].value.as_slice();
            if !code.is_empty()
                && !matches!(code, [Value::Name(op, true) | Value::Operator(op)] if op.as_ref() == "pop")
            {
                return Err(format!(
                    "unsupported EPS {name} procedure in PostScript special.pro"
                ));
            }
            let value = figure.array(code.to_vec(), true)?;
            figure.store(1, name.into(), value)?;
        }
        figure.run(source)?;
        self.work = figure.work;
        self.bytes = figure.bytes;
        self.graphics.drew |= figure.graphics.drew;
        self.graphics.draws.append(&mut figure.graphics.draws);
        Ok(())
    }

    pub(crate) fn native_glyph(
        &mut self,
        slot: u8,
        x: f64,
        y: f64,
        advance: [f64; 2],
        base: [f64; 2],
    ) -> Result<(), String> {
        self.graphics.glyph_generation += 1;
        self.graphics.active_glyph = Some(self.graphics.glyph_generation);
        self.graphics.state.font = Some(NativeGlyph {
            capability: self.graphics.glyph_generation,
            slot,
            advance,
            base,
        });
        self.call("a", &[x, y])?;
        let text = self.string(vec![slot])?;
        self.push(text)?;
        self.call("p", &[])?;
        // An explicitly selected native font is valid only for the current
        // caller-provided glyph. Other character/font operations must fail.
        self.graphics.state.font = None;
        self.graphics.active_glyph = None;
        Ok(())
    }

    pub(crate) fn draws(&mut self) -> std::vec::Drain<'_, (usize, Draw)> {
        self.graphics.draws.drain(..)
    }

    pub(crate) fn showpages(&self) -> usize {
        self.graphics.showpages
    }

    pub(super) fn pdfmark_rect(&self, [x1, y1, x2, y2]: [f64; 4]) -> Result<[f64; 4], String> {
        let mut rect = [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        for point in [[x1, y1], [x1, y2], [x2, y1], [x2, y2]] {
            let [x, y] =
                point_at(self.graphics.state.ctm, point).map(|n| n * self.graphics.output_scale);
            let x = super::pdfmark::checked_pdf_number(x)?;
            let y = super::pdfmark::checked_pdf_number(y)?;
            rect = [
                rect[0].min(x),
                rect[1].min(y),
                rect[2].max(x),
                rect[3].max(y),
            ];
        }
        Ok(rect)
    }

    pub(super) fn pdfmark_border(&self, [rx, ry, width]: [f64; 3]) -> Result<[f64; 3], String> {
        let [a, b, c, d, _, _] = self.graphics.state.ctm;
        let sx = a.hypot(b) * self.graphics.output_scale;
        let sy = c.hypot(d) * self.graphics.output_scale;
        if width != 0.
            && ((sx - sy).abs() > 1e-10 * sx.max(sy)
                || (a * c + b * d).abs() > 1e-10 * a.hypot(b) * c.hypot(d))
        {
            return Err(
                "pdfmark with a nonzero border width requires uniform user-space scaling".into(),
            );
        }
        let mut border = [rx * sx, ry * sy, width * sx];
        for component in &mut border {
            *component = super::pdfmark::checked_pdf_number(*component)?;
        }
        Ok(border)
    }

    pub(crate) fn graphics_balanced(&self) -> Result<(), String> {
        if !self.graphics.stack.is_empty() || self.saves.iter().any(Option::is_some) {
            return Err("PostScript page leaves unmatched gsave/save state".into());
        }
        Ok(())
    }

    fn scalar(&mut self) -> Result<f64, String> {
        number(&self.pop()?)
    }

    fn pair(&mut self) -> Result<[f64; 2], String> {
        let y = self.scalar()?;
        Ok([self.scalar()?, y])
    }

    fn matrix_value(&self, value: &Value) -> Result<Matrix, String> {
        let Value::Array(id, _) = value else {
            return Err("PostScript typecheck: matrix array required".into());
        };
        let values = &self.arrays[*id].value;
        if values.len() != 6 {
            return Err("PostScript rangecheck: matrix length".into());
        }
        let mut m = IDENTITY;
        for (i, v) in values.iter().enumerate() {
            m[i] = number(v)?;
        }
        finite(m)?;
        Ok(m)
    }

    fn write_matrix(&mut self, value: Value, m: Matrix) -> Result<(), String> {
        finite(m)?;
        let Value::Array(id, _) = value else {
            return Err("PostScript typecheck: matrix array required".into());
        };
        if self.arrays[id].value.len() != 6 {
            return Err("PostScript rangecheck: matrix length".into());
        }
        self.arrays[id].value = m.into_iter().map(Value::Real).collect();
        self.push(value)
    }

    fn segment(&mut self, segment: Segment) -> Result<(), String> {
        match &segment {
            Segment::Move(p) | Segment::Line(p) => finite_point(*p)?,
            Segment::Curve(points) => {
                for point in points {
                    finite_point(*point)?;
                }
            }
            Segment::Close => {}
        }
        if matches!(segment, Segment::Move(_))
            && matches!(self.graphics.state.path.last(), Some(Segment::Move(_)))
        {
            *self.graphics.state.path.last_mut().unwrap() = segment;
            return Ok(());
        }
        if self.graphics.state.path.len() == MAX_PATH {
            return Err("PostScript path exceeds 65536 segments".into());
        }
        self.charge(std::mem::size_of::<Segment>())?;
        self.graphics.state.path.push(segment);
        Ok(())
    }

    fn user_point(&self) -> Result<[f64; 2], String> {
        let point = self
            .graphics
            .state
            .point
            .ok_or("PostScript nocurrentpoint")?;
        let point = point_at(inverse(self.graphics.state.ctm)?, point);
        finite_point(point)?;
        Ok(point)
    }

    fn prefix(&self) -> Result<String, String> {
        let mut out = String::from("q\n");
        let state = &self.graphics.state;
        for clip in &state.clips {
            path_pdf(&mut out, &clip.path, self.graphics.output_scale)?;
            out.push_str(if clip.even_odd { "W* n\n" } else { "W n\n" });
        }
        for n in &state.color[..state.channels] {
            // Retain existing black/white output while keeping small color
            // components from being rounded away by fixed decimal precision.
            if *n == 0. || *n == 1. {
                write!(out, "{n:.10}").unwrap();
            } else {
                pdf_number(&mut out, *n);
            }
            out.push(' ');
        }
        out.push_str(match state.channels {
            1 => "g\n",
            3 => "rg\n",
            _ => "k\n",
        });
        Ok(out)
    }

    pub(super) fn draw(&mut self, draw: Draw) -> Result<(), String> {
        let bytes = match &draw {
            Draw::Graphics(v) => v.len(),
            Draw::Glyph { prefix, .. } => prefix.len(),
            Draw::BeginMarkedContent { tag, property, .. } => {
                tag.len() + property.as_ref().map_or(0, OcProperty::allocated_bytes)
            }
            Draw::EndMarkedContent => 0,
        };
        self.charge(bytes + std::mem::size_of::<(usize, Draw)>())?;
        self.graphics.draws.push((self.graphics.showpages, draw));
        self.graphics.drew = true;
        Ok(())
    }

    fn stroke(&mut self) -> Result<(), String> {
        self.steps(self.graphics.state.path.len())?;
        let state = &self.graphics.state;
        if !state.path.is_empty() {
            // The path is already in device coordinates, potentially built
            // under several CTMs. Express it in the stroke-time user space so
            // PDF applies that CTM to both the path and the pen. In particular,
            // nonuniform scale/shear must not be reduced to a scalar width.
            let inverse = inverse(state.ctm)
                .map_err(|e| format!("{e}; stroke requires an invertible stroke-time matrix"))?;
            let matrix = state.ctm.map(|n| n * self.graphics.output_scale);
            finite(matrix)?;
            let mut out = self.prefix()?;
            for n in &state.color[..state.channels] {
                pdf_number(&mut out, *n);
                out.push(' ');
            }
            out.push_str(match state.channels {
                1 => "G\n",
                3 => "RG\n",
                _ => "K\n",
            });
            for n in matrix {
                pdf_number(&mut out, n);
                out.push(' ');
            }
            out.push_str("cm\n");
            pdf_number(&mut out, state.linewidth);
            writeln!(out, " w\n{} J\n{} j", state.linecap, state.linejoin).unwrap();
            pdf_number(&mut out, state.miterlimit);
            out.push_str(" M\n[");
            for n in &state.dash.lengths {
                pdf_number(&mut out, *n);
                out.push(' ');
            }
            out.push_str("] ");
            pdf_number(&mut out, state.dash.phase);
            out.push_str(" d\n");
            for segment in &state.path {
                let (points, command): (&[_], _) = match segment {
                    Segment::Move(p) => (std::slice::from_ref(p), "m\n"),
                    Segment::Line(p) => (std::slice::from_ref(p), "l\n"),
                    Segment::Curve(p) => (p, "c\n"),
                    Segment::Close => (&[], "h\n"),
                };
                for p in points {
                    let p = point_at(inverse, *p);
                    finite_point(p)?;
                    for n in p {
                        pdf_number(&mut out, n);
                        out.push(' ');
                    }
                }
                out.push_str(command);
                if out.len() > super::MAX_BYTES {
                    return Err("PostScript stroke exceeds 16 MiB output budget".into());
                }
            }
            out.push_str("S\nQ\n");
            self.draw(Draw::Graphics(out.into_bytes()))?;
        }
        let state = &mut self.graphics.state;
        state.path.clear();
        state.point = None;
        state.start = None;
        Ok(())
    }

    pub(super) fn finish_mask(&mut self, mask: Mask) -> Result<(), String> {
        // Empty or uniform masks must consume work too, even when they emit
        // no PDF bytes and therefore do not exhaust the allocation budget.
        self.steps(mask.width * mask.height)?;
        if self.graphics.revision != mask.revision {
            return Err("PostScript imagemask datasource changes graphics state; graphics in image sources are not implemented".into());
        }
        if self.stack.len() != mask.stack_depth + 1 {
            return Err("PostScript imagemask datasource must leave one string".into());
        }
        let Value::String(id, start, len) = self.pop()? else {
            return Err("PostScript imagemask datasource must return a string".into());
        };
        let needed = mask.width.div_ceil(8) * mask.height;
        let data = self.strings[id].value[start..start + len].get(..needed).ok_or("PostScript imagemask datasource is shorter than image data; incremental sources are not implemented")?;
        let image_to_device = multiply(
            mask.ctm,
            multiply(
                inverse(mask.image)?,
                [
                    mask.width as f64,
                    0.,
                    0.,
                    -(mask.height as f64),
                    0.,
                    mask.height as f64,
                ],
            ),
        );
        finite(image_to_device)?;
        let mut out = self.prefix()?;
        let mut all_paint = true;
        let mut any_paint = false;
        for row in 0..mask.height {
            for column in 0..mask.width {
                let bit =
                    data[row * mask.width.div_ceil(8) + column / 8] & (128 >> (column % 8)) != 0;
                let paint = bit == mask.polarity;
                all_paint &= paint;
                any_paint |= paint;
            }
        }
        if !any_paint {
            return Ok(());
        }
        if all_paint {
            let vertices =
                [[0., 0.], [1., 0.], [1., 1.], [0., 1.]].map(|p| point_at(image_to_device, p));
            for (index, p) in vertices.into_iter().enumerate() {
                writeln!(
                    out,
                    "{:.10} {:.10} {}",
                    p[0] * self.graphics.output_scale,
                    p[1] * self.graphics.output_scale,
                    if index == 0 { "m" } else { "l" }
                )
                .unwrap();
            }
            out.push_str("h f\nQ\n");
            return self.draw(Draw::Graphics(out.into_bytes()));
        }
        for n in image_to_device {
            write!(out, "{:.10} ", n * self.graphics.output_scale).unwrap();
        }
        out.push_str("cm\nBI /W ");
        writeln!(
            out,
            "{} /H {} /IM true /BPC 1 /D [{}] /F /AHx ID",
            mask.width,
            mask.height,
            if mask.polarity { "1 0" } else { "0 1" }
        )
        .unwrap();
        for byte in data {
            write!(out, "{byte:02X}").unwrap();
        }
        out.push_str(">\nEI\nQ\n");
        self.draw(Draw::Graphics(out.into_bytes()))
    }

    pub(super) fn graphics_operation(
        &mut self,
        name: &str,
        tasks: &mut Vec<Task>,
    ) -> Result<(), String> {
        if self.graphics.encapsulated && matches!(name, "imagemask" | "showpage") {
            return Err("EPS supports vector paint without direct page submission".into());
        }
        if !matches!(
            name,
            "matrix"
                | "currentmatrix"
                | "defaultmatrix"
                | "invertmatrix"
                | "concatmatrix"
                | "transform"
                | "itransform"
                | "dtransform"
                | "idtransform"
                | "currentpoint"
                | "currentlinewidth"
                | "currentlinecap"
                | "currentlinejoin"
                | "currentmiterlimit"
                | "currentdash"
                | "currentgray"
                | "currentrgbcolor"
                | "currentcmykcolor"
        ) {
            self.graphics.revision += 1;
        }
        match name {
            "matrix" => {
                let m = self.array(IDENTITY.into_iter().map(Value::Real).collect(), false)?;
                self.push(m)?;
            }
            "currentmatrix" | "defaultmatrix" => {
                let destination = self.pop()?;
                let m = if name == "currentmatrix" {
                    self.graphics.state.ctm
                } else {
                    self.graphics.default
                };
                self.write_matrix(destination, m)?;
            }
            "setmatrix" | "concat" => {
                let raw = self.pop()?;
                let m = self.matrix_value(&raw)?;
                self.graphics.state.ctm = if name == "concat" {
                    multiply(self.graphics.state.ctm, m)
                } else {
                    m
                };
                finite(self.graphics.state.ctm)?;
            }
            "invertmatrix" => {
                let destination = self.pop()?;
                let raw = self.pop()?;
                self.write_matrix(destination, inverse(self.matrix_value(&raw)?)?)?;
            }
            "concatmatrix" => {
                let destination = self.pop()?;
                let second = self.pop()?;
                let first = self.pop()?;
                // PostScript matrices are row vectors; the right-hand matrix
                // transforms after the left-hand one.
                self.write_matrix(
                    destination,
                    multiply(self.matrix_value(&second)?, self.matrix_value(&first)?),
                )?;
            }
            "translate" | "scale" | "rotate" => {
                let destination = if matches!(self.stack.last(), Some(Value::Array(..))) {
                    Some(self.pop()?)
                } else {
                    None
                };
                let m = if name == "rotate" {
                    let angle = self.scalar()?.to_radians();
                    let (s, c) = angle.sin_cos();
                    [c, s, -s, c, 0., 0.]
                } else {
                    let [x, y] = self.pair()?;
                    if name == "translate" {
                        [1., 0., 0., 1., x, y]
                    } else {
                        [x, 0., 0., y, 0., 0.]
                    }
                };
                if let Some(destination) = destination {
                    self.write_matrix(destination, m)?;
                } else {
                    self.graphics.state.ctm = multiply(self.graphics.state.ctm, m);
                    finite(self.graphics.state.ctm)?;
                }
            }
            "transform" | "itransform" | "dtransform" | "idtransform" => {
                let mut m = if matches!(self.stack.last(), Some(Value::Array(..))) {
                    let raw = self.pop()?;
                    self.matrix_value(&raw)?
                } else {
                    self.graphics.state.ctm
                };
                let point = self.pair()?;
                if name.starts_with('i') {
                    m = inverse(m)?;
                }
                if name.contains("dtransform") {
                    m[4] = 0.;
                    m[5] = 0.;
                }
                let [x, y] = point_at(m, point);
                finite_point([x, y])?;
                self.push(Value::Real(x))?;
                self.push(Value::Real(y))?;
            }
            "gsave" => {
                if self.graphics.stack.len() == MAX_DEPTH {
                    return Err("PostScript graphics stack exceeds 128".into());
                }
                self.charge(state_bytes(&self.graphics.state))?;
                self.graphics.stack.push(self.graphics.state.clone());
            }
            "grestore" => {
                if let Some(id) = self.saves.iter().rposition(Option::is_some) {
                    let saved = self.saves[id].as_ref().unwrap();
                    if self.graphics.stack.len() > saved.stack.len() {
                        self.graphics.state = self.graphics.stack.pop().unwrap();
                    } else {
                        // save supplies an implicit graphics boundary. grestore
                        // may restore it repeatedly but cannot pop below it.
                        self.charge(state_bytes(&saved.state))?;
                        self.graphics.state = self.saves[id].as_ref().unwrap().state.clone();
                    }
                } else if let Some(state) = self.graphics.stack.pop() {
                    self.graphics.state = state;
                }
            }
            "save" => {
                if self.saves.iter().filter(|v| v.is_some()).count() == MAX_DEPTH {
                    return Err("PostScript save stack exceeds 128".into());
                }
                let bytes = self
                    .dictionaries
                    .iter()
                    .map(|d| d.value.len() * 96 + 64)
                    .sum::<usize>()
                    + self
                        .arrays
                        .iter()
                        .map(|a| a.value.len() * std::mem::size_of::<Value>() + 32)
                        .sum::<usize>()
                    + self
                        .strings
                        .iter()
                        .map(|s| s.value.len() + 32)
                        .sum::<usize>()
                    + state_bytes(&self.graphics.state)
                    + self.graphics.stack.iter().map(state_bytes).sum::<usize>();
                self.charge(bytes)?;
                let saved = Saved {
                    global: self.global,
                    dictionaries: self.dictionaries.clone(),
                    arrays: self.arrays.clone(),
                    strings: self.strings.clone(),
                    page_device_snapshots: self.page_device.snapshot_count(),
                    state: self.graphics.state.clone(),
                    stack: self.graphics.stack.clone(),
                };
                let id = self.saves.len();
                self.saves.push(Some(saved));
                self.push(Value::Save(id))?;
            }
            "restore" => {
                let Value::Save(id) = self.pop()? else {
                    return Err("PostScript typecheck: save object required".into());
                };
                let saved = self
                    .saves
                    .get(id)
                    .and_then(Option::as_ref)
                    .ok_or("PostScript invalidrestore")?;
                let valid = |v: &Value| match v {
                    Value::Dict(i) => *i < saved.dictionaries.len() || self.dictionaries[*i].global,
                    Value::Array(i, _) => *i < saved.arrays.len() || self.arrays[*i].global,
                    Value::String(i, ..) => *i < saved.strings.len() || self.strings[*i].global,
                    Value::PageDevice(i) => *i < saved.page_device_snapshots,
                    Value::Save(i) => *i < id,
                    _ => true,
                };
                let valid_task = |task: &Task| match task {
                    Task::Execute(value) => valid(value),
                    Task::Sequence(i, _) => valid(&Value::Array(*i, true)),
                    Task::ForAll(source, _, procedure) => valid(procedure) && valid(source),
                    Task::For(_, _, _, _, procedure) | Task::Repeat(_, procedure) => {
                        valid(procedure)
                    }
                    Task::ImageMask(_) => true,
                };
                if self.stack.iter().any(|v| !valid(v))
                    || self
                        .dictionary_stack
                        .iter()
                        .any(|i| !valid(&Value::Dict(*i)))
                    || tasks.iter().any(|task| !valid_task(task))
                {
                    return Err("PostScript invalidrestore: live object created after save".into());
                }
                // Restore recursively stored local objects, including aliases to
                // arrays/procedures/dictionaries. Global VM survives restore.
                let saved = self.saves[id].take().unwrap();
                self.global = saved.global;
                for (current, previous) in self.dictionaries.iter_mut().zip(saved.dictionaries) {
                    if !current.global {
                        *current = previous;
                    }
                }
                for (current, previous) in self.arrays.iter_mut().zip(saved.arrays) {
                    if !current.global {
                        *current = previous;
                    }
                }
                for (current, previous) in self.strings.iter_mut().zip(saved.strings) {
                    if !current.global {
                        *current = previous;
                    }
                }
                self.graphics.state = saved.state;
                self.graphics.stack = saved.stack;
                self.page_device
                    .restore_snapshots(saved.page_device_snapshots);
                for later in &mut self.saves[id..] {
                    *later = None;
                }
            }
            "newpath" => {
                let s = &mut self.graphics.state;
                s.path.clear();
                s.point = None;
                s.start = None;
            }
            "moveto" | "rmoveto" | "lineto" | "rlineto" => {
                let mut point = self.pair()?;
                if name.starts_with('r') {
                    let current = self.user_point()?;
                    point[0] += current[0];
                    point[1] += current[1];
                }
                let point = point_at(self.graphics.state.ctm, point);
                if name.ends_with("lineto") && self.graphics.state.point.is_none() {
                    return Err("PostScript nocurrentpoint".into());
                }
                let moving = name.ends_with("moveto");
                self.segment(if moving {
                    Segment::Move(point)
                } else {
                    Segment::Line(point)
                })?;
                let s = &mut self.graphics.state;
                s.point = Some(point);
                if moving {
                    s.start = Some(point);
                }
            }
            "curveto" | "rcurveto" => {
                let c = self.pair()?;
                let b = self.pair()?;
                let a = self.pair()?;
                let current = self.user_point()?;
                let mut points = [a, b, c];
                for point in &mut points {
                    if name == "rcurveto" {
                        point[0] += current[0];
                        point[1] += current[1];
                    }
                    *point = point_at(self.graphics.state.ctm, *point);
                }
                self.segment(Segment::Curve(points))?;
                self.graphics.state.point = Some(points[2]);
            }
            "closepath" => {
                if self.graphics.state.start.is_none() {
                    return Err("PostScript nocurrentpoint".into());
                }
                self.segment(Segment::Close)?;
                self.graphics.state.point = self.graphics.state.start;
            }
            "currentpoint" => {
                let [x, y] = self.user_point()?;
                self.push(Value::Real(x))?;
                self.push(Value::Real(y))?;
            }
            "fill" | "eofill" => {
                let mut out = self.prefix()?;
                path_pdf(
                    &mut out,
                    &self.graphics.state.path,
                    self.graphics.output_scale,
                )?;
                out.push_str(if name == "fill" { "f\nQ\n" } else { "f*\nQ\n" });
                self.draw(Draw::Graphics(out.into_bytes()))?;
                let s = &mut self.graphics.state;
                s.path.clear();
                s.point = None;
                s.start = None;
            }
            "stroke" => self.stroke()?,
            "setlinewidth" => {
                let width = self.scalar()?.abs();
                finite_point([width, 0.])?;
                self.graphics.state.linewidth = width;
            }
            "setlinecap" | "setlinejoin" => {
                let style = self.integer()?;
                if !(0..=2).contains(&style) {
                    return Err(format!("PostScript rangecheck: {name} requires 0..2"));
                }
                if name == "setlinecap" {
                    self.graphics.state.linecap = style;
                } else {
                    self.graphics.state.linejoin = style;
                }
            }
            "setmiterlimit" => {
                let limit = self.scalar()?;
                finite_point([limit, 0.])?;
                if limit < 1. {
                    return Err("PostScript rangecheck: miter limit must be at least 1".into());
                }
                self.graphics.state.miterlimit = limit;
            }
            "setdash" => {
                let phase = self.scalar()?;
                finite_point([phase, 0.])?;
                let source = self.pop()?;
                let Value::Array(id, _) = &source else {
                    return Err("PostScript typecheck: dash array required".into());
                };
                self.steps(self.arrays[*id].value.len())?;
                let values = &self.arrays[*id].value;
                if values.len() > 4096 {
                    return Err("PostScript dash pattern exceeds 4096 entries".into());
                }
                let mut lengths = Vec::with_capacity(values.len());
                for v in values {
                    let n = number(v)?;
                    finite_point([n, 0.])?;
                    if n < 0. {
                        return Err("PostScript rangecheck: negative dash length".into());
                    }
                    lengths.push(n);
                }
                if !lengths.is_empty() && lengths.iter().all(|n| *n == 0.) {
                    return Err("PostScript rangecheck: dash lengths are all zero".into());
                }
                self.charge(lengths.len() * std::mem::size_of::<f64>())?;
                self.graphics.state.dash = Dash {
                    source,
                    lengths,
                    phase,
                };
            }
            "currentlinewidth" => self.push(Value::Real(self.graphics.state.linewidth))?,
            "currentlinecap" => self.push(Value::Int(self.graphics.state.linecap))?,
            "currentlinejoin" => self.push(Value::Int(self.graphics.state.linejoin))?,
            "currentmiterlimit" => self.push(Value::Real(self.graphics.state.miterlimit))?,
            "currentdash" => {
                self.push(self.graphics.state.dash.source.clone())?;
                self.push(Value::Real(self.graphics.state.dash.phase))?;
            }
            "clip" | "eoclip" => {
                if self.graphics.state.clips.len() == MAX_DEPTH {
                    return Err("PostScript clip depth exceeds 128".into());
                }
                self.charge(self.graphics.state.path.len() * std::mem::size_of::<Segment>())?;
                self.graphics.state.clips.push(Clip {
                    path: self.graphics.state.path.clone(),
                    even_odd: name == "eoclip",
                });
            }
            "clippath" => {
                // The page rectangle and the empty clip are exact. General
                // clip intersections already paint through PDF W/W*, but
                // reconstructing their boundary as a path needs geometry we
                // do not yet implement; never return the unmodified page.
                let empty = self.graphics.state.clips.iter().any(|c| c.path.is_empty());
                if !empty && !self.graphics.state.clips.is_empty() {
                    return Err("PostScript clippath reconstruction of nonempty clip intersections is not implemented".into());
                }
                let size = self
                    .graphics
                    .page
                    .ok_or("PostScript clippath requires configured native page bounds")?;
                let state = &mut self.graphics.state;
                state.path.clear();
                state.point = None;
                state.start = None;
                if !empty {
                    self.segment(Segment::Move([0., 0.]))?;
                    self.segment(Segment::Line([size[0], 0.]))?;
                    self.segment(Segment::Line(size))?;
                    self.segment(Segment::Line([0., size[1]]))?;
                    self.segment(Segment::Close)?;
                    self.graphics.state.point = Some([0., 0.]);
                    self.graphics.state.start = Some([0., 0.]);
                }
            }
            "setgray" | "setrgbcolor" | "setcmykcolor" => {
                let count = match name {
                    "setgray" => 1,
                    "setrgbcolor" => 3,
                    _ => 4,
                };
                let mut color = [0.; 4];
                for index in (0..count).rev() {
                    color[index] = self.scalar()?.clamp(0., 1.);
                }
                self.graphics.state.color = color;
                self.graphics.state.channels = count;
            }
            "currentgray" | "currentrgbcolor" | "currentcmykcolor" => {
                let state = &self.graphics.state;
                let color = state.color;
                let rgb = match state.channels {
                    1 => [color[0]; 3],
                    3 => [color[0], color[1], color[2]],
                    _ => [0, 1, 2].map(|i| 1. - (color[i] + color[3]).min(1.)),
                };
                match name {
                    "currentrgbcolor" => {
                        for n in rgb {
                            self.push(Value::Real(n))?;
                        }
                    }
                    "currentgray" => {
                        // Preserve the neutral axis (including white) exactly.
                        // A weighted sum can round 1 or an unchanged RGB gray
                        // below itself and incorrectly change an eq branch.
                        let gray = if rgb[0] == rgb[1] && rgb[1] == rgb[2] {
                            rgb[0]
                        } else if state.channels == 4 {
                            // currentgray converts CMYK ink directly before
                            // clamping. Clipping separate RGB channels first
                            // would lighten saturated inks combined with K.
                            (1. - (color[0] * 0.3 + color[1] * 0.59 + color[2] * 0.11 + color[3]))
                                .clamp(0., 1.)
                        } else {
                            rgb[0] * 0.3 + rgb[1] * 0.59 + rgb[2] * 0.11
                        };
                        self.push(Value::Real(gray))?;
                    }
                    _ => {
                        let cmyk = match state.channels {
                            1 => [0., 0., 0., 1. - color[0]],
                            3 => [1. - rgb[0], 1. - rgb[1], 1. - rgb[2], 0.],
                            _ => color,
                        };
                        for n in cmyk {
                            self.push(Value::Real(n))?;
                        }
                    }
                }
            }
            "show" => {
                let Value::String(id, start, len) = self.pop()? else {
                    return Err("PostScript typecheck: show string required".into());
                };
                let font = self.graphics.state.font.ok_or("PostScript show requires an explicitly bound native source glyph; general PostScript font selection is not implemented")?;
                if self.graphics.active_glyph != Some(font.capability) {
                    return Err("PostScript restored a native font outside the current source glyph capability; general font-state transport is not implemented".into());
                }
                let bytes = self.strings[id].value[start..start + len].to_vec();
                for slot in bytes {
                    if slot != font.slot {
                        return Err("PostScript show changed the native glyph string; general font encoding transport is not implemented".into());
                    }
                    let point = self
                        .graphics
                        .state
                        .point
                        .ok_or("PostScript nocurrentpoint")?;
                    let s = self.graphics.output_scale;
                    let ctm = self.graphics.state.ctm;
                    // dvips Type1 fonts have a negative vertical scale. Native
                    // PDF fonts have a positive scale, so reverse that axis.
                    let mut m = [ctm[0], ctm[1], -ctm[2], -ctm[3], 0., 0.];
                    m[4] = point[0] * s - m[0] * font.base[0] - m[2] * font.base[1];
                    m[5] = point[1] * s - m[1] * font.base[0] - m[3] * font.base[1];
                    finite(m)?;
                    self.draw(Draw::Glyph {
                        prefix: self.prefix()?.into_bytes(),
                        matrix: m,
                    })?;
                    let next = [
                        point[0] + ctm[0] * font.advance[0] + ctm[2] * font.advance[1],
                        point[1] + ctm[1] * font.advance[0] + ctm[3] * font.advance[1],
                    ];
                    finite_point(next)?;
                    // show establishes its final current point as a new
                    // subpath. A subsequent line/closepath must not connect
                    // back through the character's starting position.
                    self.segment(Segment::Move(next))?;
                    self.graphics.state.point = Some(next);
                    self.graphics.state.start = Some(next);
                }
            }
            "imagemask" => {
                let source = self.pop()?;
                let raw = self.pop()?;
                let image = self.matrix_value(&raw)?;
                let polarity = self.boolean()?;
                let height = self.integer()?;
                let width = self.integer()?;
                if width <= 0
                    || height <= 0
                    || width > 16384
                    || height > 16384
                    || (width as usize).div_ceil(8) * height as usize > 1024 * 1024
                {
                    return Err("PostScript imagemask exceeds bounded dimensions/1 MiB data".into());
                }
                let mask = Mask {
                    width: width as usize,
                    height: height as usize,
                    polarity,
                    image,
                    ctm: self.graphics.state.ctm,
                    stack_depth: self.stack.len(),
                    revision: self.graphics.revision,
                };
                if matches!(source, Value::String(..)) {
                    self.push(source)?;
                    self.finish_mask(mask)?;
                } else if matches!(source, Value::Array(_, true)) {
                    tasks.push(Task::ImageMask(mask));
                    tasks.push(Task::Execute(source));
                } else {
                    return Err(
                        "PostScript imagemask supports string/procedure sources only".into(),
                    );
                }
            }
            "showpage" => {
                self.graphics.showpages += 1;
                self.graphics.state = State::new(self.graphics.default);
            }
            _ => unreachable!(),
        }
        Ok(())
    }
}

fn state_bytes(s: &State) -> usize {
    std::mem::size_of::<State>()
        + s.dash.lengths.len() * std::mem::size_of::<f64>()
        + s.path.len() * std::mem::size_of::<Segment>()
        + s.clips
            .iter()
            .map(|c| c.path.len() * std::mem::size_of::<Segment>())
            .sum::<usize>()
}

fn finite(matrix: Matrix) -> Result<(), String> {
    if matrix.iter().any(|n| !n.is_finite() || n.abs() > 1e15) {
        Err("PostScript graphics matrix exceeds finite geometry bounds".into())
    } else {
        Ok(())
    }
}
fn finite_point(point: [f64; 2]) -> Result<(), String> {
    if point.iter().any(|n| !n.is_finite() || n.abs() > 1e15) {
        Err("PostScript point exceeds finite geometry bounds".into())
    } else {
        Ok(())
    }
}
fn point_at(m: Matrix, p: [f64; 2]) -> [f64; 2] {
    [
        m[0] * p[0] + m[2] * p[1] + m[4],
        m[1] * p[0] + m[3] * p[1] + m[5],
    ]
}
fn multiply(a: Matrix, b: Matrix) -> Matrix {
    [
        a[0] * b[0] + a[2] * b[1],
        a[1] * b[0] + a[3] * b[1],
        a[0] * b[2] + a[2] * b[3],
        a[1] * b[2] + a[3] * b[3],
        a[0] * b[4] + a[2] * b[5] + a[4],
        a[1] * b[4] + a[3] * b[5] + a[5],
    ]
}
fn inverse(m: Matrix) -> Result<Matrix, String> {
    let determinant = m[0] * m[3] - m[1] * m[2];
    if determinant == 0. || !determinant.is_finite() {
        return Err("PostScript undefinedresult: singular matrix".into());
    }
    let inv = [
        m[3] / determinant,
        -m[1] / determinant,
        -m[2] / determinant,
        m[0] / determinant,
        (m[2] * m[5] - m[3] * m[4]) / determinant,
        (m[1] * m[4] - m[0] * m[5]) / determinant,
    ];
    finite(inv)?;
    Ok(inv)
}
fn path_pdf(out: &mut String, path: &[Segment], scale: f64) -> Result<(), String> {
    for segment in path {
        match segment {
            Segment::Move(p) => {
                writeln!(out, "{:.10} {:.10} m", p[0] * scale, p[1] * scale).unwrap()
            }
            Segment::Line(p) => {
                writeln!(out, "{:.10} {:.10} l", p[0] * scale, p[1] * scale).unwrap()
            }
            Segment::Curve(points) => {
                for p in points {
                    write!(out, "{:.10} {:.10} ", p[0] * scale, p[1] * scale).unwrap();
                }
                out.push_str("c\n");
            }
            Segment::Close => out.push_str("h\n"),
        }
        if out.len() > super::MAX_BYTES {
            return Err("PostScript path or clip exceeds 16 MiB output budget".into());
        }
    }
    Ok(())
}

fn pdf_number(out: &mut String, n: f64) {
    // PDF numbers cannot use exponent notation. Keep the shortest decimal
    // representation instead of rounding small widths/dashes to zero.
    let text = n.to_string();
    if let Some((mantissa, exponent)) = text.split_once('e') {
        let negative = mantissa.starts_with('-');
        let mantissa = mantissa.trim_start_matches('-');
        let dot = mantissa.find('.').unwrap_or(mantissa.len()) as i32;
        let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
        let position = dot + exponent.parse::<i32>().unwrap();
        if negative {
            out.push('-');
        }
        if position <= 0 {
            out.push_str("0.");
            out.extend(std::iter::repeat_n('0', (-position) as usize));
            out.push_str(&digits);
        } else if position as usize >= digits.len() {
            out.push_str(&digits);
            out.extend(std::iter::repeat_n('0', position as usize - digits.len()));
        } else {
            out.push_str(&digits[..position as usize]);
            out.push('.');
            out.push_str(&digits[position as usize..]);
        }
    } else {
        out.push_str(&text);
    }
}

pub(super) fn operator(name: &str) -> bool {
    matches!(
        name,
        "matrix"
            | "currentmatrix"
            | "defaultmatrix"
            | "setmatrix"
            | "concat"
            | "invertmatrix"
            | "concatmatrix"
            | "translate"
            | "scale"
            | "rotate"
            | "transform"
            | "itransform"
            | "dtransform"
            | "idtransform"
            | "gsave"
            | "grestore"
            | "save"
            | "restore"
            | "newpath"
            | "moveto"
            | "rmoveto"
            | "lineto"
            | "rlineto"
            | "curveto"
            | "rcurveto"
            | "closepath"
            | "currentpoint"
            | "fill"
            | "eofill"
            | "stroke"
            | "setlinewidth"
            | "currentlinewidth"
            | "setlinecap"
            | "currentlinecap"
            | "setlinejoin"
            | "currentlinejoin"
            | "setmiterlimit"
            | "currentmiterlimit"
            | "setdash"
            | "currentdash"
            | "clip"
            | "eoclip"
            | "clippath"
            | "setgray"
            | "setrgbcolor"
            | "setcmykcolor"
            | "currentgray"
            | "currentrgbcolor"
            | "currentcmykcolor"
            | "show"
            | "imagemask"
            | "showpage"
    )
}
