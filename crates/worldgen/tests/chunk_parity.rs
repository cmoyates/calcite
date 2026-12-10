use std::collections::BTreeSet;

use calcite_parity::{compare_lines, run_java};
use calcite_worldgen::biome::biome_name;
use calcite_worldgen::definition::{CLIMATE_BIOMES, CLIMATE_PRESETS, settings};
use calcite_worldgen::{
    BiomeRegion, BiomeSource, CarverBiomes, ChunkStatus, HeightmapKind, LastResult, NoiseGenerator, ParameterList, ProtoChunk, RandomState,
    upscale_biomes,
};

const SEEDS: [i64; 6] = [0, 1, -1, 42, 123_456_789, -8_935_476_845_738_935];
const SETTINGS: [&str; 7] = [
    "overworld",
    "nether",
    "end",
    "caves",
    "floating_islands",
    "amplified",
    "large_biomes",
];
const CHUNKS: [[i32; 2]; 6] = [[0, 0], [-1, -1], [-3, -7], [5, 12], [100, -40], [-1_234_567, 1_500_000]];
const FEATURE_CHUNKS: [[i32; 2]; 15] = [
    [-136, 147],
    [5, -219],
    [37, -109],
    [26, -111],
    [-90, -143],
    [23, -19],
    [-1, -11],
    [41, 52],
    [-211, 205],
    [-39, -62],
    [-114, 145],
    [-32, -20],
    [-24, -24],
    [-12, 9],
    [0, 18],
];
const COLUMNS: [[i32; 2]; 4] = [[0, 0], [7, 9], [15, 15], [3, 12]];
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;

fn fnv(hash: u64, value: i64) -> u64 {
    (hash ^ (value as u64 & 0xFFFF_FFFF)).wrapping_mul(0x0100_0000_01b3)
}

fn dimension(name: &str) -> [i32; 2] {
    match name {
        "nether" | "end" => [0, 256],
        _ => [-64, 384],
    }
}

struct Lists {
    overworld: ParameterList,
    nether: ParameterList,
    overworld_last: LastResult,
    nether_last: LastResult,
}

impl Lists {
    fn source(&mut self, name: &str) -> (BiomeSource<'_>, Option<&mut LastResult>) {
        match name {
            "nether" => (BiomeSource::MultiNoise(&self.nether), Some(&mut self.nether_last)),
            "end" => (BiomeSource::the_end(), None),
            _ => (BiomeSource::MultiNoise(&self.overworld), Some(&mut self.overworld_last)),
        }
    }
}

/// The center of 3x3 chunks at noise_biomes, upscaled to block biomes (26.4 upscaleBiomes).
fn center(seed: i64, source: &BiomeSource, state: &RandomState, last: &mut LastResult, name: &str, [x, z]: [i32; 2]) -> ProtoChunk {
    let [min_y, height] = dimension(name);
    let mut chunks: Vec<ProtoChunk> = (0..9)
        .map(|index| {
            let mut chunk = ProtoChunk::new(x + index % 3 - 1, z + index / 3 - 1, min_y, height);
            source.create_biomes(state, &mut chunk, last);
            chunk.set_status(ChunkStatus::NoiseBiomes);
            chunk
        })
        .collect();
    let region = BiomeRegion::new(seed, std::array::from_fn(|index| &chunks[index]));
    let mut center = chunks.swap_remove(4);
    upscale_biomes(&region, &mut center);
    center.set_status(ChunkStatus::Biomes);
    center
}

fn run_length<T: PartialEq + std::fmt::Display>(values: impl Iterator<Item = T>) -> String {
    let mut parts = Vec::new();
    let mut previous: Option<(T, usize)> = None;
    for value in values {
        previous = match previous {
            Some((known, run)) if known == value => Some((known, run + 1)),
            Some((known, run)) => {
                parts.push(format!("{known}*{run}"));
                Some((value, 1))
            }
            None => Some((value, 1)),
        };
    }
    if let Some((known, run)) = previous {
        parts.push(format!("{known}*{run}"));
    }
    parts.join(" ")
}

fn print(out: &mut Vec<String>, prefix: &str, chunk: &ProtoChunk) {
    let (min_quart_y, quart_height) = (chunk.min_y() >> 2, chunk.height() >> 2);
    let quarts = (0..quart_height).flat_map(|y| (0..4).flat_map(move |z| (0..4).map(move |x| [x, y, z])));
    let names = run_length(quarts.map(|[x, y, z]| biome_name(chunk.noise_biome([(chunk.x() << 2) + x, min_quart_y + y, (chunk.z() << 2) + z]))));
    out.push(format!("{prefix} noise_biomes={names}"));
    for index in 0..chunk.section_count() {
        let section = chunk.section(index);
        let section_y = chunk.section_y(index);
        let mut hash = FNV_OFFSET;
        for y in 0..16 {
            for z in 0..16 {
                for x in 0..16 {
                    hash = fnv(hash, i64::from(section.block_state(x, y, z).id()));
                }
            }
        }
        out.push(format!("{prefix} section {section_y} blocks={}", hash as i64));
        let block_biomes = section.block_biomes().expect("the chunk has block biomes");
        let biomes = (0..16).flat_map(|y| (0..16).flat_map(move |z| (0..16).map(move |x| [x, y, z])));
        let names = run_length(biomes.map(|[x, y, z]| biome_name(block_biomes.get(x, y, z))));
        out.push(format!("{prefix} section {section_y} biomes={names}"));
        let marks = chunk.post_processing(index);
        let post = marks.iter().fold(FNV_OFFSET, |hash, &mark| fnv(hash, i64::from(mark)));
        out.push(format!("{prefix} section {section_y} post={}:{}", marks.len(), post as i64));
    }
    for (kind, key) in HeightmapKind::WORLDGEN.into_iter().zip(["WORLD_SURFACE_WG", "OCEAN_FLOOR_WG"]) {
        let heights: Vec<String> = (0..16)
            .flat_map(|z| (0..16).map(move |x| [x, z]))
            .map(|[x, z]| chunk.first_available(kind, x, z).to_string())
            .collect();
        out.push(format!("{prefix} heightmap {key}={}", heights.join(",")));
    }
    for [x, z] in COLUMNS {
        let ids = (chunk.min_y()..=chunk.max_y()).map(|y| chunk.block_state(x, y, z).id());
        out.push(format!("{prefix} column {x},{z}={}", run_length(ids)));
    }
}

