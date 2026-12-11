use calcite_data::{BlockState, TagSet};

use crate::tuning::tuning;

const BLOCK_REGISTRY: &str = "minecraft:block";

/// Entity.onInsideBlock (26.4): blocks in #fall_damage_resetting reset the fall of an entity whose centre passes
/// through them.
pub fn resets_fall(state: BlockState, tags: &TagSet) -> bool {
    tags.get(BLOCK_REGISTRY, &tuning().fall_damage_resetting)
        .is_some_and(|blocks| blocks.contains(&u32::from(state.block().id())))
}

/// ServerPlayer.isFallDamageResettingPortal: end portals and gateways, and nether portals while
/// players_nether_portal_default_delay is 0.
pub fn fall_resetting_portal(state: BlockState, instant_nether_portals: bool) -> bool {
    let tuning = tuning();
    let block = state.block();
    tuning.end_portals.contains(&block) || instant_nether_portals && block == tuning.nether_portal
}
