mod draft;
mod heightmaps;
mod retrogen;
mod save;

use calcite_data::DimensionType;
use calcite_nbt::{Compound, Tag};
use calcite_world::{Chunk, Recoverable, parse_partial};
use calcite_worldgen::blending::Packed;

use super::chunk_map::ChunkStatus;
pub use draft::Draft;
pub use heightmaps::Heightmap;
pub use retrogen::SavedRetrogen;
pub use save::serialize_proto;

const PENDING: &str = "DUMMY";
const KEEP_PACKED: &str = "keepPacked";

pub struct Proto {
    pub chunk: Chunk,
    pub status: ChunkStatus,
    pub unsaved: bool,
    pub retrogen: Option<SavedRetrogen>,
    present: Vec<Heightmap>,
    worldgen: [Vec<u64>; 2],
    post_processing: Option<Tag>,
    entities: Vec<Compound>,
}

impl Proto {
    pub fn empty(x: i32, z: i32, dimension: &DimensionType) -> Proto {
        let chunk = Chunk::empty(x, z, dimension);
        let worldgen = [chunk.heightmaps[0].clone(), chunk.heightmaps[0].clone()];
        Proto {
            chunk,
            status: ChunkStatus::Empty,
            unsaved: true,
            retrogen: None,
            present: Vec::new(),
            worldgen,
            post_processing: None,
            entities: Vec::new(),
        }
    }

    pub fn from_full(chunk: Chunk) -> Proto {
        let worldgen = [chunk.heightmaps[0].clone(), chunk.heightmaps[1].clone()];
        Proto {
            chunk,
            status: ChunkStatus::Full,
            unsaved: false,
            retrogen: None,
            present: Heightmap::after(ChunkStatus::Full).to_vec(),
            worldgen,
            post_processing: None,
            entities: Vec::new(),
        }
    }

    pub fn read(
        nbt: &Compound,
        (x, z): (i32, i32),
        status: ChunkStatus,
        dimension: &DimensionType,
        recoverable: &mut Recoverable,
    ) -> Result<Proto, String> {
        let mut proto = Proto::empty(x, z, dimension);
        proto.chunk = parse_partial(nbt, x, z, dimension, recoverable)?;
        proto.status = status;
        proto.retrogen = SavedRetrogen::read(nbt);
        proto.post_processing = nbt.get("PostProcessing").cloned();
        proto.entities = nbt
            .list("entities")
            .unwrap_or_default()
            .iter()
            .filter_map(|entity| match entity {
                Tag::Compound(entity) => Some(entity.clone()),
                _ => None,
            })
            .collect();
        let saved = nbt.compound("Heightmaps");
        for kind in Heightmap::ALL {
            let longs = saved.and_then(|saved| saved.long_array(kind.key()));
            match longs {
                Some(longs) if longs.len() == proto.heightmap(kind).len() => {
                    *proto.heightmap_mut(kind) = longs.iter().map(|&long| long as u64).collect();
                    proto.present.push(kind);
                }
                _ if Heightmap::after(status).contains(&kind) => proto.prime(kind),
                _ => {}
            }
        }
        Ok(proto)
    }

    pub fn highest_status(&self) -> ChunkStatus {
        self.retrogen.as_ref().map_or(self.status, |retrogen| retrogen.target.max(self.status))
    }

    pub fn is_upgrading(&self) -> bool {
        self.retrogen.is_some()
    }

    /// ChunkStep.completeChunkGeneration + ProtoChunk.updateRetroGenStatus (26.4): an upgrading chunk
    /// skips ahead past every status it doesn't rerun, and drops its retrogen once at the target.
    pub fn set_status(&mut self, status: ChunkStatus) {
        if status <= self.status {
            return;
        }
        let status = self.retrogen.as_ref().map_or(status, |retrogen| retrogen.next_status(status));
        // ChunkStatusTasks.generateFeatures drops the noise biomes, even when the features step has nothing to place.
        if status >= ChunkStatus::Features && self.status < ChunkStatus::Features {
            self.chunk.drop_noise_biomes();
        }
        self.status = status;
        self.unsaved = true;
        if self.retrogen.as_ref().is_some_and(|retrogen| status >= retrogen.target) {
            self.retrogen = None;
        }
    }

    pub fn world_surface_wg(&self) -> Option<&[u64]> {
        self.present.contains(&Heightmap::WorldSurfaceWg).then(|| self.heightmap(Heightmap::WorldSurfaceWg))
    }

    pub fn blending(&self) -> Option<Packed> {
        self.chunk.kept.blending_data.as_ref().and_then(Packed::from_tag)
    }

    pub fn present_heightmaps(&self) -> impl Iterator<Item = (Heightmap, &[u64])> {
        Heightmap::ALL
            .into_iter()
            .filter(|kind| self.present.contains(kind))
            .map(|kind| (kind, self.heightmap(kind)))
    }

    pub fn post_processing(&self) -> Option<&Tag> {
        self.post_processing.as_ref()
    }

    pub fn entities(&self) -> &[Compound] {
        &self.entities
    }

    pub fn add_entity(&mut self, entity: Compound) {
        self.entities.push(entity);
    }

    pub fn take_entities(&mut self) -> Vec<Compound> {
        std::mem::take(&mut self.entities)
    }

    pub fn prime(&mut self, kind: Heightmap) {
        *self.heightmap_mut(kind) = kind.prime(&self.chunk);
        if !self.present.contains(&kind) {
            self.present.push(kind);
        }
    }

    pub fn copy_heightmap(&mut self, from: Heightmap, to: Heightmap) {
        *self.heightmap_mut(to) = self.heightmap(from).to_vec();
        if !self.present.contains(&to) {
            self.present.push(to);
        }
    }

    pub fn into_full(mut self) -> Chunk {
        self.chunk.kept.post_processing = self.post_processing.take();
        for &kind in Heightmap::after(ChunkStatus::Full) {
            if !self.present.contains(&kind) {
                self.prime(kind);
            }
        }
        for entity in &mut self.chunk.block_entities {
            if entity.string("id") == Some(PENDING) {
                entity.insert(KEEP_PACKED.to_owned(), Tag::Byte(1));
            }
        }
        self.chunk
    }

    fn heightmap(&self, kind: Heightmap) -> &[u64] {
        match kind.final_kind() {
            Some(final_kind) => self.chunk.heightmap(final_kind),
            None => &self.worldgen[usize::from(kind == Heightmap::OceanFloorWg)],
        }
    }

    fn heightmap_mut(&mut self, kind: Heightmap) -> &mut Vec<u64> {
        match kind.final_kind() {
            Some(final_kind) => &mut self.chunk.heightmaps[final_kind as usize],
            None => &mut self.worldgen[usize::from(kind == Heightmap::OceanFloorWg)],
        }
    }
}
