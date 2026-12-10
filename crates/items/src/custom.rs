use calcite_codec::{self as codec, DataResult, Either, Message, either};
use calcite_data::Block;
use calcite_nbt::{Tag, write_any};
use calcite_protocol::{DecodeError, Reader, write_varint};

use crate::components::shared::TEMPLATE;
use crate::decode::{Context, Stored, compound as compound_tag, decode, identifier, lookup_built_in, map_entries, pair};
use crate::hash::hash;
use crate::read::{read, tag};
use crate::registries;
use crate::schema::{Check, Custom, Schema, checked_int, list_up_to, required};
use crate::to_nbt::{compound, name, to_nbt};
use crate::value::Value;
use crate::write::write;

const CHANNELS: usize = 3;

pub struct Color {
    pub alpha: bool,
}

impl Color {
    fn channels(&self) -> usize {
        if self.alpha { CHANNELS + 1 } else { CHANNELS }
    }

    fn pack(&self, channels: &[f32]) -> i32 {
        let alpha = if self.alpha { channel(channels[CHANNELS]) } else { 0xFF };
        (alpha << 24) | (channel(channels[0]) << 16) | (channel(channels[1]) << 8) | channel(channels[2])
    }
}

impl Custom for Color {
    fn decode<'a>(&self, _: &dyn Context, tag: &'a Tag) -> DataResult<'a, Value> {
        let size = self.channels();
        let vector = || {
            codec::list(tag, codec::float).flat_map(|mut channels| {
                let message = || Message::new(move || format!("Input is not a list of {size} elements"));
                if channels.len() < size {
                    return DataResult::Error(message(), None);
                }
                let exact = channels.len() == size;
                channels.truncate(size);
                let color = self.pack(&channels);
                if exact {
                    DataResult::Success(color)
                } else {
                    DataResult::Error(message(), Some(color))
                }
            })
        };
        either(codec::int(tag), vector).map(|color| Value::Int(Either::unwrap(color)))
    }

    fn write(&self, value: &Value, out: &mut Vec<u8>) {
        out.extend_from_slice(&int(value).to_be_bytes());
    }

    fn to_nbt(&self, value: &Value) -> Tag {
        Tag::Int(int(value))
    }

    fn read(&self, reader: &mut Reader) -> Result<Value, DecodeError> {
        Ok(Value::Int(reader.i32()?))
    }
}

fn channel(value: f32) -> i32 {
    let scaled = value * 255.0;
    let truncated = scaled as i32;
    let floor = if scaled < truncated as f32 {
        truncated - 1
    } else {
        truncated
    };
    floor & 0xFF
}

fn int(value: &Value) -> i32 {
    match value {
        Value::Int(value) => *value,
        _ => unreachable!("a color is an int"),
    }
}

pub struct TypedEntityData {
    pub registry: &'static str,
}

impl Custom for TypedEntityData {
    fn decode<'a>(&self, context: &dyn Context, tag: &'a Tag) -> DataResult<'a, Value> {
        let registry = self.registry;
        compound_tag(context, tag, false).flat_map(move |data| {
            let Tag::Compound(decoded) = data else {
                unreachable!("entity data decodes as a compound");
            };
            let mut rest = decoded.copy();
            let Some(id) = rest.remove("id") else {
                return DataResult::error(move || format!("Expected 'id' field in {tag}"));
            };
            let rest = rest.into_java_order();
            identifier(&id)
                .flat_map(|name| lookup_built_in(registry, name))
                .map(|id| Value::Record(vec![Value::Reference(id), Value::Nbt(Tag::Compound(rest))]))
                .detach()
        })
    }

    fn write(&self, value: &Value, out: &mut Vec<u8>) {
        let (id, data) = entity_data(value);
        write_varint(out, id as i32);
        write_any(Some(data), out);
    }

    fn to_nbt(&self, value: &Value) -> Tag {
        let (id, data) = entity_data(value);
        let Tag::Compound(data) = data else {
            unreachable!("entity data is a compound");
        };
        let mut entries: Vec<(String, Tag)> = data
            .iter()
            .map(|(key, tag)| (key.to_owned(), tag.clone()))
            .collect();
        entries.push(("id".to_owned(), name(self.registry, id)));
        compound(entries)
    }

    fn read(&self, reader: &mut Reader) -> Result<Value, DecodeError> {
        let id = u32::try_from(reader.varint()?)
            .ok()
            .filter(|id| registries::contains(self.registry, *id))
            .ok_or(DecodeError::BadEnum)?;
        match tag(reader)? {
            Tag::Compound(mut data) => {
                data.remove("id");
                Ok(Value::Record(vec![Value::Reference(id), Value::Nbt(Tag::Compound(data.into_java_order()))]))
            }
            _ => Err(DecodeError::BadNbt),
        }
    }
}

fn entity_data(value: &Value) -> (u32, &Tag) {
    match (value.field(0), value.field(1)) {
        (Value::Reference(id), Value::Nbt(data)) => (*id, data),
        _ => unreachable!("entity data holds a type and a compound"),
    }
}

pub struct Container;

const MAX_SLOTS: usize = 256;

static SLOTS: Schema = list_up_to(
    &Schema::Record(&[
        required("slot", &checked_int(0, 255, Check::Outside)),
        required("item", &TEMPLATE),
    ]),
    256,
);

