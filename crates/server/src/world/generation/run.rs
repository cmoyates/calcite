use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use calcite_world::Chunk;
use calcite_structures::{References, StructureStart};
use calcite_worldgen::retrogen::{UPGRADE_HEIGHT, UPGRADE_MIN_Y};
use calcite_worldgen::{BiomeRegion, ChunkBiomes, ProtoChunk};

use super::{Generator, OriginalMobs, WorldgenEntities, flat};
use super::worldgen::Worldgen;
use crate::world::chunk_map::{ChunkPos, ChunkStatus, Step};
use crate::world::light::light_edits;
use crate::world::proto::{Draft, Proto};
use crate::world::workers::{Generated, Job, Output, Returned};
use crate::world::{Level, Slot};

pub enum Ran {
    Done,
    Job(Job),
}

impl Level {
    pub fn take_worldgen_entities(&mut self) -> WorldgenEntities {
        std::mem::take(&mut self.worldgen_entities)
    }

    pub(in crate::world) fn run_step(&mut self, index: usize, step: Step, mobs: OriginalMobs) -> Ran {
        let Step { pos, status } = step;
        if self.passes_through(pos, status) {
            return Ran::Done;
        }
        match status {
            ChunkStatus::Spawn => {
                if !self.protos.get(&pos).is_some_and(Proto::is_upgrading) {
                    self.spawn_original_mobs(pos, mobs);
                }
                self.set_status(pos, status);
                return Ran::Done;
            }
            ChunkStatus::Empty => {
                let proto = Proto::empty(pos.0, pos.1, self.dimension_type);
                self.protos.insert(pos, proto);
                return Ran::Done;
            }
            ChunkStatus::Light => {
                self.settle(pos);
                self.light_step(pos);
                self.set_status(pos, status);
                return Ran::Done;
            }
            ChunkStatus::StructureReferences => {
                let references = self.structures.create_references(pos);
                self.structures.set_references(pos, references);
                self.set_status(pos, status);
                return Ran::Done;
            }
            ChunkStatus::Full => {
                self.biome_copies.remove(&pos);
                self.settle(pos);
                if let Some(mut proto) = self.protos.remove(&pos) {
                    let entities = proto.take_entities();
                    if !entities.is_empty() {
                        self.worldgen_entities.chunks.push((pos, entities));
                    }
                    self.insert_loaded(pos, Arc::new(proto.into_full()), false);
                    self.mark_unsaved(pos);
                }
                return Ran::Done;
            }
            _ => {}
        }
        let job = match &self.generator {
            Generator::Flat(worldgen) if matches!(status, ChunkStatus::NoiseBiomes | ChunkStatus::Biomes | ChunkStatus::Terrain) => {
                if let (Some(terrain), Some(proto)) = (worldgen.flat_terrain(), self.protos.get_mut(&pos)) {
                    match status {
                        ChunkStatus::NoiseBiomes => flat::fill_noise_biomes(terrain.biome(), proto),
                        ChunkStatus::Biomes => flat::fill_biomes(terrain.biome(), proto),
                        _ => flat::build_terrain(terrain, proto),
                    }
                }
                None
            }
            Generator::Debug(worldgen) if matches!(status, ChunkStatus::NoiseBiomes | ChunkStatus::Biomes | ChunkStatus::Terrain) => {
                if let (Some(biome), Some(proto)) = (worldgen.fixed_biome(), self.protos.get_mut(&pos)) {
                    match status {
                        ChunkStatus::NoiseBiomes => flat::fill_noise_biomes(biome, proto),
                        ChunkStatus::Biomes => flat::fill_biomes(biome, proto),
                        _ => {}
                    }
                }
                None
            }
            Generator::Flat(worldgen) | Generator::Noise(worldgen) | Generator::Debug(worldgen) => {
                let worldgen = Arc::clone(worldgen);
                self.worldgen_job(worldgen, index, step)
            }
            Generator::Unsupported => None,
        };
        match job {
            Some(job) => Ran::Job(job),
            None => {
                self.set_status(pos, status);
                Ran::Done
            }
        }
    }

