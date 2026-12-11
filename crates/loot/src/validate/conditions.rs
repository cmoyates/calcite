use crate::{LootCondition, RangeTest};

use super::numbers::{float, int};
use super::{
    BLOCK_ENTITY, BLOCK_STATE, Checker, DAMAGE_SOURCE, ENCHANTMENT_ACTIVE, EXPLOSION_RADIUS, LAST_DAMAGE_PLAYER, ORIGIN, PREDICATES, Scope, THIS_ENTITY,
    TOOL, target_param,
};

/// LootItemCondition.validate (26.4): conditions no longer check their context parameters (constant() settles those),
/// only their nested parts.
pub fn condition(checker: &mut Checker<'_>, scope: &Scope, condition: &LootCondition) {
    match condition {
        LootCondition::AllOf(terms) | LootCondition::AnyOf(terms) => {
            let terms_scope = scope.field("terms");
            for (index, term) in terms.iter().enumerate() {
                self::condition(checker, &terms_scope.index(index), term);
            }
        }
        LootCondition::Inverted(term) => self::condition(checker, &scope.field("term"), term),
        LootCondition::Reference(id) => predicate(checker, scope, id),
        LootCondition::IntValue { value, range } => {
            int(checker, &scope.field("value"), value);
            bounds(checker, &scope.field("range"), range, int);
        }
        LootCondition::FloatValue { value, range } => {
            float(checker, &scope.field("value"), value);
            bounds(checker, &scope.field("range"), range, float);
        }
        LootCondition::EntityScores { scores, .. } => {
            for (name, range) in scores {
                bounds(checker, &scope.keyed("scores", name), range, int);
            }
        }
        LootCondition::TimeCheck { range, .. } => bounds(checker, &scope.field("value"), range, int),
        LootCondition::SurvivesExplosion
        | LootCondition::MatchBlock(_)
        | LootCondition::TableBonus { .. }
        | LootCondition::MatchTool(_)
        | LootCondition::RandomChance(_)
        | LootCondition::Weather { .. }
        | LootCondition::Location { .. }
        | LootCondition::EntityPresent
        | LootCondition::KilledByPlayer
        | LootCondition::Entity { .. }
        | LootCondition::EntityUnchecked(_)
        | LootCondition::DamageSource(_)
        | LootCondition::RandomChanceWithEnchantedBonus { .. }
        | LootCondition::EnchantmentActive(_)
        | LootCondition::EnvironmentAttribute { .. } => {}
    }
}

