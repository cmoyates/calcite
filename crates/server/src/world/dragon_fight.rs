use calcite_codec::{DataResult, Fields, boolean, enum_name, fixed_ints, int, lenient_optional_field, list, optional_field, uuid};
use calcite_nbt::{Compound, Tag};
use calcite_java::mth;
use calcite_random::{LegacyRandom, RandomSource, shuffle, unique_seed};
use calcite_world::{HeightmapKind, Parsed};
use calcite_worldgen::feature::defs::SpikeDef;
use calcite_worldgen::feature::{named_feature, place_on_any_level, place_spikes};

use super::Level;
use super::blocks::Pos;
use super::chunk_map::{ChunkPos, FullStatus, KINDS};
use super::dragon_bar::{DragonBar, dragon_bar};
use crate::log;

pub const PLAYER_SCAN_INTERVAL: i32 = 20;
const ARENA_RADIUS: u8 = 9;
pub const ARENA: (i32, i32) = (0, 0);
const ARENA_CHUNKS: i32 = 8;
const CENTER: [f64; 3] = [0.0, 128.0, 0.0];
const RANGE: f64 = 192.0;
pub const PODIUM: Pos = [0, 0, 0];
const GATEWAYS: i32 = 20;
pub const SAVED_FIGHT: &str = "ender_dragon_fight";
const NEEDS_STATE_SCANNING: &str = "needs_state_scanning";
const DRAGON_KILLED: &str = "dragon_killed";
const PREVIOUSLY_KILLED: &str = "previously_killed";
const RESPAWN_STAGE: &str = "respawn_stage";
const RESPAWN_TIME: &str = "respawn_time";
const DRAGON_UUID: &str = "dragon_uuid";
const EXIT_PORTAL: &str = "exit_portal_location";
const GATEWAY_LIST: &str = "gateways";
const RESPAWN_CRYSTALS: &str = "respawn_crystals";
const GATEWAY_DISTANCE: f64 = 96.0;
const GATEWAY_Y: i32 = 75;
const GATEWAY_EVENT: i32 = 3000;
const DELAYED_GATEWAY: &str = "minecraft:end_gateway_delayed";
const DRAGON_EGG: &str = "minecraft:dragon_egg";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RespawnStage {
    Start,
    PreparingToSummonPillars,
    SummoningPillars,
    SummoningDragon,
    End,
}

const STAGES: [(RespawnStage, &str); 5] = [
    (RespawnStage::Start, "start"),
    (RespawnStage::PreparingToSummonPillars, "preparing_to_summon_pillars"),
    (RespawnStage::SummoningPillars, "summoning_pillars"),
    (RespawnStage::SummoningDragon, "summoning_dragon"),
    (RespawnStage::End, "end"),
];

impl RespawnStage {
    fn name(self) -> &'static str {
        STAGES.iter().find(|(stage, _)| *stage == self).map_or("start", |(_, name)| name)
    }
}

pub struct DragonFight {
    pub since_player_scan: i32,
    pub since_dragon_seen: i32,
    pub alive_crystals: i32,
    pub since_crystals_scanned: i32,
    pub needs_state_scanning: bool,
    pub dragon_killed: bool,
    pub previously_killed: bool,
    pub dragon_uuid: Option<u128>,
    pub respawn_stage: Option<RespawnStage>,
    pub respawn_time: i32,
    pub respawn_crystals: Vec<u128>,
    pub exit_portal: Option<Pos>,
    pub gateways: Vec<i32>,
    pub bar: DragonBar,
    pub dirty: bool,
}

pub fn watches(position: [f64; 3]) -> bool {
    let [x, y, z] = [position[0] - CENTER[0], position[1] - CENTER[1], position[2] - CENTER[2]];
    x * x + y * y + z * z <= RANGE * RANGE
}

