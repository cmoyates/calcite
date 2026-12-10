use calcite_data::{BlockState, Direction};
use calcite_lighting::LightLayer;

use super::super::Level;
use super::super::blocks::{Pos, UPDATE_ALL, UPDATE_LIMIT};
use super::super::game_events::{BLOCK_DESTROY, Context};

const SNOW_MELT_LIGHT: i32 = 11;
const ICE_MELT_LIGHT: i32 = 11;
const MELTS_WHEN_DESTROYED_ABOVE: &str = "minecraft:ice_melts_when_destroyed_above";

impl Level {
    pub(in crate::world) fn snow_layer_random_tick(&mut self, pos: Pos) {
        if self.brightness(LightLayer::Block, pos) > SNOW_MELT_LIGHT {
            let state = self.block(pos);
            self.drop_resources(state, pos);
            self.remove_block(pos);
            self.block_game_event(BLOCK_DESTROY, pos, Context::of(None, Some(state)));
        }
    }

    pub(in crate::world) fn ice_random_tick(&mut self, state: BlockState, pos: Pos) {
        if self.brightness(LightLayer::Block, pos) > ICE_MELT_LIGHT - i32::from(state.light().dampening()) {
            self.melt_ice(state, pos);
        }
    }

    pub(super) fn melt_ice(&mut self, state: BlockState, pos: Pos) {
        // BrittleIceBlock.melt: shatters without drops (and without IceBlock's own game event).
        if super::frosted::is_brittle_ice(state.block()) {
            self.destroy_block(pos, false, UPDATE_LIMIT);
            return;
        }
        // Since 26.4 the game event comes first, so it also fires when the ice evaporates.
        self.block_game_event(BLOCK_DESTROY, pos, Context::of(None, Some(state)));
        if self.block_flag(calcite_data::env_ids::WATER_EVAPORATES, pos) {
            self.remove_block(pos);
            return;
        }
        let Some(water) = state.block().melts_into() else {
            return;
        };
        self.set_block(pos, water, UPDATE_ALL);
        self.neighbor_changed_at(pos, water.block(), None);
    }

    /// IceBlock.playerDestroy: `broken` is the ice that was mined, whose meltsInto() (per block since 26.4) is placed.
    pub fn melt_broken_ice(&mut self, pos: Pos, broken: BlockState) {
        if self.block_flag(calcite_data::env_ids::WATER_EVAPORATES, pos) {
            self.remove_block(pos);
            return;
        }
        let below = self.block(Direction::Down.relative(pos));
        if below.is_in_tag(MELTS_WHEN_DESTROYED_ABOVE) || below.is_liquid_block() {
            let Some(water) = broken.block().melts_into() else {
                return;
            };
            self.set_block(pos, water, UPDATE_ALL);
        }
    }
}
