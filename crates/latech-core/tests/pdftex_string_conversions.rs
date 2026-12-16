use latech_core::{
    CatCode, CompileError, TexEngine, TexFormat, TexInputMode, TexToken, TexTokenKind,
};

const INIT: &str = "\\catcode123=1 \\catcode125=2 \\catcode35=6 \\let\\Hex\\pdfescapehex \\dump";

const NAME_ALL: &str = r##"#01#02#03#04#05#06#07#08#09#0A#0B#0C#0D#0E#0F#10#11#12#13#14#15#16#17#18#19#1A#1B#1C#1D#1E#1F#20!"#23$#25&'#28#29*+,-.#2F0123456789:;#3C=#3E?@ABCDEFGHIJKLMNOPQRSTUVWXYZ#5B\#5D^_`abcdefghijklmnopqrstuvwxyz#7B|#7D~#7F#80#81#82#83#84#85#86#87#88#89#8A#8B#8C#8D#8E#8F#90#91#92#93#94#95#96#97#98#99#9A#9B#9C#9D#9E#9F#A0#A1#A2#A3#A4#A5#A6#A7#A8#A9#AA#AB#AC#AD#AE#AF#B0#B1#B2#B3#B4#B5#B6#B7#B8#B9#BA#BB#BC#BD#BE#BF#C0#C1#C2#C3#C4#C5#C6#C7#C8#C9#CA#CB#CC#CD#CE#CF#D0#D1#D2#D3#D4#D5#D6#D7#D8#D9#DA#DB#DC#DD#DE#DF#E0#E1#E2#E3#E4#E5#E6#E7#E8#E9#EA#EB#EC#ED#EE#EF#F0#F1#F2#F3#F4#F5#F6#F7#F8#F9#FA#FB#FC#FD#FE#FF"##;
const STRING_ALL: &str = r##"\000\001\002\003\004\005\006\007\010\011\012\013\014\015\016\017\020\021\022\023\024\025\026\027\030\031\032\033\034\035\036\037\040!"#$%&'\(\)*+,-./0123456789:;<=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_`abcdefghijklmnopqrstuvwxyz{|}~\177\200\201\202\203\204\205\206\207\210\211\212\213\214\215\216\217\220\221\222\223\224\225\226\227\230\231\232\233\234\235\236\237\240\241\242\243\244\245\246\247\250\251\252\253\254\255\256\257\260\261\262\263\264\265\266\267\270\271\272\273\274\275\276\277\300\301\302\303\304\305\306\307\310\311\312\313\314\315\316\317\320\321\322\323\324\325\326\327\330\331\332\333\334\335\336\337\340\341\342\343\344\345\346\347\350\351\352\353\354\355\356\357\360\361\362\363\364\365\366\367\370\371\372\373\374\375\376\377"##;

fn all_byte_hex() -> String {
    (0..=255u8).map(|byte| format!("{byte:02X}")).collect()
}

fn source(body: &str) -> String {
    format!("\\catcode123=1 \\catcode125=2 \\catcode35=6 {body}\\end")
}

fn pdftex_engine(source: &str) -> TexEngine<'_> {
    let mut engine = TexEngine::new_initialization(source);
    engine.set_input_mode(TexInputMode::ClassicBytes).unwrap();
    engine.enable_pdftex_compatibility().unwrap();
    engine
}

fn drain(engine: &mut TexEngine<'_>) -> Result<Vec<TexToken>, CompileError> {
    let mut tokens = Vec::new();
    while let Some(token) = engine.next()? {
        tokens.push(token);
    }
    Ok(tokens)
}

fn run(body: &str) -> Result<Vec<TexToken>, CompileError> {
    let source = source(body);
    let mut engine = pdftex_engine(&source);
    drain(&mut engine)
}

fn output_bytes(tokens: &[TexToken]) -> Vec<u8> {
    tokens
        .iter()
        .map(|token| match token.kind {
            TexTokenKind::Space => b' ',
            TexTokenKind::Character(ch, CatCode::Other) => {
                u8::try_from(u32::from(ch)).expect("byte-valued output token")
            }
            other => panic!("unexpected conversion output token: {other:?}"),
        })
        .collect()
}

fn output_text(tokens: &[TexToken]) -> String {
    String::from_utf8(output_bytes(tokens)).unwrap()
}

fn run_text(body: &str) -> String {
    output_text(&run(body).unwrap())
}

