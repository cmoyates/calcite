use std::sync::Arc;

use calcite_data::{Block, BlockState, DimensionType, InsideRule};
use calcite_nbt::{Compound, Tag};

use crate::container::{Container, Kind, ceil_log2, palette_entries};
use crate::height_packing::HeightPacking;
use crate::upgrade_data::UpgradeData;

const FULL: &str = "minecraft:full";
pub const LIGHT_BYTES: usize = 2048;
pub const WORLDGEN_HEIGHTMAP_KEYS: [&str; 2] = ["OCEAN_FLOOR_WG", "WORLD_SURFACE_WG"];
const PLAINS: &str = "minecraft:plains";
const BIOMES: &str = "minecraft:worldgen/biome";

#[derive(Clone)]
pub struct Section {
    pub blocks: Container,
    /// 26.4: one biome per block.
    pub biomes: Container,
    /// A proto chunk's 4³ noise biomes (26.4 NoiseBiomeChunk), saved per section until the features status drops them.
    pub noise_biomes: Option<Container>,
    pub non_air: u16,
    pub fluids: u16,
    pub ticking_blocks: u16,
    pub ticking_fluids: u16,
    pub odd_shapes: u16,
    pub inside_effects: u16,
}

impl Section {
    fn new(blocks: Container, biomes: Container) -> Section {
        let mut section = Section { blocks: Container::single(0), biomes, noise_biomes: None, non_air: 0, fluids: 0, ticking_blocks: 0, ticking_fluids: 0, odd_shapes: 0, inside_effects: 0 };
        section.replace_blocks(blocks);
        section
    }

    pub fn replace_blocks(&mut self, blocks: Container) {
        [self.non_air, self.fluids, self.ticking_blocks, self.ticking_fluids, self.odd_shapes, self.inside_effects] = blocks.counts(|id| weights(state(id)));
        self.blocks = blocks;
    }

    pub fn has_only_air(&self) -> bool {
        self.non_air == 0
    }

    pub fn is_randomly_ticking(&self) -> bool {
        self.ticking_blocks > 0 || self.ticking_fluids > 0
    }

    pub fn has_odd_shapes(&self) -> bool {
        self.odd_shapes > 0
    }

    pub fn has_inside_effects(&self) -> bool {
        self.inside_effects > 0
    }
}

pub(crate) fn weights(state: BlockState) -> [u16; 6] {
    if state.is_air() {
        return [0; 6];
    }
    [
        1,
        u16::from(state.has_fluid()),
        u16::from(state.is_randomly_ticking()),
        u16::from(state.has_fluid() && state.is_fluid_randomly_ticking()),
        u16::from(state.has_large_collision_shape() || state.has_dynamic_shape()),
        u16::from(state.has_fluid() || state.block().inside_rule() != InsideRule::None),
    ]
}

fn state(id: u32) -> BlockState {
    u16::try_from(id)
        .ok()
        .and_then(BlockState::from_id)
        .or_else(|| BlockState::from_id(0))
        .expect("state 0 exists")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeightmapKind {
    WorldSurface,
    OceanFloor,
    MotionBlocking,
    MotionBlockingNoLeaves,
}

impl HeightmapKind {
    pub const ALL: [HeightmapKind; 4] = [
        HeightmapKind::WorldSurface,
        HeightmapKind::OceanFloor,
        HeightmapKind::MotionBlocking,
        HeightmapKind::MotionBlockingNoLeaves,
    ];

    pub fn key(self) -> &'static str {
        match self {
            HeightmapKind::WorldSurface => "WORLD_SURFACE",
            HeightmapKind::OceanFloor => "OCEAN_FLOOR",
            HeightmapKind::MotionBlocking => "MOTION_BLOCKING",
            HeightmapKind::MotionBlockingNoLeaves => "MOTION_BLOCKING_NO_LEAVES",
        }
    }
}

