use calcite_items::ItemStack;
use calcite_random::RandomSource;

use super::Game;
use super::enchanted_conditions::tool_checks;
use super::entities::arrow::{ArrowKind, Pickup};
use super::entities::projectile::rocket::{new_rocket, shot_at_angle};
use super::entities::projectile::{dispense, dispensed_of, rocket_tuning, shoot, throw_of};
use super::entities::{Behavior, Entity, Member, create_entity, default_stack, mob};
use calcite_data::{BucketKind, FluidType, entity_type_id};
use super::play::body::Footstep;
use super::sounds::NEUTRAL;
use super::spawn_eggs::create_placed;
use crate::physics::Aabb;
use crate::world::fluids::Poured;
use crate::world::game_events::Context;
use crate::world::blocks::sound_event;
use crate::world::dispensing::{Cue, EntityDispense, Reach, Source, is_wither_skull};
use crate::world::interaction::block_center;

const WEAR: i32 = 1;
const PEACEFUL: u8 = 0;
const CENTER: f64 = 0.5;
const TRIDENT: &str = "minecraft:trident";
const ROCKET: &str = "minecraft:firework_rocket";

pub(super) struct Shot {
    reach: f64,
    lift: f64,
    power: f32,
    uncertainty: f32,
    event: i32,
    spread: Option<f64>,
}

/// A float provider of a dispense_behavior sound.
#[derive(Clone, Copy)]
pub(super) enum Sampled {
    Constant(f32),
    Uniform { min: f32, max: f32 },
    Trapezoid { min: f32, max: f32, plateau: f32 },
}

impl Sampled {
    pub fn sample(self, random: &mut impl RandomSource) -> f32 {
        match self {
            Sampled::Constant(value) => value,
            Sampled::Uniform { min, max } => min + random.next_float() * (max - min),
            Sampled::Trapezoid { min, max, plateau } => {
                let range = max - min;
                let plateau_start = (range - plateau) / 2.0;
                let plateau_end = range - plateau_start;
                min + random.next_float() * plateau_end + random.next_float() * plateau_start
            }
        }
    }
}

/// ShootProjectileDispenseBehavior.DispenseSound.
#[derive(Clone, Copy)]
pub(super) struct LaunchSound {
    pub sound: &'static str,
    pub volume: Sampled,
    pub pitch: Sampled,
}

const DEFAULT_LAUNCH: LaunchSound = LaunchSound { sound: "minecraft:block.dispenser.launch", volume: Sampled::Constant(1.0), pitch: Sampled::Constant(1.2) };

impl Shot {
    /// The `sound` of the item's shoot_projectile behavior (data/minecraft/dispense_behavior), keyed by the
    /// 26.3 dispense event projectiles.toml still names; `None` plays DEFAULT_LAUNCH.
    pub fn sound(&self) -> Option<LaunchSound> {
        match self.event {
            1004 => Some(LaunchSound { sound: "minecraft:entity.firework_rocket.shoot", volume: Sampled::Constant(1.0), pitch: Sampled::Constant(1.2) }),
            1018 => Some(LaunchSound {
                sound: "minecraft:entity.blaze.shoot",
                volume: Sampled::Constant(2.0),
                pitch: Sampled::Trapezoid { min: 0.8, max: 1.2, plateau: 0.0 },
            }),
            1051 => Some(LaunchSound {
                sound: "minecraft:entity.wind_charge.throw",
                volume: Sampled::Constant(0.5),
                pitch: Sampled::Uniform { min: 0.333_333_34, max: 0.5 },
            }),
            _ => None,
        }
    }
}

const SHEAR: &str = "minecraft:shear";
const CARVED_PUMPKIN: &str = "minecraft:carved_pumpkin";

pub(super) fn block_area([x, y, z]: [i32; 3]) -> Aabb {
    let [x, y, z] = [x, y, z].map(f64::from);
    Aabb::new([x, y, z], [x + 1.0, y + 1.0, z + 1.0])
}

