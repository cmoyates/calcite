use calcite_codec::DataResult;
use calcite_java::json::JsonElement;
use calcite_java::{hash_map_order, string_hash};
use calcite_nbt::Tag;

use super::context_numbers::{FLOAT_TYPED, INT_TYPED};
use super::loot_conditions::CONDITION;
use crate::decode::{Decoding, decode};
use crate::encode::encode;
use crate::schema::{Custom, Schema};
use crate::value::Value;

pub const ENCHANTED_DAMAGE: &[&str] = &["this_entity", "enchantment_level", "origin", "damage_source", "direct_attacking_entity", "attacking_entity"];
pub const ENCHANTED_ITEM: &[&str] = &["tool", "enchantment_level"];
pub const ENCHANTED_LOCATION: &[&str] = &["this_entity", "enchantment_level", "origin", "enchantment_active"];
pub const ENCHANTED_ENTITY: &[&str] = &["this_entity", "enchantment_level", "origin"];
pub const HIT_BLOCK: &[&str] = &["this_entity", "enchantment_level", "origin", "block_state"];

pub struct ConditionalList {
    pub inner: &'static Schema,
    pub element: &'static Schema,
    pub allowed: &'static [&'static str],
}

impl Custom for ConditionalList {
    fn decode<'a>(&self, decoding: &Decoding, input: &'a JsonElement) -> DataResult<'a, Value> {
        let requirements = self.element.field_index("requirements").expect("a conditional effect has requirements");
        let allowed = self.allowed;
        decode(decoding, self.inner, input).flat_map(move |value| {
            let mut checker = Checker { allowed, problems: Vec::new() };
            for (index, effect) in value.items().iter().enumerate() {
                if let Some(requirement) = effect.field(requirements) {
                    checker.held(&format!("[{index}].requirements"), requirement, Checker::condition);
                }
            }
            match checker.report() {
                None => DataResult::Success(value),
                Some(report) => DataResult::error(move || format!("Validation error: {report}")),
            }
        })
    }

    fn encode(&self, value: &Value) -> Tag {
        encode(self.inner, value)
    }
}

struct Checker {
    allowed: &'static [&'static str],
    problems: Vec<(String, Vec<String>)>,
}

fn target_param(target: &str) -> &'static str {
    match target {
        "this" => "this_entity",
        "attacker" => "attacking_entity",
        "direct_attacker" => "direct_attacking_entity",
        "attacking_player" => "last_damage_player",
        "target_entity" => "target_entity",
        _ => "interacting_entity",
    }
}

fn positional(attribute: &Value) -> bool {
    calcite_data::environment_attribute(attribute.text()).is_some_and(|data| data.positional)
}

impl Checker {
    fn report(&self) -> Option<String> {
        if self.problems.is_empty() {
            return None;
        }
        let hashes: Vec<i32> = self.problems.iter().map(|(path, _)| string_hash(path)).collect();
        let lines: Vec<String> =
            hash_map_order(&hashes).into_iter().map(|index| format!(" at {}: {}", self.problems[index].0, self.problems[index].1.join("; "))).collect();
        Some(lines.join("\n"))
    }

    fn problem(&mut self, path: &str, description: String) {
        match self.problems.iter_mut().find(|(known, _)| known == path) {
            Some((_, descriptions)) if descriptions.contains(&description) => {}
            Some((_, descriptions)) => descriptions.push(description),
            None => self.problems.push((path.to_owned(), vec![description])),
        }
    }

    fn uses(&mut self, path: &str, params: &[&str]) {
        let missing: Vec<String> = params.iter().filter(|param| !self.allowed.contains(param)).map(|param| format!("<parameter minecraft:{param}>")).collect();
        if !missing.is_empty() {
            // ParametersNotProvidedProblem is a ProblemReporter.Error: descriptionWithLevel prefixes "[Error] ".
            self.problem(path, format!("[Error] Parameters [{}] are not provided in this context", missing.join(", ")));
        }
    }

    fn held(&mut self, path: &str, holder: &Value, validate: fn(&mut Checker, &str, &Value)) {
        if let Value::Inline(direct) = holder {
            validate(self, path, direct);
        }
    }

    /// MinBoundsProblem is a Warning in 26.4, and validatorForContext collects only errors: a short list never fails.
    fn set(&mut self, path: &str, set: &Value, validate: fn(&mut Checker, &str, &Value)) {
        let Value::List(items) = set else {
            return;
        };
        for (index, item) in items.iter().enumerate() {
            self.held(&format!("{path}[{index}]"), item, validate);
        }
    }

