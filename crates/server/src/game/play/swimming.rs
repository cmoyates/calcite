use crate::outbox::Outbox;
use calcite_random::RandomSource;


use super::body::{Afflicted, Bearing, Immersion, Physique};
use super::{PlayListener, SPECTATOR};
use crate::game::Shared;
use crate::game::entities::wetness::splash_volume;

const SPLASH: &str = "minecraft:entity.player.splash";
const SPLASH_EVENT: &str = "minecraft:splash";
const HIGH_SPEED_SPLASH: &str = "minecraft:entity.player.splash.high_speed";
const HIGH_SPEED: f32 = 0.25;
const PITCH_SPREAD: f32 = 0.4;

impl PlayListener {
    pub fn is_swimming(&self) -> bool {
        !self.abilities.flying() && self.game_mode != SPECTATOR && self.entity_data.swimming()
    }

    pub fn in_water(&self) -> bool {
        self.movement.wetness.touching_water
    }

    pub fn in_lava(&self) -> bool {
        self.movement.wetness.in_lava(self.in_first_tick())
    }

    pub(super) fn physique(&self, shared: &Shared) -> Physique {
        Physique::of(&self.attributes, &self.entity_data, &self.bearing(), self.immersion(shared), self.afflicted()).colliding(self.collider()).after_powder_snow(self.timers.was_in_powder_snow)
    }

    pub(super) fn bearing(&self) -> Bearing {
        Bearing {
            flying: self.abilities.flying(),
            spectator: self.game_mode == SPECTATOR,
            swimming: self.is_swimming(),
            fall_flying: self.entity_data.fall_flying(),
        }
    }

    pub(super) fn immersion(&self, shared: &Shared) -> Immersion {
        self.movement.wetness.immersion(self.in_first_tick(), crate::game::entities::wetness::fluid_jump_threshold(self.dimensions(shared).eye_height))
    }

    pub(super) fn afflicted(&self) -> Afflicted {
        Afflicted::of(&self.effects)
    }

    pub fn set_vehicle_cover(&mut self, cover: Option<crate::physics::Aabb>) {
        self.movement.wetness.vehicle_cover = cover;
    }

    pub(super) fn tick_fluids(&mut self, shared: &Shared, commands: &Outbox) {
        self.movement.eyes_were_in_water = self.movement.wetness.contact.eyes_in(true);
        self.situated(shared, commands, |movement, situation| movement.update_fluid_interaction(situation));
        self.play_splash(shared);
        self.update_swimming(shared);
    }

    pub(super) fn play_splash(&mut self, shared: &Shared) {
        let Some(delta) = self.movement.take_splash() else {
            return;
        };
        if self.game_mode == SPECTATOR {
            return;
        }
        let volume = splash_volume(delta);
        let sound = if volume < HIGH_SPEED { SPLASH } else { HIGH_SPEED_SPLASH };
        let pitch = 1.0 + (self.random.next_float() - self.random.next_float()) * PITCH_SPREAD;
        self.play_sound_to_others(sound, volume, pitch, shared);
        self.vibrate(SPLASH_EVENT);
    }

    fn update_swimming(&mut self, shared: &Shared) {
        let sprinting = self.entity_data.sprinting();
        let in_water = self.in_water();
        let swimming = if self.abilities.flying() {
            false
        } else if self.is_swimming() {
            sprinting && in_water && self.vehicle.is_none()
        } else {
            let feet = self.movement.body.block_position();
            let water_here = || shared.world.levels[self.level].fluid(feet).kind().is_water();
            sprinting && self.movement.eyes_were_in_water && in_water && self.vehicle.is_none() && water_here()
        };
        self.entity_data.set_swimming(swimming);
    }
}
