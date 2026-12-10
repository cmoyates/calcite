//! 26.4 CrevasseFeature: a twisting trench carved down from the surface, its floor flooded and its rim capped.

use std::collections::BTreeMap;

use calcite_data::{Block, BlockState, Direction};
use calcite_java::mth::floor;
use calcite_random::RandomSource;

use crate::feature::blocks::{HORIZONTAL, block};
use crate::feature::defs::CrevasseDef;
use crate::feature::level::FeatureLevel;

const UPDATE_CLIENTS: u32 = 2;
/// MAX_STEP_HEIGHT_DIFFERENCE.
const MAX_STEP: i32 = 1;

#[derive(Clone, Copy)]
struct CarveColumn {
    surface: [i32; 3],
    original_surface: BlockState,
    depth: i32,
}

impl CarveColumn {
    fn bottom_y(&self) -> i32 {
        self.surface[1] - self.depth
    }

    fn contains_y(&self, y: i32) -> bool {
        (self.bottom_y()..=self.surface[1]).contains(&y)
    }
}

/// Columns keyed by (x, z); ordered maps keep iteration deterministic, and vanilla never depends on its hash order.
type Columns = BTreeMap<(i32, i32), CarveColumn>;

fn find(columns: &Columns, [x, _, z]: [i32; 3]) -> Option<&CarveColumn> {
    columns.get(&(x, z))
}

fn would_expose_side_liquid<L: FeatureLevel>(region: &L, position: [i32; 3]) -> bool {
    HORIZONTAL.iter().any(|direction| !region.fluid(direction.relative(position)).is_empty())
}

fn find_carvable_surface<L: FeatureLevel>(def: &CrevasseDef, region: &L, [x, y, z]: [i32; 3], search_range: i32) -> Option<([i32; 3], BlockState)> {
    let start_y = y + search_range / 2;
    let mut above_empty = region.block([x, start_y + 1, z]).is_air();
    let min_y = region.min_y().max(start_y - search_range);
    let mut current_y = start_y;
    while current_y >= min_y {
        let position = [x, current_y, z];
        let state = region.block(position);
        if def.carvable.test(region, position) && above_empty {
            return Some((position, state));
        }
        above_empty = state.is_air();
        current_y -= 1;
    }
    None
}

fn has_steep_neighbor(columns: &Columns, column: &CarveColumn) -> bool {
    HORIZONTAL.iter().any(|direction| {
        find(columns, direction.relative(column.surface)).is_some_and(|neighbor| (column.surface[1] - neighbor.surface[1]).abs() > MAX_STEP)
    })
}

fn remove_disconnected_columns(columns: &mut Columns, origin: [i32; 3]) {
    let Some(origin_column) = find(columns, origin).copied().filter(|column| !has_steep_neighbor(columns, column)) else {
        columns.clear();
        return;
    };
    let mut connected = vec![origin_column];
    let mut processed = std::collections::BTreeSet::from([(origin[0], origin[2])]);
    let mut index = 0;
    while index < connected.len() {
        let column = connected[index];
        for direction in HORIZONTAL {
            let neighbor_position = direction.relative(column.surface);
            if let Some(neighbor) = find(columns, neighbor_position) {
                let key = (neighbor_position[0], neighbor_position[2]);
                if !processed.contains(&key) && !has_steep_neighbor(columns, neighbor) {
                    connected.push(*neighbor);
                    processed.insert(key);
                }
            }
        }
        index += 1;
    }
    columns.clear();
    for column in connected {
        columns.insert((column.surface[0], column.surface[2]), column);
    }
}

