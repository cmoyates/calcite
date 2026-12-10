use std::collections::HashMap;

use calcite_worldgen::definition::settings;
use calcite_worldgen::{BiomeRegion, BiomeSource, CarverBiomes, LastResult, NoiseGenerator, ParameterList, ProtoChunk, RandomState};

use super::world::TestChunk;

const MIN_Y: i32 = -64;
const HEIGHT: i32 = 384;

pub struct Terrain {
    list: ParameterList,
    last: LastResult,
    carver_biomes: CarverBiomes,
    generator: NoiseGenerator,
    states: HashMap<i64, RandomState>,
}

impl Default for Terrain {
    fn default() -> Terrain {
        let overworld = settings("minecraft:overworld").expect("overworld settings exist");
        Terrain {
            list: ParameterList::preset("minecraft:overworld").expect("the overworld preset exists"),
            last: LastResult::default(),
            carver_biomes: CarverBiomes::default(),
            generator: NoiseGenerator::new(overworld),
            states: HashMap::new(),
        }
    }
}

impl Terrain {
    pub fn generate(&mut self, seed: i64, chunk_x: i32, chunk_z: i32) -> TestChunk {
        let settings = self.generator.settings();
        let state = self.states.entry(seed).or_insert_with(|| RandomState::new(seed, settings));
        let source = BiomeSource::MultiNoise(&self.list);
        let mut chunks: Vec<ProtoChunk> = (0..9)
            .map(|index| {
                let mut chunk = ProtoChunk::new(chunk_x + index % 3 - 1, chunk_z + index / 3 - 1, MIN_Y, HEIGHT);
                source.create_biomes(state, &mut chunk, &mut self.last);
                chunk
            })
            .collect();
        let biomes = BiomeRegion::new(seed, std::array::from_fn(|index| &chunks[index]));
        let mut chunk = chunks.swap_remove(4);
        calcite_worldgen::upscale_biomes(&biomes, &mut chunk);
        self.generator.build_terrain(state, &source, &mut self.last, &mut self.carver_biomes, &mut chunk);
        let mut lit = TestChunk::new(MIN_Y, HEIGHT);
        for index in 0..chunk.section_count() {
            let section = chunk.section(index);
            lit.copy_section(index, |x, y, z| section.block_state(x, y, z));
        }
        lit
    }
}
