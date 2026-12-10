use super::common::SOUND_EVENT;
use super::enchantment_effects::VEC3;
use super::float_providers::FLOAT_PROVIDER;
use crate::schema::{DOUBLE, Dispatch, Kinds, Schema, case, codec_float_range, list, optional, reference, required};

const UNIT: Schema = Schema::Record(&[]);
const SPEED: Schema = codec_float_range(0.0, 128.0);

static DISPENSE_SOUND: Schema = Schema::Record(&[
    required("sound", &SOUND_EVENT),
    required("volume", &FLOAT_PROVIDER),
    required("pitch", &FLOAT_PROVIDER),
]);

static TRANSFORMER: Schema = reference("minecraft:block_transformer");

/// 26.4 DispenseBehavior.DIRECT_CODEC.
pub static DISPENSE_BEHAVIOR_DIRECT: Schema = Schema::Dispatch(Dispatch {
    key: "type",
    kinds: Kinds::Registry("minecraft:dispense_behavior_type"),
    cases: &[
        case("minecraft:brush_armadillo", &UNIT),
        case("minecraft:charge_respawn_anchor", &UNIT),
        case("minecraft:convert_to_mud", &UNIT),
        case("minecraft:drop_item", &UNIT),
        case("minecraft:empty_bucket", &UNIT),
        case("minecraft:equip", &UNIT),
        case("minecraft:equip_chest", &UNIT),
        case("minecraft:equip_sulfur_cube", &UNIT),
        case("minecraft:fill_bottle", &UNIT),
        case("minecraft:fill_bucket", &UNIT),
        case("minecraft:grow_plant", &UNIT),
        case("minecraft:ignite", &UNIT),
        case("minecraft:insert_into_container", &UNIT),
        case("minecraft:place_armor_stand", &UNIT),
        case("minecraft:place_boat", &UNIT),
        case("minecraft:place_minecart", &UNIT),
        case("minecraft:place_block", &UNIT),
        case("minecraft:shear", &UNIT),
        case(
            "minecraft:shoot_projectile",
            &Schema::Record(&[
                required("offset", &VEC3),
                required("scale", &DOUBLE),
                required("uncertainty", &SPEED),
                required("power", &SPEED),
                optional("sound", &DISPENSE_SOUND),
            ]),
        ),
        case("minecraft:spawn_golem_from_carved_pumpkin", &UNIT),
        case("minecraft:spawn_mob", &UNIT),
        case("minecraft:spawn_tnt", &UNIT),
        case("minecraft:spawn_wither_from_wither_skeleton_skull", &UNIT),
        case("minecraft:transform_block", &Schema::Record(&[required("transformer", &TRANSFORMER)])),
    ],
});

/// DispenseBehavior.LIST_CODEC: a dispense_behavior registry entry.
pub static DISPENSE_BEHAVIOR: Schema = list(&DISPENSE_BEHAVIOR_DIRECT);
