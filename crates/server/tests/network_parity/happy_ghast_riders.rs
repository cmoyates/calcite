use std::net::SocketAddr;

use super::combat::{VICTIM, command};
use super::party::{Party, compare_parties};
use super::players::OPERATOR;
use super::sight::short_view;

pub const GROUP: &str = "happy-ghast-riders";
const SETUP: &[&str] = &[
    "tick freeze",
    "gamerule keep_inventory true",
    // Otherwise the saved foodTickTimer counts wall-clock ticks of natural healing.
    "gamerule natural_health_regeneration false",
    r#"summon happy_ghast 0.5 -60 6.5 {NoAI:1b,UUID:[I;7,7,7,1],Tags:["carrier"],equipment:{body:{id:"minecraft:white_harness",count:1}}}"#,
    "tick step 3",
    r#"summon happy_ghast 8.5 -60 6.5 {NoAI:1b,UUID:[I;7,7,7,2],Tags:["shared"],equipment:{body:{id:"minecraft:white_harness",count:1}}}"#,
    "tick step 3",
];
const BOARD: &[&str] = &["ride Victim mount @e[tag=carrier,limit=1]"];
const TELEPORTED: &[&str] = &[
    r#"item replace entity Victim weapon.mainhand with totem_of_undying[death_protection={death_effects:[{type:"teleport_randomly",diameter:10000000}]}]"#,
    "damage Victim 100 minecraft:magic",
];
const LEFT_BEHIND: &[&str] = &["data get entity @e[tag=carrier,limit=1] still_timeout"];
const SHARE: &[&str] = &["ride Operator mount @e[tag=shared,limit=1]", "ride Victim mount @e[tag=shared,limit=1]"];
const SHARED_LATER: &[&str] = &["data get entity @e[tag=shared,limit=1] still_timeout", "data get entity @e[tag=shared,limit=1] Passengers"];
// Dismounted in mid-air, the Operator's server-side Motion falls freely until the final save, a wall-clock number of
// ticks later; standing on the ground stops it every tick.
const CLEANUP: &[&str] = &[
    "ride Operator dismount",
    "tp Operator 0.5 -60 0.5",
    "kill @e[type=happy_ghast]",
    "kill @e[type=item]",
    "tick unfreeze",
];

pub fn compare(vanilla: SocketAddr, ours: SocketAddr) -> Vec<String> {
    compare_parties((vanilla, None), (ours, None), GROUP, ride_and_leave)
}

fn ride_and_leave(party: &mut Party<'_>) {
    party.join(OPERATOR);
    party.step(OPERATOR, "shortens view", &[short_view()]);
    party.join(VICTIM);
    party.step(VICTIM, "shortens view", &[short_view()]);
    for line in SETUP {
        command(party, OPERATOR, &[line]);
    }
    command(party, OPERATOR, BOARD);
    command(party, OPERATOR, TELEPORTED);
    command(party, OPERATOR, LEFT_BEHIND);
    command(party, OPERATOR, SHARE);
    party.leave(VICTIM);
    command(party, OPERATOR, SHARED_LATER);
    command(party, OPERATOR, CLEANUP);
}
