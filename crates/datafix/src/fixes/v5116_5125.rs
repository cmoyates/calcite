use calcite_nbt::Tag;

use crate::fix::FixFn;
use crate::id::namespaced;
use crate::layout::Ty;
use crate::tag::{as_string, boolean, compound, get, get_mut, number_bool, remove, rename_and_fix, rename_field, set, string, text};

/// MoveNoiseBiomesFix.STATUSES_WITHOUT_BIOMES.
const STATUSES_WITHOUT_BIOMES: [&str; 4] = ["minecraft:empty", "minecraft:structure_starts", "minecraft:structure_references", "minecraft:noise_biomes"];

/// MoveNoiseBiomesFix.ALL_STATUSES.
const ALL_STATUSES: [&str; 11] = [
    "minecraft:empty",
    "minecraft:structure_starts",
    "minecraft:structure_references",
    "minecraft:noise_biomes",
    "minecraft:biomes",
    "minecraft:terrain",
    "minecraft:features",
    "minecraft:initialize_light",
    "minecraft:light",
    "minecraft:spawn",
    "minecraft:full",
];

/// BlendingDataFix.STATUSES_TO_SKIP_BLENDING (26.4).
const STATUSES_TO_SKIP_BLENDING: [&str; 5] = ["minecraft:empty", "minecraft:structure_starts", "minecraft:structure_references", "minecraft:noise_biomes", "minecraft:biomes"];

const FLUID_RENAMES: [(&str, &str); 2] = [("minecraft:flowing_water", "minecraft:water"), ("minecraft:flowing_lava", "minecraft:lava")];

pub fn register(out: &mut Vec<(u32, FixFn)>) {
    out.push((51160, |cx| cx.each(Ty::Chunk, move_noise_biomes)));
    out.push((51220, |cx| cx.each_out(Ty::Chunk, blending_data)));
    out.push((51231, |cx| {
        cx.each(Ty::FluidName, |name| {
            if let Tag::String(id) = name
                && let Some((_, new)) = FLUID_RENAMES.iter().find(|(old, _)| *old == namespaced(id))
            {
                *id = (*new).to_owned();
            }
        });
    }));
    out.push((51250, |cx| cx.each(Ty::DataComponents, default_component_sounds)));
}

/// MoveNoiseBiomesFix: section biomes become noise biomes, and chunks past noise_biomes rerun biomes.
fn move_noise_biomes(chunk: &mut Tag) {
    if let Some(Tag::List(sections)) = get_mut(chunk, "sections") {
        for section in sections.iter_mut() {
            if let Some(biomes) = remove(section, "biomes") {
                set(section, "noise_biomes", biomes);
            }
        }
    }
    rename_and_fix(chunk, "Status", "status", |status| match &status {
        Tag::String(id) if namespaced(id) == "minecraft:biomes" => string("minecraft:noise_biomes"),
        _ => status,
    });
    rename_field(chunk, "below_zero_retrogen", "retrogen");
    let status = namespaced(&as_string(get(chunk, "status"), "minecraft:empty"));
    let needs_biomes_fixing = !STATUSES_WITHOUT_BIOMES.contains(&status.as_str());
    if let Some(mut retrogen) = remove(chunk, "retrogen") {
        let target_status = namespaced(&as_string(get(&retrogen, "target_status"), "minecraft:empty"));
        let statuses_to_rerun = statuses_to_rerun(&status, &target_status, needs_biomes_fixing);
        if needs_biomes_fixing {
            set(chunk, "status", string("minecraft:noise_biomes"));
        }
        set(&mut retrogen, "statuses_to_rerun", Tag::List(statuses_to_rerun.into_iter().map(string).collect()));
        set(&mut retrogen, "has_below_zero_retrogen", boolean(true));
        set(chunk, "retrogen", retrogen);
    } else if needs_biomes_fixing {
        set(chunk, "status", string("minecraft:noise_biomes"));
        let retrogen = compound([("statuses_to_rerun", Tag::List(vec![string("minecraft:biomes")])), ("target_status", string(&status))]);
        set(chunk, "retrogen", retrogen);
    }
}

/// MoveNoiseBiomesFix.collectStatusesToRerun.
fn statuses_to_rerun(status: &str, target_status: &str, always_include_biomes: bool) -> Vec<&'static str> {
    let mut statuses = Vec::new();
    let mut collect = false;
    for rerun in ALL_STATUSES {
        if collect || always_include_biomes && rerun == "minecraft:biomes" {
            statuses.push(rerun);
        }
        if rerun == target_status {
            break;
        }
        if rerun == status {
            collect = true;
        }
    }
    statuses
}

/// BlendingDataFix (26.4, schema 5122): reads the 5116 status and retrogen keys.
fn blending_data(chunk: &mut Tag) {
    remove(chunk, "blending_data");
    let overworld = get(chunk, "__context").and_then(|context| text(get(context, "dimension"))) == Some("minecraft:overworld");
    if !overworld || get(chunk, "status").is_none() {
        return;
    }
    let skipped = |status: String| STATUSES_TO_SKIP_BLENDING.contains(&namespaced(&status).as_str());
    let range = if !skipped(as_string(get(chunk, "status"), "empty")) {
        Some((-64, 384))
    } else {
        get(chunk, "retrogen").filter(|retrogen| !skipped(as_string(get(retrogen, "target_status"), "empty"))).map(|retrogen| {
            if number_bool(get(retrogen, "has_below_zero_retrogen"), false) { (0, 256) } else { (-64, 384) }
        })
    };
    if let Some((min_y, height)) = range {
        set(chunk, "blending_data", compound([("min_section", Tag::Int(min_y >> 4)), ("max_section", Tag::Int((min_y + height) >> 4))]));
    }
}

/// DefaultComponentSoundRemainderFix: sounds that used to default now are written.
fn default_component_sounds(components: &mut Tag) {
    if let Some(equippable) = get_mut(components, "minecraft:equippable") {
        set_if_absent(equippable, "equip_sound", "minecraft:item.armor.equip_generic");
        set_if_absent(equippable, "shearing_sound", "minecraft:item.shears.snip");
    }
    if let Some(consumable) = get_mut(components, "minecraft:consumable") {
        set_if_absent(consumable, "sound", "minecraft:entity.generic.eat");
    }
}

fn set_if_absent(tag: &mut Tag, key: &str, value: &str) {
    if get(tag, key).is_none() {
        set(tag, key, string(value));
    }
}