    pub(in crate::world) fn finish_generated(&mut self, Generated { step, output, .. }: Generated) -> bool {
        match output {
            Output::Starts(mut starts) => {
                if self.protos.get(&step.pos).is_some_and(Proto::is_upgrading) {
                    starts.retain(fits_upgrade);
                    self.structures.merge_starts(step.pos, starts);
                } else {
                    self.structures.set_starts(step.pos, starts);
                }
            }
            Output::Biomes(draft, copy) => {
                self.drafts.insert(step.pos, *draft);
                self.biome_copies.insert(step.pos, copy);
            }
            Output::Chunks(chunks) => self.take_returned(chunks),
            Output::Decorated(chunks, created, poi_changes) => {
                self.take_returned(chunks);
                self.worldgen_entities.created += created;
                for (pos, old, new) in poi_changes {
                    self.queue_poi_change(pos, old, new);
                }
            }
            Output::Proto(proto) => {
                self.protos.insert(step.pos, *proto);
            }
            Output::Abandoned(chunks, _) => {
                self.take_returned(chunks);
                return false;
            }
        }
        self.set_status(step.pos, step.status);
        true
    }

    fn take_returned(&mut self, chunks: Vec<(ChunkPos, Returned)>) {
        for (pos, returned) in chunks {
            match returned {
                Returned::Draft(mut draft) => {
                    draft.proto.unsaved = true;
                    self.drafts.insert(pos, *draft);
                }
                Returned::Settled(mut proto, edits) => {
                    proto.unsaved = true;
                    self.protos.insert(pos, *proto);
                    self.light_returned(pos, edits);
                }
            }
        }
    }

