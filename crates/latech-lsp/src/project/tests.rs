use super::*;

fn labels(items: &Value) -> Vec<&str> {
    items
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item.get("label").unwrap().as_str().unwrap())
        .collect()
}

#[test]
fn command_completion_at_token_end_respects_nested_scope() {
    let source = "\\def\\sampleRoot{}\n{\\def\\sampleInner{}\n😀 \\sample}\n😀 \\sample";
    let document = Document::new(source.into(), 1);
    let at = |line| {
        let offset = document.offset(Position::new(line, 10)).unwrap();
        super::super::completion(&document, offset, |_, _, _| {}).to_value()
    };
    let inside = at(2);
    assert_eq!(labels(&inside), [r"\sampleInner", r"\sampleRoot"]);
    assert_eq!(labels(&at(3)), [r"\sampleRoot"]);
    assert_eq!(
        inside
            .get_index(0)
            .unwrap()
            .get("textEdit")
            .unwrap()
            .get("range"),
        Some(&Range::new(Position::new(2, 3), Position::new(2, 10)).to_json())
    );
}

#[test]
fn citation_duplicates_and_prefixes_follow_the_active_case_rules() {
    let directory = std::env::current_dir().unwrap();
    let uri = output_uri(&directory.join("paper.tex"));
    let bib = output_uri(&directory.join("works.bib"));
    let text = "@book{Zed,}\n@book{alpha,}\n@book{ALPHA,}\n@book{Zed,}\n@book{alpha,}\n@book{Alps,}\n@book{Algae,}";
    let mut open = HashMap::from([(
        bib.clone(),
        Document::with_language(text.into(), 1, true, Arc::new(())),
    )]);
    let mut project = Project::default();
    for (resource, expected_duplicates, expected_labels) in [
        (
            r"\bibliography{works}",
            vec![(2, 1), (4, 1), (3, 0)],
            vec!["Algae", "Alps"],
        ),
        (
            r"\addbibresource{works.bib}",
            vec![(3, 0), (4, 1)],
            vec!["ALPHA"],
        ),
    ] {
        open.insert(
            uri.clone(),
            Document::new(format!("{resource}\n😀 \\cite{{AL}}"), 1),
        );
        project.refresh(&open);
        project.refresh_citations(&open);
        let issues = project.citation_diagnostics(&bib, &open[&bib]);
        let duplicates: Vec<_> = issues
            .iter()
            .map(|issue| {
                let first = &issue.related_information.as_ref().unwrap()[0].location;
                (issue.range.start.line, first.range.start.line)
            })
            .collect();
        assert_eq!(duplicates, expected_duplicates);
        let response = project
            .citation_completion(open.get(&uri), &uri, Position::new(1, 11))
            .unwrap()
            .to_value();
        assert_eq!(labels(response.get("items").unwrap()), expected_labels);
        assert_eq!(response.get("isIncomplete"), Some(&Value::Bool(false)));
    }
}

#[test]
fn valid_citations_do_not_consume_the_diagnostic_limit() {
    let directory = std::env::current_dir().unwrap();
    let uri = output_uri(&directory.join("paper.tex"));
    let bib = output_uri(&directory.join("works.bib"));
    let source = format!(
        "\\bibliography{{works}}\n{}😀 \\cite{{Valid,valid,missing}}",
        "\\cite{Valid}\n".repeat(150)
    );
    let open = HashMap::from([
        (uri.clone(), Document::new(source, 1)),
        (
            bib,
            Document::with_language("@book{Valid,}".into(), 1, true, Arc::new(())),
        ),
    ]);
    let mut project = Project::default();
    project.refresh(&open);
    project.refresh_citations(&open);
    let issues = project.citation_diagnostics(&uri, &open[&uri]);
    assert_eq!(issues.len(), 2);
    assert_eq!(
        issues[0].range,
        Range::new(Position::new(151, 15), Position::new(151, 20))
    );
    assert_eq!(
        issues[1].range,
        Range::new(Position::new(151, 21), Position::new(151, 28))
    );
}

