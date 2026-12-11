use calcite_ai::brain::mobs::piglin::{OffHand, PiglinSound, PiglinView, Ridden, sound_for_current_activity, update_activity};
use calcite_ai::brain::keys::NEAREST_VISIBLE_PLAYER;
use calcite_ai::brain::{BrainView, EntityRef, MemoryKind};
use calcite_ai::MobView;
use calcite_ai::land_random_pos;
use calcite_data::entity_data_ids::PIGLIN_DATA_IS_DANCING;
use calcite_items::{EquipmentSlot, ItemStack};
use calcite_protocol::play::EntityValue;

use super::super::conversion::Conversion;
use super::super::equipment::{count_limit, is_armor};
use super::super::view::{MobCtx, entity_glimpse};
use super::super::{state, MobKind};
use super::hoglin_view::make_sound;
use super::piglin::{self, Piglin, can_replace, is_barter_currency, is_loved, sound_name};
use super::{Nether, NetherCtx};
use crate::game::entities::tick::Effect;
use super::super::hostility::swing;
use crate::game::play::{OFF_HAND, SwingAnimation};

const ZOMBIFIED_PIGLIN: &str = "minecraft:zombified_piglin";
const CONVERTED: &str = "minecraft:entity.piglin.converted_to_zombified";
const RANDOM_THROW: (i32, i32) = (4, 2);
const THROW_LIFT: f64 = 1.0;
const CROSSBOW_RANGE: i32 = 8;

fn piglin<'a>(ctx: &'a MobCtx<'_>) -> Option<&'a Piglin> {
    match ctx.nether.as_ref() {
        Some(NetherCtx::Piglin(piglin)) => Some(piglin),
        _ => None,
    }
}

fn piglin_mut<'a>(ctx: &'a mut MobCtx<'_>) -> Option<&'a mut Piglin> {
    match ctx.nether.as_mut() {
        Some(NetherCtx::Piglin(piglin)) => Some(piglin),
        _ => None,
    }
}

pub fn held<'a>(ctx: &'a MobCtx<'_>, slot: EquipmentSlot) -> Option<&'a ItemStack> {
    ctx.equipment.get(slot)
}

fn hold(ctx: &mut MobCtx<'_>, slot: EquipmentSlot, stack: Option<ItemStack>, persist: bool) {
    let keep = stack.is_some();
    ctx.set_item_slot(slot, stack);
    if keep {
        ctx.equipment.set_guaranteed_drop(slot);
    }
    if persist {
        *ctx.persistence_required = true;
    }
}

fn holding(ctx: &MobCtx<'_>, test: impl Fn(&ItemStack) -> bool) -> bool {
    [EquipmentSlot::MainHand, EquipmentSlot::OffHand].into_iter().any(|slot| held(ctx, slot).is_some_and(&test))
}

fn nether_of<'a>(ctx: &'a MobCtx<'_>, id: i32) -> Option<&'a Nether> {
    match &state(ctx.store.get(id)?)?.kind {
        MobKind::Nether(nether) => Some(nether),
        _ => None,
    }
}

