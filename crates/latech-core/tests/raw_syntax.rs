use latech_core::{NodeKind, Severity, SymbolKind, TokenKind, parse};

fn error_codes(source: &str) -> Vec<String> {
    let tree = parse(source);
    let mut codes: Vec<String> = tree
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.severity == Severity::Error)
        .map(|diagnostic| diagnostic.code.to_owned())
        .collect();
    codes.sort();
    codes
}

fn assert_clean(source: &str) {
    let tree = parse(source);
    let errors: Vec<_> = tree
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.severity == Severity::Error)
        .map(|diagnostic| (diagnostic.code, diagnostic.message.as_str()))
        .collect();
    assert!(
        errors.is_empty(),
        "unexpected errors in {source:?}: {errors:?}"
    );
    assert_lossless(source);
}

fn assert_lossless(source: &str) {
    let tree = parse(source);
    let mut offset = 0usize;
    for token in &tree.tokens {
        assert_eq!(token.span.start, offset, "gap or overlap in {source:?}");
        assert!(token.span.end >= token.span.start);
        offset = token.span.end;
    }
    assert_eq!(offset, source.len(), "tokens do not cover {source:?}");
    for (id, node) in tree.nodes.iter().enumerate() {
        assert!(
            node.span().start <= node.span().end && node.span().end <= source.len(),
            "invalid node span in {source:?}: {node:?}"
        );
        assert!(
            node.token_range().start <= node.token_range().end
                && node.token_range().end <= tree.tokens.len(),
            "invalid token range in {source:?}: {node:?}"
        );
        for child in tree.children(id) {
            let child_node = &tree.nodes[child];
            assert_eq!(child_node.parent(), Some(id));
            assert!(
                node.span().start <= child_node.span().start
                    && child_node.span().end <= node.span().end,
                "child span escapes parent in {source:?}: {node:?} / {child_node:?}"
            );
            assert!(
                node.token_range().start <= child_node.token_range().start
                    && child_node.token_range().end <= node.token_range().end,
                "child token range escapes parent in {source:?}: {node:?} / {child_node:?}"
            );
        }
    }
}

#[test]
fn let_character_operands_and_macro_body_braces_stay_balanced() {
    assert_clean("\\let\\x=}\n");
    assert_clean(
        "\\let\\bgroup={\n\\def\\opener{\\bgroup}\\showtokens\\opener\\foo}\n\\showtokens\\bgroup\\foo}\n",
    );
    assert_clean("\\def\\glet{\\global\\let}\n");
    assert_clean("\\def\\nextlet{\\afterassignment\\let\\next= }\n");
    assert_clean("\\let[=\\[\n");
}

#[test]
fn read_and_unexpanded_prefixes_shield_structural_tokens() {
    assert_clean("\\show$\n");
    assert_clean("\\string\\end{x}\n");
    assert_clean("\\noexpand\\begin{x}\n");
    assert_clean("\\string\\verb\n");
    assert_clean("\\noexpand\\verb\n");
    assert_clean("\\detokenize{$}\n");
    assert_clean("\\show{\\show}\\show$\\show#\\show^\\show_\\show&\n");
    assert_clean("\\def\\verb{\\relax\nx}\n");
    assert_clean("\\showtokens\\bgroup\\foo}\n");
    assert_clean("\\expandafter\\showtokens\\expandafter{\\foo}\n");
}

#[test]
fn macro_parameter_text_and_following_brackets_are_delimiters() {
    assert_clean("\\def\\foo#1\\end{bar}\n");
    assert_clean("\\def\\foo#1$#2{x}\n");
    assert_clean("\\def\\foo#1] ${%\n}\n");
    assert_clean("\\owneroftoc[\\def\\reserved@a]{#3}\\relax\n");
    assert_clean(
        "\\KOMAoptionOf[\\expandafter\\edef\\expandafter\\@tempa\\@firstofone]%\n{foo}{bar}\n",
    );
}

#[test]
fn optional_brackets_are_not_opened_for_operands_or_literal_text() {
    assert_clean("\\ifx\\next[ a\\fi\n");
    assert_clean("\\expandafter\\ifx\\csname[ \\endcsname\\relax\\fi\n");
    assert_clean("\\relax[ x\n");
    assert_clean("\\foo{\\rotatebox[}\n");
    assert_clean("{\\ttfamily[}\\meta{#1}{\\ttfamily]}\n");
}

#[test]
fn verbatim_regions_are_detected_outside_templates_and_common_names() {
    assert_clean(
        "\\newcommand\\foo{\\begin{verbatim}}\n\\begin{VerbatimOut}{x}\n{ $ not tex\n\\end{VerbatimOut}\n",
    );
    assert_clean("\\begin{defineJS}{x}\nif (a) { $ }\n\\end{defineJS}\n");
    assert_clean("\\begin{macrocode}\n{ $ \\end{macrocode}\n");
    assert_clean("\\begin{SaveVerbatim}{foo}\n{ $\n\\end{SaveVerbatim}\n");
    assert_clean(
        "\\DefineVerbatimEnvironment{myverbatim}{Verbatim}{}{}\n\\begin{myverbatim}\n{ $ }\n\\end{myverbatim}\n",
    );
}

