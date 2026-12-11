use calcite_java::json::{JsonElement, parse_strict};
use calcite_nbt::{Compound, Tag};

use crate::gson::stable_json;
use crate::schema::Ty;
use crate::engine::run;
use crate::{CURRENT, data_version};

const BOOLEAN: &str = "\u{0}bool";
const JSON_DEFAULT: i32 = 1343;

pub fn upgrade_stats_text(text: &str) -> Option<String> {
    upgrade_text(Ty::Stats, text, false)
}

pub fn upgrade_advancements_text(text: &str) -> Option<String> {
    upgrade_text(Ty::Advancements, text, true)
}

fn upgrade_text(ty: Ty, text: &str, drop_version: bool) -> Option<String> {
    let Tag::Compound(mut root) = json_to_tag(&parse_strict(text).ok()?) else { return None };
    let from = data_version(&root, JSON_DEFAULT);
    if from >= CURRENT {
        return None;
    }
    if drop_version {
        root.remove("DataVersion");
    }
    let original = Tag::Compound(root.clone());
    let mut tag = Tag::Compound(root);
    let _ = run(ty, &mut tag, from, CURRENT);
    // Vanilla fixes the JsonOps dynamic in place: JSON no fix touched keeps its member order and nulls,
    // which the NBT round trip would sort and turn into empty objects.
    if !drop_version && without_version(&tag) == without_version(&original) {
        return None;
    }
    Some(stable_json(&tag_to_json(&tag)))
}

fn without_version(tag: &Tag) -> Tag {
    let mut tag = tag.clone();
    if let Tag::Compound(root) = &mut tag {
        root.remove("DataVersion");
    }
    tag
}

fn json_to_tag(json: &JsonElement) -> Tag {
    match json {
        JsonElement::Null => Tag::Compound(Compound::new()),
        JsonElement::Bool(value) => Tag::Compound([(BOOLEAN.to_owned(), Tag::Byte(i8::from(*value)))].into_iter().collect()),
        JsonElement::Array(items) => Tag::List(items.iter().map(json_to_tag).collect()),
        JsonElement::Object(members) => Tag::Compound(members.iter().map(|(key, value)| (key.clone(), json_to_tag(value))).collect()),
        other => calcite_codec::json_nbt::convert(other),
    }
}

fn tag_to_json(tag: &Tag) -> JsonElement {
    match tag {
        Tag::Compound(compound) if compound.len() == 1 && compound.contains_key(BOOLEAN) => {
            JsonElement::Bool(compound.get(BOOLEAN).and_then(Tag::int_value).unwrap_or(0) != 0)
        }
        Tag::List(items) => JsonElement::Array(items.iter().map(tag_to_json).collect()),
        Tag::Compound(compound) => JsonElement::Object(compound.iter().map(|(key, value)| (key.to_owned(), tag_to_json(value))).collect()),
        other => calcite_codec::nbt_json::convert(other),
    }
}
