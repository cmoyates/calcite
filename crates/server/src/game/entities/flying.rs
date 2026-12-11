use calcite_data::damage_type_ids::{FIREBALL, SPIT, THROWN, UNATTRIBUTED_FIREBALL, WIND_CHARGE};
use calcite_data::game_rule_ids::MOB_GRIEFING;
use calcite_physics::HitResult;
use calcite_protocol::play;

use super::entity::{Behavior, Entity};
use super::members::Member;
use crate::game::Game;
use super::data::SILENT;
use crate::game::explosion::{Explosion, Interaction, Source, Wind};
use crate::world::explosion::Calculator;
use crate::game::play::DamageSource;
use super::projectile::{self, Airspace, Hatch, Impact};
use super::tick::Effect;
use super::projectile_land;
use super::Entities;
use crate::physics::Aabb;
use crate::world::World;

pub(crate) use super::level_airspace::alive;
pub use super::level_airspace::{LevelAirspace, PlayerMark, arrow_airspace, arrow_flight_airspace, hook_airspace};

const SKULL_BLAST_RADIUS: f32 = 1.0;

pub struct Strike {
    pub target: Member,
    pub damage_type: usize,
    pub amount: f32,
    pub owner: Option<u128>,
    pub motion: [f64; 2],
    pub burn_ticks: Option<i32>,
}

pub struct SkullBite {
    pub target: Member,
    pub owner: Option<u128>,
    pub motion: [f64; 2],
}

pub struct Breath {
    pub at: [f64; 3],
    pub reach: Aabb,
    pub owner: Option<u128>,
}

pub struct Flight {
    pub effects: Vec<Effect>,
    pub landing: Option<(projectile::Landing<Member>, bool)>,
}

pub fn portals_after_move(entity: &Entity) -> bool {
    matches!(&entity.behavior, Behavior::Projectile(state) if state.rocket.is_none() && state.bullet.is_none() && state.throwable != projectile::Throwable::LlamaSpit)
}

pub fn fly(entity: &mut Entity, store: &Entities, (world, level): (&World, usize), players: &[PlayerMark]) -> Flight {
    let airspace = arrow_flight_airspace((world, level), store, players);
    let Behavior::Projectile(state) = &entity.behavior else {
        unreachable!("only projectiles fly");
    };
    let owner = state.owner;
    let rocket = state.rocket.is_some();
    let bullet = state.bullet.is_some();
    let spit = state.throwable == projectile::Throwable::LlamaSpit;
    let party = owner.and_then(|owner| airspace.party(owner));
    if bullet {
        return Flight { effects: super::bullets::tick(entity, &airspace, (owner, party.as_ref()), store, players), landing: None };
    }
    let mut effects = Vec::new();
    if rocket {
        let attached = projectile::rocket::attached(entity);
        let carrier = attached.and_then(|id| players.iter().find(|mark| mark.entity_id == id)).map(|mark| &mark.carrier);
        projectile::rocket::tick(entity, &airspace, (party.as_ref(), carrier), (world, level), &mut effects);
        return Flight { effects, landing: None };
    }
    let (landing, discard) = if spit {
        let spat = projectile::tick_spit(entity, &airspace, party.as_ref(), &mut effects);
        (spat.landing, spat.discard)
    } else {
        (projectile::tick(entity, &airspace, party.as_ref(), &mut effects), false)
    };
    if landing.is_none() && discard {
        effects.push(Effect::Discard);
    }
    Flight { effects, landing: landing.map(|landing| (landing, discard)) }
}

