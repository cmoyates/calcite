use super::Game;
use super::entities::Behavior;
use super::entities::mob::{DiskPlacement, changed_block};
use super::play::{disk_reach, place_disk};
use crate::messages::ConnectionId;
use crate::physics::Aabb;

impl Game {
    /// ReplaceDisk.apply (26.4): a Mob only replaces blocks when mobGriefing is on.
    pub(in crate::game) fn disk_allowed(&self, level: usize, id: i32) -> bool {
        let is_mob = self.entities[level].get(id).is_some_and(|entity| calcite_data::entity_is(entity.kind, "Mob"));
        !is_mob || self.shared.world.rules.boolean(calcite_data::game_rule_ids::MOB_GRIEFING)
    }

    pub(in crate::game) fn place_mob_disk(&mut self, level: usize, placement: &DiskPlacement) {
        let obstacles = self.building_blockers(level, &disk_reach(placement.position));
        let world = &mut self.shared.world.levels[level];
        place_disk(world, &obstacles, (placement.disk, placement.enchantment_level), placement.position, placement.source);
        self.send_level_events(level);
    }

    pub(in crate::game) fn mob_changed_block(&mut self, level: usize, id: i32) {
        let Some(mut entity) = self.entities[level].take(id) else {
            return;
        };
        let world = &mut self.shared.world;
        let mut random = std::mem::replace(&mut *world.levels[level].random, calcite_random::LegacyRandom::new(0));
        let mut effects = Vec::new();
        if matches!(entity.behavior, Behavior::Mob(_)) {
            changed_block(&mut entity, (&*world, level), &mut random, &mut effects);
        }
        *world.levels[level].random = random;
        let position = entity.body.position;
        self.entities[level].restore(entity);
        self.apply_entity_effects(level, id, position, effects);
    }

    pub(in crate::game) fn disk_obstacles(&self, id: ConnectionId) -> Vec<Aabb> {
        let Some(player) = self.player(id).filter(|player| player.wears_disk()) else {
            return Vec::new();
        };
        self.building_blockers(player.level_index(), &disk_reach(player.position()))
    }
}
