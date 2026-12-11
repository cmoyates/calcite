use calcite_random::RandomSource;

use super::data::{SILENT, SWIMMING_FLAG};
use super::entity::{Behavior, Entity};
use super::tick::Effect;
pub use crate::game::play::body::Pushing;
use crate::game::play::body::{Body, Footstep, Immersion, Waded, Wading};
use crate::physics::{Aabb, Dimensions};
use crate::world::Level;
use crate::world::fluids::FluidContact;

const SPLASH_SOUND: &str = "minecraft:entity.generic.splash";
const SPLASH_VOLUME: f32 = 0.2;
const CONTROLLED_SPLASH_VOLUME: f32 = 0.9;
const HIGH_SPEED_SPLASH: f32 = 0.25;
const SPLASH_HORIZONTAL: f64 = 0.2_f32 as f64;
const SPLASH_PITCH_SPREAD: f32 = 0.4;
const NEUTRAL: i32 = 6;
const AMBIENT: i32 = 8;
const SPLASH_EVENT: &str = "minecraft:splash";
const SPLASH_PARTICLES_PER_WIDTH: f32 = 20.0;
const BUBBLE_DRAWS: usize = 3;
const SPLASH_DRAWS: usize = 2;
const LOW_EYES: f32 = 0.4;
const FLUID_JUMP_THRESHOLD: f64 = 0.4;

#[derive(Clone, Default)]
#[repr(C)]
pub struct Wetness {
    pub touching_water: bool,
    pub eyes_were_in_water: bool,
    pub contact: FluidContact,
    pub controller_motion: Option<[f64; 3]>,
    pub vehicle_cover: Option<Aabb>,
}

pub fn splash_volume(delta: [f64; 3]) -> f32 {
    motion_volume(delta, SPLASH_VOLUME)
}

pub fn motion_volume([dx, dy, dz]: [f64; 3], modifier: f32) -> f32 {
    ((dx * dx * SPLASH_HORIZONTAL + dy * dy + dz * dz * SPLASH_HORIZONTAL).sqrt() as f32 * modifier).min(1.0)
}

pub fn fluid_jump_threshold(eye_height: f32) -> f64 {
    if eye_height < LOW_EYES { 0.0 } else { FLUID_JUMP_THRESHOLD }
}

impl Wetness {
    pub fn in_lava(&self, first_tick: bool) -> bool {
        !first_tick && self.contact.is_in(false)
    }

    pub fn immersion(&self, first_tick: bool, jump_threshold: f64) -> Immersion {
        Immersion {
            in_water: self.touching_water,
            in_lava: self.in_lava(first_tick),
            shallow_lava: self.contact.height(false) <= jump_threshold,
        }
    }

    pub fn update(&mut self, body: &mut Body, place: &Level, (area, size): (Aabb, Dimensions), first_tick: bool, pushing: Pushing) -> Option<[f64; 3]> {
        let wading = Wading { cover: self.vehicle_cover, pushing, first_tick, in_water: self.touching_water };
        let waded = body.wade(place, area, size.eye_height, &wading);
        self.settle(waded)
    }

    fn settle(&mut self, waded: Waded) -> Option<[f64; 3]> {
        self.contact = waded.contact;
        self.touching_water = waded.in_water;
        waded.splashed
    }
}

impl Entity {
    pub fn in_water(&self) -> bool {
        self.wetness.touching_water
    }

    pub fn in_lava(&self) -> bool {
        self.wetness.in_lava(self.first_tick)
    }

    pub fn fluid_height(&self, water: bool) -> f64 {
        self.wetness.contact.height(water)
    }

    pub fn in_any_fluid(&self) -> bool {
        self.wetness.contact.touches_any()
    }

    pub fn eye_in_water(&self) -> bool {
        self.wetness.contact.eyes_in(true)
    }

    pub fn under_water(&self) -> bool {
        self.wetness.eyes_were_in_water && self.in_water()
    }

    pub fn update_swimming(&mut self, place: &Level) {
        let free = self.data.sprinting() && self.vehicle.is_none();
        let swimming = if self.data.swimming() {
            free && self.in_water()
        } else {
            free && self.under_water() && place.fluid(self.body.block_position()).kind().is_water()
        };
        self.data.set_flag(SWIMMING_FLAG, swimming);
    }

    pub fn update_fluid_interaction(&mut self, place: &Level, effects: &mut Vec<Effect>) {
        let size = self.size();
        let pushing = if self.pushed_by_fluid() { Pushing::Entity } else { Pushing::None };
        let area = self.bounding_box();
        if let Some(delta) = self.wetness.update(&mut self.body, place, (area, size), self.first_tick, pushing) {
            self.splash(delta, effects);
        }
    }

    fn pushed_by_fluid(&self) -> bool {
        match self.behavior {
            Behavior::Arrow(_) => !super::arrow::in_ground(&self.data),
            _ => super::mob::pushed_by_fluid(self),
        }
    }

    pub fn water_splash(&mut self, effects: &mut Vec<Effect>) {
        self.splash(self.body.delta, effects);
    }

    fn splash(&mut self, delta: [f64; 3], effects: &mut Vec<Effect>) {
        if matches!(self.behavior, Behavior::Orb(_)) {
            return;
        }
        let speed = match self.wetness.controller_motion {
            Some(motion) => motion_volume(motion, CONTROLLED_SPLASH_VOLUME),
            None => splash_volume(delta),
        };
        let pitch = 1.0 + (self.random.next_float() - self.random.next_float()) * SPLASH_PITCH_SPREAD;
        let particles = 1.0 + self.size().width * SPLASH_PARTICLES_PER_WIDTH;
        let count = (0..).take_while(|index| (*index as f32) < particles).count();
        for _ in 0..count * (BUBBLE_DRAWS + SPLASH_DRAWS) {
            self.random.next_double();
        }
        if !self.data.boolean(SILENT) {
            self.splash_sound(speed, pitch, effects);
        }
        effects.push(super::vibrations::game_event(self, SPLASH_EVENT));
    }

    fn splash_sound(&self, speed: f32, pitch: f32, effects: &mut Vec<Effect>) {
        let generic = calcite_data::registry("minecraft:sound_event")
            .and_then(|events| events.id_of(SPLASH_SOUND))
            .expect("vanilla has the splash sound") as u32;
        let sound = match &self.behavior {
            Behavior::Mob(mob) if speed < HIGH_SPEED_SPLASH => mob.splash_sound(),
            _ => generic,
        };
        let source = match &self.behavior {
            Behavior::Mob(mob) => mob.sound_source(),
            Behavior::Item(_) => AMBIENT,
            _ => NEUTRAL,
        };
        let step = Footstep { sound, volume: speed, pitch, position: self.body.position };
        effects.push(Effect::Sound(step, source));
    }
}
