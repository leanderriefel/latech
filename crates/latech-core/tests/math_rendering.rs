use latech_core::{
    BUNDLED_FONT, Font, MathOptions, RasterOptions, Span, render_math, render_math_with_font,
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
