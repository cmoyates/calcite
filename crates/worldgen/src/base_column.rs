use calcite_data::BlockState;

use crate::chunk::HeightmapKind;
use crate::random_state::RandomState;
use crate::terrain::NoiseGenerator;
use crate::volume::Volume;

/// DimensionType.WAY_BELOW_MIN_Y.
pub(crate) const WAY_BELOW_MIN_Y: i32 = -2032 << 4;

/// 26.4 NoiseColumn: what the noise and aquifer give one column. `None` is NoiseColumn.SOLID (the material rules
/// decide the block), `Some(AIR)` is empty, any other state is a fluid.
#[derive(Clone, Debug)]
pub struct NoiseColumn {
    min_y: i32,
    blocks: Vec<Option<BlockState>>,
    fluid_updates: Vec<bool>,
    pub(crate) top_index: i32,
    pub(crate) gradient: [i32; 2],
}

impl NoiseColumn {
    pub fn new(min_y: i32, size_y: i32) -> NoiseColumn {
        let size = size_y.max(0) as usize;
        NoiseColumn { min_y, blocks: vec![Some(BlockState::AIR); size], fluid_updates: vec![false; size], top_index: -1, gradient: [0, 0] }
    }

    pub(crate) fn clear(&mut self) {
        self.blocks.fill(Some(BlockState::AIR));
        self.fluid_updates.fill(false);
        self.top_index = -1;
    }

    pub fn min_block_y(&self) -> i32 {
        self.min_y
    }

    pub fn size_y(&self) -> i32 {
        self.blocks.len() as i32
    }

    pub fn block_y(&self, index: i32) -> i32 {
        index + self.min_y
    }

    pub fn block_for_index(&self, index: i32) -> Option<BlockState> {
        self.blocks[index as usize]
    }

    pub(crate) fn set_index(&mut self, index: i32, block: Option<BlockState>, fluid_update: bool) {
        self.blocks[index as usize] = block;
        self.fluid_updates[index as usize] = fluid_update;
    }

    pub fn schedule_fluid_update_for_index(&self, index: i32) -> bool {
        self.fluid_updates[index as usize]
    }

    /// getCeilingBelowIndex: one above the first non-solid index below, or WAY_BELOW_MIN_Y.
    pub fn ceiling_below_index(&self, index: i32) -> i32 {
        for probe in (0..index).rev() {
            if self.block_for_index(probe).is_some() {
                return probe + 1;
            }
        }
        WAY_BELOW_MIN_Y
    }

    /// NoiseColumn.surfaceGradientX and surfaceGradientZ.
    pub fn gradient(&self) -> [i32; 2] {
        self.gradient
    }

    pub fn top_index(&self) -> i32 {
        self.top_index
    }

    fn set_non_empty(&mut self, block_y: i32, block: Option<BlockState>) {
        assert!(block != Some(BlockState::AIR), "Cannot set air");
        let index = block_y - self.min_y;
        self.blocks[index as usize] = block;
        self.top_index = self.top_index.max(index);
    }

    pub fn set_solid(&mut self, block_y: i32) {
        self.set_non_empty(block_y, None);
    }

    pub fn set_fluid(&mut self, block_y: i32, block: BlockState) {
        self.set_non_empty(block_y, Some(block));
    }

    pub fn block(&self, block_y: i32) -> Option<BlockState> {
        let index = block_y - self.min_y;
        if index >= 0 && index < self.size_y() { self.blocks[index as usize] } else { Some(BlockState::AIR) }
    }

    pub fn is_solid(&self, block_y: i32) -> bool {
        self.block(block_y).is_none()
    }

    pub fn is_empty(&self, block_y: i32) -> bool {
        self.block(block_y) == Some(BlockState::AIR)
    }

    pub fn find_top_solid_block_y(&self) -> i32 {
        for index in (0..=self.top_index).rev() {
            if self.block_for_index(index).is_none() {
                return self.min_y + index;
            }
        }
        self.min_y - 1
    }

    pub fn top_block_y(&self) -> i32 {
        self.min_y + self.top_index
    }

    pub fn max_block_y(&self) -> i32 {
        self.min_y + self.size_y() - 1
    }
}

/// 26.4 ChunkGenerator.getFirstFreeHeight on a base column.
pub fn first_free_height(column: &NoiseColumn, kind: HeightmapKind) -> i32 {
    match kind {
        HeightmapKind::WorldSurface | HeightmapKind::WorldSurfaceWg => column.top_block_y() + 1,
        _ => column.find_top_solid_block_y() + 1,
    }
}

impl NoiseGenerator {
    pub fn base_height(&self, state: &RandomState, position: [i32; 2], level: [i32; 2], kind: HeightmapKind) -> i32 {
        first_free_height(&self.base_column(state, position, level), kind)
    }

    /// 26.4 NoiseBasedChunkGenerator.getBaseColumn: a one-column noise chunk's prepared column.
    pub fn base_column(&self, state: &RandomState, [x, z]: [i32; 2], [level_min_y, level_height]: [i32; 2]) -> NoiseColumn {
        let settings = self.settings();
        let min_y = settings.min_y.max(level_min_y);
        let height = (settings.min_y + settings.height).min(level_min_y + level_height) - min_y;
        if height <= 0 {
            return NoiseColumn::new(min_y, 0);
        }
        let volume = Volume::blocks([1, height, 1], [x, min_y, z]);
        let mut noise = self.noise_chunk_in(state, volume, None, None);
        let mut column = NoiseColumn::new(min_y, height);
        noise.prepare_column(0, 0, &mut column);
        column
    }
}