impl Custom for Container {
    fn decode<'a>(&self, context: &dyn Context, tag: &'a Tag) -> DataResult<'a, Value> {
        decode(context, &SLOTS, tag).map(|slots| {
            let Value::List(slots) = slots else {
                unreachable!("slots decode as a list");
            };
            let mut items: Vec<Value> = Vec::new();
            for slot in slots {
                let Value::Record(mut fields) = slot else {
                    unreachable!("a slot is a record");
                };
                let item = fields.pop().expect("a slot has an item");
                let Some(Value::Int(index)) = fields.pop() else {
                    unreachable!("a slot has an index");
                };
                let index = index as usize;
                if items.len() <= index {
                    items.resize(index + 1, Value::Absent);
                }
                items[index] = item;
            }
            Value::List(items)
        })
    }

    fn write(&self, value: &Value, out: &mut Vec<u8>) {
        let items = list(value);
        write_varint(out, items.len() as i32);
        for item in items {
            out.push(u8::from(!item.is_absent()));
            if !item.is_absent() {
                write(&TEMPLATE, item, out);
            }
        }
    }

    fn to_nbt(&self, value: &Value) -> Tag {
        Tag::List(
            list(value)
                .iter()
                .enumerate()
                .filter(|(_, item)| !item.is_absent())
                .map(|(index, item)| {
                    compound(vec![
                        ("slot".to_owned(), Tag::Int(index as i32)),
                        ("item".to_owned(), to_nbt(&TEMPLATE, item)),
                    ])
                })
                .collect(),
        )
    }

    fn read(&self, reader: &mut Reader) -> Result<Value, DecodeError> {
        let count = reader.length(MAX_SLOTS)?;
        let mut items = Vec::with_capacity(count);
        for _ in 0..count {
            items.push(if reader.bool()? { read(&TEMPLATE, reader)? } else { Value::Absent });
        }
        Ok(Value::List(items))
    }

    fn hash(&self, value: &Value) -> u32 {
        let slots = list(value)
            .iter()
            .enumerate()
            .filter(|(_, item)| !item.is_absent())
            .map(|(index, item)| Value::Record(vec![Value::Int(index as i32), item.clone()]))
            .collect();
        hash(&SLOTS, &Value::List(slots))
    }
}

fn list(value: &Value) -> &[Value] {
    match value {
        Value::List(values) => values,
        _ => unreachable!("container contents are a list"),
    }
}

const BLOCK: &str = "minecraft:block";

fn debug_stick_entry<'a>(key: &'a str, value: &'a Tag) -> DataResult<'a, (Value, Value)> {
    let block = identifier(&Tag::String(key.to_owned()))
        .detach()
        .flat_map(|name| lookup_built_in(BLOCK, name));
    match block {
        DataResult::Success(id) => {
            let name = registries::name_of(BLOCK, id);
            let property = codec::string(value).flat_map(move |property| {
                let known = Block::from_name(name).is_some_and(|block| block.property(&property).is_some());
                if known {
                    DataResult::Success(Value::String(property))
                } else {
                    DataResult::error(move || format!("No property on {name} with name: {property}"))
                }
            });
            pair(DataResult::Success(Value::Reference(id)), property)
        }
        DataResult::Error(message, _) => {
            let text = message.render();
            DataResult::error(move || format!("{text}; {text}"))
        }
    }
}

fn describe_block(block: &Value) -> String {
    match block {
        Value::Reference(id) => {
            let name = registries::name_of(BLOCK, *id);
            format!("Reference{{ResourceKey[minecraft:block / {name}]=Block{{{name}}}}}")
        }
        _ => unreachable!("debug stick keys are blocks"),
    }
}

pub struct DebugStick;

impl Custom for DebugStick {
    fn decode<'a>(&self, _: &dyn Context, tag: &'a Tag) -> DataResult<'a, Value> {
        codec::map(tag).flat_map(|entries| map_entries(entries, debug_stick_entry, describe_block).map(Value::Map))
    }

    fn write(&self, value: &Value, out: &mut Vec<u8>) {
        write_any(Some(&self.to_nbt(value)), out);
    }

    fn to_nbt(&self, value: &Value) -> Tag {
        let Value::Map(properties) = value else {
            unreachable!("debug stick state is a map");
        };
        compound(
            properties
                .iter()
                .map(|(block, property)| match (block, property) {
                    (Value::Reference(id), Value::String(property)) => (
                        registries::name_of(BLOCK, *id).to_owned(),
                        Tag::String(property.clone()),
                    ),
                    _ => unreachable!("debug stick state maps blocks to property names"),
                })
                .collect(),
        )
    }

    fn read(&self, reader: &mut Reader) -> Result<Value, DecodeError> {
        let data = tag(reader)?;
        self.decode(&Stored, &data).into_result().map_err(|_| DecodeError::BadNbt)
    }
}

/// The dispense_behavior component (Holder<List<DispenseBehavior>>), stored as its NBT: Calcite dispenses from
/// its built-in table, so the component is carried, not interpreted. It is persistent only, never on the wire.
pub struct VerbatimDispenseBehavior;

impl Custom for VerbatimDispenseBehavior {
    fn decode<'a>(&self, _: &dyn Context, tag: &'a Tag) -> DataResult<'a, Value> {
        DataResult::Success(Value::Nbt(tag.clone()))
    }

    fn write(&self, _: &Value, _: &mut Vec<u8>) {
        unreachable!("dispense_behavior is not network synchronized")
    }

    fn to_nbt(&self, value: &Value) -> Tag {
        match value {
            Value::Nbt(tag) => tag.clone(),
            other => panic!("dispense_behavior holds NBT, not {other:?}"),
        }
    }

    fn read(&self, _: &mut Reader) -> Result<Value, DecodeError> {
        unreachable!("dispense_behavior is not network synchronized")
    }
}