#[test]
fn declaration_templates_and_token_strings_are_not_live_structure() {
    assert_clean("\\DeclareRobustCommand{\\[}{x}\n\\DeclareRobustCommand{\\]}{y}\n");
    assert_clean("\\newcolumntype{C}{>{$}c<{$}}\n");
    assert_clean("\\str_if_eq_p:nn {#1} { \\) }\n");
    assert_clean("\\regex_const:Nn \\c__pattern { \\]\\] }\n");
    assert_clean("\\regex_replace_once:nnN{\\s*\\)$}{}\\l_tmpa_tl\n");
    assert_clean(
        "\\BeforeBeginEnvironment{asy}{\\begin{lateximage}}\n\\AfterEndEnvironment{asy}{\\end{lateximage}}\n",
    );
    assert_clean("\\newenvironment<>{foo}[1][]{\\begin{bar}}{\\end{bar}}\n");
    assert_clean("\\defbeamertemplate*{block begin}{x}{\\begin{env}}\n");
    assert_clean("\\pgfkeys{a/.initial={\\begin{tabular}},b/.initial={\\end{tabular}}}\n");
    assert_clean("\\tl_set:Nn \\l_tmpa_tl { \\begin{scope} }\n");
}

#[test]
fn parameterized_environment_names_do_not_open_literal_environments() {
    assert_clean("\\foo{\\begin{#1}}\n");
    assert_clean("\\foo{\\end{#2}}\n");
}

#[test]
fn environment_end_inside_argument_does_not_close_through_groups() {
    assert_clean(
        "\\begin{document}\\ifthenelse{\\equal{a}{b}}{x}{\\end{document}}\\end{document}\n",
    );
}

#[test]
fn structural_scanning_stops_after_endinput_and_enddocument() {
    assert_clean("\\endinput $\n");
    assert_clean("\\documentclass{article}\n\\begin{document}\nx\n\\end{document}\n$\n");
}

#[test]
fn real_structural_errors_are_preserved() {
    assert_eq!(
        error_codes(
            "\\documentclass{article}\n\\begin{document}\nAn unmatched {group.\n\\end{document}\n"
        ),
        ["L0002"]
    );
    assert_eq!(error_codes("{\n"), ["L0002"]);
    assert_eq!(error_codes("}\n"), ["L0001"]);
    assert_eq!(error_codes("\\begin{x}\n"), ["L0006"]);
    assert_eq!(error_codes("\\end{x}\n"), ["L0004"]);
    assert_eq!(error_codes("$x\n"), ["L0008"]);
    assert_eq!(error_codes("\\)\n"), ["L0007"]);
    assert_eq!(error_codes("\\verb|unclosed\n"), ["L0013"]);
}

#[test]
fn repository_diagnostic_fixtures_remain_structurally_clean() {
    let meanings = include_str!("../../../conformance/fixtures/diagnostics/meanings.tex");
    assert_clean(meanings);
    let tokens = include_str!("../../../conformance/fixtures/diagnostics/tokens.tex");
    assert_clean(tokens);
    let broken = include_str!("../../../examples/broken.tex");
    assert_eq!(error_codes(broken), ["L0002"]);
}

#[test]
fn verbatim_tokens_still_round_trip_special_characters() {
    let source = "\\verb|{\\$|\\begin{VerbatimOut}{x}\n{ $ not tex\n\\end{VerbatimOut}\n";
    let tree = parse(source);
    assert!(
        tree.tokens
            .iter()
            .any(|token| token.kind == TokenKind::Text && token.span.end > token.span.start)
    );
    assert_clean(source);
}

#[test]
fn brace_scoped_template_fragments_recover_as_source_text() {
    for source in [
        "\\pretitle{\\begin{center}\\LARGE}\\posttitle{\\par\\end{center}}\n",
        "\\markdownSetup{rendererPrototypes={ulBeginTight={\\begin{itemize}},ulEndTight={\\end{itemize}}}}\n",
        "\\xpatchcmd{\\register}{\\centering}{\\begin{center}\\begin{lateximage}}{}{}\n",
        "\\IEEEeqnarraydefcol{l}{$\\IEEEeqnara@mathstyle}{$\\hfil}\n",
        "\\ConteqDefineLayout{plain}{\\begin{align*}}{#1}{\\end{align*}}\n",
        "\\Hy@Match\\foo{}{^[a-z]+$}{}{}\n",
        "\\tcbuselayout{before upper={\\begin{tabular*}{\\linewidth}{c}}}{after upper*={\\end{tabular*}}}\n",
    ] {
        assert_clean(source);
    }
}

#[test]
fn balanced_structure_inside_arguments_and_real_mismatches_remain_live() {
    let source = "\\foo{\\begin{a}x\\end{a}}\\bar{$x$}\n";
    let tree = parse(source);
    assert!(tree.diagnostics.is_empty());
    assert_lossless(source);
    assert!(
        tree.nodes
            .iter()
            .any(|node| matches!(tree.environment(node), Some("a")))
    );
    assert!(
        tree.nodes
            .iter()
            .any(|node| node.kind() == NodeKind::InlineMath)
    );
    assert_eq!(error_codes("\\foo{\\begin{a}\\end{b}}\n"), ["L0014"]);
    assert_eq!(error_codes("\\foo{\\begin{a}\n"), ["L0002", "L0006"]);
    assert_eq!(error_codes("\\foo{$x\n"), ["L0002", "L0008"]);
    assert_eq!(error_codes("\\(x\\]\n"), ["L0009"]);
}

#[test]
fn literal_suffix_command_names_keep_distinct_declaration_symbols() {
    let source = "\\newcommand\\alpha@foo{x}\n\\newcommand\\alpha@bar{y}\n\\newcommand\\@one{z}\n\\newcommand*\\alpha_baz[1]{#1}\n\\newcommand\\@_both{q}\n";
    let tree = parse(source);
    assert!(tree.diagnostics.is_empty(), "{:?}", tree.diagnostics);
    let definitions: Vec<_> = tree
        .symbols
        .iter()
        .filter(|symbol| symbol.kind == SymbolKind::MacroDefinition)
        .map(|symbol| &source[symbol.span.start..symbol.span.end])
        .collect();
    assert_eq!(
        definitions,
        [
            "\\alpha@foo",
            "\\alpha@bar",
            "\\@one",
            "\\alpha_baz",
            "\\@_both"
        ]
    );
    assert_lossless(source);
}

