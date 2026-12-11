use calcite_brigadier::StringReader;

use super::super::message::{CommandError, failure_at, string as string_tag};
use super::super::suggestions::{Builder, suggest_resources};
use super::read_identifier;

const TAG_START: char = '#';

#[derive(Debug, Clone, PartialEq)]
pub enum ResourceOrTag {
    Resource(String),
    Tag(String),
}

impl ResourceOrTag {
    pub fn contains(&self, registry: &str, entries: &[&str], id: u32) -> bool {
        match self {
            ResourceOrTag::Resource(name) => entries.get(id as usize) == Some(&name.as_str()),
            ResourceOrTag::Tag(tag) => calcite_data::tags()
                .get(registry, tag)
                .is_some_and(|members| members.contains(&id)),
        }
    }
}

pub fn parse_resource_or_tag(reader: &mut StringReader, registry: &str, entries: &[&str]) -> Result<ResourceOrTag, CommandError> {
    if reader.peek() == Some(TAG_START) {
        let start = reader.cursor();
        reader.skip();
        let parsed = read_identifier(reader).and_then(|tag| {
            if calcite_data::tags().get(registry, &tag).is_some() {
                Ok(ResourceOrTag::Tag(tag))
            } else {
                Err(failure_at("argument.resource_tag.not_found", vec![string_tag(&tag), string_tag(registry)], reader))
            }
        });
        if parsed.is_err() {
            reader.set_cursor(start);
        }
        return parsed;
    }
    let id = read_identifier(reader)?;
    if !entries.contains(&id.as_str()) {
        let arguments = vec![string_tag(&id), string_tag(registry)];
        return Err(failure_at("argument.resource.not_found", arguments, reader));
    }
    Ok(ResourceOrTag::Resource(id))
}

/// ResourceOrTagArgument over a worldgen registry (26.4 locate structure): unknown ids and tags fail at parse.
pub fn parse_resource_or_tag_key(reader: &mut StringReader, registry: &str) -> Result<ResourceOrTag, CommandError> {
    if reader.peek() != Some(TAG_START) {
        let id = read_identifier(reader)?;
        if !super::worldgen_keys::exists(registry, &id) {
            return Err(failure_at("argument.resource.not_found", vec![string_tag(&id), string_tag(registry)], reader));
        }
        return Ok(ResourceOrTag::Resource(id));
    }
    let start = reader.cursor();
    reader.skip();
    let parsed = read_identifier(reader).and_then(|tag| {
        if super::worldgen_keys::tag_exists(registry, &tag) {
            Ok(ResourceOrTag::Tag(tag))
        } else {
            Err(failure_at("argument.resource_tag.not_found", vec![string_tag(&tag), string_tag(registry)], reader))
        }
    });
    if parsed.is_err() {
        reader.set_cursor(start);
    }
    parsed
}

pub fn suggest_resource_or_tag(registry: &str, entries: &[&str], builder: &mut Builder) {
    let tags = calcite_data::tags();
    suggest_resources(tags.names(registry), builder, "#");
    suggest_resources(entries.iter().copied(), builder, "");
}
