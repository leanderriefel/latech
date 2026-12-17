use latech_json::{JsonErrorKind, Limits, Number, Object, OutputLimit, Value, parse, serialize};
use std::fmt::Write as _;

fn parse_ok(input: &str) -> Value {
    parse(input.as_bytes(), Limits::default()).expect("valid JSON input")
}

fn encode(value: &Value) -> Vec<u8> {
    serialize(value, OutputLimit::default()).expect("serializable value")
}

fn parse_error(input: &[u8]) -> (JsonErrorKind, usize) {
    let error = parse(input, Limits::default()).expect_err("invalid JSON input");
    (error.kind, error.offset)
}

#[test]
fn number_lexemes_survive_inline_and_heap_storage() {
    for digits in 1..=40usize {
        let mut lexeme = String::new();
        write!(lexeme, "1").unwrap();
        for index in 1..digits {
            write!(lexeme, "{}", index % 10).unwrap();
        }
        let number = Number::from_lexeme(&lexeme).unwrap();
        assert_eq!(number.as_str(), lexeme);
        assert_eq!(number.to_string(), lexeme);
        assert_eq!(format!("{number:?}"), format!("Number({lexeme:?})"));
        assert_eq!(number, number.clone());
        assert_eq!(number, Number::from_lexeme(&lexeme).unwrap());

        let input = format!("[{lexeme}]");
        let parsed = parse_ok(&input);
        assert_eq!(
            parsed.get_index(0).and_then(Value::as_number),
            Some(&number)
        );
        assert_eq!(encode(&parsed), input.as_bytes());
    }

    let inline = Number::from_lexeme("999999999999999").unwrap();
    let heap = Number::from_lexeme("9999999999999999").unwrap();
    assert_eq!(inline.as_i64(), Some(999_999_999_999_999));
    assert_eq!(inline.as_u64(), Some(999_999_999_999_999));
    assert_eq!(heap.as_i64(), Some(9_999_999_999_999_999));
    assert_eq!(Number::from_lexeme("-0").unwrap().as_i64(), Some(0));
    assert_eq!(Number::from_lexeme("-0").unwrap().as_u64(), None);
    assert_ne!(inline.as_str(), heap.as_str());

    for (value, expected) in [
        (0.0f64, "0.0"),
        (-0.0, "-0.0"),
        (0.1, "0.1"),
        (1e300, "1e300"),
        (f64::MIN_POSITIVE, "2.2250738585072014e-308"),
        (5e-324, "5e-324"),
    ] {
        let number = Number::from_f64(value).unwrap();
        assert_eq!(number.as_str(), expected);
        assert_eq!(number.as_f64(), Some(value));
    }
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let error = Number::from_f64(value).unwrap_err();
        assert_eq!(error.kind, JsonErrorKind::NonFiniteNumber);
        assert_eq!(error.offset, 0);
    }
}

#[test]
fn numeric_builders_match_decimal_lexemes() {
    for boundary in (0..=9).map(|p| 10u64.pow(p)).chain([1u64 << 32]) {
        for value in [boundary - 1, boundary, boundary + 1] {
            let decimal = value.to_string();
            assert_eq!(Number::from(value).as_str(), decimal);
            assert_eq!(Number::from(value as i64).as_str(), decimal);
            if let Ok(index) = usize::try_from(value) {
                assert_eq!(encode(&Value::from(index)), decimal.as_bytes());
            }
        }
    }
    macro_rules! check {
        ($($value:expr),* $(,)?) => {$(
            let value = $value;
            let number = Number::from(value);
            assert_eq!(number.as_str(), value.to_string());
            assert_eq!(parse_ok(&value.to_string()).as_number(), Some(&number));
        )*};
    }
    check!(
        i8::MIN,
        i8::MAX,
        i16::MIN,
        i32::MIN,
        i64::MIN,
        i64::MAX,
        i128::MIN,
        i128::MAX,
        u64::MAX,
        u128::MAX,
        -1,
        0,
        1,
        999_999_999_999_999i64,
        1_000_000_000_000_000i64,
    );
    let mut object = Object::new();
    object
        .insert("large".into(), Value::from(u128::MAX))
        .unwrap();
    object.insert("small".into(), Value::from(-7)).unwrap();
    assert_eq!(
        encode(&Value::Object(object)),
        br#"{"large":340282366920938463463374607431768211455,"small":-7}"#
    );
}

