use super::ranged::{RangedAttackGoal, RangedAttackMob};
use crate::combat::CombatView;
use crate::flags::Flags;
use crate::selector::Goal;

/// RangedZombie.MELEE_MODE_DISTANCE_SQR: while ranged, keep throwing until this close.
const MELEE_MODE_DISTANCE_SQR: f32 = 9.0;
/// RangedZombie.RANGED_MODE_DISTANCE_SQR: while in melee, start throwing from this far.
const RANGED_MODE_DISTANCE_SQR: f32 = 25.0;

/// RangedZombie (26.4): the mob side of a zombie that throws its held projectile.
pub trait RangedZombieView: CombatView + RangedAttackMob {
    /// The main hand holds getRangedWeaponType.
    fn holds_ranged_weapon(&self) -> bool;

    fn max_ranged_attack_distance(&self) -> f32;

    /// The difficulty-scaled attack interval bounds, read each tick.
    fn ranged_attack_intervals(&self) -> (i32, i32);

    /// The navigation's path, or a fresh one to the target (reach 0), ends at the target's block without reaching it.
    fn target_unreachable(&mut self, target: i32) -> bool;
}

/// RangedZombie.RangedZombieRangedAttackGoal, without weapon charging (the frostbite never charges).
pub struct RangedZombieRangedAttackGoal {
    ranged: RangedAttackGoal,
    ranged_mode: bool,
}

impl RangedZombieRangedAttackGoal {
    pub fn new(speed_modifier: f64, (interval_min, interval_max): (i32, i32), attack_radius: f32, stop_when_in_range: bool) -> RangedZombieRangedAttackGoal {
        let ranged = RangedAttackGoal::between(speed_modifier, interval_min, interval_max, attack_radius);
        let ranged = if stop_when_in_range { ranged } else { ranged.moving_in_range() };
        RangedZombieRangedAttackGoal { ranged, ranged_mode: false }
    }

    /// RangedZombie.shouldDoRangedAttack.
    fn should_do_ranged_attack<C: RangedZombieView>(&self, mob: &mut C) -> bool {
        if !mob.holds_ranged_weapon() {
            return false;
        }
        let Some((id, position)) = mob.target().and_then(|id| mob.combatant(id)).filter(|target| target.glimpse.alive).map(|target| (target.glimpse.id, target.glimpse.position)) else {
            return false;
        };
        let distance = mob.distance_to_sqr(position);
        let max_range = mob.max_ranged_attack_distance();
        if distance > f64::from(max_range * max_range) {
            return false;
        }
        let threshold = if self.ranged_mode { MELEE_MODE_DISTANCE_SQR } else { RANGED_MODE_DISTANCE_SQR };
        if distance >= f64::from(threshold) {
            return true;
        }
        if mob.within_melee_range(id) {
            return false;
        }
        mob.target_unreachable(id)
    }
}

impl<C: RangedZombieView> Goal<C> for RangedZombieRangedAttackGoal {
    fn flags(&self) -> Flags {
        Goal::<C>::flags(&self.ranged)
    }

    fn can_use(&mut self, mob: &mut C) -> bool {
        Goal::<C>::can_use(&mut self.ranged, mob) && self.should_do_ranged_attack(mob)
    }

    fn can_continue_to_use(&mut self, mob: &mut C) -> bool {
        (self.can_use(mob) || self.ranged.target_alive(mob) && !mob.navigation_done()) && self.should_do_ranged_attack(mob)
    }

    fn start(&mut self, mob: &mut C) {
        Goal::<C>::start(&mut self.ranged, mob);
        mob.set_aggressive(true);
        self.ranged_mode = true;
    }

    fn stop(&mut self, mob: &mut C) {
        Goal::<C>::stop(&mut self.ranged, mob);
        mob.set_aggressive(false);
        self.ranged_mode = false;
    }

    fn requires_update_every_tick(&self) -> bool {
        true
    }

    fn tick(&mut self, mob: &mut C) {
        self.ranged.set_attack_intervals(mob.ranged_attack_intervals());
        Goal::<C>::tick(&mut self.ranged, mob);
    }
}
