use super::{SymbolKind, parse};
use crate::{LintPolicy, Severity};

#[test]
fn forward_references_keep_the_first_label_across_duplicates_and_verbatim() {
    let source = r"\cref{ β ,missing,β }\label{ β }\label{β}\label{ β }
\verb|\ref{missing}|\begin{verbatim}\label{missing}\end{verbatim}\ref{β}";
    let mut tree = parse(r"\label{missing}\ref{missing}");
    tree.reparse(source);
    let first = source.find("β }\\label{β}").unwrap();
    let targets: Vec<_> = tree
        .symbols
        .iter()
        .filter(|s| s.kind == SymbolKind::LabelReference)
        .map(|s| s.target.map(|id| tree.symbols[id].span.start))
        .collect();
    assert_eq!(targets, [Some(first), None, Some(first), Some(first)]);
    let warnings: Vec<_> = tree
        .diagnostics
        .iter()
        .map(|d| (d.severity, d.code, &source[d.span.start..d.span.end]))
        .collect();
    assert_eq!(
        warnings,
        [
            (Severity::Warning, LintPolicy::UNDEFINED_LABEL, "missing"),
            (Severity::Warning, LintPolicy::DUPLICATE_LABEL, "β"),
            (Severity::Warning, LintPolicy::DUPLICATE_LABEL, "β"),
        ]
    );
    assert_eq!(tree.symbols, parse(source).symbols);
}

#[test]
fn let_values_see_the_previous_binding_and_do_not_execute_as_commands() {
    let source = r"\def\x{a}\let\x=\x\verb|\let\x=\wrong|\x
\let\c=\catcode\let\b=\begin\let\l=\label{not-a-label}
\expandafter\let\csname alias-1\endcsname=\x
\csname alias-1\endcsname";
    let tree = parse(source);
    assert!(tree.diagnostics.is_empty());
    assert!(
        !tree
            .symbols
            .iter()
            .any(|s| s.kind == SymbolKind::LabelDefinition)
    );
    let targets: Vec<_> = tree
        .symbols
        .iter()
        .filter(|s| {
            s.kind == SymbolKind::MacroReference && matches!(s.name.as_str(), "\\x" | "\\alias-1")
        })
        .map(|s| tree.symbols[s.target.unwrap()].span.start)
        .collect();
    let original = source.find("\\x").unwrap();
    let rebound = source.find("\\x=").unwrap();
    let alias = source.find("alias-1").unwrap();
    assert_eq!(targets, [original, rebound, rebound, alias]);
}

