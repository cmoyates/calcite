use calcite_data::{mob_effects, tags};
use calcite_nbt::Tag;

use super::super::play::{EffectInstance, INFINITE, effect_id};
use super::super::text::Text;
use super::super::Game;
use super::arguments::{ResourceOrTag, boolean, entity, integer, resource_or_tag};
use super::message::{CommandError, failure, failure_owned};
use super::{Ctx, Executor, Target};
use crate::game::entities::{Effect, Entity, mob};

const TARGETS: &str = "targets";
const EFFECT: &str = "effect";
const SECONDS: &str = "seconds";
const AMPLIFIER: &str = "amplifier";
const HIDE_PARTICLES: &str = "hideParticles";
const MOB_EFFECTS: &str = "minecraft:mob_effect";
const TICKS_PER_SECOND: i32 = 20;
const DEFAULT_TICKS: i32 = 600;
const DEFAULT_INSTANT_TICKS: i32 = 1;

pub const EXECUTORS: &[(&str, Executor)] = &[
    ("effect clear", clear_own),
    ("effect clear targets", clear_all),
    ("effect clear targets effect", clear_some),
    ("effect give targets effect", give_default),
    ("effect give targets effect seconds", give_timed),
    ("effect give targets effect seconds amplifier", give_timed),
    ("effect give targets effect seconds amplifier hideParticles", give_timed),
    ("effect give targets effect infinite", give_infinite),
    ("effect give targets effect infinite amplifier", give_infinite),
    ("effect give targets effect infinite amplifier hideParticles", give_infinite),
];

/// 26.4 takes an effect or an effect tag; a tag's effects in its order.
fn chosen_effects(context: &Ctx) -> Result<Vec<usize>, CommandError> {
    let effects = match resource_or_tag(context, EFFECT) {
        ResourceOrTag::Resource(key) => vec![effect_id(key).unwrap_or_else(|| panic!("{key} is a vanilla mob effect"))],
        ResourceOrTag::Tag(tag) => tags().get(MOB_EFFECTS, tag).unwrap_or_default().iter().map(|&id| id as usize).collect(),
    };
    if effects.is_empty() {
        return Err(failure("commands.effect.no_effects", Vec::new()));
    }
    Ok(effects)
}

fn give_default(game: &mut Game, context: &Ctx) -> Result<i32, CommandError> {
    give(game, context, None)
}

fn give_timed(game: &mut Game, context: &Ctx) -> Result<i32, CommandError> {
    give(game, context, Some(integer(context, SECONDS)))
}

fn give_infinite(game: &mut Game, context: &Ctx) -> Result<i32, CommandError> {
    give(game, context, Some(INFINITE))
}

/// EffectCommands.computeDurationInTicks.
fn duration(seconds: Option<i32>, instantaneous: bool) -> i32 {
    match seconds {
        Some(seconds) if instantaneous || seconds == INFINITE => seconds,
        Some(seconds) => seconds * TICKS_PER_SECOND,
        None if instantaneous => DEFAULT_INSTANT_TICKS,
        None => DEFAULT_TICKS,
    }
}

fn give(game: &mut Game, context: &Ctx, seconds: Option<i32>) -> Result<i32, CommandError> {
    let effects = chosen_effects(context)?;
    let amplifier = context.argument(AMPLIFIER).map_or(0, |_| integer(context, AMPLIFIER));
    let particles = context.argument(HIDE_PARTICLES).is_none_or(|_| !boolean(context, HIDE_PARTICLES));
    let targets = game.get_entities(entity(context, TARGETS), &context.source)?;
    let instances: Vec<EffectInstance> = effects
        .iter()
        .map(|&effect| EffectInstance::new(effect, duration(seconds, mob_effects()[effect].instantaneous), amplifier, false, particles))
        .collect();
    let source = context.source.entity.and_then(|source| game.loot_facts(source));
    let tracked = track(
        game,
        &targets,
        |player, arena| instances.iter().filter(|instance| player.add_effect_from((*instance).clone(), source.as_ref(), arena)).count() as i32,
        |mob, changes| instances.iter().filter(|instance| mob::add_effect(mob, (*instance).clone(), changes)).count() as i32,
    );
    let effect_count = Tag::Int(effects.len() as i32);
    if tracked.iter().all(|(_, value)| *value == 0) {
        return Err(match tracked.as_slice() {
            [(only, _)] => failure_owned("commands.effect.give.failed.single".to_owned(), vec![effect_count, game.display_name_of(*only)]),
            _ => failure_owned("commands.effect.give.failed.multiple".to_owned(), vec![effect_count, Tag::Int(tracked.len() as i32)]),
        });
    }
    Ok(game.send_tracked_values(
        &context.source,
        &tracked,
        |target, total| Text::translatable("commands.effect.give.success.single", vec![Tag::Int(total), target]).into_tag(),
        |count, total| Text::translatable("commands.effect.give.success.multiple", vec![Tag::Int(total), Tag::Int(count)]).into_tag(),
    ))
}