impl PiglinView for MobCtx<'_> {
    fn allied_between(&self, one: i32, other: i32) -> bool {
        self.allied_ids(one, other)
    }

    fn ridden(&self, id: i32) -> Option<Ridden> {
        let entity = self.store.get(id)?;
        let mob = state(entity).filter(|mob| mob.kind.is_mob())?;
        let nether = nether_of(self, id);
        Some(Ridden {
            baby: mob.baby(),
            alive: entity_glimpse(entity).alive,
            hurt_recently: mob.thinker.as_deref().is_some_and(|thinker| thinker.mind.memories.has(MemoryKind::HurtBy)),
            piglin: matches!(nether, Some(Nether::Piglin(_))),
            hoglin: matches!(nether, Some(Nether::Hoglin(_))),
            riding: entity.vehicle.is_some(),
        })
    }

    fn off_hand(&self) -> OffHand {
        match held(self, EquipmentSlot::OffHand) {
            None => OffHand::Empty,
            Some(stack) if stack.is_empty() => OffHand::Empty,
            Some(stack) if is_loved(stack) => OffHand::Loved,
            Some(stack) if stack.blocks_attacks() => OffHand::Blocking,
            Some(_) => OffHand::Other,
        }
    }

    fn has_crossbow(&self) -> bool {
        holding(self, |stack| super::super::interact::held_is(stack, piglin::CROSSBOW))
    }

    fn hunts(&self, id: i32) -> bool {
        if id == self.id {
            return piglin(self).is_some_and(|piglin| !piglin.cannot_hunt);
        }
        matches!(nether_of(self, id), Some(Nether::Piglin(piglin)) if !piglin.cannot_hunt)
    }

    fn huntable(&self, hoglin: i32) -> bool {
        let adult = self.store.get(hoglin).and_then(state).is_some_and(|mob| !mob.baby());
        adult && matches!(nether_of(self, hoglin), Some(Nether::Hoglin(hoglin)) if !hoglin.cannot_be_hunted)
    }

    fn holds_loved_item(&self, id: i32) -> bool {
        self.players.iter().find(|player| player.glimpse.id == id).is_some_and(|player| {
            player.hands.iter().any(|&item| item != 0 && super::super::ageable::in_item_tag(item, "minecraft:piglin_loved"))
        })
    }

    fn loved_item(&self, item: i32) -> bool {
        match self.store.get(item).map(|entity| &entity.behavior) {
            Some(crate::game::entities::entity::Behavior::Item(item)) => is_loved(&item.stack),
            _ => false,
        }
    }

    fn wears_safe_armor(&self, id: i32) -> bool {
        self.keepers.iter().any(|keeper| keeper.id == id && keeper.piglin_safe_armor)
    }

    fn uuid_of(&self, id: i32) -> Option<u128> {
        if let Some(player) = self.players.iter().find(|player| player.glimpse.id == id) {
            return Some(player.uuid);
        }
        self.store.get(id).map(|entity| entity.uuid)
    }

    fn converting_piglin(&self) -> bool {
        piglin(self).is_some() && piglin::converting(self.data, &self.me.world.levels[self.me.level], self.me.body.position)
    }

    fn dancing(&self) -> bool {
        piglin::dancing(self.data)
    }

    fn set_dancing(&mut self, dancing: bool) {
        self.synched.push((PIGLIN_DATA_IS_DANCING, EntityValue::Bool(dancing)));
    }

    fn piglin_sound(&mut self, sound: PiglinSound) {
        let name = if matches!(self.nether, Some(NetherCtx::Brute(_))) { super::brute::ANGRY } else { sound_name(sound) };
        make_sound(self, name);
    }

    fn stop_holding_off_hand(&mut self, bartering: bool) {
        let stack = held(self, EquipmentSlot::OffHand).cloned().unwrap_or_else(|| ItemStack::new(0, 0, calcite_items::Patch::default()));
        hold(self, EquipmentSlot::OffHand, None, false);
        if !self.baby {
            let currency = is_barter_currency(&stack);
            if bartering && currency {
                barter(self);
            } else if !currency && !equip_if_possible(self, &stack) {
                put_in_inventory(self, stack);
            }
            return;
        }
        if equip_if_possible(self, &stack) {
            return;
        }
        let main = held(self, EquipmentSlot::MainHand).cloned().unwrap_or_else(|| ItemStack::new(0, 0, calcite_items::Patch::default()));
        if is_loved(&main) {
            put_in_inventory(self, main);
        } else {
            throw_items(self, vec![main]);
        }
        hold(self, EquipmentSlot::MainHand, Some(stack), true);
    }
}

fn slot_for(ctx: &MobCtx<'_>, stack: &ItemStack) -> Option<EquipmentSlot> {
    match stack.equippable() {
        None => Some(EquipmentSlot::MainHand),
        Some(equippable) if matches!(equippable.slot, EquipmentSlot::Body | EquipmentSlot::Saddle) => None,
        Some(equippable) => equippable.can_be_equipped_by(ctx.kind as u32).then_some(equippable.slot),
    }
}

fn equip_if_possible(ctx: &mut MobCtx<'_>, stack: &ItemStack) -> bool {
    if stack.is_empty() {
        return false;
    }
    let Some(mut slot) = slot_for(ctx, stack) else {
        return false;
    };
    let attributes = &ctx.me.living.attributes;
    let mut replace = can_replace(ctx.equipment, attributes, stack, slot, ctx.baby);
    if is_armor(slot) && !replace {
        slot = EquipmentSlot::MainHand;
        replace = held(ctx, slot).is_none();
    }
    if !replace {
        return false;
    }
    if let Some(current) = held(ctx, slot).cloned()
        && ctx.equipment.drop_roll(slot, ctx.random)
    {
        ctx.effects.push(Effect::Drop(current));
    }
    let mut equipped = stack.clone();
    if let Some(limit) = count_limit(slot) {
        equipped = equipped.split(limit);
    }
    hold(ctx, slot, Some(equipped), true);
    true
}

fn random_nearby(ctx: &mut MobCtx<'_>) -> [f64; 3] {
    let (horizontal, vertical) = RANDOM_THROW;
    land_random_pos(ctx, horizontal, vertical).unwrap_or(ctx.me.body.position)
}

fn put_in_inventory(ctx: &mut MobCtx<'_>, stack: ItemStack) {
    let left = piglin_mut(ctx).and_then(|piglin| piglin.inventory.add(&stack));
    throw_leftover(ctx, left);
}

pub fn throw_leftover(ctx: &mut MobCtx<'_>, left: Option<ItemStack>) {
    let target = random_nearby(ctx);
    throw_toward(ctx, left.into_iter().filter(|left| !left.is_empty()).collect(), target);
}

fn throw_target(ctx: &mut MobCtx<'_>) -> [f64; 3] {
    match ctx.memories().get_copy(NEAREST_VISIBLE_PLAYER).and_then(|EntityRef(player)| ctx.glimpse(player)) {
        Some(player) => player.position,
        None => random_nearby(ctx),
    }
}