impl Game {
    pub(super) fn dispense_to_entities(&mut self, level: usize, request: EntityDispense) {
        let area = block_area(request.source.target());
        let reached = match request.reach {
            Reach::Equip => self.equip_from_dispenser(level, &area, &request.stack),
            Reach::Shear => self.shear_from_dispenser(level, request.source.target(), &request.stack),
            Reach::Swallow => self.feed_from_dispenser(level, &area, &request.stack),
            Reach::Tnt => {
                self.dispense_tnt_block(level, &area, request);
                return;
            }
            Reach::Ignite => {
                if self.ignite_sulfur_cube(level, &area) {
                    self.shared.world.levels[level].finish_ignite(request.source, request.stack);
                    self.send_level_events(level);
                    return;
                }
                None
            }
            Reach::Place => {
                let obstacles = self.building_blockers(level, &area);
                let world = &mut self.shared.world.levels[level];
                if world.dispense_block(request.source, request.stack, &obstacles).is_err() {
                    return;
                }
                self.send_level_events(level);
                return;
            }
            Reach::Registered => {
                if is_wither_skull(&request.stack) {
                    let (kept, success) = self.dispense_wither_skull(level, &area, request.source, &request.stack);
                    self.shared.world.levels[level].finish_dispense(request.source, kept, success);
                } else if self.dispense_mob_bucket(level, request.source, &request.stack) {
                } else if let Some(hatched) = self.dispense_spawn_egg(level, request.source, &request.stack) {
                    match hatched {
                        Some(kept) => self.shared.world.levels[level].finish_dispense(request.source, kept, true),
                        None => return,
                    }
                } else if self.dispense_boat(level, request.source, &request.stack) || self.dispense_minecart(level, request.source, &request.stack) {
                } else if let Some(kept) = self.dispense_armor_stand(level, request.source, &request.stack) {
                    self.shared.world.levels[level].finish_dispense(request.source, kept, true);
                } else if let Some((kept, success)) = self.dispense_carved_pumpkin(level, request.source, &request.stack) {
                    self.shared.world.levels[level].finish_dispense(request.source, kept, success);
                } else if self.dispense_tool_on_mobs(level, &area, request.source, &request.stack) {
                } else if let Some((kept, cue)) = self.shoot_from_dispenser(level, request.source, &request.stack) {
                    self.shared.world.levels[level].finish_dispense_cued(request.source, kept, cue);
                }
                self.send_level_events(level);
                return;
            }
        };
        let world = &mut self.shared.world.levels[level];
        match reached {
            Some(kept) => world.finish_dispense(request.source, kept, true),
            None => world.dispense_unreached(request),
        }
        self.send_level_events(level);
    }

    fn dispense_carved_pumpkin(&mut self, level: usize, source: Source, stack: &ItemStack) -> Option<(ItemStack, bool)> {
        if !mob::held_is(stack, CARVED_PUMPKIN) {
            return None;
        }
        let target = source.target();
        if self.shared.world.levels[level].place_golem_head(target) {
            let mut kept = stack.clone();
            kept.count -= 1;
            return Some((kept, true));
        }
        if let Some(kept) = self.feed_from_dispenser(level, &block_area(target), stack) {
            return Some((kept, true));
        }
        Some(match self.equip_from_dispenser(level, &block_area(target), stack) {
            Some(kept) => (kept, true),
            None => (stack.clone(), false),
        })
    }

    fn dispense_wither_skull(&mut self, level: usize, area: &Aabb, source: Source, stack: &ItemStack) -> (ItemStack, bool) {
        let peaceful = self.shared.difficulty() == PEACEFUL;
        let placed = self.shared.world.levels[level].dispense_wither_skull(source, stack, peaceful);
        match placed.or_else(|| self.equip_from_dispenser(level, area, stack)) {
            Some(kept) => (kept, true),
            None => (stack.clone(), false),
        }
    }

