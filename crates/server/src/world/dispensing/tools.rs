use crate::world::block_entities::ReleaseStatus;
use std::sync::LazyLock;

use super::super::game_events::Context;
use calcite_items::ItemStack;

use super::super::Level;
use crate::game::enchanted_conditions::tool_checks;
use super::super::blocks::{named, sound_event};
use super::super::interaction::value;
use super::Source;
use super::behaviors::Done;
use super::fluids::full_hive;

const HARVEST: &str = "minecraft:harvest/beehive";
const CHARGES: &str = "charges";
const MAX_CHARGES: &str = "4";

const SHEAR: &str = "minecraft:shear";
static RESPAWN_ANCHOR: LazyLock<calcite_data::Block> = LazyLock::new(|| named("minecraft:respawn_anchor"));
static SHEAR_SOUND: LazyLock<u32> = LazyLock::new(|| sound_event("minecraft:block.beehive.shear"));

pub(super) enum Sheared {
    Hive(Done),
    Elsewhere(ItemStack),
}

const BLOCK_TRANSFORMERS: &str = "minecraft:block_transformer";
const HONEYCOMB_TRANSFORMER: &str = "minecraft:honeycomb";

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
        // transform_block with the fixed minecraft:honeycomb transformer (not the stack's own), then drop_item (26.4).
        let transformed = calcite_data::entry_id(BLOCK_TRANSFORMERS, HONEYCOMB_TRANSFORMER)
            .is_some_and(|transformer| crate::game::dispense_transform(self, transformer, source.target(), source.facing.opposite(), &mut stack));
        if transformed { Done::ok(stack) } else { Done::ok(self.spit(source, stack)) }
    }
}
