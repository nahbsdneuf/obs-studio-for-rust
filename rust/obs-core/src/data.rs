//! Settings storage, counterpart of `obs-data.c` (`obs_data_t`).
//!
//! Source, encoder and output settings are stored as named `Value`s. The
//! layout maps directly to JSON for save/load.

use std::collections::BTreeMap;

/// A settings value.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    None,
    Bool(bool),
    Int(i64),
    Float(f64),
    String(String),
    Array(Vec<Value>),
    Object(Data),
}

impl From<bool> for Value {
    fn from(v: bool) -> Self {
        Value::Bool(v)
    }
}

impl From<i64> for Value {
    fn from(v: i64) -> Self {
        Value::Int(v)
    }
}

impl From<i32> for Value {
    fn from(v: i32) -> Self {
        Value::Int(v as i64)
    }
}

impl From<u32> for Value {
    fn from(v: u32) -> Self {
        Value::Int(v as i64)
    }
}

impl From<f64> for Value {
    fn from(v: f64) -> Self {
        Value::Float(v)
    }
}

impl From<&str> for Value {
    fn from(v: &str) -> Self {
        Value::String(v.to_string())
    }
}

impl From<String> for Value {
    fn from(v: String) -> Self {
        Value::String(v)
    }
}

/// Named settings map, counterpart of `obs_data_t`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Data {
    entries: BTreeMap<String, Value>,
}

impl Data {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(&mut self, key: &str, value: impl Into<Value>) -> &mut Self {
        self.entries.insert(key.to_string(), value.into());
        self
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.entries.get(key)
    }

    pub fn get_bool(&self, key: &str) -> Option<bool> {
        match self.get(key) {
            Some(Value::Bool(v)) => Some(*v),
            _ => None,
        }
    }

    pub fn get_int(&self, key: &str) -> Option<i64> {
        match self.get(key) {
            Some(Value::Int(v)) => Some(*v),
            Some(Value::Float(v)) => Some(*v as i64),
            _ => None,
        }
    }

    pub fn get_float(&self, key: &str) -> Option<f64> {
        match self.get(key) {
            Some(Value::Float(v)) => Some(*v),
            Some(Value::Int(v)) => Some(*v as f64),
            _ => None,
        }
    }

    pub fn get_string(&self, key: &str) -> Option<&str> {
        match self.get(key) {
            Some(Value::String(v)) => Some(v.as_str()),
            _ => None,
        }
    }

    pub fn get_array(&self, key: &str) -> Option<&[Value]> {
        match self.get(key) {
            Some(Value::Array(v)) => Some(v.as_slice()),
            _ => None,
        }
    }

    pub fn get_object(&self, key: &str) -> Option<&Data> {
        match self.get(key) {
            Some(Value::Object(v)) => Some(v),
            _ => None,
        }
    }

    pub fn has(&self, key: &str) -> bool {
        self.entries.contains_key(key)
    }

    pub fn remove(&mut self, key: &str) -> Option<Value> {
        self.entries.remove(key)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&String, &Value)> {
        self.entries.iter()
    }
}

/// Test helper: build settings inline.
#[macro_export]
macro_rules! data {
    ($($key:expr => $value:expr),* $(,)?) => {{
        #[allow(unused_mut)]
        let mut d = $crate::data::Data::new();
        $(d.set($key, $value);)*
        d
    }};
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_getters() {
        let d = data! {
            "enabled" => true,
            "count" => 42i64,
            "ratio" => 1.5f64,
            "name" => "main scene",
        };
        assert_eq!(d.get_bool("enabled"), Some(true));
        assert_eq!(d.get_int("count"), Some(42));
        assert_eq!(d.get_float("ratio"), Some(1.5));
        assert_eq!(d.get_string("name"), Some("main scene"));
        assert_eq!(d.get_int("ratio"), Some(1));
        assert_eq!(d.get_string("missing"), None);
    }

    #[test]
    fn nested_objects_and_arrays() {
        let mut inner = Data::new();
        inner.set("volume", 0.5f64);
        let mut outer = Data::new();
        outer.set("audio", Value::Object(inner));
        outer.set("items", Value::Array(vec![Value::Int(1), Value::Int(2)]));
        assert_eq!(outer.get_object("audio").unwrap().get_float("volume"), Some(0.5));
        assert_eq!(outer.get_array("items").unwrap().len(), 2);
    }
}
