use latech_core::{BUNDLED_FONT, RasterOptions, SourceMap, encode_png_rgba};
use std::{error::Error, ffi::OsString, path::PathBuf, process::ExitCode};

pub(super) fn run(mut args: impl Iterator<Item = OsString>) -> Result<ExitCode, Box<dyn Error>> {
    let character = args.next().ok_or("missing glyph character")?;
    let character = character.to_str().ok_or("glyph character is not UTF-8")?;
    let mut chars = character.chars();
    let character = chars.next().ok_or("glyph character must not be empty")?;
    if chars.next().is_some() {
        return Err("glyph expects exactly one Unicode scalar".into());
    }
    let mut output = PathBuf::from("glyph.png");
    let mut input = None;
    let mut options = RasterOptions::default();
    let mut instance = None;
    let mut variations = Vec::new();
    let (mut output_seen, mut size_seen) = (false, false);
    while let Some(option) = args.next() {
        match option.to_str() {
            Some("--font") if input.is_none() => input = Some(PathBuf::from(args.next().ok_or("--font expects a .ttf or .otf path")?)),
            Some("--size") if !size_seen => { options.pixels_per_em = args.next().ok_or("missing glyph size")?.to_str().ok_or("glyph size is not UTF-8")?.parse()?; size_seen = true; },
            Some("--variation") => variations.push(super::font_input::parse_variation(
                &args.next().ok_or("--variation expects <axis>=<value>")?,
            )?),
            Some("--instance") if instance.is_none() => {
                instance = Some(
                    args.next()
                        .ok_or("--instance expects a named variation instance")?
                        .to_str()
                        .ok_or("instance name is not UTF-8")?
                        .to_owned(),
                );
            }
            Some("-o") if !output_seen => { output = PathBuf::from(args.next().ok_or("missing glyph output path")?); output_seen = true; },
            _ => return Err("glyph accepts --font <font.ttf|font.otf>, --size <pixels-per-em>, --variation <axis>=<value>, --instance <name>, and -o <output.png|output.svg>, each once (--variation is repeatable)".into()),
        }
    }
    if !options.pixels_per_em.is_finite() || !(0.25..=4096.0).contains(&options.pixels_per_em) {
        return Err("glyph size must be finite and between 0.25 and 4096 pixels per em".into());
    }
    let extension = output
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default();
    let svg = extension.eq_ignore_ascii_case("svg");
    if !svg && !extension.eq_ignore_ascii_case("png") {
        return Err("glyph output must have a .png or .svg extension".into());
    }
    let mut map = SourceMap::default();
    let input = input
        .as_deref()
        .map(super::font_input::FontInput::read)
        .transpose()?;
    if let Some(input) = &input {
        input.record(&mut map);
    }
    latech_host::validate_outputs(&map, Some(&output))?;
    let font = super::font_input::parse_font(
        input
            .as_ref()
            .map_or(BUNDLED_FONT, |input| input.data.as_slice()),
        instance.as_deref(),
        &variations,
    )?;
    let glyph = font
        .glyph(character)
        .ok_or("font has no glyph for that character")?;
    let (content, details) = if svg {
        let outline = font.outline(glyph.id)?;
        let scale = f64::from(options.pixels_per_em) / f64::from(font.units_per_em());
        let bounds = outline.bounds.map(f64::from);
        let (left, top, width, height) = if outline.is_empty() {
            (0.0, 0.0, 1.0, 1.0)
        } else {
            let left = (bounds[0] * scale).floor() - 1.0;
            let top = (-bounds[3] * scale).floor() - 1.0;
            (
                left,
                top,
                (bounds[2] * scale).ceil() + 1.0 - left,
                (-bounds[1] * scale).ceil() + 1.0 - top,
            )
        };
        if !width.is_finite() || !height.is_finite() || width > 16_384.0 || height > 16_384.0 {
            return Err("glyph SVG canvas exceeds the 16384 pixel dimension budget".into());
        }
        let content = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\" viewBox=\"{left} {top} {width} {height}\"><title>{} U+{:04X}; unhinted design outline</title><path fill=\"black\" fill-rule=\"nonzero\" transform=\"scale({scale} {})\" d=\"{}\"/></svg>\n",
            font.postscript_name(),
            character as u32,
            -scale,
            outline.svg_path()
        );
        (
            content.into_bytes(),
            format!(
                "{width}x{height} canvas; exact design paths; advance {:.3}px",
                f64::from(glyph.advance) * scale
            ),
        )
    } else {
        let image = font.rasterize(glyph.id, options)?;
        let content = if image.width == 0 || image.height == 0 {
            encode_png_rgba(1, 1, &[0, 0, 0, 0])?
        } else {
            encode_png_rgba(image.width, image.height, &image.rgba)?
        };
        (
            content,
            format!(
                "{}x{} pixels; advance {:.3}px; native unhinted RGBA",
                image.width, image.height, image.advance
            ),
        )
    };
    latech_host::validate_outputs(&map, Some(&output))?;
    latech_host::write_output(&output, &content)?;
    println!(
        "Rasterized {character} from {} to {} ({details})",
        font.postscript_name(),
        output.display()
    );
    Ok(ExitCode::SUCCESS)
}
