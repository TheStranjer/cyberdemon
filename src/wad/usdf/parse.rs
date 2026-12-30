//! The `USDF` grammar behind [`crate::wad::usdf`]: the document, block,
//! field and value passes over the characters the shared `wad::udmf` cursor
//! holds.
//!
//! [`Parser`] reads the `namespace` and `include` globals, the
//! `conversation` blocks and their nested `page`, `choice`, `ifitem`,
//! `cost`, `require` and `exclude` blocks, lowercasing every field and
//! block name, so names are case-insensitive. Values are read as typed by
//! the field that names them: quoted strings for text fields, bare integers
//! for number fields, `true` and `false` for flags, and a quoted string or
//! bare word for the actor and item references, whose digits the model keeps
//! as text. A field the model does not name keeps its value's `UDMF` source
//! text in the level's `extra` map; a block the model does not name is
//! skipped whole, token by token, as the `USDF` spec asks.
//! Every grammar failure is a [`CyberError::Format`] whose message starts
//! with the `DIALOGUE line:column: ` of the offending token.

use alloc::string::String;

use crate::error::CyberError;
use crate::wad::udmf::Pos;
use crate::wad::udmf::UdmfValue;
use crate::wad::udmf::cursor::{Cursor, is_word_char};
use crate::wad::usdf::{Choice, Conversation, Dialogue, ItemAmount, Page, err_at};

/// The most choice arguments [`Parser`] accepts: `arg0` through `arg4`.
const MAX_ARGS: usize = 5;

/// One value as written: a quoted string with its escapes resolved, or a
/// bare word exactly as written.
enum Scanned {
    /// A quoted string, escapes resolved.
    Quoted(String),
    /// A bare word, as written.
    Bare(String),
}

/// One `name = value;` field: its lowercased name, its value and the
/// position the value starts at.
struct Field {
    /// The lowercased field name.
    name: String,
    /// The value as written.
    value: Scanned,
    /// Where the value starts, for error messages.
    pos: Pos,
}

/// The `USDF` grammar, read from the shared `UDMF` cursor.
pub(super) struct Parser<'input> {
    /// The character source.
    cursor: Cursor<'input>,
}

impl<'input> Parser<'input> {
    /// A parser over `text`.
    pub(super) fn new(text: &'input str) -> Self {
        Self {
            cursor: Cursor::new(text),
        }
    }

    /// Reads the whole document: the globals and the conversation blocks.
    pub(super) fn parse(&mut self) -> Result<Dialogue, CyberError> {
        let mut dialogue = Dialogue::default();
        while self.start_item()? {
            self.parse_top_item(&mut dialogue)?;
        }
        Ok(dialogue)
    }

    /// Consumes the trivia between top-level items, reporting whether the
    /// input holds another one.
    fn start_item(&mut self) -> Result<bool, CyberError> {
        self.cursor.skip_trivia()?;
        Ok(self.cursor.peek().is_some())
    }

    /// Reads one top-level item: a `conversation` block, the `namespace`
    /// and `include` globals, an unknown field into `extra`, or an unknown
    /// block, skipped.
    fn parse_top_item(&mut self, dialogue: &mut Dialogue) -> Result<(), CyberError> {
        let name = self.expect_ident()?;
        self.cursor.skip_trivia()?;
        if name == "conversation" {
            self.open_block(&name)?;
            let conversation = self.parse_conversation()?;
            dialogue.conversations.push(conversation);
            return Ok(());
        }
        if name == "namespace" {
            let field = self.parse_assignment(name)?;
            dialogue.namespace = take_string(field.value, "namespace", field.pos)?;
            return Ok(());
        }
        if name == "include" {
            let field = self.parse_assignment(name)?;
            dialogue
                .includes
                .push(take_string(field.value, "include", field.pos)?);
            return Ok(());
        }
        if self.cursor.peek() == Some('{') {
            skip_block(&mut self.cursor)?;
            return Ok(());
        }
        let field = self.parse_assignment(name)?;
        dialogue.extra.insert(field.name, take_extra(field.value));
        Ok(())
    }