#[test]
fn duplicate_full_literal_command_names_still_warn() {
    for source in [
        "\\newcommand\\alpha@one{a}\n\\newcommand\\alpha@one{b}\n",
        "\\newcommand{\\alpha@one}{a}\n\\newcommand{\\alpha@one}{b}\n",
    ] {
        let tree = parse(source);
        let warnings: Vec<_> = tree
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == "L0012")
            .collect();
        assert_eq!(warnings.len(), 1, "{source:?}: {:?}", tree.diagnostics);
        assert_eq!(
            &source[warnings[0].span.start..warnings[0].span.end],
            "\\alpha@one"
        );
        assert_lossless(source);
    }
}

#[test]
fn literal_suffix_command_references_resolve_to_full_definitions() {
    let source = "\\newcommand{\\alpha@foo}[1]{#1}\n\\newcommand\\@bar{y}\n\\def\\noted@key#1{#1}\n\\alpha@foo{x}\\@bar\\noted@key{z}\n";
    let tree = parse(source);
    assert!(tree.diagnostics.is_empty(), "{:?}", tree.diagnostics);
    let definitions: Vec<_> = tree
        .symbols
        .iter()
        .filter(|symbol| symbol.kind == SymbolKind::MacroDefinition)
        .map(|symbol| &source[symbol.span.start..symbol.span.end])
        .collect();
    assert_eq!(definitions, ["\\alpha@foo", "\\@bar", "\\noted@key"]);
    let references: Vec<_> = tree
        .symbols
        .iter()
        .filter(|symbol| symbol.kind == SymbolKind::MacroReference)
        .filter_map(|symbol| {
            let name = &source[symbol.span.start..symbol.span.end];
            matches!(name, "\\alpha@foo" | "\\@bar" | "\\noted@key")
                .then_some((name, symbol.target.is_some()))
        })
        .collect();
    assert_eq!(
        references,
        [
            ("\\alpha@foo", true),
            ("\\@bar", true),
            ("\\noted@key", true)
        ]
    );
    assert_lossless(source);
}

#[test]
fn expansion_helper_declaration_targets_are_not_literal_definitions() {
    for source in [
        "\\exp_after:wN \\newcommand \\cs:w stexcss#1\\cs_end:[1][]{x}\n",
        "\\NewDocumentCommand \\exp_not:c {#2} {m} {x}\n",
        "\\exp_after:wN \\NewDocumentCommand \\exp_after:wN\n {\\cs:w #1m\\cs_end:}{}{x}\n",
        "\\def\\exp_not:c{x}\n",
        "\\gdef\\exp_after:wN{y}\n",
        "\\exp_after:wN \\newcommand \\cs:w foo\\cs_end:{} \\exp_after:wN \\newcommand \\cs:w bar\\cs_end:{}\n",
    ] {
        let tree = parse(source);
        assert!(
            tree.symbols
                .iter()
                .all(|symbol| symbol.kind != SymbolKind::MacroDefinition),
            "{source:?}: {:?}",
            tree.symbols
        );
        assert!(
            tree.diagnostics
                .iter()
                .all(|diagnostic| diagnostic.code != "L0012"),
            "{source:?}: {:?}",
            tree.diagnostics
        );
        assert_lossless(source);
    }

    let source = "\\newcommand\\literal{x}\n";
    let tree = parse(source);
    let definitions: Vec<_> = tree
        .symbols
        .iter()
        .filter(|symbol| symbol.kind == SymbolKind::MacroDefinition)
        .map(|symbol| &source[symbol.span.start..symbol.span.end])
        .collect();
    assert_eq!(definitions, ["\\literal"]);
    assert_lossless(source);
}

#[test]
fn constructed_declaration_targets_do_not_create_truncated_symbols() {
    for source in [
        "\\expandafter\\newcommand\\expandafter*\\csname foo\\endcsname{x}\n",
        "\\newcommand\\expandafter\\noexpand\\csname text\\endcsname{x}\n",
        "\\expandafter\\newcommand\\csname foo\\endcsname{x}\n",
        "\\@xp\\newcommand\\@xp*\\csname foo\\endcsname{x}\n",
        "\\newcommand\\csname foo\\endcsname{x}\n",
    ] {
        let tree = parse(source);
        assert!(
            tree.symbols
                .iter()
                .all(|symbol| symbol.kind != SymbolKind::MacroDefinition),
            "{source:?}: {:?}",
            tree.symbols
        );
        assert!(
            tree.diagnostics
                .iter()
                .all(|diagnostic| diagnostic.code != "L0012"),
            "{source:?}: {:?}",
            tree.diagnostics
        );
        assert_lossless(source);
    }
}

