use calcite_data::{Direction, FluidState, FluidType};
use calcite_physics::SupportType;
use calcite_worldgen::feature::LevelReader;

use super::HORIZONTAL;
use crate::physics::Aabb;
use crate::world::{Level, Slot};
use crate::world::blocks::Pos;
use crate::world::chunk_map::FullStatus;

const BLOCKS_FLUID_FLOW: &str = "minecraft:blocks_fluid_flow";
const ICE_BLOCKS: [&str; 2] = ["minecraft:ice", "minecraft:frosted_ice"];
const DROP_HEIGHT: f32 = 0.888_888_9;
const SHALLOW: f64 = 0.4;
const FALLING_PULL: f64 = -6.0;
const NORMALIZE_LIMIT: f64 = 1.0e-5_f32 as f64;
const STILL_SQR: f64 = 9.0e-6;
const MIN_LENGTH: f32 = 1.0e-5;
const MIN_IMPULSE: f64 = 0.004_500_000_000_000_000_5;

#[derive(Default, Clone, Copy)]
pub struct Current {
    height: f64,
    sum: [f64; 3],
    count: i32,
}

#[derive(Clone)]
struct Tracker {
    kind: FluidType,
    height: f64,
    eyes_inside: bool,
}

#[derive(Clone, Default)]
pub struct FluidContact {
    trackers: Vec<Tracker>,
    water: Current,
    lava: Current,
    touched_while_moving: Vec<FluidType>,
}

/// Fluid.fallDistanceMultiplier (26.4): water ends a fall, lava halves it every tick.
fn fall_distance_multiplier(kind: FluidType) -> f32 {
    if kind.is_water() {
        0.0
    } else if kind.is_lava() {
        0.5
    } else {
        1.0
    }
}

fn normalize([x, y, z]: [f64; 3]) -> [f64; 3] {
    let length = (x * x + y * y + z * z).sqrt();
    if length < NORMALIZE_LIMIT { [0.0; 3] } else { [x / length, y / length, z / length] }
}

fn length_squared([x, y, z]: [f64; 3]) -> f64 {
    x * x + y * y + z * z
}

impl FluidContact {
    pub fn height(&self, water: bool) -> f64 {
        self.trackers
            .iter()
            .filter(|tracker| tracker.kind.is_water() == water && (water || tracker.kind.is_lava()))
            .fold(0.0, |height, tracker| if tracker.height > height { tracker.height } else { height })
    }

    pub fn touches_any(&self) -> bool {
        !self.trackers.is_empty()
    }

    pub fn is_in(&self, water: bool) -> bool {
        self.height(water) > 0.0
    }

    pub fn eyes_in(&self, water: bool) -> bool {
        self.trackers
            .iter()
            .any(|tracker| tracker.eyes_inside && tracker.kind.is_water() == water && (water || tracker.kind.is_lava()))
    }

    /// CurrentAccumulator.getImpulse (26.4): one fluid's push, before applyCurrentsTo's minimum.
    pub fn impulse(&self, water: bool, scale: f64, player: bool) -> Option<[f64; 3]> {
        let current = if water { &self.water } else { &self.lava };
        if current.count == 0 || length_squared(current.sum) < NORMALIZE_LIMIT {
            return None;
        }
        let direction = if player {
            current.sum.map(|axis| axis * (1.0 / f64::from(current.count)))
        } else {
            normalize(current.sum)
        };
        Some(direction.map(|axis| axis * scale))
    }
}

/// EntityFluidInteraction.applyCurrentsTo (26.4): the summed impulse is raised to the minimum when it would
/// leave the entity nearly still horizontally.
pub fn current_impulse(delta: [f64; 3], impulse: [f64; 3]) -> [f64; 3] {
    let horizontal = (delta[0] + impulse[0]).powi(2) + (delta[2] + impulse[2]).powi(2);
    let length = length_squared(impulse).sqrt();
    if horizontal < STILL_SQR && length > f64::from(MIN_LENGTH) && length < MIN_IMPULSE {
        return normalize(impulse).map(|axis| axis * MIN_IMPULSE);
    }
    impulse
}

impl FluidContact {

    /// EntityFluidInteraction.visitedFluidDuringMovement: lasts until the next fluid update.
    pub fn visit_while_moving(&mut self, kind: FluidType) {
        if !self.touched_while_moving.contains(&kind) {
            self.touched_while_moving.push(kind);
        }
    }

    /// EntityFluidInteraction.getFallDistanceMultiplier.
    pub fn fall_distance_multiplier(&self) -> f32 {
        if self.touched_while_moving.iter().any(|&kind| fall_distance_multiplier(kind) == 0.0) {
            return 0.0;
        }
        self.trackers
            .iter()
            .filter(|tracker| tracker.height > 0.0)
            .fold(1.0, |multiplier: f32, tracker| multiplier.min(fall_distance_multiplier(tracker.kind)))
    }

    fn tracker(&mut self, kind: FluidType) -> &mut Tracker {
        let index = match self.trackers.iter().position(|tracker| tracker.kind == kind) {
            Some(index) => index,
            None => {
                self.trackers.push(Tracker { kind, height: 0.0, eyes_inside: false });
                self.trackers.len() - 1
            }
        };
        &mut self.trackers[index]
    }
}

