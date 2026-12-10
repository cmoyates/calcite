use std::fmt;

use serde::Deserialize;
use serde::de::{DeserializeSeed, Deserializer, Error, MapAccess, SeqAccess, Visitor};
use calcite_java::double_to_string;

const DETAILS: &str = "details";
/// Marks the start of Gson 2.15's message, so it can be cut back out of serde_json's error.
const DUPLICATE: &str = "\u{0}";
const DUPLICATE_END: &str = "\u{0}";
const ROOT_PATH: &str = "$";

/// Gson 2.15 JsonReader: "Duplicate key 'zone'; at path $.details.zone".
pub fn duplicate_key(error: &serde_json::Error) -> Option<String> {
    let text = error.to_string();
    let (message, _) = text.strip_prefix(DUPLICATE)?.split_once(DUPLICATE_END)?;
    Some(message.to_owned())
}

pub enum Ordered {
    Null,
    Bool(bool),
    Number(f64),
    Text(String),
    List(Vec<Ordered>),
    Map(Vec<(String, Ordered)>),
}

impl Ordered {
    pub fn into_details(self) -> Option<Ordered> {
        match self {
            Ordered::Map(entries) => entries.into_iter().find(|(name, _)| name == DETAILS).map(|(_, value)| value),
            _ => None,
        }
    }

    pub fn java_string(&self) -> String {
        match self {
            Ordered::Null => "null".to_owned(),
            Ordered::Bool(flag) => flag.to_string(),
            Ordered::Number(number) => double_to_string(*number),
            Ordered::Text(text) => text.clone(),
            Ordered::List(values) => {
                let shown: Vec<String> = values.iter().map(Ordered::java_string).collect();
                format!("[{}]", shown.join(", "))
            }
            Ordered::Map(entries) => {
                let shown: Vec<String> = entries.iter().map(|(key, value)| format!("{key}={}", value.java_string())).collect();
                format!("{{{}}}", shown.join(", "))
            }
        }
    }
}

/// Reads one value knowing its Gson path, for the duplicate key message.
struct OrderedSeed {
    path: String,
}

impl<'de> DeserializeSeed<'de> for OrderedSeed {
    type Value = Ordered;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Ordered, D::Error> {
        deserializer.deserialize_any(OrderedVisitor { path: self.path })
    }
}

struct OrderedVisitor {
    path: String,
}

impl<'de> Visitor<'de> for OrderedVisitor {
    type Value = Ordered;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("a JSON value")
    }

    fn visit_unit<E>(self) -> Result<Ordered, E> {
        Ok(Ordered::Null)
    }

    fn visit_bool<E>(self, flag: bool) -> Result<Ordered, E> {
        Ok(Ordered::Bool(flag))
    }

    fn visit_i64<E>(self, number: i64) -> Result<Ordered, E> {
        Ok(Ordered::Number(number as f64))
    }

    fn visit_u64<E>(self, number: u64) -> Result<Ordered, E> {
        Ok(Ordered::Number(number as f64))
    }

    fn visit_f64<E>(self, number: f64) -> Result<Ordered, E> {
        Ok(Ordered::Number(number))
    }

    fn visit_str<E>(self, text: &str) -> Result<Ordered, E> {
        Ok(Ordered::Text(text.to_owned()))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut sequence: A) -> Result<Ordered, A::Error> {
        let mut values = Vec::new();
        while let Some(value) = sequence.next_element_seed(OrderedSeed { path: format!("{}[{}]", self.path, values.len()) })? {
            values.push(value);
        }
        Ok(Ordered::List(values))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Ordered, A::Error> {
        let mut entries: Vec<(String, Ordered)> = Vec::new();
        while let Some(key) = map.next_key::<String>()? {
            let path = format!("{}.{key}", self.path);
            if entries.iter().any(|(name, _)| *name == key) {
                return Err(A::Error::custom(format!("{DUPLICATE}Duplicate key '{key}'; at path {path}{DUPLICATE_END}")));
            }
            let value = map.next_value_seed(OrderedSeed { path })?;
            entries.push((key, value));
        }
        Ok(Ordered::Map(entries))
    }
}

impl<'de> Deserialize<'de> for Ordered {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Ordered, D::Error> {
        OrderedSeed { path: ROOT_PATH.to_owned() }.deserialize(deserializer)
    }
}
