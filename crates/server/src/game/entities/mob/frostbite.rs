use calcite_ai::{Controlled, HurtByTargetGoal, MeleeAttackGoal, MobView, NearestAttackableTargetGoal, Prey, RandomStrollGoal, RangedZombieRangedAttackGoal, RangedZombieView};
use calcite_items::EquipmentSlot;
use calcite_pathfinding::PathType;
use calcite_random::RandomSource;

use super::interact::stack_of;
use super::undead::baby_on_land;
use super::view::MobCtx;
use super::voice::sound_id;
use super::{MobState, held_is};
use crate::game::entities::data::SILENT;
use crate::game::entities::projectile::throw_of;
use crate::game::entities::tick::Effect;
use crate::game::play::body::Footstep;

pub const ICE_BALL: &str = "minecraft:ice_ball";
const THROW_SOUND: &str = "minecraft:entity.frostbite.throw";
const SPEED: f64 = 1.0;
const MELEE_ATTACK_TICKS: i32 = 30;
const MAX_RANGED_ATTACK_DISTANCE: f32 = 16.0;
const PLAYER_TARGETS_MUST_SEE: bool = true;
const VILLAGERS: &[&str] = &["minecraft:villager", "minecraft:wandering_trader"];
const IRON_GOLEMS: &[&str] = &["minecraft:iron_golem"];
const TURTLES: &[&str] = &["minecraft:turtle"];
const NOT_ALERTED: &[&str] = &["minecraft:zombified_piglin"];
const TURTLE_INTERVAL: i32 = 10;
const TICKS_PER_SECOND: f32 = 20.0;
const EASY: u8 = 1;
const HARD: u8 = 3;
/// ThrowableItemProjectile: thrown from the owner's eyes less 0.1F.
const THROW_DROP: f32 = 0.1;
const TARGET_HEIGHT_SHARE: f64 = 0.333_333_333_333_333_3;
/// Projectile.getTrajectoryCorrectionFactor: ThrowableProjectile gravity 0.03, times 4.
const ICE_BALL_GRAVITY: f64 = 0.03;
const LIFT_PER_DISTANCE: f64 = ICE_BALL_GRAVITY * 4.0;
const THROW_POWER: f32 = 1.6;
const BASE_UNCERTAINTY: i32 = 14;
const UNCERTAINTY_PER_DIFFICULTY: i32 = 4;
const THROW_PITCH: f32 = 0.4;
const THROW_PITCH_SPREAD: f32 = 0.4;
const THROW_PITCH_BASE: f32 = 0.8;
const HOSTILE: i32 = super::monster::HOSTILE;
const ICE_BALL_CHANCE: f64 = 0.75;

/// Frostbite.addBehaviourGoals (26.4); Zombie.registerGoals adds the shared ones first.
pub fn add_behaviour_goals(mob: &mut MobState) {
    mob.navigation.malus.set(PathType::PowderSnow, 0.0);
    mob.navigation.malus.set(PathType::OnTopOfPowderSnow, 0.0);
    let goals = &mut mob.selectors.goals;
    goals.add_goal(1, Box::new(RangedZombieRangedAttackGoal::new(SPEED, (0, 0), MAX_RANGED_ATTACK_DISTANCE, false)));
    goals.add_goal(2, Box::new(MeleeAttackGoal::ranged_zombie(SPEED, false, MELEE_ATTACK_TICKS)));
    goals.add_goal(3, Box::new(RandomStrollGoal::new(SPEED)));
    let targets = &mut mob.selectors.targets;
    targets.add_goal(1, Box::new(HurtByTargetGoal::alerting_others(NOT_ALERTED)));
    targets.add_goal(2, Box::new(NearestAttackableTargetGoal::new(Prey::Players, PLAYER_TARGETS_MUST_SEE)));
    targets.add_goal(3, Box::new(NearestAttackableTargetGoal::new(Prey::Kinds(VILLAGERS), false)));
    targets.add_goal(3, Box::new(NearestAttackableTargetGoal::new(Prey::Kinds(IRON_GOLEMS), true)));
    targets.add_goal(5, Box::new(NearestAttackableTargetGoal::with(Prey::Kinds(TURTLES), TURTLE_INTERVAL, true, Some(baby_on_land))));
}