#[test]
fn citation_diagnostics_follow_database_case_rules_and_inline_conflicts() {
    let directory = std::env::current_dir().unwrap();
    let uri = output_uri(&directory.join("paper.tex"));
    let bib = output_uri(&directory.join("works.bib"));
    let mut project = Project::default();
    let mut open = HashMap::from([(
        bib,
        Document::with_language(
            "@book{Key,}\n@book{KEY,}\n@book{Other,}".into(),
            1,
            true,
            Arc::new(()),
        ),
    )]);
    let ambiguous = ("BIB003", DiagnosticSeverity::WARNING, 9, 12, 2);
    let case = ("BIB004", DiagnosticSeverity::INFORMATION, 13, 18, 0);
    let other = ("BIB002", DiagnosticSeverity::WARNING, 13, 18, 0);
    let missing = ("BIB002", DiagnosticSeverity::WARNING, 19, 26, 0);
    for (resource, extra, expected) in [
        (r"\bibliography{works}", "", vec![ambiguous, case, missing]),
        (
            r"\bibliography{works}",
            r"\input{missing-include}",
            vec![ambiguous, case],
        ),
        (r"\addbibresource{works.bib}", "", vec![other, missing]),
        (
            r"\addbibresource{works.bib}",
            r"\begin{thebibliography}{1}\bibitem{Key} Entry\end{thebibliography}",
            vec![ambiguous, other, missing],
        ),
    ] {
        let text = format!("{resource}\n😀 \\cite{{Key,other,missing}}\n{extra}");
        open.insert(uri.clone(), Document::new(text, 1));
        project.refresh(&open);
        project.refresh_citations(&open);
        let issues = project.citation_diagnostics(&uri, &open[&uri]);
        assert_eq!(issues.len(), expected.len());
        for (issue, (code, severity, start, end, related)) in issues.iter().zip(expected) {
            assert_eq!(issue.code, Some(NumberOrString::String(code.into())));
            assert_eq!(issue.severity, Some(severity));
            assert_eq!(
                issue.range,
                Range::new(Position::new(1, start), Position::new(1, end))
            );
            assert_eq!(
                issue
                    .related_information
                    .as_deref()
                    .unwrap_or_default()
                    .len(),
                related
            );
        }
    }
}

#[test]
fn edited_projects_publish_the_same_diagnostics_as_fresh_projects() {
    let directory = std::env::current_dir().unwrap();
    let uri = |name: &str| output_uri(&directory.join(name));
    let (main, part, bib) = (uri("paper.tex"), uri("open-part.tex"), uri("works.bib"));
    let keys = r"\cite{one} 😀\cite{Two} \cite{three}\cite{none}";
    let mut open = HashMap::from([
        (
            main.clone(),
            Document::new(
                format!(
                    "\\input{{open-part}}\n\\ref{{far}}\\ref{{lost}}\n{keys}\n\\bibliography{{works}}"
                ),
                1,
            ),
        ),
        (
            part.clone(),
            Document::new("\\label{far}\\newcommand{\\foo}{x}\n".into(), 1),
        ),
        (
            bib.clone(),
            Document::with_language("@book{one,}\n@book{two,}".into(), 1, true, Arc::new(())),
        ),
    ]);
    let mut project = Project::default();
    let mut version = 1;
    let mut check = |changed: &str, text: String| {
        version += 1;
        let change = TextDocumentContentChangeEvent {
            range: None,
            range_length: None,
            text,
        };
        let document = open.get_mut(changed).unwrap();
        assert!(apply_changes(document, version, &[change], 1 << 20));
        let mut fresh = Project::default();
        let mut counts = Vec::new();
        for current in [&mut project, &mut fresh] {
            current.refresh(&open);
            current.refresh_citations(&open);
        }
        for uri in [&main, &part] {
            let found = raw_diagnostics(&open[uri], uri, &open, &project);
            assert_eq!(found, raw_diagnostics(&open[uri], uri, &open, &fresh));
            assert_eq!(
                found,
                raw_diagnostics(&open[uri], uri, &open, &project),
                "reused results"
            );
            counts.push(found.len());
        }
        (counts[0], counts[1])
    };
    let source = |body: &str| {
        format!("\\input{{open-part}}\n\\ref{{far}}\\ref{{lost}}\n{body}\n\\bibliography{{works}}")
    };
    // One undefined label, one unusual capitalization and two unknown keys.
    assert_eq!(check(&main, source(keys)), (4, 0));
    assert_eq!(check(&main, source(&format!("β\r\n{keys}"))), (4, 0));
    let inserted = source(&format!(r"\cite{{new}}{keys}\cite{{one}}"));
    assert_eq!(check(&main, inserted), (5, 0));
    assert_eq!(check(&main, source(r"\cite{one}\cite{two}")), (1, 0));
    let entries = "@book{two,}\n@book{Two,}\n@book{one,}";
    assert_eq!(check(&bib, entries.into()), (2, 0));
    assert_eq!(check(&bib, "@book{one,}@book{two,}".into()), (1, 0));
    assert_eq!(check(&part, "\\label{lost}\\input{paper}".into()), (2, 0));
    assert_eq!(check(&part, "\\label{lost}\\label{far}".into()), (0, 0));
    let many = r"\cite{unknown}".repeat(200);
    assert_eq!(check(&main, source(&many)), (MAX_PUBLISHED, 0));
    let many = many.replacen("unknown", "one", 150);
    assert_eq!(check(&main, source(&many)), (50, 0));
}

