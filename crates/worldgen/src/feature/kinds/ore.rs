use calcite_data::{BlockState, Direction};
use calcite_java::mth::{ceil, ceil_double, floor, sin as table_sin};
use calcite_java::round_float;
use calcite_random::RandomSource;

use crate::feature::level::FeatureLevel;
use crate::chunk::HeightmapKind;
use crate::feature::defs::OreDef;

const PI: f32 = std::f64::consts::PI as f32;

pub fn place<L: FeatureLevel>(def: &OreDef, region: &mut L, random: &mut L::Random, [x, y, z]: [i32; 3]) -> bool {
    let direction = random.next_float() * PI;
    let spread = def.size as f32 / 8.0;
    let max_radius = ceil((def.size as f32 / 16.0 * 2.0 + 1.0) / 2.0);
    let sin = calcite_math::sin(f64::from(direction));
    let cos = calcite_math::cos(f64::from(direction));
    let ends = [
        f64::from(x) + sin * f64::from(spread),
        f64::from(x) - sin * f64::from(spread),
        f64::from(z) + cos * f64::from(spread),
        f64::from(z) - cos * f64::from(spread),
        f64::from(y + random.next_int_bounded(3) - 2),
        f64::from(y + random.next_int_bounded(3) - 2),
    ];
    let reach = ceil(spread);
    let start = [x - reach - max_radius, y - 2 - max_radius, z - reach - max_radius];
    let size_xz = 2 * (reach + max_radius);
    // 26.4 WorldGenRegion.anyHeightMatches over the grid, heights in [yStart, MAX].
    let grid = start[0]..start[0] + size_xz;
    let near_floor = grid.clone().any(|probe_x| {
        (start[2]..start[2] + size_xz).any(|probe_z| region.height(HeightmapKind::OceanFloorWg, probe_x, probe_z) >= start[1])
    });
    near_floor && place_blob(def, region, random, ends, [start[0], start[2]], size_xz)
}