fn duplicate_command_names(source: &str) -> Vec<String> {
    let tree = parse(source);
    let mut names: Vec<_> = tree
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == "L0012")
        .map(|diagnostic| source[diagnostic.span.start..diagnostic.span.end].to_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn conditional_branches_suppress_mutually_exclusive_duplicate_commands() {
    for source in [
        "\\ifdefined\\foo\n\\newcommand\\alpha@one{a}\n\\else\n\\newcommand\\alpha@one{b}\n\\fi\n",
        "\\ifcase\\count@\n\\newcommand\\alpha@two{c}\n\\or\n\\newcommand\\alpha@two{d}\n\\else\n\\newcommand\\alpha@two{e}\n\\fi\n",
        "\\newif\\ifmyflag\n\\ifmyflag\n\\newcommand\\alpha@three{f}\n\\else\n\\newcommand\\alpha@three{g}\n\\fi\n",
        "\\iftrue\n\\ifdim\\count@>0pt\n\\newcommand\\alpha@four{h}\n\\else\n\\newcommand\\alpha@four{i}\n\\fi\n\\else\n\\newcommand\\alpha@four{j}\n\\fi\n",
        "\\ifdefined\\a\n\\ifdefined\\b\n\\newcommand\\alpha@nested{x}\n\\else\n\\newcommand\\alpha@nested{y}\n\\fi\n\\fi\n",
        "\\define@boolkey{example.sty}[gls]{acronym}[true]{}\n\\ifglsacronym\n\\newcommand\\alpha@bool{a}\n\\else\n\\newcommand\\alpha@bool{b}\n\\fi\n",
        "\\SetupKeyvalOptions{family=demo, prefix=demo@}\n\\DeclareBoolOption[false]{enabled}\n\\ifdemo@enabled\n\\newcommand\\alpha@kv{a}\n\\else\n\\newcommand\\alpha@kv{b}\n\\fi\n",
        "\\csname iftrue\\endcsname\n\\newcommand\\alpha@cs{a}\n\\else\n\\newcommand\\alpha@cs{b}\n\\fi\n",
        "\\expandafter\\ifx\\csname foo\\endcsname\\relax\n\\newcommand\\alpha@ex{a}\n\\else\n\\newcommand\\alpha@ex{b}\n\\fi\n",
        "\\ifcustomflag\n\\newcommand\\alpha@fallback{a}\n\\else\n\\newcommand\\alpha@fallback{b}\n\\fi\n",
    ] {
        let tree = parse(source);
        assert!(
            tree.diagnostics.iter().all(|d| d.code != "L0012"),
            "{source:?}: {:?}",
            tree.diagnostics
        );
        assert_lossless(source);
    }
}

#[test]
fn duplicate_commands_in_same_or_unrelated_branches_still_warn() {
    for (source, expected) in [
        (
            "\\ifdefined\\foo\n\\newcommand\\dup{a}\n\\newcommand\\dup{b}\n\\fi\n",
            1,
        ),
        (
            "\\ifdefined\\foo\n\\newcommand\\seq{a}\n\\fi\n\\ifdefined\\bar\n\\newcommand\\seq{b}\n\\fi\n",
            1,
        ),
        (
            "\\newcommand\\mix{a}\n\\ifdefined\\foo\n\\newcommand\\mix{b}\n\\else\n\\newcommand\\mix{c}\n\\fi\n",
            2,
        ),
        (
            "\\ifdefined\\a\n\\newcommand\\bad{a}\n\\else\n\\newcommand\\bad{b}\n\\fi\n\\fi\n",
            1,
        ),
    ] {
        assert_eq!(
            duplicate_command_names(source).len(),
            expected,
            "{source:?}: {:?}",
            parse(source).diagnostics
        );
        assert_lossless(source);
    }
}

#[test]
fn with_suffix_variants_are_distinct_new_commands() {
    for source in [
        "\\newcommand\\alpha{a}\n\\WithSuffix\\newcommand\\alpha*{b}\n\\WithSuffix\\newcommand\\alpha+{c}\n\\WithSuffix\\newcommand\\alpha!{d}\n",
        "\\WithSuffix\\newcommand{\\alpha}*{a}\n\\WithSuffix\\newcommand{\\alpha}+{b}\n",
        "\\WithSuffix\n\\newcommand\\alpha*{a}\n",
    ] {
        let tree = parse(source);
        assert!(
            tree.diagnostics.iter().all(|d| d.code != "L0012"),
            "{source:?}: {:?}",
            tree.diagnostics
        );
        assert_lossless(source);
    }
}

#[test]
fn duplicate_with_suffix_variants_and_plain_definitions_still_warn() {
    let source = "\\newcommand\\alpha{a}\n\\WithSuffix\\newcommand\\alpha*{b}\n\\WithSuffix\\newcommand\\alpha*{c}\n";
    let tree = parse(source);
    let warnings: Vec<_> = tree
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == "L0012")
        .collect();
    assert_eq!(warnings.len(), 1, "{:?}", tree.diagnostics);
    assert_eq!(
        &source[warnings[0].span.start..warnings[0].span.end],
        "\\alpha"
    );
    assert!(
        warnings[0].message.contains("\\alpha*"),
        "{:?}",
        warnings[0]
    );
    assert_lossless(source);

    for source in [
        "\\newcommand\\beta{a}\n\\newcommand\\beta{b}\n",
        "\\newcommand\\beta{a}\n\\WithSuffix\\newcommand\\beta{b}\n",
    ] {
        let tree = parse(source);
        let count = tree
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == "L0012")
            .count();
        assert_eq!(count, 1, "{source:?}: {:?}", tree.diagnostics);
        assert_lossless(source);
    }
}

