use std::collections::HashMap;

use calcite_data::BlockState;

use crate::aquifer::{Aquifer, FluidPicker};
use crate::base_column::NoiseColumn;
use crate::biome::{Biome, BiomeSource};
use crate::blending::{BlendOutput, Blender, CarvingFilter};
use crate::carver::{self, CarvingMask};
use crate::climate::LastResult;
use crate::chunk::{ChunkStatus, HeightmapKind, ProtoChunk};
use crate::context::{Buffer, ContextSampler, SamplerContext};
use crate::definition::SettingsDef;
use crate::providers::{Generation, GeneratorShape};
use crate::random_state::RandomState;
use crate::retrogen::finish_terrain;
use crate::volume::Volume;

pub struct NoiseGenerator {
    settings: &'static SettingsDef,
    pub(crate) fluid_picker: FluidPicker,
}

/// 26.4 NoiseChunk: the final density over the chunk volume, the aquifer, and each column's top non-empty index.
pub struct NoiseChunk<'c> {
    state: &'c RandomState,
    volume: Volume,
    samplers: SamplerContext<'c>,
    aquifer: Aquifer,
    density: Option<Buffer>,
    column_max: Vec<i32>,
}

impl Drop for NoiseChunk<'_> {
    fn drop(&mut self) {
        if let Some(density) = self.density.take() {
            self.samplers.give(density);
        }
        self.state.release_context(std::mem::take(&mut self.samplers));
    }
}

/// The parts of a noise chunk the terrain builder reads while the material rules hold its samplers.
pub(crate) struct NoiseColumns<'n> {
    pub volume: Volume,
    density: &'n [f32],
    column_max: &'n [i32],
}

impl NoiseColumns<'_> {
    fn column_max(&self, x: i32, z: i32) -> i32 {
        self.column_max[(x + z * self.volume.size_x) as usize]
    }

    /// NoiseChunk.prepareColumn.
    pub(crate) fn prepare(
        &self,
        (state, aquifer, samplers): (&RandomState, &mut Aquifer, &mut SamplerContext),
        x: i32,
        z: i32,
        column: &mut NoiseColumn,
    ) {
        let volume = &self.volume;
        let max_y = self.column_max(x, z);
        column.clear();
        column.top_index = max_y;
        column.gradient = [
            self.column_max((x + 1).min(volume.size_x - 1), z) - self.column_max((x - 1).max(0), z),
            self.column_max(x, (z + 1).min(volume.size_z - 1)) - self.column_max(x, (z - 1).max(0)),
        ];
        let (block_x, block_z) = (volume.block_x(x), volume.block_z(z));
        for y in 0..=max_y {
            let density = f64::from(self.density[volume.index(x, y, z)]);
            let block = aquifer.compute_substance(state, samplers, [block_x, volume.block_y(y), block_z], density);
            if block != Some(BlockState::AIR) {
                let fluid_update = block.is_some() && aquifer.should_schedule_fluid_update();
                column.set_index(y, block, fluid_update);
            }
        }
    }

    /// NoiseChunk.volumeWithBlocks: the chunk volume cut down to its highest non-empty block.
    pub(crate) fn volume_with_blocks(&self) -> Volume {
        let max_index = self.column_max.iter().copied().max().unwrap_or(i32::MIN);
        let max_block_y = self.volume.block_y(max_index);
        Volume::blocks(
            [self.volume.size_x, (max_block_y - self.volume.min_y + 1).max(1), self.volume.size_z],
            [self.volume.min_x, self.volume.min_y, self.volume.min_z],
        )
    }
}

impl<'c> NoiseChunk<'c> {
    pub(crate) fn split(&mut self) -> (NoiseColumns<'_>, &mut Aquifer, &mut SamplerContext<'c>) {
        let columns = NoiseColumns {
            volume: self.volume,
            density: self.density.as_deref().expect("the density is sampled when the noise chunk is made"),
            column_max: &self.column_max,
        };
        (columns, &mut self.aquifer, &mut self.samplers)
    }