pub fn land(entity: &mut Entity, store: &Entities, (world, level): (&World, usize), players: &[PlayerMark], (landing, discard): (projectile::Landing<Member>, bool)) -> Vec<Effect> {
    let airspace = arrow_flight_airspace((world, level), store, players);
    let owner = match &entity.behavior {
        Behavior::Projectile(state) => state.owner,
        _ => unreachable!("only projectiles land"),
    };
    let mut effects = Vec::new();
    if let HitResult::Entity(struck) = &landing.hit
        && let Some(deflection) = projectile::deflected(entity, &struck.entity)
    {
        effects.extend(deflection);
        return effects;
    }
    effects.extend(airspace.redirect(&landing.hit, owner));
    if let HitResult::Block(block) = &landing.hit {
        effects.push(projectile::block_impact(entity, block));
    }
    let [dx, _, dz] = entity.body.delta;
    let mut landed = projectile_land(entity, &landing.hit, &world.levels[level]);
    let owner_struck = matches!(&landing.hit, HitResult::Entity(struck) if owner.is_some() && airspace.uuid_of(struck.entity.target) == owner);
    let owner_living = owner.is_some_and(|owner| airspace.living(owner));
    let kindles = !owner.is_some_and(|owner| airspace.mob(owner)) || world.rules.boolean(MOB_GRIEFING);
    for impact in projectile::impacts(entity, &landing, (owner_struck, owner_living)) {
        effects.push(match impact {
            Impact::Strike { target, damage_type, amount } => Effect::Strike(Box::new(Strike {
                target,
                damage_type,
                amount,
                owner,
                motion: [dx, dz],
                burn_ticks: None,
            })),
            Impact::Scorch { target, amount, burn_ticks } => Effect::Strike(Box::new(Strike {
                target,
                damage_type: FIREBALL.get(),
                amount,
                owner,
                motion: [dx, dz],
                burn_ticks: Some(burn_ticks),
            })),
            Impact::Kindle(pos) if kindles && world.levels[level].block(pos).is_air() => Effect::Ignite(pos),
            Impact::Kindle(_) => continue,
            Impact::Fireblast => Effect::Explode(Box::new(fireblast(entity, owner, world.rules.boolean(MOB_GRIEFING)))),
            Impact::Wither(target) => Effect::SkullBite(Box::new(SkullBite { target, owner, motion: [dx, dz] })),
            Impact::SkullBlast => Effect::Explode(Box::new(skull_blast(entity, owner))),
            Impact::Hatch(hatch) => Effect::Hatch(Box::new(hatch)),
            Impact::Event(event) => Effect::ToTrackers(play::entity_event(entity.id, event)),
            Impact::LevelEvent { event, pos, data } => Effect::LevelEvent(event, pos, data),
            Impact::Sound { sound, volume, at } => Effect::BallHitSound(crate::game::sounds::sound_id(sound), volume, at),
            Impact::Experience { at, toward, amount } => Effect::Experience((at, toward), amount),
            Impact::TeleportOwner(to) => Effect::TeleportOwner(to),
            Impact::Splash(splash, struck) => Effect::Splash(splash, struck),
            Impact::Burst(center) => Effect::Explode(Box::new(wind_burst(entity, center, owner))),
            Impact::Breath(at, reach) => Effect::Breath(Box::new(Breath { at, reach, owner })),
            Impact::Land => landed.take().expect("a projectile lands once"),
            Impact::Discard => Effect::Discard,
        });
    }
    if discard && !effects.iter().any(|effect| matches!(effect, Effect::Discard)) {
        effects.push(Effect::Discard);
    }
    effects
}

fn fireblast(entity: &Entity, owner: Option<u128>, griefing: bool) -> Explosion {
    let power = match &entity.behavior {
        Behavior::Projectile(projectile) => f32::from(projectile.explosion_power),
        _ => 0.0,
    };
    Explosion {
        center: entity.body.position,
        radius: power,
        fire: griefing,
        interaction: Interaction::Mob,
        calculator: Calculator::Default,
        source: Some(Source::of(entity)),
        owner,
        silent: entity.data.boolean(SILENT),
        damage: None,
        wind: None,
        shaped: None,
    }
}

