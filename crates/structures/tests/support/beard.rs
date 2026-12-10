use std::collections::HashMap;

use calcite_structures::beardifier::kernel;
use calcite_structures::definition::{structures, TerrainAdjustment};
use calcite_structures::references::summaries;
use calcite_structures::{Beardifier, Dimension, Generator, StructureStart, create_references};
use calcite_worldgen::{ContextSampler, NoiseColumn, ProtoChunk};

const STARTS_PER_FAMILY: usize = 2;
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;

fn fnv(hash: u64, value: i64) -> u64 {
    (hash ^ (value as u64 & 0xFFFF_FFFF)).wrapping_mul(0x0100_0000_01b3)
}

pub fn kernel_line() -> String {
    let hash = kernel().iter().fold(FNV_OFFSET, |hash, value| fnv(hash, i64::from(value.to_bits() as i32)));
    format!("beard kernel {}", hash as i64)
}

fn family(name: &str) -> &str {
    let path = name.strip_prefix("minecraft:").unwrap_or(name);
    if path.starts_with("village_") {
        "village"
    } else if path.starts_with("abandoned_camp_") {
        "abandoned_camp"
    } else {
        path
    }
}

fn targets(starts: &[&StructureStart]) -> Vec<[i32; 2]> {
    let mut taken: HashMap<&str, usize> = HashMap::new();
    let mut targets = Vec::new();
    for start in starts {
        let definition = &structures()[start.structure];
        if definition.terrain_adaptation == TerrainAdjustment::None {
            continue;
        }
        let count = taken.entry(family(definition.name)).or_insert(0);
        *count += 1;
        if *count > STARTS_PER_FAMILY {
            continue;
        }
        let bb = start.bounding_box();
        let [center_x, _, center_z] = bb.center();
        for target in [[center_x >> 4, center_z >> 4], [bb.min_x >> 4, bb.min_z >> 4]] {
            if !targets.contains(&target) {
                targets.push(target);
            }
        }
    }
    targets
}

pub fn run(
    out: &mut Vec<String>,
    prefix: &str,
    dimension: &Dimension,
    generated: &HashMap<[i32; 2], Vec<StructureStart>>,
    starts: &[&StructureStart],
) {
    let starts_in = |chunk: [i32; 2]| generated.get(&chunk).map_or(&[][..], Vec::as_slice);
    for target in targets(starts) {
        let line = format!("{prefix} beard {},{}", target[0], target[1]);
        let references = create_references(target, |source| summaries(starts_in(source)));
        let beardifier = Beardifier::for_structures_in_chunk(target, &references, |structure, source| {
            starts_in(source).iter().find(|start| start.structure == structure)
        });
        let [rigids, junctions] = beardifier.sizes();
        out.push(format!("{line} rigids={rigids} junctions={junctions}"));
        let Generator::Noise { state, noise: generator, .. } = dimension.generator else {
            continue;
        };
        let settings = generator.settings();
        let min_y = settings.min_y.max(dimension.min_y);
        let max_y = (settings.min_y + settings.height).min(dimension.min_y + dimension.height);
        let mut hash = FNV_OFFSET;
        for x in target[0] << 4..(target[0] << 4) + 16 {
            for z in target[1] << 4..(target[1] << 4) + 16 {
                for y in min_y..max_y {
                    hash = fnv(hash, i64::from(beardifier.sample(x, y, z).to_bits() as i32));
                }
            }
        }
        out.push(format!("{line} density={}", hash as i64));
        let chunk = ProtoChunk::new(target[0], target[1], dimension.min_y, dimension.height);
        if let Some(mut noise) = generator.noise_chunk_near_structures(state, &chunk, Some(&beardifier)) {
            let volume = noise.volume();
            let mut column = NoiseColumn::new(volume.min_y, volume.size_y);
            let mut columns = FNV_OFFSET;
            for x in 0..16 {
                for z in 0..16 {
                    noise.prepare_column(x, z, &mut column);
                    columns = fnv(columns, i64::from(column.top_index()));
                    let [gradient_x, gradient_z] = column.gradient();
                    columns = fnv(columns, i64::from(gradient_x));
                    columns = fnv(columns, i64::from(gradient_z));
                    for y in 0..=column.top_index() {
                        columns = fnv(columns, column.block_for_index(y).map_or(-1, |block| i64::from(block.id())));
                        columns = fnv(columns, i64::from(column.schedule_fluid_update_for_index(y)));
                    }
                }
            }
            out.push(format!("{line} columns={}", columns as i64));
        }
    }
}
