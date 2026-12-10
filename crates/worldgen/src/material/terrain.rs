//! 26.4 ChunkTerrainBuilder and SurfaceExtensions: one top-down pass per column that places the noise fluids,
//! the material rules' blocks and the carved blocks.

use std::sync::OnceLock;

use calcite_data::{Block, BlockState};
use calcite_random::{PositionalRandomFactory, RandomSource};

use crate::aquifer::Aquifer;
use crate::base_column::NoiseColumn;
use crate::biome::{Biome, biome};
use crate::carver::{CarvingMask, uncarvable};
use crate::chunk::ProtoChunk;
use crate::material::context::{Biomes, Context};
use crate::material::{MaterialSystem, state};
use crate::mth::{floor, min_f64};
use crate::providers::Generation;
use crate::random_state::RandomState;
use crate::temperature::melts_iceberg_slightly;
use crate::terrain::NoiseChunk;

const BADLANDS_PILLAR_BASE: f64 = 64.0;

struct Known {
    eroded_badlands: Biome,
    frozen_ocean: Biome,
    deep_frozen_ocean: Biome,
    water: Block,
    dirt: Block,
    snow_block: BlockState,
    packed_ice: BlockState,
}

fn known() -> &'static Known {
    static KNOWN: OnceLock<Known> = OnceLock::new();
    KNOWN.get_or_init(|| Known {
        eroded_badlands: biome("minecraft:eroded_badlands"),
        frozen_ocean: biome("minecraft:frozen_ocean"),
        deep_frozen_ocean: biome("minecraft:deep_frozen_ocean"),
        water: state("minecraft:water").block(),
        dirt: state("minecraft:dirt").block(),
        snow_block: state("minecraft:snow_block"),
        packed_ice: state("minecraft:packed_ice"),
    })
}

/// ChunkTerrainBuilder.setBlock: straight into the section, no heightmaps.
fn set_block(chunk: &mut ProtoChunk, x: i32, y: i32, z: i32, state: BlockState) {
    chunk.set_block_state(x & 15, y, z & 15, state);
}

impl MaterialSystem {
    /// ChunkTerrainBuilder.fillChunk.
    pub(crate) fn fill_chunk(
        &self,
        state: &RandomState,
        noise: &mut NoiseChunk,
        generation: Generation,
        mask: Option<&CarvingMask>,
        chunk: &mut ProtoChunk,
    ) {
        let known = known();
        let biomes = chunk.take_block_biomes();
        let (columns, aquifer, samplers) = noise.split();
        let volume = columns.volume;
        let expected = columns.volume_with_blocks();
        let mut context = Context::new(self, state, samplers, Biomes(&biomes), generation, expected);
        let mut column = NoiseColumn::new(volume.min_y, volume.size_y);
        for x in 0..volume.size_x {
            let block_x = volume.block_x(x);
            for z in 0..volume.size_z {
                let block_z = volume.block_z(z);
                columns.prepare((state, &mut *aquifer, &mut *context.samplers), x, z, &mut column);
                let initial_height = column.top_block_y() + 1;
                let surface_biome = biomes.biome(block_x, initial_height, block_z);
                if surface_biome == known.eroded_badlands {
                    self.extend_eroded_badlands(&mut column, block_x, block_z);
                }
                let carving = mask.map(|mask| (mask, x, z));
                self.fill_column(&mut context, (state, &mut *aquifer), chunk, &column, [block_x, block_z], carving);
                if surface_biome == known.frozen_ocean || surface_biome == known.deep_frozen_ocean {
                    let min_surface = context.min_surface_level();
                    let mut block_column = BlockColumn { chunk: &mut *chunk, x: block_x, z: block_z, carving };
                    self.extend_frozen_ocean(min_surface, surface_biome, &mut block_column, initial_height);
                }
            }
        }
        drop(context);
        chunk.restore_block_biomes(biomes);
    }

    /// ChunkTerrainBuilder.fillColumn.
    fn fill_column(
        &self,
        context: &mut Context,
        (state, aquifer): (&RandomState, &mut Aquifer),
        chunk: &mut ProtoChunk,
        column: &NoiseColumn,
        [block_x, block_z]: [i32; 2],
        carving: Option<(&CarvingMask, i32, i32)>,
    ) {
        let known = known();
        let (min_y, max_y) = (chunk.generation_min_y(), chunk.generation_max_y());
        context.update_xz(block_x, block_z, column.gradient[0], column.gradient[1]);
        let mut solid_above = 0;
        let mut fluid_height = i32::MIN;
        let mut next_ceiling = i32::MAX;
        let mut carved_top = false;
        for y in (0..=column.top_index()).rev() {
            let block_y = column.block_y(y);
            let in_range = block_y >= min_y && block_y <= max_y;
            let carved = carving.is_some_and(|(mask, x, z)| mask.is_carved(x, block_y, z));
            match column.block_for_index(y) {
                Some(BlockState::AIR) => {
                    solid_above = 0;
                    fluid_height = i32::MIN;
                    carved_top &= carved;
                }
                Some(fluid) => {
                    if fluid_height == i32::MIN {
                        fluid_height = block_y + 1;
                    }
                    if in_range {
                        set_block(chunk, block_x, block_y, block_z, fluid);
                        if column.schedule_fluid_update_for_index(y) {
                            chunk.mark_for_post_processing(block_x, block_y, block_z);
                        }
                    }
                    carved_top &= carved;
                }
                None => {
                    if y <= next_ceiling {
                        next_ceiling = column.ceiling_below_index(y);
                    }
                    solid_above += 1;
                    if !in_range {
                        continue;
                    }
                    let solid_below = y - next_ceiling + 1;
                    context.update_y(solid_above, solid_below, fluid_height, block_y);
                    let mut block = context.apply(self.root);
                    if carved && block.is_none_or(|block| !uncarvable().contains(block.block())) {
                        let position = [block_x, block_y, block_z];
                        match aquifer.compute_substance(state, context.samplers, position, 0.0) {
                            Some(BlockState::AIR) => {
                                carved_top |= solid_above == 1;
                                continue;
                            }
                            Some(fluid) => {
                                carved_top |= solid_above == 1;
                                set_block(chunk, block_x, block_y, block_z, fluid);
                                if aquifer.should_schedule_fluid_update() {
                                    chunk.mark_for_post_processing(block_x, block_y, block_z);
                                }
                                continue;
                            }
                            None => {}
                        }
                    }
                    if carved_top {
                        if block.is_some_and(|block| block.block() == known.dirt) {
                            context.update_y(1, solid_below, fluid_height, block_y);
                            block = context.apply(self.root);
                        }
                        carved_top = false;
                    }
                    if let Some(block) = block {
                        set_block(chunk, block_x, block_y, block_z, block);
                        if block.has_fluid() {
                            chunk.mark_for_post_processing(block_x, block_y, block_z);
                        }
                    }
                }
            }
        }
    }