fn skull_blast(entity: &Entity, owner: Option<u128>) -> Explosion {
    let dangerous = projectile::dangerous(&entity.data);
    Explosion {
        center: entity.body.position,
        radius: SKULL_BLAST_RADIUS,
        fire: false,
        interaction: Interaction::Mob,
        calculator: if dangerous { Calculator::DangerousSkull } else { Calculator::Default },
        source: Some(Source::of(entity)),
        owner,
        silent: entity.data.boolean(SILENT),
        damage: None,
        wind: None,
        shaped: None,
    }
}

fn wind_burst(entity: &Entity, center: [f64; 3], owner: Option<u128>) -> Explosion {
    let burst = projectile::burst(entity.kind);
    Explosion {
        center,
        radius: burst.radius,
        fire: false,
        interaction: Interaction::Trigger,
        calculator: Calculator::WindCharge,
        source: Some(Source::of(entity)),
        owner,
        silent: entity.data.boolean(SILENT),
        damage: None,
        wind: Some(Wind { knockback: burst.knockback, sound: burst.sound }),
        shaped: None,
    }
}

impl Game {
    pub(in crate::game) fn strike_source(&self, level: usize, projectile: i32, strike: &Strike) -> Option<DamageSource> {
        let thrown = self.entities[level].get(projectile)?;
        let weapon = projectile::weapon_item(thrown);
        let direct = Source::of(thrown);
        let causing = strike.owner.and_then(|owner| self.culprit_in_any_level(level, owner));
        let mut direct = self.source_culprit(&direct);
        direct.weapon = weapon;
        let unattributed = strike.damage_type == FIREBALL.get() && causing.is_none();
        let mut source = DamageSource::of(if unattributed { UNATTRIBUTED_FIREBALL.get() } else { strike.damage_type });
        source.causing = if unattributed { Some(direct.clone()) } else { causing };
        source.direct = Some(direct);
        source.projectile_motion = Some(strike.motion);
        Some(source)
    }

    pub(in crate::game) fn strike(&mut self, level: usize, projectile: i32, strike: &Strike) {
        let Some(source) = self.strike_source(level, projectile, strike) else {
            return;
        };
        if strike.damage_type == WIND_CHARGE.get() {
            self.remember_shot(level, strike.owner, strike.target);
        }
        let hurt = match strike.burn_ticks {
            None => self.hurt_member(level, strike.target, &source, strike.amount),
            Some(burn_ticks) => {
                let before = self.member_fire(level, strike.target);
                self.ignite_member(level, strike.target, burn_ticks);
                let hurt = self.hurt_member(level, strike.target, &source, strike.amount);
                if !hurt {
                    self.set_member_fire(level, strike.target, before);
                }
                hurt
            }
        };
        if self.strike_runs_post_attack(level, strike, hurt) {
            self.post_attack_effects(level, strike.target, &source);
        } else if strike.damage_type == THROWN.get() && hurt && strike.amount > 0.0 && self.is_living(level, strike.target) {
            // ThrowableBallProjectile.onHitEntity (26.4): a damaging snowball or ice ball runs post-attack effects with its item.
            let weapon = source.direct.as_ref().and_then(|direct| direct.weapon.clone());
            self.post_attack_with_item(level, strike.target, &source, weapon.as_ref().map(crate::game::enchanted_hits::Weapon::Held), false);
        }
    }

    fn strike_runs_post_attack(&self, level: usize, strike: &Strike, hurt: bool) -> bool {
        let kind = strike.damage_type;
        if kind == FIREBALL.get() && strike.burn_ticks.is_none() {
            return true;
        }
        if kind == WIND_CHARGE.get() {
            return hurt && self.is_living(level, strike.target);
        }
        hurt && (kind == SPIT.get() || kind == FIREBALL.get())
    }

    pub(in crate::game) fn hatch(&mut self, level: usize, hatch: &Hatch) {
        let shared = &self.shared;
        let chicks = projectile::hatchlings(&shared.world.levels[level], hatch, || shared.next_entity_id());
        for chick in chicks {
            self.spawn_entity(level, chick);
        }
    }
}