/// The bibliography limit on diagnostics for one document.
const MAX_PUBLISHED: usize = 128;

#[test]
fn included_definitions_resolve_only_where_every_inclusion_has_read_them() {
    let directory = std::env::current_dir().unwrap();
    let uri = |name: &str| output_uri(&directory.join(format!("binding-{name}.tex")));
    let shared = "\\def\\shared{}";
    let nested = "\\input{binding-defs}\n\\shared";
    for (main, user, defs, expected) in [
        (
            r"\input{binding-defs}\input{binding-user}",
            r"\shared",
            shared,
            true,
        ),
        (
            r"\input{binding-user}\input{binding-defs}",
            r"\shared",
            shared,
            false,
        ),
        // The first of two inclusions precedes the definition.
        (
            r"\input{binding-user}\input{binding-defs}\input{binding-user}",
            r"\shared",
            shared,
            false,
        ),
        (
            r"\input{binding-defs}\input{binding-user}\input{binding-defs}\input{binding-user}",
            r"\shared",
            shared,
            true,
        ),
        (r"\def\shared{}\input{binding-user}", r"\shared", "", true),
        (r"\input{binding-user}\def\shared{}", r"\shared", "", false),
        (r"\input{binding-user}", nested, shared, true),
        (
            r"\input{binding-user}",
            "\\shared\n\\input{binding-defs}",
            shared,
            false,
        ),
        (
            r"\input{binding-user}",
            nested,
            r"\shared\def\shared{}\input{binding-main}",
            false,
        ),
        (
            r"\input{binding-defs}\input{binding-user}",
            r"\shared",
            "\\def\\shared{}\\def\\shared{}",
            false,
        ),
    ] {
        let open = HashMap::from([
            (uri("main"), Document::new(main.into(), 1)),
            (uri("user"), Document::new(user.into(), 1)),
            (uri("defs"), Document::new(defs.into(), 1)),
        ]);
        let mut project = Project::default();
        project.refresh(&open);
        let document = &open[&uri("user")];
        let offset = user.find("\\shared").unwrap();
        let at = |offset| document.position(offset).unwrap();
        let resolved = project.definition(&open, &uri("user"), at(offset + 1));
        assert_eq!(!resolved.is_null(), expected, "{main} {user}");
        let completions = project
            .completion(&open, &uri("user"), at(offset + 4), None)
            .to_value();
        assert_eq!(
            labels(&completions).contains(&"\\shared"),
            expected,
            "{main} {user}"
        );
        let origin = if defs.is_empty() {
            uri("main")
        } else {
            uri("defs")
        };
        let definition = open[&origin].text.find("\\shared").unwrap() + 1;
        let definition = open[&origin].position(definition).unwrap();
        let references = project.references(
            &open,
            &origin,
            definition,
            false,
            1 << 16,
            |found| matches!(found, View::Array(found) if !found.is_empty()),
        );
        assert_eq!(references, expected, "{main} {user}");
    }
}

