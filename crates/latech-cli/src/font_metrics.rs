use latech_core::BUNDLED_FONT;
use std::{error::Error, ffi::OsString, path::PathBuf, process::ExitCode};

fn run_inner(mut args: impl Iterator<Item = OsString>) -> Result<(), Box<dyn Error>> {
    let mut input = None;
    let mut instance = None;
    let mut variations = Vec::new();
    while let Some(option) = args.next() {
        match option.to_str() {
            Some("--font") if input.is_none() => {
                input = Some(PathBuf::from(
                    args.next().ok_or("--font expects a .ttf or .otf path")?,
                ));
            }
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
            _ => {
                return Err(
                    "font-metrics accepts [--font <font.ttf|font.otf>] [--variation <axis>=<value>]... [--instance <name>]"
                        .into(),
                );
            }
        }
    }
    let input = input
        .as_deref()
        .map(super::font_input::FontInput::read)
        .transpose()?;
    let font = super::font_input::parse_font(
        input
            .as_ref()
            .map_or(BUNDLED_FONT, |input| input.data.as_slice()),
        instance.as_deref(),
        &variations,
    )?;
    println!("Font: {}", font.postscript_name());
    println!("UnitsPerEm: {}", font.units_per_em());
    if font.variation_axes().is_empty() {
        println!("Variation: none");
    } else {
        let coordinates: Vec<String> = font
            .variation_axes()
            .iter()
            .zip(font.variation_coordinates())
            .map(|(axis, coordinate)| format!("{}={coordinate}", axis.tag))
            .collect();
        println!("Variation: {}", coordinates.join(" "));
    }
    println!("Ascender: {}", font.ascender());
    println!("Descender: {}", font.descender());
    println!("LineGap: {}", font.line_gap());
    println!("ClippingAscent: {}", font.clipping_ascent());
    println!("ClippingDescent: {}", font.clipping_descent());
    println!("CaretSlopeRise: {}", font.caret_slope_rise());
    println!("CaretSlopeRun: {}", font.caret_slope_run());
    println!("CaretOffset: {}", font.caret_offset());
    println!("CapHeight: {}", font.cap_height());
    match font.x_height() {
        Some(height) => println!("XHeight: {height}"),
        None => println!("XHeight: none"),
    }
    println!("SubscriptXSize: {}", font.subscript_x_size());
    println!("SubscriptYSize: {}", font.subscript_y_size());
    println!("SubscriptXOffset: {}", font.subscript_x_offset());
    println!("SubscriptYOffset: {}", font.subscript_y_offset());
    println!("SuperscriptXSize: {}", font.superscript_x_size());
    println!("SuperscriptYSize: {}", font.superscript_y_size());
    println!("SuperscriptXOffset: {}", font.superscript_x_offset());
    println!("SuperscriptYOffset: {}", font.superscript_y_offset());
    println!("StrikeoutSize: {}", font.strikeout_size());
    println!("StrikeoutPosition: {}", font.strikeout_position());
    println!("UnderlineThickness: {}", font.underline_thickness());
    println!("UnderlinePosition: {}", font.underline_position());
    if let Some(vertical) = font.vertical_metrics() {
        println!("VerticalAscender: {}", vertical.ascender);
        println!("VerticalDescender: {}", vertical.descender);
        println!("VerticalLineGap: {}", vertical.line_gap);
        println!("VerticalCaretSlopeRise: {}", vertical.caret_slope_rise);
        println!("VerticalCaretSlopeRun: {}", vertical.caret_slope_run);
        println!("VerticalCaretOffset: {}", vertical.caret_offset);
    }
    for (index, range) in font.gasp_ranges().iter().enumerate() {
        println!("GaspRange{index}MaxPPEM: {}", range.max_ppem);
        println!("GaspRange{index}Behavior: {}", range.behavior);
    }
    Ok(())
}

pub(super) fn run(args: impl Iterator<Item = OsString>) -> Result<ExitCode, Box<dyn Error>> {
    run_inner(args)?;
    Ok(ExitCode::SUCCESS)
}
