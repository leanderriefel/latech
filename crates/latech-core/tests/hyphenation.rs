use latech_core::{TexEngine, TexFormat};

const PREFIX: &str = r"\catcode123=1 \catcode125=2 \lccode97=97 \lccode98=98 ";

fn capture(input: &str) -> TexFormat {
    let source = format!(r"{PREFIX}{input}\dump");
    let mut engine = TexEngine::new_initialization(&source);
    engine.enable_format_capture().unwrap();
    engine.run_format_initialization().unwrap();
    engine.capture_format().unwrap()
}

fn restore(format: &TexFormat) -> TexFormat {
    let bytes = format.to_bytes().unwrap();
    assert!(TexFormat::from_bytes_with_allocation_limit(&bytes, 1).is_err());
    let restored = TexFormat::from_bytes(&bytes).unwrap();
    assert_eq!(restored.to_bytes().unwrap(), bytes);
    restored
}

fn points(
    engine: &TexEngine<'_>,
    language: i64,
    word: &str,
    left: usize,
    right: usize,
) -> Vec<usize> {
    engine
        .hyphenation_points(language, word, left, right)
        .unwrap()
        .into_iter()
        .map(|point| point.offset)
        .collect()
}

#[test]
fn suffix_patterns_at_the_last_allowed_start_keep_boundary_weights_and_origins() {
    let mut input = String::new();
    for code in b'c'..=b'z' {
        input.push_str(&format!("\\lccode{code}={code} "));
    }
    input.push_str(r"\patterns{a3b 3b 5baa. b1a. b4a 1c 1d 1e 1f 1g 1h 1i 1j 1k 1l}");
    let format = capture(&input);
    let restored = restore(&format);
    let direct = format.start_job("", "job").unwrap();
    let decoded = restored.start_job("", "job").unwrap();
    for engine in [&direct, &decoded] {
        assert_eq!(points(engine, 0, "aabaa", 2, 3), [2]);
        assert!(points(engine, 0, "aabaa", 2, 4).is_empty());
        assert_eq!(points(engine, 0, "azabc", 0, 0), [3, 4]);
        let tied = engine.hyphenation_points(0, "ab", 1, 1).unwrap();
        let winner = engine.hyphenation_points(0, "abaa", 1, 3).unwrap();
        assert_eq!(
            tied[0].origin.span.start,
            PREFIX.len() + input.find("a3b").unwrap()
        );
        assert_eq!(
            winner[0].origin.span.start,
            PREFIX.len() + input.find("5baa.").unwrap()
        );
        assert!(points(engine, 0, "ba", 1, 1).is_empty());
    }
    for n in 0..256 {
        let word: String = (0..8)
            .map(|i| if n & (1 << i) == 0 { 'a' } else { 'b' })
            .collect();
        for left in 0..=8 {
            for right in 0..=8 {
                let query = |engine: &TexEngine<'_>| {
                    engine
                        .hyphenation_points(0, &word, left, right)
                        .unwrap()
                        .into_iter()
                        .map(|p| (p.offset, p.origin))
                        .collect::<Vec<_>>()
                };
                let expected: Vec<_> = (1..word.len())
                    .filter(|&i| i >= left && word.len() - i >= right && word.as_bytes()[i] == b'b')
                    .collect();
                let actual = query(&direct);
                assert_eq!(actual.iter().map(|p| p.0).collect::<Vec<_>>(), expected);
                assert_eq!(actual, query(&decoded), "{word} {left} {right}");
            }
        }
    }
}

#[test]
fn saved_codes_preserve_input_offsets_and_language_specific_exceptions() {
    let format = restore(&capture(
        r"\lccode65=97 \lccode937=97 \lccode128578=98
        \savinghyphcodes=1 \patterns{a1b} \hyphenation{ab-ab}
        \language=7 \patterns{a1b} \hyphenation{a-bab}
        \lccode937=0 \lccode128578=0",
    ));
    let mut job = format
        .start_job(r"\language=7 \hyphenation{aba-b}\end", "job")
        .unwrap();
    let word = "Ω🙂Ab";
    for language in [-1, 0, 256] {
        assert_eq!(points(&job, language, word, 1, 1), [6]);
    }
    assert_eq!(points(&job, 7, word, 1, 1), [2]);
    assert!(points(&job, 7, word, 2, 1).is_empty());
    assert!(job.hyphenation_points(8, word, 1, 1).is_err());
    while job.next().unwrap().is_some() {}
    assert_eq!(points(&job, 7, word, 1, 1), [7]);
    let other = format.start_job("", "other").unwrap();
    assert_eq!(points(&other, 7, word, 1, 1), [2]);
}

#[test]
fn long_patterns_and_exceptions_stop_at_the_character_limit() {
    let prefix = "a".repeat(62);
    let input = format!(r"\patterns{{{prefix}1baaa}} \hyphenation{{{prefix}-aaaa}}");
    let format = restore(&capture(&input));
    let engine = format.start_job("", "job").unwrap();
    for last in ['a', 'b'] {
        let word = format!("{prefix}{last}");
        assert_eq!(points(&engine, 0, &word, 62, 1), [62]);
        assert!(points(&engine, 0, &word, 1, 2).is_empty());
        assert!(points(&engine, 0, &word, 1, usize::MAX).is_empty());
        assert!(engine.hyphenation_points(0, &(word + "a"), 1, 1).is_err());
    }
}