/// Frostbite.populateDefaultEquipmentSlots: no armor, an ice ball a quarter of the time.
pub fn populate_equipment(mob: &mut MobState, random: &mut impl RandomSource) {
    if f64::from(random.next_float()) > ICE_BALL_CHANCE {
        mob.equipment.set(EquipmentSlot::MainHand, Some(stack_of(ICE_BALL)));
    }
}

fn seconds_by_difficulty(difficulty: u8, (easy, normal, hard): (f32, f32, f32)) -> i32 {
    let seconds = match difficulty {
        EASY => easy,
        HARD => hard,
        _ => normal,
    };
    (TICKS_PER_SECOND * seconds) as i32
}

/// RangedZombie.performRangedAttack + Frostbite's swing: an ice ball lobbed at the target.
pub fn throw_ice_ball(ctx: &mut MobCtx<'_>, target: i32) {
    let Some(glimpse) = ctx.glimpse(target) else {
        return;
    };
    let held = ctx.equipment.get(EquipmentSlot::MainHand).filter(|stack| held_is(stack, ICE_BALL)).cloned();
    let stack = held.unwrap_or_else(|| stack_of(ICE_BALL));
    let entity = throw_of(stack.item).expect("ice balls are thrown").entity;
    let [x, _, z] = ctx.me.body.position;
    let position = [x, ctx.me.eye_y() - f64::from(THROW_DROP), z];
    let xd = glimpse.position[0] - x;
    let yd = glimpse.position[1] + f64::from(glimpse.size[1]) * TARGET_HEIGHT_SHARE - position[1];
    let zd = glimpse.position[2] - z;
    let distance = (xd * xd + zd * zd).sqrt();
    let uncertainty = (BASE_UNCERTAINTY - i32::from(ctx.me.world.difficulty) * UNCERTAINTY_PER_DIFFICULTY) as f32;
    let direction = [xd, yd + distance * LIFT_PER_DISTANCE, zd];
    ctx.effects.push(Effect::Lob(Box::new(super::Lob { entity, stack: Some(stack), position, direction, power: THROW_POWER, uncertainty })));
    let pitch = THROW_PITCH / (ctx.random.next_float() * THROW_PITCH_SPREAD + THROW_PITCH_BASE);
    if !ctx.data.boolean(SILENT) {
        let step = Footstep { sound: sound_id(THROW_SOUND), volume: 1.0, pitch, position: ctx.me.body.position };
        ctx.effects.push(Effect::Sound(step, HOSTILE));
    }
    ctx.swing_main_hand();
}

impl RangedZombieView for MobCtx<'_> {
    fn holds_ranged_weapon(&self) -> bool {
        self.equipment.get(EquipmentSlot::MainHand).is_some_and(|stack| held_is(stack, ICE_BALL))
    }

    fn max_ranged_attack_distance(&self) -> f32 {
        MAX_RANGED_ATTACK_DISTANCE
    }

    fn ranged_attack_intervals(&self) -> (i32, i32) {
        let difficulty = self.me.world.difficulty;
        (seconds_by_difficulty(difficulty, (3.0, 1.0, 0.75)), seconds_by_difficulty(difficulty, (3.0, 2.0, 1.5)))
    }

    fn target_unreachable(&mut self, target: i32) -> bool {
        let Some(glimpse) = self.glimpse(target) else {
            return false;
        };
        let block = glimpse.position.map(|axis| axis.floor() as i32);
        if let Some(path) = self.navigation.path.path() {
            return path.target() == block && !path.can_reach();
        }
        let created = self.navigate(|path, view, cache, walker| path.create_path_to_entity(view, Some(cache), walker, block, 0));
        created.is_some_and(|path| path.target() == block && !path.can_reach())
    }
}
