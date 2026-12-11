use std::collections::BTreeMap;
use std::sync::LazyLock;

use serde::Deserialize;
use calcite_codec::json::{self, Members};

const CONTEXT: &str = include_str!("../data/context.toml");

#[derive(Deserialize)]
struct ContextSets {
    default: String,
    sets: BTreeMap<String, Vec<String>>,
}

/// A context set: its allowed parameter names and its ContextKeySet.toString.
struct Set {
    allowed: Vec<String>,
    shown: String,
}

struct Sets {
    default: String,
    sets: BTreeMap<String, Set>,
}

static SETS: LazyLock<Sets> = LazyLock::new(|| {
    let read: ContextSets = toml::from_str(CONTEXT).unwrap_or_else(|error| panic!("crates/loot/data/context.toml is broken: {error}"));
    assert!(read.sets.contains_key(&read.default), "crates/loot/data/context.toml names a default set it lacks");
    let sets = read
        .sets
        .into_iter()
        .map(|(name, params)| {
            let allowed = params.iter().map(|param| param.trim_start_matches('!').to_owned()).collect();
            let shown = params
                .iter()
                .map(|param| match param.strip_prefix('!') {
                    Some(required) => format!("!minecraft:{required}"),
                    None => format!("minecraft:{param}"),
                })
                .collect::<Vec<_>>()
                .join(", ");
            (name, Set { allowed, shown: format!("[{shown}]") })
        })
        .collect();
    Sets { default: read.default, sets }
});

pub fn default_set() -> &'static str {
    &SETS.default
}

pub fn allowed(set: &str) -> &'static [String] {
    SETS.sets.get(set).map_or(&[], |found| found.allowed.as_slice())
}

/// ContextKeySet.toString: `[!required, optional]` in builder order.
pub fn shown(set: &str) -> &'static str {
    SETS.sets.get(set).map_or("[]", |found| found.shown.as_str())
}

pub fn table_params(members: &Members) -> Box<str> {
    let named = json::get(members, "type")
        .and_then(|kind| kind.as_str())
        .and_then(|kind| calcite_data::identifier::read(kind).ok())
        .filter(|kind| SETS.sets.contains_key(kind));
    named.as_deref().unwrap_or(&SETS.default).into()
}
