use calcite_nbt::{Compound, Tag};
use calcite_worldgen::retrogen::Retrogen;

use crate::world::chunk_map::ChunkStatus;

const KEY: &str = "retrogen";
const TARGET: &str = "target_status";
const RERUN: &str = "statuses_to_rerun";
const BELOW_ZERO: &str = "has_below_zero_retrogen";
const MISSING_BEDROCK: &str = "missing_bedrock";

/// 26.4 RetroGen: generation to redo on an old chunk, up to its target status.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedRetrogen {
    pub target: ChunkStatus,
    pub statuses_to_rerun: Vec<ChunkStatus>,
    pub below_zero: bool,
    missing_bedrock: Vec<i64>,
}

impl SavedRetrogen {
    pub fn read(nbt: &Compound) -> Option<SavedRetrogen> {
        let saved = nbt.compound(KEY)?;
        let target = non_empty_status(saved.string(TARGET)?)?;
        let statuses_to_rerun = match saved.get(RERUN) {
            Some(Tag::List(statuses)) => {
                statuses.iter().map(|status| match status { Tag::String(name) => non_empty_status(name), _ => None }).collect::<Option<Vec<_>>>()?
            }
            _ => return None,
        };
        let below_zero = saved.byte(BELOW_ZERO).is_some_and(|flag| flag != 0);
        let mut missing_bedrock = saved.get(MISSING_BEDROCK).and_then(longs).unwrap_or_default();
        while missing_bedrock.last() == Some(&0) {
            missing_bedrock.pop();
        }
        Some(SavedRetrogen { target, statuses_to_rerun, below_zero, missing_bedrock })
    }

    pub fn write(&self, tag: &mut Compound) {
        let mut saved = Compound::new();
        saved.insert(TARGET.to_owned(), Tag::String(self.target.name().to_owned()));
        let rerun = self.statuses_to_rerun.iter().map(|status| Tag::String(status.name().to_owned())).collect();
        saved.insert(RERUN.to_owned(), Tag::List(rerun));
        if self.below_zero {
            saved.insert(BELOW_ZERO.to_owned(), Tag::Byte(1));
        }
        if !self.missing_bedrock.is_empty() {
            saved.insert(MISSING_BEDROCK.to_owned(), Tag::LongArray(self.missing_bedrock.clone()));
        }
        tag.insert(KEY.to_owned(), Tag::Compound(saved));
    }

    /// RetroGen.getNextStatus: advance until a status that reruns, or the target.
    pub fn next_status(&self, mut status: ChunkStatus) -> ChunkStatus {
        while status < self.target {
            let Some(next) = status.next() else {
                return status;
            };
            if self.statuses_to_rerun.contains(&next) {
                return status;
            }
            status = next;
        }
        self.target
    }

    pub fn raw(&self) -> Retrogen {
        Retrogen::new(self.missing_bedrock.iter().map(|&word| word as u64).collect())
    }
}

fn non_empty_status(name: &str) -> Option<ChunkStatus> {
    match name.contains(':') {
        true => ChunkStatus::named(name),
        false => ChunkStatus::named(&format!("minecraft:{name}")),
    }
    .filter(|&status| status != ChunkStatus::Empty)
}

fn longs(tag: &Tag) -> Option<Vec<i64>> {
    match tag {
        Tag::LongArray(longs) => Some(longs.clone()),
        Tag::IntArray(ints) => Some(ints.iter().map(|&int| i64::from(int)).collect()),
        Tag::ByteArray(bytes) => Some(bytes.iter().map(|&byte| i64::from(byte)).collect()),
        Tag::List(list) => list.iter().map(Tag::long_value).collect(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn retrogen(target: ChunkStatus, statuses_to_rerun: Vec<ChunkStatus>) -> SavedRetrogen {
        SavedRetrogen { target, statuses_to_rerun, below_zero: false, missing_bedrock: Vec::new() }
    }

    #[test]
    fn upgraded_full_chunk_skips_to_full_after_biomes() {
        let upgraded = retrogen(ChunkStatus::Full, vec![ChunkStatus::Biomes]);
        assert_eq!(upgraded.next_status(ChunkStatus::Biomes), ChunkStatus::Full);
    }

    #[test]
    fn below_zero_chunk_stops_before_each_rerun() {
        let upgraded = retrogen(ChunkStatus::Full, vec![ChunkStatus::Biomes, ChunkStatus::Spawn, ChunkStatus::Full]);
        assert_eq!(upgraded.next_status(ChunkStatus::Biomes), ChunkStatus::Light);
        assert_eq!(upgraded.next_status(ChunkStatus::Spawn), ChunkStatus::Spawn);
    }
}