#[test]
fn recovered_raw_conditional_constructs_suppress_exclusive_branches() {
    for source in [
        "\\loop\n\\ifnum\\count@<2\n\\newcommand\\alpha@loop{a}\n\\repeat\n\\ifdefined\\flag\n\\newcommand\\alpha@after{a}\n\\else\n\\newcommand\\alpha@after{b}\n\\fi\n",
        "\\expandafter\\ifx\\csname foo bar\\endcsname\\iftrue\n\\newcommand\\alpha@cs{a}\n\\else\n\\newcommand\\alpha@cs{b}\n\\fi\n",
        "\\newif{\\ifalphaflag}\n\\ifalphaflag\n\\newcommand\\alpha@newif{a}\n\\else\n\\newcommand\\alpha@newif{b}\n\\fi\n",
        "\\tud@newif\\if@alpha@flag\n\\if@alpha@flag\n\\newcommand\\alpha@wrapper{a}\n\\else\n\\newcommand\\alpha@wrapper{b}\n\\fi\n",
        "\\@ifdefinable\\ifalphaflag{\\newif\\ifalphaflag}\n\\ifalphaflag\n\\newcommand\\alpha@definable{a}\n\\else\n\\newcommand\\alpha@definable{b}\n\\fi\n",
        "\\@boole@def\\@ifvoid#1{\\ifvoid#1}\n\\ifdefined\\flag\n\\newcommand\\alpha@template{a}\n\\else\n\\newcommand\\alpha@template{b}\n\\fi\n",
        "\\ifundef{\\if@chapter}{\\newif\\if@chapter}{}\n\\if@chapter\n\\newcommand\\alpha@undef{a}\n\\else\n\\newcommand\\alpha@undef{b}\n\\fi\n",
        "\\ifthenelse{\\equal{a}{b}\\or\\equal{c}{d}}{}{}\n\\ifdefined\\flag\n\\newcommand\\alpha@then{a}\n\\else\n\\newcommand\\alpha@then{b}\n\\fi\n",
    ] {
        let tree = parse(source);
        assert!(
            tree.diagnostics.iter().all(|d| d.code != "L0012"),
            "{source:?}: {:?}",
            tree.diagnostics
        );
        assert_lossless(source);
    }
}

#[test]
fn endinput_terminated_conditional_branches_are_exclusive() {
    for source in [
        "\\ifdefined\\flag\n\\newcommand\\alpha@one{a}\n\\expandafter\\endinput\\fi\n\\newcommand\\alpha@one{b}\n",
        "\\ifdefined\\flag\n\\newcommand\\alpha@two{a}\n\\expandafter\\expandafter\\expandafter\\endinput\\fi\n\\newcommand\\alpha@two{b}\n",
        "\\ifdefined\\flag\n\\else\n\\newcommand\\alpha@three{a}\n\\relax\\expandafter\\endinput\\fi\n\\newcommand\\alpha@three{b}\n",
        "\\ifdefined\\a\n\\newcommand\\alpha@four{a}\n\\expandafter\\endinput\\fi\n\\ifdefined\\b\n\\newcommand\\alpha@four{b}\n\\expandafter\\endinput\\fi\n\\newcommand\\alpha@four{c}\n",
    ] {
        let tree = parse(source);
        assert!(
            tree.diagnostics.iter().all(|d| d.code != "L0012"),
            "{source:?}: {:?}",
            tree.diagnostics
        );
        assert_lossless(source);
    }
}

#[test]
fn endinput_conditionals_keep_real_duplicate_commands() {
    for (source, expected) in [
        (
            "\\ifdefined\\flag\n\\newcommand\\alpha@one{a}\n\\expandafter\\endinput\\fi\n\\newcommand\\alpha@one{b}\n\\newcommand\\alpha@one{c}\n",
            1,
        ),
        (
            "\\newcommand\\alpha@two{a}\n\\ifdefined\\flag\n\\newcommand\\alpha@two{b}\n\\expandafter\\endinput\\fi\n",
            1,
        ),
        (
            "\\ifdefined\\flag\n\\newcommand\\alpha@three{a}\n\\else\n\\newcommand\\alpha@three{b}\n\\expandafter\\endinput\\fi\n\\newcommand\\alpha@three{c}\n",
            1,
        ),
        (
            "\\ifdefined\\flag\n\\newcommand\\alpha@four{a}\n\\endinput\n\\newcommand\\alpha@four{b}\n\\fi\n",
            1,
        ),
        (
            "\\ifdefined\\flag\n\\ifdefined\\inner\n\\newcommand\\alpha@five{a}\n\\endinput\n\\fi\n\\newcommand\\alpha@five{b}\n\\fi\n",
            1,
        ),
        (
            "\\ifdefined\\flag\n\\newcommand\\alpha@six{a}\n\\let\\saved\\endinput\n\\fi\n\\newcommand\\alpha@six{b}\n",
            1,
        ),
        (
            "\\ifdefined\\flag\n\\newcommand\\alpha@seven{a}\n\\string\\endinput\n\\fi\n\\newcommand\\alpha@seven{b}\n",
            1,
        ),
        (
            "\\ifdefined\\flag\n\\newcommand\\alpha@eight{a}\n{\\endinput}\n\\fi\n\\newcommand\\alpha@eight{b}\n",
            1,
        ),
        (
            "\\ifdefined\\flag\n\\newcommand\\alpha@nine{a}\n\\endinput\n\\else\n\\newcommand\\alpha@nine{b}\n\\endinput\n\\fi\n\\newcommand\\alpha@nine{c}\n",
            1,
        ),
    ] {
        assert_eq!(
            duplicate_command_names(source).len(),
            expected,
            "{source:?}: {:?}",
            parse(source).diagnostics
        );
        assert_lossless(source);
    }
}

#[test]
fn include_in_release_blocks_suppress_same_module_duplicate_commands() {
    for source in [
        "\\IncludeInRelease{2025/06/01}{\\dup}{new}%\n\\newcommand{\\dup}{a}\n\\EndIncludeInRelease\n\\IncludeInRelease{0000/00/00}{\\dup}{old}%\n\\newcommand{\\dup}{b}\n\\EndIncludeInRelease\n",
        "\\IncludeInRelease{2024/11/01}%\n                 {\\MakeLinkTarget}{Record}%\n\\NewDocumentCommand\\dup{}{a}\n\\EndIncludeInRelease\n\\IncludeInRelease{2022/06/01}%\n                 {\\MakeLinkTarget}{Record}%\n\\NewDocumentCommand\\dup{}{b}\n\\EndIncludeInRelease\n",
        "\\IncludeInRelease{2021/11/15}{ltmeta}{new}\n\\newcommand\\alpha{a}\n\\EndIncludeInRelease\n\\IncludeInRelease{0000/00/00}{ltmeta}{old}\n\\newcommand\\alpha{b}\n\\EndIncludeInRelease\n",
    ] {
        let tree = parse(source);
        assert!(
            tree.diagnostics.iter().all(|d| d.code != "L0012"),
            "{source:?}: {:?}",
            tree.diagnostics
        );
        assert_lossless(source);
    }
}

