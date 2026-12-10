use calcite_data::Direction;

use crate::feature::blocks::{leaf_distance, with};
use crate::feature::edges::{Bounds, VoxelShape};
use crate::feature::java_set::PosSet;
use crate::feature::level::FeatureLevel;

const MAX_DISTANCE: usize = 7;
const DISTANCES: [&str; MAX_DISTANCE] = ["0", "1", "2", "3", "4", "5", "6"];

/// 26.4 TreeFeature.updateLeaves: a breadth-first pass out from the logs, lowering leaf distances level by level.
/// Each level is a stack (LongArrayList.popLong), so positions pop in reverse push order.
pub fn update_leaves<L: FeatureLevel>(
    level: &mut L,
    random: &mut L::Random,
    bounds: &Bounds,
    logs: &PosSet,
    decorations: &PosSet,
    roots: &PosSet,
) -> VoxelShape {
    let mut shape = VoxelShape::new(bounds.size());
    for position in logs.iter().chain(decorations.iter()).chain(roots.iter()) {
        shape.fill(bounds.local(position));
    }
    let mut distance = 0;
    let mut blocks_to_check: Vec<[i32; 3]> = logs.iter().collect();
    let mut next_blocks_to_check: Vec<[i32; 3]> = Vec::new();
    while !blocks_to_check.is_empty() || !next_blocks_to_check.is_empty() {
        if blocks_to_check.is_empty() {
            blocks_to_check.append(&mut next_blocks_to_check);
            distance += 1;
        }
        let position = blocks_to_check.pop().expect("a level has positions");
        let neighbor_distance = distance + 1;
        for direction in Direction::ALL {
            let neighbor = direction.relative(position);
            if !bounds.contains(neighbor) || shape.is_full(bounds.local(neighbor)) {
                continue;
            }
            let state = level.block(neighbor);
            if leaf_distance(state).is_some_and(|existing| existing >= neighbor_distance) {
                level.set_block(random, neighbor, with(state, "distance", DISTANCES[neighbor_distance as usize]), 19);
                shape.fill(bounds.local(neighbor));
                if neighbor_distance + 1 < MAX_DISTANCE as i32 {
                    next_blocks_to_check.push(neighbor);
                }
            }
        }
    }
    shape
}