    pub(in crate::game) fn building_blockers(&self, level: usize, area: &Aabb) -> Vec<Aabb> {
        let mut blockers = Vec::new();
        for member in self.entities[level].members_near(area) {
            match member {
                Member::Player(connection) => {
                    if let Some(player) = self.player(connection).filter(|player| player.blocks_building()) {
                        blockers.push(player.bounding_box(&self.shared));
                    }
                }
                Member::Entity(id) => {
                    if let Some(entity) = self.entities[level].get(id).filter(|entity| entity.blocks_building()) {
                        blockers.push(entity.bounding_box());
                    }
                }
            }
        }
        blockers
    }

    /// ShootProjectileDispenseBehavior: launch, then its sound (sampled from the level random) half a block out.
    fn shoot_from_dispenser(&mut self, level: usize, source: Source, stack: &ItemStack) -> Option<(ItemStack, Cue)> {
        let (entity, shot) = self.dispensed_projectile(stack)?;
        let step = source.facing.offset().map(f64::from);
        let lift = [0.0, shot.lift, 0.0];
        let position = std::array::from_fn(|axis| f64::from(source.pos[axis]) + CENTER + (shot.reach * step[axis] + lift[axis]));
        self.launch_projectile(level, entity, &shot, (position, step), stack);
        let mut kept = stack.clone();
        kept.count -= 1;
        let sound = shot.sound().unwrap_or(DEFAULT_LAUNCH);
        let random = &mut self.shared.world.levels[level].random;
        let volume = sound.volume.sample(random);
        let pitch = sound.pitch.sample(random);
        let mouth = std::array::from_fn(|axis| f64::from(source.pos[axis]) + CENTER + CENTER * step[axis]);
        Some((kept, Cue { event: sound_event(sound.sound), position: mouth, volume, pitch }))
    }

    pub(super) fn launch_projectile(&mut self, level: usize, mut entity: Entity, shot: &Shot, (position, step): ([f64; 3], [f64; 3]), stack: &ItemStack) {
        entity.body.position = position;
        super::entities::arrow::settle_loyalty(&mut entity, &self.shared.world.levels[level]);
        if let Some(spread) = shot.spread {
            let random = &mut self.shared.world.levels[level].random;
            for axis in step {
                random.triangle(axis, spread);
            }
        }
        shoot(&mut entity, step, shot.power, shot.uncertainty);
        self.launch_entity(level, entity, stack);
    }

    pub(super) fn dispensed_projectile(&mut self, stack: &ItemStack) -> Option<(Entity, Shot)> {
        let config = dispense();
        let mut shot = Shot { reach: config.reach, lift: config.lift, power: config.power, uncertainty: config.uncertainty, event: config.event, spread: None };
        let trident = entity_type_id(TRIDENT).filter(|_| default_stack(TRIDENT).is_some_and(|trident| trident.item == stack.item));
        if let Some(kind) = ArrowKind::of_item(stack.item).map(ArrowKind::entity).or(trident) {
            let mut entity = create_entity(kind, self.shared.next_entity_id())?;
            if let Behavior::Arrow(state) = &mut entity.behavior {
                let single = stack.copy_with_count(1);
                state.set_item(&mut entity.data, &single);
                state.pick_up_components(&single);
                state.pickup = Pickup::Allowed;
                if trident.is_some() {
                    state.hold_trident(&mut entity.data, &single);
                    state.weapon = Some(single);
                }
            }
            return Some((entity, shot));
        }
        if default_stack(ROCKET).is_some_and(|rocket| rocket.item == stack.item) {
            return self.dispensed_rocket(stack, shot);
        }
        if let Some(dispensed) = dispensed_of(stack.item) {
            let mut entity = create_entity(dispensed.entity, self.shared.next_entity_id())?;
            if let Behavior::Projectile(projectile) = &mut entity.behavior {
                projectile.set_item(&mut entity.data, stack);
            }
            shot.reach = dispensed.reach;
            shot.lift = dispensed.lift;
            shot.power = dispensed.power;
            shot.uncertainty = dispensed.uncertainty;
            shot.event = dispensed.event;
            shot.spread = Some(dispensed.spread);
            return Some((entity, shot));
        }
        let throw = throw_of(stack.item)?;
        let mut entity = create_entity(throw.entity, self.shared.next_entity_id())?;
        if let Behavior::Projectile(projectile) = &mut entity.behavior {
            projectile.set_item(&mut entity.data, stack);
        }
        shot.reach = throw.dispense_reach.unwrap_or(shot.reach);
        shot.lift = throw.dispense_lift.unwrap_or(shot.lift);
        shot.power = throw.dispense_power.unwrap_or(shot.power);
        shot.uncertainty = throw.dispense_uncertainty.unwrap_or(shot.uncertainty);
        shot.event = throw.dispense_event.unwrap_or(shot.event);
        shot.spread = throw.dispense_spread;
        Some((entity, shot))
    }

