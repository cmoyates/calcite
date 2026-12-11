use calcite_parity::{compare_lines, run_java};

use super::{ChunkMap, ChunkPos};

const MANIFEST_DIR: &str = env!("CARGO_MANIFEST_DIR");
const STEPS: usize = 500;
const DUMP_EVERY: usize = 5;
const RUN_EVERY: u32 = 3;
const SPREAD: i32 = 48;
const PLAYERS: u64 = 6;

struct Draws(u64);

impl Draws {
    fn next(&mut self, bound: u32) -> u32 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) as u32) % bound
    }
}

fn dump(map: &ChunkMap) -> String {
    let mut line = "order".to_owned();
    for (x, z) in map.spawn_candidates() {
        line.push_str(&format!(" {x},{z}"));
    }
    line
}

#[test]
fn spawn_candidate_order_matches_vanilla() {
    let mut draws = Draws(0xC0FFEE);
    let mut map = ChunkMap::new(10, 10, true);
    let mut placed: Vec<Option<ChunkPos>> = vec![None; PLAYERS as usize];
    let mut script = String::new();
    let mut ours = Vec::new();
    for step in 0..STEPS {
        let player = draws.next(PLAYERS as u32) as usize;
        let leaves = placed[player].is_some() && draws.next(6) == 0;
        let near = placed[player].filter(|_| draws.next(3) != 0);
        let target = match near {
            Some((x, z)) => (x + draws.next(3) as i32 - 1, z + draws.next(3) as i32 - 1),
            None => (draws.next(SPREAD as u32) as i32 - SPREAD / 2, draws.next(SPREAD as u32) as i32 - SPREAD / 2),
        };
        let taken = placed.contains(&Some(target));
        if leaves {
            let (x, z) = placed[player].take().expect("the player was placed");
            script.push_str(&format!("remove {x} {z}\n"));
            map.remove_player(player as u64);
        } else if !taken {
            match placed[player].replace(target) {
                Some((x, z)) => {
                    script.push_str(&format!("remove {x} {z}\nadd {} {}\n", target.0, target.1));
                    map.move_player(player as u64, target, false);
                }
                None => {
                    script.push_str(&format!("add {} {}\n", target.0, target.1));
                    map.add_player(player as u64, target, false);
                }
            }
        }
        if draws.next(RUN_EVERY) == 0 {
            script.push_str("run\n");
            map.spawn_candidates();
        }
        if step % DUMP_EVERY == 0 {
            script.push_str("dump\n");
            ours.push(dump(&map));
        }
    }
    for (player, spot) in placed.into_iter().enumerate() {
        if let Some((x, z)) = spot {
            script.push_str(&format!("remove {x} {z}\n"));
            map.remove_player(player as u64);
        }
    }
    script.push_str("dump\n");
    ours.push(dump(&map));
    let vanilla = run_java(MANIFEST_DIR, "tests/SpawnCounterParity.java", &[], script.as_bytes());
    compare_lines(&vanilla, &ours);
}