    /// Reads one `conversation` block; the cursor sits on its `'{'`.
    fn parse_conversation(&mut self) -> Result<Conversation, CyberError> {
        self.cursor.skip();
        let mut conversation = Conversation::default();
        while self.block_step()? {
            self.parse_conversation_item(&mut conversation)?;
        }
        Ok(conversation)
    }

    /// Reads one item inside a `conversation` block: a `page` block, a
    /// field into the conversation, or an unknown block, skipped.
    fn parse_conversation_item(
        &mut self,
        conversation: &mut Conversation,
    ) -> Result<(), CyberError> {
        let name = self.expect_ident()?;
        self.cursor.skip_trivia()?;
        if name == "page" {
            self.open_block(&name)?;
            let page = self.parse_page()?;
            conversation.pages.push(page);
            return Ok(());
        }
        if self.cursor.peek() == Some('{') {
            skip_block(&mut self.cursor)?;
            return Ok(());
        }
        let field = self.parse_assignment(name)?;
        fold_conversation_field(conversation, field)?;
        Ok(())
    }

    /// Reads one `page` block; the cursor sits on its `'{'`.
    fn parse_page(&mut self) -> Result<Page, CyberError> {
        self.cursor.skip();
        let mut page = Page::default();
        while self.block_step()? {
            self.parse_page_item(&mut page)?;
        }
        Ok(page)
    }

    /// Reads one item inside a `page` block: an `ifitem` or `choice` block,
    /// a field into the page, or an unknown block, skipped.
    fn parse_page_item(&mut self, page: &mut Page) -> Result<(), CyberError> {
        let name = self.expect_ident()?;
        self.cursor.skip_trivia()?;
        if name == "ifitem" {
            self.open_block(&name)?;
            let item_amount = self.parse_item_amount()?;
            page.ifitem.push(item_amount);
            return Ok(());
        }
        if name == "choice" {
            self.open_block(&name)?;
            let choice = self.parse_choice()?;
            page.choices.push(choice);
            return Ok(());
        }
        if self.cursor.peek() == Some('{') {
            skip_block(&mut self.cursor)?;
            return Ok(());
        }
        let field = self.parse_assignment(name)?;
        fold_page_field(page, field)?;
        Ok(())
    }

    /// Reads one `choice` block; the cursor sits on its `'{'`.
    fn parse_choice(&mut self) -> Result<Choice, CyberError> {
        self.cursor.skip();
        let mut choice = Choice::default();
        while self.block_step()? {
            self.parse_choice_item(&mut choice)?;
        }
        Ok(choice)
    }

    /// Reads one item inside a `choice` block: a `cost`, `require` or
    /// `exclude` block, a field into the choice, or an unknown block,
    /// skipped.
    fn parse_choice_item(&mut self, choice: &mut Choice) -> Result<(), CyberError> {
        let pos = self.cursor.here();
        let name = self.expect_ident()?;
        self.cursor.skip_trivia()?;
        if name == "cost" {
            self.open_block(&name)?;
            choice.cost.push(self.parse_item_amount()?);
            return Ok(());
        }
        if name == "require" {
            self.open_block(&name)?;
            choice.require.push(self.parse_item_amount()?);
            return Ok(());
        }
        if name == "exclude" {
            self.open_block(&name)?;
            choice.exclude.push(self.parse_item_amount()?);
            return Ok(());
        }
        if self.cursor.peek() == Some('{') {
            skip_block(&mut self.cursor)?;
            return Ok(());
        }
        let field = self.parse_assignment(name)?;
        fold_choice_field(choice, field, pos)?;
        Ok(())
    }

    /// Reads one `ifitem`, `cost`, `require` or `exclude` block; the cursor
    /// sits on its `'{'`. Fields the model does not name are dropped: an
    /// item amount carries no `extra` map.
    fn parse_item_amount(&mut self) -> Result<ItemAmount, CyberError> {
        self.cursor.skip();
        let mut item_amount = ItemAmount::default();
        while self.block_step()? {
            self.parse_item_amount_item(&mut item_amount)?;
        }
        Ok(item_amount)
    }