#[test]
fn hex_escape_and_unescape_match_pdftex_byte_semantics() {
    let tokens = run("\\pdfescapehex{ab}").unwrap();
    assert_eq!(output_text(&tokens), "6162");
    assert!(
        tokens
            .iter()
            .all(|token| matches!(token.kind, TexTokenKind::Character(_, CatCode::Other)))
    );

    assert_eq!(
        run_text("\\pdfescapehex{\\pdfunescapehex{00 7F 80 FF 20 23 5B 7B}}"),
        "007F80FF20235B7B"
    );
    for (input, expected) in [
        ("ABC", "ABC0"),
        ("f", "F0"),
        ("4g1-", "41"),
        ("aBcD", "ABCD"),
        ("xyz g", ""),
    ] {
        assert_eq!(
            run_text(&format!("\\pdfescapehex{{\\pdfunescapehex{{{input}}}}}")),
            expected,
            "unescapehex input {input:?}"
        );
    }
    assert_eq!(run_text("\\pdfescapehex{\\pdfunescapehex{00}}"), "00");
    assert_eq!(run_text("\\catcode94=7 \\pdfescapehex{^^e9^^ff}"), "E9FF");
}

#[test]
fn escape_name_matches_pdftex_name_table_and_drops_nul() {
    assert_eq!(run_text("\\pdfescapename{abc}"), "abc");
    assert_eq!(run_text("\\pdfescapename{\\pdfunescapehex{410042}}"), "AB");
    assert_eq!(
        run_text("\\pdfescapename{\\pdfunescapehex{80FF20}}"),
        "#80#FF#20"
    );
    assert_eq!(
        output_bytes(&run("\\pdfescapename{\\pdfunescapehex{0000}}").unwrap()),
        b""
    );

    let tokens = run(&format!(
        "\\edef\\all{{\\pdfunescapehex{{{}}}}}\\pdfescapename{{\\all}}",
        all_byte_hex()
    ))
    .unwrap();
    assert_eq!(output_text(&tokens), NAME_ALL);
    assert!(
        tokens
            .iter()
            .all(|token| matches!(token.kind, TexTokenKind::Character(_, CatCode::Other)))
    );
}

#[test]
fn escape_string_matches_pdftex_literal_string_table() {
    assert_eq!(
        run_text("\\pdfescapestring{\\pdfunescapehex{410042}}"),
        r"A\000B"
    );
    assert_eq!(
        run_text("\\pdfescapestring{\\pdfunescapehex{80FF20}}"),
        r"\200\377\040"
    );
    assert_eq!(
        run_text("\\pdfescapestring{\\pdfunescapehex{28295C7E2123}}"),
        r"\(\)\\~!#"
    );
    assert_eq!(output_text(&run("\\pdfescapestring{}").unwrap()), "");
    assert_eq!(run_text("\\pdfescapestring{\\pdfunescapehex{00}}"), r"\000");

    let tokens = run(&format!(
        "\\edef\\all{{\\pdfunescapehex{{{}}}}}\\pdfescapestring{{\\all}}",
        all_byte_hex()
    ))
    .unwrap();
    assert_eq!(output_text(&tokens), STRING_ALL);
    assert!(
        tokens
            .iter()
            .all(|token| matches!(token.kind, TexTokenKind::Character(_, CatCode::Other)))
    );
}

#[test]
fn conversions_expand_arguments_and_print_controls_with_escapechar() {
    assert_eq!(
        output_bytes(&run("\\def\\Hex{4142}\\pdfunescapehex{\\Hex}").unwrap()),
        b"AB"
    );
    assert_eq!(run_text("\\def\\Macro{ab}\\pdfescapehex{\\Macro}"), "6162");
    assert_eq!(
        run_text("\\pdfescapehex{\\noexpand\\relax}"),
        "5C72656C617820"
    );
    assert_eq!(
        run_text("\\escapechar=33 \\pdfescapehex{\\noexpand\\foo}"),
        "21666F6F20"
    );
    assert_eq!(
        run_text("\\protected\\def\\Prot{ab}\\pdfescapehex{\\Prot}"),
        "5C50726F7420"
    );
    assert_eq!(run_text("\\pdfescapehex{\\string\\foo}"), "5C666F6F");
    assert_eq!(
        run_text("\\pdfescapehex{\\pdfunescapehex{\\noexpand\\a}}"),
        "A0"
    );
    assert_eq!(run_text("\\pdfescapehex{ a  b }"), "2061206220");
}

