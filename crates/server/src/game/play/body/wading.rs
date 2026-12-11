use super::Body;
use crate::physics::Aabb;
use crate::world::Level;
use crate::world::fluids::FluidContact;

const MARGIN: f64 = 0.001;
const WATER_PUSH: f64 = 0.014;
const LAVA_PUSH: f64 = 0.002_333_333_333_333_333_5;
const FAST_LAVA_PUSH: f64 = 0.007;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Pushing {
    Entity,
    Player,
    None,
}

#[derive(Clone, Copy)]
pub struct Wading {
    pub cover: Option<Aabb>,
    pub pushing: Pushing,
    pub first_tick: bool,
    pub in_water: bool,
}

#[derive(Clone, Default)]
pub struct Waded {
    pub contact: FluidContact,
    pub in_water: bool,
    pub splashed: Option<[f64; 3]>,
}

fn covered(mut area: Aabb, cover: Option<Aabb>) -> Option<Aabb> {
    let Some(cover) = cover else {
        return Some(area);
    };
    if cover.max[1] >= area.max[1] {
        return None;
    }
    area.min[1] = area.min[1].max(cover.max[1]);
    Some(area)
}

impl Body {
    pub fn wade(&mut self, level: &Level, area: Aabb, eye_height: f32, wading: &Wading) -> Waded {
        let [x, y, z] = self.position;
        let eye = [x, y + f64::from(eye_height), z];
        let contact = match covered(area.deflate(MARGIN), wading.cover) {
            Some(covered) => level.fluid_contact((&covered, area.min[1]), eye, wading.pushing != Pushing::None),
            None => FluidContact::default(),
        };
        let in_water = contact.is_in(true);
        let splashed = (in_water && !wading.in_water && !wading.first_tick).then_some(self.delta);
        if wading.pushing != Pushing::None {
            let player = wading.pushing == Pushing::Player;
            let lava_push = if level.dimension_flag(calcite_data::env_ids::FAST_LAVA) { FAST_LAVA_PUSH } else { LAVA_PUSH };
            let water = in_water.then(|| contact.impulse(true, WATER_PUSH, player)).flatten();
            let lava = contact.is_in(false).then(|| contact.impulse(false, lava_push, player)).flatten();
            if water.is_some() || lava.is_some() {
                let sum = [0, 1, 2].map(|axis| 0.0 + water.map_or(0.0, |push| push[axis]) + lava.map_or(0.0, |push| push[axis]));
                let impulse = crate::world::fluids::current_impulse(self.delta, sum);
                self.delta = [0, 1, 2].map(|axis| self.delta[axis] + impulse[axis]);
            }
        }
        Waded { contact, in_water, splashed }
    }
}
