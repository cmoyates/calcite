use crate::game::entities::entity::Entity;
use crate::game::play::body::{Physique, Place};

const FLUID_SPEED: f32 = 0.02;
const WATER_DRAG: f64 = 0.8_f32 as f64;
const LAVA_DRAG: f64 = 0.5;
const AIR_DRAG: f64 = 0.91_f32 as f64;

pub fn travel_flying(entity: &mut Entity, place: &Place, physique: &Physique, input: [f32; 3], air_speed: f32) {
    travel_flying_at(entity, place, physique, input, [FLUID_SPEED, air_speed]);
}

/// LivingEntity.travelFlying (26.4): in any fluid the fluid speed, with the lowest drag of the fluids it is in.
pub fn travel_flying_at(entity: &mut Entity, place: &Place, physique: &Physique, input: [f32; 3], [fluid_speed, air_speed]: [f32; 2]) {
    let fluid_drag = [(entity.in_water(), WATER_DRAG), (entity.in_lava(), LAVA_DRAG)]
        .into_iter()
        .filter_map(|(inside, drag)| inside.then_some(drag))
        .reduce(f64::min);
    let (speed, drag) = match fluid_drag {
        Some(drag) => (fluid_speed, drag),
        None => (air_speed, AIR_DRAG),
    };
    let body = &mut entity.body;
    body.move_relative(speed, input);
    let delta = body.delta;
    body.move_by(place, physique, delta);
    body.delta = body.delta.map(|axis| axis * drag);
}