fn decode(saved: &Compound) -> DataResult<'_, DragonFight> {
    let mut fields = Fields::new();
    let needs_state_scanning = fields.take(optional_field(saved, NEEDS_STATE_SCANNING, boolean));
    let dragon_killed = fields.take(optional_field(saved, DRAGON_KILLED, boolean));
    let previously_killed = fields.take(optional_field(saved, PREVIOUSLY_KILLED, boolean));
    let respawn_stage = fields.take(optional_field(saved, RESPAWN_STAGE, |stage| enum_name(stage, &STAGES.map(|(_, name)| name))));
    let respawn_time = fields.take(optional_field(saved, RESPAWN_TIME, int));
    let dragon_uuid = fields.take(lenient_optional_field(saved, DRAGON_UUID, uuid));
    let exit_portal = fields.take(lenient_optional_field(saved, EXIT_PORTAL, fixed_ints::<3>));
    let gateways = fields.take(lenient_optional_field(saved, GATEWAY_LIST, |gateways| list(gateways, int)));
    let respawn_crystals = fields.take(optional_field(saved, RESPAWN_CRYSTALS, |crystals| list(crystals, uuid)));
    fields.finish(|| {
        Some(DragonFight {
            needs_state_scanning: needs_state_scanning?.unwrap_or(true),
            dragon_killed: dragon_killed?.unwrap_or(false),
            previously_killed: previously_killed?.unwrap_or(false),
            respawn_stage: respawn_stage?.map(|index| STAGES[index].0),
            respawn_time: respawn_time?.unwrap_or(0),
            dragon_uuid: dragon_uuid?,
            exit_portal: exit_portal?,
            gateways: gateways?.unwrap_or_default(),
            respawn_crystals: respawn_crystals?.unwrap_or_default(),
            ..DragonFight::fresh()
        })
    })
}

impl DragonFight {
    pub fn load(saved: Option<&Compound>, seed: i64) -> Parsed<DragonFight> {
        let mut parsed = Parsed::of(saved.map_or_else(|| DataResult::Success(DragonFight::fresh()), decode), DragonFight::fresh);
        if parsed.value.gateways.is_empty() {
            parsed.value.gateways = (0..GATEWAYS).collect();
            shuffle(&mut parsed.value.gateways, &mut LegacyRandom::new(seed));
            parsed.value.dirty = true;
        }
        parsed
    }

    fn fresh() -> DragonFight {
        DragonFight {
            since_player_scan: PLAYER_SCAN_INTERVAL + 1,
            since_dragon_seen: 0,
            alive_crystals: 0,
            since_crystals_scanned: 0,
            needs_state_scanning: true,
            dragon_killed: false,
            previously_killed: false,
            dragon_uuid: None,
            respawn_stage: None,
            respawn_time: 0,
            respawn_crystals: Vec::new(),
            exit_portal: None,
            gateways: Vec::new(),
            bar: dragon_bar(&mut LegacyRandom::new(0)),
            dirty: false,
        }
    }

    pub fn with_bar(mut self, random: &mut impl RandomSource) -> DragonFight {
        self.bar = dragon_bar(random);
        self
    }

    pub fn previously_killed(&self) -> bool {
        self.previously_killed
    }

    pub fn save_if_dirty(&mut self) -> Option<Compound> {
        if !std::mem::take(&mut self.dirty) {
            return None;
        }
        let mut data = Compound::new();
        let flag = |value: bool| Tag::Byte(i8::from(value));
        data.insert(NEEDS_STATE_SCANNING.to_owned(), flag(self.needs_state_scanning));
        data.insert(DRAGON_KILLED.to_owned(), flag(self.dragon_killed));
        data.insert(PREVIOUSLY_KILLED.to_owned(), flag(self.previously_killed));
        if let Some(stage) = self.respawn_stage {
            data.insert(RESPAWN_STAGE.to_owned(), Tag::String(stage.name().to_owned()));
        }
        data.insert(RESPAWN_TIME.to_owned(), Tag::Int(self.respawn_time));
        if let Some(uuid) = self.dragon_uuid {
            data.insert(DRAGON_UUID.to_owned(), Tag::from_uuid(uuid));
        }
        if let Some(position) = self.exit_portal {
            data.insert(EXIT_PORTAL.to_owned(), Tag::IntArray(position.to_vec()));
        }
        if !self.gateways.is_empty() {
            data.insert(GATEWAY_LIST.to_owned(), Tag::List(self.gateways.iter().map(|&gateway| Tag::Int(gateway)).collect()));
        }
        if !self.respawn_crystals.is_empty() {
            data.insert(RESPAWN_CRYSTALS.to_owned(), Tag::List(self.respawn_crystals.iter().map(|&uuid| Tag::from_uuid(uuid)).collect()));
        }
        Some(data)
    }
}

