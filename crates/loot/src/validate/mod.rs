mod conditions;
mod functions;
mod numbers;
mod slots;
mod tables;

use std::cmp::Ordering;
use std::sync::atomic::{AtomicUsize, Ordering as Atomic};

use crate::{EntityTarget, IntProvider, LootCondition, LootData, LootFloat, LootFunction};

use crate::params::{allowed, default_set, shown};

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
    /// Where each path element ends in `path` (ProblemReporter.PathElement boundaries).
    pub element_ends: Vec<usize>,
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
    shown: &'static str,
    visited: Vec<(&'static str, String)>,
    element_ends: Vec<usize>,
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
        let path = format!("{}{element}", self.path);
        let mut element_ends = self.element_ends.clone();
        element_ends.push(path.len());
        Scope { id: next_scope(), path, element_ends, ..self.clone() }
    }

    fn root(path: String, set: &str, visited: Vec<(&'static str, String)>) -> Scope {
        let element_ends = if path.is_empty() { Vec::new() } else { vec![path.len()] };
        Scope { id: next_scope(), path, allowed: allowed(set), shown: shown(set), visited, element_ends }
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
        self.found.problems.push(Problem { path: scope.path.clone(), element_ends: scope.element_ends.clone(), description, error });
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

    /// LootItemCondition.validateConstantConditions (26.4): a condition settled by the context alone is a warning.
    pub fn constant(&mut self, scope: &Scope, value: Option<bool>) {
        if let Some(value) = value {
            self.report(scope, format!("Condition is always {value} in context {}", scope.shown), false);
        }
    }

    pub fn allows(scope: &Scope, params: &[&str]) -> bool {
        params.iter().all(|param| scope.allowed.iter().any(|allowed| allowed == param))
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
        let scope = Scope::root(format!("{{{id}@{registry}}}"), set, vec![(registry, id.to_owned())]);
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

/// A loot command argument (ValidationWrapper, 26.4): a registered element or an inline one.
pub enum CommandPart<'a> {
    Table(&'a crate::LootTable),
    Condition(&'a LootCondition),
    Function(&'a LootFunction),
    Int(&'a IntProvider),
    Float(&'a LootFloat),
    Slot(&'a crate::SlotSource),
}

impl CommandPart<'_> {
    pub fn registry(&self) -> &'static str {
        match self {
            CommandPart::Table(_) => TABLES,
            CommandPart::Condition(_) => PREDICATES,
            CommandPart::Function(_) => MODIFIERS,
            CommandPart::Int(_) => INTS,
            CommandPart::Float(_) => FLOATS,
            CommandPart::Slot(_) => SLOT_SOURCES,
        }
    }
}

/// ValidationWrapper.validate: every problem a loot command argument has in a context set.
pub fn command(data: &LootData, name: Option<&str>, set: &str, part: CommandPart<'_>) -> Vec<Problem> {
    let mut checker = Checker { data, found: Validation::default(), reported: Vec::new() };
    let registry = part.registry();
    let scope = match name {
        Some(id) => Scope::root(format!("{{{id}@{registry}}}"), set, vec![(registry, id.to_owned())]),
        None => Scope::root(String::new(), set, Vec::new()),
    };
    match part {
        CommandPart::Table(table) => tables::table(&mut checker, &scope, table),
        CommandPart::Condition(condition) => conditions::condition(&mut checker, &scope, condition),
        CommandPart::Function(function) => functions::function(&mut checker, &scope, function),
        CommandPart::Int(value) => numbers::int(&mut checker, &scope, value),
        CommandPart::Float(value) => numbers::float(&mut checker, &scope, value),
        CommandPart::Slot(source) => slots::source(&mut checker, &scope, source),
    }
    checker.found.problems
}

/// ProblemReporter.Collector.getReport: problems grouped by path in HashMultimap order (a HashMap expecting 12
/// keys), each group's distinct problems errors first, joined by "; ".
pub fn flat_report(problems: &[Problem]) -> String {
    let mut grouped: Vec<(&str, Vec<&Problem>)> = Vec::new();
    for problem in problems {
        match grouped.iter_mut().find(|(path, _)| *path == problem.path) {
            Some((_, known)) if known.iter().any(|seen| seen.description == problem.description && seen.error == problem.error) => {}
            Some((_, known)) => known.push(problem),
            None => grouped.push((&problem.path, vec![problem])),
        }
    }
    for (_, known) in &mut grouped {
        known.sort_by_key(|problem| !problem.error);
    }
    let hashes: Vec<i32> = grouped.iter().map(|(path, _)| calcite_java::string_hash(path)).collect();
    let capacity = calcite_java::grown_capacity(32, grouped.len());
    calcite_java::hash_map_order_in(&hashes, capacity)
        .into_iter()
        .map(|index| {
            let (path, known) = &grouped[index];
            format!(" at {path}: {}", known.iter().map(|problem| problem.with_level()).collect::<Vec<_>>().join("; "))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[derive(Default)]
struct ReportNode {
    element: String,
    /// Each problem's error flag and descriptionWithLevel.
    problems: Vec<(bool, String)>,
    children: Vec<ReportNode>,
}

impl ReportNode {
    fn child(&mut self, element: &str) -> &mut ReportNode {
        let index = match self.children.iter().position(|child| child.element == element) {
            Some(index) => index,
            None => {
                self.children.push(ReportNode { element: element.to_owned(), ..ReportNode::default() });
                self.children.len() - 1
            }
        };
        &mut self.children[index]
    }

    /// ProblemTreeNode.getLines: children, then errors, then warnings.
    fn lines(&self) -> Vec<String> {
        match (self.problems.len(), self.children.len()) {
            (0, 0) => Vec::new(),
            (0, 1) => {
                let mut lines = self.children[0].lines();
                lines[0] = format!("{}{}", self.element, lines[0]);
                lines
            }
            (1, 0) => vec![format!("{}: {}", self.element, self.problems[0].1)],
            _ => {
                let mut lines = vec![format!("{}:", self.element)];
                lines.extend(self.children.iter().flat_map(ReportNode::lines).map(|line| format!("  {line}")));
                for errors in [true, false] {
                    lines.extend(self.problems.iter().filter(|(error, _)| *error == errors).map(|(_, problem)| format!("  {problem}")));
                }
                lines
            }
        }
    }
}

/// ProblemReporter.Collector.getTreeReport under an empty root.
pub fn tree_report(problems: &[&Problem]) -> String {
    let mut root = ReportNode::default();
    for problem in problems {
        let mut node = &mut root;
        let mut start = 0;
        for &end in &problem.element_ends {
            node = node.child(&problem.path[start..end]);
            start = end;
        }
        node.problems.push((problem.error, problem.with_level()));
    }
    root.lines().join("\n")
}

pub fn parts(data: &LootData, set: &str, parts: &[(&str, Part<'_>)]) -> Vec<Problem> {
    let mut checker = Checker { data, found: Validation::default(), reported: Vec::new() };
    for (path, part) in parts {
        let scope = Scope::root((*path).to_owned(), set, Vec::new());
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
        let scope = Scope::root(field.path.clone(), field.set, Vec::new());
        match field.entered {
            true => conditions::condition(&mut checker, &scope, field.condition),
            false => conditions::value(&mut checker, &scope, field.condition),
        }
    }
    checker.found.problems
}

#[cfg(test)]
mod tests {
    use super::{Problem, tree_report};

    fn problem(elements: &[&str], description: &str) -> Problem {
        let mut path = String::new();
        let mut element_ends = Vec::new();
        for element in elements {
            path.push_str(element);
            element_ends.push(path.len());
        }
        Problem { path, element_ends, description: description.to_owned(), error: true }
    }

    #[test]
    fn tree_report_matches_vanilla() {
        let attacker = "Parameters [<parameter minecraft:attacking_entity>] are not provided in this context";
        let tool = "Parameters [<parameter minecraft:tool>] are not provided in this context";
        let root = "{edits:contents@minecraft:loot_table}";
        let first = [root, ".pools[4]", ".entries[0]", ".modifier", ".functions"];
        let second = [root, ".pools[5]", ".entries[0]", ".modifier", ".functions", "[2]"];
        let problems = [
            problem(&[&first[..], &["[0]"]].concat(), attacker),
            problem(&[&first[..], &["[0]"]].concat(), attacker),
            problem(&[&first[..], &["[2]"]].concat(), attacker),
            problem(&[&first[..], &["[2]"]].concat(), attacker),
            problem(&second, tool),
            problem(&second, tool),
        ];
        let expected = [
            "{edits:contents@minecraft:loot_table}:",
            "  .pools[4].entries[0].modifier.functions:",
            "    [0]:",
            &format!("      [Error] {attacker}"),
            &format!("      [Error] {attacker}"),
            "    [2]:",
            &format!("      [Error] {attacker}"),
            &format!("      [Error] {attacker}"),
            "  .pools[5].entries[0].modifier.functions[2]:",
            &format!("    [Error] {tool}"),
            &format!("    [Error] {tool}"),
        ]
        .join("\n");
        assert_eq!(tree_report(&problems.iter().collect::<Vec<_>>()), expected);
    }
}
