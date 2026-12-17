use latech_core::{CatCode, TexEngine, TexTokenKind};

fn text(source: &str) -> String {
    let mut engine = TexEngine::new(source);
    let mut out = String::new();
    while let Some(token) = engine.next().unwrap() {
        if let TexTokenKind::Character(ch, CatCode::Letter | CatCode::Other) = token.kind {
            out.push(ch);
        }
    }
    out
}

#[test]
fn stepcounter_resets_direct_and_nested_children() {
    let out = text(concat!(
        r"\newcounter{section}\newcounter{subsection}[section]",
        r"\newcounter{subsubsection}[subsection]",
        r"\setcounter{section}{2}\setcounter{subsection}{3}",
        r"\setcounter{subsubsection}{4}\stepcounter{section}",
        r"\arabic{section},\arabic{subsection},\arabic{subsubsection}"
    ));
    assert_eq!(out, "3,0,0");
}

#[test]
fn setcounter_and_addtocounter_preserve_child_values() {
    let out = text(concat!(
        r"\newcounter{parent}\newcounter{child}[parent]",
        r"\setcounter{parent}{1}\setcounter{child}{5}",
        r"\setcounter{parent}{7}\arabic{parent}:\arabic{child};",
        r"\addtocounter{parent}{2}\arabic{parent}:\arabic{child}"
    ));
    assert_eq!(out, "7:5;9:5");
}

#[test]
fn stepcounter_resets_all_children_and_grandchildren() {
    let out = text(concat!(
        r"\newcounter{p}\newcounter{a}[p]\newcounter{b}[p]\newcounter{g}[a]",
        r"\setcounter{a}{4}\setcounter{b}{5}\setcounter{g}{6}",
        r"\stepcounter{p}\arabic{p}\arabic{a}\arabic{b}\arabic{g}"
    ));
    assert_eq!(out, "1000");
}

#[test]
fn unrelated_parent_step_leaves_sibling_children_alone() {
    let out = text(concat!(
        r"\newcounter{p}\newcounter{q}\newcounter{c}[p]",
        r"\setcounter{q}{2}\setcounter{c}{3}\stepcounter{q}",
        r"\arabic{q}\arabic{c}"
    ));
    assert_eq!(out, "33");
}

#[test]
fn expanded_parent_name_registers_reset() {
    let out = text(concat!(
        r"\def\parent{section}\newcounter{section}",
        r"\newcounter{child}[\parent]\setcounter{child}{4}",
        r"\stepcounter{section}\arabic{section}\arabic{child}"
    ));
    assert_eq!(out, "10");
}

#[test]
fn undefined_parent_and_duplicate_child_report_errors() {
    let mut engine = TexEngine::new(r"\newcounter{child}[missing]");
    let error = loop {
        match engine.next() {
            Ok(Some(_)) => {}
            Ok(None) => panic!("expected undefined parent error"),
            Err(error) => break error,
        }
    };
    assert_eq!(error.message, "undefined counter 'missing'");

    let mut engine = TexEngine::new(r"\newcounter{child}\newcounter{child}");
    let error = loop {
        match engine.next() {
            Ok(Some(_)) => {}
            Ok(None) => panic!("expected duplicate counter error"),
            Err(error) => break error,
        }
    };
    assert_eq!(error.message, "counter 'child' is already defined");
}
