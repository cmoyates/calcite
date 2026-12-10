use calcite_data::{Block, BlockState};
use calcite_data::damage_type_ids::{FALLING_ANVIL, FALLING_BLOCK, FALLING_STALACTITE};
use calcite_java::mth::ceil_double;
use calcite_random::RandomSource;

use super::entity::Entity;
use super::falling::is_anvil;
use super::landing::{fall_on_inert, hit_ground};
use super::tick::Effect;
use crate::physics::Aabb;
use crate::world::World;
use crate::world::interaction::value;

const ANVIL: &str = "minecraft:anvil";
const CHIPPED_ANVIL: &str = "minecraft:chipped_anvil";
const DAMAGED_ANVIL: &str = "minecraft:damaged_anvil";
const FACING: &str = "facing";
const POINTED_DRIPSTONE: &str = "minecraft:pointed_dripstone";
const ICICLE: &str = "minecraft:icicle";
const SULFUR_SPIKE: &str = "minecraft:sulfur_spike";
const CRACK_BASE: f32 = 0.05;
const CRACK_PER_BLOCK: f32 = 0.05;

pub struct FallingHurt {
    pub area: Aabb,
    pub damage: f32,
    pub kind: usize,
    pub falling: u128,
}

pub struct Hurting {
    pub per_distance: f32,
    pub max: i32,
}


fn is_speleothem(block: Block) -> bool {
    matches!(block.name(), POINTED_DRIPSTONE | SULFUR_SPIKE | ICICLE)
}

fn damage_type(block: Block) -> usize {
    if is_anvil(block) {
        FALLING_ANVIL.get()
    } else if is_speleothem(block) {
        FALLING_STALACTITE.get()
    } else {
        FALLING_BLOCK.get()
    }
}

pub fn cracked(state: BlockState) -> Option<BlockState> {
    let next = match state.block().name() {
        ANVIL => CHIPPED_ANVIL,
        CHIPPED_ANVIL => DAMAGED_ANVIL,
        _ => return None,
    };
    let facing = value(state, FACING)?;
    Block::from_name(next)?.default_state().with_named(FACING, facing)
}

pub enum Crack {
    Kept,
    Into(BlockState),
    Broken,
}

pub fn land(entity: &mut Entity, (world, level): (&World, usize), state: BlockState, hurting: Option<Hurting>, effects: &mut Vec<Effect>) -> Crack {
    let Some(landing) = entity.body.take_landed() else {
        return Crack::Kept;
    };
    let block = world.block_state(level, landing.pos);
    let crack = match (fall_on_inert(entity, block, landing.distance, effects), hurting) {
        (Some(impact), Some(hurting)) => cause_fall_damage(entity, state, impact.distance, &hurting, effects),
        _ => Crack::Kept,
    };
    hit_ground(entity, world, level, block, effects);
    crack
}

fn cause_fall_damage(entity: &mut Entity, state: BlockState, distance: f64, hurting: &Hurting, effects: &mut Vec<Effect>) -> Crack {
    let blocks = ceil_double(distance - 1.0);
    if blocks < 0 {
        return Crack::Kept;
    }
    let damage = ((blocks as f32 * hurting.per_distance).floor() as i32 as f32).min(hurting.max as f32);
    effects.push(Effect::FallingHurt(Box::new(FallingHurt { area: entity.bounding_box(), damage, kind: damage_type(state.block()), falling: entity.uuid })));
    if !is_anvil(state.block()) || damage <= 0.0 || entity.random.next_float() >= CRACK_BASE + blocks as f32 * CRACK_PER_BLOCK {
        return Crack::Kept;
    }
    match cracked(state) {
        Some(next) => Crack::Into(next),
        None => Crack::Broken,
    }
}
