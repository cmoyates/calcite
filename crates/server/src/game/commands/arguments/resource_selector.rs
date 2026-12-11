use calcite_brigadier::StringReader;

use super::super::super::gametest::parse_selection;
use super::super::message::{CommandError, failure, string as string_tag};

pub const TEST_INSTANCES: &str = "minecraft:test_instance";

/// ResourceSelectorArgument.Result (26.4): the parse keeps the pattern; an empty selection fails when the command
/// reads it (selectFromRegistry), without a cursor.
#[derive(Debug, Clone, PartialEq)]
pub struct Selection {
    pattern: String,
    registry: &'static str,
    found: Vec<String>,
}

impl Selection {
    pub fn select(&self) -> Result<&[String], CommandError> {
        if self.found.is_empty() {
            return Err(failure("argument.resource_selector.not_found", vec![string_tag(&self.pattern), string_tag(self.registry)]));
        }
        Ok(&self.found)
    }
}

pub fn parse_resource_selector(reader: &mut StringReader, registry: &'static str) -> Result<Selection, CommandError> {
    let (pattern, tests) = parse_selection(reader);
    Ok(Selection { pattern, registry, found: tests.into_iter().map(|test| test.id).collect() })
}