fn clear_own(game: &mut Game, context: &Ctx) -> Result<i32, CommandError> {
    let target = game.entity_or_error(&context.source)?;
    clear_everything(game, context, &[target])
}

fn clear_all(game: &mut Game, context: &Ctx) -> Result<i32, CommandError> {
    let targets = game.get_entities(entity(context, TARGETS), &context.source)?;
    clear_everything(game, context, &targets)
}

fn clear_everything(game: &mut Game, context: &Ctx, targets: &[Target]) -> Result<i32, CommandError> {
    let tracked = track(
        game,
        targets,
        |player, arena| i32::from(player.remove_all_effects(arena)),
        |mob, changes| i32::from(mob::remove_all_effects(mob, changes)),
    );
    if tracked.iter().all(|(_, value)| *value == 0) {
        return Err(failure("commands.effect.clear.everything.failed", Vec::new()));
    }
    Ok(game.send_tracked_values(
        &context.source,
        &tracked,
        |target, _| Text::translatable("commands.effect.clear.everything.success.single", vec![target]).into_tag(),
        |count, _| Text::translatable("commands.effect.clear.everything.success.multiple", vec![Tag::Int(count)]).into_tag(),
    ))
}

fn clear_some(game: &mut Game, context: &Ctx) -> Result<i32, CommandError> {
    let effects = chosen_effects(context)?;
    let targets = game.get_entities(entity(context, TARGETS), &context.source)?;
    let tracked = track(
        game,
        &targets,
        |player, arena| effects.iter().filter(|&&effect| player.remove_effect(effect, arena)).count() as i32,
        |mob, changes| effects.iter().filter(|&&effect| mob::remove_effect(mob, effect, changes)).count() as i32,
    );
    if tracked.iter().all(|(_, value)| *value == 0) {
        return Err(match tracked.as_slice() {
            [(only, _)] => failure_owned("commands.effect.clear.specific.failed.single".to_owned(), vec![game.display_name_of(*only)]),
            _ => failure_owned("commands.effect.clear.specific.failed.multiple".to_owned(), vec![Tag::Int(tracked.len() as i32)]),
        });
    }
    Ok(game.send_tracked_values(
        &context.source,
        &tracked,
        |target, total| Text::translatable("commands.effect.clear.specific.success.single", vec![Tag::Int(total), target]).into_tag(),
        |count, total| Text::translatable("commands.effect.clear.specific.success.multiple", vec![Tag::Int(total), Tag::Int(count)]).into_tag(),
    ))
}

/// CommandResponseTracker.track: each target and what the command did to it.
fn track(
    game: &mut Game,
    targets: &[Target],
    mut act: impl FnMut(&mut super::super::play::PlayListener, &mut super::super::play::Arena) -> i32,
    mut affect: impl FnMut(&mut Entity, &mut Vec<Effect>) -> i32,
) -> Vec<(Target, i32)> {
    let mut tracked = Vec::new();
    for &target in targets {
        let value = match target {
            Target::Player(id) => {
                let mut others = Vec::new();
                let value = game.with_arena(id, &mut others, &mut act).unwrap_or(0);
                game.broadcast_from(id, &others);
                game.flush_signals(id);
                value
            }
            Target::Entity(level, id) => game.affect_mob(level, id, |mob, _, changes| affect(mob, changes)).unwrap_or(0),
        };
        tracked.push((target, value));
    }
    tracked
}
