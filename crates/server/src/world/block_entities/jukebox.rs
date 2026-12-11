use calcite_data::jukebox_song;
use calcite_items::{ItemStack, Value};
use calcite_nbt::{Compound, Tag};

const RECORD_ITEM: &str = "RecordItem";
const TICKS_SINCE_SONG_STARTED: &str = "ticks_since_song_started";
const JUKEBOX_PLAYABLE: &str = "minecraft:jukebox_playable";
const FINISH_GRACE_TICKS: i64 = 20;
const PLAYLIST_POSITION: &str = "playlist_position";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Jukebox {
    pub item: Option<ItemStack>,
    pub song: Option<u32>,
    pub ticks: i64,
    pub replaced: Option<ItemStack>,
    /// 26.4 playlist: the chest slot the current disc came from.
    pub playlist_position: Option<i32>,
}

pub fn is_music_disc(stack: Option<&ItemStack>) -> bool {
    stack.is_some_and(|stack| stack.component(JUKEBOX_PLAYABLE).is_some())
}

/// JukeboxBlockEntity.findNextPlaylistPosition.
pub fn next_playlist_position(items: &[Option<ItemStack>], start: i32) -> Option<i32> {
    let size = items.len() as i32;
    let start = start.clamp(-1, size);
    (1..=size).map(|offset| (start + offset) % size).find(|&slot| is_music_disc(items[slot as usize].as_ref()))
}

pub fn song_of(stack: &ItemStack) -> Option<u32> {
    match stack.component(JUKEBOX_PLAYABLE) {
        Some(Value::Reference(song)) => Some(*song),
        _ => None,
    }
}

pub fn has_finished(song: u32, ticks: i64) -> bool {
    let length = jukebox_song(song).map_or(0.0, |song| song.length_in_seconds);
    ticks >= i64::from((length * 20.0).ceil() as i32) + FINISH_GRACE_TICKS
}

pub fn comparator_output(stack: Option<&ItemStack>) -> i32 {
    stack
        .and_then(song_of)
        .and_then(jukebox_song)
        .map_or(0, |song| song.comparator_output)
}

impl Jukebox {
    pub fn load(&self, tag: &Compound) -> Jukebox {
        let item = tag.get(RECORD_ITEM).and_then(ItemStack::decode);
        let replaced = self
            .item
            .as_ref()
            .filter(|old| self.song.is_some() && !old.is_empty() && !item.as_ref().is_some_and(|new| new.same_item_same_components(old)))
            .cloned();
        let (song, ticks) = if replaced.is_some() { (None, 0) } else { (self.song, self.ticks) };
        let playlist_position = tag.int(PLAYLIST_POSITION);
        let mut jukebox = Jukebox { item, song, ticks, replaced, playlist_position };
        if let Some(ticks) = tag.get(TICKS_SINCE_SONG_STARTED).and_then(Tag::long_value)
            && let Some(song) = jukebox.item.as_ref().and_then(song_of)
            && !has_finished(song, ticks)
        {
            jukebox.song = Some(song);
            jukebox.ticks = ticks;
        }
        jukebox
    }

    pub fn save(&self, tag: &mut Compound) {
        if let Some(item) = self.item.as_ref().filter(|item| !item.is_empty()) {
            tag.insert(RECORD_ITEM.to_owned(), item.encode());
        }
        if self.song.is_some() {
            tag.insert(TICKS_SINCE_SONG_STARTED.to_owned(), Tag::Long(self.ticks));
        }
        if let Some(position) = self.playlist_position {
            tag.insert(PLAYLIST_POSITION.to_owned(), Tag::Int(position));
        }
    }
}
