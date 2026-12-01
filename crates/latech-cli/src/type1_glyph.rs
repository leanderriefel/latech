use latech_core::{
    BinarySource, Origin, RasterOptions, SourceMap, Span, Type1Font, Type1Outline, encode_png_rgba,
};
use std::{
    error::Error,
    ffi::OsString,
    fs::{self, File},
    io::Read,
    path::PathBuf,
    process::ExitCode,
};

const MAX_FONT_BYTES: u64 = 64 * 1024 * 1024;

pub(super) fn run(mut args: impl Iterator<Item = OsString>) -> Result<ExitCode, Box<dyn Error>> {
    let input = PathBuf::from(
        args.next()
            .ok_or("type1-glyph expects <font.pfb> <glyph-name>")?,
    );
    let name = args
        .next()
        .ok_or("type1-glyph expects a PostScript glyph name")?;
    let name = name.to_str().ok_or("Type 1 glyph name must be UTF-8")?;
    if name.is_empty() {
        return Err("Type 1 glyph name must not be empty".into());
    }
    let mut output = PathBuf::from("type1-glyph.png");
    let mut options = RasterOptions {
        pixels_per_em: 128.0,
        ..RasterOptions::default()
    };
    let mut output_seen = false;
    let mut size_seen = false;
    while let Some(option) = args.next() {
        match option.to_str() {
            Some("-o") if !output_seen => {
                output = PathBuf::from(args.next().ok_or("-o expects an output.png or output.svg path")?);
                output_seen = true;
            }
            Some("--size") if !size_seen => {
                let size = args.next().ok_or("--size expects pixels per em")?;
                options.pixels_per_em = size.to_str().ok_or("--size must be UTF-8")?.parse()?;
                size_seen = true;
            }
            _ => return Err("type1-glyph accepts -o <output.png|output.svg> and --size <pixels-per-em>, each once".into()),
        }
    }
    if !options.pixels_per_em.is_finite() || !(0.25..=4096.0).contains(&options.pixels_per_em) {
        return Err("--size must be finite and between 0.25 and 4096 pixels per em".into());
    }
    let extension = output
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    let svg = if extension.eq_ignore_ascii_case("svg") {
        true
    } else if extension.eq_ignore_ascii_case("png") {
        false
    } else {
        return Err("type1-glyph output extension must be .png or .svg".into());
    };
    let input = fs::canonicalize(input)?;
    let file = File::open(&input)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err("Type 1 input must be a regular PFB file".into());
    }
    if metadata.len() > MAX_FONT_BYTES {
        return Err("Type 1 input exceeds the 64 MiB font budget".into());
    }
    let mut map = SourceMap::default();
    map.binary_sources.push(BinarySource {
        path: input
            .to_str()
            .ok_or("Type 1 input path must be UTF-8")?
            .to_owned(),
        byte_len: usize::try_from(metadata.len())?,
        loaded_from: Origin {
            span: Span { start: 0, end: 0 },
            expansion: None,
        },
    });
    latech_host::validate_outputs(&map, Some(&output))?;
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(usize::try_from(metadata.len())?)?;
    file.take(MAX_FONT_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_FONT_BYTES {
        return Err("Type 1 input grew beyond the 64 MiB font budget".into());
    }
    let font = Type1Font::parse_pfb(&bytes)?;
    let program = font.decode_program()?;
    let (content, details) = if svg {
        let outline = program.outline(name)?;
        if outline.paint_type != 0 {
            return Err("Type 1 stroked PaintType 2 SVG painting is unsupported".into());
        }
        let matrix = program.font_matrix();
        let (content, dimensions) =
            svg_document(&font, name, &outline, matrix, options.pixels_per_em)?;
        let size = f64::from(options.pixels_per_em);
        let advance = [
            size * (matrix[0] * outline.advance[0] + matrix[2] * outline.advance[1]),
            size * (matrix[1] * outline.advance[0] + matrix[3] * outline.advance[1]),
        ];
        (
            content.into_bytes(),
            format!(
                "{}x{} canvas; advance [{:.3}, {:.3}]px; exact cubic design paths",
                dimensions[0], dimensions[1], advance[0], advance[1]
            ),
        )
    } else {
        let image = program.rasterize(name, options)?;
        let content = if image.width == 0 || image.height == 0 {
            encode_png_rgba(1, 1, &[0, 0, 0, 0])?
        } else {
            encode_png_rgba(image.width, image.height, &image.rgba)?
        };
        (
            content,
            format!(
                "{}x{} ink pixels; bearing [{}, {}]px; advance {:.3}px",
                image.width, image.height, image.left, image.top, image.advance
            ),
        )
    };
    // Recheck identities immediately before atomic publication as other CLI
    // paths do. Font bytes never acquire a managed replacement capability.
    latech_host::validate_outputs(&map, Some(&output))?;
    latech_host::write_output(&output, &content)?;
    println!(
        "Rendered Type 1 glyph {name:?} from {:?} to {} ({details}; native unhinted)",
        font.postscript_name(),
        output.display()
    );
    Ok(ExitCode::SUCCESS)
}