    fn dispensed_rocket(&mut self, stack: &ItemStack, mut shot: Shot) -> Option<(Entity, Shot)> {
        let mut entity = new_rocket(self.shared.next_entity_id(), [0.0; 3], &stack.copy_with_count(1), None)?;
        shot_at_angle(&mut entity);
        let tuning = rocket_tuning();
        shot.reach = tuning.dispense_reach;
        shot.lift = 0.0;
        shot.power = tuning.dispense_power;
        shot.uncertainty = tuning.dispense_uncertainty;
        shot.event = tuning.dispense_event;
        Some((entity, shot))
    }

    fn equip_from_dispenser(&mut self, level: usize, area: &Aabb, stack: &ItemStack) -> Option<ItemStack> {
        let mut kept = stack.clone();
        let equip = kept.split(1);
        for member in self.entities[level].members_near(area) {
            match member {
                Member::Player(connection) => {
                    let reached = self
                        .player(connection)
                        .is_some_and(|player| player.bounding_box(&self.shared).intersects(area) && player.can_equip_with_dispenser(stack));
                    if !reached {
                        continue;
                    }
                    let sound = self.player_mut(connection)?.equip_with_dispenser(equip);
                    if let Some(sound) = sound {
                        self.send_sound(&sound, None);
                    }
                    return Some(kept);
                }
                Member::Entity(id) => {
                    let reached = self.entities[level]
                        .get(id)
                        .is_some_and(|entity| entity.bounding_box().intersects(area) && mob::can_equip_with_dispenser(entity, stack));
                    if !reached {
                        continue;
                    }
                    self.affect_mob(level, id, |entity, _, effects| mob::equip_with_dispenser(entity, equip, effects));
                    return Some(kept);
                }
            }
        }
        None
    }

    fn sulfur_cubes_in(&self, level: usize, area: &Aabb) -> Vec<i32> {
        self.entities[level]
            .members_near(area)
            .into_iter()
            .filter_map(|member| match member {
                Member::Entity(id) => Some(id),
                Member::Player(_) => None,
            })
            .filter(|id| self.entities[level].get(*id).is_some_and(|entity| entity.bounding_box().intersects(area) && mob::is_sulfur_cube(entity)))
            .collect()
    }

    fn feed_from_dispenser(&mut self, level: usize, area: &Aabb, stack: &ItemStack) -> Option<ItemStack> {
        for id in self.sulfur_cubes_in(level, area) {
            if self.affect_mob(level, id, |entity, _, effects| mob::sulfur_equip(entity, stack, effects)) == Some(true) {
                let mut kept = stack.clone();
                kept.count -= 1;
                return Some(kept);
            }
        }
        None
    }

    /// The tnt list: equip_sulfur_cube, then spawn_tnt (which fails while tnt doesn't explode).
    fn dispense_tnt_block(&mut self, level: usize, area: &Aabb, request: EntityDispense) {
        let tnt_explodes = self.shared.world.rules.boolean(calcite_data::game_rule_ids::TNT_EXPLODES);
        match self.feed_from_dispenser(level, area, &request.stack) {
            Some(kept) => self.shared.world.levels[level].finish_dispense(request.source, kept, true),
            None => self.shared.world.levels[level].finish_tnt(request.source, request.stack, tnt_explodes),
        }
        self.send_level_events(level);
    }

