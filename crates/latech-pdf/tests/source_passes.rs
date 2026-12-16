use latech_core::{GeneratedFile, Origin, Span};
use latech_pdf::SourcePasses;

fn file(path: &str, text: &str, start: usize) -> GeneratedFile {
    GeneratedFile {
        path: path.to_owned(),
        text: text.to_owned(),
        origin: Origin {
            span: Span {
                start,
                end: start + text.len(),
            },
            expansion: None,
        },
    }
}

fn same_path(left: &str, right: &str) -> bool {
    left == right
}

#[test]
fn carried_generated_files_persist_with_their_origin_and_bytes() {
    let mut state = SourcePasses::new(None).unwrap();
    let aux = file("main.aux", "aux-one\n", 10);
    let fd = file("gen.fd", "generated-fd\n", 20);
    let first = state.effective(&[aux.clone(), fd.clone()], same_path);
    assert_eq!(first.len(), 2);
    assert!(!state.stable(1, &first, same_path).unwrap());
    state.retain(first);

    // A later pass that does not rewrite gen.fd still sees the carried file.
    let rewritten_aux = file("main.aux", "aux-one\n", 30);
    let second = state.effective(&[rewritten_aux], same_path);
    assert_eq!(second.len(), 2);
    let carried_fd = second.iter().find(|item| item.path == "gen.fd").unwrap();
    assert_eq!(carried_fd.text, fd.text);
    assert_eq!(carried_fd.origin.span, fd.origin.span);
    let updated_aux = second.iter().find(|item| item.path == "main.aux").unwrap();
    assert_eq!(updated_aux.origin.span, Span { start: 30, end: 38 });
    assert!(state.stable(2, &second, same_path).unwrap());

    // A pass with no writes carries every generated file unchanged.
    state.retain(second);
    let third = state.effective(&[], same_path);
    assert_eq!(third.len(), 2);
    assert!(state.stable(3, &third, same_path).unwrap());
}

#[test]
fn new_generated_files_require_a_rerun() {
    let mut state = SourcePasses::new(None).unwrap();
    let aux = file("main.aux", "aux\n", 1);
    let first = state.effective(std::slice::from_ref(&aux), same_path);
    assert!(!state.stable(1, &first, same_path).unwrap());
    state.retain(first);

    let extra = file("main.toc", "contents\n", 30);
    let second = state.effective(&[aux, extra], same_path);
    assert!(!state.stable(2, &second, same_path).unwrap());
    state.retain(second);

    let third = state.effective(&[file("main.aux", "aux\n", 50)], same_path);
    assert_eq!(third.len(), 2);
    assert!(third.iter().any(|item| item.path == "main.toc"));
    assert!(state.stable(3, &third, same_path).unwrap());
}

#[test]
fn changed_generated_content_reruns_until_the_pass_limit() {
    let mut state = SourcePasses::new(Some(2)).unwrap();
    let first = state.effective(&[file("main.aux", "one\n", 1)], same_path);
    assert!(!state.stable(1, &first, same_path).unwrap());
    state.retain(first);

    let second = state.effective(&[file("main.aux", "two\n", 20)], same_path);
    let error = state.stable(2, &second, same_path).unwrap_err();
    assert!(
        error.contains("did not stabilize after 2 passes"),
        "{error}"
    );
    assert!(error.contains("changed main.aux"), "{error}");
}
