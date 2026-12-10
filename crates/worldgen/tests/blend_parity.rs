use std::collections::HashMap;
use std::sync::Arc;

use calcite_data::{Block, BlockState};
use calcite_parity::{compare_lines, run_java};
use calcite_physics::BlockGetter;
use calcite_worldgen::biome::{biome, biome_name};
use calcite_worldgen::blending::{BlendingData, Blender, CarvingFilter, DIRECTION8, HEIGHT_RANGE_CHUNKS, OldArea, OldChunk, Packed, Sides};
use calcite_worldgen::definition::settings;
use calcite_worldgen::{Biome, BiomeRegion, BiomeSource, CarverBiomes, HeightmapKind, LastResult, NoiseGenerator, ParameterList, ProtoChunk, RandomState};

const SEEDS: [i64; 2] = [0, 20_261_106];
const TARGETS: [[i32; 2]; 11] = [[0, 0], [0, 1], [1, 2], [3, 4], [4, 4], [6, 6], [1, -3], [0, -4], [-1, -7], [7, 0], [2, 9]];
const COLUMNS: [[i32; 2]; 4] = [[0, 0], [7, 9], [15, 15], [3, 12]];
const MIN_Y: i32 = -64;
const HEIGHT: i32 = 384;
const OLD_BIOMES: [&str; 12] = [
    "plains",
    "desert",
    "forest",
    "ocean",
    "river",
    "snowy_plains",
    "jungle",
    "badlands",
    "mushroom_fields",
    "dark_forest",
    "swamp",
    "taiga",
];
const SURFACES: [&str; 11] = [
    "grass_block",
    "sand",
    "gravel",
    "stone",
    "snow_block",
    "podzol",
    "mycelium",
    "terracotta",
    "red_sand",
    "coarse_dirt",
    "andesite",
];
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;

fn fnv(hash: u64, value: i64) -> u64 {
    (hash ^ (value as u64 & 0xFFFF_FFFF)).wrapping_mul(0x0100_0000_01b3)
}

fn is_old([x, z]: [i32; 2]) -> bool {
    (-6..=-1).contains(&x) && (-6..=8).contains(&z) || [[4, 5], [5, 5], [0, -3]].contains(&[x, z])
}

fn state(name: &str) -> BlockState {
    Block::from_name(&format!("minecraft:{name}")).expect("the block exists").default_state()
}

fn old_block(x: i32, y: i32, z: i32, empty: bool) -> &'static str {
    if y == 0 {
        return "bedrock";
    }
    if empty {
        return "air";
    }
    let h = 52 + (x * 3 + z * 5).rem_euclid(17) + (x * z).rem_euclid(7);
    let kind = (x * 31 + z * 17).rem_euclid(11) as usize;
    let andesite = (x + z).rem_euclid(13) == 0;
    if y < h - 3 {
        if (x + y * 3 + z * 7).rem_euclid(23) == 0 {
            return "air";
        }
        if (x * 5 + y + z * 3).rem_euclid(41) == 0 {
            return "lava";
        }
        return if andesite { "andesite" } else { "stone" };
    }
    if y < h {
        return if andesite || kind == 10 { "andesite" } else { "dirt" };
    }
    if y == h {
        return if andesite { "andesite" } else { SURFACES[kind] };
    }
    if y <= 62 {
        return "water";
    }
    let above = y - h;
    match (x * 13 + z * 29).rem_euclid(19) {
        0 if above <= 4 => "oak_log",
        0 if above <= 6 => "oak_leaves",
        1 if above == 1 => "dandelion",
        2 if above == 1 => "snow",
        3 if above == 1 => "stone_slab",
        4 if above <= 2 => "brown_mushroom_block",
        5 if above == 1 => "glass",
        _ => "air",
    }
}

fn old_biome([x, y, z]: [i32; 3]) -> Biome {
    if !(0..64).contains(&y) {
        return biome("minecraft:plains");
    }
    biome(&format!("minecraft:{}", OLD_BIOMES[(x * 3 + z * 5 + y).rem_euclid(OLD_BIOMES.len() as i32) as usize]))
}