fn check_snapshot(snapshot: &mut super::SyntaxSnapshot, text: &str) {
    let previous = (snapshot.tokens.clone(), snapshot.nodes.clone());
    let commands = |snapshot: &super::SyntaxSnapshot, source: &str| -> Vec<String> {
        let commands = snapshot
            .tokens
            .iter()
            .filter(|t| t.kind == crate::TokenKind::Command);
        commands
            .map(|t| source[t.span.start..t.span.end].to_owned())
            .collect()
    };
    let spellings = commands(snapshot, &snapshot.source.clone());
    let spans = |tree: &super::SyntaxTree| -> (Vec<_>, Vec<_>) {
        (
            tree.nodes.iter().map(|node| node.span()).collect(),
            tree.symbols.iter().map(|symbol| symbol.span).collect(),
        )
    };
    let (mut node_spans, mut symbol_spans) = spans(snapshot);
    let preserved = snapshot.reparse(text.into());
    let fresh = parse(text);
    if let Some(preserved) = preserved {
        preserved.relocate(&mut node_spans);
        assert_eq!(node_spans, spans(&fresh).0, "{text:?}");
        if preserved.symbols {
            preserved.relocate(&mut symbol_spans);
            assert_eq!(symbol_spans, spans(&fresh).1, "{text:?}");
        }
        let (tokens, nodes) = previous;
        assert!(
            tokens
                .iter()
                .map(|t| t.kind)
                .eq(fresh.tokens.iter().map(|t| t.kind))
        );
        let shape = |nodes: &[super::Node]| -> Vec<_> {
            nodes.iter().map(|n| (n.kind(), n.token_range())).collect()
        };
        assert_eq!(shape(&nodes), shape(&fresh.nodes), "{text:?}");
        assert_eq!(spellings, commands(snapshot, text), "{text:?}");
    }
    assert_eq!(snapshot.root, fresh.root);
    assert_eq!(snapshot.tokens, fresh.tokens, "{text:?}");
    assert_eq!(snapshot.nodes.len(), fresh.nodes.len(), "{text:?}");
    for (a, b) in snapshot.nodes.iter().zip(&fresh.nodes) {
        assert_eq!(a.span(), b.span(), "{text:?}");
        assert_eq!(a.kind(), b.kind());
        assert_eq!(snapshot.environment(a), fresh.environment(b));
        assert_eq!(a.token_range(), b.token_range());
        assert_eq!(a.parent(), b.parent());
        assert_eq!(a.after(), b.after());
    }
    assert_eq!(snapshot.symbols, fresh.symbols);
    for symbol in &snapshot.symbols {
        assert_eq!(snapshot.names().get(symbol.name_id), &symbol.name);
    }
    assert_eq!(snapshot.reference_arguments, fresh.reference_arguments);
    assert_eq!(snapshot.diagnostics, fresh.diagnostics);
    assert_eq!(
        snapshot.citations(),
        &fresh.citation_syntax(text),
        "{text:?}"
    );
}

#[test]
fn preserved_syntax_distinguishes_text_only_edits() {
    let mut text = super::SyntaxSnapshot::new("\\input foo \\label{a}".into());
    let preserved = text
        .reparse("\\input bar \\label{a}".into())
        .expect("dependent text edit preserves structure");
    assert!(preserved.symbols);
    assert!(preserved.text_only);

    let mut comment = super::SyntaxSnapshot::new("% old\n\\label{a}".into());
    let preserved = comment
        .reparse("% next\n\\label{a}".into())
        .expect("comment edit preserves structure");
    assert!(preserved.symbols);
    assert!(!preserved.text_only);

    let mut whitespace = super::SyntaxSnapshot::new("word \n\\label{a}".into());
    let preserved = whitespace
        .reparse("word  \\label{a}".into())
        .expect("whitespace edit preserves structure");
    assert!(preserved.symbols);
    assert!(!preserved.text_only);
}

#[test]
fn edits_preserve_structure_and_refresh_meanings() {
    let source = r"\newcommand{\foo}[1]{#1}\begin{document}
% Hello
\section{α}\label{one}\ref{two}\cite{abc}
\begin{verbatim}\foo{bad % }\end{verbatim}
\foo{β}\end{document}";
    let mut snapshot = super::SyntaxSnapshot::new(source.into());
    for text in [
        source
            .replace("Hello", "🦀")
            .replace("one", "two")
            .replace("abc", "x,y"),
        source.replace('\n', "\r\n  "),
        source.replace("document", "theorem"),
        source.replace("verbatim", "normal"),
        source.replace("bad", r"\end{verbatim}"),
        source.replace("α", "δ{}"),
        source.replace("foo", "bar"),
        source.replace("Hello", "\n{"),
        String::new(),
    ] {
        check_snapshot(&mut snapshot, &text);
        check_snapshot(&mut snapshot, source);
    }
}