#[test]
fn include_in_release_blocks_keep_unrelated_and_repeated_duplicates() {
    for (source, expected) in [
        (
            "\\IncludeInRelease{2025/06/01}{alpha}{new}\n\\newcommand\\dup{a}\n\\EndIncludeInRelease\n\\IncludeInRelease{2024/01/01}{beta}{old}\n\\newcommand\\dup{b}\n\\EndIncludeInRelease\n",
            1,
        ),
        (
            "\\IncludeInRelease{2025/06/01}{alpha}{new}\n\\newcommand\\dup{a}\n\\newcommand\\dup{b}\n\\EndIncludeInRelease\n",
            1,
        ),
        (
            "\\IncludeInRelease{2025/06/01}{\\foo#1}{new}\n\\newcommand\\dup{a}\n\\EndIncludeInRelease\n\\IncludeInRelease{2024/01/01}{\\foo#1}{old}\n\\newcommand\\dup{b}\n\\EndIncludeInRelease\n",
            1,
        ),
        (
            "\\newcommand\\dup{pre}\n\\IncludeInRelease{2025/06/01}{\\dup}{new}\n\\newcommand\\dup{a}\n\\EndIncludeInRelease\n",
            1,
        ),
    ] {
        assert_eq!(
            duplicate_command_names(source).len(),
            expected,
            "{source:?}: {:?}",
            parse(source).diagnostics
        );
        assert_lossless(source);
    }
}

#[test]
fn sequential_value_conditionals_suppress_distinct_true_branches() {
    for source in [
        "\\ifnum\\UL@ptsize=10\\relax\n\\newcommand*{\\UL@fonttitle}{a}\n\\fi\n\\ifnum\\UL@ptsize=11\\relax\n\\newcommand*{\\UL@fonttitle}{b}\n\\fi\n\\ifnum\\UL@ptsize=12\\relax\n\\newcommand*{\\UL@fonttitle}{c}\n\\fi\n",
        "\\newcommand{\\ahl}{ahl}\n\\newcommand{\\algad}{algad}\n\\AtBeginDocument{\n\\ifx\\lsSeries\\ahl\n\\newcommand{\\lsSeriesTitle}{A}\n\\fi\n\\ifx\\lsSeries\\algad\n\\newcommand{\\lsSeriesTitle}{B}\n\\fi\n}\n",
        "\\AtBeginDocument{\n\\def\\@test{french}%\n\\ifx\\languagename\\@test\n\\newcommand{\\slidename}{transparent}%\n\\fi\n\\def\\@test{english}%\n\\ifx\\languagename\\@test\n\\newcommand{\\slidename}{slide}%\n\\fi\n}\n",
        "\\ifnum\\count@=-1\\relax\\newcommand\\dup{a}\\fi\n\\ifnum\\count@=0\\relax\\newcommand\\dup{b}\\fi\n\\ifnum\\count@=010\\relax\\newcommand\\dup{c}\\fi\n",
    ] {
        let tree = parse(source);
        assert!(
            tree.diagnostics.iter().all(|d| d.code != "L0012"),
            "{source:?}: {:?}",
            tree.diagnostics
        );
        assert_lossless(source);
    }
}

#[test]
fn sequential_value_conditionals_keep_uncertain_or_repeated_definitions() {
    for (source, expected) in [
        (
            "\\ifnum\\count@=10\\relax\\newcommand\\dup{a}\\fi\n\\ifnum\\count@=010\\relax\\newcommand\\dup{b}\\fi\n",
            1,
        ),
        (
            "\\ifnum\\count@=10\\relax\\newcommand\\dup{a}\\else\\newcommand\\dup{b}\\fi\n\\ifnum\\count@=11\\relax\\newcommand\\dup{c}\\fi\n",
            1,
        ),
        (
            "\\newcommand{\\one}{same}\n\\newcommand{\\two}{same}\n\\ifx\\subject\\one\\newcommand\\dup{a}\\fi\n\\ifx\\subject\\two\\newcommand\\dup{b}\\fi\n",
            1,
        ),
        (
            "\\ifx\\subject\\one\\newcommand\\dup{a}\\fi\n\\ifx\\subject\\two\\newcommand\\dup{b}\\fi\n",
            1,
        ),
        (
            "\\def\\one{a}\n\\def\\two{\\relax}\n\\ifx\\subject\\one\\newcommand\\dup{a}\\fi\n\\ifx\\subject\\two\\newcommand\\dup{b}\\fi\n",
            1,
        ),
        (
            "\\newcommand{\\one}{a}\n\\newcommand{\\two}{b}\n\\ifx\\subject\\one\\newcommand\\dup{a}\\fi\n\\relax\n\\ifx\\subject\\two\\newcommand\\dup{b}\\fi\n",
            1,
        ),
        (
            "\\ifnum\\count@=10\\relax\\newcommand\\dup{a}\\fi\n\\def\\count@{20}\n\\ifnum\\count@=20\\relax\\newcommand\\dup{b}\\fi\n",
            1,
        ),
        (
            "\\ifnum\\count@=10\\relax\\def\\count@{11}\\newcommand\\dup{a}\\fi\n\\ifnum\\count@=11\\relax\\newcommand\\dup{b}\\fi\n",
            1,
        ),
        (
            "\\def\\probe{a}\\ifx\\subject\\probe\\newcommand\\dup{a}\\fi\n\\def\\probe{x\\relax}\n\\ifx\\subject\\probe\\newcommand\\dup{b}\\fi\n",
            1,
        ),
        (
            "\\ifnum\\count@<10\\relax\\newcommand\\dup{a}\\fi\n\\ifnum\\count@<11\\relax\\newcommand\\dup{b}\\fi\n",
            1,
        ),
        (
            "\\newcommand{\\one}{a}\n\\newcommand{\\two}{b}\n\\ifx\\subject\\one\\newcommand\\dup{a}\\fi\n\\ifx\\other\\two\\newcommand\\dup{b}\\fi\n",
            1,
        ),
    ] {
        assert_eq!(
            duplicate_command_names(source).len(),
            expected,
            "{source:?}: {:?}",
            parse(source).diagnostics
        );
        assert_lossless(source);
    }
}

