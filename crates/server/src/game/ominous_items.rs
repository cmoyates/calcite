use calcite_data::GameEvent;
use calcite_items::{ItemStack, Patch};

use super::Game;
use super::play::body::Footstep;
use super::sounds::NEUTRAL;
use super::entities::{Behavior, Entity, vibration_source};
use crate::world::game_events::Context;

const DOWN: [f64; 3] = [0.0, -1.0, 0.0];
const SPAWNED_EVENT: i32 = 3021;
const ENTITY_PLACE: &str = "minecraft:entity_place";

fn own(entity: &mut Entity, (uuid, id): (u128, i32)) {
    match &mut entity.behavior {
        Behavior::Projectile(projectile) => {
            projectile.owner = Some(uuid);
            projectile.owner_id = Some(id);
        }
        Behavior::Arrow(arrow) => {
            arrow.owner = Some(uuid);
            arrow.owner_id = Some(id);
        }
        _ => {}
    }
}

impl Game {
    pub(in crate::game) fn spawn_ominous_item(&mut self, level: usize, id: i32) {
        let Some(spawner) = self.entities[level].get(id) else {
            return;
        };
        let (position, block, uuid) = (spawner.body.position, spawner.body.block_position(), spawner.uuid);
        let Behavior::ItemSpawner(state) = &spawner.behavior else {
            return;
        };
        let stack = state.item.clone();
        if stack.is_empty() {
            return;
        }
        let spawned = match self.dispensed_projectile(&stack) {
            Some((projectile, shot)) => {
                // OminousItemSpawner.spawnProjectile (26.4): only an explicit behavior sound, from the spawner's random.
                if let Some(sound) = shot.sound() {
                    let Some(spawner) = self.entities[level].get_mut(id) else {
                        return;
                    };
                    let volume = sound.volume.sample(&mut spawner.random);
                    let pitch = sound.pitch.sample(&mut spawner.random);
                    let step = Footstep { sound: crate::world::blocks::sound_event(sound.sound), volume, pitch, position };
                    self.play_footstep(level, &step, NEUTRAL, None);
                }
                let spawned = projectile.id;
                self.launch_projectile(level, projectile, &shot, (position, DOWN), &stack);
                if let Some(projectile) = self.entities[level].get_mut(spawned) {
                    own(projectile, (uuid, id));
                }
                spawned
            }
            None => {
                let Some(item) = super::block_drops::item_entity(&self.shared, position, None, stack, 0) else {
                    return;
                };
                let spawned = item.id;
                self.spawn_entity(level, item);
                spawned
            }
        };
        self.shared.world.levels[level].level_event(SPAWNED_EVENT, block, 1);
        self.send_level_events(level);
        let source = self.entities[level].get(spawned).map(vibration_source);
        self.shared.world.levels[level].game_event(GameEvent::named(ENTITY_PLACE), position, Context::of(source, None));
        if let Some(spawner) = self.entities[level].get_mut(id)
            && let Behavior::ItemSpawner(state) = &mut spawner.behavior
        {
            state.set_item(&mut spawner.data, ItemStack::new(0, 0, Patch::default()));
        }
    }
}
