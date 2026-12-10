use sha2::{Digest, Sha256};

use crate::biome::{Biome, biome_names};
use crate::chunk::{ChunkBiomes, ProtoChunk, SECTION_QUARTS, SectionBiomes};

const MULTIPLIER: i64 = 6_364_136_223_846_793_005;
const INCREMENT: i64 = 1_442_695_040_888_963_407;
const CORNERS: i32 = 8;
const FIDDLE_RANGE: i64 = 1024;
const FIDDLE_SCALE: f64 = 0.9;
const REGION_SIDE: i32 = 3;
const SECTION_BIOMES: usize = 64;
const WORD_BITS: usize = 64;

pub struct BiomeRegion {
    center: [i32; 2],
    zoom_seed: i64,
    min_quart_y: i32,
    max_quart_y: i32,
    chunks: Vec<Vec<[Biome; SECTION_BIOMES]>>,
    possible: BiomeMask,
}

impl BiomeRegion {
    pub fn new(seed: i64, chunks: [&ProtoChunk; 9]) -> BiomeRegion {
        BiomeRegion::of(seed, chunks.map(ProtoChunk::biomes))
    }

    pub fn of(seed: i64, chunks: [ChunkBiomes; 9]) -> BiomeRegion {
        let center = &chunks[4];
        for (index, chunk) in chunks.iter().enumerate() {
            let index = index as i32;
            assert!(
                chunk.x() == center.x() + index % REGION_SIDE - 1
                    && chunk.z() == center.z() + index / REGION_SIDE - 1,
                "the region's chunks are listed row by row around the center"
            );
            assert!(
                chunk.min_y() == center.min_y() && chunk.height() == center.height(),
                "the region's chunks share one height"
            );
        }
        let center_xz = [center.x(), center.z()];
        let min_quart_y = center.min_y() >> 2;
        let max_quart_y = min_quart_y + (center.height() >> 2) - 1;
        let chunks: Vec<Vec<[Biome; SECTION_BIOMES]>> = chunks.into_iter().map(|chunk| chunk.sections).collect();
        let possible = BiomeMask::of(chunks.iter().flatten().flatten().copied());
        BiomeRegion {
            center: center_xz,
            zoom_seed: obfuscate_seed(seed),
            min_quart_y,
            max_quart_y,
            chunks,
            possible,
        }
    }

    pub fn possible_biomes(&self) -> &BiomeMask {
        &self.possible
    }

    pub fn noise_biome(&self, x: i32, y: i32, z: i32) -> Biome {
        let column = [(x >> 2) - self.center[0] + 1, (z >> 2) - self.center[1] + 1];
        assert!(
            column.iter().all(|offset| (0..REGION_SIDE).contains(offset)),
            "the biome at quart {x},{z} is outside the region"
        );
        let sections = &self.chunks[(column[1] * REGION_SIDE + column[0]) as usize];
        let y = y.clamp(self.min_quart_y, self.max_quart_y);
        let section = ((y - self.min_quart_y) / SECTION_QUARTS) as usize;
        sections[section][(((y & 3) << 4) | ((z & 3) << 2) | (x & 3)) as usize]
    }

    pub fn biome(&self, x: i32, y: i32, z: i32) -> Biome {
        let [x, y, z] = zoomed_quart([x, y, z], self.zoom_seed);
        self.noise_biome(x, y, z)
    }
}

