//! Ordered request objects: one tree drives both the JSON body and `TEXT_TO_SIGN`,
//! so the two can never disagree.

use serde_json::{Map, Value as Json};

#[derive(Debug, Clone)]
pub(crate) enum Value {
    Str(String),
    Int(i64),
    Bool(bool),
    Object(Object),
    List(Vec<Object>),
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Object(pub(crate) Vec<(&'static str, Value)>);

impl Object {
    pub(crate) fn push(&mut self, key: &'static str, value: Value) -> &mut Self {
        self.0.push((key, value));
        self
    }

    pub(crate) fn str(&mut self, key: &'static str, value: impl Into<String>) -> &mut Self {
        self.push(key, Value::Str(value.into()))
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn flatten(&self, out: &mut Vec<String>) {
        for (_, value) in &self.0 {
            match value {
                Value::Str(s) => out.push(s.clone()),
                Value::Int(i) => out.push(i.to_string()),
                Value::Bool(b) => out.push(b.to_string()),
                Value::Object(o) => o.flatten(out),
                Value::List(items) => items.iter().for_each(|o| o.flatten(out)),
            }
        }
    }

    pub(crate) fn text_to_sign(&self) -> String {
        let mut parts = Vec::new();
        self.flatten(&mut parts);
        crate::crypto::text_to_sign(&parts)
    }

    pub(crate) fn to_json(&self) -> Json {
        let mut map = Map::new();
        for (key, value) in &self.0 {
            let json = match value {
                Value::Str(s) => Json::from(s.as_str()),
                Value::Int(i) => Json::from(*i),
                Value::Bool(b) => Json::from(*b),
                Value::Object(o) => o.to_json(),
                Value::List(items) => Json::Array(items.iter().map(Object::to_json).collect()),
            };
            map.insert((*key).to_owned(), json);
        }
        Json::Object(map)
    }
}