    fn worldgen_job(&mut self, noise: Arc<Worldgen>, level: usize, step: Step) -> Option<Job> {
        let Step { pos, status } = step;
        match status {
            ChunkStatus::StructureStarts if noise.generates_structures() => {
                let existing: Vec<usize> = self.structures.valid_references(pos).into_iter().map(|(structure, _)| structure).collect();
                Some(Box::new(move || {
                    let starts = noise.create_structures(level, [pos.0, pos.1], &existing);
                    Generated { level, step, output: Output::Starts(starts) }
                }))
            }
            ChunkStatus::NoiseBiomes => {
                let blender = self.blender(pos);
                let mut draft = self.take_draft(pos)?;
                Some(Box::new(move || {
                    noise.create_biomes(level, &mut draft.raw, blender.as_deref());
                    let copy = draft.biome_copy();
                    Generated { level, step, output: Output::Biomes(Box::new(draft), copy) }
                }))
            }
            ChunkStatus::Biomes => {
                let region = self.biome_region(&noise, pos);
                let mut draft = self.take_draft(pos)?;
                Some(Box::new(move || {
                    noise.upscale_biomes(&region, &mut draft.raw);
                    Generated { level, step, output: Output::Chunks(vec![(pos, Returned::Draft(Box::new(draft)))]) }
                }))
            }
            ChunkStatus::Terrain => {
                let blender = self.blender(pos);
                let mut draft = self.take_draft(pos)?;
                let starts = self.structures.referenced(pos);
                let references = self.structures.references(pos).cloned().unwrap_or_default();
                Some(Box::new(move || {
                    let beardifier = starts.beardifier(pos, &references);
                    noise.build_terrain(level, (&beardifier, blender.as_deref()), &mut draft.raw);
                    Generated { level, step, output: Output::Chunks(vec![(pos, Returned::Draft(Box::new(draft)))]) }
                }))
            }
            ChunkStatus::Features => {
                if noise.decorates_nothing() && self.structures.references(pos).is_none_or(References::is_empty) {
                    return None;
                }
                noise.begin_decorating();
                let taken: Vec<(ChunkPos, Source, bool)> = neighbours(pos)
                    .into_iter()
                    .filter_map(|other| self.region_source(other).map(|(source, kept)| (other, source, kept)))
                    .collect();
                if taken.len() != 9 {
                    for (other, source, kept) in taken {
                        match (source, kept) {
                            (_, false) => {}
                            (Source::Proto(proto), true) => {
                                self.unlend_light(other);
                                self.protos.insert(other, *proto);
                            }
                            (Source::Draft(draft), true) => {
                                self.drafts.insert(other, *draft);
                            }
                        }
                    }
                    return None;
                }
                let mut starts = self.structures.referenced(pos);
                let references = self.structures.references(pos).cloned().unwrap_or_default();
                let light = self.region_light(pos);
                let conditions = self.placing_conditions();
                Some(Box::new(move || {
                    let (mut meta, mut raws): (Vec<(ChunkPos, Proto, bool)>, Vec<ProtoChunk>) = taken
                        .into_iter()
                        .map(|(other, source, kept)| {
                            let draft = source.into_draft();
                            ((other, draft.proto, kept), draft.raw)
                        })
                        .unzip();
                    let decorated = catch_unwind(AssertUnwindSafe(|| noise.decorate(&mut raws, (references, &light), &mut starts, conditions)));
                    let spawned = match decorated {
                        Ok(spawned) => spawned,
                        Err(panic) => {
                            let chunks = kept_chunks(meta, raws);
                            return Generated { level, step, output: Output::Abandoned(chunks, Some(panic)) };
                        }
                    };
                    let featured: Vec<([f64; 3], _)> = raws.iter_mut().flat_map(ProtoChunk::take_entities).map(|entity| (entity.position, entity.tag())).collect();
                    let poi_changes = raws.iter_mut().flat_map(ProtoChunk::take_poi_changes).collect();
                    let mut created = 0;
                    for (position, tag) in spawned.into_iter().map(|entity| (entity.position, entity.tag)).chain(featured) {
                        created += crate::game::entities::ids_taken(&tag);
                        let chunk = entity_chunk(position);
                        if let Some((_, proto, true)) = meta.iter_mut().find(|(other, _, _)| *other == chunk) {
                            proto.add_entity(tag);
                        }
                    }
                    let chunks = kept_chunks(meta, raws);
                    Generated { level, step, output: Output::Decorated(chunks, created, poi_changes) }
                }))
            }
            ChunkStatus::InitializeLight => {
                let draft = self.drafts.remove(&pos)?;
                Some(Box::new(move || Generated { level, step, output: Output::Proto(Box::new(draft.into_proto())) }))
            }
            _ => None,
        }
    }

    pub(super) fn biome_region(&self, noise: &Worldgen, pos: ChunkPos) -> BiomeRegion {
        let biomes = std::array::from_fn(|slot| {
            let other = neighbour(pos, slot);
            match (self.biome_source(other), self.drafts.get(&other)) {
                (Some(biomes), _) => biomes,
                (None, Some(draft)) => draft.biome_copy(),
                (None, None) => self.biome_copies[&other].clone(),
            }
        });
        noise.biome_region(biomes)
    }

    fn take_draft(&mut self, pos: ChunkPos) -> Option<Draft> {
        if let Some(draft) = self.drafts.remove(&pos) {
            return Some(draft);
        }
        let proto = self.protos.remove(&pos)?;
        self.keep_biomes(pos, &proto);
        Some(Draft::new(proto))
    }

    fn keep_biomes(&mut self, pos: ChunkPos, proto: &Proto) {
        if proto.status >= ChunkStatus::NoiseBiomes && !self.biome_copies.contains_key(&pos) {
            self.biome_copies.insert(pos, Draft::biomes_only(&proto.chunk));
        }
    }

    fn region_source(&mut self, pos: ChunkPos) -> Option<(Source, bool)> {
        if let Some(draft) = self.drafts.remove(&pos) {
            return Some((Source::Draft(Box::new(draft)), true));
        }
        if let Some(proto) = self.protos.remove(&pos) {
            self.keep_biomes(pos, &proto);
            self.lend_light(pos, &proto.chunk);
            return Some((Source::Proto(Box::new(proto)), true));
        }
        let Some(Slot::Loaded { chunk, .. }) = self.chunks.get(&pos) else {
            return None;
        };
        Some((Source::Proto(Box::new(Proto::from_full(Chunk::clone(chunk)))), false))
    }

