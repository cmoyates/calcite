use std::sync::LazyLock;

use calcite_data::{BucketKind, FluidType, bucket, empty_bucket, item_interaction};
use calcite_items::ItemStack;

use super::super::Level;
use super::super::blocks::item_named;
use super::tools::Sheared;
use super::{DISPENSE_FAILED, DISPENSE_SMOKE, DISPENSED, Dispensed, Reach, Source};

const ITEM_REGISTRY: &str = "minecraft:item";
const SULFUR_CUBE_SWALLOWABLE: &str = "minecraft:sulfur_cube_swallowable";

fn has_item_tag(item: u32, tag: &str) -> bool {
    calcite_data::tags().get(ITEM_REGISTRY, tag).is_some_and(|members| members.contains(&item))
}

pub(super) struct Items {
    pub bucket: u32,
    pub glass_bottle: u32,
    pub honey_bottle: u32,
    pub glowstone: u32,
    pub shears: u32,
    pub tnt: u32,
    pub flint_and_steel: u32,
    pub honeycomb: u32,
    pub potion: u32,
    pub powder_snow_bucket: u32,
    pub bone_meal: u32,
}

pub(super) static ITEMS: LazyLock<Items> = LazyLock::new(|| Items {
    bucket: empty_bucket(),
    glass_bottle: item_named("minecraft:glass_bottle"),
    honey_bottle: item_named("minecraft:honey_bottle"),
    glowstone: item_named("minecraft:glowstone"),
    shears: item_named("minecraft:shears"),
    tnt: item_named("minecraft:tnt"),
    flint_and_steel: item_named("minecraft:flint_and_steel"),
    honeycomb: item_named("minecraft:honeycomb"),
    potion: item_named("minecraft:potion"),
    powder_snow_bucket: item_named("minecraft:powder_snow_bucket"),
    bone_meal: item_named("minecraft:bone_meal"),
});

enum Behavior {
    Default,
    FilledBucket(FluidType),
    PowderSnow,
    EmptyBucket,
    GlassBottle,
    Potion,
    Glowstone,
    Shears,
    Tnt,
    FlintAndSteel,
    Honeycomb,
    BoneMeal,
    ShulkerBox,
    Equipment,
    Swallowable,
    Registered,
    /// An empty behavior list (the component removed): DispenseBehavior.dispense fails and keeps the item.
    Nothing,
}

/// A sound a behavior plays on success in place of the click (`DispenseBehavior.playSuccessSound`).
#[derive(Clone, Copy)]
pub struct Cue {
    pub event: u32,
    pub position: [f64; 3],
    pub volume: f32,
    pub pitch: f32,
}

/// How a behavior list ended (`DispenseBehavior.dispense`).
#[derive(Clone, Copy)]
pub enum Outcome {
    /// A behavior succeeded: its animation, then its success sound (the click when `None`).
    Success(Option<Cue>),
    /// Every behavior failed: the failure click, then the default animation.
    Exhausted,
    /// A behavior failed and stopped the list: its animation, then its failure click.
    Stopped,
}

pub(super) struct Done {
    pub kept: ItemStack,
    pub outcome: Outcome,
}

impl Done {
    pub fn ok(kept: ItemStack) -> Done {
        Done { kept, outcome: Outcome::Success(None) }
    }

    pub fn cued(kept: ItemStack, cue: Cue) -> Done {
        Done { kept, outcome: Outcome::Success(Some(cue)) }
    }

    pub fn failed(kept: ItemStack) -> Done {
        Done { kept, outcome: Outcome::Exhausted }
    }

    pub fn stopped(kept: ItemStack) -> Done {
        Done { kept, outcome: Outcome::Stopped }
    }
}

/// A patched dispense_behavior naming a vanilla entry whose steps don't depend on the item (26.4
/// data/minecraft/dispense_behavior). Entries tied to the item (spawn eggs, boats, projectiles...) keep the item's
/// own behavior.
fn overridden_behavior(stack: &ItemStack) -> Option<Behavior> {
    let name = match stack.dispense_behavior_override()? {
        None => return Some(Behavior::Nothing),
        Some(name) => name,
    };
    let behavior = match name.strip_prefix("minecraft:").unwrap_or(name) {
        "default" if has_item_tag(stack.item, SULFUR_CUBE_SWALLOWABLE) => Behavior::Swallowable,
        "default" => Behavior::Default,
        "equipment" if stack.equippable().is_some() => Behavior::Equipment,
        "equipment" => Behavior::Default,
        "glass_bottle" => Behavior::GlassBottle,
        "glowstone" => Behavior::Glowstone,
        "shears" => Behavior::Shears,
        "tnt" => Behavior::Tnt,
        "flint_and_steel" => Behavior::FlintAndSteel,
        "honeycomb" => Behavior::Honeycomb,
        "bone_meal" => Behavior::BoneMeal,
        _ => return None,
    };
    Some(behavior)
}