fn print_final(out: &mut Vec<String>, prefix: &str, chunk: &mut ProtoChunk) {
    chunk.prime_heightmaps(&HeightmapKind::FINAL);
    let keys = ["WORLD_SURFACE", "OCEAN_FLOOR", "MOTION_BLOCKING", "MOTION_BLOCKING_NO_LEAVES"];
    for (kind, key) in HeightmapKind::FINAL.into_iter().zip(keys) {
        let heights: Vec<String> = (0..16)
            .flat_map(|z| (0..16).map(move |x| [x, z]))
            .map(|[x, z]| chunk.first_available(kind, x, z).to_string())
            .collect();
        out.push(format!("{prefix} heightmap {key}={}", heights.join(",")));
    }
}

#[derive(Default)]
struct Coverage {
    biomes: BTreeSet<&'static str>,
    states: BTreeSet<u16>,
    marked_chunks: usize,
    marks: usize,
}

impl Coverage {
    fn add(&mut self, chunk: &ProtoChunk) {
        let mut marks = 0;
        for index in 0..chunk.section_count() {
            let section = chunk.section(index);
            for y in 0..16 {
                for z in 0..16 {
                    for x in 0..16 {
                        self.states.insert(section.block_state(x, y, z).id());
                    }
                }
            }
            if let Some(biomes) = section.block_biomes() {
                self.biomes.extend(biomes.palette().iter().map(|&biome| biome_name(biome)));
            }
            marks += chunk.post_processing(index).len();
        }
        self.marks += marks;
        self.marked_chunks += usize::from(marks > 0);
    }
}

fn climate(out: &mut Vec<String>) {
    for preset in &CLIMATE_PRESETS {
        for (index, entry) in preset.entries.iter().enumerate() {
            let mut line = format!("climate {} {index} {}", preset.name, CLIMATE_BIOMES[entry.biome as usize]);
            for [min, max] in &entry.space[..6] {
                line.push_str(&format!(" {min},{max}"));
            }
            line.push_str(&format!(" {}", entry.space[6][0]));
            out.push(line);
        }
    }
}

#[test]
fn chunks_match_vanilla() {
    calcite_parity::install_reference();
    let mut out = Vec::new();
    let mut coverage = Coverage::default();
    climate(&mut out);
    let mut lists = Lists {
        overworld: ParameterList::preset("minecraft:overworld").expect("the overworld preset exists"),
        nether: ParameterList::preset("minecraft:nether").expect("the nether preset exists"),
        overworld_last: LastResult::default(),
        nether_last: LastResult::default(),
    };
    for seed in SEEDS {
        for name in SETTINGS {
            let settings = settings(&format!("minecraft:{name}")).expect("the settings exist");
            let state = RandomState::new(seed, settings);
            let generator = NoiseGenerator::new(settings);
            let mut chunks = CHUNKS.to_vec();
            chunks.push([(seed.wrapping_mul(31).rem_euclid(41) - 20) as i32, (seed.wrapping_mul(17).rem_euclid(37) - 18) as i32]);
            if seed == 0 && name == "overworld" {
                chunks.extend(FEATURE_CHUNKS);
            }
            let mut carver_biomes = CarverBiomes::default();
            for pos in chunks {
                let prefix = format!("{seed} {name} {},{}", pos[0], pos[1]);
                let (source, last) = lists.source(name);
                let mut unused = LastResult::default();
                let last = last.unwrap_or(&mut unused);
                let mut uncarved = center(seed, &source, &state, last, name, pos);
                generator.fill_uncarved(&state, &mut uncarved);
                print(&mut out, &format!("{prefix} fill"), &uncarved);
                let mut chunk = center(seed, &source, &state, last, name, pos);
                generator.build_terrain(&state, &source, last, &mut carver_biomes, &mut chunk);
                print(&mut out, &format!("{prefix} terrain"), &chunk);
                print_final(&mut out, &format!("{prefix} terrain"), &mut chunk);
                coverage.add(&chunk);
            }
        }
    }
    println!(
        "coverage: {} biomes, {} block states, {} fluid updates scheduled in {} chunks",
        coverage.biomes.len(),
        coverage.states.len(),
        coverage.marks,
        coverage.marked_chunks
    );
    let vanilla = run_java(env!("CARGO_MANIFEST_DIR"), "tests/ChunkParity.java", &[], &[]);
    let differing: Vec<_> = vanilla.iter().zip(&out).filter(|(expected, actual)| expected != actual).collect();
    for (expected, actual) in differing.iter().take(40) {
        println!("vanilla: {expected}\nours:    {actual}");
    }
    println!("{} of {} lines differ", differing.len(), vanilla.len());
    compare_lines(&vanilla, &out);
}
