use crate::outbox::Outbox;
use calcite_data::BlockState;
use calcite_items::{EquipmentSlot, ItemStack};
use calcite_protocol::play::BlockHit;
use calcite_random::RandomSource;


use super::PlayListener;
use super::block_item::Used;
use super::scores::Scores;
use super::wear::Wear;
use crate::game::Shared;
use crate::game::sounds::sound_id;
use crate::world::blocks::{Pos, UPDATE_ALL, UPDATE_ALL_IMMEDIATE};
use crate::world::game_events::{BLOCK_CHANGE, BLOCK_PLACE, Context};
use crate::world::interaction::{block_center, can_light, with_bool};

const FLINT_SOUND: &str = "minecraft:item.flintandsteel.use";
const CHARGE_SOUND: &str = "minecraft:item.firecharge.use";
const LIT: &str = "lit";
const FLINT_PITCH: f32 = 0.8;
const FLINT_PITCH_SPREAD: f32 = 0.4;
const CHARGE_PITCH_SPREAD: f32 = 0.2;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Igniter {
    FlintAndSteel,
    FireCharge,
}

impl PlayListener {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn ignite(
        &mut self,
        igniter: Igniter,
        stack: &mut ItemStack,
        hit: BlockHit,
        slot: EquipmentSlot,
        commands: &Outbox,
        shared: &mut Shared,
        scores: &mut Scores,
    ) -> Used {
        let forward = self.looking().direction();
        let level = &mut shared.world.levels[self.level];
        let state = level.block(hit.pos);
        let (pos, lit) = if can_light(state) {
            (hit.pos, with_bool(state, LIT, true))
        } else {
            let pos = hit.direction.relative(hit.pos);
            if !level.can_place_fire(pos, forward) {
                return Used::Fail;
            }
            (pos, BlockState::AIR)
        };
        self.ignite_at(igniter, (pos, hit.pos), lit, commands, shared);
        match igniter {
            Igniter::FlintAndSteel => {
                if lit.is_air() {
                    self.placed_block(pos, stack, commands, shared, scores.board);
                }
                self.hurt_and_break(stack, 1, slot, &mut Wear { shared, commands, scores });
            }
            Igniter::FireCharge => stack.count -= 1,
        }
        Used::Success { to_self: false }
    }

    fn ignite_at(&mut self, igniter: Igniter, (pos, clicked): (Pos, Pos), lit: BlockState, commands: &Outbox, shared: &mut Shared) {
        let source = self.vibration_source();
        let mut effects = Vec::new();
        let placing_fire = lit.is_air();
        match igniter {
            // FlintAndSteelItem.useOn (26.4): lighting a block sounds before the change, placing fire after it.
            Igniter::FlintAndSteel if !placing_fire => self.play_flint_sound(pos, commands, shared),
            Igniter::FlintAndSteel => {}
            Igniter::FireCharge => self.play_fire_charge_sound(pos, shared),
        }
        let level = &mut shared.world.levels[self.level];
        let placed = if lit.is_air() { level.fire_state(pos) } else { lit };
        let flags = if igniter == Igniter::FlintAndSteel { UPDATE_ALL_IMMEDIATE } else { UPDATE_ALL };
        level.set_block(pos, placed, flags);
        let (event, at) = match (lit.is_air(), igniter) {
            (false, _) => (BLOCK_CHANGE, pos),
            (true, Igniter::FlintAndSteel) => (BLOCK_PLACE, clicked),
            (true, Igniter::FireCharge) => (BLOCK_PLACE, pos),
        };
        level.block_game_event(event, at, Context::of(Some(source), None));
        level.drain_events(&mut effects);
        self.apply_effects(commands, effects);
        if igniter == Igniter::FlintAndSteel && placing_fire {
            self.play_flint_sound(pos, commands, shared);
        }
    }

    /// FlintAndSteelItem.playSound (26.4), with the player's sound source.
    pub(super) fn play_flint_sound(&mut self, pos: Pos, commands: &Outbox, shared: &mut Shared) {
        let pitch = shared.world.levels[self.level].random.next_float() * FLINT_PITCH_SPREAD + FLINT_PITCH;
        self.play_sound_to_all_at(FLINT_SOUND, block_center(pos), (1.0, pitch), commands, shared);
    }

    /// FireChargeItem.playSound.
    pub(super) fn play_fire_charge_sound(&mut self, pos: Pos, shared: &mut Shared) {
        let level = &mut shared.world.levels[self.level];
        let pitch = (level.random.next_float() - level.random.next_float()) * CHARGE_PITCH_SPREAD + 1.0;
        level.play_sound(sound_id(CHARGE_SOUND), pos, 1.0, pitch);
    }
}
