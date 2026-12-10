use calcite_java::{hash_map_order, string_hash};
use calcite_loot::validate::{Field, Problem, fields};
use calcite_loot::{LootCondition, LootData};

use crate::definition::{Instance, Trigger};

const ENTITY: &str = "minecraft:advancement_entity";
const LOCATION: &str = "minecraft:advancement_location";
const BLOCK_USE: &str = "minecraft:block_use";

pub fn report(criteria: &[(String, Instance)], data: &LootData) -> Option<String> {
    let mut found = Vec::new();
    for (name, instance) in criteria {
        collect(name, instance, &mut found);
    }
    let mut grouped: Vec<(String, Vec<Problem>)> = Vec::new();
    for problem in fields(data, &found) {
        match grouped.iter_mut().find(|(path, _)| *path == problem.path) {
            Some((_, problems)) if problems.iter().any(|known| known.description == problem.description) => {}
            Some((_, problems)) => problems.push(problem),
            None => grouped.push((problem.path.clone(), vec![problem])),
        }
    }
    // ProblemReporter.Collector.getReport (26.4): errors first, each with its level.
    for (_, problems) in &mut grouped {
        problems.sort_by_key(|problem| !problem.error);
    }
    if grouped.is_empty() {
        return None;
    }
    let hashes: Vec<i32> = grouped.iter().map(|(path, _)| string_hash(path)).collect();
    let lines: Vec<String> = hash_map_order(&hashes).into_iter().map(|index| format!(" at {}: {}", grouped[index].0, grouped[index].1.iter().map(Problem::with_level).collect::<Vec<_>>().join("; "))).collect();
    Some(lines.join("\n"))
}

fn collect<'a>(name: &str, instance: &'a Instance, found: &mut Vec<Field<'a>>) {
    held(name, "player", ENTITY, instance.player.as_ref(), found);
    match &instance.trigger {
        Trigger::Location(player) => held(name, "player", ENTITY, player.as_ref(), found),
        Trigger::FishingRodHooked { entity, .. } | Trigger::PlayerHurtEntity { entity, .. } => held(name, "entity", ENTITY, entity.as_ref(), found),
        Trigger::TargetHit { projectile, .. } => held(name, "projectile", ENTITY, projectile.as_ref(), found),
        Trigger::ItemUsedOnBlock(location) | Trigger::AllayDropItemOnBlock(location) | Trigger::PlacedBlock(location) | Trigger::AnyBlockUse(location) => {
            held(name, "location", LOCATION, location.as_ref(), found);
        }
        Trigger::DefaultBlockUse(location) => held(name, "location", BLOCK_USE, location.as_ref(), found),
        Trigger::KilledEntity(kill) | Trigger::KilledByEntity(kill) | Trigger::KillMobNearSculkCatalyst(kill) => held(name, "entity", ENTITY, kill.entity.first(), found),
        Trigger::BredAnimals { parent, partner, child } => {
            held(name, "parent", ENTITY, parent.first(), found);
            held(name, "partner", ENTITY, partner.first(), found);
            held(name, "child", ENTITY, child.first(), found);
        }
        Trigger::FallAfterExplosion { cause, .. } => held(name, "cause", ENTITY, cause.first(), found),
        Trigger::InteractedWithEntity { entity, .. }
        | Trigger::ThrownItemPickedUpByEntity { entity, .. }
        | Trigger::ThrownItemPickedUpByPlayer { entity, .. }
        | Trigger::ShearedEquipment { entity, .. } => held(name, "entity", ENTITY, entity.first(), found),
        Trigger::TameAnimal(entity) | Trigger::SummonedEntity(entity) => held(name, "entity", ENTITY, entity.first(), found),
        Trigger::VillagerTrade { villager, .. } => held(name, "villager", ENTITY, villager.first(), found),
        Trigger::LightningStrike { lightning, bystander } => {
            held(name, "lightning", ENTITY, lightning.first(), found);
            held(name, "bystander", ENTITY, bystander.first(), found);
        }
        Trigger::EffectsChanged { source, .. } => held(name, "source", ENTITY, source.first(), found),
        Trigger::CuredZombieVillager { zombie, villager } => {
            held(name, "zombie", ENTITY, zombie.first(), found);
            held(name, "villager", ENTITY, villager.first(), found);
        }
        Trigger::ChanneledLightning(victims) | Trigger::KilledByArrow { victims, .. } => {
            for (index, victim) in victims.iter().enumerate() {
                found.push(Field { path: format!("{name}.victims[{index}]"), set: ENTITY, condition: victim, entered: false });
            }
        }
        _ => {}
    }
}

fn held<'a>(name: &str, field: &str, set: &'static str, condition: Option<&'a LootCondition>, found: &mut Vec<Field<'a>>) {
    if let Some(condition) = condition {
        found.push(Field { path: format!("{name}.{field}"), set, condition, entered: true });
    }
}
