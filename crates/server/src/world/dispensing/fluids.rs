use crate::world::block_entities::ReleaseStatus;
use std::sync::LazyLock;

use calcite_data::{BlockState, FluidType};
use calcite_items::{ItemStack, Patch};
use calcite_random::RandomSource;

use super::super::Level;
use super::super::blocks::{UPDATE_ALL, named, sound_event};
use super::super::fluids::{Emptying, FLUID_PICKUP, Poured};
use super::super::game_events::Context;
use super::super::interaction::{Effect, ParticleEffect, has_tag, is_water_potion, value, water_bottle};
use super::behaviors::{Cue, Done, ITEMS};
use super::Source;

const BEEHIVES: &str = "minecraft:beehives";
const FLUID_PLACE: &str = "minecraft:fluid_place";
const HONEY_LEVEL: &str = "honey_level";
const FULL_HONEY: i32 = 5;
const CONVERTIBLE_TO_MUD: &str = "minecraft:convertible_to_mud";
const SPLASHES: i32 = 5;
const SPLASH_SPEED: f32 = 1.0;

static POWDER_SNOW: LazyLock<BlockState> = LazyLock::new(|| named("minecraft:powder_snow").default_state());
static MUD: LazyLock<BlockState> = LazyLock::new(|| named("minecraft:mud").default_state());
static EMPTY_POWDER_SNOW: LazyLock<u32> = LazyLock::new(|| sound_event("minecraft:item.bucket.empty_powder_snow"));
static BOTTLE_FILL: LazyLock<u32> = LazyLock::new(|| sound_event("minecraft:item.bottle.fill"));
static BOTTLE_EMPTY: LazyLock<u32> = LazyLock::new(|| sound_event("minecraft:item.bottle.empty"));
static SPLASH: LazyLock<i32> = LazyLock::new(|| calcite_data::particle_id("minecraft:splash"));

pub(super) fn full_hive(state: BlockState) -> bool {
    has_tag(state, BEEHIVES) && value(state, HONEY_LEVEL).and_then(|level| level.parse::<i32>().ok()).is_some_and(|level| level >= FULL_HONEY)
}

fn single(item: u32) -> ItemStack {
    ItemStack::new(item, 1, Patch::default())
}

impl Level {
    pub(super) fn dispense_filled_bucket(&mut self, source: Source, fluid: FluidType, stack: ItemStack) -> Done {
        let emptying = Emptying { fluid, shift: false, creative: false, source: None, quiet: false };
        let mut effects = Vec::new();
        if self.empty_bucket(&emptying, source.target(), None, &mut effects).is_none() {
            return Done::ok(self.spit(source, stack));
        }
        for effect in effects {
            self.queue_effect(effect);
        }
        Done::ok(self.consume_with_remainder(source, stack, single(ITEMS.bucket)))
    }

    pub fn pour_mob_bucket(&mut self, source: Source, fluid: FluidType) -> Option<Poured> {
        if fluid.is_empty() {
            return Some(Poured::Placed);
        }
        let emptying = Emptying { fluid, shift: false, creative: false, source: None, quiet: true };
        let mut effects = Vec::new();
        let poured = self.empty_bucket(&emptying, source.target(), None, &mut effects)?;
        for effect in effects {
            self.queue_effect(effect);
        }
        Some(poured)
    }

    pub fn finish_mob_bucket(&mut self, source: Source, stack: ItemStack) {
        let kept = self.consume_with_remainder(source, stack, single(ITEMS.bucket));
        self.finish_dispense(source, kept, true);
    }

    pub(super) fn dispense_powder_snow(&mut self, source: Source, stack: ItemStack) -> Done {
        let target = source.target();
        if !self.is_in_world_bounds(target) || !self.is_empty_block(target) {
            return Done::ok(self.spit(source, stack));
        }
        self.set_block(target, *POWDER_SNOW, UPDATE_ALL);
        self.block_game_event(FLUID_PLACE, target, Context::default());
        self.play_sound(*EMPTY_POWDER_SNOW, target, 1.0, 1.0);
        Done::ok(self.consume_with_remainder(source, stack, single(ITEMS.bucket)))
    }

    pub(super) fn dispense_empty_bucket(&mut self, source: Source, stack: ItemStack) -> Done {
        let target = source.target();
        let state = self.block(target);
        match self.pickup_block(target, state, false) {
            Some(filled) => {
                // FillBucketDispenseBehavior (26.4) plays the pickup sound.
                if let Some(sound) = state.block().bucket_pickup().and_then(|pickup| pickup.sound) {
                    self.play_sound(sound, target, 1.0, 1.0);
                }
                self.block_game_event(FLUID_PICKUP, target, Context::default());
                Done::ok(self.consume_with_remainder(source, stack, single(filled)))
            }
            None => Done::ok(self.spit(source, stack)),
        }
    }

    pub(super) fn dispense_glass_bottle(&mut self, source: Source, stack: ItemStack) -> Option<Done> {
        let target = source.target();
        let state = self.block(target);
        if full_hive(state) {
            self.reset_honey(state, target);
            self.release_hive(target, state, ReleaseStatus::Released, None);
            return Some(self.take_liquid(source, stack, single(ITEMS.honey_bottle)));
        }
        if state.fluid().is_water() {
            return Some(self.take_liquid(source, stack, water_bottle()));
        }
        Some(Done::ok(self.spit(source, stack)))
    }

    fn take_liquid(&mut self, source: Source, stack: ItemStack, filled: ItemStack) -> Done {
        self.block_game_event(FLUID_PICKUP, source.pos, Context::default());
        let kept = self.consume_with_remainder(source, stack, filled);
        let cue = Cue { event: *BOTTLE_FILL, position: Level::dispenser_mouth(source), volume: 1.0, pitch: 1.0 };
        Done::cued(kept, cue)
    }

    pub(super) fn dispense_potion(&mut self, source: Source, stack: ItemStack) -> Done {
        let target = source.target();
        if !is_water_potion(&stack) || !has_tag(self.block(target), CONVERTIBLE_TO_MUD) {
            return Done::ok(self.spit(source, stack));
        }
        let [x, y, z] = source.pos.map(f64::from);
        for _ in 0..SPLASHES {
            let position = [x + self.random.next_double(), y + 1.0, z + self.random.next_double()];
            self.queue_effect(Effect::Particle(ParticleEffect { kind: *SPLASH, position, spread: [0.0; 3], speed: SPLASH_SPEED, count: 1 }));
        }
        self.play_sound(*BOTTLE_EMPTY, source.pos, 1.0, 1.0);
        self.block_game_event(FLUID_PLACE, source.pos, Context::default());
        self.set_block(target, *MUD, UPDATE_ALL);
        Done::ok(self.consume_with_remainder(source, stack, single(ITEMS.glass_bottle)))
    }
}