fn saved_heights([x, z]: [i32; 2]) -> Option<[f32; 16]> {
    ([x, z] == [-1, 2]).then(|| std::array::from_fn(|i| if i % 3 == 0 { f32::MAX } else { 60.0 + i as f32 * 1.5 }))
}

fn saved(pos: [i32; 2]) -> Packed {
    Packed { min_section: 0, max_section: 16, heights: saved_heights(pos) }
}

struct Old {
    chunk: ProtoChunk,
    primed: bool,
}

impl BlockGetter for Old {
    fn block_state(&self, [x, y, z]: [i32; 3]) -> BlockState {
        self.chunk.block_state(x & 15, y, z & 15)
    }
}

impl OldChunk for Old {
    fn primed_world_surface_wg(&self, x: i32, z: i32) -> Option<i32> {
        self.primed.then(|| self.chunk.height_at(HeightmapKind::WorldSurfaceWg, x & 15, z & 15))
    }

    fn noise_biome(&self, quart: [i32; 3]) -> Biome {
        self.chunk.noise_biome(quart)
    }
}

fn old_chunk([chunk_x, chunk_z]: [i32; 2]) -> Old {
    let mut chunk = ProtoChunk::new(chunk_x, chunk_z, MIN_Y, HEIGHT);
    let empty = [chunk_x, chunk_z] == [5, 5];
    let mut states = HashMap::new();
    for y in 0..256 {
        for z in 0..16 {
            for x in 0..16 {
                let name = old_block(chunk_x * 16 + x, y, chunk_z * 16 + z, empty);
                if name != "air" {
                    let block = *states.entry(name).or_insert_with(|| state(name));
                    chunk.set_block_state(x, y, z, block);
                }
            }
        }
    }
    for section in 0..chunk.section_count() {
        let quart_y = chunk.section_y(section) << 2;
        for y in 0..4 {
            for z in 0..4 {
                for x in 0..4 {
                    let quart = [(chunk_x << 2) + x, quart_y + y, (chunk_z << 2) + z];
                    chunk.set_biome(section, x, y, z, old_biome(quart));
                }
            }
        }
    }
    let primed = (chunk_x * 3 + chunk_z).rem_euclid(4) != 0;
    if primed {
        chunk.prime_heightmaps(&[HeightmapKind::WorldSurfaceWg]);
    }
    Old { chunk, primed }
}

#[derive(Default)]
struct World {
    data: HashMap<[i32; 2], Arc<BlendingData>>,
}

impl World {
    fn data(&mut self, pos: [i32; 2]) -> Arc<BlendingData> {
        let entry = self.data.entry(pos).or_insert_with(|| {
            let mut data = BlendingData::unpack(&saved(pos));
            let sides = Sides::of(|[dx, dz]| !is_old([pos[0] + dx, pos[1] + dz]));
            data.calculate(&old_chunk(pos), sides);
            Arc::new(data)
        });
        Arc::clone(entry)
    }

    fn blender(&mut self, [x, z]: [i32; 2]) -> Option<Blender> {
        let range = HEIGHT_RANGE_CHUNKS;
        let around = (x - range..=x + range).any(|other_x| (z - range..=z + range).any(|other_z| is_old([other_x, other_z])));
        if !around {
            return None;
        }
        let mut found = Vec::new();
        for dx in -range..=range {
            for dz in -range..=range {
                let other = [x + dx, z + dz];
                if Blender::in_range([dx, dz]) && is_old(other) {
                    found.push((other, self.data(other)));
                }
            }
        }
        let area = |pos: [i32; 2]| is_old(pos).then(|| OldArea::of(&saved(pos)));
        let sides: Vec<([i32; 2], OldArea)> = DIRECTION8
            .iter()
            .filter_map(|&(_, step)| area([x + step[0], z + step[1]]).map(|area| (step, area)))
            .collect();
        Blender::new([x, z], found, CarvingFilter::new(area([x, z]), &sides))
    }