fn affects_flow(kind: FluidType, neighbour: FluidState) -> bool {
    neighbour.is_empty() || neighbour.kind() == kind
}

impl Level {
    fn has_fluid_and_loaded(&self, low: Pos, high: Pos) -> bool {
        let mut has_fluid = false;
        for chunk_z in low[2] >> 4..=high[2] >> 4 {
            for chunk_x in low[0] >> 4..=high[0] >> 4 {
                let loaded = (self.chunk_map.full_status((chunk_x, chunk_z)) >= FullStatus::Full).then(|| self.chunks.get(&(chunk_x, chunk_z))).flatten();
                let Some(Slot::Loaded { chunk, .. }) = loaded else {
                    self.chunk_reads.peek((chunk_x, chunk_z), false);
                    return false;
                };
                self.chunk_reads.peek((chunk_x, chunk_z), true);
                for section_y in low[1] >> 4..=high[1] >> 4 {
                    if let Some(index) = chunk.section_index(section_y << 4) {
                        has_fluid |= chunk.sections[index].fluids > 0;
                    }
                }
            }
        }
        has_fluid
    }

    pub fn fluid_contact(&self, (area, entity_y): (&Aabb, f64), eye: [f64; 3], with_current: bool) -> FluidContact {
        let mut contact = FluidContact::default();
        let low = area.min.map(|axis| axis.floor() as i32);
        let high = area.max.map(|axis| axis.ceil() as i32 - 1);
        let eye_block = [eye[0].floor() as i32, eye[2].floor() as i32];
        if !self.has_fluid_and_loaded([low[0] - 1, low[1], low[2] - 1], [high[0] + 1, high[1], high[2] + 1]) {
            return contact;
        }
        for x in low[0]..=high[0] {
            for y in low[1]..=high[1] {
                for z in low[2]..=high[2] {
                    let pos = [x, y, z];
                    let fluid = self.fluid(pos);
                    if fluid.is_empty() {
                        continue;
                    }
                    let bottom = f64::from(y);
                    let top = bottom + f64::from(self.fluid_height(fluid, pos));
                    if top < area.min[1] {
                        continue;
                    }
                    let kind = fluid.kind();
                    let tracker = contact.tracker(kind);
                    if x == eye_block[0] && z == eye_block[1] && eye[1] >= bottom && eye[1] <= bottom + f64::from(self.camera_height(fluid, pos)) {
                        tracker.eyes_inside = true;
                    }
                    tracker.height = tracker.height.max(top - entity_y);
                    let height = tracker.height;
                    if !with_current || !(kind.is_water() || kind.is_lava()) {
                        continue;
                    }
                    let mut flow = self.flow(fluid, pos);
                    let current = if kind.is_water() { &mut contact.water } else { &mut contact.lava };
                    current.height = height.max(current.height);
                    if current.height < SHALLOW {
                        flow = flow.map(|axis| axis * current.height);
                    }
                    current.sum = [0, 1, 2].map(|axis| current.sum[axis] + flow[axis]);
                    current.count += 1;
                }
            }
        }
        contact
    }

    fn camera_height(&self, fluid: FluidState, pos: Pos) -> f32 {
        let above = Direction::Up.relative(pos);
        if fluid.is_source() && self.face_sturdy(self.block(above), above, Direction::Down, SupportType::Full) {
            return 1.0;
        }
        self.fluid_height(fluid, pos)
    }

    pub fn flow(&self, fluid: FluidState, pos: Pos) -> [f64; 3] {
        let kind = fluid.kind();
        let own = fluid.own_height();
        let (mut flow_x, mut flow_z) = (0.0_f64, 0.0_f64);
        for direction in HORIZONTAL {
            let side = direction.relative(pos);
            let neighbour = self.fluid(side);
            if !affects_flow(kind, neighbour) {
                continue;
            }
            let height = neighbour.own_height();
            let mut distance = 0.0_f32;
            if height == 0.0 {
                if !self.block(side).is_in_tag(BLOCKS_FLUID_FLOW) {
                    let below = self.fluid(Direction::Down.relative(side));
                    if affects_flow(kind, below) {
                        let below_height = below.own_height();
                        if below_height > 0.0 {
                            distance = own - (below_height - DROP_HEIGHT);
                        }
                    }
                }
            } else if height > 0.0 {
                distance = own - height;
            }
            if distance != 0.0 {
                let [step_x, _, step_z] = direction.offset();
                flow_x += f64::from(step_x) * f64::from(distance);
                flow_z += f64::from(step_z) * f64::from(distance);
            }
        }
        let mut flow = [flow_x, 0.0, flow_z];
        if fluid.is_falling() {
            for direction in HORIZONTAL {
                let side = direction.relative(pos);
                if self.is_solid_face(kind, side, direction) || self.is_solid_face(kind, Direction::Up.relative(side), direction) {
                    let [x, y, z] = normalize(flow);
                    flow = [x, y + FALLING_PULL, z];
                    break;
                }
            }
        }
        normalize(flow)
    }

    fn is_solid_face(&self, kind: FluidType, pos: Pos, direction: Direction) -> bool {
        let state = self.block(pos);
        if state.fluid_state().kind() == kind {
            return false;
        }
        if direction == Direction::Up {
            return true;
        }
        !ICE_BLOCKS.contains(&state.block().name()) && self.face_sturdy(state, pos, direction, SupportType::Full)
    }
}
