use latech_core::{MathOptions, MathOutput, Span, render_math};

#[derive(Debug)]
struct Glyph {
    x: f32,
    y: f32,
    source_start: usize,
    source_end: usize,
    origin_start: usize,
    origin_end: usize,
}

fn render(source: &str, display: bool) -> MathOutput {
    render_math(
        source,
        MathOptions {
            display_mode: display,
        },
    )
    .expect("mathematical expression should render")
}

fn attribute(tag: &str, name: &str) -> usize {
    let key = format!("{name}=\"");
    let start = tag.find(&key).expect("glyph attribute") + key.len();
    let end = start + tag[start..].find('"').expect("attribute end");
    tag[start..end].parse().expect("numeric attribute")
}

fn glyphs(output: &MathOutput) -> Vec<Glyph> {
    let mut result = Vec::new();
    let mut rest = output.svg.as_str();
    while let Some(index) = rest.find("<g transform=\"matrix(") {
        rest = &rest[index + "<g transform=\"matrix(".len()..];
        let matrix_end = rest.find(')').expect("matrix end");
        let matrix: Vec<f32> = rest[..matrix_end]
            .split_whitespace()
            .map(|value| value.parse().expect("matrix value"))
            .collect();
        assert_eq!(matrix.len(), 6);
        let tag_end = rest.find('>').expect("tag end");
        let tag = &rest[..tag_end];
        result.push(Glyph {
            x: matrix[4],
            y: matrix[5],
            source_start: attribute(tag, "data-source-start"),
            source_end: attribute(tag, "data-source-end"),
            origin_start: attribute(tag, "data-origin-start"),
            origin_end: attribute(tag, "data-origin-end"),
        });
        rest = &rest[tag_end..];
    }
    result.sort_by_key(|glyph| glyph.origin_start);
    result
}

fn assert_close(actual: f32, expected: f32, context: &str) {
    assert!(
        (actual - expected).abs() < 1e-4,
        "{context}: expected {expected}, got {actual}"
    );
}

fn numerator_x(output: &MathOutput, source: &str) -> f32 {
    let index = source.find('1').expect("numerator marker");
    glyphs(output)
        .into_iter()
        .find(|glyph| glyph.origin_start == index)
        .expect("numerator glyph")
        .x
}

fn denominator_xs(output: &MathOutput, source: &str) -> Vec<f32> {
    let numerator = source.find('1').expect("numerator marker");
    glyphs(output)
        .into_iter()
        .filter(|glyph| glyph.origin_start != numerator)
        .map(|glyph| glyph.x)
        .collect()
}

#[test]
fn default_cfrac_preserves_centered_geometry_and_mathml() {
    let source = r"\cfrac{1}{22222}";
    let output = render(source, true);
    assert_close(output.width, 2.565, "width");
    assert_close(output.height, 1.020, "height");
    assert_close(output.depth, 0.522, "depth");
    assert_close(numerator_x(&output, source), 1.05, "numerator x");
    let denominator = denominator_xs(&output, source);
    assert_eq!(denominator.len(), 5);
    for (actual, expected) in denominator.iter().zip([0.12, 0.585, 1.05, 1.515, 1.98]) {
        assert_close(*actual, expected, "denominator x");
    }
    assert!(output.mathml.contains(
        "<mstyle displaystyle=\"true\" scriptlevel=\"0\"><mfrac><mrow><mn>1</mn></mrow><mrow><mn>22222</mn></mrow></mfrac></mstyle>"
    ));
    assert!(!output.mathml.contains("numalign"));
    assert!(!output.mathml.contains("denomalign"));
}

#[test]
fn cfrac_l_and_r_align_the_numerator_inside_an_unchanged_fraction_box() {
    let base_source = r"\cfrac{1}{22222}";
    let base = render(base_source, true);
    let base_numerator = numerator_x(&base, base_source);
    let base_denominator = denominator_xs(&base, base_source);

    let left_source = r"\cfrac[l]{1}{22222}";
    let left = render(left_source, true);
    let right_source = r"\cfrac[r]{1}{22222}";
    let right = render(right_source, true);

    for (output, source, label) in [
        (&left, left_source, "left"),
        (&right, right_source, "right"),
    ] {
        assert_close(output.width, base.width, &format!("{label} width"));
        assert_close(output.height, base.height, &format!("{label} height"));
        assert_close(output.depth, base.depth, &format!("{label} depth"));
        let denominator = denominator_xs(output, source);
        assert_eq!(denominator.len(), base_denominator.len());
        for (actual, expected) in denominator.iter().zip(&base_denominator) {
            assert_close(*actual, *expected, &format!("{label} denominator x"));
        }
    }

    let left_numerator = numerator_x(&left, left_source);
    let right_numerator = numerator_x(&right, right_source);
    assert_close(left_numerator, 0.0, "left-aligned numerator");
    assert_close(
        right_numerator,
        2.0 * base_numerator,
        "right-aligned numerator",
    );
    assert!(left_numerator < base_numerator && base_numerator < right_numerator);
    assert!(left.mathml.contains("<mfrac numalign=\"left\">"));
    assert!(right.mathml.contains("<mfrac numalign=\"right\">"));
    assert!(!left.mathml.contains("denomalign"));
    assert!(!right.mathml.contains("denomalign"));
}

