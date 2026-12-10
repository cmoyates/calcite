use std::time::{Duration, Instant};

use calcite_worldgen::definition::settings;
use calcite_worldgen::{
    BiomeRegion, BiomeSource, CarverBiomes, LastResult, NoiseGenerator, ParameterList, ProtoChunk, RandomState, upscale_biomes,
};

const CHUNKS: i32 = 64;
const STEPS: [&str; 3] = ["create_biomes", "upscale_biomes", "terrain"];

fn main() {
    let rounds: usize = std::env::args().nth(1).map_or(6, |rounds| rounds.parse().expect("rounds is a number"));
    let settings = settings("minecraft:overworld").expect("overworld settings exist");
    let state = RandomState::new(0, settings);
    let generator = NoiseGenerator::new(settings);
    let list = ParameterList::preset("minecraft:overworld").expect("the overworld preset exists");
    let source = BiomeSource::MultiNoise(&list);
    let mut last = LastResult::default();
    let mut best = [Duration::MAX; 3];
    for _ in 0..rounds {
        let mut totals = [Duration::ZERO; 3];
        let mut carver_biomes = CarverBiomes::default();
        for index in 0..CHUNKS {
            let [x, z] = [index % 8 * 3, index / 8 * 3];
            let mut chunks: Vec<ProtoChunk> = Vec::new();
            for neighbor in 0..9 {
                let mut chunk = ProtoChunk::new(x + neighbor % 3 - 1, z + neighbor / 3 - 1, -64, 384);
                let start = Instant::now();
                source.create_biomes(&state, &mut chunk, &mut last);
                if neighbor == 4 {
                    totals[0] += start.elapsed();
                }
                chunks.push(chunk);
            }
            let region = BiomeRegion::new(0, std::array::from_fn(|index| &chunks[index]));
            let mut chunk = chunks.swap_remove(4);
            let start = Instant::now();
            upscale_biomes(&region, &mut chunk);
            let upscaled = Instant::now();
            generator.build_terrain(&state, &source, &mut last, &mut carver_biomes, &mut chunk);
            totals[1] += upscaled - start;
            totals[2] += upscaled.elapsed();
        }
        for (best, total) in best.iter_mut().zip(totals) {
            *best = (*best).min(total);
        }
    }
    for (step, total) in STEPS.iter().zip(best) {
        println!("{step} {:.3} ms", total.as_secs_f64() * 1000.0 / f64::from(CHUNKS));
    }
}