#[test]
fn unescape_output_tokens_are_other_bytes_or_spaces_at_the_call_origin() {
    let source = source("\\pdfunescapehex{6120627B7D2520}");
    let mut engine = pdftex_engine(&source);
    let tokens = drain(&mut engine).unwrap();
    let kinds: Vec<_> = tokens.iter().map(|token| token.kind).collect();
    assert_eq!(
        kinds,
        [
            TexTokenKind::Character('a', CatCode::Other),
            TexTokenKind::Space,
            TexTokenKind::Character('b', CatCode::Other),
            TexTokenKind::Character('{', CatCode::Other),
            TexTokenKind::Character('}', CatCode::Other),
            TexTokenKind::Character('%', CatCode::Other),
            TexTokenKind::Space,
        ]
    );
    let origin = tokens[0].origin;
    assert!(tokens.iter().all(|token| token.origin == origin));
    let span = engine.source_map().source_slice(origin.span).unwrap();
    assert!(span.contains("pdfunescapehex"), "origin slice {span:?}");
}

fn error_details(body: &str) -> (String, Option<String>) {
    let source = source(body);
    let mut engine = pdftex_engine(&source);
    let error = drain(&mut engine).unwrap_err();
    let slice = engine
        .source_map()
        .source_slice(error.span)
        .map(str::to_owned);
    (error.message, slice)
}

#[test]
fn malformed_arguments_report_messages_at_their_source_origins() {
    let (message, slice) = error_details("\\pdfescapehex X");
    assert_eq!(message, "\\pdfescapehex text must begin with a group");
    assert_eq!(slice.as_deref(), Some("X"));

    let missing = "\\catcode123=1 \\catcode125=2 \\catcode35=6 \\pdfescapehex".to_owned();
    let mut engine = pdftex_engine(&missing);
    let error = drain(&mut engine).unwrap_err();
    assert_eq!(
        error.message,
        "file ended while scanning a balanced token list"
    );
    assert_eq!(error.span.start, missing.len());
    assert_eq!(error.span.end, missing.len());
    assert_eq!(
        error
            .notes
            .iter()
            .map(|note| note.message.as_str())
            .collect::<Vec<_>>(),
        ["scanning a balanced token list started here"]
    );
    assert_eq!(
        engine.source_map().source_slice(error.notes[0].span),
        Some("\\pdfescapehex")
    );

    let (message, slice) = error_details("\\pdfescapehex{\\bad}");
    assert_eq!(
        message,
        "undefined control sequence in \\pdfescapehex expansion: \\bad"
    );
    assert_eq!(slice.as_deref(), Some("\\bad"));

    let unclosed = source("\\pdfescapehex{ab");
    let mut engine = pdftex_engine(&unclosed);
    let error = drain(&mut engine).unwrap_err();
    assert_eq!(
        error.message,
        "file ended while scanning a balanced token list"
    );
    assert_eq!(error.span.start, unclosed.len());
    assert_eq!(
        engine.source_map().source_slice(error.notes[0].span),
        Some("\\pdfescapehex")
    );
}

#[test]
fn converted_output_is_limited_to_one_mebibyte() {
    let input = "a".repeat(524_289);
    let body = format!("\\pdfescapehex{{{input}}}");
    let source = source(&body);
    let mut engine = pdftex_engine(&source);
    let error = drain(&mut engine).unwrap_err();
    assert_eq!(error.message, "utility string exceeds 1 MiB");
    assert!(
        engine
            .source_map()
            .source_slice(error.span)
            .is_some_and(|slice| slice == "\\pdfescapehex")
    );
}

#[test]
fn conversions_and_aliases_survive_native_format_round_trip() {
    let mut engine = TexEngine::new_initialization(INIT);
    engine.set_input_mode(TexInputMode::ClassicBytes).unwrap();
    engine.enable_pdftex_compatibility().unwrap();
    engine.enable_format_capture().unwrap();
    while engine.next().unwrap().is_some() {}
    let format = engine.capture_format().unwrap();

    let bytes = format.to_bytes().unwrap();
    let restored = TexFormat::from_bytes(&bytes).unwrap();
    assert_eq!(restored.input_mode(), TexInputMode::ClassicBytes);

    let job = "\\message{HEX=\\pdfescapehex{ab}}\
\\message{UNESC=\\pdfescapehex{\\pdfunescapehex{ABC}}}\
\\message{NAME=\\pdfescapename{\\pdfunescapehex{410042}}}\
\\message{STRING=\\pdfescapestring{\\pdfunescapehex{410042}}}\
\\message{ALIAS=\\Hex{ab}}\\end";
    let mut engine = restored.start_job(job, "job.tex").unwrap();
    assert!(drain(&mut engine).unwrap().is_empty());
    let messages: Vec<_> = engine
        .take_source_map()
        .warnings
        .into_iter()
        .map(|warning| warning.message)
        .collect();
    assert_eq!(
        messages,
        [
            "TeX message: HEX=6162",
            "TeX message: UNESC=ABC0",
            "TeX message: NAME=AB",
            "TeX message: STRING=A\\000B",
            "TeX message: ALIAS=6162",
        ]
    );
}
