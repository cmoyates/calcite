use calcite_data::damage_type_ids::{FIREBALL, SPIT, THROWN, WIND_CHARGE};
use calcite_data::entity_type_id;
use calcite_physics::HitResult;
use calcite_random::RandomSource;

use super::flight::Hit;
use super::hatch::{Hatch, variant_of};
use super::pearl::draw_portal_particles;
use super::potion::{DEFAULT_COLOR, Splash, shatter_potion};
use super::{Landing, Throwable, state};
use crate::game::entities::Entity;
use crate::game::entities::data::SILENT;
use crate::physics::Aabb;

const BREAK_EVENT: u8 = 3;
const BLAZE: &str = "minecraft:blaze";
const BLAZE_SNOWBALL_DAMAGE: f32 = 3.0;
const ICE_BALL_DAMAGE_PER_SPEED: f32 = 1.3;
const ICE_BALL_BREAK: &str = "minecraft:entity.ice_ball.break";
const ICE_BALL_VOLUME: f32 = 0.5;
const ICE_BALL_PITCH: f32 = 0.4;
const ICE_BALL_PITCH_SPREAD: f32 = 0.4;
const ICE_BALL_PITCH_BASE: f32 = 0.8;
const HATCH_CHANCE: i32 = 8;
const BROOD_CHANCE: i32 = 32;
const BROOD: i32 = 4;
const SPLASH_EVENT: i32 = 2002;
const BOTTLE_BREAK_EVENT: i32 = 1053;
const BOTTLE_EXPERIENCE: i32 = 3;
const BOTTLE_EXPERIENCE_ROLL: i32 = 5;
const WIND_CHARGE_DAMAGE: f32 = 1.0;
const BURST_LIFT: f64 = 0.25;
const SMALL_FIREBALL_DAMAGE: f32 = 5.0;
const SMALL_FIREBALL_BURN_TICKS: i32 = 100;
const LARGE_FIREBALL_DAMAGE: f32 = 6.0;
const DRAGON_BREATH_EVENT: i32 = 2006;
const SILENT_BREATH: i32 = -1;
const LOUD_BREATH: i32 = 1;
const BREATH_REACH: [f64; 3] = [4.0, 2.0, 4.0];
const SPIT_DAMAGE: f32 = 1.0;

