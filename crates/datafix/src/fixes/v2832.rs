use std::collections::HashSet;

use calcite_nbt::Tag;

use crate::fix::FixFn;
use crate::fixes::shared::{field_shape, typed_value};
use crate::layout::{Schema, Shape, Ty};
use crate::read::reread;
use crate::tables::{BLOCKS_BEFORE_FEATURE_STATUS, LEGACY_BIOMES_BY_ID, OLD_HEIGHTMAP_TYPES, STATUS_IS_OR_AFTER_NOISE, STATUS_IS_OR_AFTER_SURFACE};
use crate::tag::{as_string, boolean, compound, get, get_mut, ints, list_of, longs, number_bool, number_int, remove, set, string, text, update};

const AIR: &str = "minecraft:air";
const PLAINS: &str = "minecraft:plains";

pub fn register(out: &mut Vec<(u32, FixFn)>) {
    out.push((28320, |cx| {
        let output = cx.output();
        cx.each(Ty::WorldGenSettings, |settings| height_and_biome_settings(output, settings));
    }));
    out.push((28320, |cx| {
        let input = cx.input();
        cx.each(Ty::Chunk, |chunk| height_and_biome(input, chunk));
    }));
}

fn height_and_biome_settings(output: &Schema, settings: &mut Tag) {
    let flag = remove(settings, "has_increased_height_already");
    let was_experimental = flag.is_none();
    let was_increased = number_bool(flag.as_ref(), true);
    if let Some(generator) = get_mut(settings, "dimensions").and_then(|dimensions| get_mut(dimensions, "minecraft:overworld")).and_then(|overworld| get_mut(overworld, "generator")) {
        match as_string(get(generator, "type"), "").as_str() {
            "minecraft:noise" => {
                let mut large_biomes = false;
                update(generator, "biome_source", |source| {
                    let kind = as_string(get(&source, "type"), "");
                    if kind == "minecraft:vanilla_layered" || (was_experimental && kind == "minecraft:multi_noise") {
                        large_biomes = number_bool(get(&source, "large_biomes"), false);
                        compound([("preset", string("minecraft:overworld")), ("type", string("minecraft:multi_noise"))])
                    } else {
                        source
                    }
                });
                if large_biomes {
                    update(generator, "settings", |settings| if text(Some(&settings)) == Some("minecraft:overworld") { string("minecraft:large_biomes") } else { settings });
                }
            }
            "minecraft:flat" if !was_increased => {
                if let Some(settings) = get_mut(generator, "settings") {
                    update(settings, "layers", |layers| {
                        let air = compound([("height", Tag::Int(64)), ("block", string(AIR))]);
                        Tag::List(std::iter::once(air).chain(list_of(Some(&layers))).collect())
                    });
                }
            }
            _ => {}
        }
    }
    reread(output, Ty::WorldGenSettings, settings);
}

fn height_and_biome(input: &Schema, chunk: &mut Tag) {
    let context = get(chunk, "__context");
    let dimension = as_string(context.and_then(|context| get(context, "dimension")), "");
    let generator = as_string(context.and_then(|context| get(context, "generator")), "");
    let overworld = dimension == "minecraft:overworld";
    let chunk_shape = Shape::Ref(Ty::Chunk);
    let Some(level_shape) = field_shape(input, &chunk_shape, "Level") else { return };
    let Some(level) = get_mut(chunk, "Level") else { return };
    let min_section = if overworld { -4 } else { 0 };
    let (biomes, was_increased) = biome_containers(level, overworld, min_section);
    let air = compound([("palette", Tag::List(vec![compound([("Name", string(AIR))])]))]);
    let mut blocks = HashSet::new();
    let mut bedrock = None;
    if typed_value(input, level_shape, level, "Sections").is_some()
        && let Some(sections) = remove(level, "Sections")
    {
        let mut done = HashSet::new();
        let mut out = Vec::new();
        for mut section in list_of(Some(&sections)) {
            let y = number_int(get(&section, "Y"), 0);
            let container = match get(&section, "Palette") {
                Some(palette) => {
                    blocks.extend(list_of(Some(palette)).iter().map(|state| as_string(get(state, "Name"), AIR)));
                    get(&section, "BlockStates").map(|states| optimized_container(palette, states))
                }
                None => None,
            }
            .unwrap_or_else(|| air.clone());
            if let Some(container) = usize::try_from(y - min_section).ok().and_then(|index| biomes.get(index)) {
                set(&mut section, "biomes", container.clone());
            }
            done.insert(y);
            if number_int(get(&section, "Y"), i32::MAX) == 0 {
                bedrock = Some(PalettedContainer::of(&container));
            }
            set(&mut section, "block_states", container);
            remove(&mut section, "Palette");
            remove(&mut section, "BlockStates");
            out.push(section);
        }
        for (index, container) in biomes.iter().enumerate() {
            let y = index as i32 + min_section;
            if done.insert(y) {
                out.push(compound([("Y", Tag::Int(y)), ("block_states", air.clone()), ("biomes", container.clone())]));
            }
        }
        set(level, "Sections", Tag::List(out));
    }
    if overworld {
        predict_status(level, &mut blocks);
    }
    update_chunk_tag(level, overworld, was_increased, generator == "minecraft:noise", bedrock);
}

