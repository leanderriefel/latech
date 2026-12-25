use latech_core::{
    BUNDLED_FONT, Font, MathOptions, RasterMathOptions, RasterOptions, Span, render_math,
    render_math_raster, render_math_with_font,
};

#[test]
fn bundled_svg_matches_a_fresh_face_across_expressions() {
    let face = Font::parse(BUNDLED_FONT).unwrap();
    let options = MathOptions { display_mode: true };
    for source in [
        r"\def\word{\text{é λ}}\word + x",
        r"\sqrt{\mathbf{x}}+\frac{\alpha}{\beta}",
        r"\def\word{\text{é λ}}\word + x",
    ] {
        let expected = render_math_with_font(source, options, &face).unwrap();
        let actual = render_math(source, options).unwrap();
        assert_eq!(actual.svg, expected.svg);
        assert_eq!(actual.mathml, expected.mathml);
        assert!(
            actual
                .source_map
                .names
                .iter()
                .eq(expected.source_map.names.iter())
        );
        assert_eq!(
            (actual.width, actual.height, actual.depth),
            (expected.width, expected.height, expected.depth)
        );
    }
    let error = render_math("é+🌕", options).unwrap_err();
    assert_eq!(error.span, Span { start: 3, end: 7 });
    assert!(error.message.contains("U+1F315"));
}

#[test]
fn numbers_and_multiword_operators_keep_one_mathml_token_each() {
    let output = render_math(r"\limsup 12.34+.5", MathOptions::default()).unwrap();
    assert!(output.mathml.contains(
        r#"<mo form="prefix" movablelimits="true" lspace="0em" rspace="0em">lim sup</mo>"#
    ));
    assert!(output.mathml.contains("<mn>12.34</mn>"));
    assert!(output.mathml.contains("<mn>.5</mn>"));
    assert_eq!(output.mathml.matches("<mn>").count(), 2);
    assert_eq!(output.svg.matches("<use ").count(), 14);
}

#[test]
fn svg_keeps_individual_glyph_transforms_across_style_changes() {
    let output = render_math(r"x\mathbf{A}y^{ab_{12}}<z", MathOptions::default()).unwrap();
    let glyphs: Vec<_> = output.svg.split("<g transform=\"matrix(").skip(1).collect();
    let units = f32::from(Font::bundled().unwrap().units_per_em());
    let styles = [
        (1.0, true, false),
        (1.0, false, true),
        (1.0, true, false),
        (0.7, true, false),
        (0.7, true, false),
        (0.5, false, false),
        (0.5, false, false),
        (1.0, false, false),
        (1.0, true, false),
    ];
    assert_eq!(glyphs.len(), styles.len());
    for (glyph, (size, italic, bold)) in glyphs.iter().zip(styles) {
        let shear = if italic { -0.2_f32 } else { 0.0 };
        assert!(glyph.starts_with(&format!("1.00000 0 {shear:.5} 1.00000 ")));
        let scale = size / units;
        assert!(glyph.contains(&format!("scale({scale:.8} -{scale:.8})")));
        assert_eq!(glyph.contains("stroke-width="), bold);
    }
    assert!(
        output
            .svg
            .contains(r#"aria-label="x\mathbf{A}y^{ab_{12}}&lt;z""#)
    );
    assert!(
        output
            .mathml
            .contains(r"x\mathbf{A}y^{ab_{12}}&lt;z</annotation>")
    );
}

#[test]
fn fractional_glyph_preserves_subpixel_coverage_and_limits() {
    let face = Font::bundled().unwrap();
    let glyph = face.glyph('é').unwrap();
    let raster = |subpixel_rows| {
        face.rasterize(
            glyph.id,
            RasterOptions {
                pixels_per_em: 9.25,
                subpixel_rows,
                ..Default::default()
            },
        )
    };
    for (rows, accent, bowl, bottom) in [
        (1, [6, 163, 3], [109, 96], 54),
        (8, [15, 152, 7], [111, 94], 54),
        (16, [15, 152, 7], [111, 94], 55),
    ] {
        let image = raster(rows).unwrap();
        assert_eq!(
            (image.width, image.height, image.left, image.top),
            (4, 8, 0, 7)
        );
        let alpha: Vec<_> = image.rgba.chunks_exact(4).map(|p| p[3]).collect();
        assert_eq!(alpha[5..8], accent);
        assert_eq!(alpha[17..19], bowl);
        assert_eq!(alpha[24], bottom);
    }
    for rows in [0, 17] {
        assert!(raster(rows).unwrap_err().contains("subpixel rows"));
    }
    assert!(face.outline(face.glyph_count()).is_err());
}

#[test]
fn unselected_math_choices_leave_no_ink_or_space() {
    let render = |source: &str| {
        let options = RasterMathOptions {
            display_mode: true,
            ..RasterMathOptions::default()
        };
        let output = render_math_raster(source, options).unwrap();
        (
            output.width,
            output.height,
            output.logical_width,
            output.rgba,
        )
    };
    let unused =
        r"{\sqrt{\frac{a}{b}}\quad\hat{x}\overline{y}\begin{pmatrix}1&2\\3&4\end{pmatrix}}";
    let choice = format!(r"\frac{{a+\mathchoice{{x}}{unused}{unused}{unused}+b}}{{c}}");
    let nested = format!(r"\frac{{a+\mathchoice{unused}{{x}}{unused}{unused}+b}}{{c}}");
    let expected = render(r"\frac{a+x+b}{c}");
    // The numerator of a display fraction is set in text style.
    assert!(render(&nested) == expected);
    assert!(render(&choice) != expected);
    let display = format!(r"a+\mathchoice{{x}}{unused}{unused}{unused}+b");
    assert!(render(&display) == render("a+x+b"));
}
