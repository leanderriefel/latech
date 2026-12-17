//! The LSP structures consumed and emitted by this server.
//!
//! Decoding completes before callers change document state. Unknown object
//! fields are ignored, and the previous decoder's positional struct form is
//! retained for compatibility.

use std::fmt;

use latech_json::{Object, Value, View};

use crate::{json::ToJson, uri::Uri};

#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub(super) struct Position {
    pub(super) line: u32,
    pub(super) character: u32,
}

impl Position {
    pub(super) const fn new(line: u32, character: u32) -> Self {
        Self { line, character }
    }

    pub(super) fn decode(value: &Value) -> Option<Self> {
        let (line, character) = match value {
            Value::Object(object) => (object.get("line")?, object.get("character")?),
            Value::Array(values) if values.len() == 2 => (&values[0], &values[1]),
            _ => return None,
        };
        Some(Self::new(line.as_u32()?, character.as_u32()?))
    }
}

impl ToJson for Position {
    fn to_json(&self) -> Value {
        object([
            ("line", Value::from(self.line)),
            ("character", Value::from(self.character)),
        ])
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub(super) struct Range {
    pub(super) start: Position,
    pub(super) end: Position,
}

impl Range {
    pub(super) const fn new(start: Position, end: Position) -> Self {
        Self { start, end }
    }

    pub(super) fn decode(value: &Value) -> Option<Self> {
        let (start, end) = match value {
            Value::Object(object) => (object.get("start")?, object.get("end")?),
            Value::Array(values) if values.len() == 2 => (&values[0], &values[1]),
            _ => return None,
        };
        Some(Self::new(Position::decode(start)?, Position::decode(end)?))
    }
}

impl ToJson for Range {
    fn to_json(&self) -> Value {
        object([("start", self.start.to_json()), ("end", self.end.to_json())])
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(super) struct Location {
    pub(super) uri: Uri,
    pub(super) range: Range,
}

impl Location {
    pub(super) fn new(uri: Uri, range: Range) -> Self {
        Self { uri, range }
    }
}

impl ToJson for Location {
    fn to_json(&self) -> Value {
        object([("uri", self.uri.to_json()), ("range", self.range.to_json())])
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(super) enum NumberOrString {
    #[allow(dead_code, reason = "LSP diagnostic codes also permit integers")]
    Number(i32),
    String(String),
}

impl ToJson for NumberOrString {
    fn to_json(&self) -> Value {
        match self {
            Self::Number(number) => Value::from(*number),
            Self::String(text) => Value::String(text.clone()),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct DiagnosticSeverity(i32);

impl DiagnosticSeverity {
    pub(super) const ERROR: Self = Self(1);
    pub(super) const WARNING: Self = Self(2);
    pub(super) const INFORMATION: Self = Self(3);
}

impl ToJson for DiagnosticSeverity {
    fn to_json(&self) -> Value {
        Value::from(self.0)
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) struct Diagnostic {
    pub(super) range: Range,
    pub(super) severity: Option<DiagnosticSeverity>,
    pub(super) code: Option<NumberOrString>,
    pub(super) source: Option<String>,
    pub(super) message: String,
    pub(super) related_information: Option<Vec<DiagnosticRelatedInformation>>,
}

impl ToJson for Diagnostic {
    fn to_json(&self) -> Value {
        let mut result = Object::new();
        insert(&mut result, "range", self.range.to_json());
        if let Some(severity) = self.severity {
            insert(&mut result, "severity", severity.to_json());
        }
        if let Some(code) = &self.code {
            insert(&mut result, "code", code.to_json());
        }
        if let Some(source) = &self.source {
            insert(&mut result, "source", Value::String(source.clone()));
        }
        insert(&mut result, "message", Value::String(self.message.clone()));
        if let Some(related) = &self.related_information {
            insert(&mut result, "relatedInformation", related.to_json());
        }
        Value::Object(result)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct DiagnosticRelatedInformation {
    pub(super) location: Location,
    pub(super) message: String,
}

impl ToJson for DiagnosticRelatedInformation {
    fn to_json(&self) -> Value {
        object([
            ("location", self.location.to_json()),
            ("message", Value::String(self.message.clone())),
        ])
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct PublishDiagnosticsParams {
    pub(super) uri: Uri,
    pub(super) diagnostics: Vec<Diagnostic>,
    pub(super) version: Option<i32>,
}

impl PublishDiagnosticsParams {
    pub(super) fn new(uri: Uri, diagnostics: Vec<Diagnostic>, version: Option<i32>) -> Self {
        Self {
            uri,
            diagnostics,
            version,
        }
    }

    /// Borrow the fields of `to_json` in the codec's sorted key order.
    pub(super) fn view<R>(&self, prepare: impl FnOnce(View<'_>) -> R) -> R {
        let position = |at: Position| {
            [
                ("character", View::U32(at.character)),
                ("line", View::U32(at.line)),
            ]
        };
        let rows: Vec<_> = self
            .diagnostics
            .iter()
            .map(|item| {
                let code = match &item.code {
                    Some(NumberOrString::Number(number)) => Some(Value::from(*number)),
                    _ => None,
                };
                let severity = item.severity.map(|severity| severity.to_json());
                let related = item.related_information.as_ref().map(ToJson::to_json);
                let ends = [position(item.range.end), position(item.range.start)];
                (ends, code, related, severity)
            })
            .collect();
        let ranges: Vec<_> = rows
            .iter()
            .map(|([end, start], ..)| [("end", View::Object(end)), ("start", View::Object(start))])
            .collect();
        let mut fields = Vec::with_capacity(6 * rows.len());
        let mut ends = Vec::with_capacity(rows.len());
        for ((item, (_, code, related, severity)), range) in
            self.diagnostics.iter().zip(&rows).zip(&ranges)
        {
            let code = match &item.code {
                Some(NumberOrString::String(text)) => Some(View::String(text)),
                _ => code.as_ref().map(View::Value),
            };
            let source = item.source.as_deref().map(View::String);
            fields.extend(code.map(|value| ("code", value)));
            fields.push(("message", View::String(&item.message)));
            fields.push(("range", View::Object(range)));
            fields.extend(
                related
                    .as_ref()
                    .map(|value| ("relatedInformation", View::Value(value))),
            );
            fields.extend(
                severity
                    .as_ref()
                    .map(|value| ("severity", View::Value(value))),
            );
            fields.extend(source.map(|value| ("source", value)));
            ends.push(fields.len());
        }
        let mut start = 0;
        let diagnostics: Vec<_> = ends
            .into_iter()
            .map(|end| View::Object(&fields[std::mem::replace(&mut start, end)..end]))
            .collect();
        let version = self.version.map(Value::from);
        let params = [
            ("diagnostics", View::Array(&diagnostics)),
            ("uri", View::String(self.uri.as_str())),
            (
                "version",
                View::Value(version.as_ref().unwrap_or(&Value::Null)),
            ),
        ];
        prepare(View::Object(&params[..2 + usize::from(version.is_some())]))
    }
}

impl ToJson for PublishDiagnosticsParams {
    fn to_json(&self) -> Value {
        let mut result = Object::new();
        insert(&mut result, "uri", self.uri.to_json());
        insert(&mut result, "diagnostics", self.diagnostics.to_json());
        if let Some(version) = self.version {
            insert(&mut result, "version", Value::from(version));
        }
        Value::Object(result)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct TextDocumentItem {
    pub(super) uri: Uri,
    pub(super) language_id: String,
    pub(super) version: i32,
    pub(super) text: String,
}

impl TextDocumentItem {
    fn decode(value: Value) -> Result<Self, ParamError> {
        let [uri, language_id, version, text] = fields(
            value,
            ["uri", "languageId", "version", "text"],
            "textDocument",
        )?;
        Ok(Self {
            uri: uri_field(uri)?,
            language_id: string_field(language_id, "textDocument.languageId")?,
            version: version_field(version)?,
            text: string_field(text, "textDocument.text")?,
        })
    }
}

impl ToJson for TextDocumentItem {
    fn to_json(&self) -> Value {
        object([
            ("uri", self.uri.to_json()),
            ("languageId", Value::String(self.language_id.clone())),
            ("version", Value::from(self.version)),
            ("text", Value::String(self.text.clone())),
        ])
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct VersionedTextDocumentIdentifier {
    pub(super) uri: Uri,
    pub(super) version: i32,
}

impl VersionedTextDocumentIdentifier {
    fn decode(value: Value) -> Result<Self, ParamError> {
        let [uri, version] = fields(value, ["uri", "version"], "textDocument")?;
        Ok(Self {
            uri: uri_field(uri)?,
            version: version_field(version)?,
        })
    }
}

impl ToJson for VersionedTextDocumentIdentifier {
    fn to_json(&self) -> Value {
        object([
            ("uri", self.uri.to_json()),
            ("version", Value::from(self.version)),
        ])
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct TextDocumentIdentifier {
    pub(super) uri: Uri,
}

impl TextDocumentIdentifier {
    fn decode(value: Value) -> Result<Self, ParamError> {
        let [uri] = fields(value, ["uri"], "textDocument")?;
        Ok(Self {
            uri: uri_field(uri)?,
        })
    }
}

impl ToJson for TextDocumentIdentifier {
    fn to_json(&self) -> Value {
        object([("uri", self.uri.to_json())])
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct DidOpenTextDocumentParams {
    pub(super) text_document: TextDocumentItem,
}

impl DidOpenTextDocumentParams {
    pub(super) fn decode(value: Value) -> Result<Self, ParamError> {
        let [document] = fields(value, ["textDocument"], "didOpen parameters")?;
        Ok(Self {
            text_document: TextDocumentItem::decode(required(document, "textDocument")?)?,
        })
    }
}

impl ToJson for DidOpenTextDocumentParams {
    fn to_json(&self) -> Value {
        object([("textDocument", self.text_document.to_json())])
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct DidChangeTextDocumentParams {
    pub(super) text_document: VersionedTextDocumentIdentifier,
    pub(super) content_changes: Vec<TextDocumentContentChangeEvent>,
}

impl DidChangeTextDocumentParams {
    pub(super) fn decode(value: Value) -> Result<Self, ParamError> {
        let [document, changes] = fields(
            value,
            ["textDocument", "contentChanges"],
            "didChange parameters",
        )?;
        let text_document =
            VersionedTextDocumentIdentifier::decode(required(document, "textDocument")?)?;
        let Value::Array(changes) = required(changes, "contentChanges")? else {
            return Err(ParamError::expected("contentChanges", "an array"));
        };
        let content_changes = changes
            .into_iter()
            .map(TextDocumentContentChangeEvent::decode)
            .collect::<Result<_, _>>()?;
        Ok(Self {
            text_document,
            content_changes,
        })
    }
}

impl ToJson for DidChangeTextDocumentParams {
    fn to_json(&self) -> Value {
        object([
            ("textDocument", self.text_document.to_json()),
            ("contentChanges", self.content_changes.to_json()),
        ])
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct DidCloseTextDocumentParams {
    pub(super) text_document: TextDocumentIdentifier,
}

impl DidCloseTextDocumentParams {
    pub(super) fn decode(value: Value) -> Result<Self, ParamError> {
        let [document] = fields(value, ["textDocument"], "didClose parameters")?;
        Ok(Self {
            text_document: TextDocumentIdentifier::decode(required(document, "textDocument")?)?,
        })
    }
}

impl ToJson for DidCloseTextDocumentParams {
    fn to_json(&self) -> Value {
        object([("textDocument", self.text_document.to_json())])
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct TextDocumentContentChangeEvent {
    pub(super) range: Option<Range>,
    pub(super) range_length: Option<u32>,
    pub(super) text: String,
}

impl TextDocumentContentChangeEvent {
    fn decode(value: Value) -> Result<Self, ParamError> {
        let [range, range_length, text] = fields(
            value,
            ["range", "rangeLength", "text"],
            "contentChanges entry",
        )?;
        let range = match range {
            None | Some(Value::Null) => None,
            Some(value) => Some(
                Range::decode(&value)
                    .ok_or_else(|| ParamError::expected("contentChanges.range", "a range"))?,
            ),
        };
        let range_length = match range_length {
            None | Some(Value::Null) => None,
            Some(value) => Some(value.as_u32().ok_or_else(|| {
                ParamError::expected("contentChanges.rangeLength", "an unsigned 32-bit integer")
            })?),
        };
        Ok(Self {
            range,
            range_length,
            text: string_field(text, "contentChanges.text")?,
        })
    }
}

impl ToJson for TextDocumentContentChangeEvent {
    fn to_json(&self) -> Value {
        let mut result = Object::new();
        if let Some(range) = self.range {
            insert(&mut result, "range", range.to_json());
        }
        if let Some(range_length) = self.range_length {
            insert(&mut result, "rangeLength", Value::from(range_length));
        }
        insert(&mut result, "text", Value::String(self.text.clone()));
        Value::Object(result)
    }
}

/// A parameter decoding error without an allocated error message.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct ParamError {
    field: &'static str,
    expected: &'static str,
}

impl ParamError {
    const fn expected(field: &'static str, expected: &'static str) -> Self {
        Self { field, expected }
    }
}

impl fmt::Display for ParamError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "invalid {}: expected {}", self.field, self.expected)
    }
}

impl std::error::Error for ParamError {}

fn fields<const N: usize>(
    value: Value,
    names: [&str; N],
    context: &'static str,
) -> Result<[Option<Value>; N], ParamError> {
    match value {
        Value::Object(object) => {
            let mut values = std::array::from_fn(|_| None);
            for (name, value) in object.into_members() {
                if let Some(index) = names.iter().position(|expected| *expected == name) {
                    values[index] = Some(value);
                }
            }
            Ok(values)
        }
        Value::Array(values) if values.len() == N => {
            let mut values = values.into_iter();
            Ok(std::array::from_fn(|_| values.next()))
        }
        Value::Array(_) => Err(ParamError::expected(
            context,
            "the exact number of positional fields",
        )),
        _ => Err(ParamError::expected(
            context,
            "an object or positional array",
        )),
    }
}

fn required(value: Option<Value>, field: &'static str) -> Result<Value, ParamError> {
    value.ok_or_else(|| ParamError::expected(field, "a required field"))
}

fn string_field(value: Option<Value>, field: &'static str) -> Result<String, ParamError> {
    match required(value, field)? {
        Value::String(text) => Ok(text),
        _ => Err(ParamError::expected(field, "a string")),
    }
}

fn uri_field(value: Option<Value>) -> Result<Uri, ParamError> {
    Uri::from_string(string_field(value, "textDocument.uri")?)
        .map_err(|_| ParamError::expected("textDocument.uri", "a valid URI reference"))
}

fn version_field(value: Option<Value>) -> Result<i32, ParamError> {
    let value = required(value, "textDocument.version")?;
    let version = value.as_number().and_then(|number| {
        // The previous JSON decoder represented -0 as a floating-point value,
        // so typed integer fields rejected it just like fractional lexemes.
        if number.as_str() == "-0" {
            None
        } else {
            number.as_i32()
        }
    });
    version.ok_or_else(|| ParamError::expected("textDocument.version", "a signed 32-bit integer"))
}

fn insert(object: &mut Object, name: &str, value: Value) {
    object
        .insert(name.to_owned(), value)
        .expect("allocate LSP JSON field");
}

fn object<const N: usize>(fields: [(&str, Value); N]) -> Value {
    let mut result = Object::new();
    for (name, value) in fields {
        insert(&mut result, name, value);
    }
    Value::Object(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn borrowed_diagnostics_match_the_owned_body_and_limits() {
        let uri = Uri::from_string("file:///a%20b/main.tex".into()).unwrap();
        let range = Range::new(Position::new(0, 4), Position::new(u32::MAX, 0));
        let full = Diagnostic {
            range,
            severity: Some(DiagnosticSeverity::ERROR),
            code: Some(NumberOrString::String("L\"1".into())),
            source: Some("latech 😀".into()),
            message: "tab\tnew\nline \\ \u{1}".into(),
            related_information: Some(vec![DiagnosticRelatedInformation {
                location: Location::new(uri.clone(), range),
                message: "here".into(),
            }]),
        };
        let items = [
            Diagnostic {
                code: Some(NumberOrString::Number(-7)),
                related_information: Some(Vec::new()),
                ..full.clone()
            },
            Diagnostic::default(),
            Diagnostic {
                source: None,
                ..full.clone()
            },
            full,
        ];
        for (count, version) in [(0, None), (4, Some(-3)), (2, Some(0)), (1, None)] {
            let params = PublishDiagnosticsParams::new(uri.clone(), items[..count].into(), version);
            let owned = params.to_json();
            let body = latech_json::serialize(&owned, Default::default()).unwrap();
            let view = |limit| params.view(|view| view.serialize(limit));
            assert_eq!(view(Default::default()).unwrap(), body);
            for max_nodes in 0..120 {
                let limit = latech_json::OutputLimit {
                    max_nodes,
                    ..Default::default()
                };
                assert_eq!(view(limit), latech_json::serialize(&owned, limit));
            }
            for max_bytes in 0..=body.len() {
                let limit = latech_json::OutputLimit {
                    max_bytes,
                    ..Default::default()
                };
                assert_eq!(view(limit), latech_json::serialize(&owned, limit));
            }
        }
    }
}
