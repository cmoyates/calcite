mod conditions;
mod functions;
mod numbers;
mod slots;
mod tables;

use std::cmp::Ordering;
use std::sync::atomic::{AtomicUsize, Ordering as Atomic};

use crate::{EntityTarget, IntProvider, LootCondition, LootData, LootFloat, LootFunction};

use crate::params::{allowed, default_set};

pub const PREDICATES: &str = "minecraft:predicate";
pub const MODIFIERS: &str = "minecraft:item_modifier";
pub const TABLES: &str = "minecraft:loot_table";
pub const SLOT_SOURCES: &str = "minecraft:slot_source";
pub const INTS: &str = "minecraft:context_int_provider";
pub const FLOATS: &str = "minecraft:context_float_provider";

pub const ORIGIN: &str = "origin";
pub const THIS_ENTITY: &str = "this_entity";
pub const TOOL: &str = "tool";
pub const BLOCK_STATE: &str = "block_state";
pub const BLOCK_ENTITY: &str = "block_entity";
pub const EXPLOSION_RADIUS: &str = "explosion_radius";
pub const DAMAGE_SOURCE: &str = "damage_source";
pub const LAST_DAMAGE_PLAYER: &str = "last_damage_player";
pub const ATTACKING_ENTITY: &str = "attacking_entity";
pub const ENCHANTMENT_ACTIVE: &str = "enchantment_active";
pub const ENCHANTMENT_LEVEL: &str = "enchantment_level";
pub const ADDITIONAL_COST: &str = "additional_cost_component_allowed";

pub struct Problem {
    pub path: String,
    pub description: String,
    /// ProblemReporter.Problem.isError (26.4): missing parameters and recursion; the rest are warnings.
    pub error: bool,
}

impl Problem {
    /// ProblemReporter.Problem.descriptionWithLevel.
    pub fn with_level(&self) -> String {
        format!("{}{}", if self.error { "[Error] " } else { "[Warning] " }, self.description)
    }
}

#[derive(Default)]
pub struct Validation {
    pub problems: Vec<Problem>,
    pub fatal: bool,
}

pub struct Field<'a> {
    pub path: String,
    pub set: &'static str,
    pub condition: &'a LootCondition,
    pub entered: bool,
}

pub enum Part<'a> {
    Condition(&'a LootCondition),
    Function(&'a LootFunction),
    Int(&'a IntProvider),
    Float(&'a LootFloat),
}

pub(crate) struct Checker<'d> {
    data: &'d LootData,
    found: Validation,
    reported: Vec<(usize, String)>,
}

#[derive(Clone)]
pub(crate) struct Scope {
    id: usize,
    path: String,
    allowed: &'static [String],
    visited: Vec<(&'static str, String)>,
}

impl Scope {
    pub fn field(&self, name: &str) -> Scope {
        self.child(format!(".{name}"))
    }

    pub fn indexed(&self, name: &str, index: usize) -> Scope {
        self.child(format!(".{name}[{index}]"))
    }

    pub fn index(&self, index: usize) -> Scope {
        self.child(format!("[{index}]"))
    }

    pub fn keyed(&self, name: &str, key: &str) -> Scope {
        self.child(format!(".{name}[{key}]"))
    }

    fn child(&self, element: String) -> Scope {
        Scope { id: next_scope(), path: format!("{}{element}", self.path), ..self.clone() }
    }
}

static SCOPES: AtomicUsize = AtomicUsize::new(0);

fn next_scope() -> usize {
    SCOPES.fetch_add(1, Atomic::Relaxed)
}

pub fn target_param(target: EntityTarget) -> &'static str {
    match target {
        EntityTarget::This => THIS_ENTITY,
        EntityTarget::Attacker => ATTACKING_ENTITY,
        EntityTarget::DirectAttacker => "direct_attacking_entity",
        EntityTarget::AttackingPlayer => LAST_DAMAGE_PLAYER,
        EntityTarget::TargetEntity => "target_entity",
        EntityTarget::InteractingEntity => "interacting_entity",
    }
}

impl Checker<'_> {
    pub fn report(&mut self, scope: &Scope, description: String, fatal: bool) {
        self.report_problem(scope, description, fatal, fatal);
    }

    fn report_problem(&mut self, scope: &Scope, description: String, fatal: bool, error: bool) {
        if self.reported.iter().any(|(id, known)| *id == scope.id && *known == description) {
            return;
        }
        self.reported.push((scope.id, description.clone()));
        self.found.problems.push(Problem { path: scope.path.clone(), description, error });
        self.found.fatal |= fatal;
    }

    pub fn uses(&mut self, scope: &Scope, params: &[&str]) {
        let missing: Vec<String> = params
            .iter()
            .filter(|param| !scope.allowed.iter().any(|allowed| allowed == *param))
            .map(|param| format!("<parameter minecraft:{param}>"))
            .collect();
        if !missing.is_empty() {
            self.report_problem(scope, format!("Parameters [{}] are not provided in this context", missing.join(", ")), false, true);
        }
    }

    pub fn at_least(&mut self, scope: &Scope, count: usize, min: usize) {
        if count < min {
            self.report(scope, format!("List must contain at least {min} element(s)"), false);
        }
    }

    pub fn reference(&mut self, scope: &Scope, registry: &'static str, id: &str, validate: impl FnOnce(&mut Checker<'_>, &Scope)) {
        if scope.visited.iter().any(|(known, element)| *known == registry && element == id) {
            self.report(scope, format!("{id} of type {registry} is recursively called"), true);
            return;
        }
        let mut entered = scope.child(format!("->{{{id}@{registry}}}"));
        entered.visited.push((registry, id.to_owned()));
        validate(self, &entered);
    }

    fn root(&mut self, registry: &'static str, id: &str, set: &str, validate: impl FnOnce(&mut Checker<'_>, &Scope)) {
        let scope = Scope { id: next_scope(), path: format!("{{{id}@{registry}}}"), allowed: allowed(set), visited: vec![(registry, id.to_owned())] };
        validate(self, &scope);
    }
}