#[test]
fn macro_body_conditional_branches_suppress_duplicate_commands() {
    for source in [
        "\\newenvironment{figures}[2][b]{\\ifdim#2pt>1pt\\newcommand{\\space}{a}\\else\\newcommand{\\space}[1]{#1}\\fi}{}\n",
        "\\newcommand{\\examperiod}[1]{\\ifnum\\the\\month>8 \\newcommand{\\examYear}{a}\\else\\newcommand{\\examYear}{b}\\fi}\n",
        "\\newif\\ifcustomflag\n\\newcommand{\\wrap}{\\ifcustomflag\\newcommand\\dup{a}\\else\\newcommand\\dup{b}\\fi}\n",
        "\\newcommand{\\wrap}{\\ifcase\\value{section}\\or\\newcommand\\dup{a}\\or\\newcommand\\dup{b}\\else\\newcommand\\dup{c}\\fi}\n",
    ] {
        let tree = parse(source);
        assert!(
            tree.diagnostics.iter().all(|d| d.code != "L0012"),
            "{source:?}: {:?}",
            tree.diagnostics
        );
        assert_lossless(source);
    }
}

#[test]
fn macro_body_conditionals_keep_uncertain_repeated_definitions() {
    for (source, expected) in [
        (
            "\\newcommand{\\wrap}{\\ifdefined\\flag\\newcommand\\dup{a}\\newcommand\\dup{b}\\else\\newcommand\\dup{c}\\fi}\n",
            1,
        ),
        (
            "\\newcommand{\\wrap}{\\ifdefined\\flag\\newcommand\\dup{a}\\else\\newcommand\\dup{b}}\n",
            1,
        ),
        (
            "\\newcommand{\\wrap}{\\ifdefined\\flag\\newcommand\\dup{a}\\fi\\ifdefined\\other\\newcommand\\dup{b}\\fi}\n",
            1,
        ),
        (
            "\\newcommand{\\wrap}{\\ifcustomflag\\newcommand\\dup{a}\\else\\newcommand\\dup{b}\\fi}\n",
            1,
        ),
        (
            "\\newcommand{\\wrap}{\\ifdefined\\flag\\newcommand\\dup{a}\\fi\\newcommand\\dup{b}}\n",
            1,
        ),
    ] {
        assert_eq!(
            duplicate_command_names(source).len(),
            expected,
            "{source:?}: {:?}",
            parse(source).diagnostics
        );
        assert_lossless(source);
    }
}

#[test]
fn unconditional_top_level_endinput_suppresses_later_duplicate_commands() {
    for source in [
        "\\newcommand\\dup{a}\n\\endinput\n\\newcommand\\dup{b}\n",
        "\\newcommand\\dup{a}\r\n\\endinput\r\n\\newcommand\\dup{b}\r\n",
        "\\newcommand\\dup{a}\n\\endinput\n\\newcommand\\dup{b}\n\\newcommand\\dup{c}\n",
        "\\newcommand\\dup{a}\n\\endinput % stop\n\\newcommand\\dup{b}\n",
    ] {
        let tree = parse(source);
        assert!(
            tree.diagnostics.iter().all(|d| d.code != "L0012"),
            "{source:?}: {:?}",
            tree.diagnostics
        );
        assert_lossless(source);
    }
}

#[test]
fn endinput_keeps_same_line_and_non_top_level_duplicate_commands() {
    for (source, expected) in [
        ("\\newcommand\\dup{a}\n\\endinput \\newcommand\\dup{b}\n", 1),
        (
            "\\newcommand\\dup{a}\n\\newcommand\\dup{b}\n\\endinput\n",
            1,
        ),
        (
            "\\newcommand\\wrap{\\endinput}\n\\newcommand\\dup{a}\n\\newcommand\\dup{b}\n",
            1,
        ),
        (
            "{\\endinput}\n\\newcommand\\dup{a}\n\\newcommand\\dup{b}\n",
            1,
        ),
        (
            "\\let\\saved\\endinput\n\\newcommand\\dup{a}\n\\newcommand\\dup{b}\n",
            1,
        ),
        (
            "\\string\\endinput\n\\newcommand\\dup{a}\n\\newcommand\\dup{b}\n",
            1,
        ),
        (
            "\\expandafter\\endinput\n\\newcommand\\dup{a}\n\\newcommand\\dup{b}\n",
            1,
        ),
    ] {
        assert_eq!(
            duplicate_command_names(source).len(),
            expected,
            "{source:?}: {:?}",
            parse(source).diagnostics
        );
        assert_lossless(source);
    }
}

