use calcite_codec::{self as codec, DataResult, Message};
use calcite_items::Value;
use calcite_nbt::{Compound, Tag};
use calcite_protocol::plain_text;

use super::components::{Collected, ItemView, read};
use super::bool_or;
use crate::game::component::{self, ClickEvent, Component, Contents, Decoding};
use crate::text_filter::FilteredText;

const LINES: usize = 4;
const DYE_COLORS: [&str; 16] = [
    "white",
    "orange",
    "magenta",
    "light_blue",
    "yellow",
    "lime",
    "pink",
    "gray",
    "light_gray",
    "cyan",
    "purple",
    "blue",
    "brown",
    "green",
    "red",
    "black",
];
const BLACK: usize = 15;
const FRONT_COMPONENT: &str = "minecraft:sign_text_front";
const BACK_COMPONENT: &str = "minecraft:sign_text_back";
const WAXED_COMPONENT: &str = "minecraft:waxed";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextSlot {
    Back,
    Front,
}

impl TextSlot {
    pub fn from_id(id: i32) -> TextSlot {
        if id == 1 { TextSlot::Front } else { TextSlot::Back }
    }

    pub fn id(self) -> i32 {
        match self {
            TextSlot::Back => 0,
            TextSlot::Front => 1,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SignText {
    pub messages: Vec<Component>,
    pub filtered: Vec<Component>,
    pub color: usize,
    pub glowing: bool,
}

impl Default for SignText {
    fn default() -> SignText {
        SignText {
            messages: vec![Component::empty(); LINES],
            filtered: vec![Component::empty(); LINES],
            color: BLACK,
            glowing: false,
        }
    }
}

impl SignText {
    pub fn messages(&self, filtering: bool) -> &[Component] {
        if filtering { &self.filtered } else { &self.messages }
    }

    pub fn has_message(&self, filtering: bool) -> bool {
        self.messages(filtering).iter().any(|line| !plain_text(&component::encode(line)).is_empty())
    }

    pub fn has_editable_text(&self, filtering: bool) -> bool {
        self.messages(filtering).iter().all(|line| matches!(line.contents, Contents::Text(_)))
    }

    pub fn has_any_click_commands(&self, filtering: bool) -> bool {
        self.messages(filtering)
            .iter()
            .any(|line| matches!(line.style.click_event, Some(ClickEvent::RunCommand(_))))
    }

    pub fn with_color(&self, color: usize) -> SignText {
        SignText { color, ..self.clone() }
    }

    pub fn with_glowing(&self, glowing: bool) -> SignText {
        SignText { glowing, ..self.clone() }
    }

    pub fn edited(&self, lines: &[FilteredText], filtering: bool) -> SignText {
        let mut messages = self.messages.clone();
        let mut filtered = self.messages.clone();
        let styles = self.messages(filtering);
        for (index, line) in lines.iter().enumerate() {
            let style = &styles[index].style;
            let shown = Component::literal(line.filtered_or_empty()).with_style(style);
            messages[index] = if filtering { shown.clone() } else { Component::literal(line.raw.clone()).with_style(style) };
            filtered[index] = shown;
        }
        SignText { messages, filtered, ..self.clone() }
    }

    fn from_component(tag: Option<Tag>) -> SignText {
        tag.and_then(|tag| SignText::decode(&tag)).unwrap_or_default()
    }

    fn decode(tag: &Tag) -> Option<SignText> {
        let Tag::Compound(tag) = tag else {
            return None;
        };
        let messages = tag.get("messages").and_then(|messages| lines(messages).result_or_partial())?;
        let filtered = match tag.get("filtered_messages").map(lines) {
            Some(DataResult::Success(filtered)) => Some(filtered),
            _ => None,
        };
        let color = match tag.get("color") {
            Some(Tag::String(name)) => DYE_COLORS.iter().position(|color| color == name).unwrap_or(BLACK),
            _ => BLACK,
        };
        let glowing = tag.get("has_glowing_text").and_then(|glowing| codec::boolean(glowing).into_result().ok()).unwrap_or(false);
        Some(SignText {
            filtered: filtered.unwrap_or_else(|| messages.clone()),
            messages,
            color,
            glowing,
        })
    }

    fn encode(&self) -> Tag {
        let mut tag = Compound::new();
        tag.insert("messages".to_owned(), encode_lines(&self.messages));
        if self.filtered != self.messages {
            tag.insert("filtered_messages".to_owned(), encode_lines(&self.filtered));
        }
        tag.insert("color".to_owned(), Tag::String(DYE_COLORS[self.color].to_owned()));
        tag.insert("has_glowing_text".to_owned(), Tag::Byte(i8::from(self.glowing)));
        Tag::Compound(tag)
    }
}

fn lines(tag: &Tag) -> DataResult<'_, Vec<Component>> {
    let Tag::List(listed) = tag else {
        return DataResult::fixed("Not a list");
    };
    let mut decoded = Vec::with_capacity(LINES);
    let mut failed = listed.len() > LINES;
    for line in listed {
        if decoded.len() >= LINES {
            break;
        }
        match component::decode(&Decoding::new(), line) {
            DataResult::Success(line) => decoded.push(line),
            DataResult::Error(_, partial) => {
                failed = true;
                decoded.extend(partial);
            }
        }
    }
    if decoded.len() < LINES {
        return DataResult::fixed("List is too short");
    }
    if failed { DataResult::Error(Message::new(|| "Sign lines failed to decode".to_owned()), Some(decoded)) } else { DataResult::Success(decoded) }
}

fn encode_lines(lines: &[Component]) -> Tag {
    Tag::List(lines.iter().map(component::encode).collect())
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sign {
    pub front: SignText,
    pub back: SignText,
    pub waxed: bool,
    pub op_features: bool,
    pub unresolved: bool,
    pub editor: Option<u128>,
}

impl Sign {
    pub fn load(&self, tag: &Compound, in_level: bool) -> Sign {
        let op_features = bool_or(tag, "allow_op_features", false);
        let text = |key: &str| tag.get(key).and_then(SignText::decode).unwrap_or_default();
        Sign {
            front: text("front_text"),
            back: text("back_text"),
            waxed: bool_or(tag, "is_waxed", false),
            op_features,
            unresolved: op_features && in_level,
            editor: self.editor,
        }
    }

    pub fn text(&self, slot: TextSlot) -> &SignText {
        match slot {
            TextSlot::Front => &self.front,
            TextSlot::Back => &self.back,
        }
    }

    pub fn text_mut(&mut self, slot: TextSlot) -> &mut SignText {
        match slot {
            TextSlot::Front => &mut self.front,
            TextSlot::Back => &mut self.back,
        }
    }

    pub fn apply_implicit(&mut self, view: &mut ItemView) {
        self.front = SignText::from_component(view.get_tag(FRONT_COMPONENT));
        self.back = SignText::from_component(view.get_tag(BACK_COMPONENT));
        self.waxed = view.get(WAXED_COMPONENT).is_some();
    }

    pub fn collect_implicit(&self, out: &mut Collected) {
        out.set(FRONT_COMPONENT, read(FRONT_COMPONENT, &self.front.encode()));
        out.set(BACK_COMPONENT, read(BACK_COMPONENT, &self.back.encode()));
        if self.waxed {
            out.set(WAXED_COMPONENT, Some(Value::Unit));
        }
    }

    pub fn save(&self, tag: &mut Compound) {
        if self.op_features {
            tag.insert("allow_op_features".to_owned(), Tag::Byte(1));
        }
        tag.insert("front_text".to_owned(), self.front.encode());
        tag.insert("back_text".to_owned(), self.back.encode());
        tag.insert("is_waxed".to_owned(), Tag::Byte(i8::from(self.waxed)));
    }
}