fn identifier_order(left: &str, right: &str) -> Ordering {
    let split = |id: &str| match id.split_once(':') {
        Some((namespace, path)) => (path.to_owned(), namespace.to_owned()),
        None => (id.to_owned(), String::new()),
    };
    split(left).cmp(&split(right))
}

fn sorted<T>(entries: &[T], name: impl Fn(&T) -> &str) -> Vec<&T> {
    let mut sorted: Vec<&T> = entries.iter().collect();
    sorted.sort_by(|left, right| identifier_order(name(left), name(right)));
    sorted
}

pub fn validate(data: &LootData) -> Validation {
    let mut checker = Checker { data, found: Validation::default(), reported: Vec::new() };
    let generic = default_set();
    for (id, condition) in sorted(&data.predicates, |entry| &entry.0) {
        checker.root(PREDICATES, id, generic, |checker, scope| conditions::condition(checker, scope, condition));
    }
    for (id, function) in sorted(&data.modifiers, |entry| &entry.0) {
        checker.root(MODIFIERS, id, generic, |checker, scope| functions::function(checker, scope, function));
    }
    for (id, source) in sorted(&data.slot_sources, |entry| &entry.0) {
        checker.root(SLOT_SOURCES, id, generic, |checker, scope| slots::source(checker, scope, source));
    }
    for table in sorted(&data.tables, |table| &table.name) {
        checker.root(TABLES, &table.name, &table.params, |checker, scope| tables::table(checker, scope, table));
    }
    for (id, value) in sorted(&data.floats, |entry| &entry.0) {
        checker.root(FLOATS, id, generic, |checker, scope| numbers::float(checker, scope, value));
    }
    for (id, value) in sorted(&data.ints, |entry| &entry.0) {
        checker.root(INTS, id, generic, |checker, scope| numbers::int(checker, scope, value));
    }
    checker.found
}

pub fn parts(data: &LootData, set: &str, parts: &[(&str, Part<'_>)]) -> Vec<Problem> {
    let mut checker = Checker { data, found: Validation::default(), reported: Vec::new() };
    for (path, part) in parts {
        let scope = Scope { id: next_scope(), path: (*path).to_owned(), allowed: allowed(set), visited: Vec::new() };
        match part {
            Part::Condition(condition) => conditions::value(&mut checker, &scope, condition),
            Part::Function(function) => functions::function(&mut checker, &scope, function),
            Part::Int(value) => numbers::int(&mut checker, &scope, value),
            Part::Float(value) => numbers::float(&mut checker, &scope, value),
        }
    }
    checker.found.problems
}

pub fn fields(data: &LootData, fields: &[Field<'_>]) -> Vec<Problem> {
    let mut checker = Checker { data, found: Validation::default(), reported: Vec::new() };
    for field in fields {
        let scope = Scope { id: next_scope(), path: field.path.clone(), allowed: allowed(field.set), visited: Vec::new() };
        match field.entered {
            true => conditions::condition(&mut checker, &scope, field.condition),
            false => conditions::value(&mut checker, &scope, field.condition),
        }
    }
    checker.found.problems
}