#[test]
fn edits_keep_cached_citations_and_semantic_spans_in_sync() {
    let source = r"% header
\documentclass{article}
\usepackage{natbib}\usepackage{biblatex}
\addbibresource[location=local]{refs.bib}
\begin{document}
Intro \section{Title} \label{alpha}\label{alpha}
\cref{alpha,beta} \cite{first} \citep[see]{x, y} \nocite{*}
Middle \begin{thebibliography}{9}\bibitem[Name]{first} Entry\end{thebibliography}
\catcode 64=11 \end{document}";
    let mut snapshot = super::SyntaxSnapshot::new(source.into());
    assert_eq!(snapshot.citations().citations.len(), 3);
    for text in [
        source
            .replace("Intro", "Δ")
            .replace("Middle", "longer")
            .replace("first}", "short}"),
        source
            .replace("header", "😀")
            .replace("Intro", "α")
            .replace("Middle", "additional"),
        source.replacen("first", "αβγ", 1),
        source.replacen("first", "a,b", 1),
        source.replace("Title", "chapter"),
        source.replace("alpha,beta", "beta,alpha,gamma"),
        source.replacen("alpha", "beta", 1),
        source.replace("natbib", "graphicx"),
        source.replace("local", "remote"),
        source.replace("Name", "Other"),
        source.replace('\n', "\r\n"),
    ] {
        check_snapshot(&mut snapshot, &text);
        check_snapshot(&mut snapshot, source);
    }
}

#[test]
fn semantic_edits_recheck_arguments_and_raw_operands() {
    for source in [
        r"\section{Title \cite{old}} \ref{old}",
        r"\def\foo{\label{old}}\foo \ref{new}",
        r"\csname old\endcsname \cite{a}",
        r"\font\foo=old \foo",
        r"\bibliography{old}\cite{old}",
        r"\addbibresource[label={old}]{old.bib}",
        r"\usepackage[old]{geometry}\usepackage[new]{geometry}",
        r"\newenvironment{old}{}{}\begin{old}\end{old}",
        r"\endinput old \cite{a}",
        r"\begin{verbatim}old\end{verbatim} \cite{old}",
    ] {
        let mut snapshot = super::SyntaxSnapshot::new(source.into());
        check_snapshot(&mut snapshot, source);
        for value in ["new", "β", "*", "x,y", "\n", ""] {
            check_snapshot(&mut snapshot, &source.replace("old", value));
            check_snapshot(&mut snapshot, source);
        }
    }
}

#[test]
fn edits_around_endinput_conditionals_refresh_duplicate_commands() {
    for source in [
        "\\ifdefined\\foo\n\\newcommand\\alpha{a}\n\\expandafter\\endinput\\fi\n\\newcommand\\alpha{b}\n",
        "\\ifdefined\\foo\n\\newcommand\\alpha{a}\n\\else\n\\newcommand\\alpha{b}\n\\relax\\expandafter\\endinput\\fi\n\\newcommand\\alpha{c}\n",
    ] {
        let mut snapshot = super::SyntaxSnapshot::new(source.into());
        for text in [
            source.to_owned(),
            source.replace("\\endinput", "\\relax"),
            source.replace("\\expandafter\\endinput", "\\endinput"),
            source.replace("\\expandafter\\endinput", "\\relax"),
            source.replace("\\fi", "\\relax"),
            source.replace("\\ifdefined", "\\ifx"),
            source.replace("\\alpha", "\\beta"),
            source.replace("{a}", "{long}"),
            source.replace("\\fi", "\\else\\relax\\fi"),
            source.replace("\\fi", "{\\fi}"),
            format!("{source}\\newcommand\\alpha{{extra}}\n"),
        ] {
            check_snapshot(&mut snapshot, &text);
            check_snapshot(&mut snapshot, source);
        }
    }
}

