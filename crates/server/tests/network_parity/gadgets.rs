use std::net::SocketAddr;
use std::time::Duration;

use calcite_data::Direction;
use calcite_protocol::play::{self, ItemAction, MovePlayer};

use super::combat::command;
use super::interaction::{MAIN_HAND, Sequence, select, single};
use super::party::{Party, compare_parties};
use super::players::OPERATOR;
use super::signs::SCRIBE;

pub const GROUP: &str = "gadgets";
pub const SETUP: &[&str] = &["gamerule random_tick_speed 0", "setworldspawn 31 -60 -9"];

const FACING: [f32; 2] = [0.0, 10.0];
const TOP: [f32; 3] = [0.5, 1.0, 0.5];
const LODESTONE: [i32; 3] = [33, -60, -11];
const STONE: [i32; 3] = [34, -60, -11];
const DIRT: [i32; 3] = [32, -60, -11];
const OBSIDIAN: [i32; 3] = [35, -60, -11];
const STAIRS: [i32; 3] = [31, -60, -11];
const SET_UP: [&str; 5] = [
    "setblock 33 -60 -11 lodestone",
    "setblock 34 -60 -11 stone",
    "setblock 32 -60 -11 dirt",
    "setblock 35 -60 -11 obsidian",
    "setblock 31 -60 -11 oak_stairs",
];
const GIFTS: [&str; 6] = [
    "give Scribe spyglass",
    "give Scribe goat_horn[max_damage=10,instrument={sound_event:\"minecraft:block.note_block.bell\",use_duration:0.5f,range:32f,durability_damage:2,description:\"Bell\"}]",
    "give Scribe goat_horn[instrument=\"minecraft:sing_goat_horn\"]",
    "give Scribe compass 2",
    "give Scribe potion[potion_contents={potion:\"minecraft:water\"}]",
    "give Scribe powder_snow_bucket",
];
const NAMED: [&str; 13] = [
    "item replace entity Operator inventory.0 with splash_potion[potion_contents={potion:\"minecraft:long_swiftness\"}]",
    "item replace entity Operator inventory.1 with lingering_potion[potion_contents={custom_name:\"brew\"}]",
    "item replace entity Operator inventory.2 with potion[potion_contents={custom_color:5}]",
    "item replace entity Operator inventory.3 with tipped_arrow[potion_contents={potion:\"minecraft:strong_poison\"}]",
    "item replace entity Operator inventory.4 with shield[base_color=\"light_blue\"]",
    "item replace entity Operator inventory.5 with player_head[profile=\"Notch\"]",
    "item replace entity Operator inventory.6 with player_head[profile={id:[I;1,2,3,4]}]",
    "item replace entity Operator inventory.9 with player_head[profile={id:[I;1,2,3,4],name:\"Bob\",properties:5}]",
    "item replace entity Operator inventory.9 with player_head[profile={id:[I;1,2,3,4],name:\"Bob\",properties:{textures:[\"abc\"]}}]",
    "item replace entity Operator inventory.7 with compass[lodestone_tracker={tracked:false}]",
    "item replace entity Operator inventory.8 with compass[lodestone_tracker={tracked:false},custom_name=\"Pointer\"]",
    "summon item 31 -59 -9 {Item:{id:\"minecraft:potion\",components:{\"minecraft:potion_contents\":{potion:\"minecraft:water\"}}},Tags:[\"bottle\"],PickupDelay:32767s}",
    "kill @e[type=item,tag=bottle]",
];
const PERCH: &str = "execute at Scribe anchored eyes rotated 0 10 run summon parrot ^ ^-0.4 ^2.5 {NoAI:1b,NoGravity:1b,Silent:1b,Variant:0,DeathLootTable:\"minecraft:empty\"}";
const SHORT_TOOT: Duration = Duration::from_millis(1500);

pub fn compare(vanilla: SocketAddr, ours: SocketAddr) -> Vec<String> {
    compare_parties((vanilla, None), (ours, None), GROUP, tinker)
}

fn face(rotation: [f32; 2]) -> Vec<u8> {
    play::move_player(&MovePlayer { position: None, rotation: Some(rotation), on_ground: true, horizontal_collision: false })
}

