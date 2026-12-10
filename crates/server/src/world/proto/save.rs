use calcite_data::DimensionType;
use calcite_nbt::{Compound, Tag};
use calcite_world::{SavedParts, serialize};

use super::Proto;

pub fn serialize_proto(proto: &Proto, structures: Compound, dimension: &DimensionType, game_time: i64) -> Compound {
    let ticks = |kept: &Option<Tag>| match kept {
        Some(Tag::List(ticks)) => ticks
            .iter()
            .filter_map(|tick| match tick {
                Tag::Compound(tick) => Some(tick.clone()),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    };
    let parts = SavedParts {
        block_entities: proto.chunk.block_entities.clone(),
        block_ticks: ticks(&proto.chunk.kept.block_ticks),
        fluid_ticks: ticks(&proto.chunk.kept.fluid_ticks),
        structures,
        worldgen_heightmaps: Default::default(),
    };
    let mut tag = serialize(&proto.chunk, dimension, parts, game_time);
    tag.insert("status".to_owned(), Tag::String(proto.status.name().to_owned()));
    let mut heightmaps = Compound::new();
    for (kind, longs) in proto.present_heightmaps() {
        heightmaps.insert(kind.key().to_owned(), Tag::LongArray(longs.iter().map(|&long| long as i64).collect()));
    }
    tag.insert("Heightmaps".to_owned(), Tag::Compound(heightmaps));
    if let Some(retrogen) = &proto.retrogen {
        retrogen.write(&mut tag);
    }
    let entities = proto.entities().iter().cloned().map(Tag::Compound).collect();
    tag.insert("entities".to_owned(), Tag::List(entities));
    if let Some(post_processing) = proto.post_processing() {
        tag.insert("PostProcessing".to_owned(), post_processing.clone());
    }
    tag.into_java_order()
}
