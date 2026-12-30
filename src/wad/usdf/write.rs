//! The `USDF` writer behind [`crate::wad::usdf`]: a [`Dialogue`] back to
//! source text.
//!
//! [`render`] gathers the document tab-indented by depth: the `namespace`
//! first, then the `include` lines and the unknown top-level fields, then
//! the `conversation` blocks in order, each with its `page`s and `choice`s
//! and the nested `ifitem`, `cost`, `require` and `exclude` blocks. Fields
//! follow the model's order and the empty ones are omitted; actor and item
//! references are quoted strings, except in the `Strife` namespace, where
//! their digit text goes back out as bare integers. The `extra` maps are
//! written last in each block, in key order, as their `UDMF` source text.

use alloc::collections::BTreeMap;
use alloc::string::{String, ToString as _};

use crate::wad::udmf::UdmfValue;
use crate::wad::usdf::{Choice, Conversation, Dialogue, ItemAmount, Page};

/// Renders `dialogue` as `USDF` source text.
#[must_use]
pub(super) fn render(dialogue: &Dialogue) -> String {
    let mut writer = Writer::new(&dialogue.namespace);
    writer.document(dialogue);
    writer.out
}

/// The `USDF` source text gathered so far, with the namespace's rules.
struct Writer {
    /// The text gathered so far.
    out: String,
    /// Whether actor and item references go out as bare integers.
    integers: bool,
}

impl Writer {
    /// A writer for a dialogue in `namespace`.
    fn new(namespace: &str) -> Self {
        Self {
            out: String::new(),
            integers: namespace.eq_ignore_ascii_case("Strife"),
        }
    }

    /// Appends the whole document: the globals, the unknown top-level
    /// fields and the conversations, in that order.
    fn document(&mut self, dialogue: &Dialogue) {
        if !dialogue.namespace.is_empty() {
            let namespace = quote(&dialogue.namespace);
            self.text(0_usize, "namespace", &namespace);
        }
        for include in &dialogue.includes {
            let quoted = quote(include);
            self.text(0_usize, "include", &quoted);
        }
        self.extras(0_usize, &dialogue.extra);
        for conversation in &dialogue.conversations {
            self.conversation(0_usize, conversation);
        }
    }

    /// Appends one `conversation` block at `depth`.
    fn conversation(&mut self, depth: usize, conversation: &Conversation) {
        let inner = depth.saturating_add(1);
        self.open(depth, "conversation");
        if !conversation.actor.is_empty() {
            self.reference(inner, "actor", &conversation.actor);
        }
        if let Some(id) = conversation.id {
            self.number(inner, "id", id);
        }
        if let Some(class) = conversation.class.as_ref() {
            let quoted = quote(class);
            self.text(inner, "class", &quoted);
        }
        for page in &conversation.pages {
            self.page(inner, page);
        }
        self.extras(inner, &conversation.extra);
        self.close(depth);
    }

    /// Appends one `page` block at `depth`.
    fn page(&mut self, depth: usize, page: &Page) {
        let inner = depth.saturating_add(1);
        self.open(depth, "page");
        self.string_field(inner, "name", &page.name);
        self.string_field(inner, "panel", &page.panel);
        self.string_field(inner, "voice", &page.voice);
        self.string_field(inner, "dialog", &page.dialog);
        self.string_field(inner, "goodbye", &page.goodbye);
        if !page.drop.is_empty() {
            self.reference(inner, "drop", &page.drop);
        }
        if let Some(userstring) = page.userstring.as_ref() {
            let quoted = quote(userstring);
            self.text(inner, "userstring", &quoted);
        }
        if let Some(link) = page.link {
            self.number(inner, "link", link);
        }
        for item_amount in &page.ifitem {
            self.item_amount(inner, "ifitem", item_amount);
        }
        for choice in &page.choices {
            self.choice(inner, choice);
        }
        self.extras(inner, &page.extra);
        self.close(depth);
    }

