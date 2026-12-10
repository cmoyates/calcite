use calcite_data::Block;
use calcite_worldgen::chunk::SECTION_BLOCKS;
use calcite_worldgen::block_entity::BlockEntity;
use calcite_worldgen::{BiomeRegion, BiomeSource, CarverBiomes, HeightmapKind, LastResult, NoiseGenerator, ProtoChunk, RandomState};

const HEIGHTMAPS: [(HeightmapKind, &str); 6] = [
    (HeightmapKind::WorldSurfaceWg, "WORLD_SURFACE_WG"),
    (HeightmapKind::WorldSurface, "WORLD_SURFACE"),
    (HeightmapKind::OceanFloorWg, "OCEAN_FLOOR_WG"),
    (HeightmapKind::OceanFloor, "OCEAN_FLOOR"),
    (HeightmapKind::MotionBlocking, "MOTION_BLOCKING"),
    (HeightmapKind::MotionBlockingNoLeaves, "MOTION_BLOCKING_NO_LEAVES"),
];
pub const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FLUIDS: [&str; 3] = ["minecraft:empty", "minecraft:water", "minecraft:lava"];

pub fn fnv(hash: u64, value: i64) -> u64 {
    (hash ^ (value as u64 & 0xFFFF_FFFF)).wrapping_mul(0x0100_0000_01b3)
}

pub fn dimension(name: &str) -> [i32; 2] {
    match name {
        "nether" | "end" => [0, 256],
        _ => [-64, 384],
    }
}

#[allow(clippy::too_many_arguments)]
pub fn terrain(
    seed: i64,
    name: &str,
    state: &RandomState,
    generator: &NoiseGenerator,
    source: &BiomeSource,
    last: &mut LastResult,
    carver_biomes: &mut CarverBiomes,
    [x, z]: [i32; 2],
) -> Vec<ProtoChunk> {
    let [min_y, height] = dimension(name);
    let mut chunks: Vec<Option<ProtoChunk>> = (0..25)
        .map(|index| {
            let mut chunk = ProtoChunk::new(x + index % 5 - 2, z + index / 5 - 2, min_y, height);
            source.create_biomes(state, &mut chunk, last);
            Some(chunk)
        })
        .collect();
    let around = |index: usize, k: usize| (index / 3 + k / 3) * 5 + index % 3 + k % 3;
    let biomes: Vec<BiomeRegion> = (0..9)
        .map(|index| BiomeRegion::new(seed, std::array::from_fn(|k| chunks[around(index, k)].as_ref().expect("the chunk is here"))))
        .collect();
    let mut region = Vec::new();
    for (index, biomes) in biomes.iter().enumerate() {
        let mut chunk = chunks[around(index, 4)].take().expect("each chunk gets its terrain once");
        calcite_worldgen::upscale_biomes(biomes, &mut chunk);
        generator.build_terrain(state, source, last, carver_biomes, &mut chunk);
        region.push(chunk);
    }
    region
}

fn describe(entity: &BlockEntity) -> String {
    let types = calcite_data::registry("minecraft:block_entity_type").expect("block entity types are a registry");
    let name = |kind: u16| types.name_of(usize::from(kind)).expect("the block entity type exists");
    match entity {
        BlockEntity::Pending => "pending".to_owned(),
        BlockEntity::Container { kind, loot_table } => match loot_table {
            Some((table, seed)) => format!("{} loot={table}:{seed}", name(*kind)),
            None => name(*kind).to_owned(),
        },
        BlockEntity::Spawner { entity } => match entity {
            Some(entity) => format!("minecraft:mob_spawner entity={entity}"),
            None => "minecraft:mob_spawner".to_owned(),
        },
        BlockEntity::Beehive { bees } => {
            let bees: Vec<String> = bees.iter().map(i32::to_string).collect();
            format!("minecraft:beehive bees={}", bees.join(","))
        }
        BlockEntity::Gateway { exit, exact } => match exit {
            Some([x, y, z]) => format!("minecraft:end_gateway exit={x},{y},{z} exact={exact}"),
            None => "minecraft:end_gateway".to_owned(),
        },
        BlockEntity::Other(kind) | BlockEntity::Loaded { kind, .. } => name(*kind).to_owned(),
    }
}

pub fn print(out: &mut Vec<String>, prefix: &str, chunk: &ProtoChunk) {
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
        let marks = chunk.post_processing(index);
        let post = marks.iter().fold(FNV_OFFSET, |hash, &mark| fnv(hash, i64::from(mark)));
        out.push(format!("{prefix} section {section_y} post={}:{}", marks.len(), post as i64));
    }
    for (kind, key) in HEIGHTMAPS {
        let heights: Vec<String> = (0..16)
            .flat_map(|z| (0..16).map(move |x| [x, z]))
            .map(|[x, z]| chunk.first_available(kind, x, z).to_string())
            .collect();
        out.push(format!("{prefix} heightmap {key}={}", heights.join(",")));
    }
    let mut entities: Vec<(&[i32; 3], &BlockEntity)> = chunk.block_entities().iter().collect();
    entities.sort_by_key(|([x, y, z], _)| (*y, *z, *x));
    for ([x, y, z], entity) in entities {
        out.push(format!("{prefix} block_entity {x},{y},{z} {}", describe(entity)));
    }
    for entity in chunk.entities() {
        let [x, y, z] = entity.position.map(|value| value.to_bits() as i64);
        let [yaw, pitch] = entity.rotation.map(|value| value.to_bits() as i32);
        out.push(format!("{prefix} entity {} {x},{y},{z} {yaw},{pitch}", entity.kind));
    }
    for tick in chunk.block_ticks().list() {
        let name = Block::from_id(tick.kind).expect("a ticked block exists").name();
        let [x, y, z] = tick.position;
        out.push(format!("{prefix} tick block {name} {x},{y},{z} 0 {}", tick.priority));
    }
    for tick in chunk.fluid_ticks().list() {
        let name = FLUIDS[usize::from(tick.kind)];
        let [x, y, z] = tick.position;
        out.push(format!("{prefix} tick fluid {name} {x},{y},{z} 0 {}", tick.priority));
    }
}

/// FNV over every non-empty section's block ids, as FeatureParity.blocks.
pub fn blocks(chunks: &[ProtoChunk]) -> i64 {
    let mut hash = FNV_OFFSET;
    let mut ids = [0_u32; SECTION_BLOCKS];
    for chunk in chunks {
        for index in 0..chunk.section_count() {
            let section = chunk.section(index);
            if section.has_only_air() {
                continue;
            }
            section.block_ids(&mut ids);
            for id in ids {
                hash = fnv(hash, i64::from(id));
            }
        }
    }
    hash as i64
}