#[test]
fn edits_around_top_level_endinput_refresh_duplicate_commands() {
    let source = "\\newcommand\\alpha{a}\n\\endinput\n\\newcommand\\alpha{b}\n";
    let mut snapshot = super::SyntaxSnapshot::new(source.into());
    for text in [
        source.to_owned(),
        source.replace("\\endinput", "\\relax"),
        source.replace("\\endinput", "\\endinput\n\\relax"),
        source.replace("\\endinput", "{\\endinput}"),
        source.replace("\\endinput", "\\string\\endinput"),
        source.replace("\\endinput", "\\expandafter\\endinput"),
        source.replace("\\endinput\n", "\\endinput "),
        source.replace("\\endinput\n", "\\endinput  \n"),
        source.replace("\\newcommand\\alpha{b}", "\\newcommand\\alpha{c}"),
        source.replacen(
            "\\newcommand\\alpha{a}",
            "\\newcommand\\alpha{a}\\newcommand\\beta{d}",
            1,
        ),
        source.replace('\n', "\r\n"),
        format!("{source}% trailing\n"),
    ] {
        check_snapshot(&mut snapshot, &text);
        check_snapshot(&mut snapshot, source);
    }
    assert!(
        snapshot.diagnostics.iter().all(|d| d.code != "L0012"),
        "{:?}",
        snapshot.diagnostics
    );
}

#[test]
fn edits_inside_conditional_branches_refresh_duplicate_commands() {
    for source in [
        "\\ifx\\a\\b\n\\newcommand\\foo{x}\n\\else\n\\newcommand\\foo{y}\n\\fi\n",
        "\\SetupKeyvalOptions{prefix=demo@}\n\\DeclareBoolOption{flag}\n\\ifdemo@flag\n\\newcommand\\x{a}\n\\else\n\\newcommand\\x{b}\n\\fi\n",
    ] {
        let mut snapshot = super::SyntaxSnapshot::new(source.into());
        for text in [
            source.to_owned(),
            source.replace("\\ifx", "\\ifnum"),
            source.replace("\\else", ""),
            source.replace("\\fi", ""),
            source.replace("x", "longer"),
            source.replace("\\foo", "\\foo@bar"),
            source.replace("demo@", "other@"),
            source.replace("flag", "other"),
            format!("{source}\\else\n\\newcommand\\foo{{z}}\n"),
        ] {
            check_snapshot(&mut snapshot, &text);
            check_snapshot(&mut snapshot, source);
        }
    }
}

#[test]
fn edits_inside_include_in_release_blocks_refresh_duplicate_commands() {
    for source in [
        "\\IncludeInRelease{2025/06/01}{\\dup}{new}%\n\\newcommand{\\dup}{a}\n\\EndIncludeInRelease\n\\IncludeInRelease{0000/00/00}{\\dup}{old}%\n\\newcommand{\\dup}{b}\n\\EndIncludeInRelease\n",
        "\\IncludeInRelease{2024/11/01}{\\MakeLinkTarget}{Record}%\n\\NewDocumentCommand\\dup{}{a}\n\\EndIncludeInRelease\n\\IncludeInRelease{2022/06/01}{\\MakeLinkTarget}{Record}%\n\\NewDocumentCommand\\dup{}{b}\n\\EndIncludeInRelease\n",
        "\\IncludeInRelease{2021/11/15}{ltmeta}{new}\n\\newcommand\\alpha{a}\n\\EndIncludeInRelease\n\\IncludeInRelease{0000/00/00}{ltmeta}{old}\n\\newcommand\\alpha{b}\n\\EndIncludeInRelease\n",
    ] {
        let mut snapshot = super::SyntaxSnapshot::new(source.into());
        for text in [
            source.to_owned(),
            source.replacen("\\IncludeInRelease", "\\relax", 1),
            source.replace("\\EndIncludeInRelease", "\\relax"),
            source.replace("\\EndIncludeInRelease", "\\EndIncludeInRelease\n"),
            source.replace("\\newcommand", "\\renewcommand"),
            source.replace("\\NewDocumentCommand", "\\NewExpandableDocumentCommand"),
            source.replace("{a}", "{long}"),
            source.replace("\\alpha", "\\beta"),
            source.replace("\\MakeLinkTarget", "\\OtherTarget"),
            source.replace("ltmeta", "othermeta"),
            source.replacen("\\dup", "\\other", 1),
            source.replacen("\\MakeLinkTarget", "\\OtherTarget", 1),
            source.replacen("ltmeta", "othermeta", 1),
            source.replace("2025/06/01", "2024/06/01"),
            source.replace("{new}", "{longer}"),
            format!("{source}\\newcommand\\extra{{x}}\n"),
        ] {
            check_snapshot(&mut snapshot, &text);
            check_snapshot(&mut snapshot, source);
        }
    }
}

