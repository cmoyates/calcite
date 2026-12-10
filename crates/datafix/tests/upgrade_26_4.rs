//! 26.3 (5023) chunks brought to 26.4: MoveNoiseBiomesFix, BlendingDataFix at 5122, FluidRenameFix.

use calcite_nbt::{Compound, Tag};

const DATA_VERSION_26_3: i32 = 5023;

fn compound(entries: Vec<(&str, Tag)>) -> Tag {
    let mut out = Compound::new();
    for (key, value) in entries {
        out.insert(key.to_owned(), value);
    }
    Tag::Compound(out)
}

fn string(text: &str) -> Tag {
    Tag::String(text.to_owned())
}

fn field<'a>(tag: &'a Tag, key: &str) -> Option<&'a Tag> {
    match tag {
        Tag::Compound(compound) => compound.get(key),
        _ => None,
    }
}

fn chunk_26_3(status: &str, retrogen: Option<Tag>) -> Compound {
    let biomes = compound(vec![("palette", Tag::List(vec![string("minecraft:plains")]))]);
    let section = compound(vec![("Y", Tag::Byte(0)), ("biomes", biomes)]);
    let fluid_tick = compound(vec![("i", string("minecraft:flowing_water")), ("x", Tag::Int(1))]);
    let mut entries = vec![
        ("DataVersion", Tag::Int(DATA_VERSION_26_3)),
        ("Status", string(status)),
        ("sections", Tag::List(vec![section])),
        ("fluid_ticks", Tag::List(vec![fluid_tick])),
    ];
    if let Some(retrogen) = retrogen {
        entries.push(("below_zero_retrogen", retrogen));
    }
    match compound(entries) {
        Tag::Compound(chunk) => chunk,
        _ => unreachable!(),
    }
}

fn statuses(retrogen: &Tag) -> Vec<String> {
    match field(retrogen, "statuses_to_rerun") {
        Some(Tag::List(list)) => list.iter().map(|tag| match tag {
            Tag::String(text) => text.clone(),
            other => panic!("status {other:?}"),
        }).collect(),
        other => panic!("statuses_to_rerun {other:?}"),
    }
}

#[test]
fn full_chunk_moves_biomes_and_reruns_biomes() {
    let chunk = Tag::Compound(calcite_datafix::upgrade_chunk(chunk_26_3("minecraft:full", None), "minecraft:overworld", None));
    assert_eq!(field(&chunk, "Status"), None);
    assert_eq!(field(&chunk, "status"), Some(&string("minecraft:noise_biomes")));
    let retrogen = field(&chunk, "retrogen").expect("a retrogen");
    assert_eq!(statuses(retrogen), ["minecraft:biomes"]);
    assert_eq!(field(retrogen, "target_status"), Some(&string("minecraft:full")));
    let Some(Tag::List(sections)) = field(&chunk, "sections") else { panic!("sections") };
    assert!(field(&sections[0], "biomes").is_none());
    assert!(field(&sections[0], "noise_biomes").is_some());
    let Some(Tag::List(ticks)) = field(&chunk, "fluid_ticks") else { panic!("fluid ticks") };
    assert_eq!(field(&ticks[0], "i"), Some(&string("minecraft:water")));
    let blending = field(&chunk, "blending_data").expect("overworld full chunks blend");
    assert_eq!(field(blending, "min_section"), Some(&Tag::Int(-4)));
    assert_eq!(field(blending, "max_section"), Some(&Tag::Int(20)));
}

#[test]
fn below_zero_retrogen_keeps_its_target_and_old_height() {
    let retrogen = compound(vec![("target_status", string("minecraft:full"))]);
    let chunk = Tag::Compound(calcite_datafix::upgrade_chunk(chunk_26_3("minecraft:light", Some(retrogen)), "minecraft:overworld", None));
    assert_eq!(field(&chunk, "status"), Some(&string("minecraft:noise_biomes")));
    let retrogen = field(&chunk, "retrogen").expect("a retrogen");
    assert_eq!(statuses(retrogen), ["minecraft:biomes", "minecraft:spawn", "minecraft:full"]);
    assert_eq!(field(retrogen, "has_below_zero_retrogen"), Some(&Tag::Byte(1)));
    assert!(field(&chunk, "below_zero_retrogen").is_none());
}

#[test]
fn early_chunk_only_renames_status() {
    let chunk = Tag::Compound(calcite_datafix::upgrade_chunk(chunk_26_3("minecraft:biomes", None), "minecraft:overworld", None));
    assert_eq!(field(&chunk, "status"), Some(&string("minecraft:noise_biomes")));
    assert!(field(&chunk, "retrogen").is_none());
    assert!(field(&chunk, "blending_data").is_none());
}
