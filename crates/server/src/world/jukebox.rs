use std::sync::LazyLock;

use calcite_data::{Block, BlockState};
use calcite_items::ItemStack;
use calcite_random::RandomSource;

use super::game_events::{BLOCK_CHANGE, Context};
use super::Level;
use super::block_entities::{Data, Jukebox, has_finished, song_of};
use super::blocks::{Pos, UPDATE_CLIENTS, named};
use super::interaction::{Effect, ParticleEffect, is_true, with_bool};

const HAS_RECORD: &str = "has_record";
const PLAY_EVENT: i32 = 1010;
const JUKEBOX_PLAY: &str = "minecraft:jukebox_play";
const JUKEBOX_STOP_PLAY: &str = "minecraft:jukebox_stop_play";
const STOP_EVENT: i32 = 1011;
const PLAY_EVENT_INTERVAL: i64 = 20;
const OUTPUT_HEIGHT: f64 = 1.01;
const OUTPUT_SPREAD: f32 = 0.7;
const NOTE_HEIGHT: f32 = 1.2;
const NOTE_COLORS: i32 = 4;
const NOTE_COLOR_STEP: f32 = 24.0;
const NOTE_PARTICLE: &str = "minecraft:note";
const MAX_SIGNAL: i32 = 15;

static JUKEBOX: LazyLock<Block> = LazyLock::new(|| named("minecraft:jukebox"));
static NOTE: LazyLock<i32> = LazyLock::new(|| calcite_data::particle_id(NOTE_PARTICLE));

pub fn has_record(state: BlockState) -> bool {
    is_true(state, HAS_RECORD)
}

impl Level {
    /// JukeboxBlock.neighborChanged (26.4): keeps playlist_mode in step with the chest above.
    /// The playlist itself (playing discs from that chest) and the jukebox menu are #20.
    pub(in crate::world) fn jukebox_neighbor_changed(&mut self, state: BlockState, pos: Pos) {
        let playlist = calcite_worldgen::feature::shape::in_playlist_mode(self, pos);
        let updated = with_bool(state, calcite_worldgen::feature::shape::PLAYLIST_MODE, playlist);
        if updated != state {
            self.set_block(pos, updated, UPDATE_CLIENTS);
        }
    }

    fn jukebox(&self, pos: Pos) -> Option<&Jukebox> {
        match &self.block_entity(pos)?.data {
            Data::Jukebox(jukebox) => Some(jukebox),
            _ => None,
        }
    }

    fn jukebox_mut(&mut self, pos: Pos) -> Option<&mut Jukebox> {
        match &mut self.block_entity_mut(pos)?.data {
            Data::Jukebox(jukebox) => Some(jukebox),
            _ => None,
        }
    }

    pub(in crate::world) fn jukebox_signal(&self, pos: Pos) -> i32 {
        if self.jukebox(pos).is_some_and(|jukebox| jukebox.song.is_some()) { MAX_SIGNAL } else { 0 }
    }

    pub fn has_jukebox(&self, pos: Pos) -> bool {
        self.jukebox(pos).is_some()
    }

    pub(in crate::world) fn jukebox_record(&self, pos: Pos) -> Option<&ItemStack> {
        self.jukebox(pos)?.item.as_ref()
    }

    pub fn set_record(&mut self, pos: Pos, record: Option<ItemStack>) {
        let Some(jukebox) = self.jukebox_mut(pos) else {
            return;
        };
        let song = record.as_ref().and_then(song_of);
        let inserted = record.is_some();
        jukebox.item = record;
        self.notify_record_changed(pos, inserted);
        match song {
            Some(song) if inserted => self.play_song(pos, song),
            _ => self.stop_song(pos),
        }
    }

    pub fn accepts_record(&self, pos: Pos, record: &ItemStack) -> bool {
        self.jukebox(pos).is_some_and(|jukebox| jukebox.item.is_none()) && record.component("minecraft:jukebox_playable").is_some()
    }

    pub(in crate::world) fn pop_out_record(&mut self, pos: Pos) {
        let Some(record) = self.jukebox_mut(pos).and_then(|jukebox| jukebox.item.take()).filter(|item| !item.is_empty()) else {
            return;
        };
        self.notify_record_changed(pos, false);
        self.stop_song(pos);
        self.eject_record(pos, record);
    }