#[allow(clippy::too_many_arguments)]
fn append_branch_columns<L: FeatureLevel>(
    def: &CrevasseDef,
    columns: &mut Columns,
    region: &L,
    origin: [i32; 3],
    branch_length: i32,
    carve_depth: i32,
    mut yaw: f32,
    random: &mut L::Random,
) {
    let mut cursor_x = f64::from(origin[0]);
    let mut cursor_z = f64::from(origin[2]);
    let mut previous_surface_y = origin[1];
    let mut yaw_acceleration = 0.0f32;
    for step in 0..branch_length {
        // Math.cos/Math.sin on the widened yaw, not Mth's table.
        cursor_x += calcite_math::cos(f64::from(yaw));
        cursor_z += calcite_math::sin(f64::from(yaw));
        let turn_direction = random.next_gaussian() as f32;
        let turn_magnitude = random.next_float();
        yaw_acceleration = yaw_acceleration * 0.5 + turn_direction * turn_magnitude * def.twistiness;
        yaw += yaw_acceleration * def.turn_factor;
        let block_x = floor(cursor_x);
        let block_z = floor(cursor_z);
        let Some((surface, _)) = find_carvable_surface(def, region, [block_x, previous_surface_y, block_z], def.cursor_search_range) else {
            continue;
        };
        let progress = step as f32 / branch_length as f32;
        let taper = 1.0 - progress * def.tapering;
        let radius = (def.max_width as f32 * 0.5 * taper).max(0.5);
        let radius_squared = radius * radius;
        let max_depth = ((carve_depth as f32 * taper) as i32).max(1);
        let expanded_radius = radius.ceil() as i32;
        for x in block_x - expanded_radius..=block_x + expanded_radius {
            for z in block_z - expanded_radius..=block_z + expanded_radius {
                let (dx, dz) = ((x - block_x) as f32, (z - block_z) as f32);
                if dx * dx + dz * dz > radius_squared || columns.contains_key(&(x, z)) {
                    continue;
                }
                let Some((column_surface, original)) = find_carvable_surface(def, region, [x, surface[1], z], def.column_search_range) else {
                    continue;
                };
                let mut depth = 1;
                let mut test = Direction::Down.relative(column_surface);
                while depth < max_depth && def.carvable.test(region, test) {
                    test = Direction::Down.relative(test);
                    depth += 1;
                }
                columns.insert((x, z), CarveColumn { surface: column_surface, original_surface: original, depth: depth - 1 });
            }
        }
        previous_surface_y = surface[1];
    }
}

fn seal_external_sides<L: FeatureLevel>(
    def: &CrevasseDef,
    region: &mut L,
    random: &mut L::Random,
    columns: &Columns,
    column: &CarveColumn,
    position: [i32; 3],
    placement: Block,
) {
    for direction in HORIZONTAL {
        let neighbor_position = direction.relative(position);
        if def.barrier.test(region, neighbor_position) {
            continue;
        }
        let inside = find(columns, neighbor_position).is_some_and(|neighbor| neighbor.contains_y(position[1]));
        if !inside && region.block(neighbor_position).block() != placement {
            region.set_block(random, neighbor_position, column.original_surface, UPDATE_CLIENTS);
        }
    }
}

fn carve_column<L: FeatureLevel>(def: &CrevasseDef, region: &mut L, random: &mut L::Random, columns: &Columns, column: &CarveColumn, fill_level: i32) {
    let air = block("minecraft:air").default_state();
    let carve_min_y = column.bottom_y();
    let mut carved_any = false;
    let mut position = column.surface;
    while position[1] >= carve_min_y {
        let fill = def.fill.optional_state(region, random, position);
        let fill = fill.filter(|_| position[1] <= fill_level);
        if fill.is_none() && would_expose_side_liquid(region, position) {
            break;
        }
        let placed = fill.unwrap_or(air);
        seal_external_sides(def, region, random, columns, column, position, placed.block());
        region.set_block(random, position, placed, UPDATE_CLIENTS);
        if fill.is_some() && position[1] == carve_min_y {
            // sealFilledBottom.
            let below = Direction::Down.relative(position);
            if !def.barrier.test(region, below) && region.block(below).block() != placed.block() {
                region.set_block(random, below, column.original_surface, UPDATE_CLIENTS);
            }
        }
        carved_any = true;
        position[1] -= 1;
    }
    if carved_any && let Some(state) = def.surface.optional_state(region, random, column.surface) {
        region.set_block(random, column.surface, state, UPDATE_CLIENTS);
    }
}

pub fn place<L: FeatureLevel>(def: &CrevasseDef, region: &mut L, random: &mut L::Random, origin: [i32; 3]) -> bool {
    let carve_depth = def.carve_depth.sample(random);
    if origin[1] <= region.min_y() + carve_depth {
        return false;
    }
    let branch_length = def.max_length / 2;
    let yaw = random.next_float() * (std::f64::consts::PI * 2.0) as f32;
    let fill_depth = def.fill_depth.sample(random);
    let mut columns = Columns::new();
    for direction in 0..2 {
        let branch_yaw = yaw + direction as f32 * std::f64::consts::PI as f32;
        append_branch_columns(def, &mut columns, region, origin, branch_length, carve_depth, branch_yaw, random);
    }
    remove_disconnected_columns(&mut columns, origin);
    if (columns.len() as i32) < def.min_footprint {
        return false;
    }
    let lowest = columns.values().map(|column| column.surface[1]).min().expect("a footprint of at least one column");
    let fill_level = (origin[1] - fill_depth).min(lowest - 1);
    // Sorted by x then z, as CarveColumn.compareTo; the map's (x, z) keys already are.
    let ordered: Vec<CarveColumn> = columns.values().copied().collect();
    for column in &ordered {
        carve_column(def, region, random, &columns, column, fill_level);
    }
    true
}