fn predict_status(level: &mut Tag, blocks: &mut HashSet<String>) {
    update(level, "Status", |status| {
        let current = as_string(Some(&status), "empty");
        if STATUS_IS_OR_AFTER_SURFACE.contains(&current.as_str()) {
            return status;
        }
        blocks.remove(AIR);
        let non_air = !blocks.is_empty();
        blocks.retain(|block| !BLOCKS_BEFORE_FEATURE_STATUS.contains(&block.as_str()));
        if !blocks.is_empty() {
            string("liquid_carvers")
        } else if current == "noise" || non_air {
            string("noise")
        } else if current == "biomes" {
            string("structure_references")
        } else {
            status
        }
    });
}

fn biome_containers(level: &Tag, overworld: bool, min_section: i32) -> (Vec<Tag>, bool) {
    let count = if overworld { 24 } else { 16 };
    let old = ints(get(level, "Biomes"));
    let biome = |index: usize| old[index] & 0xff;
    match old.len() {
        1536 => ((0..count).map(|section| biome_container(|i| biome(section * 64 + i))).collect(), true),
        1024 => {
            let mut containers = vec![Tag::Byte(0); count];
            for section in 0..16 {
                containers[(section as i32 - min_section) as usize] = biome_container(|i| biome(section * 64 + i));
            }
            if overworld {
                let below = biome_container(|i| biome(i % 16));
                let above = biome_container(|i| biome(i % 16 + 1008));
                containers[..4].fill(below);
                containers[20..].fill(above);
            }
            (containers, false)
        }
        _ => (vec![compound([("palette", Tag::List(vec![string(PLAINS)]))]); count], false),
    }
}