impl Level {
    pub fn hold_dragon_arena(&mut self, held: bool) {
        if held {
            self.chunk_map.add_ticket_with_radius(ARENA, KINDS.dragon, ARENA_RADIUS);
        } else {
            self.chunk_map.remove_ticket_with_radius(ARENA, KINDS.dragon, ARENA_RADIUS);
        }
    }

    pub fn is_arena_loaded(&self, entities_loaded: impl Fn(ChunkPos) -> bool) -> bool {
        let z = ARENA.1 + ARENA_CHUNKS;
        for x in ARENA.0 - ARENA_CHUNKS..=ARENA.0 + ARENA_CHUNKS {
            if !self.chunk_map.is_full((x, z)) || self.chunk_map.full_status((x, z)) < FullStatus::BlockTicking {
                return false;
            }
        }
        (-1..=1).all(|dz| (-1..=1).all(|dx| entities_loaded((ARENA.0 + dx, ARENA.1 + dz))))
    }

    pub fn scan_portal_state(&mut self) -> bool {
        log::info("Scanning for legacy world dragon fight...");
        let active = !self.arena_portal_entities().is_empty();
        if active {
            log::info("Found that the dragon has been killed in this world already.");
        } else {
            log::info("Found that the dragon has not yet been killed in this world.");
            if self.locate_exit_portal().is_none() {
                self.spawn_exit_portal(false);
            }
        }
        if let Some(fight) = self.dragon_fight.as_mut() {
            fight.previously_killed = active;
        }
        active
    }

    pub fn locate_exit_portal(&mut self) -> Option<super::exit_portal::PortalMatch> {
        let found = self.find_exit_portal(PODIUM)?;
        if let Some(fight) = self.dragon_fight.as_mut().filter(|fight| fight.exit_portal.is_none()) {
            fight.exit_portal = Some(found.center());
            fight.dirty = true;
        }
        Some(found)
    }

    pub fn spawn_exit_portal(&mut self, active: bool) {
        let known = self.dragon_fight.as_ref().and_then(|fight| fight.exit_portal);
        let location = match known {
            Some(location) => location,
            None => {
                let location = self.exit_portal_location(PODIUM);
                if let Some(fight) = self.dragon_fight.as_mut() {
                    fight.exit_portal = Some(location);
                    fight.dirty = true;
                }
                location
            }
        };
        self.place_exit_portal(location, active);
    }

    pub fn spawn_new_gateway(&mut self) {
        let Some(fight) = self.dragon_fight.as_mut() else {
            return;
        };
        let Some(gateway) = fight.gateways.pop() else {
            return;
        };
        fight.dirty = true;
        let angle = 2.0 * (-std::f64::consts::PI + std::f64::consts::PI / 20.0 * f64::from(gateway));
        let pos = [mth::floor(GATEWAY_DISTANCE * calcite_math::cos(angle)), GATEWAY_Y, mth::floor(GATEWAY_DISTANCE * calcite_math::sin(angle))];
        self.level_event(GATEWAY_EVENT, pos, 0);
        let feature = named_feature(DELAYED_GATEWAY).expect("the delayed end gateway is a configured feature");
        let mut random = LegacyRandom::new(unique_seed());
        self.with_own_random(&mut random, |level, random| place_on_any_level(feature, level, random, pos));
    }

    pub fn place_respawn_spike(&mut self, spike: &SpikeDef, origin: Pos, beam: Pos) {
        let mut random = LegacyRandom::new(unique_seed());
        let listed = [*spike];
        self.with_own_random(&mut random, |level, random| place_spikes(&listed, (true, Some(beam)), level, random, origin));
    }

    pub fn place_dragon_egg(&mut self) {
        let top = [PODIUM[0], self.height(HeightmapKind::MotionBlocking, PODIUM[0], PODIUM[2]), PODIUM[2]];
        let egg = super::blocks::named(DRAGON_EGG).default_state();
        self.set_block(top, egg, super::blocks::UPDATE_ALL);
    }

    pub fn save_dragon_fight(&mut self) -> Option<Compound> {
        self.dragon_fight.as_mut()?.save_if_dirty()
    }
}