#[derive(Clone, Default)]
pub struct Kept {
    pub inhabited_time: i64,
    pub light_correct: bool,
    pub blending_data: Option<Tag>,
    pub block_ticks: Option<Tag>,
    pub fluid_ticks: Option<Tag>,
    pub post_processing: Option<Tag>,
    pub upgrade_data: Option<UpgradeData>,
    pub worldgen_heightmaps: [Option<Vec<u64>>; 2],
}

#[derive(Clone)]
pub struct Chunk {
    pub x: i32,
    pub z: i32,
    pub min_y: i32,
    pub sections: Vec<Section>,
    pub sky_light: Vec<Option<Arc<[u8; LIGHT_BYTES]>>>,
    pub block_light: Vec<Option<Arc<[u8; LIGHT_BYTES]>>>,
    pub heightmaps: [Vec<u64>; 4],
    pub block_entities: Vec<Compound>,
    pub kept: Kept,
}

impl Chunk {
    pub fn empty(x: i32, z: i32, dimension: &DimensionType) -> Chunk {
        let plains = biome_registry()
            .iter()
            .position(|name| *name == PLAINS)
            .expect("plains is a biome") as u32;
        let sections = (0..dimension.section_count())
            .map(|_| Section::new(Container::single(0), Container::single(plains)))
            .collect();
        let light_count = dimension.section_count() + 2;
        let longs = HeightPacking::for_sections(dimension.section_count()).longs();
        Chunk {
            x,
            z,
            min_y: dimension.min_y,
            sections,
            sky_light: vec![None; light_count],
            block_light: vec![None; light_count],
            heightmaps: std::array::from_fn(|_| vec![0; longs]),
            block_entities: Vec::new(),
            kept: Kept::default(),
        }
    }

    pub fn heightmap(&self, kind: HeightmapKind) -> &[u64] {
        &self.heightmaps[kind as usize]
    }

    pub fn height_packing(&self) -> HeightPacking {
        HeightPacking::for_sections(self.sections.len())
    }

    pub fn height(&self, kind: HeightmapKind, x: usize, z: usize) -> i32 {
        let stored = self.height_packing().get(self.heightmap(kind), x + z * 16);
        stored as i32 + self.min_y - 1
    }

    /// 26.4 ChunkAccess.getBiome: the block's biome, y clamped into the chunk.
    pub fn biome(&self, [x, y, z]: [i32; 3]) -> u32 {
        let max = self.min_y + self.sections.len() as i32 * 16 - 1;
        let y = y.clamp(self.min_y, max);
        let section = &self.sections[((y - self.min_y) >> 4) as usize];
        section.biomes.get((((y & 15) << 8) | ((z & 15) << 4) | (x & 15)) as usize)
    }

    /// A proto chunk's noise biome at a quart (NoiseBiomeChunk.getNoiseBiome), if it still keeps them.
    pub fn noise_biome(&self, [x, y, z]: [i32; 3]) -> Option<u32> {
        let min = self.min_y >> 2;
        let max = min + ((self.sections.len() as i32 * 16) >> 2) - 1;
        let y = y.clamp(min, max);
        let section = &self.sections[(((y << 2) >> 4) - (self.min_y >> 4)) as usize];
        let index = ((((y & 3) << 2) | (z & 3)) << 2) | (x & 3);
        section.noise_biomes.as_ref().map(|biomes| biomes.get(index as usize))
    }

    pub fn has_noise_biomes(&self) -> bool {
        self.sections.iter().any(|section| section.noise_biomes.is_some())
    }

    /// ChunkStatusTasks.dropNoiseBiomes.
    pub fn drop_noise_biomes(&mut self) {
        for section in &mut self.sections {
            section.noise_biomes = None;
        }
    }

    pub fn block(&self, x: usize, y: i32, z: usize) -> BlockState {
        let section = usize::try_from((y - self.min_y) >> 4)
            .ok()
            .and_then(|index| self.sections.get(index));
        match section {
            None => state(0),
            Some(section) => {
                let index = ((((y & 15) as usize) << 4 | z) << 4) | x;
                state(section.blocks.get(index))
            }
        }
    }
}

pub enum Loaded {
    Full(Box<Chunk>),
    NotFull,
    Failed(String),
}