#[test]
fn strings_escape_unicode_and_rescan_boundaries() {
    let value = Value::String("\"\\\n\r\t\u{8}\u{c}\u{1}é中😀/".into());
    assert_eq!(
        encode(&value),
        "\"\\\"\\\\\\n\\r\\t\\b\\f\\u0001é中😀/\"".as_bytes()
    );
    let encoded = encode(&value);
    let parsed = parse(&encoded, Limits::default()).unwrap();
    assert_eq!(encode(&parsed), encoded);

    let escaped = parse_ok(r#""\/\b\f\n\r\t\"\\\u0041\u00e9\u03b1\u4e2d\ud83d\ude00""#);
    let expected = Value::String("/\u{8}\u{c}\n\r\t\"\\Aéα中😀".into());
    assert_eq!(escaped, expected);
    assert_eq!(
        encode(&escaped),
        "\"/\\b\\f\\n\\r\\t\\\"\\\\Aéα中😀\"".as_bytes()
    );

    for prefix in 0..=24usize {
        for suffix in 0..=11usize {
            for extra in ["\"", "\\", "\u{1}", "\n", "é", "😀"] {
                let text = format!("{}{extra}{}", "a".repeat(prefix), "b".repeat(suffix));
                let value = Value::String(text);
                let encoded = encode(&value);
                assert_eq!(parse_ok(&String::from_utf8_lossy(&encoded)), value);
            }
            let unicode = format!("{}é😀{}", "x".repeat(prefix), "y".repeat(suffix));
            let value = Value::String(unicode);
            let encoded = encode(&value);
            assert_eq!(parse_ok(&String::from_utf8_lossy(&encoded)), value);
        }
    }
}

#[test]
fn parse_errors_preserve_kinds_and_byte_offsets() {
    let text_cases = [
        ("", JsonErrorKind::UnexpectedEnd, 0),
        ("nul", JsonErrorKind::UnexpectedEnd, 3),
        ("trux", JsonErrorKind::UnexpectedToken, 3),
        ("01", JsonErrorKind::InvalidNumber, 1),
        ("1.", JsonErrorKind::InvalidNumber, 2),
        ("1e", JsonErrorKind::InvalidNumber, 2),
        ("1e+", JsonErrorKind::InvalidNumber, 3),
        ("-", JsonErrorKind::InvalidNumber, 1),
        ("\"\\x\"", JsonErrorKind::InvalidEscape, 2),
        ("\"\\u12g4\"", JsonErrorKind::InvalidUnicodeEscape, 5),
        ("\"\\ud800\"", JsonErrorKind::UnpairedSurrogate, 1),
        ("\"\\ud800\\u0041\"", JsonErrorKind::UnpairedSurrogate, 7),
        ("\"\\udc00\"", JsonErrorKind::UnpairedSurrogate, 1),
        ("\"a\u{1}b\"", JsonErrorKind::UnescapedControl, 2),
        ("\"abc", JsonErrorKind::UnexpectedEnd, 4),
        ("\"abc\\", JsonErrorKind::UnexpectedEnd, 5),
        ("null x", JsonErrorKind::TrailingCharacters, 5),
        ("{\"a\" 1}", JsonErrorKind::UnexpectedToken, 5),
        ("[1,]", JsonErrorKind::UnexpectedToken, 3),
        ("{\"a\":}", JsonErrorKind::UnexpectedToken, 5),
    ];
    for (input, kind, offset) in text_cases {
        assert_eq!(parse_error(input.as_bytes()), (kind, offset), "{input:?}");
    }
    assert_eq!(parse_error(b"\"\xff\""), (JsonErrorKind::InvalidUtf8, 1));
    assert_eq!(
        parse_error(b"\xef\xbb\xbf\"a\""),
        (JsonErrorKind::UnexpectedToken, 0)
    );
}

#[test]
fn parse_limits_preserve_offsets_and_accounting() {
    let error = parse(
        b"null",
        Limits {
            max_depth: 129,
            ..Limits::default()
        },
    )
    .unwrap_err();
    assert_eq!((error.kind, error.offset), (JsonErrorKind::InvalidLimit, 0));

    let error = parse(
        b"123",
        Limits {
            max_input_bytes: 2,
            ..Limits::default()
        },
    )
    .unwrap_err();
    assert_eq!((error.kind, error.offset), (JsonErrorKind::InputLimit, 2));

    let error = parse(
        b"[[1]]",
        Limits {
            max_depth: 1,
            ..Limits::default()
        },
    )
    .unwrap_err();
    assert_eq!((error.kind, error.offset), (JsonErrorKind::DepthLimit, 1));

    let error = parse(
        b"[1,2]",
        Limits {
            max_nodes: 1,
            ..Limits::default()
        },
    )
    .unwrap_err();
    assert_eq!((error.kind, error.offset), (JsonErrorKind::NodeLimit, 1));

    let error = parse(
        b"\"hello\"",
        Limits {
            max_string_bytes: 4,
            ..Limits::default()
        },
    )
    .unwrap_err();
    assert_eq!((error.kind, error.offset), (JsonErrorKind::StringLimit, 0));

    let error = parse(
        b"[1,2]",
        Limits {
            max_array_elements: 1,
            ..Limits::default()
        },
    )
    .unwrap_err();
    assert_eq!((error.kind, error.offset), (JsonErrorKind::ArrayLimit, 3));

    let error = parse(
        b"{\"a\":1,\"b\":2}",
        Limits {
            max_object_members: 1,
            ..Limits::default()
        },
    )
    .unwrap_err();
    assert_eq!((error.kind, error.offset), (JsonErrorKind::ObjectLimit, 7));

    for (lexeme, limit, succeeds) in [
        ("12345", 4, false),
        ("12345", 5, true),
        ("123456789012345", 14, false),
        ("123456789012345", 15, true),
        ("1234567890123456", 15, false),
        ("1234567890123456", 16, true),
    ] {
        let result = parse(
            lexeme.as_bytes(),
            Limits {
                max_allocation_bytes: limit,
                ..Limits::default()
            },
        );
        if succeeds {
            assert!(result.is_ok(), "{lexeme} budget {limit}");
        } else {
            let error = result.unwrap_err();
            assert_eq!(
                (error.kind, error.offset),
                (JsonErrorKind::AllocationLimit, 0),
                "{lexeme} budget {limit}"
            );
        }
    }

    let duplicate = br#"{"a":1,"a":2}"#;
    let error = parse(
        duplicate,
        Limits {
            max_nodes: 4,
            ..Limits::default()
        },
    )
    .unwrap_err();
    assert_eq!((error.kind, error.offset), (JsonErrorKind::NodeLimit, 11));
    let value = parse(
        duplicate,
        Limits {
            max_nodes: 5,
            ..Limits::default()
        },
    )
    .unwrap();
    assert_eq!(value.get("a").and_then(Value::as_i64), Some(2));
    assert_eq!(value.as_object().unwrap().len(), 1);

    let error = parse(
        duplicate,
        Limits {
            max_object_members: 1,
            ..Limits::default()
        },
    )
    .unwrap_err();
    assert_eq!((error.kind, error.offset), (JsonErrorKind::ObjectLimit, 7));
}

#[test]
fn serialization_order_and_limits() {
    let object = Object::try_from_iter([
        ("b".to_string(), Value::from(1)),
        ("a".to_string(), Value::from(2)),
        ("b".to_string(), Value::from(3)),
    ])
    .unwrap();
    let value = Value::Object(object);
    assert_eq!(encode(&value), br#"{"a":2,"b":3}"#);

    let array = parse_ok("[1,2]");
    assert_eq!(encode(&array), b"[1,2]");
    for (max_bytes, max_nodes, expected) in [
        (1, 1, Err((JsonErrorKind::NodeLimit, 0))),
        (1, 10, Err((JsonErrorKind::OutputLimit, 0))),
        (2, 2, Err((JsonErrorKind::OutputLimit, 0))),
        (5, 2, Err((JsonErrorKind::NodeLimit, 0))),
        (5, 3, Ok(())),
    ] {
        let result = serialize(
            &array,
            OutputLimit {
                max_bytes,
                max_nodes,
                ..OutputLimit::default()
            },
        );
        match expected {
            Ok(()) => assert_eq!(result.unwrap(), b"[1,2]"),
            Err((kind, offset)) => {
                let error = result.unwrap_err();
                assert_eq!(
                    (error.kind, error.offset),
                    (kind, offset),
                    "bytes {max_bytes}, nodes {max_nodes}"
                );
            }
        }
    }

    let error = serialize(
        &array,
        OutputLimit {
            max_depth: 0,
            ..OutputLimit::default()
        },
    )
    .unwrap_err();
    assert_eq!((error.kind, error.offset), (JsonErrorKind::DepthLimit, 0));
    let error = serialize(
        &array,
        OutputLimit {
            max_depth: 129,
            ..OutputLimit::default()
        },
    )
    .unwrap_err();
    assert_eq!((error.kind, error.offset), (JsonErrorKind::InvalidLimit, 0));

    let object = parse_ok("{\"a\":1}");
    for (max_nodes, succeeds) in [(2, false), (3, true)] {
        let result = serialize(
            &object,
            OutputLimit {
                max_nodes,
                ..OutputLimit::default()
            },
        );
        assert_eq!(result.is_ok(), succeeds, "nodes {max_nodes}");
    }
}

#[test]
fn borrowed_output_matches_owned_bytes_and_limit_errors() {
    use latech_json::View;
    let id = Value::from(i32::MIN);
    let name = "😀\r\n\u{0}\u{1f}\t\"\\β";
    let data = [
        0,
        9,
        0,
        1,
        8,
        10,
        11,
        99,
        100,
        999,
        1000,
        1_000_000_000,
        u32::MAX,
    ];
    let borrowed = View::Object(&[
        ("id", View::Value(&id)),
        ("name", View::String(name)),
        (
            "result",
            View::Array(&[View::U32(10), View::U32Array(&data), View::U32Array(&[])]),
        ),
    ]);
    let owned = Value::object([
        ("name".into(), name.into()),
        (
            "result".into(),
            Value::Array(vec![
                10.into(),
                Value::Array(data.map(Value::from).into()),
                Value::Array(vec![]),
            ]),
        ),
        ("id".into(), id.clone()),
    ])
    .unwrap();
    let bytes = encode(&owned);
    assert_eq!(borrowed.serialize(OutputLimit::default()).unwrap(), bytes);
    for max_bytes in 0..=bytes.len() {
        for max_nodes in 0..=26 {
            let limit = OutputLimit {
                max_bytes,
                max_nodes,
                ..OutputLimit::default()
            };
            assert_eq!(borrowed.serialize(limit), serialize(&owned, limit));
        }
    }
    for max_depth in [0, 1, 2, 3, latech_json::MAX_DEPTH + 1] {
        let limit = OutputLimit {
            max_depth,
            ..OutputLimit::default()
        };
        assert_eq!(borrowed.serialize(limit), serialize(&owned, limit));
    }
    for key in ["a", "b"] {
        let invalid = View::Object(&[("b", View::U32(0)), (key, View::U32(1))]);
        assert_eq!(
            invalid.serialize(OutputLimit::default()).unwrap_err().kind,
            JsonErrorKind::UnorderedKey
        );
    }
}

#[test]
fn borrowed_bool_and_u32_digit_boundaries_match_owned() {
    use latech_json::View;
    let numbers = [
        0u32,
        1,
        9,
        10,
        99,
        100,
        999,
        1_000,
        9_999,
        10_000,
        99_999,
        100_000,
        999_999,
        1_000_000,
        9_999_999,
        10_000_000,
        99_999_999,
        100_000_000,
        999_999_999,
        1_000_000_000,
        u32::MAX,
    ];
    let u32_views: Vec<_> = numbers.iter().copied().map(View::U32).collect();
    let borrowed = View::Object(&[
        ("f", View::Bool(false)),
        ("nums", View::Array(&u32_views)),
        ("plain", View::String("character")),
        ("short", View::String("id")),
        ("t", View::Bool(true)),
    ]);
    let owned = Value::object([
        ("f".into(), Value::Bool(false)),
        (
            "nums".into(),
            Value::Array(numbers.into_iter().map(Value::from).collect()),
        ),
        ("plain".into(), "character".into()),
        ("short".into(), "id".into()),
        ("t".into(), Value::Bool(true)),
    ])
    .unwrap();
    let bytes = encode(&owned);
    assert_eq!(borrowed.serialize(OutputLimit::default()).unwrap(), bytes);
    for max_bytes in [0, 1, bytes.len() - 1, bytes.len()] {
        let limit = OutputLimit {
            max_bytes,
            ..OutputLimit::default()
        };
        assert_eq!(borrowed.serialize(limit), serialize(&owned, limit));
    }
}
