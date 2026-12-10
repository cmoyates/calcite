use crate::world::block_entities::ReleaseStatus;
use std::sync::LazyLock;

use super::super::game_events::{BLOCK_CHANGE, Context};
use calcite_data::waxed_block;
use calcite_items::ItemStack;

use super::super::Level;
use crate::game::enchanted_conditions::tool_checks;
use super::super::blocks::{UPDATE_ALL, named, sound_event};
use super::super::interaction::value;
use super::Source;
use super::behaviors::Done;
use super::fluids::full_hive;

const HARVEST: &str = "minecraft:harvest/beehive";
const CHARGES: &str = "charges";
const MAX_CHARGES: &str = "4";
const WAX_ON_EVENT: i32 = 3003;

const SHEAR: &str = "minecraft:shear";
static RESPAWN_ANCHOR: LazyLock<calcite_data::Block> = LazyLock::new(|| named("minecraft:respawn_anchor"));
static SHEAR_SOUND: LazyLock<u32> = LazyLock::new(|| sound_event("minecraft:block.beehive.shear"));
static WAX_ON_SOUND: LazyLock<u32> = LazyLock::new(|| sound_event("minecraft:item.honeycomb.wax_on"));

pub(super) enum Sheared {
    Hive(Done),
    Elsewhere(ItemStack),
}

impl Level {
    /// ChargeRespawnAnchorDispenseBehavior: `Err` hands glowstone on to equip_sulfur_cube, drop_item.
    pub(super) fn dispense_glowstone(&mut self, source: Source, mut stack: ItemStack) -> Result<Done, ItemStack> {
        let target = source.target();
        let state = self.block(target);
        if state.block() != *RESPAWN_ANCHOR {
            return Err(stack);
        }
        if value(state, CHARGES) == Some(MAX_CHARGES) {
            return Ok(Done::stopped(stack));
        }
        self.charge_anchor(state, target, None);
        stack.count -= 1;
        Ok(Done::ok(stack))
    }

    pub(super) fn dispense_shears(&mut self, source: Source, mut stack: ItemStack) -> Sheared {
        let target = source.target();
        let state = self.block(target);
        if !full_hive(state) {
            return Sheared::Elsewhere(stack);
        }
        self.play_sound(*SHEAR_SOUND, target, 1.0, 1.0);
        for drop in self.interact_loot(HARVEST, state, target, &stack) {
            self.pop_resource(target, drop);
        }
        self.reset_honey(state, target);
        self.release_hive(target, state, ReleaseStatus::Released, None);
        self.block_game_event(SHEAR, target, Context::default());
        let tool = stack.clone();
        stack.hurt_and_break_unowned(1, &mut tool_checks(self, &tool));
        Sheared::Hive(Done::ok(stack))
    }

    pub(super) fn dispense_bone_meal(&mut self, source: Source, mut stack: ItemStack) -> Option<Done> {
        let target = source.target();
        if self.fertilize(target).ok()? || self.fertilize_water(target, None) {
            stack.count -= 1;
            return Some(Done::ok(stack));
        }
        Some(Done::failed(stack))
    }

    pub(super) fn dispense_honeycomb(&mut self, source: Source, mut stack: ItemStack) -> Done {
        let target = source.target();
        let state = self.block(target);
        let Some(waxed) = waxed_block(state.block()).map(|block| block.default_state().with_properties_of(state)) else {
            return Done::ok(self.spit(source, stack));
        };
        // BlockTransformer.transformBlock (26.4): consume, set, sound, particle event, then BLOCK_CHANGE.
        stack.count -= 1;
        self.set_block(target, waxed, UPDATE_ALL);
        self.play_sound(*WAX_ON_SOUND, target, 1.0, 1.0);
        self.level_event(WAX_ON_EVENT, target, 0);
        self.block_game_event(BLOCK_CHANGE, target, Context::of(None, Some(waxed)));
        Done::ok(stack)
    }
}
