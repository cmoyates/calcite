use std::sync::Arc;

use calcite_data::BlockState;
use calcite_nbt::Tag;
use calcite_physics::BlockGetter;
use calcite_world::Chunk;
use calcite_worldgen::Biome;
use calcite_worldgen::blending::{BlendingData, Blender, CarvingFilter, DIRECTION8, HEIGHT_RANGE_CHUNKS, OldArea, OldChunk, Packed, Sides};

use crate::world::chunk_map::{ChunkPos, ChunkStatus};
use crate::world::{Level, Slot};

#[derive(Default)]
pub struct BlendingCache {
    areas: crate::world::pos_hash::PosMap<ChunkPos, OldArea>,
    data: crate::world::pos_hash::PosMap<ChunkPos, Arc<BlendingData>>,
}

impl BlendingCache {
    pub fn loaded(&mut self, pos: ChunkPos, blending: Option<&Tag>) {
        match blending.and_then(Packed::from_tag) {
            Some(packed) => self.areas.insert(pos, OldArea::of(&packed)),
            None => self.areas.remove(&pos),
        };
    }

    pub fn forget(&mut self, pos: ChunkPos) {
        self.areas.remove(&pos);
        self.data.remove(&pos);
    }

    fn is_old(&self, pos: ChunkPos) -> bool {
        self.areas.contains_key(&pos)
    }
}

struct ChunkView<'c> {
    chunk: &'c Chunk,
    surface: Option<&'c [u64]>,
}

impl BlockGetter for ChunkView<'_> {
    fn block_state(&self, [x, y, z]: [i32; 3]) -> BlockState {
        self.chunk.block((x & 15) as usize, y, (z & 15) as usize)
    }
}

impl OldChunk for ChunkView<'_> {
    fn primed_world_surface_wg(&self, x: i32, z: i32) -> Option<i32> {
        let surface = self.surface?;
        let column = ((x & 15) + (z & 15) * 16) as usize;
        let stored = self.chunk.height_packing().get(surface, column);
        Some(stored as i32 + self.chunk.min_y - 1)
    }

    /// 26.4 BlendingData.getBiomeColumn: a proto's noise biome, else the block biome 2 into the quart.
    fn noise_biome(&self, quart: [i32; 3]) -> Biome {
        let biome = self.chunk.noise_biome(quart).unwrap_or_else(|| self.chunk.biome(quart.map(|axis| (axis << 2) + 2)));
        biome as Biome
    }
}

impl Level {
    pub(in crate::world) fn blender(&mut self, pos: ChunkPos) -> Option<Arc<Blender>> {
        if !self.old_chunk_around(pos, HEIGHT_RANGE_CHUNKS) {
            return None;
        }
        let mut found = Vec::new();
        for dx in -HEIGHT_RANGE_CHUNKS..=HEIGHT_RANGE_CHUNKS {
            for dz in -HEIGHT_RANGE_CHUNKS..=HEIGHT_RANGE_CHUNKS {
                let other = (pos.0 + dx, pos.1 + dz);
                if Blender::in_range([dx, dz])
                    && let Some(data) = self.blending_data(other)
                {
                    found.push(([other.0, other.1], data));
                }
            }
        }
        let carving = self.carving_filter(pos);
        Blender::new([pos.0, pos.1], found, carving).map(Arc::new)
    }

    fn old_chunk_around(&self, (x, z): ChunkPos, range: i32) -> bool {
        (x - range..=x + range).any(|other_x| (z - range..=z + range).any(|other_z| self.blending.is_old((other_x, other_z))))
    }

    fn blending_data(&mut self, pos: ChunkPos) -> Option<Arc<BlendingData>> {
        if let Some(data) = self.blending.data.get(&pos) {
            return Some(Arc::clone(data));
        }
        if !self.blending.is_old(pos) {
            return None;
        }
        let sides = Sides::of(|[dx, dz]| !self.blending.is_old((pos.0 + dx, pos.1 + dz)));
        let (packed, data) = {
            let (packed, view) = self.old_chunk(pos)?;
            let mut data = BlendingData::unpack(&packed);
            data.calculate(&view, sides);
            (packed, data)
        };
        let calculated = data.pack();
        if calculated != packed {
            self.store_blending(pos, &calculated);
        }
        let data = Arc::new(data);
        self.blending.data.insert(pos, Arc::clone(&data));
        Some(data)
    }

    fn old_chunk(&self, pos: ChunkPos) -> Option<(Packed, ChunkView<'_>)> {
        let proto = self.drafts.get(&pos).map(|draft| &draft.proto).or_else(|| self.protos.get(&pos));
        if let Some(proto) = proto {
            if proto.highest_status() < ChunkStatus::Biomes {
                return None;
            }
            let view = ChunkView { chunk: &proto.chunk, surface: proto.world_surface_wg() };
            return Some((proto.blending()?, view));
        }
        let Some(Slot::Loaded { chunk, .. }) = self.chunks.get(&pos) else {
            return None;
        };
        let packed = chunk.kept.blending_data.as_ref().and_then(Packed::from_tag)?;
        let surface = chunk.kept.worldgen_heightmaps[1].as_deref();
        Some((packed, ChunkView { chunk, surface }))
    }

    fn store_blending(&mut self, pos: ChunkPos, packed: &Packed) {
        let proto = match self.drafts.get_mut(&pos) {
            Some(draft) => Some(&mut draft.proto),
            None => self.protos.get_mut(&pos),
        };
        if let Some(proto) = proto {
            proto.chunk.kept.blending_data = Some(packed.to_tag());
        }
    }

    fn carving_filter(&self, pos: ChunkPos) -> Option<CarvingFilter> {
        let sides: Vec<([i32; 2], OldArea)> = DIRECTION8
            .iter()
            .filter_map(|&(_, step)| self.blending.areas.get(&(pos.0 + step[0], pos.1 + step[1])).map(|&area| (step, area)))
            .collect();
        CarvingFilter::new(self.blending.areas.get(&pos).copied(), &sides)
    }
}
