use std::fmt;
use std::ops::Deref;
use std::sync::Arc;

use calcite_brigadier::StringReader;
use calcite_loot::decode::LootDecoder;
use calcite_loot::{IntProvider, Loot, LootCondition, LootFloat, LootFunction, LootTable, SharedText};

use super::super::message::{CommandError, failure};
use crate::log;
use super::resource_or_id::{ResourceOrId, parse_decoded};

const PREDICATES: &str = "minecraft:predicate";

pub const PREDICATE_SET: &str = "minecraft:command_predicate";
pub const MODIFIER_SET: &str = "minecraft:command_modifier";
pub const SLOT_SOURCE_SET: &str = "minecraft:command_slot_source";

/// LootCommand: `loot ... fish <loot_table>` reads a fishing table, `loot ... loot <loot_table>` a chest one.
pub fn table_set(path: &str) -> &'static str {
    match path.contains(" fish ") {
        true => "minecraft:fishing",
        false => "minecraft:chest",
    }
}

/// LootContextSources: the compute context a provider argument hangs under.
pub fn compute_set(path: &str) -> &'static str {
    if path.contains("compute block ") {
        "minecraft:command_compute_position"
    } else if path.contains("compute entity ") {
        "minecraft:command_compute_entity"
    } else {
        "minecraft:command_compute_default"
    }
}

/// How loot arguments are validated while a command is parsed (ValidationWrapper.Provider).
enum Validating {
    /// Suggestions and other lazy parses: not at all.
    Lazy,
    /// Commands run now: each argument as it is read; errors fail it.
    Immediate,
    /// Function lines: collected for the line's parser, keyed by holder (registry kind and registered name) and context set.
    Collecting(Vec<(Option<CollectedKey>, Vec<calcite_loot::validate::Problem>)>),
}

/// (registry, registered name, context set).
type CollectedKey = (&'static str, String, String);

thread_local! {
    static VALIDATING: std::cell::RefCell<Validating> = const { std::cell::RefCell::new(Validating::Lazy) };
}

/// Runs a parse whose loot arguments are validated as they are read.
pub fn validating_loot<T>(parse: impl FnOnce() -> T) -> T {
    let previous = VALIDATING.replace(Validating::Immediate);
    let result = parse();
    VALIDATING.set(previous);
    result
}

/// Runs a function parse (ValidationWrapper.Provider.Collecting): returns the problems of every loot argument read.
pub fn collecting_loot<T>(parse: impl FnOnce() -> T) -> (T, Vec<calcite_loot::validate::Problem>) {
    let previous = VALIDATING.replace(Validating::Collecting(Vec::new()));
    let result = parse();
    let collected = match VALIDATING.replace(previous) {
        Validating::Collecting(collected) => collected.into_iter().flat_map(|(_, problems)| problems).collect(),
        _ => Vec::new(),
    };
    (result, collected)
}

/// ValidationWrapper.validateStandAlone: logs the errors and fails the argument.
pub fn validate_part(name: Option<&str>, set: &str, part: calcite_loot::validate::CommandPart<'_>) -> Result<(), CommandError> {
    VALIDATING.with_borrow_mut(|validating| match validating {
        Validating::Lazy => Ok(()),
        Validating::Immediate => {
            let errors: Vec<_> = calcite_loot::validate_command(name, set, part).into_iter().filter(|problem| problem.error).collect();
            if errors.is_empty() {
                return Ok(());
            }
            let report = calcite_loot::validate::tree_report(&errors.iter().collect::<Vec<_>>());
            log::warn(&format!("Failed to validate {}: {report}", name.unwrap_or("[unregistered]")));
            Err(failure("argument.resource.validation_failed", Vec::new()))
        }
        Validating::Collecting(collected) => {
            // A holder's registry follows from the part kind: a predicate and a table may share a name.
            let key = name.map(|name| (part.registry(), name.to_owned(), set.to_owned()));
            if key.is_none() || !collected.iter().any(|(known, _)| *known == key) {
                collected.push((key, calcite_loot::validate_command(name, set, part)));
            }
            Ok(())
        }
    })
}

pub fn validated(argument: LootArgument, set: &str) -> Result<LootArgument, CommandError> {
    use calcite_loot::validate::CommandPart;
    let part = match &argument.kind {
        Kind::Predicate(held) => CommandPart::Condition(held),
        Kind::Int(provider) => CommandPart::Int(provider),
        Kind::Float(provider) => CommandPart::Float(provider),
        Kind::Modifier(held, _) => CommandPart::Function(held),
        Kind::Table(held, _) => CommandPart::Table(held),
    };
    validate_part(argument.name.as_deref(), set, part)?;
    Ok(argument)
}
const INT_PROVIDERS: &str = "minecraft:context_int_provider";
const FLOAT_PROVIDERS: &str = "minecraft:context_float_provider";
const MODIFIERS: &str = "minecraft:item_modifier";
const TABLES: &str = "minecraft:loot_table";

enum Held<T: 'static> {
    Named(Loot<T>),
    Inline(Arc<T>),
}

impl<T: 'static> Clone for Held<T> {
    fn clone(&self) -> Held<T> {
        match self {
            Held::Named(found) => Held::Named(found.clone()),
            Held::Inline(inline) => Held::Inline(Arc::clone(inline)),
        }
    }
}

impl<T: 'static> Deref for Held<T> {
    type Target = T;

    fn deref(&self) -> &T {
        match self {
            Held::Named(found) => &**found,
            Held::Inline(inline) => &**inline,
        }
    }
}