fn biome_container(source: impl Fn(usize) -> i32) -> Tag {
    let mut ids: Vec<i32> = Vec::new();
    for i in 0..64 {
        let id = source(i);
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    let names = ids.iter().map(|id| string(LEGACY_BIOMES_BY_ID.iter().find(|(known, _)| known == id).map_or(PLAINS, |(_, name)| name))).collect();
    let palette = Tag::List(names);
    let bits = ceillog2(ids.len());
    if bits == 0 {
        return compound([("palette", palette)]);
    }
    let per_long = 64 / bits as usize;
    let mut storage = vec![0i64; 64usize.div_ceil(per_long)];
    let (mut cell, mut bit) = (0, 0);
    for i in 0..64 {
        let index = ids.iter().position(|id| *id == source(i)).unwrap_or(0) as i64;
        storage[cell] |= index << bit;
        bit += bits;
        if bit + bits > 64 {
            cell += 1;
            bit = 0;
        }
    }
    compound([("palette", palette), ("data", Tag::LongArray(storage))])
}

fn optimized_container(palette: &Tag, data: &Tag) -> Tag {
    let mut entries = list_of(Some(palette));
    if entries.len() == 1 {
        return compound([("palette", palette.clone())]);
    }
    let estimated = longs(data).len() as i64 * 64 / 4096;
    let palette = if estimated <= i64::from(ceillog2(entries.len())) {
        palette.clone()
    } else {
        let minimum = 1i32.wrapping_shl((estimated - 1) as u32).wrapping_add(1);
        for _ in entries.len() as i32..minimum {
            entries.push(compound([("Name", string(AIR))]));
        }
        Tag::List(entries)
    };
    compound([("palette", palette), ("data", data.clone())])
}

pub fn ceillog2(input: usize) -> i32 {
    if input == 0 { 0 } else { (calcite_math::log(input as f64) / calcite_math::log(2.0)).ceil() as i32 }
}

pub struct PalettedContainer {
    palette: Vec<Tag>,
    data: Vec<i64>,
}

impl PalettedContainer {
    pub fn new(palette: Vec<Tag>, data: Vec<i64>) -> PalettedContainer {
        PalettedContainer { palette, data }
    }

    fn of(container: &Tag) -> PalettedContainer {
        PalettedContainer::new(list_of(get(container, "palette")), get(container, "data").map(longs).unwrap_or_default())
    }

    pub fn get(&self, x: usize, y: usize, z: usize) -> Option<&Tag> {
        match self.palette.len() {
            0 => None,
            1 => self.palette.first(),
            count => {
                let bits = ceillog2(count).max(4) as usize;
                let per_long = 64 / bits;
                let index = (y << 4 | z) << 4 | x;
                let cell = index / per_long;
                let value = *self.data.get(cell)?;
                let shift = (index - cell * per_long) * bits;
                let entry = (value >> shift & ((1i64 << bits) - 1)) as usize;
                self.palette.get(entry)
            }
        }
    }
}

fn update_chunk_tag(level: &mut Tag, overworld: bool, was_increased: bool, blends: bool, bedrock: Option<PalettedContainer>) {
    remove(level, "Biomes");
    if !overworld {
        carving_masks(level, 16, 0);
        return;
    }
    if was_increased {
        carving_masks(level, 24, 0);
        return;
    }
    update(level, "Heightmaps", |mut heightmaps| {
        for kind in OLD_HEIGHTMAP_TYPES {
            update(&mut heightmaps, kind, |heights| Tag::LongArray(longs(&heights).into_iter().map(raised_heights).collect()));
        }
        heightmaps
    });
    for key in ["LiquidsToBeTicked", "PostProcessing", "ToBeTicked"] {
        pad_sections(level, key);
    }
    carving_masks(level, 24, 4);
    update(level, "UpgradeData", |mut upgrade| {
        update(&mut upgrade, "Indices", shifted_indices);
        upgrade
    });
    if !blends {
        return;
    }
    let Some(status) = get(level, "Status").cloned() else { return };
    let last = as_string(Some(&status), "");
    if last == "empty" {
        return;
    }
    set(level, "blending_data", compound([("old_noise", boolean(STATUS_IS_OR_AFTER_NOISE.contains(&last.as_str())))]));
    let Some(container) = bedrock else { return };
    let mut missing = [0u64; 4];
    let mut any_bedrock = last == "noise";
    for z in 0..16 {
        for x in 0..16 {
            let name = container.get(x, 0, z).map(|state| as_string(get(state, "Name"), ""));
            if name.as_deref() == Some(AIR) {
                missing[(z * 16 + x) / 64] |= 1 << ((z * 16 + x) % 64);
            }
            any_bedrock |= name.as_deref() == Some("minecraft:bedrock");
        }
    }
    let cardinality: u32 = missing.iter().map(|word| word.count_ones()).sum();
    if any_bedrock && cardinality != 256 {
        let target = if last == "full" { string("heightmaps") } else { status };
        let used = missing.iter().rposition(|word| *word != 0).map_or(0, |last| last + 1);
        let words = missing[..used].iter().map(|word| *word as i64).collect();
        set(level, "below_zero_retrogen", compound([("target_status", target), ("missing_bedrock", Tag::LongArray(words))]));
        set(level, "Status", string("empty"));
    }
    set(level, "isLightOn", boolean(false));
}

fn raised_heights(value: i64) -> i64 {
    let mut raised = 0;
    let mut bit = 0;
    while bit + 9 <= 64 {
        let old = value >> bit & 511;
        let new = if old == 0 { 0 } else { (old + 64).min(511) };
        raised |= new << bit;
        bit += 9;
    }
    raised
}

fn pad_sections(level: &mut Tag, key: &str) {
    let mut list = list_of(get(level, key));
    if list.len() == 24 {
        return;
    }
    for _ in 0..4 {
        list.insert(0, Tag::List(Vec::new()));
        list.push(Tag::List(Vec::new()));
    }
    set(level, key, Tag::List(list));
}

fn carving_masks(level: &mut Tag, sections: usize, below: usize) {
    let masks = match get(level, "CarvingMasks") {
        None => Tag::Compound(Default::default()),
        Some(Tag::Compound(masks)) => Tag::Compound(masks.iter().map(|(step, mask)| (step.to_owned(), widened_mask(mask, sections, below))).collect()),
        Some(other) => other.clone(),
    };
    set(level, "CarvingMasks", masks);
}

fn widened_mask(mask: &Tag, sections: usize, below: usize) -> Tag {
    let bytes: Vec<u8> = match mask {
        Tag::ByteArray(bytes) => bytes.iter().map(|byte| *byte as u8).collect(),
        other => match crate::tag::stream(other) {
            Some(items) if items.iter().all(crate::tag::is_number) => items.iter().map(|item| crate::tag::number_byte(Some(item), 0) as u8).collect(),
            _ => Vec::new(),
        },
    };
    let mut old: Vec<i64> = bytes.chunks(8).map(|chunk| chunk.iter().rev().fold(0u64, |word, byte| word << 8 | u64::from(*byte)) as i64).collect();
    while old.last() == Some(&0) {
        old.pop();
    }
    let mut new = vec![0i64; 64 * sections];
    let start = 64 * below;
    let end = (start + old.len()).min(new.len());
    new[start..end].copy_from_slice(&old[..end - start]);
    Tag::LongArray(new)
}

fn shifted_indices(indices: Tag) -> Tag {
    let mut shifted = calcite_nbt::Compound::new();
    if let Tag::Compound(entries) = &indices {
        for (index, data) in entries.iter_java_order() {
            if let Ok(index) = index.parse::<i32>() {
                shifted.insert(index.wrapping_add(4).to_string(), data.clone());
            }
        }
    }
    Tag::Compound(shifted)
}
