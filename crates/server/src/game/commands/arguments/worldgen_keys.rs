use calcite_structures::definition::{pool_names, structure_index, structure_tag, structure_tag_names, structures};
use calcite_worldgen::names::name;

use super::super::suggestions::{Builder, suggest_resources};

const STRUCTURE_REGISTRY: &str = "minecraft:worldgen/structure";
const TEMPLATE_POOL_REGISTRY: &str = "minecraft:worldgen/template_pool";

pub fn known(registry: &str) -> bool {
    registry == STRUCTURE_REGISTRY
}

pub fn known_key(registry: &str) -> bool {
    registry == STRUCTURE_REGISTRY || registry == TEMPLATE_POOL_REGISTRY
}

/// ResourceArgument / ResourceOrTagArgument lookups (26.4): structure and template pool ids now resolve at parse.
pub fn exists(registry: &str, id: &str) -> bool {
    match registry {
        STRUCTURE_REGISTRY => structure_index(id).is_some(),
        TEMPLATE_POOL_REGISTRY => calcite_worldgen::names::find(id).is_some_and(|pool| pool_names().contains(&pool)),
        _ => true,
    }
}

pub fn tag_exists(registry: &str, tag: &str) -> bool {
    registry != STRUCTURE_REGISTRY || structure_tag(tag).is_some()
}

pub fn suggest_worldgen_keys(registry: &str, tags: bool, builder: &mut Builder) {
    match registry {
        STRUCTURE_REGISTRY => {
            if tags {
                suggest_resources(structure_tag_names().iter().map(String::as_str), builder, "#");
            }
            suggest_resources(structures().iter().map(|structure| structure.name), builder, "");
        }
        TEMPLATE_POOL_REGISTRY => suggest_resources(pool_names().iter().map(|&pool| name(pool)), builder, ""),
        _ => {}
    }
}