    /// Reads one item inside an item-amount block: an unknown block,
    /// skipped, or a field into the item amount.
    fn parse_item_amount_item(&mut self, item_amount: &mut ItemAmount) -> Result<(), CyberError> {
        let name = self.expect_ident()?;
        self.cursor.skip_trivia()?;
        if self.cursor.peek() == Some('{') {
            skip_block(&mut self.cursor)?;
            return Ok(());
        }
        let field = self.parse_assignment(name)?;
        fold_item_amount_field(item_amount, field)?;
        Ok(())
    }

    /// Refuses a block keyword that is not followed by its `'{'`: the value
    /// where a block belongs.
    fn open_block(&mut self, name: &str) -> Result<(), CyberError> {
        if self.cursor.peek() != Some('{') {
            return Err(err_at(
                self.cursor.here(),
                &format!(
                    "expected '{{' to open the '{name}' block, found {}",
                    self.found()
                ),
            ));
        }
        Ok(())
    }

    /// Consumes the trivia inside a block, reporting whether another item
    /// stands before its `'}'` and eating the `'}'` when it comes; running
    /// out of input leaves the block unclosed.
    fn block_step(&mut self) -> Result<bool, CyberError> {
        self.cursor.skip_trivia()?;
        if self.cursor.peek().is_none() {
            return Err(err_at(
                self.cursor.here(),
                "unterminated block: expected '}'",
            ));
        }
        if self.cursor.peek() == Some('}') {
            self.cursor.skip();
            return Ok(false);
        }
        Ok(true)
    }

    /// Reads one identifier, lowercasing it.
    fn expect_ident(&mut self) -> Result<String, CyberError> {
        let pos = self.cursor.here();
        if !self.cursor.peek().is_some_and(is_ident_start) {
            return Err(err_at(
                pos,
                &format!("expected an identifier, found {}", self.found()),
            ));
        }
        let mut name = String::new();
        self.cursor.scan_while(&is_ident_char, &mut name);
        Ok(name.to_lowercase())
    }

    /// Reads `'=' value ';'` for the field named `name`; the cursor sits on
    /// the `'='`.
    fn parse_assignment(&mut self, name: String) -> Result<Field, CyberError> {
        let equals = self.cursor.here();
        if self.cursor.peek() != Some('=') {
            return Err(err_at(
                equals,
                &format!("expected '=' after '{name}', found {}", self.found()),
            ));
        }
        self.cursor.skip();
        self.cursor.skip_trivia()?;
        let (value, pos) = self.scan_value()?;
        self.cursor.skip_trivia()?;
        let semicolon = self.cursor.here();
        if self.cursor.peek() != Some(';') {
            return Err(err_at(
                semicolon,
                &format!(
                    "expected ';' after the value of '{name}', found {}",
                    self.found()
                ),
            ));
        }
        self.cursor.skip();
        Ok(Field { name, value, pos })
    }

    /// Reads one value: a quoted string or a bare word; answers the value
    /// and the position it starts at.
    fn scan_value(&mut self) -> Result<(Scanned, Pos), CyberError> {
        let pos = self.cursor.here();
        if self.cursor.peek() == Some('"') {
            let text = self.cursor.read_string()?;
            return Ok((Scanned::Quoted(text), pos));
        }
        let mut word = String::new();
        self.cursor.scan_while(&is_word_char, &mut word);
        if word.is_empty() {
            return Err(err_at(
                pos,
                &format!("expected a value, found {}", self.found()),
            ));
        }
        Ok((Scanned::Bare(word), pos))
    }

    /// What the cursor holds, phrased for a message.
    fn found(&mut self) -> String {
        self.cursor
            .peek()
            .map_or_else(|| "end of input".to_owned(), |ch| format!("'{ch}'"))
    }
}

/// Skips one block whole: every token inside is consumed for its syntax
/// and thrown away, braces being punctuation here so nested blocks close
/// themselves, as the `USDF` spec asks of unknown sub-blocks.
fn skip_block(cursor: &mut Cursor<'_>) -> Result<(), CyberError> {
    cursor.skip();
    loop {
        cursor.skip_trivia()?;
        if cursor.peek().is_none() {
            return Err(err_at(cursor.here(), "unterminated block: expected '}'"));
        }
        if cursor.peek() == Some('}') {
            cursor.skip();
            return Ok(());
        }
        skip_token(cursor)?;
    }
}