#[test]
fn filecontents_environments_stay_opaque_verbatim_regions() {
    for source in [
        "\\begin{filecontents}[overwrite]{values.tex}\n{ $ \\end{other}\n\\end{filecontents}\n",
        "\\begin{filecontents*}{styles.css}\nbody { color: red; } $ \\end{foo}\n\\end{filecontents*}\n",
    ] {
        assert_clean(source);
        let tree = parse(source);
        assert!(
            tree.nodes
                .iter()
                .any(|node| node.kind() == NodeKind::Verbatim)
        );
        assert!(
            tree.nodes
                .iter()
                .all(|node| !matches!(node.kind(), NodeKind::InlineMath | NodeKind::DisplayMath))
        );
    }
}

#[test]
fn local_conditional_declarations_suppress_exclusive_branches() {
    for source in [
        "\\let\\ettl@ifdefined\\ifdefined\n\\ettl@ifdefined\\pdfmatch\n\\newcommand\\ifOneChar{a}\n\\else\n\\newcommand\\ifOneChar{b}\n\\fi\n",
        "\\def\\ifcaptionlabel{\\if@tempswa}\n\\ifcaptionlabel\n\\newcommand\\dup{a}\n\\else\n\\newcommand\\dup{b}\n\\fi\n",
        "\\newcommand*\\ifcaptionwidth{\\ifdim\\captionwidth>\\z@}\n\\ifcaptionwidth\n\\newcommand\\dup{a}\n\\else\n\\newcommand\\dup{b}\n\\fi\n",
        "\\newif\\ifrecthy@versiongreater\n\\cs_new_protected:Npn \\ifRecthyVersionGreater #1 #2 {\n  \\ifnum #1 > #2\\relax\n    \\recthy@versiongreatertrue\n  \\else\n    \\recthy@versiongreaterfalse\n  \\fi\n  \\ifrecthy@versiongreater\n}\n\\ifRecthyVersionGreater{4}{0}\n\\newcommand\\dup{a}\n\\else\n\\newcommand\\dup{b}\n\\fi\n",
        "\\FamilyBoolKey{MUC}{headline}{MUC@headline}\n\\ifMUC@headline\n\\newcommand\\dup{a}\n\\else\n\\newcommand\\dup{b}\n\\fi\n",
    ] {
        let tree = parse(source);
        assert!(
            tree.diagnostics
                .iter()
                .all(|diagnostic| diagnostic.code != "L0012"),
            "{source:?}: {:?}",
            tree.diagnostics
        );
        assert_lossless(source);
    }

    let source = "\\newcommand{\\ifnotdefaultstatus}[3]{\\ifglsentryexists{#1}{#2}{#3}}\n\\newcommand\\dup{a}\n\\newcommand\\dup{b}\n";
    assert_eq!(duplicate_command_names(source), ["\\dup"]);
    assert_lossless(source);
}

#[test]
fn conditional_recovery_keeps_template_operands_out_of_branch_structure() {
    for source in [
        "\\lst@Key{wide}f[t]{\\lstKV@SetIf{#1}\\if@SX@wide}\n\\ifdefined\\flag\n\\newcommand\\dup{a}\n\\else\n\\newcommand\\dup{b}\n\\fi\n",
        "\\ifpdftex{}{%\n  \\ClassError{x}{y}{z}%\n}\n\\newif\\ifflag\n\\ifflag\n\\newcommand\\dup{a}\n\\else\n\\newcommand\\dup{b}\n\\fi\n",
        "\\newif\\ifflag\n\\ifflag\n\\newcommand\\dup{a}\n\\else\n\\newcommand\\dup{b}\n\\fi\n\\foo{\\iftensor@bold\\else x\\fi}\n\\ifoot[head]{body}\n",
        "\\ifdefined\\outer\n  \\ifdefined\\inner\n    \\newcommand\\dup{a}\n  \\else\n    \\newcommand\\dup{b}\n  \\csname fi\\endcsname\n  \\csname iffalse\\relax\\endcsname\n  \\fi\n\\fi\n",
    ] {
        let tree = parse(source);
        assert!(
            tree.diagnostics
                .iter()
                .all(|diagnostic| diagnostic.code != "L0012"),
            "{source:?}: {:?}",
            tree.diagnostics
        );
        assert_lossless(source);
    }

    let source = "\\lst@Key{wide}f[t]{\\lstKV@SetIf{#1}\\if@SX@wide}\n\\newcommand\\same{a}\n\\newcommand\\same{b}\n";
    assert_eq!(duplicate_command_names(source), ["\\same"]);
    assert_lossless(source);
}

#[test]
fn computed_definition_parameters_and_expl3_declarations_keep_symbols_visible() {
    for source in [
        "\\long\\csdef{helper}#1\\fi#2{\\fi#1}\n\\ifdefined\\flag\n\\newcommand\\dup{a}\n\\else\n\\newcommand\\dup{b}\n\\fi\n",
        "\\SetupKeyvalOptions{family=demo,prefix=demo@}\n\\DeclareBoolOption{flag}\n\\ifdemo@flag\n\\tl_new:N \\g_demo_formatted_tl\n\\NewDocumentCommand\\SetAuthors{m}{a}\n\\else\n\\NewDocumentCommand\\SetAuthors{m}{b}\n\\fi\n",
    ] {
        let tree = parse(source);
        assert!(
            tree.diagnostics
                .iter()
                .all(|diagnostic| diagnostic.code != "L0012"),
            "{source:?}: {:?}",
            tree.diagnostics
        );
        assert_lossless(source);
    }

    let source = "\\cs_new_eq:NN \\alias\\original\n\\newcommand\\same{a}\n\\newcommand\\same{b}\n";
    assert_eq!(duplicate_command_names(source), ["\\same"]);
    assert_lossless(source);
}