/// LootItemCondition.constantValue (26.4): Some when the context alone decides the condition. A ContextUser missing a
/// required parameter is always false; references are followed, a cycle being undecided.
fn constant(checker: &Checker<'_>, scope: &Scope, condition: &LootCondition, stack: &mut Vec<*const LootCondition>) -> Option<bool> {
    let needs = |params: &[&str]| if Checker::allows(scope, params) { None } else { Some(false) };
    let nested = |term: &LootCondition, stack: &mut Vec<*const LootCondition>| {
        let pointer: *const LootCondition = term;
        if stack.contains(&pointer) {
            return Err(());
        }
        stack.push(pointer);
        let value = constant(checker, scope, term, stack);
        stack.pop();
        Ok(value)
    };
    match condition {
        LootCondition::SurvivesExplosion => (!Checker::allows(scope, &[EXPLOSION_RADIUS])).then_some(true),
        LootCondition::MatchBlock(block) if block.nbt.is_some() => needs(&[BLOCK_STATE, BLOCK_ENTITY]),
        LootCondition::MatchBlock(_) => needs(&[BLOCK_STATE]),
        LootCondition::AllOf(terms) => {
            let mut result = Some(true);
            for term in terms {
                result = and(result, nested(term, stack).ok()?);
            }
            result
        }
        LootCondition::AnyOf(terms) => {
            let mut result = Some(false);
            for term in terms {
                result = or(result, nested(term, stack).ok()?);
            }
            result
        }
        LootCondition::Inverted(term) => nested(term, stack).ok()?.map(|value| !value),
        LootCondition::MatchTool(_) => needs(&[TOOL]),
        LootCondition::Location { .. } => needs(&[ORIGIN]),
        LootCondition::EntityPresent => needs(&[THIS_ENTITY]),
        LootCondition::KilledByPlayer => needs(&[LAST_DAMAGE_PLAYER]),
        LootCondition::Entity { target, .. } | LootCondition::EntityUnchecked(target) => needs(&[target_param(*target)]),
        LootCondition::EntityScores { target, .. } => needs(&[target_param(*target)]),
        LootCondition::DamageSource(_) => needs(&[ORIGIN, DAMAGE_SOURCE]),
        LootCondition::EnchantmentActive(_) => needs(&[ENCHANTMENT_ACTIVE]),
        LootCondition::EnvironmentAttribute { attribute, .. } => {
            if calcite_data::environment_attributes()[*attribute].positional { needs(&[ORIGIN]) } else { None }
        }
        LootCondition::Reference(id) => {
            let data = checker.data;
            let (_, found) = data.predicates.iter().find(|(name, _)| **name == **id)?;
            nested(found, stack).ok()?
        }
        LootCondition::TableBonus { .. }
        | LootCondition::RandomChance(_)
        | LootCondition::Weather { .. }
        | LootCondition::RandomChanceWithEnchantedBonus { .. }
        | LootCondition::IntValue { .. }
        | LootCondition::FloatValue { .. }
        | LootCondition::TimeCheck { .. } => None,
    }
}

/// TriBool.and.
fn and(left: Option<bool>, right: Option<bool>) -> Option<bool> {
    match (left, right) {
        (Some(left), Some(right)) => Some(left && right),
        _ if left == Some(false) || right == Some(false) => Some(false),
        _ => None,
    }
}

/// TriBool.or.
fn or(left: Option<bool>, right: Option<bool>) -> Option<bool> {
    match (left, right) {
        (Some(left), Some(right)) => Some(left || right),
        _ if left == Some(true) || right == Some(true) => Some(true),
        _ => None,
    }
}

/// LootItemCondition.validateConstantConditions: the warning lands on the condition's owner, not its field.
pub fn validate_constant(checker: &mut Checker<'_>, scope: &Scope, found: &LootCondition) -> Option<bool> {
    let pointer: *const LootCondition = found;
    let value = constant(checker, scope, found, &mut vec![pointer]);
    checker.constant(scope, value);
    value
}

/// Validatable.validateIfConditionCanPass: validates an optional condition; false when it can never pass.
pub fn can_pass(checker: &mut Checker<'_>, scope: &Scope, found: Option<&LootCondition>) -> bool {
    let Some(found) = found else {
        return true;
    };
    condition(checker, &scope.field("condition"), found);
    validate_constant(checker, scope, found) != Some(false)
}

pub fn value(checker: &mut Checker<'_>, scope: &Scope, found: &LootCondition) {
    match found {
        LootCondition::Reference(id) => named(checker, scope, id),
        direct => condition(checker, scope, direct),
    }
}

fn predicate(checker: &mut Checker<'_>, scope: &Scope, id: &str) {
    checker.reference(scope, PREDICATES, id, |checker, scope| named(checker, scope, id));
}

fn named(checker: &mut Checker<'_>, scope: &Scope, id: &str) {
    let data = checker.data;
    if let Some((_, found)) = data.predicates.iter().find(|(name, _)| &**name == id) {
        condition(checker, scope, found);
    }
}

fn bounds<T>(checker: &mut Checker<'_>, scope: &Scope, range: &RangeTest<T>, validate: fn(&mut Checker<'_>, &Scope, &T)) {
    match range {
        RangeTest::Point(value) => validate(checker, scope, value),
        RangeTest::Line { min, max } => {
            if let Some(min) = min {
                validate(checker, &scope.field("min"), min);
            }
            if let Some(max) = max {
                validate(checker, &scope.field("max"), max);
            }
        }
    }
}