#[derive(Clone)]
enum Kind {
    Predicate(Held<LootCondition>),
    Int(Arc<IntProvider>),
    Float(Arc<LootFloat>),
    Modifier(Held<LootFunction>, Arc<[SharedText]>),
    Table(Held<LootTable>, Arc<[SharedText]>),
}

#[derive(Clone)]
pub struct LootArgument {
    name: Option<String>,
    kind: Kind,
}

impl fmt::Debug for LootArgument {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.name {
            Some(id) => write!(formatter, "Named({id})"),
            None => write!(formatter, "Inline"),
        }
    }
}

impl PartialEq for LootArgument {
    fn eq(&self, other: &LootArgument) -> bool {
        self.name == other.name && (self.name.is_some() || self.address() == other.address())
    }
}

fn address<T>(value: &T) -> *const () {
    (value as *const T).cast()
}

fn decoder() -> LootDecoder {
    LootDecoder::inline(crate::game::check_loot_path)
}

fn named<T, F>(found: ResourceOrId<T, F>, held: impl FnOnce(F) -> Kind, inline: impl FnOnce(Arc<T>) -> Kind) -> LootArgument {
    match found {
        ResourceOrId::Id(id, value) => LootArgument { name: Some(id), kind: held(value) },
        ResourceOrId::Inline(decoded) => LootArgument { name: None, kind: inline(Arc::new(decoded)) },
    }
}

pub fn parse_predicate(reader: &mut StringReader) -> Result<LootArgument, CommandError> {
    let decoder = decoder();
    let found = parse_decoded(reader, PREDICATES, calcite_loot::loot_predicate, |tag| decoder.inline_predicate(tag))?;
    decoder.note_inline_reads();
    Ok(named(found, |value| Kind::Predicate(Held::Named(value)), |inline| Kind::Predicate(Held::Inline(inline))))
}

pub fn parse_int_provider(reader: &mut StringReader) -> Result<LootArgument, CommandError> {
    let decoder = decoder();
    let found = parse_decoded(reader, INT_PROVIDERS, calcite_loot::context_int_provider, |tag| decoder.inline_int(tag))?;
    decoder.note_inline_reads();
    Ok(named(found, |value| Kind::Int(Arc::new(value)), Kind::Int))
}

pub fn parse_modifier(reader: &mut StringReader) -> Result<LootArgument, CommandError> {
    let decoder = decoder();
    let found = parse_decoded(reader, MODIFIERS, calcite_loot::item_modifier, |tag| decoder.inline_modifier(tag))?;
    decoder.note_inline_reads();
    let texts: Arc<[SharedText]> = decoder.texts().into();
    let named_texts = Arc::clone(&texts);
    Ok(named(found, |value| Kind::Modifier(Held::Named(value), named_texts), |inline| Kind::Modifier(Held::Inline(inline), texts)))
}

pub fn parse_table(reader: &mut StringReader) -> Result<LootArgument, CommandError> {
    let decoder = decoder();
    let found = parse_decoded(reader, TABLES, calcite_loot::loot_table, |tag| decoder.inline_table(tag))?;
    decoder.note_inline_reads();
    let texts: Arc<[SharedText]> = decoder.texts().into();
    let named_texts = Arc::clone(&texts);
    Ok(named(found, |value| Kind::Table(Held::Named(value), named_texts), |inline| Kind::Table(Held::Inline(inline), texts)))
}

pub fn parse_float_provider(reader: &mut StringReader) -> Result<LootArgument, CommandError> {
    let decoder = decoder();
    let found = parse_decoded(reader, FLOAT_PROVIDERS, calcite_loot::context_float_provider, |tag| decoder.inline_float(tag))?;
    decoder.note_inline_reads();
    Ok(named(found, |value| Kind::Float(Arc::new(value)), Kind::Float))
}

impl LootArgument {
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    fn address(&self) -> *const () {
        match &self.kind {
            Kind::Predicate(held) => address(&**held),
            Kind::Int(provider) => address(&**provider),
            Kind::Float(provider) => address(&**provider),
            Kind::Modifier(held, _) => address(&**held),
            Kind::Table(held, _) => address(&**held),
        }
    }

    pub fn predicate(&self) -> &LootCondition {
        match &self.kind {
            Kind::Predicate(held) => held,
            _ => unreachable!("only the {PREDICATES} parser reads predicates"),
        }
    }

    pub fn int_provider(&self) -> Option<&IntProvider> {
        match &self.kind {
            Kind::Int(provider) => Some(provider),
            _ => None,
        }
    }

    pub fn float_provider(&self) -> Option<&LootFloat> {
        match &self.kind {
            Kind::Float(provider) => Some(provider),
            _ => None,
        }
    }

    pub fn modifier(&self) -> &LootFunction {
        match &self.kind {
            Kind::Modifier(held, _) => held,
            _ => unreachable!("only the {MODIFIERS} parser reads item modifiers"),
        }
    }

    pub fn table(&self) -> &LootTable {
        match &self.kind {
            Kind::Table(held, _) => held,
            _ => unreachable!("only the {TABLES} parser reads loot tables"),
        }
    }

    pub fn inline_texts(&self) -> &[SharedText] {
        match &self.kind {
            Kind::Modifier(_, texts) | Kind::Table(_, texts) => texts,
            _ => &[],
        }
    }
}