fn behavior(stack: &ItemStack) -> Behavior {
    if let Some(overridden) = overridden_behavior(stack) {
        return overridden;
    }
    let items = &*ITEMS;
    match stack.item {
        item if item == items.bucket => return Behavior::EmptyBucket,
        item if item == items.glass_bottle => return Behavior::GlassBottle,
        item if item == items.glowstone => return Behavior::Glowstone,
        item if item == items.shears => return Behavior::Shears,
        item if item == items.tnt => return Behavior::Tnt,
        item if item == items.flint_and_steel => return Behavior::FlintAndSteel,
        item if item == items.honeycomb => return Behavior::Honeycomb,
        item if item == items.potion => return Behavior::Potion,
        item if item == items.powder_snow_bucket => return Behavior::PowderSnow,
        item if item == items.bone_meal => return Behavior::BoneMeal,
        _ => {}
    }
    if let Some(filled) = bucket(stack.item).filter(|filled| filled.kind == BucketKind::Plain && !filled.fluid.is_empty()) {
        return Behavior::FilledBucket(filled.fluid);
    }
    if super::placing::is_shulker_box(stack) {
        return Behavior::ShulkerBox;
    }
    let interaction = item_interaction(stack.item);
    if interaction.has_dispense_behavior {
        return Behavior::Registered;
    }
    if stack.equippable().is_some() {
        return Behavior::Equipment;
    }
    if has_item_tag(stack.item, SULFUR_CUBE_SWALLOWABLE) {
        return Behavior::Swallowable;
    }
    // The spawn_egg behavior is spawn_mob alone (26.4): an egg without entity_data fails rather than dropping.
    if interaction.spawn_egg {
        return Behavior::Registered;
    }
    Behavior::Default
}

impl Level {
    pub(in crate::world) fn dispense_item(&mut self, source: Source, stack: ItemStack) -> Dispensed {
        let done = match behavior(&stack) {
            Behavior::Default => Some(Done::ok(self.spit(source, stack))),
            Behavior::FilledBucket(fluid) => Some(self.dispense_filled_bucket(source, fluid, stack)),
            Behavior::PowderSnow => Some(self.dispense_powder_snow(source, stack)),
            Behavior::EmptyBucket => Some(self.dispense_empty_bucket(source, stack)),
            Behavior::GlassBottle => self.dispense_glass_bottle(source, stack),
            Behavior::Potion => Some(self.dispense_potion(source, stack)),
            Behavior::Glowstone => match self.dispense_glowstone(source, stack) {
                Ok(done) => Some(done),
                Err(stack) => return self.defer_to_entities(source, stack, Reach::Swallow),
            },
            Behavior::Shears => match self.dispense_shears(source, stack) {
                Sheared::Hive(done) => Some(done),
                Sheared::Elsewhere(stack) => return self.defer_to_entities(source, stack, Reach::Shear),
            },
            Behavior::Equipment => return self.defer_to_entities(source, stack, Reach::Equip),
            Behavior::ShulkerBox => return self.defer_to_entities(source, stack, Reach::Place),
            Behavior::Registered => return self.defer_to_entities(source, stack, Reach::Registered),
            Behavior::Swallowable => return self.defer_to_entities(source, stack, Reach::Swallow),
            Behavior::Tnt => return self.defer_to_entities(source, stack, Reach::Tnt),
            Behavior::FlintAndSteel => return self.defer_to_entities(source, stack, Reach::Ignite),
            Behavior::Honeycomb => Some(self.dispense_honeycomb(source, stack)),
            Behavior::BoneMeal => self.dispense_bone_meal(source, stack),
            Behavior::Nothing => Some(Done::failed(stack)),
        };
        let Some(done) = done else {
            return Dispensed::Unported;
        };
        self.dispense_ended(source, done.outcome);
        Dispensed::Kept(done.kept)
    }

    pub(super) fn dispensed(&mut self, source: Source, success: bool) {
        self.dispense_ended(source, if success { Outcome::Success(None) } else { Outcome::Exhausted });
    }

    /// DispenseBehavior.dispense's closing animation and sound.
    pub fn dispense_ended(&mut self, source: Source, outcome: Outcome) {
        match outcome {
            Outcome::Success(cue) => {
                self.dispense_smoke(source);
                match cue {
                    Some(cue) => self.play_sound_at(cue.event, cue.position, cue.volume, cue.pitch, false),
                    None => self.level_event(DISPENSED, source.pos, 0),
                }
            }
            Outcome::Exhausted => {
                self.level_event(DISPENSE_FAILED, source.pos, 0);
                self.dispense_smoke(source);
            }
            Outcome::Stopped => {
                self.dispense_smoke(source);
                self.level_event(DISPENSE_FAILED, source.pos, 0);
            }
        }
    }

    /// DispenseBehavior.addToInventoryOrDispense: an overflowing remainder clicks before its animation.
    pub(super) fn overflow_click(&mut self, source: Source) {
        self.level_event(DISPENSED, source.pos, 0);
        self.dispense_smoke(source);
    }

    fn dispense_smoke(&mut self, source: Source) {
        self.level_event(DISPENSE_SMOKE, source.pos, source.facing as i32);
    }

    /// The point half a block out of the dispenser's face, where its own sounds play.
    pub(super) fn dispenser_mouth(source: Source) -> [f64; 3] {
        let step = source.facing.offset().map(f64::from);
        std::array::from_fn(|axis| f64::from(source.pos[axis]) + 0.5 + 0.5 * step[axis])
    }

    /// DispenseBehavior.dispense around an item another behavior already dropped (`drop_item`).
    pub(super) fn dispense_default(&mut self, source: Source, stack: ItemStack) -> ItemStack {
        let kept = self.spit(source, stack);
        self.dispensed(source, true);
        kept
    }
}