#[test]
fn edits_inside_sequential_value_conditionals_refresh_duplicate_commands() {
    for source in [
        "\\ifnum\\UL@ptsize=10\\relax\n\\newcommand*{\\UL@fonttitle}{a}\n\\fi\n\\ifnum\\UL@ptsize=11\\relax\n\\newcommand*{\\UL@fonttitle}{b}\n\\fi\n\\ifnum\\UL@ptsize=12\\relax\n\\newcommand*{\\UL@fonttitle}{c}\n\\fi\n",
        "\\newcommand{\\one}{alpha}\n\\newcommand{\\two}{beta}\n\\ifx\\subject\\one\n\\newcommand\\dup{a}\n\\fi\n\\ifx\\subject\\two\n\\newcommand\\dup{b}\n\\fi\n",
        "\\def\\@test{french}%\n\\ifx\\languagename\\@test\n\\newcommand{\\slidename}{transparent}%\n\\fi\n\\def\\@test{english}%\n\\ifx\\languagename\\@test\n\\newcommand{\\slidename}{slide}%\n\\fi\n",
    ] {
        let mut snapshot = super::SyntaxSnapshot::new(source.into());
        let mut edits = vec![
            source.to_owned(),
            source.replace("\\ifnum", "\\ifx"),
            source.replace("\\ifx", "\\ifnum"),
            source.replace("\\relax", ""),
            source.replace("\\fi", ""),
            source.replace("\\fi", "\\else\\relax\\fi"),
            source.replace("\\fi", "{\\fi}"),
            source.replace("alpha", "beta"),
            source.replace("beta", "gamma"),
            source.replace("french", "english"),
            source.replace("english", "french"),
            source.replace("=11", "=10"),
            source.replace("=12", "=13"),
            source.replace("=10", "= 10"),
            source.replacen("\\UL@ptsize", "\\count@", 1),
            source.replacen("\\subject", "\\other", 1),
            source.replacen("\\@test", "\\probe", 1),
            source.replace("{a}", "{long}"),
            format!("{source}\\newcommand\\dup{{extra}}\n"),
        ];
        if source.contains("\\ifx\\subject\\two") {
            edits.push(source.replacen("\\ifx\\subject\\two", "\\relax\n\\ifx\\subject\\two", 1));
        }
        if source.contains("\\ifnum\\UL@ptsize") {
            edits.push(source.replacen("\\fi\n", "\\fi\n\\def\\UL@ptsize{11}\n", 1));
        }
        for text in edits {
            check_snapshot(&mut snapshot, &text);
            check_snapshot(&mut snapshot, source);
        }
    }
}

#[test]
fn edits_inside_literal_suffix_command_names_refresh_symbols() {
    let source = "\\newcommand\\foo_bar{x}\n\\newcommand\\@bar{x}\n\\foo_bar\\@bar\n";
    let mut snapshot = super::SyntaxSnapshot::new(source.into());
    for text in [
        source.replace("foo_bar", "foo_baz"),
        source.replace("bar", "baz"),
        source.replace("foo_bar", "foo@bar"),
        source.replacen("foo_bar", "foo_qux", 1),
    ] {
        check_snapshot(&mut snapshot, &text);
        check_snapshot(&mut snapshot, source);
    }
}