fn throw_items(ctx: &mut MobCtx<'_>, stacks: Vec<ItemStack>) {
    let target = throw_target(ctx);
    throw_toward(ctx, stacks, target);
}

pub fn swing_off_hand(ctx: &mut MobCtx<'_>) {
    ctx.effects.extend(swing(ctx.me.living, ctx.id, OFF_HAND, SwingAnimation::DEFAULT));
}

fn throw_toward(ctx: &mut MobCtx<'_>, stacks: Vec<ItemStack>, [x, y, z]: [f64; 3]) {
    if stacks.is_empty() {
        return;
    }
    swing_off_hand(ctx);
    let (position, eye_height) = (ctx.me.body.position, f64::from(ctx.me.size.eye_height));
    for stack in stacks {
        let thrown = super::super::thrown_from(position, eye_height, stack, [x, y + THROW_LIFT, z], ctx.uuid);
        ctx.effects.push(Effect::Throw(Box::new(thrown)));
    }
}

fn barter(ctx: &mut MobCtx<'_>) {
    let [x, y, z] = throw_target(ctx);
    ctx.effects.push(Effect::Barter([x, y + THROW_LIFT, z]));
}

pub fn holds_non_melee_weapon(ctx: &MobCtx<'_>) -> bool {
    piglin(ctx).is_some() && holding(ctx, piglin::can_use_non_melee_weapon)
}

pub fn ranged_range(ctx: &MobCtx<'_>) -> Option<i32> {
    let crossbow = held(ctx, EquipmentSlot::MainHand).is_some_and(|stack| super::super::interact::held_is(stack, piglin::CROSSBOW));
    (piglin(ctx).is_some() && crossbow).then_some(CROSSBOW_RANGE)
}

pub fn seeing(ctx: &MobCtx<'_>) -> bool {
    piglin(ctx).is_some()
}

pub fn wants_item(ctx: &MobCtx<'_>, stack: &ItemStack) -> bool {
    let Some(piglin) = piglin(ctx) else {
        return false;
    };
    let slot = match stack.equippable() {
        Some(equippable) if !matches!(equippable.slot, EquipmentSlot::Body | EquipmentSlot::Saddle) => equippable.slot,
        _ => EquipmentSlot::MainHand,
    };
    let replaces = can_replace(ctx.equipment, &ctx.me.living.attributes, stack, slot, ctx.baby);
    let griefing = ctx.me.world.rules.boolean(calcite_data::game_rule_ids::MOB_GRIEFING);
    let memories = ctx.mind.as_deref().map(|mind| &mind.memories);
    griefing && ctx.can_pick_up_loot && piglin.wants_to_pick_up(stack, memories, held(ctx, EquipmentSlot::OffHand), replaces)
}

pub fn after_piglin_brain(ctx: &mut MobCtx<'_>) {
    update_activity(ctx);
    let ambient = sound_for_current_activity(ctx);
    if let Some(piglin) = piglin_mut(ctx) {
        piglin.ambient = ambient;
    }
    if !conversion_due(ctx, CONVERTED) {
        return;
    }
    let admiring = ctx.memories().has(calcite_ai::brain::MemoryKind::AdmiringItem);
    if admiring && let Some(off) = held(ctx, EquipmentSlot::OffHand).cloned() {
        ctx.effects.push(Effect::Drop(off));
        hold(ctx, EquipmentSlot::OffHand, None, false);
    }
    let stored: Vec<ItemStack> = piglin_mut(ctx).map(|piglin| piglin.inventory.slots_mut().iter_mut().filter_map(Option::take).collect()).unwrap_or_default();
    ctx.effects.extend(stored.into_iter().filter(|stack| !stack.is_empty()).map(Effect::Drop));
    zombify(ctx);
}

fn time_in_overworld<'a>(ctx: &'a mut MobCtx<'_>) -> Option<&'a mut i32> {
    match ctx.nether.as_mut() {
        Some(NetherCtx::Piglin(piglin)) => Some(&mut piglin.time_in_overworld),
        Some(NetherCtx::Brute(brute)) => Some(&mut brute.time_in_overworld),
        _ => None,
    }
}

pub(super) fn conversion_due(ctx: &mut MobCtx<'_>, sound: &str) -> bool {
    let converting = piglin::converting(ctx.data, &ctx.me.world.levels[ctx.me.level], ctx.me.body.position);
    let peaceful = calcite_ai::CombatView::peaceful(ctx);
    let Some(time) = time_in_overworld(ctx) else {
        return false;
    };
    *time = if converting { *time + 1 } else { 0 };
    if *time <= piglin::CONVERSION_TIME {
        return false;
    }
    if !peaceful {
        make_sound(ctx, sound);
    }
    true
}

pub(super) fn zombify(ctx: &mut MobCtx<'_>) {
    ctx.effects.push(Effect::Convert(Box::new(Conversion { kind: ZOMBIFIED_PIGLIN, keep: true, after: Vec::new(), grown_from: None, finalized: false })));
}