#[derive(Default)]
pub struct Recoverable(pub Vec<String>);

impl Recoverable {
    fn note(&mut self, (x, y, z): (i32, i32, i32), problem: &str) {
        self.0.push(format!(
            "Recoverable errors when loading section [{x}, {y}, {z}]: {problem}"
        ));
    }
}

pub fn parse_partial(
    nbt: &Compound,
    x: i32,
    z: i32,
    dimension: &DimensionType,
    recoverable: &mut Recoverable,
) -> Result<Chunk, String> {
    parse_full(nbt, x, z, dimension, recoverable)
}

pub fn parse(
    nbt: &Compound,
    x: i32,
    z: i32,
    dimension: &DimensionType,
    recoverable: &mut Recoverable,
) -> Loaded {
    let status = nbt.string("status").map(qualified);
    if status.as_deref() != Some(FULL) {
        return Loaded::NotFull;
    }
    match parse_full(nbt, x, z, dimension, recoverable) {
        Ok(chunk) => Loaded::Full(Box::new(chunk)),
        Err(message) => Loaded::Failed(message),
    }
}

fn parse_full(
    nbt: &Compound,
    x: i32,
    z: i32,
    dimension: &DimensionType,
    recoverable: &mut Recoverable,
) -> Result<Chunk, String> {
    let section_count = dimension.section_count();
    let min_section = dimension.min_section();
    let light_count = section_count + 2;
    let biomes = biome_registry();
    let plains = biomes
        .iter()
        .position(|name| *name == PLAINS)
        .expect("plains is a biome") as u32;
    let biome_bits = ceil_log2(biomes.len());
    let block_bits = ceil_log2(BlockState::count());
    let mut sections: Vec<Option<Section>> = (0..section_count).map(|_| None).collect();
    let mut sky_light = vec![None; light_count];
    let mut block_light = vec![None; light_count];
    for section in nbt.list("sections").unwrap_or_default() {
        let Tag::Compound(section) = section else {
            continue;
        };
        let y = i32::from(section.byte("Y").unwrap_or(0));
        if let Ok(light_index) = usize::try_from(y - (min_section - 1))
            && light_index < light_count
        {
            sky_light[light_index] = light_layer(section, "SkyLight")?;
            block_light[light_index] = light_layer(section, "BlockLight")?;
        }
        let Some(index) = usize::try_from(y - min_section)
            .ok()
            .filter(|&index| index < section_count)
        else {
            continue;
        };
        let position = (x, y, z);
        let blocks = match section.compound("block_states") {
            None => Container::single(0),
            Some(states) => {
                let (palette, data) =
                    palette_entries(states).ok_or("Missing palette for block states")?;
                let palette = palette
                    .iter()
                    .map(|entry| block_entry(entry, position, recoverable))
                    .collect();
                Container::unpack(Kind::Blocks, block_bits, palette, data)?
            }
        };
        let mut biome_container = |key: &str, kind: Kind| -> Result<Option<Container>, String> {
            let Some(states) = section.compound(key) else {
                return Ok(None);
            };
            let (palette, data) = palette_entries(states).ok_or("Missing palette for biomes")?;
            let palette = palette.iter().map(|entry| biome_entry(entry, biomes, plains, position, recoverable)).collect();
            Container::unpack(kind, biome_bits, palette, data).map(Some)
        };
        let block_biomes = biome_container("biomes", Kind::Biomes)?.unwrap_or_else(|| Container::single(plains));
        let noise_biomes = biome_container("noise_biomes", Kind::NoiseBiomes)?;
        let mut loaded = Section::new(blocks, block_biomes);
        loaded.noise_biomes = noise_biomes;
        sections[index] = Some(loaded);
    }
    let sections = sections
        .into_iter()
        .map(|section| {
            section.unwrap_or_else(|| Section::new(Container::single(0), Container::single(plains)))
        })
        .collect();
    let stored_heightmaps = nbt.compound("Heightmaps");
    let expected_longs = HeightPacking::for_sections(dimension.section_count()).longs();
    let heightmaps = HeightmapKind::ALL.map(|kind| {
        stored_heightmaps
            .and_then(|heightmaps| heightmaps.long_array(kind.key()))
            .filter(|longs| longs.len() == expected_longs)
            .map_or_else(
                || vec![0; expected_longs],
                |longs| longs.iter().map(|&long| long as u64).collect(),
            )
    });
    let block_entities = nbt
        .list("block_entities")
        .unwrap_or_default()
        .iter()
        .filter_map(|entry| match entry {
            Tag::Compound(entry) => Some(entry.clone()),
            _ => None,
        })
        .collect();
    let kept = Kept {
        inhabited_time: nbt.long("InhabitedTime").unwrap_or(0),
        light_correct: nbt.boolean("isLightOn").unwrap_or(false),
        blending_data: nbt.get("blending_data").cloned(),
        block_ticks: nbt.get("block_ticks").cloned(),
        fluid_ticks: nbt.get("fluid_ticks").cloned(),
        post_processing: nbt.get("PostProcessing").cloned(),
        upgrade_data: nbt.compound("UpgradeData").map(|tag| UpgradeData::read(tag, dimension.section_count())),
        worldgen_heightmaps: WORLDGEN_HEIGHTMAP_KEYS.map(|key| {
            stored_heightmaps
                .filter(|_| nbt.string("status").map(qualified).as_deref() == Some(FULL))
                .and_then(|heightmaps| heightmaps.long_array(key))
                .filter(|longs| longs.len() == expected_longs)
                .map(|longs| longs.iter().map(|&long| long as u64).collect())
        }),
    };
    Ok(Chunk {
        x,
        z,
        min_y: dimension.min_y,
        sections,
        sky_light,
        block_light,
        heightmaps,
        block_entities,
        kept,
    })
}