#[test]
fn edits_around_expansion_helper_targets_refresh_symbols() {
    for source in [
        "\\NewDocumentCommand \\exp_not:c {m} {x}\n",
        "\\exp_after:wN \\newcommand \\cs:w {x}\n",
        "\\def\\exp_not:c{x}\n",
    ] {
        let mut snapshot = super::SyntaxSnapshot::new(source.into());
        for text in [
            source.to_owned(),
            source.replace("exp_not:c", "exp_not:N"),
            source.replace("cs:w", "cs:x"),
            source.replace("exp_not:c", "literal"),
            source.replace("cs:w", "literal"),
            source.replace("literal", "exp_not:c"),
            source.replace("literal", "cs:w"),
            source.replace("{x}", "{long}"),
            source.replace('\n', "\r\n"),
        ] {
            check_snapshot(&mut snapshot, &text);
            check_snapshot(&mut snapshot, source);
        }
    }
}

#[test]
fn edits_inside_macro_body_conditionals_refresh_duplicate_commands() {
    for source in [
        "\\newcommand{\\wrap}{\\ifdefined\\flag\\newcommand\\dup{a}\\else\\newcommand\\dup{b}\\fi}\n",
        "\\newenvironment{box}[1][]{\\ifdim#1>1pt\\newcommand{\\dup}{a}\\else\\newcommand{\\dup}[1]{#1}\\fi}{}\n",
        "\\newif\\ifalphaflag\n\\newcommand{\\wrap}{\\ifalphaflag\\newcommand\\dup{a}\\else\\newcommand\\dup{b}\\fi}\n",
    ] {
        let mut snapshot = super::SyntaxSnapshot::new(source.into());
        assert!(
            snapshot.diagnostics.iter().all(|d| d.code != "L0012"),
            "{source:?}: {:?}",
            snapshot.diagnostics
        );
        for text in [
            source.to_owned(),
            source.replace("\\else", ""),
            source.replace("\\fi", ""),
            source.replace("\\ifdefined", "\\ifx"),
            source.replace("\\ifdim", "\\ifnum"),
            source.replace("\\newif\\ifalphaflag", "\\newif\\ifbetaflag"),
            source.replace("alphaflag", "betaflag"),
            source.replace("{a}", "{longer}"),
            source.replace("\\dup", "\\dup@more"),
            source.replace("\\newcommand", "\\renewcommand"),
            source.replace("\\else", "\\newcommand\\dup{c}\\else"),
            format!("{source}\\newcommand\\extra{{c}}\n"),
        ] {
            check_snapshot(&mut snapshot, &text);
            check_snapshot(&mut snapshot, source);
        }
    }
}

#[test]
fn edits_inside_with_suffix_variants_and_loops_refresh_diagnostics() {
    for source in [
        "\\newcommand\\foo{a}\n\\WithSuffix\\newcommand\\foo*{b}\n",
        "\\WithSuffix\\newcommand\\foo*{a}\n\\WithSuffix\\newcommand\\foo*{b}\n",
    ] {
        let mut snapshot = super::SyntaxSnapshot::new(source.into());
        for text in [
            source.to_owned(),
            source.replacen("*", "+", 1),
            source.replace('*', "+"),
            source.replacen("*", "", 1),
            source.replace("\\WithSuffix", ""),
            source.replace("WithSuffix", "WithSuffix\n"),
            source.replace("foo", "foo@long"),
            source.replace("{b}", "{c}"),
            format!("{source}\\WithSuffix\\newcommand\\foo*{{d}}\n"),
        ] {
            check_snapshot(&mut snapshot, &text);
            check_snapshot(&mut snapshot, source);
        }
    }

    let source = "\\loop\n\\ifnum\\count@<2\n\\newcommand\\loop@body{a}\n\\repeat\n\\newif{\\ifalphaflag}\n\\ifalphaflag\n\\newcommand\\alpha@newif{a}\n\\else\n\\newcommand\\alpha@newif{b}\n\\fi\n";
    let mut snapshot = super::SyntaxSnapshot::new(source.into());
    for text in [
        source.to_owned(),
        source.replace("\\loop", "\\relax"),
        source.replace("\\repeat", "\\fi"),
        source.replace("\\newif{\\ifalphaflag}", "\\newif\\ifalphaflag"),
        source.replace("alphaflag", "otherflag"),
        source.replace("{a}", "{longer}"),
        format!("{source}\\ifdefined\\x\n\\newcommand\\alpha@x{{z}}\n\\fi\n"),
    ] {
        check_snapshot(&mut snapshot, &text);
        check_snapshot(&mut snapshot, source);
    }
}

