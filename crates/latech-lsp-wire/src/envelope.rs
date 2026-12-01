use latech_json::{JsonError, Limits, Object, OutputLimit, Value};
use std::fmt;

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub enum RequestId {
    Number(i32),
    String(String),
}

impl RequestId {
    pub fn from_value(value: &Value) -> Option<Self> {
        match value {
            Value::Number(number) => number.as_i32().map(Self::Number),
            Value::String(text) => Some(Self::String(text.clone())),
            _ => None,
        }
    }

    pub fn into_value(self) -> Value {
        match self {
            Self::Number(value) => value.into(),
            Self::String(value) => value.into(),
        }
    }
}

impl From<i32> for RequestId {
    fn from(value: i32) -> Self {
        Self::Number(value)
    }
}

impl From<String> for RequestId {
    fn from(value: String) -> Self {
        Self::String(value)
    }
}

impl fmt::Display for RequestId {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Number(value) => value.fmt(out),
            Self::String(value) => write!(out, "{value:?}"),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Request {
    pub id: RequestId,
    pub method: String,
    /// Null represents absent parameters and is omitted on output.
    pub params: Value,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Notification {
    pub method: String,
    /// Null represents absent parameters and is omitted on output.
    pub params: Value,
}

impl Notification {
    pub fn new(method: String, params: Value) -> Self {
        Self { method, params }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResponseError {
    pub code: i32,
    pub message: String,
    pub data: Option<Value>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Response {
    /// None is the null ID reserved for errors without a recoverable request ID.
    pub id: Option<RequestId>,
    pub result: Result<Value, ResponseError>,
}

impl Response {
    pub fn new_ok(id: RequestId, result: Value) -> Self {
        Self {
            id: Some(id),
            result: Ok(result),
        }
    }

    pub fn new_err(id: RequestId, code: i32, message: String) -> Self {
        Self::error(Some(id), code, message)
    }

    pub fn error(id: Option<RequestId>, code: i32, message: String) -> Self {
        Self {
            id,
            result: Err(ResponseError {
                code,
                message,
                data: None,
            }),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Message {
    Request(Request),
    Response(Response),
    Notification(Notification),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(i32)]
pub enum ErrorCode {
    ParseError = -32700,
    InvalidRequest = -32600,
    MethodNotFound = -32601,
    InvalidParams = -32602,
    InternalError = -32603,
    ServerNotInitialized = -32002,
    RequestCanceled = -32800,
    ContentModified = -32801,
    RequestFailed = -32803,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DecodeOptions {
    pub json: Limits,
    pub max_id_bytes: usize,
    pub max_method_bytes: usize,
    /// Explicit compatibility for clients which send null for absent params.
    /// Strict JSON-RPC/LSP structured-parameter validation is the default.
    pub allow_null_params: bool,
}

impl Default for DecodeOptions {
    fn default() -> Self {
        Self {
            json: Limits::default(),
            max_id_bytes: 4096,
            max_method_bytes: 4096,
            allow_null_params: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProtocolErrorKind {
    Json(JsonError),
    Envelope,
    Version,
    Id,
    Method,
    Params,
    Response,
    ErrorObject,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProtocolError {
    pub kind: ProtocolErrorKind,
    pub id: Option<RequestId>,
    /// False for recognized no-ID method envelopes and response candidates.
    /// Invalid response envelopes must not create response loops.
    pub respond: bool,
}

impl ProtocolError {
    pub fn into_response(self) -> Option<Response> {
        if !self.respond {
            return None;
        }
        let code = match self.kind {
            ProtocolErrorKind::Json(error) if error.is_limit() => ErrorCode::InvalidRequest,
            ProtocolErrorKind::Json(JsonError {
                kind: latech_json::JsonErrorKind::AllocationFailed,
                ..
            }) => ErrorCode::InternalError,
            ProtocolErrorKind::Json(_) => ErrorCode::ParseError,
            _ => ErrorCode::InvalidRequest,
        };
        let message = self.to_string();
        Some(Response::error(self.id, code as i32, message))
    }
}

impl fmt::Display for ProtocolError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "invalid LSP JSON-RPC message: {:?}", self.kind)
    }
}

impl std::error::Error for ProtocolError {}

fn structured(value: &Value, allow_null: bool) -> bool {
    matches!(value, Value::Array(_) | Value::Object(_)) || (allow_null && value.is_null())
}

/// Validates one LSP envelope. Duplicate JSON names follow the codec's explicit
/// last-occurrence policy. Null, fractional/exponent and out-of-i32 request IDs
/// are rejected, never rounded. Invalid requests retain a valid recoverable ID.
/// Harmless extension members are ignored; contradictory reserved fields fail.
pub fn decode(bytes: &[u8], options: DecodeOptions) -> Result<Message, ProtocolError> {
    let value = latech_json::parse(bytes, options.json).map_err(|error| ProtocolError {
        kind: ProtocolErrorKind::Json(error),
        id: None,
        respond: true,
    })?;
    let Some(object) = value.as_object() else {
        return Err(ProtocolError {
            kind: ProtocolErrorKind::Envelope,
            id: None,
            respond: true,
        });
    };
    let id = object.get("id").and_then(|value| match value {
        Value::String(text) if text.len() > options.max_id_bytes => None,
        _ => RequestId::from_value(value),
    });
    let is_method = object.get("method").and_then(Value::as_str).is_some();
    // A recognizable notification has the required version/method and no ID
    // or contradictory response fields. Bad params still receive no reply;
    // malformed no-ID objects lacking this request shape are invalid requests.
    let notification = is_method
        && !object.contains_key("id")
        && object.get("jsonrpc").and_then(Value::as_str) == Some("2.0")
        && !object.contains_key("result")
        && !object.contains_key("error");
    let response = !object.contains_key("method")
        && (object.contains_key("result") || object.contains_key("error"));
    let failure = |kind| ProtocolError {
        kind,
        id: id.clone(),
        respond: !notification && !response,
    };
    if object.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Err(failure(ProtocolErrorKind::Version));
    }
    if object.contains_key("method") {
        if object.contains_key("result") || object.contains_key("error") {
            return Err(failure(ProtocolErrorKind::Envelope));
        }
        let Some(method) = object.get("method").and_then(Value::as_str) else {
            return Err(failure(ProtocolErrorKind::Method));
        };
        if method.len() > options.max_method_bytes {
            return Err(failure(ProtocolErrorKind::Method));
        }
        if object
            .get("params")
            .is_some_and(|value| !structured(value, options.allow_null_params))
        {
            return Err(failure(ProtocolErrorKind::Params));
        }
        if object.contains_key("id") && id.is_none() {
            return Err(failure(ProtocolErrorKind::Id));
        }
        let mut method = String::new();
        let mut params = Value::Null;
        if let Value::Object(object) = value {
            for (name, value) in object.into_members() {
                match (name.as_str(), value) {
                    ("method", Value::String(value)) => method = value,
                    ("params", value) => params = value,
                    _ => {}
                }
            }
        }
        return Ok(match id {
            Some(id) => Message::Request(Request { id, method, params }),
            None => Message::Notification(Notification { method, params }),
        });
    }
    if object.contains_key("params") {
        return Err(failure(ProtocolErrorKind::Envelope));
    }
    if !object.contains_key("id") || (id.is_none() && object.get("id") != Some(&Value::Null)) {
        return Err(failure(ProtocolErrorKind::Id));
    }
    if object.contains_key("result") == object.contains_key("error") {
        return Err(failure(ProtocolErrorKind::Response));
    }
    if object.contains_key("result") && id.is_none() {
        return Err(failure(ProtocolErrorKind::Id));
    }
    if let Some(error) = object.get("error") {
        let Some(error) = error.as_object() else {
            return Err(failure(ProtocolErrorKind::ErrorObject));
        };
        if error.get("code").and_then(Value::as_i32).is_none()
            || error.get("message").and_then(Value::as_str).is_none()
        {
            return Err(failure(ProtocolErrorKind::ErrorObject));
        }
    }
    let mut result = Ok(Value::Null);
    if let Value::Object(object) = value {
        for (name, value) in object.into_members() {
            if name == "result" {
                result = Ok(value);
            } else if name == "error" {
                let mut code = None;
                let mut message = None;
                let mut data = None;
                if let Value::Object(object) = value {
                    for (name, value) in object.into_members() {
                        match (name.as_str(), value) {
                            ("code", value) => code = value.as_i32(),
                            ("message", Value::String(value)) => message = Some(value),
                            ("data", value) => data = Some(value),
                            _ => {}
                        }
                    }
                }
                let code = code.ok_or_else(|| failure(ProtocolErrorKind::ErrorObject))?;
                let message = message.ok_or_else(|| failure(ProtocolErrorKind::ErrorObject))?;
                result = Err(ResponseError {
                    code,
                    message,
                    data,
                });
            }
        }
    }
    Ok(Message::Response(Response { id, result }))
}

#[derive(Debug)]
pub enum EncodeError {
    Json(JsonError),
    Params,
    NullSuccessId,
}

impl fmt::Display for EncodeError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "could not encode LSP message: {self:?}")
    }
}
impl std::error::Error for EncodeError {}
impl From<JsonError> for EncodeError {
    fn from(value: JsonError) -> Self {
        Self::Json(value)
    }
}

/// Consumes the message so result/params trees need not be cloned for writing.
pub fn encode(message: Message, limit: OutputLimit) -> Result<Vec<u8>, EncodeError> {
    let mut fields = Object::new();
    fields.insert("jsonrpc".into(), "2.0".into())?;
    match message {
        Message::Request(request) => {
            if !structured(&request.params, true) {
                return Err(EncodeError::Params);
            }
            fields.insert("id".into(), request.id.into_value())?;
            fields.insert("method".into(), request.method.into())?;
            if !request.params.is_null() {
                fields.insert("params".into(), request.params)?;
            }
        }
        Message::Notification(notification) => {
            if !structured(&notification.params, true) {
                return Err(EncodeError::Params);
            }
            fields.insert("method".into(), notification.method.into())?;
            if !notification.params.is_null() {
                fields.insert("params".into(), notification.params)?;
            }
        }
        Message::Response(response) => {
            fields.insert(
                "id".into(),
                response.id.map_or(Value::Null, RequestId::into_value),
            )?;
            match response.result {
                Ok(value) => {
                    if fields.get("id").is_some_and(Value::is_null) {
                        return Err(EncodeError::NullSuccessId);
                    }
                    fields.insert("result".into(), value)?;
                }
                Err(error) => {
                    let mut value = Object::new();
                    value.insert("code".into(), error.code.into())?;
                    value.insert("message".into(), error.message.into())?;
                    if let Some(data) = error.data {
                        value.insert("data".into(), data)?;
                    }
                    fields.insert("error".into(), value.into())?;
                }
            }
        }
    }
    Ok(latech_json::serialize(&fields.into(), limit)?)
}
