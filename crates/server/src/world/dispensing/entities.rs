use calcite_items::ItemStack;

use super::super::Level;
use super::super::interaction::Effect;
use super::behaviors::{Cue, Done, Outcome};
use super::{Dispensed, Source};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    Equip,
    Shear,
    Place,
    Registered,
    Swallow,
    Tnt,
    Ignite,
}

pub struct EntityDispense {
    pub source: Source,
    pub stack: ItemStack,
    pub reach: Reach,
}

impl Level {
    pub(super) fn defer_to_entities(&mut self, source: Source, stack: ItemStack, reach: Reach) -> Dispensed {
        self.queue_effect(Effect::Dispense(Box::new(EntityDispense { source, stack, reach })));
        Dispensed::Deferred
    }

    pub fn finish_dispense(&mut self, source: Source, kept: ItemStack, success: bool) {
        self.dispensed(source, success);
        self.store_dispensed(source, kept);
    }

    pub fn finish_dispense_cued(&mut self, source: Source, kept: ItemStack, cue: Cue) {
        self.dispense_ended(source, Outcome::Success(Some(cue)));
        self.store_dispensed(source, kept);
    }

    fn finish_done(&mut self, source: Source, done: Done) {
        self.dispense_ended(source, done.outcome);
        self.store_dispensed(source, done.kept);
    }

    /// IgniteDispenseBehavior after a sulfur cube primed: wear, then the flint sound.
    pub fn finish_ignite(&mut self, source: Source, stack: ItemStack) {
        let done = self.wear_igniter(source, stack);
        self.finish_done(source, done);
    }

    /// SpawnTNTDispenseBehavior, once no sulfur cube took the tnt.
    pub fn finish_tnt(&mut self, source: Source, stack: ItemStack, tnt_explodes: bool) {
        let done = if tnt_explodes { self.dispense_tnt(source, stack) } else { Done::failed(stack) };
        self.finish_done(source, done);
    }

    pub fn spit_and_finish(&mut self, source: Source, stack: ItemStack) {
        let kept = self.spit(source, stack);
        self.finish_dispense(source, kept, true);
    }

    pub fn dispense_unreached(&mut self, request: EntityDispense) {
        match request.reach {
            Reach::Equip | Reach::Swallow => self.spit_and_finish(request.source, request.stack),
            Reach::Shear => self.finish_dispense(request.source, request.stack, false),
            Reach::Ignite => {
                let done = self.dispense_flint_and_steel(request.source, request.stack);
                self.finish_done(request.source, done);
            }
            Reach::Tnt | Reach::Place | Reach::Registered => {}
        }
    }
}

impl Level {
    /// place_boat / place_minecart failed: drop_item, the list's next behavior.
    pub fn dispense_boat_fallback(&mut self, source: Source, stack: ItemStack) {
        self.spit_and_finish(source, stack);
    }
}