#[test]
fn explicit_centered_cfrac_matches_default_geometry() {
    let default = render(r"\cfrac{1}{22222}", true);
    let centered = render(r"\cfrac[c]{1}{22222}", true);
    assert_close(centered.width, default.width, "width");
    assert_close(centered.height, default.height, "height");
    assert_close(centered.depth, default.depth, "depth");
    let default_glyphs = glyphs(&default);
    let centered_glyphs = glyphs(&centered);
    assert_eq!(default_glyphs.len(), centered_glyphs.len());
    for (actual, expected) in centered_glyphs.iter().zip(&default_glyphs) {
        assert_close(actual.x, expected.x, "x");
        assert_close(actual.y, expected.y, "y");
    }
    assert!(centered.mathml.contains("<mfrac>"));
    assert!(!centered.mathml.contains("numalign"));
}

#[test]
fn cfrac_accepts_whitespace_and_surrounding_groups() {
    let canonical = render(r"\cfrac[l]{1}{22222}", true);
    for source in [r"\cfrac [l] {1}{22222}", "\\cfrac\n[ l ]{1}{22222}"] {
        let output = render(source, true);
        assert_close(output.width, canonical.width, "width");
        assert_close(output.height, canonical.height, "height");
        assert_close(output.depth, canonical.depth, "depth");
        assert_close(numerator_x(&output, source), 0.0, "numerator x");
        assert!(output.mathml.contains("<mfrac numalign=\"left\">"));
    }

    let grouped_source = r"{\cfrac[l]{1}{22222}}";
    let grouped = render(grouped_source, true);
    assert_close(grouped.width, canonical.width, "grouped width");
    assert_close(
        numerator_x(&grouped, grouped_source),
        0.0,
        "grouped numerator x",
    );
}

#[test]
fn cfrac_alignment_keeps_display_style_and_source_origins() {
    let source = r"\cfrac[l]{a}{b}";
    let inline = render(source, false);
    let display = render(source, true);
    assert_close(inline.width, display.width, "inline width");
    assert_close(inline.height, display.height, "inline height");
    assert_close(inline.depth, display.depth, "inline depth");
    assert!(
        inline
            .mathml
            .contains("<mstyle displaystyle=\"true\" scriptlevel=\"0\"><mfrac numalign=\"left\">")
    );

    let a_start = source.find("{a}").expect("a marker") + 1;
    let b_start = source.find("{b}").expect("b marker") + 1;
    let glyphs = glyphs(&inline);
    assert_eq!(glyphs.len(), 2);
    assert_eq!(
        (glyphs[0].source_start, glyphs[0].source_end),
        (a_start, a_start + 1)
    );
    assert_eq!(
        (glyphs[0].origin_start, glyphs[0].origin_end),
        (a_start, a_start + 1)
    );
    assert_eq!(
        (glyphs[1].source_start, glyphs[1].source_end),
        (b_start, b_start + 1)
    );
    assert_eq!(
        (glyphs[1].origin_start, glyphs[1].origin_end),
        (b_start, b_start + 1)
    );
    assert_close(glyphs[0].x, 0.0, "left-aligned numerator x");
}

#[test]
fn cfrac_alignment_rejects_invalid_and_malformed_options_with_located_errors() {
    for (source, marker) in [
        (r"\cfrac[x]{a}{b}", 'x'),
        (r"\cfrac[]{a}{b}", ']'),
        (r"\cfrac[{l}]{a}{b}", '{'),
        (r"\cfrac[lr]{a}{b}", 'r'),
    ] {
        let error = render_math(source, MathOptions::default()).expect_err("invalid option");
        assert!(
            error
                .message
                .contains("continued-fraction alignment requires [l], [c] or [r]"),
            "{source}: {}",
            error.message
        );
        let open = source.find('[').expect("option opener");
        let start = open + source[open..].find(marker).expect("option marker");
        assert_eq!(
            error.span,
            Span {
                start,
                end: start + marker.len_utf8()
            },
            "{source}"
        );
    }

    for source in [r"\cfrac[l", r"\cfrac[", r"\cfrac[ l "] {
        let error = render_math(source, MathOptions::default()).expect_err("unclosed option");
        assert_eq!(
            error.message, "unclosed continued-fraction alignment option",
            "{source}"
        );
        let open = source.find('[').expect("option opener");
        assert_eq!(
            error.span,
            Span {
                start: open,
                end: open + 1
            },
            "{source}"
        );
    }

    let source = r"\cfrac[l{a}{b}";
    let error = render_math(source, MathOptions::default()).expect_err("missing option closer");
    assert!(error.message.contains("continued-fraction alignment"));
    let start = source.find('{').expect("argument opener");
    assert_eq!(
        error.span,
        Span {
            start,
            end: start + 1
        }
    );

    let error =
        render_math(r"\cfrac[l]{a}", MathOptions::default()).expect_err("missing denominator");
    assert!(error.message.contains("missing math argument"));
}
