mod behaviors;
mod entities;
mod fluids;
mod igniting;
mod placing;
mod remainder;
mod tools;
mod wither_skull;

pub use wither_skull::is_wither_skull;

use super::game_events::Context;
use calcite_data::{BlockState, Direction};
use calcite_items::ItemStack;
use calcite_random::RandomSource;

use super::Level;
use super::block_entities::{Data, type_name};
use super::blocks::Pos;
use super::interaction::facing;

const DROPPER: &str = "minecraft:dropper";
const DISPENSE_FAILED: i32 = 1001;
const BLOCK_ACTIVATE: &str = "minecraft:block_activate";
const DISPENSED: i32 = 1000;
const DISPENSE_SMOKE: i32 = 2000;
const REACH: f64 = 0.7;
const CENTER: f64 = 0.5;
const VERTICAL_DROP: f64 = 0.125;
const HORIZONTAL_DROP: f64 = 0.156_25;
const SPEED_BASE: f64 = 0.2;
const SPEED_SPREAD: f64 = 0.1;
const LIFT: f64 = 0.2;
const ACCURACY: f64 = 6.0;
const DEVIATION: f64 = 0.017_227_5;

pub use behaviors::Cue;
pub use entities::{EntityDispense, Reach};

pub enum Dispensed {
    Kept(ItemStack),
    Deferred,
    Unported,
}

#[derive(Clone, Copy)]
pub struct Source {
    pub pos: Pos,
    pub facing: Direction,
    pub slot: usize,
}

impl Source {
    pub fn target(self) -> Pos {
        self.facing.relative(self.pos)
    }
}

impl Level {
    pub(in crate::world) fn dispense(&mut self, state: BlockState, pos: Pos) {
        let Some(entity) = self.block_entity(pos) else {
            return;
        };
        if !matches!(entity.data, Data::Container(_)) {
            return;
        }
        self.unpack_loot(pos, None);
        let Some(entity) = self.block_entity(pos) else {
            return;
        };
        let dropper = type_name(entity.kind) == DROPPER;
        let Data::Container(container) = &entity.data else {
            return;
        };
        let items = container.items.clone();
        let Some(slot) = self.random_slot(&items) else {
            // DispenserBlock.dispenseFrom (26.4): droppers share it, so they activate too.
            self.level_event(DISPENSE_FAILED, pos, 0);
            self.block_game_event(BLOCK_ACTIVATE, pos, Context::of(None, Some(state)));
            return;
        };
        let Some(stack) = items[slot].clone() else {
            return;
        };
        let Some(facing) = facing(state) else {
            return;
        };
        let source = Source { pos, facing, slot };
        let remaining = if dropper { self.drop_into(source, stack) } else { self.dispense_item(source, stack) };
        if let Dispensed::Kept(remaining) = remaining {
            self.store_dispensed(source, remaining);
        }
    }

    fn store_dispensed(&mut self, source: Source, remaining: ItemStack) {
        if let Some(item) = self
            .block_entity_mut(source.pos)
            .and_then(|entity| entity.container_mut())
            .and_then(|container| container.items.get_mut(source.slot))
        {
            *item = (!remaining.is_empty()).then_some(remaining);
        }
        self.block_entity_changed(source.pos);
    }

    fn random_slot(&mut self, items: &[Option<ItemStack>]) -> Option<usize> {
        let mut chosen = None;
        let mut odds = 1;
        for (slot, stack) in items.iter().enumerate() {
            if stack.as_ref().is_some_and(|stack| !stack.is_empty()) {
                if RandomSource::next_int_bounded(&mut self.random, odds) == 0 {
                    chosen = Some(slot);
                }
                odds += 1;
            }
        }
        chosen
    }

    fn drop_into(&mut self, source: Source, stack: ItemStack) -> Dispensed {
        let own = self.inventory_at(source.pos);
        let Some(mut into) = self.container_at_block(source.target()) else {
            return Dispensed::Kept(self.dispense_default(source, stack));
        };
        let mut kept = stack.clone();
        if self.add_item(own, &mut into, stack.copy_with_count(1), Some(source.facing.opposite())).is_none() {
            kept.count -= 1;
        }
        Dispensed::Kept(kept)
    }

    fn spit(&mut self, source: Source, mut stack: ItemStack) -> ItemStack {
        let thrown = stack.split(1);
        self.spawn_item(source.pos, source.facing, thrown);
        stack
    }

    pub(in crate::world) fn spawn_item(&mut self, pos: Pos, facing: Direction, stack: ItemStack) {
        let step = facing.offset().map(f64::from);
        let position = std::array::from_fn(|axis| f64::from(pos[axis]) + CENTER + REACH * step[axis]);
        self.spawn_item_from(position, facing, ACCURACY, stack);
    }

    pub(in crate::world) fn spawn_item_from(&mut self, mut position: [f64; 3], facing: Direction, accuracy: f64, stack: ItemStack) {
        let step = facing.offset().map(f64::from);
        position[1] -= if facing.is_horizontal() { HORIZONTAL_DROP } else { VERTICAL_DROP };
        let speed = self.random.next_double() * SPEED_SPREAD + SPEED_BASE;
        let spread = DEVIATION * accuracy;
        let delta = [
            self.random.triangle(step[0] * speed, spread),
            self.random.triangle(LIFT, spread),
            self.random.triangle(step[2] * speed, spread),
        ];
        self.throw_item(position, delta, stack);
    }
}