    /// SurfaceExtensions.extendErodedBadlands: badlands pillars, raised in the noise column before the fill.
    fn extend_eroded_badlands(&self, column: &mut NoiseColumn, block_x: i32, block_z: i32) {
        let noises = &self.extensions;
        let (x, z) = (f64::from(block_x), f64::from(block_z));
        let surface = (f64::from(noises.badlands_surface.get(x, 0.0, z)) * 8.25).abs();
        let pillar = f64::from(noises.badlands_pillar.get(x * 0.2, 0.0, z * 0.2) * 15.0);
        let buffer = min_f64(surface, pillar);
        if buffer <= 0.0 {
            return;
        }
        let floor_height = (f64::from(noises.badlands_pillar_roof.get(x * 0.75, 0.0, z * 0.75)) * 1.5).abs();
        let top = BADLANDS_PILLAR_BASE + min_f64(buffer * buffer * 2.5, (floor_height * 50.0).ceil() + 24.0);
        let start_y = floor(top).min(column.max_block_y());
        if column.top_block_y() + 1 > start_y {
            return;
        }
        for y in (column.min_block_y()..=start_y).rev() {
            match column.block(y) {
                None => break,
                Some(block) if block.block() == known().water => return,
                Some(_) => {}
            }
        }
        let mut y = start_y;
        while y >= column.min_block_y() && column.is_empty(y) {
            column.set_solid(y);
            y -= 1;
        }
    }

    /// SurfaceExtensions.extendFrozenOcean: icebergs, on the filled chunk.
    fn extend_frozen_ocean(&self, min_surface: i32, surface_biome: Biome, column: &mut BlockColumn, height: i32) {
        let known = known();
        let noises = &self.extensions;
        let (block_x, block_z) = (column.x, column.z);
        let (x, z) = (f64::from(block_x), f64::from(block_z));
        let surface = (f64::from(noises.iceberg_surface.get(x, 0.0, z)) * 8.25).abs();
        let pillar = f64::from(noises.iceberg_pillar.get(x * 1.28, 0.0, z * 1.28) * 15.0);
        let iceberg = min_f64(surface, pillar);
        if iceberg <= 1.8 {
            return;
        }
        let roof = (f64::from(noises.iceberg_pillar_roof.get(x * 1.17, 0.0, z * 1.17)) * 1.5).abs();
        let mut top = min_f64(iceberg * iceberg * 1.2, (roof * 40.0).ceil() + 14.0);
        let sea_level = self.sea_level;
        if melts_iceberg_slightly(surface_biome, [block_x, sea_level, block_z], sea_level) {
            top -= 2.0;
        }
        if top <= 2.0 {
            return;
        }
        let bottom = f64::from(sea_level) - top - 7.0;
        top += f64::from(sea_level);
        let (top, bottom) = (top as i32, bottom as i32);
        let mut random = self.noise_random.at(block_x, 0, block_z);
        let max_snow_depth = 2 + random.next_int_bounded(4);
        let min_snow_height = sea_level + 18 + random.next_int_bounded(10);
        let mut snow_depth = 0;
        for y in (min_surface..=height.max(top + 1)).rev() {
            let old = column.get(y);
            let replace = (old.is_air() && y < top && random.next_double() > 0.01)
                || (old.block() == known.water && y > bottom && y < sea_level && random.next_double() > 0.15);
            if replace {
                if snow_depth <= max_snow_depth && y > min_snow_height {
                    column.set(y, known.snow_block);
                    snow_depth += 1;
                } else {
                    column.set(y, known.packed_ice);
                }
            }
        }
    }
}

/// ChunkTerrainBuilder.createBlockColumn: reads the chunk, writes inside the generation height where not carved.
struct BlockColumn<'a> {
    chunk: &'a mut ProtoChunk,
    x: i32,
    z: i32,
    carving: Option<(&'a CarvingMask, i32, i32)>,
}

impl BlockColumn<'_> {
    fn get(&self, y: i32) -> BlockState {
        self.chunk.block_state(self.x & 15, y, self.z & 15)
    }

    fn set(&mut self, y: i32, state: BlockState) {
        if y < self.chunk.generation_min_y() || y > self.chunk.generation_max_y() {
            return;
        }
        if self.carving.is_some_and(|(mask, x, z)| mask.is_carved(x, y, z)) {
            return;
        }
        set_block(self.chunk, self.x, y, self.z, state);
        if state.has_fluid() {
            self.chunk.mark_for_post_processing(self.x, y, self.z);
        }
    }
}