    fn print_old(&mut self, out: &mut Vec<String>) {
        for x in -6..=5 {
            for z in -6..=8 {
                if !is_old([x, z]) {
                    continue;
                }
                let packed = self.data.get(&[x, z]).map_or_else(|| BlendingData::unpack(&saved([x, z])).pack(), |data| data.pack());
                let mut line = format!("old {x},{z} {}..{}", packed.min_section, packed.max_section);
                for height in packed.heights.iter().flatten() {
                    line.push_str(&format!(" {}", height.to_bits() as i32));
                }
                out.push(line);
            }
        }
    }
}

fn print_blender(out: &mut Vec<String>, prefix: &str, blender: Option<&Blender>, [chunk_x, chunk_z]: [i32; 2]) {
    let [min_x, min_z] = [chunk_x * 16, chunk_z * 16];
    let mut line = format!("{prefix} offsets");
    for cell_z in 0..5 {
        for cell_x in 0..5 {
            let [alpha, offset] = match blender {
                Some(blender) => {
                    let output = blender.offset_and_factor(min_x + cell_x * 4, min_z + cell_z * 4);
                    [output.alpha, output.offset]
                }
                None => [1.0, 0.0],
            };
            line.push_str(&format!(" {}/{}", alpha.to_bits() as i32, offset.to_bits() as i32));
        }
    }
    out.push(line);
    for y in (MIN_Y..MIN_Y + HEIGHT).step_by(2) {
        let mut hash = FNV_OFFSET;
        for z in 0..16 {
            for x in 0..16 {
                let noise = ((x * 7 + y + z * 3).rem_euclid(11) - 5) as f32 * 0.1;
                let value = blender.map_or(noise, |blender| blender.density(min_x + x, y, min_z + z, noise));
                hash = fnv(hash, i64::from(value.to_bits()));
            }
        }
        out.push(format!("{prefix} density {y}={}", hash as i64));
    }
    for quart_y in ((MIN_Y >> 2)..((MIN_Y + HEIGHT) >> 2)).step_by(3) {
        let names: Vec<&str> = (0..4)
            .flat_map(|z| (0..4).map(move |x| [x, z]))
            .map(|[x, z]| {
                blender
                    .and_then(|blender| blender.biome([(chunk_x << 2) + x, quart_y, (chunk_z << 2) + z]))
                    .map_or("-", biome_name)
            })
            .collect();
        out.push(format!("{prefix} biomes {quart_y}={}", names.join(" ")));
    }
    let Some(filter) = blender.and_then(Blender::carving_filter) else {
        out.push(format!("{prefix} carving none"));
        return;
    };
    for y in (MIN_Y..MIN_Y + HEIGHT).step_by(4) {
        let mut hash = FNV_OFFSET;
        for z in 0..16 {
            for x in 0..16 {
                hash = fnv(hash, i64::from(filter.test(min_x + x, y, min_z + z)));
            }
        }
        out.push(format!("{prefix} carving {y}={}", hash as i64));
    }
}

