mod canyon;
mod cave;
mod mask;

use std::sync::OnceLock;

use calcite_data::TagSet;
use calcite_random::{LegacyRandom, RandomSource};

use crate::biome::{Biome, biome_def};
use crate::definition::{BiomeCarvers, CarverDef, carvers};
use crate::providers::Generation;
use crate::tags::BlockTag;

pub use mask::CarvingMask;

const RANGE: i32 = 8;
pub(crate) const PROTECTED_BLOCKS_ON_TOP: i32 = 7;
const UNCARVABLE: &str = "minecraft:uncarvable";
const CARVER_REGISTRY: &str = "minecraft:worldgen/carver";

/// The uncarvable block tag.
pub(crate) fn uncarvable() -> &'static BlockTag {
    static UNCARVABLE_TAG: OnceLock<BlockTag> = OnceLock::new();
    UNCARVABLE_TAG.get_or_init(|| BlockTag::load(UNCARVABLE))
}

fn biome_carvers<'t>(carvers: &BiomeCarvers, tags: &'t TagSet) -> impl Iterator<Item = u16> + 't {
    let (listed, tagged): (&'static [u16], &'t [u32]) = match carvers {
        BiomeCarvers::Listed(ids) => (ids, &[]),
        BiomeCarvers::Tagged(tag) => (&[], tags.get(CARVER_REGISTRY, tag).unwrap_or(&[])),
    };
    listed.iter().copied().chain(tagged.iter().map(|&id| id as u16))
}

/// The carvers of every chunk within range that reach `chunk`, into a mask spanning `[min_y, max_y]`.
pub fn carve(
    seed: i64,
    generation: &Generation,
    [min_y, max_y]: [i32; 2],
    carver_biome: &mut dyn FnMut([i32; 3]) -> Biome,
    chunk: [i32; 2],
) -> CarvingMask {
    let mut mask = CarvingMask::new(min_y, max_y);
    let mut random = LegacyRandom::new(0);
    let tags = calcite_data::tags();
    for dx in -RANGE..=RANGE {
        for dz in -RANGE..=RANGE {
            let source = [chunk[0] + dx, chunk[1] + dz];
            let biome = carver_biome([source[0] << 2, 0, source[1] << 2]);
            for (index, carver) in biome_carvers(&biome_def(biome).carvers, &tags).enumerate() {
                set_large_feature_seed(&mut random, seed.wrapping_add(index as i64), source);
                match &carvers()[usize::from(carver)] {
                    CarverDef::Cave(def) => {
                        if random.next_float() <= def.probability {
                            cave::carve(def, generation, &mut random, chunk, source, &mut mask);
                        }
                    }
                    CarverDef::Canyon(def) => {
                        if random.next_float() <= def.probability {
                            canyon::carve(def, generation, &mut random, chunk, source, &mut mask);
                        }
                    }
                }
            }
        }
    }
    mask
}

fn set_large_feature_seed(random: &mut LegacyRandom, seed: i64, [x, z]: [i32; 2]) {
    random.set_wrapped_seed(seed);
    let x_scale = random.next_long();
    let z_scale = random.next_long();
    random.set_wrapped_seed(i64::from(x).wrapping_mul(x_scale) ^ i64::from(z).wrapping_mul(z_scale) ^ seed);
}
