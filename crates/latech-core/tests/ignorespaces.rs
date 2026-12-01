use latech_core::{CatCode, TexEngine, TexTokenKind};

fn text(source: &str) -> String {
    let mut engine = TexEngine::new_initialization(source);
    let mut result = String::new();
    while let Some(token) = engine.next().unwrap() {
        match token.kind {
            TexTokenKind::Character(c, CatCode::Letter | CatCode::Other) => result.push(c),
            TexTokenKind::Space => result.push(' '),
            TexTokenKind::Control(id) if engine.name(id) == "par" => {}
            other => panic!("unexpected unconsumed token: {other:?}"),
        }
    }
    result.trim().to_owned()
}

#[test]
fn expands_space_macros_and_stops_at_the_first_nonspace() {
    let value = text(
        "\\catcode123=1 \\catcode125=2 \\catcode35=6 \\def\\Gap{ }\\def\\Prefix{\\Gap\\Gap X}\\ignorespaces\\Prefix\\Gap Y\\end",
    );
    assert_eq!(value, "X Y");
}

#[test]
fn noexpand_keeps_its_temporary_relax_semantics() {
    let value =
        text("\\catcode123=1 \\catcode125=2 \\def\\Bad{BAD}\\ignorespaces\\noexpand\\Bad Y\\end");
    assert_eq!(value, "Y");
    let source = "\\catcode123=1 \\catcode125=2 \\shipout\\hbox{\\ignorespaces\\noexpand\\special{kept}}\\end";
    let mut engine = TexEngine::new_initialization(source);
    while engine.next().unwrap().is_some() {}
    assert_eq!(
        engine.shipped_pages()[0].specials()[0].payload.as_ref(),
        b"kept"
    );
}