    /// IgniteDispenseBehavior.tryIgniteExplosiveEntities: the first sulfur cube that can explode primes.
    fn ignite_sulfur_cube(&mut self, level: usize, area: &Aabb) -> bool {
        let tnt_explodes = self.shared.world.rules.boolean(calcite_data::game_rule_ids::TNT_EXPLODES);
        let Some(id) = self.sulfur_cubes_in(level, area).into_iter().find(|id| self.entities[level].get(*id).is_some_and(mob::sulfur_can_explode)) else {
            return false;
        };
        self.affect_mob(level, id, |entity, _, effects| mob::prime_sulfur(entity, false, tnt_explodes, effects)) == Some(true)
    }

    fn dispense_mob_bucket(&mut self, level: usize, source: Source, stack: &ItemStack) -> bool {
        let Some(BucketKind::Mob { entity: kind, empty_sound }) = calcite_data::bucket(stack.item).map(|bucket| bucket.kind) else {
            return false;
        };
        let fluid = calcite_data::bucket(stack.item).map_or(FluidType::EMPTY, |bucket| bucket.fluid);
        let target = source.target();
        let Some(poured) = self.shared.world.levels[level].pour_mob_bucket(source, fluid) else {
            self.shared.world.levels[level].dispense_boat_fallback(source, stack.clone());
            return true;
        };
        if poured == Poured::Placed {
            self.send_level_events(level);
            let step = Footstep { sound: empty_sound, volume: 1.0, pitch: 1.0, position: block_center(target) };
            self.play_footstep(level, &step, NEUTRAL, None);
        }
        let id = self.shared.next_entity_id();
        if let Some(mut entity) = create_placed(stack, kind as usize, (target, true, false), (&mut self.shared.world, level, id), mob::SpawnReason::Bucket) {
            mob::load_bucket_data(&mut entity, stack);
            self.place_hatched_at(level, (entity, None), (block_center(target), Context::of(None, None)));
        }
        self.shared.world.levels[level].finish_mob_bucket(source, stack.clone());
        true
    }

    fn shearable_member(&self, level: usize, member: Member, area: &Aabb) -> Option<i32> {
        match member {
            Member::Entity(id) => self.entities[level].get(id).filter(|entity| entity.bounding_box().intersects(area)).map(|entity| entity.id),
            Member::Player(connection) => self
                .player(connection)
                .filter(|player| !player.is_spectator() && player.bounding_box(&self.shared).intersects(area))
                .map(|player| player.entity_id()),
        }
    }

    fn shear_from_dispenser(&mut self, level: usize, target: [i32; 3], stack: &ItemStack) -> Option<ItemStack> {
        let area = &block_area(target);
        for member in self.entities[level].members_near(area) {
            let Some(id) = self.shearable_member(level, member, area) else {
                continue;
            };
            if self.shear_off_leashes(level, id, None) {
                let mut kept = stack.clone();
                let tool = kept.clone();
                kept.hurt_and_break_unowned(WEAR, &mut tool_checks(&self.shared.world.levels[level], &tool));
                return Some(kept);
            }
            let Some(entity) = self.entities[level].get_mut(id) else {
                continue;
            };
            if !matches!(entity.behavior, Behavior::Mob(_)) {
                continue;
            }
            let Some(effects) = mob::sheared_by_dispenser(entity, stack) else {
                continue;
            };
            let position = entity.body.position;
            self.apply_entity_effects(level, id, position, effects);
            self.shared.world.levels[level].block_game_event(SHEAR, target, Context::default());
            let mut kept = stack.clone();
            let tool = kept.clone();
            kept.hurt_and_break_unowned(WEAR, &mut tool_checks(&self.shared.world.levels[level], &tool));
            return Some(kept);
        }
        None
    }
}
