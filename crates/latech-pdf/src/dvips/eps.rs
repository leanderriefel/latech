use crate::postscript::Vm;

#[derive(Clone, Copy)]
enum Argument {
    Bound(usize),
    Size,
    Clip,
    Number,
}

const PARAMETERS: [(&str, Argument); 14] = [
    ("@llx", Argument::Bound(0)),
    ("@lly", Argument::Bound(1)),
    ("@urx", Argument::Bound(2)),
    ("@ury", Argument::Bound(3)),
    ("@rwi", Argument::Size),
    ("@rhi", Argument::Size),
    ("@clip", Argument::Clip),
    ("@hsize", Argument::Number),
    ("@vsize", Argument::Number),
    ("@hoffset", Argument::Number),
    ("@voffset", Argument::Number),
    ("@hscale", Argument::Number),
    ("@vscale", Argument::Number),
    ("@angle", Argument::Number),
];

pub(super) struct Inclusion<'a> {
    pub(super) name: &'a str,
    arguments: Vec<(&'static str, Option<f64>)>,
}

impl<'a> Inclusion<'a> {
    pub(super) fn parse(mut input: &'a [u8]) -> Result<Option<Self>, String> {
        if !key(&mut input).eq_ignore_ascii_case(b"psfile") {
            return Ok(None);
        }
        let name = std::str::from_utf8(value(&mut input, b"PSfile")?)
            .map_err(|_| "dvips PSfile name must be UTF-8")?;
        if name.is_empty() || name.len() > 510 || name.chars().any(char::is_control) {
            return Err("dvips PSfile name must contain 1..510 non-control bytes".into());
        }
        if name.starts_with('`') {
            return Err("dvips PSfile shell commands are unsupported".into());
        }
        let mut seen = [false; PARAMETERS.len()];
        let mut bounds = [None; 4];
        let mut needs_bounds = false;
        let mut arguments = Vec::new();
        while !input.trim_ascii_start().is_empty() {
            let key = key(&mut input);
            let Some((index, &(procedure, argument))) = PARAMETERS
                .iter()
                .enumerate()
                .find(|(_, (procedure, _))| &procedure.as_bytes()[1..] == key)
            else {
                return Err(format!(
                    "unsupported dvips PSfile parameter {:?}",
                    preview(key)
                ));
            };
            if std::mem::replace(&mut seen[index], true) {
                return Err(format!(
                    "duplicate dvips PSfile parameter {:?}",
                    preview(key)
                ));
            }
            let number = if matches!(argument, Argument::Clip) {
                None
            } else {
                let number = parameter_number(value(&mut input, key)?, key)?;
                if let Argument::Bound(index) = argument {
                    bounds[index] = Some(number);
                }
                Some(number)
            };
            needs_bounds |= !matches!(argument, Argument::Number);
            arguments.push((procedure, number));
        }
        if needs_bounds
            && !matches!(bounds, [Some(llx), Some(lly), Some(urx), Some(ury)] if llx < urx && lly < ury)
        {
            return Err("dvips PSfile sizing or clipping requires an increasing llx/lly/urx/ury bounding box".into());
        }
        Ok(Some(Self { name, arguments }))
    }

    pub(super) fn has_parameters(&self) -> bool {
        !self.arguments.is_empty()
    }

    pub(super) fn render_eps(&self, vm: &mut Vm, source: &[u8]) -> Result<(), String> {
        vm.call("@beginspecial", &[])?;
        for (procedure, value) in &self.arguments {
            vm.call(procedure, value.as_slice())?;
        }
        vm.call("@setspecial", &[])?;
        vm.run_eps(source)?;
        vm.call("@endspecial", &[])
    }
}

fn preview(input: &[u8]) -> String {
    String::from_utf8_lossy(&input[..input.len().min(64)]).into_owned()
}

fn key<'a>(input: &mut &'a [u8]) -> &'a [u8] {
    let trimmed = input.trim_ascii_start();
    let end = trimmed
        .iter()
        .position(|b| b.is_ascii_whitespace() || *b == b'=')
        .unwrap_or(trimmed.len());
    let (key, rest) = trimmed.split_at(end);
    *input = rest;
    key
}

fn value<'a>(input: &mut &'a [u8], key: &[u8]) -> Result<&'a [u8], String> {
    let rest = input
        .trim_ascii_start()
        .strip_prefix(b"=")
        .ok_or_else(|| format!("dvips PSfile parameter {:?} requires a value", preview(key)))?
        .trim_ascii_start();
    if let Some((&quote @ (b'\'' | b'"'), text)) = rest.split_first() {
        let end = text
            .iter()
            .position(|&b| b == quote)
            .ok_or_else(|| format!("unclosed quoted dvips PSfile value for {:?}", preview(key)))?;
        *input = &text[end + 1..];
        if input.first().is_some_and(|b| !b.is_ascii_whitespace()) {
            return Err("dvips PSfile parameters require whitespace after a quoted value".into());
        }
        Ok(&text[..end])
    } else {
        let end = rest
            .iter()
            .position(u8::is_ascii_whitespace)
            .unwrap_or(rest.len());
        *input = &rest[end..];
        Ok(&rest[..end])
    }
}

fn parameter_number(input: &[u8], key: &[u8]) -> Result<f64, String> {
    let number = std::str::from_utf8(input)
        .ok()
        .filter(|text| text.len() <= 64)
        .and_then(|text| text.parse::<f32>().ok())
        .filter(|value| value.abs() <= 1e9)
        .ok_or_else(|| {
            format!(
                "dvips PSfile parameter {:?} requires a finite number within ±1e9",
                preview(key)
            )
        })?;
    let value = f64::from(number);
    // dvips emits an integer within its rounding tolerance, otherwise six
    // decimal places after parsing the value as a C float.
    let integer = value.round();
    Ok(if (integer - value).abs() < 0.001 {
        integer
    } else {
        (value * 1_000_000.).round_ties_even() / 1_000_000.
    })
}

pub(super) fn validate(source: &[u8]) -> Result<(), String> {
    let mut lines = source.split(|&b| matches!(b, b'\r' | b'\n'));
    let eps_version = lines
        .next()
        .unwrap_or_default()
        .split(u8::is_ascii_whitespace)
        .filter(|word| !word.is_empty())
        .nth(1);
    if !source.starts_with(b"%!PS-Adobe-")
        || !eps_version.is_some_and(|word| word.starts_with(b"EPSF-"))
        || source
            .iter()
            .any(|&b| !matches!(b, b' '..=b'~' | b'\t' | b'\n' | b'\r' | 12))
    {
        return Err("expected a plain ASCII PostScript EPSF resource".into());
    }
    if lines.any(|line| line.starts_with(b"%%BeginBinary:") || line.starts_with(b"%%BeginData:")) {
        return Err("EPS binary and data sections are unsupported".into());
    }
    Ok(())
}
