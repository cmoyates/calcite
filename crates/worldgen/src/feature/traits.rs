use calcite_data::{Block, BlockState, Direction};

use crate::feature::shape::ShapeClass;
use crate::feature::survive::SurviveClass;


const SOLID: u32 = 1;
const REPLACEABLE: u32 = 2;
const LIQUID: u32 = 8;
const OCCLUDES: u32 = 1 << 12;
const CENTER: u32 = 1 << 18;
const COLLISION_TOP: u32 = 1 << 24;
const COLLISION_FULL: u32 = 1 << 25;
const FLAMMABLE: u32 = 1 << 31;

pub struct SurviveRule {
    pub survive: SurviveClass,
    pub place_on: &'static str,
    pub support: &'static str,
    pub double_plant: bool,
    pub shape: &'static [ShapeClass],
}

include!(concat!(env!("OUT_DIR"), "/traits.rs"));

/// In registry order: server/src/world/templates/placing.rs casts a kind to its fluid id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FluidKind {
    Empty,
    Water,
    Lava,
}

/// Vanilla 26.4's fluid model: one type per liquid, with source and level as state. Falling is a full flowing state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fluid {
    pub kind: FluidKind,
    pub amount: u8,
    pub source: bool,
}

impl Fluid {
    pub fn is_empty(self) -> bool {
        self.kind == FluidKind::Empty
    }

    pub fn is_water(self) -> bool {
        self.kind == FluidKind::Water
    }

    pub fn is_lava(self) -> bool {
        self.kind == FluidKind::Lava
    }

    pub fn is_source(self) -> bool {
        self.source
    }

    /// FluidState.isSourceOfType: what 26.3's `is(Fluids.WATER)` meant.
    pub fn is_source_of(self, kind: FluidKind) -> bool {
        self.source && self.kind == kind
    }

    pub fn is_falling(self) -> bool {
        !self.source && self.amount == 8 && !self.is_empty()
    }
}

fn traits(state: BlockState) -> u32 {
    STATE_TRAITS[usize::from(state.id())]
}

pub fn is_solid(state: BlockState) -> bool {
    traits(state) & SOLID != 0
}

pub fn can_be_replaced(state: BlockState) -> bool {
    traits(state) & REPLACEABLE != 0
}

pub fn is_liquid(state: BlockState) -> bool {
    traits(state) & LIQUID != 0
}

pub fn is_center_sturdy(state: BlockState, direction: Direction) -> bool {
    traits(state) & CENTER << direction as u32 != 0
}

pub fn has_collision_top(state: BlockState) -> bool {
    traits(state) & COLLISION_TOP != 0
}

pub fn collision_face_full(state: BlockState, direction: Direction) -> bool {
    traits(state) & COLLISION_FULL << direction as u32 != 0
}

pub fn is_flammable(state: BlockState) -> bool {
    traits(state) & FLAMMABLE != 0
}

pub fn occludes_face(state: BlockState, direction: Direction) -> bool {
    traits(state) & OCCLUDES << direction as u32 != 0
}

pub fn fluid(state: BlockState) -> Fluid {
    let traits = traits(state);
    // build/BlockTraits.java packs 0 empty, 1 flowing water, 2 water, 3 flowing lava, 4 lava.
    let (kind, source) = match traits >> 4 & 15 {
        0 => (FluidKind::Empty, false),
        1 => (FluidKind::Water, false),
        2 => (FluidKind::Water, true),
        3 => (FluidKind::Lava, false),
        _ => (FluidKind::Lava, true),
    };
    Fluid { kind, amount: (traits >> 8) as u8, source }
}

pub fn survive_rule(block: Block) -> &'static SurviveRule {
    &BLOCK_SURVIVE[usize::from(block.id())]
}

pub fn ignite_odds(block: Block) -> i32 {
    i32::from(BLOCK_FIRE[usize::from(block.id())].0)
}

pub fn burn_odds(block: Block) -> i32 {
    i32::from(BLOCK_FIRE[usize::from(block.id())].1)
}

pub fn ignited_by_lava(block: Block) -> bool {
    BLOCK_FIRE[usize::from(block.id())].2
}
