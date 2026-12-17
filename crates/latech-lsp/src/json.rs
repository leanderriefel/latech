//! Small builders for the server's owned protocol surface.
//!
//! This is deliberately not a general serialization framework. Checked input
//! decoding lives in `protocol`; these builders only construct known outputs.
use latech_json::{Object, Value, View};
use std::collections::BTreeMap;

pub(super) trait ToJson {
    fn to_json(&self) -> Value;
}

impl ToJson for Value {
    fn to_json(&self) -> Value {
        self.clone()
    }
}
impl ToJson for Object {
    fn to_json(&self) -> Value {
        self.clone().into()
    }
}
impl ToJson for str {
    fn to_json(&self) -> Value {
        self.into()
    }
}
impl ToJson for String {
    fn to_json(&self) -> Value {
        self.as_str().into()
    }
}
impl<T: ToJson + ?Sized> ToJson for &T {
    fn to_json(&self) -> Value {
        (*self).to_json()
    }
}
macro_rules! primitive {
    ($($ty:ty),*) => {$(
        impl ToJson for $ty {
            fn to_json(&self) -> Value { (*self).into() }
        }
    )*};
}
primitive!(bool, u8, u16, u32, u64, usize, i8, i16, i32, i64, isize);
impl<T: ToJson> ToJson for Option<T> {
    fn to_json(&self) -> Value {
        self.as_ref().map_or(Value::Null, ToJson::to_json)
    }
}
impl<T: ToJson> ToJson for [T] {
    fn to_json(&self) -> Value {
        Value::Array(self.iter().map(ToJson::to_json).collect())
    }
}
impl<T: ToJson> ToJson for Vec<T> {
    fn to_json(&self) -> Value {
        self.as_slice().to_json()
    }
}
impl<T: ToJson, const N: usize> ToJson for [T; N] {
    fn to_json(&self) -> Value {
        self.as_slice().to_json()
    }
}
impl<T: ToJson> ToJson for BTreeMap<String, T> {
    fn to_json(&self) -> Value {
        Value::object(
            self.iter()
                .map(|(key, value)| (key.clone(), value.to_json())),
        )
        .expect("protocol object allocation")
    }
}

macro_rules! json {
    (@object $object:ident;) => {};
    (@object $object:ident; $key:literal : { $($body:tt)* }, $($rest:tt)*) => {
        $object.insert($key.into(), json!({ $($body)* })).expect("protocol object allocation");
        json!(@object $object; $($rest)*);
    };
    (@object $object:ident; $key:literal : { $($body:tt)* }) => {
        json!(@object $object; $key: { $($body)* },);
    };
    (@object $object:ident; $key:literal : [ $($body:tt)* ], $($rest:tt)*) => {
        $object.insert($key.into(), json!([ $($body)* ])).expect("protocol object allocation");
        json!(@object $object; $($rest)*);
    };
    (@object $object:ident; $key:literal : [ $($body:tt)* ]) => {
        json!(@object $object; $key: [ $($body)* ],);
    };
    (@object $object:ident; $key:literal : null, $($rest:tt)*) => {
        $object.insert($key.into(), latech_json::Value::Null).expect("protocol object allocation");
        json!(@object $object; $($rest)*);
    };
    (@object $object:ident; $key:literal : null) => {
        json!(@object $object; $key: null,);
    };
    (@object $object:ident; $key:literal : $value:expr, $($rest:tt)*) => {
        $object.insert($key.into(), crate::json::ToJson::to_json(&$value)).expect("protocol object allocation");
        json!(@object $object; $($rest)*);
    };
    (@object $object:ident; $key:literal : $value:expr) => {
        json!(@object $object; $key: $value,);
    };
    (@array [$($values:expr,)*];) => { vec![$($values,)*] };
    (@array [$($values:expr,)*]; { $($body:tt)* }, $($rest:tt)*) => {
        json!(@array [$($values,)* json!({ $($body)* }),]; $($rest)*)
    };
    (@array [$($values:expr,)*]; { $($body:tt)* }) => {
        json!(@array [$($values,)*]; { $($body)* },)
    };
    (@array [$($values:expr,)*]; [ $($body:tt)* ], $($rest:tt)*) => {
        json!(@array [$($values,)* json!([ $($body)* ]),]; $($rest)*)
    };
    (@array [$($values:expr,)*]; [ $($body:tt)* ]) => {
        json!(@array [$($values,)*]; [ $($body)* ],)
    };
    (@array [$($values:expr,)*]; null, $($rest:tt)*) => {
        json!(@array [$($values,)* latech_json::Value::Null,]; $($rest)*)
    };
    (@array [$($values:expr,)*]; null) => { json!(@array [$($values,)*]; null,) };
    (@array [$($values:expr,)*]; $value:expr, $($rest:tt)*) => {
        json!(@array [$($values,)* crate::json::ToJson::to_json(&$value),]; $($rest)*)
    };
    (@array [$($values:expr,)*]; $value:expr) => { json!(@array [$($values,)*]; $value,) };
    (null) => { latech_json::Value::Null };
    ({ $($body:tt)* }) => {{
        let mut object = latech_json::Object::new();
        json!(@object object; $($body)*);
        latech_json::Value::Object(object)
    }};
    ([ $($body:tt)* ]) => { latech_json::Value::Array(json!(@array []; $($body)*)) };
    ($value:expr) => { crate::json::ToJson::to_json(&$value) };
}

pub(super) fn ranged_array<T, R, const N: usize>(
    source_rows: impl Iterator<Item = (T, crate::Range)>,
    max_nodes: usize,
    cancelled: &impl Fn() -> bool,
    fields: impl for<'a> Fn(&'a T, View<'a>) -> [(&'static str, View<'a>); N],
    prepare: impl FnOnce(View<'_>) -> R,
) -> R {
    let position = |p: crate::Position| {
        [
            ("character", View::U32(p.character)),
            ("line", View::U32(p.line)),
        ]
    };
    // Each range alone costs 13 nodes. Keep the first impossible row so the
    // codec still reports the exact limit error in wire order.
    let mut rows = Vec::new();
    for (item, range) in source_rows.take(max_nodes / 13 + 1) {
        if cancelled() {
            return prepare(View::Array(&[]));
        }
        rows.push((item, position(range.start), position(range.end)));
    }
    let mut ranges = Vec::with_capacity(rows.len());
    for (_, start, end) in &rows {
        if cancelled() {
            return prepare(View::Array(&[]));
        }
        ranges.push([("end", View::Object(end)), ("start", View::Object(start))]);
    }
    let mut records = Vec::with_capacity(rows.len());
    for ((item, ..), range) in rows.iter().zip(&ranges) {
        if cancelled() {
            return prepare(View::Array(&[]));
        }
        records.push(fields(item, View::Object(range)));
    }
    let mut objects = Vec::with_capacity(records.len());
    for row in &records {
        if cancelled() {
            return prepare(View::Array(&[]));
        }
        objects.push(View::Object(row));
    }
    if cancelled() {
        return prepare(View::Array(&[]));
    }
    prepare(View::Array(&objects))
}