fn svg_document(
    font: &Type1Font,
    name: &str,
    outline: &Type1Outline,
    matrix: [f64; 6],
    size: f32,
) -> Result<(String, [u32; 2]), Box<dyn Error>> {
    let scale = f64::from(size);
    // SVG y increases downward. Keep cubic paths exact and apply the complete
    // font affine matrix, including skew, rotation and translation.
    let transform = [
        matrix[0] * scale,
        -matrix[1] * scale,
        matrix[2] * scale,
        -matrix[3] * scale,
        matrix[4] * scale,
        -matrix[5] * scale,
    ];
    if transform.iter().any(|n| !n.is_finite()) {
        return Err("Type 1 SVG transform exceeds finite numeric range".into());
    }
    let bounds = if outline.commands.is_empty() {
        [0.0, 0.0, 1.0, 1.0]
    } else {
        let b = outline.bounds;
        let mut result = [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        for p in [[b[0], b[1]], [b[0], b[3]], [b[2], b[1]], [b[2], b[3]]] {
            let x = transform[0] * p[0] + transform[2] * p[1] + transform[4];
            let y = transform[1] * p[0] + transform[3] * p[1] + transform[5];
            if !x.is_finite() || !y.is_finite() || x.abs() > 16_777_216.0 || y.abs() > 16_777_216.0
            {
                return Err("Type 1 SVG coordinate budget exceeded".into());
            }
            result[0] = result[0].min(x);
            result[1] = result[1].min(y);
            result[2] = result[2].max(x);
            result[3] = result[3].max(y);
        }
        [
            result[0].floor() - 1.0,
            result[1].floor() - 1.0,
            result[2].ceil() + 1.0,
            result[3].ceil() + 1.0,
        ]
    };
    let width = bounds[2] - bounds[0];
    let height = bounds[3] - bounds[1];
    if width > 16_384.0 || height > 16_384.0 {
        return Err("Type 1 SVG canvas exceeds the 16384 pixel dimension budget".into());
    }
    let title = xml_text(&format!(
        "{} — {name}; unhinted Type 1 design outline",
        font.postscript_name()
    ));
    let output = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\" viewBox=\"{} {} {width} {height}\"><title>{title}</title><path fill=\"black\" fill-rule=\"nonzero\" transform=\"matrix({} {} {} {} {} {})\" d=\"{}\"/></svg>\n",
        bounds[0],
        bounds[1],
        transform[0],
        transform[1],
        transform[2],
        transform[3],
        transform[4],
        transform[5],
        outline.svg_path()
    );
    if output.len() > 64 * 1024 * 1024 {
        return Err("Type 1 SVG exceeds the 64 MiB output budget".into());
    }
    Ok((output, [width as u32, height as u32]))
}

fn xml_text(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '&' => "&amp;".into(),
            '<' => "&lt;".into(),
            '>' => "&gt;".into(),
            '\"' => "&quot;".into(),
            '\'' => "&apos;".into(),
            c if c < ' ' && !matches!(c, '\n' | '\r' | '\t') => "\u{fffd}".into(),
            c => c.to_string(),
        })
        .collect()
}