    pub fn prepare_column(&mut self, x: i32, z: i32, column: &mut NoiseColumn) {
        let state = self.state;
        let (columns, aquifer, samplers) = self.split();
        columns.prepare((state, aquifer, samplers), x, z, column);
    }

    pub fn volume(&self) -> Volume {
        self.volume
    }
}

impl NoiseGenerator {
    pub fn new(settings: &'static SettingsDef) -> NoiseGenerator {
        NoiseGenerator {
            settings,
            fluid_picker: FluidPicker::new(settings.sea_level, settings.default_fluid),
        }
    }

    pub fn settings(&self) -> &'static SettingsDef {
        self.settings
    }

    pub fn noise_chunk<'c>(&self, state: &'c RandomState, chunk: &ProtoChunk) -> Option<NoiseChunk<'c>> {
        let volume = self.noise_volume(chunk)?;
        Some(self.noise_chunk_in(state, volume, None, None))
    }

    /// A noise chunk whose final density includes the structures' beardifier.
    pub fn noise_chunk_near_structures<'c>(
        &self,
        state: &'c RandomState,
        chunk: &ProtoChunk,
        beardifier: Option<&'c dyn ContextSampler>,
    ) -> Option<NoiseChunk<'c>> {
        let volume = self.noise_volume(chunk)?;
        Some(self.noise_chunk_in(state, volume, beardifier, None))
    }

    pub fn noise_volume(&self, chunk: &ProtoChunk) -> Option<Volume> {
        let min_y = self.settings.min_y.max(chunk.generation_min_y());
        let height = (self.settings.min_y + self.settings.height).min(chunk.generation_max_y() + 1) - min_y;
        if height <= 0 {
            return None;
        }
        Some(Volume::blocks([16, height, 16], [chunk.min_block_x(), min_y, chunk.min_block_z()]))
    }

    /// 26.4 NoiseChunk constructor: aquifer, final density over the volume, then each column's top non-empty index.
    pub(crate) fn noise_chunk_in<'c>(
        &self,
        state: &'c RandomState,
        volume: Volume,
        beardifier: Option<&'c dyn ContextSampler>,
        blending: Option<&'c BlendOutput<'c>>,
    ) -> NoiseChunk<'c> {
        let mut samplers = state.cached_context();
        if let Some(beardifier) = beardifier {
            samplers.set_beardifier(beardifier);
        }
        if let Some(blending) = blending {
            samplers.set_blending(blending.blender, &blending.alpha, &blending.offset);
        }
        let mut aquifer = Aquifer::new(state, &mut samplers, self.fluid_picker, &volume);
        let mut density = samplers.take(volume.len());
        state.sample_volume(&mut samplers, state.final_density(), &mut density, &volume);
        let mut column_max = vec![-1; (volume.size_x * volume.size_z) as usize];
        for z in 0..volume.size_z {
            for x in 0..volume.size_x {
                let (block_x, block_z) = (volume.block_x(x), volume.block_z(z));
                for y in (0..volume.size_y).rev() {
                    let value = f64::from(density[volume.index(x, y, z)]);
                    let block = aquifer.compute_substance(state, &mut samplers, [block_x, volume.block_y(y), block_z], value);
                    if block != Some(BlockState::AIR) {
                        column_max[(x + z * volume.size_x) as usize] = y;
                        break;
                    }
                }
            }
        }
        NoiseChunk {
            state,
            volume,
            samplers,
            aquifer,
            density: Some(density),
            column_max,
        }
    }

    pub fn build_terrain(
        &self,
        state: &RandomState,
        source: &BiomeSource,
        last: &mut LastResult,
        carver_biomes: &mut CarverBiomes,
        chunk: &mut ProtoChunk,
    ) {
        self.build_blended_terrain(state, source, (last, carver_biomes), (None, None), chunk);
    }

    /// 26.4 NoiseBasedChunkGenerator.buildTerrain and the terrain status task: carving mask, then one top-down pass
    /// that places noise fluids, material rules and carved blocks; retrogen bedrock; final heightmaps, copied to the
    /// worldgen ones.
    pub fn build_blended_terrain(
        &self,
        state: &RandomState,
        source: &BiomeSource,
        (last, carver_biomes): (&mut LastResult, &mut CarverBiomes),
        (beardifier, blender): (Option<&dyn ContextSampler>, Option<&Blender>),
        chunk: &mut ProtoChunk,
    ) {
        if let Some(volume) = self.noise_volume(chunk) {
            let blending = blender.map(|blender| BlendOutput::new(blender, &volume));
            let mut noise = self.noise_chunk_in(state, volume, beardifier, blending.as_ref());
            let filter = blender.and_then(Blender::carving_filter);
            let mask = self.carving_mask(state, source, (last, carver_biomes), filter, chunk);
            state.materials().fill_chunk(state, &mut noise, self.generation(chunk), mask.as_ref(), chunk);
        }
        finish_terrain(chunk);
        prime_terrain_heightmaps(chunk);
        chunk.set_status(ChunkStatus::Terrain);
    }

    pub fn shape(&self) -> GeneratorShape {
        GeneratorShape {
            min_y: self.settings.min_y,
            height: self.settings.height,
            sea_level: self.settings.sea_level,
            legacy_random_source: self.settings.legacy_random_source,
        }
    }

    pub(crate) fn generation(&self, chunk: &ProtoChunk) -> Generation {
        self.shape().generation(chunk.generation_min_y(), chunk.generation_height())
    }

    /// Fills a chunk without carvers: the terrain pass with no carving mask (parity staging).
    pub fn fill_uncarved(&self, state: &RandomState, chunk: &mut ProtoChunk) {
        if let Some(mut noise) = self.noise_chunk(state, chunk) {
            state.materials().fill_chunk(state, &mut noise, self.generation(chunk), None, chunk);
        }
    }

    /// 26.4 NoiseBasedChunkGenerator.generateCarvingMask; None when nothing is carved.
    pub fn carving_mask(
        &self,
        state: &RandomState,
        source: &BiomeSource,
        (last, carver_biomes): (&mut LastResult, &mut CarverBiomes),
        filter: Option<&CarvingFilter>,
        chunk: &ProtoChunk,
    ) -> Option<CarvingMask> {
        let generation = self.generation(chunk);
        let mut carver_biome = |quart: [i32; 3]| {
            *carver_biomes.0.entry([quart[0] >> 2, quart[2] >> 2]).or_insert_with(|| source.noise_biome(state, quart, last))
        };
        let protected = if chunk.is_upgrading() { 0 } else { carver::PROTECTED_BLOCKS_ON_TOP };
        let min_y = generation.min_y.max(chunk.generation_min_y()) + 1;
        let max_y = (generation.min_y + generation.depth - 1).min(chunk.generation_max_y()) - protected;
        let mut mask = carver::carve(state.seed(), &generation, [min_y, max_y], &mut carver_biome, [chunk.x(), chunk.z()]);
        if let Some(filter) = filter {
            mask.apply_filter(|x, y, z| filter.test(x, y, z));
        }
        (!mask.is_empty()).then_some(mask)
    }
}

/// The terrain status task's heightmaps: prime the final ones, then copy surface and ocean floor to the worldgen ones.
pub fn prime_terrain_heightmaps(chunk: &mut ProtoChunk) {
    chunk.prime_heightmaps(&HeightmapKind::FINAL);
    chunk.copy_heightmap(HeightmapKind::WorldSurface, HeightmapKind::WorldSurfaceWg);
    chunk.copy_heightmap(HeightmapKind::OceanFloor, HeightmapKind::OceanFloorWg);
}

#[derive(Default)]
pub struct CarverBiomes(HashMap<[i32; 2], Biome>);