fn print(out: &mut Vec<String>, prefix: &str, chunk: &mut ProtoChunk) {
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
        let block_biomes = section.block_biomes().expect("the chunk has block biomes");
        let mut runs: Vec<(&str, usize)> = Vec::new();
        for [x, y, z] in (0..16).flat_map(|y| (0..16).flat_map(move |z| (0..16).map(move |x| [x, y, z]))) {
            let name = biome_name(block_biomes.get(x, y, z));
            match runs.last_mut() {
                Some((previous, run)) if *previous == name => *run += 1,
                _ => runs.push((name, 1)),
            }
        }
        let names: Vec<String> = runs.iter().map(|(name, run)| format!("{name}*{run}")).collect();
        let marks = chunk.post_processing(index);
        let post = marks.iter().fold(FNV_OFFSET, |hash, &mark| fnv(hash, i64::from(mark)));
        out.push(format!("{prefix} section {section_y} blocks={} post={}:{}", hash as i64, marks.len(), post as i64));
        out.push(format!("{prefix} section {section_y} biomes={}", names.join(" ")));
    }
    chunk.prime_heightmaps(&HeightmapKind::FINAL);
    let keys = ["WORLD_SURFACE_WG", "OCEAN_FLOOR_WG", "WORLD_SURFACE", "OCEAN_FLOOR", "MOTION_BLOCKING", "MOTION_BLOCKING_NO_LEAVES"];
    for (kind, key) in HeightmapKind::WORLDGEN.into_iter().chain(HeightmapKind::FINAL).zip(keys) {
        let heights: Vec<String> = (0..16)
            .flat_map(|z| (0..16).map(move |x| [x, z]))
            .map(|[x, z]| chunk.first_available(kind, x, z).to_string())
            .collect();
        out.push(format!("{prefix} heightmap {key}={}", heights.join(",")));
    }
    for [x, z] in COLUMNS {
        let ids: Vec<String> = (MIN_Y..MIN_Y + HEIGHT).map(|y| chunk.block_state(x, y, z).id().to_string()).collect();
        out.push(format!("{prefix} column {x},{z}={}", ids.join(",")));
    }
}

struct Generation<'g> {
    seed: i64,
    state: RandomState,
    generator: NoiseGenerator,
    source: BiomeSource<'g>,
    last: LastResult,
    carver_biomes: CarverBiomes,
}

impl Generation<'_> {
    fn terrain(&mut self, world: &mut World, out: &mut Vec<String>, [x, z]: [i32; 2]) {
        let prefix = format!("{} {x},{z}", self.seed);
        let mut chunks = Vec::new();
        let mut center = None;
        for index in 0..9 {
            let pos = [x + index % 3 - 1, z + index / 3 - 1];
            if is_old(pos) {
                chunks.push(old_chunk(pos).chunk);
                continue;
            }
            let mut chunk = ProtoChunk::new(pos[0], pos[1], MIN_Y, HEIGHT);
            let blender = world.blender(pos);
            self.source.create_blended_biomes(&self.state, blender.as_ref(), &mut chunk, &mut self.last);
            chunks.push(chunk);
            if index == 4 {
                center = blender;
            }
        }
        print_blender(out, &prefix, center.as_ref(), [x, z]);
        let region = BiomeRegion::new(self.seed, std::array::from_fn(|index| &chunks[index]));
        let chunk = &mut chunks[4];
        calcite_worldgen::upscale_biomes(&region, chunk);
        self.generator.build_blended_terrain(
            &self.state,
            &self.source,
            (&mut self.last, &mut self.carver_biomes),
            (None, center.as_ref()),
            chunk,
        );
        print(out, &prefix, chunk);
    }
}

#[test]
fn blending_matches_vanilla() {
    calcite_parity::install_reference();
    let settings = settings("minecraft:overworld").expect("the overworld settings exist");
    let list = ParameterList::preset("minecraft:overworld").expect("the overworld preset exists");
    let mut world = World::default();
    let mut out = Vec::new();
    for seed in SEEDS {
        let mut generation = Generation {
            seed,
            state: RandomState::new(seed, settings),
            generator: NoiseGenerator::new(settings),
            source: BiomeSource::MultiNoise(&list),
            last: LastResult::default(),
            carver_biomes: CarverBiomes::default(),
        };
        for target in TARGETS {
            generation.terrain(&mut world, &mut out, target);
        }
    }
    world.print_old(&mut out);
    let vanilla = run_java(env!("CARGO_MANIFEST_DIR"), "tests/BlendParity.java", &[], &[]);
    let differing: Vec<_> = vanilla.iter().zip(&out).filter(|(expected, actual)| expected != actual).collect();
    for (expected, actual) in differing.iter().take(20) {
        println!("vanilla: {expected}\nours:    {actual}");
    }
    println!("{} of {} lines differ", differing.len(), vanilla.len());
    compare_lines(&vanilla, &out);
}