#[test]
fn cached_disk_dependencies_reflect_rapid_overwrites_and_shadowing() {
    let dir = std::env::temp_dir().join(format!("latech-lsp-disk-refresh-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let sub = dir.join("sub");
    fs::create_dir_all(&sub).unwrap();
    let root_path = dir.join("main.tex");
    let child_path = sub.join("child.tex");
    let leaf_path = dir.join("leaf.tex");
    fs::write(&root_path, "\\input{sub/child}\n").unwrap();
    fs::write(&child_path, "\\input{leaf}\n\\target\n").unwrap();
    fs::write(&leaf_path, "\\def\\target{111}\n").unwrap();

    let root_uri = output_uri(&root_path);
    let child_uri = output_uri(&child_path);
    let open = HashMap::from([
        (
            root_uri.clone(),
            Document::new("\\input{sub/child}\n".into(), 1),
        ),
        (
            child_uri.clone(),
            Document::new("\\input{leaf}\n\\target\n".into(), 1),
        ),
    ]);
    let mut project = Project::default();
    let resolve = |project: &Project| {
        let pos = open[&child_uri]
            .position(open[&child_uri].text.find("\\target").unwrap() + 1)
            .unwrap();
        project.definition(&open, &project.key_for(&child_uri), pos)
    };

    project.refresh(&open);
    assert!(
        !resolve(&project).is_null(),
        "initial definition from dir/leaf.tex resolves"
    );

    fs::write(&leaf_path, "\\def\\others{111}\n").unwrap();
    project.refresh(&open);
    assert!(
        resolve(&project).is_null(),
        "same-length immediate overwrite invalidates cached definition"
    );

    std::thread::sleep(Duration::from_millis(70));
    project.refresh(&open);
    assert!(
        resolve(&project).is_null(),
        "settled disk stamp retains overwritten state"
    );
    project.refresh(&open);
    assert!(
        resolve(&project).is_null(),
        "validated refresh hit retains overwritten state"
    );

    let shadow_path = sub.join("leaf.tex");
    fs::write(&shadow_path, "\\def\\target{222}\n").unwrap();
    project.refresh(&open);
    let def = resolve(&project);
    assert_eq!(
        def.get("uri").and_then(Value::as_str),
        Some(output_uri(&fs::canonicalize(&shadow_path).unwrap()).as_str()),
        "newly created shadowing file in sub/ takes precedence"
    );

    fs::remove_file(&shadow_path).unwrap();
    project.refresh(&open);
    assert!(
        resolve(&project).is_null(),
        "deleting shadowing file restores fallback to dir/leaf.tex"
    );

    fs::write(&leaf_path, "\\def\\target{333}\n").unwrap();
    project.refresh(&open);
    let def = resolve(&project);
    assert_eq!(
        def.get("uri").and_then(Value::as_str),
        Some(output_uri(&fs::canonicalize(&leaf_path).unwrap()).as_str()),
        "restoring definition in dir/leaf.tex is observed immediately"
    );

    let _ = fs::remove_dir_all(&dir);
}

fn partial_edit(
    document: &mut Document,
    version: i32,
    start: usize,
    end: usize,
    text: &str,
) -> bool {
    let range = Range::new(
        document.position(start).unwrap(),
        document.position(end).unwrap(),
    );
    let change = TextDocumentContentChangeEvent {
        range: Some(range),
        range_length: None,
        text: text.into(),
    };
    apply_changes(document, version, &[change], MAX_DOCUMENT_BYTES)
}

fn assert_incremental_project_matches_fresh(
    open: &HashMap<String, Document>,
    incremental: &Project,
) {
    let fresh = {
        let mut project = Project::default();
        project.refresh(open);
        project.refresh_citations(open);
        project
    };
    let mut uris: Vec<_> = open.keys().collect();
    uris.sort();
    for uri in uris {
        let document = &open[uri];
        assert_eq!(
            raw_diagnostics(document, uri, open, incremental),
            raw_diagnostics(document, uri, open, &fresh),
            "diagnostics in {uri}"
        );
        let key = incremental.key_for(uri);
        assert_eq!(
            incremental.document_links(document, uri),
            fresh.document_links(document, &key),
            "links in {uri}"
        );
        for needle in ["\\ref{shared}", "\\shared", "\\foo", "\\label{shared}"] {
            let Some(offset) = document.text.find(needle) else {
                continue;
            };
            let offset = offset
                + needle
                    .len()
                    .min(needle.rfind('}').map_or(needle.len(), |i| i));
            let position = document.position(offset.min(document.text.len())).unwrap();
            assert_eq!(
                incremental.definition(open, &key, position),
                fresh.definition(open, &key, position),
                "definition for {needle} in {uri}"
            );
            assert_eq!(
                incremental.prepare_rename(open, &key, position),
                fresh.prepare_rename(open, &key, position),
                "rename for {needle} in {uri}"
            );
            assert_eq!(
                incremental.hover_definition(open, &key, document.symbol_at(offset).unwrap_or(0)),
                fresh.hover_definition(open, &key, document.symbol_at(offset).unwrap_or(0)),
                "hover for {needle} in {uri}"
            );
        }
    }
}

#[test]
fn incremental_project_edits_match_fresh_and_fall_back_for_dependency_changes() {
    let dir = std::env::temp_dir().join(format!(
        "latech-lsp-incremental-project-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let uri = |name: &str| output_uri(&dir.join(name));
    let (main, part, bib) = (uri("main.tex"), uri("part.tex"), uri("refs.bib"));
    let main_text = "\\newcommand{\\foo}[1]{#1}\n\\input{part}\nIntro \\foo{one} \\ref{shared}\\label{shared}\n\\bibliography{refs}\n";
    let part_text = "\\section{Part} shared text\n";
    let bib_text = "@book{shared,}\n";
    fs::write(dir.join("main.tex"), main_text).unwrap();
    fs::write(dir.join("part.tex"), part_text).unwrap();
    fs::write(dir.join("refs.bib"), bib_text).unwrap();
    let mut open = HashMap::from([
        (main.clone(), Document::new(main_text.into(), 1)),
        (part.clone(), Document::new(part_text.into(), 1)),
        (
            bib.clone(),
            Document::with_language(bib_text.into(), 1, true, Arc::new(())),
        ),
    ]);
    let mut project = Project::default();
    project.refresh(&open);
    project.refresh_citations(&open);
    assert_incremental_project_matches_fresh(&open, &project);

    let start = open[&main].text.find("Intro").unwrap();
    assert!(partial_edit(
        open.get_mut(&main).unwrap(),
        2,
        start,
        start + "Intro".len(),
        "Introx"
    ));
    assert!(open[&main].edit_preserved.is_some());
    project.refresh(&open);
    project.refresh_citations(&open);
    assert_eq!(
        project.edit_refreshes, 1,
        "plain prose edit reuses project analysis"
    );
    assert_incremental_project_matches_fresh(&open, &project);

    let start = open[&part].text.find("shared text").unwrap();
    assert!(partial_edit(
        open.get_mut(&part).unwrap(),
        2,
        start,
        start + 4,
        "β"
    ));
    project.refresh(&open);
    project.refresh_citations(&open);
    assert_eq!(
        project.edit_refreshes, 2,
        "plain Unicode edit reuses project analysis"
    );
    assert_incremental_project_matches_fresh(&open, &project);

    let start = open[&bib].text.find("shared").unwrap();
    assert!(partial_edit(
        open.get_mut(&bib).unwrap(),
        2,
        start,
        start + "shared".len(),
        "shared2"
    ));
    project.refresh(&open);
    project.refresh_citations(&open);
    assert_eq!(
        project.edit_refreshes, 3,
        "bibliography edit reuses the graph"
    );
    assert_incremental_project_matches_fresh(&open, &project);

    let start = open[&main].text.find("{part}").unwrap() + 1;
    assert!(partial_edit(
        open.get_mut(&main).unwrap(),
        3,
        start,
        start + "part".len(),
        "missing"
    ));
    project.refresh(&open);
    project.refresh_citations(&open);
    assert_eq!(
        project.edit_refreshes, 3,
        "dependency spelling change falls back"
    );
    assert_incremental_project_matches_fresh(&open, &project);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn randomized_partial_edits_match_fresh_project_analysis() {
    let dir =
        std::env::temp_dir().join(format!("latech-lsp-random-project-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let uri = |name: &str| output_uri(&dir.join(name));
    let (main, part) = (uri("main.tex"), uri("part.tex"));
    let sources = [
        "\\newcommand{\\foo}[1]{#1}\n\\input{part}\nIntro alpha \\foo{one} \\ref{shared}\\label{shared}\n",
        "\\section{Part} shared β text\n\\label{shared}\n",
    ];
    fs::write(dir.join("main.tex"), sources[0]).unwrap();
    fs::write(dir.join("part.tex"), sources[1]).unwrap();
    let mut open = HashMap::from([
        (main.clone(), Document::new(sources[0].into(), 1)),
        (part.clone(), Document::new(sources[1].into(), 1)),
    ]);
    let mut project = Project::default();
    project.refresh(&open);
    project.refresh_citations(&open);
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    let mut pick = |limit: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % limit as u64) as usize
    };
    let fragments = [
        "",
        " ",
        "x",
        "β",
        "😀",
        "\r\n",
        "\n",
        ",",
        "{x}",
        "\\input{part}",
        "% comment",
    ];
    let mut versions = [1i32, 1i32];
    let mut reused = 0;
    for _ in 0..120 {
        let doc_index = pick(2);
        let target = if doc_index == 0 { &main } else { &part };
        let document = open.get_mut(target).unwrap();
        let offsets: Vec<_> = document
            .text
            .char_indices()
            .map(|(index, _)| index)
            .chain(std::iter::once(document.text.len()))
            .filter(|&index| {
                document.text.as_bytes().get(index) != Some(&b'\n')
                    || index == 0
                    || document.text.as_bytes()[index - 1] != b'\r'
            })
            .collect();
        let a = pick(offsets.len());
        let b = (a + pick(4) + 1).min(offsets.len() - 1);
        let (start, end) = (offsets[a.min(b)], offsets[a.max(b)]);
        if end - start > 80 {
            continue;
        }
        versions[doc_index] += 1;
        let version = versions[doc_index];
        let fragment = fragments[pick(fragments.len())];
        assert!(partial_edit(document, version, start, end, fragment));
        project.refresh(&open);
        project.refresh_citations(&open);
        reused = project.edit_refreshes;
        assert_incremental_project_matches_fresh(&open, &project);
    }
    assert!(reused > 0, "random edits exercised incremental reuse");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn incremental_project_refresh_falls_back_when_disk_dependencies_change() {
    let dir = std::env::temp_dir().join(format!(
        "latech-lsp-incremental-disk-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let root_path = dir.join("main.tex");
    let dep_path = dir.join("dep.tex");
    fs::write(&root_path, "\\input{dep}\nIntro \\target\n").unwrap();
    fs::write(&dep_path, "\\def\\target{ok}\n").unwrap();
    std::thread::sleep(Duration::from_millis(70));
    let root_uri = output_uri(&root_path);
    let mut open = HashMap::from([(
        root_uri.clone(),
        Document::new("\\input{dep}\nIntro \\target\n".into(), 1),
    )]);
    let mut project = Project::default();
    project.refresh(&open);
    project.refresh_citations(&open);
    let resolve = |project: &Project, open: &HashMap<String, Document>| {
        let document = &open[&root_uri];
        let offset = document.text.find("\\target").unwrap() + 1;
        project.definition(
            open,
            &project.key_for(&root_uri),
            document.position(offset).unwrap(),
        )
    };
    assert!(!resolve(&project, &open).is_null());

    let start = open[&root_uri].text.find("Intro").unwrap();
    assert!(partial_edit(
        open.get_mut(&root_uri).unwrap(),
        2,
        start,
        start + "Intro".len(),
        "Introx"
    ));
    project.refresh(&open);
    project.refresh_citations(&open);
    assert_eq!(project.edit_refreshes, 1);
    assert!(!resolve(&project, &open).is_null());

    fs::remove_file(&dep_path).unwrap();
    let start = open[&root_uri].text.find("Introx").unwrap();
    assert!(partial_edit(
        open.get_mut(&root_uri).unwrap(),
        3,
        start,
        start + "Introx".len(),
        "Introx"
    ));
    project.refresh(&open);
    project.refresh_citations(&open);
    assert_eq!(
        project.edit_refreshes, 1,
        "missing disk dependency forces refresh"
    );
    assert!(matches!(
        project.incomplete.get(&root_uri),
        Some(Gap::Inputs)
    ));
    assert!(resolve(&project, &open).is_null());
    assert_incremental_project_matches_fresh(&open, &project);
    let _ = fs::remove_dir_all(&dir);
}
