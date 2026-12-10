use calcite_data::{BlockState, Direction};
use calcite_worldgen::feature::leaf_distance;

use super::super::Level;
use super::super::blocks::{Pos, UPDATE_ALL};
use super::super::interaction::{is_true, value, with};

const DISTANCE: &str = "distance";
const PERSISTENT: &str = "persistent";
const FAR: i32 = 7;

impl Level {
    pub(in crate::world) fn leaves_random_tick(&mut self, state: BlockState, pos: Pos) {
        if !is_true(state, PERSISTENT) && own_distance(state) == FAR {
            self.drop_resources(state, pos);
            self.remove_block(pos);
        }
    }

    pub(in crate::world) fn leaves_tick(&mut self, state: BlockState, pos: Pos) {
        let mut distance = FAR;
        for direction in Direction::ALL {
            distance = distance.min(leaf_distance(self.block(direction.relative(pos))).unwrap_or(FAR) + 1);
            if distance == 1 {
                break;
            }
        }
        let updated = with(state, DISTANCE, &distance.to_string());
        if updated != state {
            self.set_block(pos, updated, UPDATE_ALL);
        }
    }
}

fn own_distance(state: BlockState) -> i32 {
    value(state, DISTANCE).and_then(|distance| distance.parse().ok()).unwrap_or(FAR)
}