/// 26.4's biomes step (ChunkStatusTasks.upscaleBiomes through CachedChunkBiomeResolver.fillSection): each section's
/// block biomes, zoomed from the noise biomes of the chunk and its neighbours. A section whose 6³ quart neighbourhood
/// holds one biome is that biome; otherwise each 4³ interpolation cell whose 8 corners agree is filled whole, and the
/// rest is zoomed block by block, which is what BiomeManager.getBiome gives.
pub fn upscale_biomes(region: &BiomeRegion, chunk: &mut ProtoChunk) {
    let [min_quart_x, min_quart_z] = [chunk.x() << 2, chunk.z() << 2];
    let (min_x, min_z) = (chunk.x() << 4, chunk.z() << 4);
    for section in 0..chunk.section_count() {
        let min_y = chunk.section_y(section) << 4;
        let min_quart_y = min_y >> 2;
        // Margin coordinates: 0 is the quart before the chunk's (or section's) first one.
        let noise = |x: i32, y: i32, z: i32| region.noise_biome(min_quart_x - 1 + x, min_quart_y - 1 + y, min_quart_z - 1 + z);
        let mut seen: Vec<Biome> = Vec::with_capacity(1);
        for x in 0..6 {
            for z in 0..6 {
                for y in 0..6 {
                    let biome = noise(x, y, z);
                    if !seen.contains(&biome) {
                        seen.push(biome);
                    }
                }
            }
        }
        let bits = crate::chunk::ceil_log2(seen.len());
        let mut biomes = SectionBiomes::with_bits(noise(1, 1, 1), bits);
        if seen.len() > 1 {
            for quart_x in 0..5 {
                let (from_x, to_x) = interpolation_cell(quart_x);
                for quart_z in 0..5 {
                    let (from_z, to_z) = interpolation_cell(quart_z);
                    for quart_y in 0..5 {
                        let (from_y, to_y) = interpolation_cell(quart_y);
                        let corner = noise(quart_x, quart_y, quart_z);
                        let uniform = (0..8).all(|corner_index| {
                            noise(quart_x + (corner_index >> 2 & 1), quart_y + (corner_index >> 1 & 1), quart_z + (corner_index & 1)) == corner
                        });
                        if uniform {
                            biomes.fill([from_x, from_y, from_z], [to_x, to_y, to_z], corner);
                        } else {
                            for x in from_x..=to_x {
                                for z in from_z..=to_z {
                                    for y in from_y..=to_y {
                                        let [quart_x, quart_y, quart_z] =
                                            zoomed_quart_summed([min_x + x, min_y + y, min_z + z], region.zoom_seed, SumOrder::Xyz);
                                        biomes.set(x, y, z, region.noise_biome(quart_x, quart_y, quart_z));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        chunk.set_section_biomes(section, biomes);
    }
}

/// getInterpolationCellStart and getInterpolationCellEnd: the blocks within 2 of a quart's corner, inside the section.
fn interpolation_cell(quart: i32) -> (i32, i32) {
    ((quart * 4 - 2).max(0), (quart * 4 + 2).min(16) - 1)
}

#[derive(Clone, PartialEq, Eq)]
pub struct BiomeMask(Box<[u64]>);

impl BiomeMask {
    pub fn empty() -> BiomeMask {
        BiomeMask(vec![0; biome_names().len().div_ceil(WORD_BITS)].into_boxed_slice())
    }

    pub fn all() -> BiomeMask {
        BiomeMask(vec![u64::MAX; biome_names().len().div_ceil(WORD_BITS)].into_boxed_slice())
    }

    pub fn of(biomes: impl IntoIterator<Item = Biome>) -> BiomeMask {
        let mut mask = BiomeMask::empty();
        for biome in biomes {
            mask.insert(biome);
        }
        mask
    }

    pub fn insert(&mut self, biome: Biome) {
        let biome = usize::from(biome);
        self.0[biome / WORD_BITS] |= 1 << (biome % WORD_BITS);
    }

    pub fn has(&self, biome: Biome) -> bool {
        let biome = usize::from(biome);
        self.0.get(biome / WORD_BITS).is_some_and(|word| word & (1 << (biome % WORD_BITS)) != 0)
    }

    pub fn intersects(&self, other: &BiomeMask) -> bool {
        self.0.iter().zip(other.0.iter()).any(|(word, other)| word & other != 0)
    }

    pub fn is_within(&self, other: &BiomeMask) -> bool {
        self.0.iter().enumerate().all(|(index, word)| word & !other.0.get(index).copied().unwrap_or(0) == 0)
    }
}

pub fn obfuscate_seed(seed: i64) -> i64 {
    let digest = Sha256::digest(seed.to_le_bytes());
    i64::from_le_bytes(digest[..8].try_into().expect("a SHA-256 digest has 32 bytes"))
}

#[derive(Clone, Copy, Default)]
struct Remembered {
    filled: bool,
    block: [i32; 3],
    seed: i64,
    quart: [i32; 3],
}

const REMEMBERED: usize = 4096;

thread_local! {
    static REMEMBERED_QUARTS: std::cell::RefCell<Box<[Remembered]>> = std::cell::RefCell::new(vec![Remembered::default(); REMEMBERED].into_boxed_slice());
}

pub fn remembered_zoomed_quart(block: [i32; 3], seed: i64) -> [i32; 3] {
    let [x, y, z] = block;
    let mixed = (x.wrapping_mul(73_856_093) ^ y.wrapping_mul(19_349_663) ^ z.wrapping_mul(83_492_791)) as u32;
    let slot = mixed as usize % REMEMBERED;
    REMEMBERED_QUARTS.with(|remembered| {
        let mut remembered = remembered.borrow_mut();
        let entry = &mut remembered[slot];
        if !(entry.filled && entry.block == block && entry.seed == seed) {
            *entry = Remembered { filled: true, block, seed, quart: zoomed_quart(block, seed) };
        }
        entry.quart
    })
}

pub fn zoomed_quart(block: [i32; 3], seed: i64) -> [i32; 3] {
    zoomed_quart_summed(block, seed, SumOrder::Zyx)
}

/// BiomeManager sums the squared fiddled distances z first; 26.4's CachedChunkBiomeResolver sums them x first.
#[derive(Clone, Copy)]
enum SumOrder {
    Zyx,
    Xyz,
}

fn zoomed_quart_summed([x, y, z]: [i32; 3], seed: i64, order: SumOrder) -> [i32; 3] {
    let shifted = [x - 2, y - 2, z - 2];
    let parent = shifted.map(|value| value >> 2);
    let fraction = shifted.map(|value| f64::from(value & 3) / 4.0);
    let mut closest = 0;
    let mut closest_distance = f64::INFINITY;
    for corner in 0..CORNERS {
        let even = [corner & 4 == 0, corner & 2 == 0, corner & 1 == 0];
        let cell = [0, 1, 2].map(|axis| parent[axis] + i32::from(!even[axis]));
        let offset = [0, 1, 2].map(|axis| if even[axis] { fraction[axis] } else { fraction[axis] - 1.0 });
        let distance = fiddled_distance(seed, cell, offset, order);
        if closest_distance > distance {
            closest = corner;
            closest_distance = distance;
        }
    }
    [
        parent[0] + i32::from(closest & 4 != 0),
        parent[1] + i32::from(closest & 2 != 0),
        parent[2] + i32::from(closest & 1 != 0),
    ]
}

fn next(value: i64, addend: i64) -> i64 {
    value
        .wrapping_mul(value.wrapping_mul(MULTIPLIER).wrapping_add(INCREMENT))
        .wrapping_add(addend)
}

fn fiddled_distance(seed: i64, [x, y, z]: [i32; 3], [dx, dy, dz]: [f64; 3], order: SumOrder) -> f64 {
    let mut value = seed;
    for coordinate in [x, y, z, x, y, z] {
        value = next(value, i64::from(coordinate));
    }
    let fiddle_x = fiddle(value);
    value = next(value, seed);
    let fiddle_y = fiddle(value);
    value = next(value, seed);
    let fiddle_z = fiddle(value);
    match order {
        SumOrder::Zyx => square(dz + fiddle_z) + square(dy + fiddle_y) + square(dx + fiddle_x),
        SumOrder::Xyz => square(dx + fiddle_x) + square(dy + fiddle_y) + square(dz + fiddle_z),
    }
}

fn fiddle(value: i64) -> f64 {
    let uniform = (value >> 24).rem_euclid(FIDDLE_RANGE) as f64 / FIDDLE_RANGE as f64;
    (uniform - 0.5) * FIDDLE_SCALE
}

fn square(value: f64) -> f64 {
    value * value
}