#[test]
fn randomized_edits_match_fresh_syntax() {
    let mut state = 0xb46a_4c1d_u32;
    let mut pick = |limit: usize| {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        state as usize % limit
    };
    let fragments = [
        "",
        " ",
        "\r",
        "\n",
        "\r\n",
        "%",
        "α",
        "😀",
        "pre",
        "foo",
        "[",
        "]",
        "{",
        "}",
        "$",
        "\\",
        "\\verb|",
        "\\let",
        "\\end{a}",
        "\\catcode",
    ];
    for base in [
        "a😀 b\r\n% comment\n\\foo{α} \\ref{x} \\label{x}\n",
        r"\begin{a}one \begin{verbatim}%} \end{verbatim}\end{a}",
        r"\def\foo#1{\begin{abc}#1}\foo{\cite{a,b}}\vadjust pre{$x$}",
        r"\DefineVerbatimEnvironment{a}{Verbatim}{}\begin{a}%}\end{a}",
        r"\let\a=\verb \verb|}%|\catcode 64=11 \foo{",
        r"\newcommand{\foo}[1]{\verb|#1|}\section[bad{x}",
        r"alpha \cite{xy} \label{a} \cref{a,b} \bibliography{refs} ω",
        r"\addbibresource[location=local]{a.bib}\cite[see]{a,b}\nocite{*}",
    ] {
        let mut snapshot = super::SyntaxSnapshot::new(base.into());
        for _ in 0..80 {
            let mut text = base.to_owned();
            check_snapshot(&mut snapshot, &text);
            for _ in 0..6 {
                let mut offsets = text.char_indices().map(|(i, _)| i).collect::<Vec<_>>();
                offsets.push(text.len());
                let start = pick(offsets.len());
                let end = (start + pick(4)).min(offsets.len() - 1);
                text.replace_range(
                    offsets[start]..offsets[end],
                    fragments[pick(fragments.len())],
                );
                check_snapshot(&mut snapshot, &text);
            }
        }
    }
}

#[test]
fn edits_around_conditional_declarations_and_providers_refresh_duplicates() {
    for source in [
        "\\let\\ettl@ifdefined\\ifdefined\n\\ettl@ifdefined\\pdfmatch\n\\newcommand\\dup{a}\n\\else\n\\newcommand\\dup{b}\n\\fi\n",
        "\\def\\ifcaptionlabel{\\if@tempswa}\n\\ifcaptionlabel\n\\newcommand\\dup{a}\n\\else\n\\newcommand\\dup{b}\n\\fi\n",
        "\\FamilyBoolKey{MUC}{headline}{MUC@headline}\n\\ifMUC@headline\n\\newcommand\\dup{a}\n\\else\n\\newcommand\\dup{b}\n\\fi\n",
        "\\newif\\ifrecthy@versiongreater\n\\cs_new_protected:Npn \\ifRecthyVersionGreater #1 #2 {\n  \\ifnum #1 > #2\\relax\n    \\recthy@versiongreatertrue\n  \\else\n    \\recthy@versiongreaterfalse\n  \\fi\n  \\ifrecthy@versiongreater\n}\n\\ifRecthyVersionGreater{4}{0}\n\\newcommand\\dup{a}\n\\else\n\\newcommand\\dup{b}\n\\fi\n",
        "\\long\\csdef{helper}#1\\fi#2{\\fi#1}\n\\ifdefined\\flag\n\\newcommand\\dup{a}\n\\else\n\\newcommand\\dup{b}\n\\fi\n",
        "\\SetupKeyvalOptions{family=demo,prefix=demo@}\n\\DeclareBoolOption{flag}\n\\ifdemo@flag\n\\tl_new:N \\g_demo_tl\n\\NewDocumentCommand\\SetAuthors{m}{a}\n\\else\n\\NewDocumentCommand\\SetAuthors{m}{b}\n\\fi\n",
    ] {
        let mut snapshot = super::SyntaxSnapshot::new(source.into());
        for text in [
            source.to_owned(),
            source.replace("\\ifdefined", "\\ifx"),
            source.replace("\\if@tempswa", "\\relax"),
            source.replace("\\else", ""),
            source.replace("\\fi", ""),
            source.replace("headline", "other"),
            source.replace("MUC@", "OTHER@"),
            source.replace("recthy", "other"),
            source.replace("{4}{0}", "{5}{1}"),
            source.replace("\\csdef", "\\def"),
            source.replace("\\tl_new:N", "\\tl_set:Nn"),
            source.replace("dup", "dup@more"),
            source.replace("{a}", "{long}"),
            source.replace('\n', "\r\n"),
            format!("{source}% trailing\n"),
        ] {
            check_snapshot(&mut snapshot, &text);
            check_snapshot(&mut snapshot, source);
        }
    }
}