/// 26.4 OreFeature.doPlace: spheres culled along the vein, then filled column by column (x, z, then y).
fn place_blob<L: FeatureLevel>(
    def: &OreDef,
    region: &mut L,
    random: &mut L::Random,
    [x0, x1, z0, z1, y0, y1]: [f64; 6],
    [x_start, z_start]: [i32; 2],
    size_xz: i32,
) -> bool {
    let size = def.size as usize;
    let mut spheres = vec![[0.0f64; 4]; size];
    let mut largest_radius = 0.0f64;
    for (index, sphere) in spheres.iter_mut().enumerate() {
        let step = index as f32 / def.size as f32;
        let lerp = |from: f64, to: f64| from + f64::from(step) * (to - from);
        let spread = random.next_double() * f64::from(def.size) / 16.0;
        let radius = (f64::from(table_sin(f64::from(PI * step)) + 1.0) * spread + 1.0) / 2.0;
        *sphere = [lerp(x0, x1), lerp(y0, y1), lerp(z0, z1), radius];
        largest_radius = largest_radius.max(radius);
    }
    let step_distance = ((x1 - x0) * (x1 - x0) + (y1 - y0) * (y1 - y0) + (z1 - z0) * (z1 - z0)).sqrt() / def.size as f64;
    for first in 0..size.saturating_sub(1) {
        if spheres[first][3] <= 0.0 {
            continue;
        }
        let radius = spheres[first][3];
        for second in first + 1..size {
            let other_radius = spheres[second][3];
            if other_radius <= 0.0 {
                continue;
            }
            let distance = (second - first) as f64 * step_distance;
            let radius_difference = radius - other_radius;
            if radius_difference * radius_difference > distance * distance {
                if !(radius_difference > 0.0) {
                    spheres[first][3] = -1.0;
                    break;
                }
                spheres[second][3] = -1.0;
            }
            if distance > largest_radius {
                break;
            }
        }
    }
    let lowest_y = region.min_y();
    let highest_y = region.max_y();
    let grid_max = [x_start + size_xz - 1, z_start + size_xz - 1];
    let cells = (size_xz * size_xz) as usize;
    let mut column_min_y = vec![i32::MAX; cells];
    let mut column_max_y = vec![i32::MIN; cells];
    let mut touched_x = [size_xz, -1];
    let mut touched_z = [size_xz, -1];
    for &[xx, yy, zz, radius] in &spheres {
        if radius < 0.0 {
            continue;
        }
        let radius_squared = radius * radius;
        let x_min = floor(xx - radius).max(x_start);
        let z_min = floor(zz - radius).max(z_start);
        let x_max = floor(xx + radius).max(x_min).min(grid_max[0]);
        let z_max = floor(zz + radius).max(z_min).min(grid_max[1]);
        touched_x = [touched_x[0].min(x_min - x_start), touched_x[1].max(x_max - x_start)];
        touched_z = [touched_z[0].min(z_min - z_start), touched_z[1].max(z_max - z_start)];
        for x in x_min..=x_max {
            let dx = f64::from(x) + 0.5 - xx;
            let remaining_after_x = radius_squared - dx * dx;
            if remaining_after_x <= 0.0 {
                continue;
            }
            for z in z_min..=z_max {
                let dz = f64::from(z) + 0.5 - zz;
                let remaining = remaining_after_x - dz * dz;
                if remaining <= 0.0 {
                    continue;
                }
                let half_span = remaining.sqrt();
                let y_low = (floor(yy - 0.5 - half_span) + 1).max(lowest_y);
                let y_high = (ceil_double(yy - 0.5 + half_span) - 1).min(highest_y);
                if y_low <= y_high {
                    let index = ((x - x_start) * size_xz + z - z_start) as usize;
                    column_min_y[index] = column_min_y[index].min(y_low);
                    column_max_y[index] = column_max_y[index].max(y_high);
                }
            }
        }
    }
    let mut placed = 0;
    for grid_x in touched_x[0]..=touched_x[1] {
        let x = x_start + grid_x;
        for grid_z in touched_z[0]..=touched_z[1] {
            let index = (grid_x * size_xz + grid_z) as usize;
            let y_min = column_min_y[index];
            if y_min == i32::MAX {
                continue;
            }
            let y_max = column_max_y[index];
            let z = z_start + grid_z;
            let whole_column = region.ensure_can_write([x, y_min, z]) && (y_max == y_min || region.ensure_can_write([x, y_max, z]));
            for y in y_min..=y_max {
                let position = [x, y, z];
                if !whole_column && !region.ensure_can_write(position) {
                    continue;
                }
                let state = region.section_block(position);
                for target in def.targets {
                    if target.target.test(state, position, random) {
                        if keeps_air_exposure(def, |at| region.section_block(at), random, position) {
                            region.set_section_block(position, target.state.get());
                            placed += 1;
                        }
                        break;
                    }
                }
            }
        }
    }
    placed > 0
}

pub fn place_scattered<L: FeatureLevel>(def: &OreDef, region: &mut L, random: &mut L::Random, origin: [i32; 3]) -> bool {
    let tries = random.next_int_bounded(def.size + 1);
    for index in 0..tries {
        let reach = index.min(7);
        let mut offset = || round_float((random.next_float() - random.next_float()) * reach as f32);
        let dx = offset();
        let dy = offset();
        let dz = offset();
        let position = [origin[0] + dx, origin[1] + dy, origin[2] + dz];
        let state = region.block(position);
        for target in def.targets {
            if target.target.test(state, position, random) {
                if keeps_air_exposure(def, |at| region.block(at), random, position) {
                    region.set_block(random, position, target.state.get(), 2);
                }
                break;
            }
        }
    }
    true
}

/// 26.4 AbstractOreFeature.checkAirExposure.
fn keeps_air_exposure(def: &OreDef, block: impl Fn([i32; 3]) -> BlockState, random: &mut impl RandomSource, position: [i32; 3]) -> bool {
    let skip_air_check = if def.discard_chance <= 0.0 {
        true
    } else if def.discard_chance >= 1.0 {
        false
    } else {
        random.next_float() >= def.discard_chance
    };
    skip_air_check || !Direction::ALL.iter().any(|direction| block(direction.relative(position)).is_air())
}