    fn range(&mut self, path: &str, range: &Value, number: fn(&mut Checker, &str, &Value)) {
        match range {
            Value::First(point) => self.held(path, point, number),
            Value::Second(line) => {
                for (index, name) in ["min", "max"].into_iter().enumerate() {
                    if let Some(bound) = line.field(index) {
                        self.held(&format!("{path}.{name}"), bound, number);
                    }
                }
            }
            _ => {}
        }
    }

    /// LootItemCondition.validate (26.4): conditions report no missing parameters (that became a constant-value
    /// warning, which never fails a decode); only their nested parts are checked.
    fn condition(&mut self, path: &str, value: &Value) {
        let (index, body) = value.case();
        let kind = CONDITION.case_name(index);
        let child = |name: &str| format!("{path}.{name}");
        match kind {
            "minecraft:inverted" => self.held(&child("term"), body.at(0), Checker::condition),
            "minecraft:any_of" | "minecraft:all_of" => self.set(&child("terms"), body.at(0), Checker::condition),
            "minecraft:entity_scores" => {
                if let Value::Map(scores) = body.at(0) {
                    for (name, range) in scores {
                        self.range(&format!("{path}.scores[{}]", name.text()), range, Checker::int);
                    }
                }
            }
            "minecraft:time_check" => self.range(&child("value"), body.at(2), Checker::int),
            "minecraft:int_value_check" => {
                self.held(&child("value"), body.at(0), Checker::int);
                self.range(&child("range"), body.at(1), Checker::int);
            }
            "minecraft:float_value_check" => {
                self.held(&child("value"), body.at(0), Checker::float);
                self.range(&child("range"), body.at(1), Checker::float);
            }
            _ => {}
        }
    }

    fn int(&mut self, path: &str, value: &Value) {
        self.number(path, value, &INT_TYPED, Checker::int, Checker::float);
    }

    fn float(&mut self, path: &str, value: &Value) {
        self.number(path, value, &FLOAT_TYPED, Checker::float, Checker::int);
    }

    fn number(&mut self, path: &str, value: &Value, typed: &'static Schema, same: fn(&mut Checker, &str, &Value), other: fn(&mut Checker, &str, &Value)) {
        let Value::Case(index, body) = value else {
            return;
        };
        let child = |name: &str| format!("{path}.{name}");
        match typed.case_name(*index) {
            "minecraft:from_int" | "minecraft:from_float" => self.held(&child("input"), body.at(0), other),
            "minecraft:abs" | "minecraft:ceil" | "minecraft:cos" | "minecraft:floor" | "minecraft:negate" | "minecraft:round" | "minecraft:sin" | "minecraft:sqrt"
            | "minecraft:truncate" => self.held(&child("input"), body.at(0), same),
            "minecraft:avg" | "minecraft:length" | "minecraft:max" | "minecraft:min" | "minecraft:mul" | "minecraft:add" => self.set(&child("inputs"), body.at(0), same),
            "minecraft:sub" | "minecraft:mod" | "minecraft:div" | "minecraft:floor_mod" | "minecraft:floor_div" => {
                self.held(&child("left"), body.at(0), same);
                self.held(&child("right"), body.at(1), same);
            }
            "minecraft:pow" => {
                self.held(&child("base"), body.at(0), same);
                self.held(&child("exponent"), body.at(1), same);
            }
            "minecraft:uniform" => {
                self.held(&child("min"), body.at(0), same);
                self.held(&child("max"), body.at(1), same);
            }
            "minecraft:binomial" => {
                self.held(&child("n"), body.at(0), same);
                self.held(&child("p"), body.at(1), other);
            }
            "minecraft:conditional" => {
                self.held(&child("condition"), body.at(0), Checker::condition);
                self.held(&child("on_true"), body.at(1), same);
                self.held(&child("on_false"), body.at(2), same);
            }
            "minecraft:number_dispatcher" => {
                for (case, entry) in body.at(0).items().iter().enumerate() {
                    self.held(&format!("{path}.cases[{case}].condition"), entry.at(0), Checker::condition);
                    self.held(&format!("{path}.cases[{case}].value"), entry.at(1), same);
                }
                self.held(&child("default"), body.at(1), same);
            }
            "minecraft:weighted_list" => {
                for (entry, weighted) in body.at(0).items().iter().enumerate() {
                    self.held(&format!("{path}.distribution[{entry}]"), weighted.at(0), same);
                }
            }
            "minecraft:storage" => self.held(&child("fallback"), body.at(2), same),
            "minecraft:score" => {
                if let Value::String(target) = body.at(0) {
                    self.uses(&child("target"), &[target_param(target)]);
                }
                self.held(&child("fallback"), body.at(2), same);
            }
            "minecraft:enchantment_level" => self.uses(path, &["enchantment_level"]),
            "minecraft:environment_attribute" if positional(body.at(0)) => self.uses(path, &["origin"]),
            _ => {}
        }
    }
}
