use calcite_items::ItemStack;

use super::super::Level;
use crate::game::enchanted_conditions::tool_checks;
use super::super::blocks::UPDATE_ALL;
use super::super::game_events::{BLOCK_CHANGE, BLOCK_PLACE, Context};
use super::super::interaction::{can_light, with_bool};
use super::super::tnt::is_tnt;
use super::Source;
use super::behaviors::{Cue, Done};
use super::super::interaction::block_center;
use calcite_random::RandomSource;

const LIT: &str = "lit";
const FLINT_PITCH_SPREAD: f32 = 0.4;
const FLINT_PITCH_BASE: f32 = 0.8;
static FLINT_AND_STEEL_USE: std::sync::LazyLock<u32> = std::sync::LazyLock::new(|| super::super::blocks::sound_event("minecraft:item.flintandsteel.use"));
const ENTITY_PLACE: &str = "minecraft:entity_place";

impl Level {
    pub(super) fn dispense_tnt(&mut self, source: Source, mut stack: ItemStack) -> Done {
        if !self.spawn_primed_tnt(source.target(), None) {
            return Done::failed(stack);
        }
        self.block_game_event(ENTITY_PLACE, source.target(), Context::default());
        stack.count -= 1;
        Done::ok(stack)
    }

    /// IgniteDispenseBehavior.tryIgnite past the sulfur cubes; nothing lit fails without wear.
    pub(super) fn dispense_flint_and_steel(&mut self, source: Source, stack: ItemStack) -> Done {
        let target = source.target();
        let state = self.block(target);
        let mut success = true;
        if self.can_place_fire(target, source.facing) {
            let fire = self.fire_state(target);
            self.set_block(target, fire, UPDATE_ALL);
            self.block_game_event(BLOCK_PLACE, target, Context::default());
        } else if can_light(state) {
            self.set_block(target, with_bool(state, LIT, true), UPDATE_ALL);
            self.block_game_event(BLOCK_CHANGE, target, Context::default());
        } else if is_tnt(state.block()) {
            success = self.prime_tnt(target);
            if success {
                self.remove_block(target);
            }
        } else {
            success = false;
        }
        if !success {
            return Done::failed(stack);
        }
        self.wear_igniter(source, stack)
    }

    /// IgniteDispenseBehavior: one point of wear, then FlintAndSteelItem.playSound at the target.
    pub(super) fn wear_igniter(&mut self, source: Source, mut stack: ItemStack) -> Done {
        let tool = stack.clone();
        stack.hurt_and_break_unowned(1, &mut tool_checks(self, &tool));
        let pitch = self.random.next_float() * FLINT_PITCH_SPREAD + FLINT_PITCH_BASE;
        let cue = Cue { event: *FLINT_AND_STEEL_USE, position: block_center(source.target()), volume: 1.0, pitch };
        Done::cued(stack, cue)
    }
}