    fn biome_source(&self, pos: ChunkPos) -> Option<ChunkBiomes> {
        if self.drafts.contains_key(&pos) || (self.biome_copies.contains_key(&pos) && !self.protos.contains_key(&pos)) {
            return None;
        }
        let chunk = match (self.protos.get(&pos), self.chunks.get(&pos)) {
            (Some(proto), _) => &proto.chunk,
            (None, Some(Slot::Loaded { chunk, .. })) => chunk.as_ref(),
            (None, None) => return Some(ChunkBiomes::new(pos.0, pos.1, self.min_y(), self.dimension_type.height)),
        };
        Some(Draft::biomes_only(chunk))
    }

    pub(in crate::world) fn settle(&mut self, pos: ChunkPos) {
        if let Some(draft) = self.drafts.remove(&pos) {
            self.protos.insert(pos, draft.into_proto());
        }
    }

    /// ChunkGenerationTask.scheduleChunkInLayer: a chunk already at the status (an upgrading chunk that
    /// skipped ahead) takes the LOADING_PYRAMID step, which does nothing until initialize_light.
    fn passes_through(&self, pos: ChunkPos, status: ChunkStatus) -> bool {
        let persisted = match (self.drafts.get(&pos), self.protos.get(&pos)) {
            (Some(draft), _) => draft.proto.status,
            (None, Some(proto)) => proto.status,
            (None, None) => return false,
        };
        persisted >= status && !matches!(status, ChunkStatus::InitializeLight | ChunkStatus::Light | ChunkStatus::Full)
    }

    fn set_status(&mut self, pos: ChunkPos, status: ChunkStatus) {
        if status == ChunkStatus::StructureStarts {
            self.structures_available(pos);
        }
        if let Some(draft) = self.drafts.get_mut(&pos) {
            draft.proto.set_status(status);
        } else if let Some(proto) = self.protos.get_mut(&pos) {
            proto.set_status(status);
        }
    }
}

#[cfg(test)]
mod lending;

enum Source {
    Draft(Box<Draft>),
    Proto(Box<Proto>),
}

impl Source {
    fn into_draft(self) -> Draft {
        match self {
            Source::Draft(draft) => *draft,
            Source::Proto(proto) => Draft::new(*proto),
        }
    }
}

fn returned(draft: Draft) -> Returned {
    if draft.proto.status < ChunkStatus::InitializeLight {
        return Returned::Draft(Box::new(draft));
    }
    let before = draft.proto.chunk.sections.clone();
    let proto = draft.into_proto();
    let edits = light_edits(&before, &proto.chunk);
    Returned::Settled(Box::new(proto), edits)
}

fn kept_chunks(meta: Vec<(ChunkPos, Proto, bool)>, raws: Vec<ProtoChunk>) -> Vec<(ChunkPos, Returned)> {
    meta.into_iter()
        .zip(raws)
        .filter(|((_, _, kept), _)| *kept)
        .map(|((other, proto, _), raw)| (other, returned(Draft { proto, raw })))
        .collect()
}

fn fits_upgrade(start: &StructureStart) -> bool {
    let bounds = start.bounding_box();
    !start.is_valid() || (bounds.min_y >= UPGRADE_MIN_Y && bounds.max_y < UPGRADE_MIN_Y + UPGRADE_HEIGHT)
}

fn entity_chunk([x, _, z]: [f64; 3]) -> ChunkPos {
    ((x.floor() as i32) >> 4, (z.floor() as i32) >> 4)
}

fn neighbours(pos: ChunkPos) -> [ChunkPos; 9] {
    std::array::from_fn(|slot| neighbour(pos, slot))
}

fn neighbour((x, z): ChunkPos, slot: usize) -> ChunkPos {
    (x + slot as i32 % 3 - 1, z + slot as i32 / 3 - 1)
}
