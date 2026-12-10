use std::sync::atomic::{AtomicBool, Ordering};

use calcite_data::BlockState;

use crate::base_column::NoiseColumn;
use crate::biome::{Biome, biome};
use crate::chunk::HeightmapKind;
use crate::providers::GeneratorShape;

pub const FLAT_SHAPE: GeneratorShape = GeneratorShape { min_y: 0, height: 384, sea_level: -63, legacy_random_source: false };

pub struct FlatTerrain {
    layers: Vec<BlockState>,
    biome: Biome,
    lakes: bool,
    decoration: bool,
    adjusted: AtomicBool,
}

impl FlatTerrain {
    pub fn new(layers: Vec<BlockState>, biome: Biome, lakes: bool, decoration: bool) -> FlatTerrain {
        FlatTerrain { layers, biome, lakes, decoration, adjusted: AtomicBool::new(false) }
    }

    pub fn biome(&self) -> Biome {
        self.biome
    }

    pub fn lakes(&self) -> bool {
        self.lakes
    }

    pub fn decorates(&self) -> bool {
        let air = crate::block!("minecraft:air");
        let void = self.layers.iter().all(|state| state.block() == air);
        self.decoration && (!void || self.biome == biome("minecraft:the_void"))
    }

    pub fn layer_count(&self) -> usize {
        self.layers.len()
    }

    pub fn adjust(&self) {
        self.adjusted.store(true, Ordering::Release);
    }

    fn layer(&self, index: usize) -> Option<BlockState> {
        let state = self.layers[index];
        let filled = !self.adjusted.load(Ordering::Acquire) || HeightmapKind::MotionBlocking.is_opaque(state);
        filled.then_some(state)
    }

    pub fn terrain_layers(&self, height: usize) -> impl Iterator<Item = (usize, BlockState)> + '_ {
        (0..self.layers.len().min(height)).filter_map(|index| self.layer(index).map(|state| (index, state)))
    }

    pub fn fill_layers(&self) -> impl Iterator<Item = (usize, BlockState)> + '_ {
        self.layers
            .iter()
            .enumerate()
            .filter(|(_, state)| !HeightmapKind::MotionBlocking.is_opaque(**state))
            .map(|(index, state)| (index, *state))
    }

    /// 26.4: getFirstFreeHeight on the base column.
    pub fn base_height(&self, kind: HeightmapKind, level: [i32; 2]) -> i32 {
        crate::base_column::first_free_height(&self.base_column(level), kind)
    }

    pub fn base_column(&self, [min_y, height]: [i32; 2]) -> NoiseColumn {
        let _ = height;
        let mut column = NoiseColumn::new(min_y, self.layers.len() as i32);
        for index in 0..self.layers.len() {
            match self.layer(index) {
                Some(state) if !state.is_air() && state.is_liquid_block() => column.set_fluid(index as i32 + min_y, state),
                Some(state) if !state.is_air() => column.set_solid(index as i32 + min_y),
                _ => {}
            }
        }
        column
    }
}