/// Consumes one token inside a skipped block, keeping only its syntax: an
/// identifier, a quoted string, a bare word, or any other single
/// punctuation character. Braces are punctuation here, so nested blocks
/// close themselves without any recursion.
fn skip_token(cursor: &mut Cursor<'_>) -> Result<(), CyberError> {
    if cursor.peek().is_some_and(is_ident_start) {
        let mut ident = String::new();
        cursor.scan_while(&is_ident_char, &mut ident);
        return Ok(());
    }
    if cursor.peek() == Some('"') {
        let _text = cursor.read_string()?;
        return Ok(());
    }
    if cursor.peek().is_some_and(is_word_char) {
        let mut word = String::new();
        cursor.scan_while(&is_word_char, &mut word);
        return Ok(());
    }
    cursor.skip();
    Ok(())
}

/// Whether `ch` may start an identifier.
const fn is_ident_start(ch: char) -> bool {
    ch.is_ascii_alphabetic() || ch == '_'
}

/// Whether `ch` may continue an identifier.
const fn is_ident_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}

/// The value of a text field: a quoted string only.
fn take_string(value: Scanned, name: &str, pos: Pos) -> Result<String, CyberError> {
    match value {
        Scanned::Quoted(text) => Ok(text),
        Scanned::Bare(word) => Err(err_at(
            pos,
            &format!("the value of '{name}' must be a quoted string, found '{word}'"),
        )),
    }
}

/// The value of a number field: a bare integer only.
fn take_int(value: Scanned, name: &str, pos: Pos) -> Result<i64, CyberError> {
    match value {
        Scanned::Bare(word) => word.parse::<i64>().map_err(|_error| {
            err_at(
                pos,
                &format!("the value of '{name}' must be an integer, found '{word}'"),
            )
        }),
        Scanned::Quoted(text) => Err(err_at(
            pos,
            &format!("the value of '{name}' must be an integer, found the string '{text}'"),
        )),
    }
}

/// The value of an actor or item reference: a quoted string or a bare word,
/// kept as text; the `Strife` namespace's integers stay digits.
fn take_actor(value: Scanned) -> String {
    match value {
        Scanned::Quoted(text) | Scanned::Bare(text) => text,
    }
}

/// The value of a flag field: `true` or `false`.
fn take_bool(value: Scanned, name: &str, pos: Pos) -> Result<bool, CyberError> {
    match value {
        Scanned::Bare(word) => match word.as_str() {
            "true" => Ok(true),
            "false" => Ok(false),
            other => Err(err_at(
                pos,
                &format!("the value of '{name}' must be true or false, found '{other}'"),
            )),
        },
        Scanned::Quoted(text) => Err(err_at(
            pos,
            &format!("the value of '{name}' must be true or false, found the string '{text}'"),
        )),
    }
}

/// The `UDMF` source text an unknown field's value keeps in `extra`: quoted
/// strings in their canonical quoted form, bare words as written.
fn take_extra(value: Scanned) -> String {
    match value {
        Scanned::Quoted(text) => UdmfValue::Str(text).to_source(),
        Scanned::Bare(word) => word,
    }
}

/// Folds one conversation field into the conversation being parsed; every
/// field the model does not name rides into `extra` with its source text.
fn fold_conversation_field(
    conversation: &mut Conversation,
    field: Field,
) -> Result<(), CyberError> {
    match field.name.as_str() {
        "actor" => {
            conversation.actor = take_actor(field.value);
            return Ok(());
        }
        "id" => {
            conversation.id = Some(take_int(field.value, "id", field.pos)?);
            return Ok(());
        }
        "class" => {
            conversation.class = Some(take_string(field.value, "class", field.pos)?);
            return Ok(());
        }
        _ => {}
    }
    conversation
        .extra
        .insert(field.name, take_extra(field.value));
    Ok(())
}

