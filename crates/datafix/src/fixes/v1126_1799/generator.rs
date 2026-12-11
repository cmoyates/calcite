use calcite_nbt::{Compound, Tag};

use super::block_states::get_tag;
use super::flattening::block_id;
use crate::fix::Cx;
use crate::gson::lenient_to_nbt;
use crate::layout::Ty;
use crate::read::reread;
use crate::tables::GENERATOR_BIOMES;
use crate::tag::{get, get_mut, set, string, text};

const DEFAULT: &str = "minecraft:bedrock,2*minecraft:dirt,minecraft:grass_block;1;village";

fn to_int(text: &str, default: i32) -> i32 {
    text.parse().unwrap_or(default)
}

fn java_split(text: &str, separator: char) -> Vec<&str> {
    if !text.contains(separator) {
        return vec![text];
    }
    let mut parts: Vec<&str> = text.split(separator).collect();
    while parts.last().is_some_and(|part| part.is_empty()) {
        parts.pop();
    }
    parts
}

fn generator_is(level: &Tag, name: &str) -> bool {
    text(get(level, "generatorName")).unwrap_or("").eq_ignore_ascii_case(name)
}

fn flat_layer(layer: &str, version: i32) -> String {
    let amount: Vec<&str> = layer.splitn(2, if version < 3 { 'x' } else { '*' }).collect();
    let (height, kind) = if amount.len() == 2 { (to_int(amount[0], 0), amount[1]) } else { (1, amount[0]) };
    let parts: Vec<&str> = kind.splitn(3, ':').collect();
    let name_index = usize::from(parts[0] == "minecraft");
    let block = parts.get(name_index).copied().unwrap_or("");
    let block = if version == 3 { block_id(&format!("minecraft:{block}")) } else { to_int(block, 0) };
    let data = parts.get(name_index + 1).map_or(0, |data| to_int(data, 0));
    let name = text(get(get_tag(block << 4 | data), "Name")).unwrap_or("");
    if height == 1 { name.to_owned() } else { format!("{height}*{name}") }
}

fn flat_string(options: &str) -> String {
    if options.is_empty() {
        return DEFAULT.to_owned();
    }
    let mut parts = options.splitn(5, ';');
    let first = parts.next().unwrap_or("");
    let (version, layers) = match parts.next() {
        Some(layers) => (to_int(first, 0), layers),
        None => (0, first),
    };
    if !(0..=3).contains(&version) {
        return DEFAULT.to_owned();
    }
    let mut out = layers.split(',').map(|layer| flat_layer(layer, version)).collect::<Vec<_>>().join(",");
    for part in parts {
        out.push(';');
        out.push_str(part);
    }
    out
}

pub fn flat_generator_info(cx: &mut Cx) {
    cx.each(Ty::Level, |level| {
        if generator_is(level, "flat")
            && let Some(Tag::String(options)) = get_mut(level, "generatorOptions")
        {
            *options = flat_string(options);
        }
    });
}

fn layer_info(depth: &str) -> Option<(i32, String)> {
    let parts: Vec<&str> = depth.splitn(2, '*').collect();
    let height = if parts.len() == 2 { parts[0].parse().ok()? } else { 1 };
    Some((height, parts[parts.len() - 1].to_owned()))
}

fn layers_info(layers: &str) -> Vec<(i32, String)> {
    java_split(layers, ',').into_iter().map(layer_info).collect::<Option<Vec<_>>>().unwrap_or_default()
}

fn structure_options(structures: &str) -> Vec<(String, Compound)> {
    let mut out: Vec<(String, Compound)> = Vec::new();
    for structure in java_split(&structures.to_lowercase(), ',') {
        let separated: Vec<&str> = structure.splitn(2, '(').collect();
        if separated[0].is_empty() {
            continue;
        }
        let mut options = Compound::new();
        if let Some(rest) = separated.get(1)
            && rest.ends_with(')')
            && rest.len() > 1
        {
            for part in java_split(&rest[..rest.len() - 1], ' ') {
                if let Some((key, value)) = part.split_once('=') {
                    options.insert(key.to_owned(), string(value));
                }
            }
        }
        out.retain(|(name, _)| name != separated[0]);
        out.push((separated[0].to_owned(), options));
    }
    out
}

fn flat_options(options: &str) -> Tag {
    let mut parts = options.split(';');
    let mut biome = "minecraft:plains";
    let mut structures: Vec<(String, Compound)> = Vec::new();
    let layers = match parts.next().filter(|_| !options.is_empty()) {
        Some(layers) => {
            let layers = layers_info(layers);
            if !layers.is_empty() {
                if let Some(id) = parts.next() {
                    biome = GENERATOR_BIOMES.iter().find(|(key, _)| *key == id).map_or("minecraft:plains", |(_, biome)| *biome);
                }
                match parts.next() {
                    Some(list) => structures = structure_options(list),
                    None => structures.push(("village".to_owned(), Compound::new())),
                }
            }
            layers
        }
        None => {
            structures.push(("village".to_owned(), Compound::new()));
            vec![(1, "minecraft:bedrock".to_owned()), (2, "minecraft:dirt".to_owned()), (1, "minecraft:grass_block".to_owned())]
        }
    };
    let layers = layers
        .into_iter()
        .map(|(height, block)| {
            let mut layer = Compound::new();
            layer.insert("height".to_owned(), Tag::Int(height));
            layer.insert("block".to_owned(), Tag::String(block));
            Tag::Compound(layer)
        })
        .collect();
    let structures: Compound = structures.into_iter().map(|(name, options)| (name.to_lowercase(), Tag::Compound(options))).collect();
    let mut out = Compound::new();
    out.insert("layers".to_owned(), Tag::List(layers));
    out.insert("biome".to_owned(), string(biome));
    out.insert("structures".to_owned(), Tag::Compound(structures));
    Tag::Compound(out)
}

pub fn generator_options(cx: &mut Cx) {
    let output = cx.output();
    cx.each(Ty::Level, |level| {
        let options = text(get(level, "generatorOptions")).map(str::to_owned);
        if generator_is(level, "flat") {
            set(level, "generatorOptions", flat_options(options.as_deref().unwrap_or("")));
        } else if generator_is(level, "buffet")
            && let Some(options) = options
            && let Some(parsed) = lenient_to_nbt(&options)
        {
            set(level, "generatorOptions", parsed);
        }
        reread(output, Ty::Level, level);
    });
}