    /// Appends one `choice` block at `depth`.
    fn choice(&mut self, depth: usize, choice: &Choice) {
        let inner = depth.saturating_add(1);
        self.open(depth, "choice");
        self.string_field(inner, "text", &choice.text);
        for item_amount in &choice.cost {
            self.item_amount(inner, "cost", item_amount);
        }
        if choice.displaycost {
            self.flag(inner, "displaycost", true);
        }
        self.string_field(inner, "yesmessage", &choice.yesmessage);
        self.string_field(inner, "nomessage", &choice.nomessage);
        self.string_field(inner, "log", &choice.log);
        if !choice.giveitem.is_empty() {
            self.reference(inner, "giveitem", &choice.giveitem);
        }
        if let Some(specialname) = choice.specialname.as_ref() {
            let quoted = quote(specialname);
            self.text(inner, "specialname", &quoted);
        }
        if let Some(special) = choice.special {
            self.number(inner, "special", special);
        }
        for (slot, arg) in choice.args.iter().enumerate() {
            let name = format!("arg{slot}");
            self.number(inner, &name, *arg);
        }
        if let Some(nextpage) = choice.nextpage {
            self.number(inner, "nextpage", nextpage);
        }
        if choice.closedialog {
            self.flag(inner, "closedialog", true);
        }
        for item_amount in &choice.require {
            self.item_amount(inner, "require", item_amount);
        }
        for item_amount in &choice.exclude {
            self.item_amount(inner, "exclude", item_amount);
        }
        self.extras(inner, &choice.extra);
        self.close(depth);
    }

    /// Appends one `ifitem`, `cost`, `require` or `exclude` block at
    /// `depth`.
    fn item_amount(&mut self, depth: usize, kind: &str, item_amount: &ItemAmount) {
        let inner = depth.saturating_add(1);
        self.open(depth, kind);
        if !item_amount.item.is_empty() {
            self.reference(inner, "item", &item_amount.item);
        }
        self.number(inner, "amount", item_amount.amount);
        self.close(depth);
    }

    /// Appends one `name = value;` field at `depth`.
    fn text(&mut self, depth: usize, name: &str, value: &str) {
        self.indent(depth);
        self.out.push_str(name);
        self.out.push_str(" = ");
        self.out.push_str(value);
        self.out.push_str(";\n");
    }

    /// Appends one non-empty string field at `depth`, quoted.
    fn string_field(&mut self, depth: usize, name: &str, value: &str) {
        if !value.is_empty() {
            let quoted = quote(value);
            self.text(depth, name, &quoted);
        }
    }

    /// Appends one actor or item reference field at `depth`: quoted, or
    /// bare when its digits stand for an integer in the `Strife`
    /// namespace.
    fn reference(&mut self, depth: usize, name: &str, text: &str) {
        if self.integers && is_digits(text) {
            self.text(depth, name, text);
        } else {
            let quoted = quote(text);
            self.text(depth, name, &quoted);
        }
    }

    /// Appends one integer field at `depth`.
    fn number(&mut self, depth: usize, name: &str, value: i64) {
        let digits = value.to_string();
        self.text(depth, name, &digits);
    }

    /// Appends one boolean field at `depth`.
    fn flag(&mut self, depth: usize, name: &str, value: bool) {
        let word = if value { "true" } else { "false" };
        self.text(depth, name, word);
    }

    /// Appends the `extra` fields at `depth`, in key order.
    fn extras(&mut self, depth: usize, extra: &BTreeMap<String, String>) {
        for (name, value) in extra {
            self.text(depth, name, value);
        }
    }

    /// Appends the tabs that indent `depth` levels.
    fn indent(&mut self, depth: usize) {
        for _ in 0..depth {
            self.out.push('\t');
        }
    }

    /// Appends the block header `kind {` at `depth`.
    fn open(&mut self, depth: usize, kind: &str) {
        self.indent(depth);
        self.out.push_str(kind);
        self.out.push_str(" {\n");
    }

    /// Appends the block footer `}` at `depth`.
    fn close(&mut self, depth: usize) {
        self.indent(depth);
        self.out.push_str("}\n");
    }
}

/// The quoted string form of `text`, with the `UDMF` escapes.
fn quote(text: &str) -> String {
    UdmfValue::Str(text.to_owned()).to_source()
}

/// Whether `text` is a non-empty run of ASCII digits.
fn is_digits(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|ch| ch.is_ascii_digit())
}