/// Folds one page field into the page being parsed; every field the model
/// does not name rides into `extra` with its source text.
fn fold_page_field(page: &mut Page, field: Field) -> Result<(), CyberError> {
    match field.name.as_str() {
        "name" => {
            page.name = take_string(field.value, "name", field.pos)?;
            return Ok(());
        }
        "panel" => {
            page.panel = take_string(field.value, "panel", field.pos)?;
            return Ok(());
        }
        "voice" => {
            page.voice = take_string(field.value, "voice", field.pos)?;
            return Ok(());
        }
        "dialog" => {
            page.dialog = take_string(field.value, "dialog", field.pos)?;
            return Ok(());
        }
        "goodbye" => {
            page.goodbye = take_string(field.value, "goodbye", field.pos)?;
            return Ok(());
        }
        "drop" => {
            page.drop = take_actor(field.value);
            return Ok(());
        }
        "userstring" => {
            page.userstring = Some(take_string(field.value, "userstring", field.pos)?);
            return Ok(());
        }
        "link" => {
            page.link = Some(take_int(field.value, "link", field.pos)?);
            return Ok(());
        }
        _ => {}
    }
    page.extra.insert(field.name, take_extra(field.value));
    Ok(())
}

/// Folds one choice field into the choice being parsed; `arg0` to `arg4`
/// fill [`Choice::args`] and a sixth argument refuses. Every field the
/// model does not name rides into `extra` with its source text.
fn fold_choice_field(choice: &mut Choice, field: Field, ident_pos: Pos) -> Result<(), CyberError> {
    if let Some(slot) = arg_slot(&field.name) {
        return set_arg(choice, slot, field, ident_pos);
    }
    match field.name.as_str() {
        "text" => {
            choice.text = take_string(field.value, "text", field.pos)?;
            return Ok(());
        }
        "displaycost" => {
            choice.displaycost = take_bool(field.value, "displaycost", field.pos)?;
            return Ok(());
        }
        "yesmessage" => {
            choice.yesmessage = take_string(field.value, "yesmessage", field.pos)?;
            return Ok(());
        }
        "nomessage" => {
            choice.nomessage = take_string(field.value, "nomessage", field.pos)?;
            return Ok(());
        }
        "log" => {
            choice.log = take_string(field.value, "log", field.pos)?;
            return Ok(());
        }
        "giveitem" => {
            choice.giveitem = take_actor(field.value);
            return Ok(());
        }
        "specialname" => {
            choice.specialname = Some(take_string(field.value, "specialname", field.pos)?);
            return Ok(());
        }
        "special" => {
            choice.special = Some(take_int(field.value, "special", field.pos)?);
            return Ok(());
        }
        "nextpage" => {
            choice.nextpage = Some(take_int(field.value, "nextpage", field.pos)?);
            return Ok(());
        }
        "closedialog" => {
            choice.closedialog = take_bool(field.value, "closedialog", field.pos)?;
            return Ok(());
        }
        _ => {}
    }
    choice.extra.insert(field.name, take_extra(field.value));
    Ok(())
}

/// Folds one item-amount field: `item` and `amount` land in the model,
/// anything else is dropped.
fn fold_item_amount_field(item_amount: &mut ItemAmount, field: Field) -> Result<(), CyberError> {
    match field.name.as_str() {
        "item" => {
            item_amount.item = take_actor(field.value);
            return Ok(());
        }
        "amount" => {
            item_amount.amount = take_int(field.value, "amount", field.pos)?;
            return Ok(());
        }
        _ => {}
    }
    Ok(())
}

/// The argument slot a choice field names, when it is one: `arg` followed
/// by a decimal slot number.
fn arg_slot(name: &str) -> Option<usize> {
    let digits = name.strip_prefix("arg")?;
    digits.parse::<usize>().ok()
}

/// Writes one argument into [`Choice::args`], padding earlier slots with
/// zeroes; slot `MAX_ARGS` and beyond refuses.
fn set_arg(
    choice: &mut Choice,
    slot: usize,
    field: Field,
    ident_pos: Pos,
) -> Result<(), CyberError> {
    if slot >= MAX_ARGS {
        return Err(err_at(
            ident_pos,
            &format!(
                "a choice carries at most five arguments (arg0 to arg{}), found '{}'",
                MAX_ARGS.saturating_sub(1),
                field.name
            ),
        ));
    }
    let value = take_int(field.value, &field.name, field.pos)?;
    while choice.args.len() <= slot {
        choice.args.push(0_i64);
    }
    if let Some(target) = choice.args.get_mut(slot) {
        *target = value;
    }
    Ok(())
}
