use latech_core::{MathOptions, render_math};

fn mathml(source: &str) -> String {
    render_math(source, MathOptions::default()).unwrap().mathml
}

#[test]
fn operator_spacing_uses_the_current_script_size() {
    for (style, size, normal) in [
        ("", 1.0_f32, true),
        (r"\displaystyle", 1.0, true),
        (r"\scriptstyle", 0.7, false),
        (r"\scriptscriptstyle", 0.5, false),
    ] {
        let output = mathml(&format!(r"{style} x\sin x+1=2"));
        let thin = format!("{:.5}", 1.0 / 6.0 * size);
        let mut expected = vec![thin.as_str(); 2];
        if normal {
            expected.extend(["0.22222", "0.22222", "0.27778", "0.27778"]);
        }
        let gaps: Vec<_> = output
            .split("<mspace width=\"")
            .skip(1)
            .map(|part| part.split_once("em\"/>").unwrap().0)
            .collect();
        assert_eq!(gaps, expected, "{style}");
    }
}

#[test]
fn explicit_spaces_preserve_binary_operator_context() {
    let output = mathml(r"+\,a+\,+b=\,-c+\,");
    assert_eq!(output.matches("0.22222em").count(), 2);
    assert_eq!(output.matches("0.27778em").count(), 2);
    assert_eq!(output.matches("0.16667em").count(), 4);
    assert!(!mathml(r"a+\,=b").contains("0.22222em"));
}

#[test]
fn expanded_variants_and_escaped_operators_keep_their_markup() {
    let output = mathml(r"\def\f#1{\mathbf{#1}}\f{x}<\&>\Gamma");
    assert!(output.contains(r#"<mi mathvariant="bold">x</mi>"#));
    assert!(output.contains(r#"<mi mathvariant="normal">Γ</mi>"#));
    for entity in ["&lt;", "&amp;", "&gt;"] {
        assert!(output.contains(&format!(r#"<mo lspace="0em" rspace="0em">{entity}</mo>"#)));
    }
    assert!(output.contains(r"\f{x}&lt;\&amp;&gt;\Gamma</annotation>"));
}