    pub(in crate::world) fn jukebox_set_removed(&mut self, pos: Pos, state: BlockState) {
        self.block_game_event(JUKEBOX_STOP_PLAY, pos, Context::of(None, Some(state)));
        self.level_event(STOP_EVENT, pos, 0);
    }

    pub(in crate::world) fn jukebox_loaded(&mut self, pos: Pos) {
        let Some(jukebox) = self.jukebox_mut(pos) else {
            return;
        };
        let Some(old) = jukebox.replaced.take() else {
            return;
        };
        let item = jukebox.item.replace(old);
        let (song, ticks) = (jukebox.song.take(), jukebox.ticks);
        self.song_stopped(pos);
        if let Some(jukebox) = self.jukebox_mut(pos) {
            jukebox.item = item;
            jukebox.song = song;
            jukebox.ticks = ticks;
        }
    }

    fn eject_record(&mut self, pos: Pos, record: ItemStack) {
        let [x, y, z] = pos.map(f64::from);
        let offset_x = f64::from((self.random.next_float() - 0.5) * OUTPUT_SPREAD);
        let offset_z = f64::from((self.random.next_float() - 0.5) * OUTPUT_SPREAD);
        self.drop_item([x + 0.5 + offset_x, y + OUTPUT_HEIGHT, z + 0.5 + offset_z], record);
        self.song_changed(pos);
    }

    fn notify_record_changed(&mut self, pos: Pos, inserted: bool) {
        let Some(entity) = self.block_entity(pos) else {
            return;
        };
        let state = entity.state;
        if self.block(pos) == state {
            let changed = with_bool(state, HAS_RECORD, inserted);
            self.set_block(pos, changed, UPDATE_CLIENTS);
            self.block_game_event(BLOCK_CHANGE, pos, Context::of(None, Some(changed)));
        }
    }

    fn play_song(&mut self, pos: Pos, song: u32) {
        if let Some(jukebox) = self.jukebox_mut(pos) {
            jukebox.song = Some(song);
            jukebox.ticks = 0;
        }
        self.level_event(PLAY_EVENT, pos, song as i32);
        self.song_changed(pos);
    }

    fn stop_song(&mut self, pos: Pos) {
        let Some(jukebox) = self.jukebox_mut(pos).filter(|jukebox| jukebox.song.is_some()) else {
            return;
        };
        jukebox.song = None;
        jukebox.ticks = 0;
        self.song_stopped(pos);
    }

    fn song_stopped(&mut self, pos: Pos) {
        let state = self.block(pos);
        self.block_game_event(JUKEBOX_STOP_PLAY, pos, Context::of(None, Some(state)));
        self.level_event(STOP_EVENT, pos, 0);
        self.song_changed(pos);
    }

    fn song_changed(&mut self, pos: Pos) {
        self.update_neighbors_at(pos, *JUKEBOX);
        self.mark_block_entity_unsaved(pos);
        self.update_neighbour_for_output_signal(pos, *JUKEBOX);
    }

    pub(in crate::world) fn tick_jukebox(&mut self, pos: Pos) {
        let Some(&Jukebox { song: Some(song), ticks, .. }) = self.jukebox(pos) else {
            return;
        };
        if has_finished(song, ticks) {
            self.stop_song(pos);
            return;
        }
        if ticks % PLAY_EVENT_INTERVAL == 0 {
            let state = self.block(pos);
            self.block_game_event(JUKEBOX_PLAY, pos, Context::of(None, Some(state)));
            let [x, y, z] = pos.map(f64::from);
            let color = RandomSource::next_int_bounded(&mut self.random, NOTE_COLORS) as f32 / NOTE_COLOR_STEP;
            self.queue_effect(Effect::Particle(ParticleEffect {
                kind: *NOTE,
                position: [x + 0.5, y + f64::from(NOTE_HEIGHT), z + 0.5],
                spread: [color, 0.0, 0.0],
                speed: 1.0,
                count: 0,
            }));
        }
        if let Some(jukebox) = self.jukebox_mut(pos) {
            jukebox.ticks += 1;
        }
    }
}
