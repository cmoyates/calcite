use calcite_data::{SoundHolder, registry};
use calcite_protocol::play::{self, SimpleParticles, Sound};
use calcite_random::RandomSource;

use super::play::{HeldSound, PARTICLE_RANGE, ShieldSound};
use super::entities::Heard;
use super::play::body::Footstep;
use super::{Game, send};
use crate::messages::ConnectionId;

pub const SOUND_EVENTS: &str = "minecraft:sound_event";
const DEFAULT_RANGE: f32 = 16.0;
pub const HOSTILE: i32 = 5;
pub const BLOCKS: i32 = 4;
pub const NEUTRAL: i32 = 6;
pub const PLAYERS: i32 = 7;
pub const LEVEL_UP: SoundEvent = SoundEvent {
    name: "minecraft:entity.player.levelup",
    source: PLAYERS,
};
pub const LEVEL_UP_PITCH: f32 = 1.0;

pub struct SoundEvent {
    pub name: &'static str,
    pub source: i32,
}

pub struct PlacedSound {
    pub level: usize,
    pub position: [f64; 3],
    pub volume: f32,
    pub range: Option<f32>,
    pub packet: Vec<u8>,
}

impl PlacedSound {
    pub fn reach(&self) -> f64 {
        f64::from(self.range.unwrap_or_else(|| range(self.volume)))
    }
}

pub fn range(volume: f32) -> f32 {
    if volume > 1.0 { DEFAULT_RANGE * volume } else { DEFAULT_RANGE }
}

const DEFAULT_SADDLE_SOUND: &str = "minecraft:entity.horse.saddle";

/// Saddleable.DEFAULT_EQUIP_SOUND: only a saddle with this sound takes its wearer's own saddle sound (26.4).
pub fn default_saddle_sound(sound: &calcite_items::EquipSound<'_>) -> bool {
    matches!(sound, calcite_items::EquipSound::Registered(id) if *id == sound_id(DEFAULT_SADDLE_SOUND))
}

pub fn sound_id(name: &str) -> u32 {
    registry(SOUND_EVENTS)
        .and_then(|events| events.id_of(name))
        .unwrap_or_else(|| panic!("{name} is a vanilla sound event")) as u32
}

pub fn holder_packet(holder: SoundHolder, sound: &Sound) -> (Vec<u8>, Option<f32>) {
    match holder {
        SoundHolder::Registered(name) => (play::sound(sound_id(name) as i32, sound), None),
        SoundHolder::Direct(name, range) => (play::direct_sound(name, range, sound).expect("an identifier fits a sound packet"), range),
    }
}

pub fn sound_packet(event: &SoundEvent, position: [f64; 3], volume: f32, pitch: f32, seed: i64) -> Vec<u8> {
    play::sound(sound_id(event.name) as i32, &Sound {
        source: event.source,
        position,
        volume,
        pitch,
        seed,
    })
}

impl Game {
    pub(super) fn play_sound(&self, level: usize, event: &SoundEvent, position: [f64; 3], volume: f32, pitch: f32) {
        let seed = self.shared.world.levels[level].sound_seeds.borrow_mut().next_long();
        let packet = sound_packet(event, position, volume, pitch, seed);
        self.send_sound(&PlacedSound { range: None, level, position, volume, packet }, None);
    }

    pub(super) fn play_footstep(&self, level: usize, step: &Footstep, source: i32, except: Option<ConnectionId>) {
        let seed = self.shared.world.levels[level].sound_seeds.borrow_mut().next_long();
        let sound = Sound {
            source,
            position: step.position,
            volume: step.volume,
            pitch: step.pitch,
            seed,
        };
        let packet = play::sound(step.sound as i32, &sound);
        self.send_sound(&PlacedSound { range: None, level, position: step.position, volume: step.volume, packet }, except);
    }

    pub(super) fn play_ignition_sound(&mut self, level: usize, entity: i32, block: [i32; 3], flint: bool) {
        let random = &mut self.shared.world.levels[level].random;
        let (name, source, pitch) = if flint {
            ("minecraft:item.flintandsteel.use", PLAYERS, random.next_float() * 0.4 + 0.8)
        } else {
            ("minecraft:item.firecharge.use", crate::world::interaction::SOUND_SOURCE_BLOCKS, (random.next_float() - random.next_float()) * 0.2 + 1.0)
        };
        let position = block.map(|axis| f64::from(axis) + 0.5);
        let sound = Footstep { sound: sound_id(name), volume: 1.0, pitch, position };
        self.play_heard(level, entity, &Heard { sound, source, entity: false, except: None });
    }

    pub(super) fn play_heard(&self, level: usize, entity: i32, heard: &Heard) {
        let except = heard.except.and_then(|uuid| self.player_by_profile(uuid));
        let step = &heard.sound;
        let seed = self.shared.world.levels[level].sound_seeds.borrow_mut().next_long();
        let packet = if heard.entity {
            play::sound_entity(step.sound as i32, heard.source, entity, step.volume, step.pitch, seed)
        } else {
            let sound = Sound { source: heard.source, position: step.position, volume: step.volume, pitch: step.pitch, seed };
            play::sound(step.sound as i32, &sound)
        };
        self.send_sound(&PlacedSound { range: None, level, position: step.position, volume: step.volume, packet }, except);
    }

    pub(super) fn send_nearby_particles(&self, level: usize, position: [f64; 3], particles: &SimpleParticles) {
        self.send_nearby_packet(level, position, play::simple_particles(particles));
    }

    pub(super) fn send_nearby_packet(&self, level: usize, position: [f64; 3], packet: Vec<u8>) -> bool {
        let mut sent = false;
        for (id, player) in self.in_game() {
            if player.level_index() == level && player.block_center_within(position, PARTICLE_RANGE) {
                send(&self.peers[&id].commands, packet.clone());
                sent = true;
            }
        }
        sent
    }

    pub(super) fn send_sound(&self, sound: &PlacedSound, except: Option<ConnectionId>) {
        let reach = sound.reach();
        for (id, player) in self.in_game() {
            if player.level_index() != sound.level || Some(id) == except {
                continue;
            }
            let distance: f64 = sound
                .position
                .iter()
                .zip(player.position())
                .map(|(from, to)| (from - to) * (from - to))
                .sum();
            if distance < reach * reach {
                send(&self.peers[&id].commands, sound.packet.clone());
            }
        }
    }

    pub(super) fn play_shield_sound(&mut self, level: usize, shield: &ShieldSound) {
        let pitch = ShieldSound::pitch(self.shared.world.levels[level].random.next_float());
        self.play_held(level, &shield.sound, PLAYERS, shield.position, (shield.volume, pitch), None);
    }

    pub(super) fn play_held(&self, level: usize, sound: &HeldSound, source: i32, position: [f64; 3], (volume, pitch): (f32, f32), except: Option<ConnectionId>) {
        let seed = self.shared.world.levels[level].sound_seeds.borrow_mut().next_long();
        let placed = Sound { source, position, volume, pitch, seed };
        let (packet, range) = match sound {
            HeldSound::Registered(id) => (play::sound(*id as i32, &placed), None),
            HeldSound::Direct(name, range) => (play::direct_sound(name, *range, &placed).expect("an identifier fits a sound packet"), *range),
        };
        self.send_sound(&PlacedSound { range, level, position, volume, packet }, except);
    }
}