fn tinker(party: &mut Party<'_>) {
    let scribe = Sequence::default();
    party.join(OPERATOR);
    for line in SET_UP {
        command(party, OPERATOR, &[line]);
    }
    party.join(SCRIBE);
    for gift in GIFTS {
        command(party, OPERATOR, &[gift]);
    }
    command(party, OPERATOR, &[PERCH]);
    // Facing first: a head turn sent with the spyglass use would race its advancement by the player's tracker
    // interval, whose phase follows the join tick.
    party.step(SCRIBE, "faces the parrot", &[face(FACING)]);
    party.step(SCRIBE, "looks through the spyglass", &[scribe.use_item(MAIN_HAND, FACING)]);
    party.step(SCRIBE, "lowers the spyglass", &[single(ItemAction::ReleaseUseItem)]);
    // The parrot's death animation (20 ticks) must end inside this step: otherwise its removal races the 10-tick
    // bell horn below by about a tick, and vanilla itself sends either order.
    party.step_for(OPERATOR, "/kill @e[type=parrot]", &[play::chat_command("kill @e[type=parrot]")], SHORT_TOOT);
    party.step_for(SCRIBE, "toots the bell horn", &[select(1), scribe.use_item(MAIN_HAND, FACING)], SHORT_TOOT);
    party.step(SCRIBE, "blows the sing horn", &[select(2), scribe.use_item(MAIN_HAND, FACING)]);
    party.step(SCRIBE, "stops blowing", &[single(ItemAction::ReleaseUseItem)]);
    party.step(SCRIBE, "blows it during the cooldown", &[scribe.use_item(MAIN_HAND, FACING)]);
    party.step(SCRIBE, "locks one of two compasses", &[select(3), scribe.click(MAIN_HAND, LODESTONE, Direction::Up, TOP)]);
    party.step(SCRIBE, "locks the last compass", &[scribe.click(MAIN_HAND, LODESTONE, Direction::Up, TOP)]);
    party.step(SCRIBE, "points the new compass at stone", &[select(6), scribe.click(MAIN_HAND, STONE, Direction::Up, TOP)]);
    party.step(SCRIBE, "pours water on dirt", &[select(4), scribe.click(MAIN_HAND, DIRT, Direction::Up, TOP)]);
    party.step(SCRIBE, "pours the empty bottle on mud", &[scribe.click(MAIN_HAND, DIRT, Direction::Up, TOP)]);
    party.step(SCRIBE, "places powder snow", &[select(5), scribe.click(MAIN_HAND, STONE, Direction::Up, TOP)]);
    command(party, OPERATOR, &["give Scribe end_crystal 2"]);
    party.step(SCRIBE, "sets a crystal on obsidian", &[select(7), scribe.click(MAIN_HAND, OBSIDIAN, Direction::Up, TOP)]);
    party.step(SCRIBE, "tries a second crystal on it", &[scribe.click(MAIN_HAND, OBSIDIAN, Direction::Up, TOP)]);
    party.step(SCRIBE, "tries a crystal on mud", &[scribe.click(MAIN_HAND, DIRT, Direction::Up, TOP)]);
    command(party, OPERATOR, &["data get entity Scribe Inventory"]);
    command(party, OPERATOR, &["give Scribe debug_stick"]);
    party.step(SCRIBE, "tries a debug stick without permission", &[select(8), scribe.click(MAIN_HAND, STAIRS, Direction::Up, TOP)]);
    party.leave(SCRIBE);
    tweak(party);
    party.leave(OPERATOR);
}

fn tweak(party: &mut Party<'_>) {
    let operator = Sequence::default();
    command(party, OPERATOR, &["gamemode creative", "give Operator debug_stick"]);
    party.step(OPERATOR, "turns the stairs", &[operator.click(MAIN_HAND, STAIRS, Direction::Up, TOP)]);
    party.step(OPERATOR, "chooses the next property", &[operator.start(STAIRS)]);
    party.step(OPERATOR, "flips the stairs", &[operator.click(MAIN_HAND, STAIRS, Direction::Up, TOP)]);
    party.step(OPERATOR, "sneaks", &[play::player_input(true), play::client_tick_end()]);
    party.step(OPERATOR, "chooses back", &[operator.start(STAIRS)]);
    party.step(OPERATOR, "turns the stairs back", &[operator.click(MAIN_HAND, STAIRS, Direction::Up, TOP)]);
    party.step(OPERATOR, "tries the debug stick on stone", &[operator.click(MAIN_HAND, STONE, Direction::Up, TOP)]);
    command(party, OPERATOR, &["data get entity Operator SelectedItem"]);
    for line in NAMED {
        command(party, OPERATOR, &[line]);
    }
}