fn light_layer(section: &Compound, key: &str) -> Result<Option<Arc<[u8; LIGHT_BYTES]>>, String> {
    match section.byte_array(key) {
        None => Ok(None),
        Some(bytes) if bytes.len() == LIGHT_BYTES => {
            Ok(Some(Arc::new(std::array::from_fn(|index| bytes[index] as u8))))
        }
        Some(bytes) => Err(format!(
            "DataLayer should be 2048 bytes not: {}",
            bytes.len()
        )),
    }
}

fn block_entry(entry: &Tag, position: (i32, i32, i32), recoverable: &mut Recoverable) -> u32 {
    let parsed = match entry {
        Tag::String(name) => Block::from_name(&qualified(name)).map(Block::default_state),
        Tag::Compound(state) => state.string("id").and_then(|id| {
            let mut result = Block::from_name(&qualified(id))?.default_state();
            for (property, value) in state
                .compound("properties")
                .into_iter()
                .flat_map(Compound::iter)
            {
                if let Tag::String(value) = value
                    && let Some(changed) = result.with_named(property, value)
                {
                    result = changed;
                }
            }
            Some(result)
        }),
        _ => None,
    };
    match parsed {
        Some(state) => u32::from(state.id()),
        None => {
            recoverable.note(position, "unknown block state");
            0
        }
    }
}

fn biome_entry(
    entry: &Tag,
    biomes: &[&str],
    plains: u32,
    position: (i32, i32, i32),
    recoverable: &mut Recoverable,
) -> u32 {
    let found = match entry {
        Tag::String(name) => {
            let name = qualified(name);
            biomes.iter().position(|biome| *biome == name)
        }
        _ => None,
    };
    match found {
        Some(id) => id as u32,
        None => {
            recoverable.note(position, "unknown biome");
            plains
        }
    }
}

fn qualified(name: &str) -> String {
    if name.contains(':') {
        name.to_owned()
    } else {
        format!("minecraft:{name}")
    }
}

pub fn biome_registry() -> &'static [&'static str] {
    calcite_data::synchronized_registries()
        .iter()
        .find(|registry| registry.name == BIOMES)
        .map(|registry| registry.entries)
        .expect("biomes are synchronized")
}