#[test]
fn nodes_are_contiguous_and_list_their_children() {
    let source =
        "\\begin{x}{a [b] $c$}\\end{x} \\verb|}| {open \\begin{verbatim}{\\end{verbatim} \\(m";
    let tree = parse(source);
    for (id, node) in tree.nodes.iter().enumerate() {
        let expected: Vec<_> = (0..tree.nodes.len())
            .filter(|&child| tree.nodes[child].parent() == Some(id))
            .collect();
        assert_eq!(tree.children(id).collect::<Vec<_>>(), expected);
        assert!(id < node.after() && node.after() <= tree.nodes.len());
    }
    assert_eq!(size_of::<super::Node>(), 4 * super::Node::WORDS);
    for (label, kind) in super::Node::LABELS.into_iter().enumerate() {
        assert_eq!(super::structure_label(kind), label as u32);
    }
}

#[test]
fn snapshots_forget_spellings_that_edits_left_behind() {
    let mut snapshot = super::SyntaxSnapshot::new("\\label{a}".into());
    let generation = snapshot.names().generation();
    for i in 0..1500 {
        snapshot.reparse(format!("\\label{{label{i}}} \\ref{{label{i}}}").into());
        assert_eq!(snapshot.symbols[1].target, Some(0));
    }
    assert_ne!(snapshot.names().generation(), generation);
    assert!(snapshot.names().iter().len() < 1100);
}

#[test]
fn edits_keep_trees_with_operands_verbatim_text_and_errors() {
    let source = "\\let\\old@name=\\new \\font\\x=cmr10 at 5pt [0,1) one \\verb|{$| two\n\
        \\begin{verbatim}{\\end{verbatim} three } four \\csname a\\endcsname five \
        \\ref{a} \\let\\y=b six \\begin{q} seven [w] eight";
    let mut snapshot = super::SyntaxSnapshot::new(source.into());
    for word in ["two", "three", "four", "five", "six", "seven", "eight"] {
        for replacement in ["x", "longer", "é", word] {
            let text = source.replace(word, replacement);
            let before = snapshot.nodes.len();
            check_snapshot(&mut snapshot, &text);
            assert_eq!(snapshot.nodes.len(), before);
            assert!(
                snapshot.reparse(source.into()).is_some(),
                "{word} {replacement}"
            );
        }
    }
    // These can change what an earlier command reads.
    for (from, to) in [
        ("=b", "=b@c"),
        ("@name", "@names"),
        ("\\verb|", "\\verb a|"),
        ("cmr10", "cmr12"),
        ("\\y=", "\\y ="),
        ("{$|", "{|"),
        (" six", "six"),
    ] {
        check_snapshot(&mut snapshot, &source.replace(from, to));
        check_snapshot(&mut snapshot, source);
    }
}