pub enum Impact<T> {
    Strike { target: T, damage_type: usize, amount: f32 },
    Scorch { target: T, amount: f32, burn_ticks: i32 },
    Kindle([i32; 3]),
    Fireblast,
    Wither(T),
    SkullBlast,
    Hatch(Hatch),
    Event(u8),
    LevelEvent { event: i32, pos: [i32; 3], data: i32 },
    Sound { sound: &'static str, volume: f32, pitch: f32, at: [f64; 3] },
    Experience { at: [f64; 3], toward: [f64; 3], amount: i32 },
    TeleportOwner([f64; 3]),
    Splash(Box<Splash>, Option<T>),
    Burst([f64; 3]),
    Breath([f64; 3], Aabb),
    Land,
    Discard,
}

fn snowball_damage(kind: usize) -> f32 {
    if entity_type_id(BLAZE) == Some(kind) { BLAZE_SNOWBALL_DAMAGE } else { 0.0 }
}

fn strike<T: Copy>(hit: &Hit<T>, amount: impl Fn(usize) -> f32, out: &mut Vec<Impact<T>>) {
    if let HitResult::Entity(hit) = hit {
        out.push(Impact::Strike { target: hit.entity.target, damage_type: THROWN.get(), amount: amount(hit.entity.kind) });
    }
}

fn hatch(entity: &mut Entity) -> Option<Hatch> {
    if entity.random.next_int_bounded(HATCH_CHANCE) != 0 {
        return None;
    }
    let count = if entity.random.next_int_bounded(BROOD_CHANCE) == 0 { BROOD } else { 1 };
    Some(Hatch {
        count,
        position: entity.body.position,
        y_rot: entity.body.rotation[0],
        variant: variant_of(state(entity)),
    })
}

fn shatter<T>(entity: &mut Entity, hit: &Hit<T>, out: &mut Vec<Impact<T>>) {
    let pos = entity.body.block_position();
    out.push(Impact::LevelEvent { event: SPLASH_EVENT, pos, data: DEFAULT_COLOR });
    if !entity.data.boolean(SILENT) {
        out.push(Impact::LevelEvent { event: BOTTLE_BREAK_EVENT, pos, data: 0 });
    }
    let amount = BOTTLE_EXPERIENCE + entity.random.next_int_bounded(BOTTLE_EXPERIENCE_ROLL) + entity.random.next_int_bounded(BOTTLE_EXPERIENCE_ROLL);
    let toward = match hit {
        HitResult::Block(block) => block.direction.offset().map(f64::from),
        _ => entity.body.delta.map(|axis| -axis),
    };
    out.push(Impact::Experience { at: hit.location(), toward, amount });
}

fn burst<T: Copy>(entity: &Entity, hit: &Hit<T>, out: &mut Vec<Impact<T>>) {
    let center = match hit {
        HitResult::Block(block) => {
            let normal = block.direction.offset().map(|axis| f64::from(axis) * BURST_LIFT);
            [0, 1, 2].map(|axis| block.location[axis] + normal[axis])
        }
        HitResult::Entity(struck) => {
            out.push(Impact::Strike { target: struck.entity.target, damage_type: WIND_CHARGE.get(), amount: WIND_CHARGE_DAMAGE });
            entity.body.position
        }
        HitResult::Miss(_) => entity.body.position,
    };
    out.push(Impact::Burst(center));
}

fn breathe<T>(entity: &Entity, out: &mut Vec<Impact<T>>) {
    let data = if entity.data.boolean(SILENT) { SILENT_BREATH } else { LOUD_BREATH };
    out.push(Impact::LevelEvent { event: DRAGON_BREATH_EVENT, pos: entity.body.block_position(), data });
    out.push(Impact::Breath(entity.body.position, entity.bounding_box().inflate(BREATH_REACH)));
}

pub fn impacts<T: Copy>(entity: &mut Entity, landing: &Landing<T>, (owner_struck, owner_alive): (bool, bool)) -> Vec<Impact<T>> {
    let hit = &landing.hit;
    let mut out = Vec::new();
    match state(entity).throwable {
        Throwable::Snowball => {
            strike(hit, snowball_damage, &mut out);
            out.push(Impact::Land);
            out.push(Impact::Event(BREAK_EVENT));
        }
        Throwable::IceBall => {
            // IceBall.getDamage: ceil(speed * 1.3), whole hearts like every ThrowableBallProjectile.
            let speed = entity.body.delta.iter().map(|axis| axis * axis).sum::<f64>().sqrt() as f32;
            let damage = (speed * ICE_BALL_DAMAGE_PER_SPEED).clamp(0.0, i32::MAX as f32).ceil();
            strike(hit, |_| damage, &mut out);
            out.push(Impact::Land);
            out.push(Impact::Event(BREAK_EVENT));
            if !entity.data.boolean(SILENT) {
                let pitch = ICE_BALL_PITCH / (entity.random.next_float() * ICE_BALL_PITCH_SPREAD + ICE_BALL_PITCH_BASE);
                out.push(Impact::Sound { sound: ICE_BALL_BREAK, volume: ICE_BALL_VOLUME, pitch, at: hit.location() });
            }
        }
        Throwable::Egg => {
            strike(hit, |_| 0.0, &mut out);
            out.push(Impact::Land);
            out.extend(hatch(entity).map(Impact::Hatch));
            out.push(Impact::Event(BREAK_EVENT));
        }
        Throwable::EnderPearl => {
            strike(hit, |_| 0.0, &mut out);
            out.push(Impact::Land);
            draw_portal_particles(entity);
            out.push(Impact::TeleportOwner(entity.old_position.unwrap_or(landing.from)));
        }
        Throwable::ExperienceBottle => {
            out.push(Impact::Land);
            shatter(entity, hit, &mut out);
        }
        Throwable::SplashPotion => {
            out.push(Impact::Land);
            shatter_potion(entity, hit, false, &mut out);
        }
        Throwable::LingeringPotion => {
            out.push(Impact::Land);
            shatter_potion(entity, hit, true, &mut out);
        }
        Throwable::WindCharge | Throwable::BreezeWindCharge => {
            burst(entity, hit, &mut out);
            if !matches!(hit, HitResult::Miss(_)) {
                out.push(Impact::Land);
            }
        }
        Throwable::SmallFireball => {
            match hit {
                HitResult::Entity(struck) => out.push(Impact::Scorch { target: struck.entity.target, amount: SMALL_FIREBALL_DAMAGE, burn_ticks: SMALL_FIREBALL_BURN_TICKS }),
                HitResult::Block(block) => out.push(Impact::Kindle(block.direction.relative(block.pos))),
                HitResult::Miss(_) => {}
            }
            out.push(Impact::Land);
        }
        Throwable::LargeFireball => {
            if let HitResult::Entity(struck) = hit {
                out.push(Impact::Strike { target: struck.entity.target, damage_type: FIREBALL.get(), amount: LARGE_FIREBALL_DAMAGE });
            }
            out.push(Impact::Land);
            out.push(Impact::Fireblast);
        }
        Throwable::DragonFireball => {
            out.push(Impact::Land);
            if owner_struck {
                return out;
            }
            breathe(entity, &mut out);
        }
        Throwable::LlamaSpit => {
            if let HitResult::Entity(struck) = hit {
                if owner_alive {
                    out.push(Impact::Strike { target: struck.entity.target, damage_type: SPIT.get(), amount: SPIT_DAMAGE });
                }
                out.push(Impact::Land);
                return out;
            }
            out.push(Impact::Land);
        }
        Throwable::WitherSkull => {
            if let HitResult::Entity(struck) = hit {
                out.push(Impact::Wither(struck.entity.target));
            }
            out.push(Impact::Land);
            out.push(Impact::SkullBlast);
        }
        Throwable::FireworkRocket | Throwable::ShulkerBullet => {}
    }
    out.push(Impact::Discard);
    out
}
