//! The pure decisions of the dialogue tools: the stored-conversation
//! policy, the request checks, the `DIALOGUE` lump read and write and
//! the known-class warnings.
//!
//! [`Mode`] is the `set_dialogue` policy ([`Mode::Merge`] keeps the
//! stored conversations and replaces the matching ones,
//! [`Mode::ReplaceAll`] swaps the whole list); [`validate`] refuses the
//! requests a dialogue can never hold — an empty actor, a choice without
//! text, over five arguments, a `nextpage` or `link` outside the
//! conversation's pages — each refusal naming the wire path of the row
//! that broke. [`merge_conversations`] folds the incoming conversations
//! into the stored document and counts what the step did.
//!
//! The lump side is [`stored_dialogue`], [`store_dialogue`] and
//! [`drop_dialogue`] over [`Map::other`]: the `DIALOGUE` lump rides in
//! the map model like every other block member, so the `UDMF` writer
//! emits it between `TEXTMAP` and `ENDMAP`. [`known_classes`] gathers
//! the class names the session's custom readers offer (DECORATE,
//! `ZScript` and MAPINFO `DoomEdNums` texts) and [`actor_warnings`]
//! turns the actors none of them names into warnings — skipping the
//! check entirely when the session defines no custom classes at all,
//! rather than guessing.

use alloc::collections::BTreeSet;
use alloc::string::String;
use alloc::vec::Vec;

use crate::defs::CustomSources;
use crate::defs::{decorate, mapinfo, zscript};
use crate::error::CyberError;
use crate::named::{Named, parse_named};
use crate::wad::archive::Lump;
use crate::wad::lumps;
use crate::wad::map::Map;
use crate::wad::usdf::{Choice, Conversation, Dialogue, Page, check, parse_usdf, write_usdf};

/// The namespace every dialogue this group writes declares.
pub(super) const NAMESPACE: &str = "ZDoom";

/// The most choice arguments a validated conversation carries:
/// `arg0` through `arg4`, the same cap the `USDF` parser enforces.
pub(super) const MAX_ARGS: usize = 5_usize;

/// The most known-class names one warning sentence lists.
const LISTED_CLASSES: usize = 8_usize;

/// The `set_dialogue` stored-conversation policy, parsed through the
/// shared named-option refusal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    /// A conversation replaces the stored one with the same `actor` and
    /// `id`; the others stay.
    Merge,
    /// The incoming list becomes the whole dialogue; an empty list
    /// removes the lump.
    ReplaceAll,
}

impl Named for Mode {
    /// Both modes, the default first.
    const ALL: &'static [Self] = &[Self::Merge, Self::ReplaceAll];

    #[inline]
    fn name(self) -> &'static str {
        match self {
            Self::Merge => "merge",
            Self::ReplaceAll => "replace_all",
        }
    }
}

/// The `mode` parameter resolved: absent means [`Mode::Merge`].
///
/// # Errors
///
/// [`parse_named`]'s [`CyberError::InvalidArgument`] for a word no mode
/// carries, listing `"merge"` and `"replace_all"`.
pub(super) fn parse_mode(text: Option<&str>) -> Result<Mode, CyberError> {
    text.map_or(Ok(Mode::Merge), |raw| parse_named("mode", raw))
}

/// What one merge step did to the stored conversations.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Counts {
    /// Conversations appended to the stored ones.
    pub(super) added: usize,
    /// Stored conversations replaced by an incoming one with the same
    /// `actor` and `id`.
    pub(super) replaced: usize,
    /// Stored conversations the step dropped.
    pub(super) removed: usize,
}

/// What one [`merge_conversations`] step produced: the dialogue to
/// store and the counts it reported.
#[derive(Debug)]
pub(super) struct Outcome {
    /// The dialogue after the merge, in namespace [`NAMESPACE`].
    pub(super) dialogue: Dialogue,
    /// What the step did to the stored conversations.
    pub(super) counts: Counts,
}

/// The document the incoming conversations become: the stored one's
/// `includes` and unknown fields carried over, the namespace forced to
/// [`NAMESPACE`], and the conversations folded per `mode`.
///
/// `replace_all` counts every incoming conversation as added and every
/// stored one as removed; `merge` replaces the stored conversation with
/// the same actor and id in place (the actor compared case-insensitively,
/// as `ZDoom` class names are) and appends the rest.
pub(super) fn merge_conversations(
    stored: Option<Dialogue>,
    incoming: Vec<Conversation>,
    mode: Mode,
) -> Outcome {
    let mut base = stored.unwrap_or_default();
    NAMESPACE.clone_into(&mut base.namespace);
    let (conversations, counts) = match mode {
        Mode::Merge => merge_kept(&mut base.conversations, incoming),
        Mode::ReplaceAll => {
            let counts = Counts {
                added: incoming.len(),
                replaced: 0_usize,
                removed: base.conversations.len(),
            };
            (incoming, counts)
        }
    };
    base.conversations = conversations;
    Outcome {
        dialogue: base,
        counts,
    }
}

/// The merge fold: the stored rows in place, every incoming conversation
/// replacing the first untaken stored row with the same actor and id or
/// appended after them.
fn merge_kept(
    stored: &mut Vec<Conversation>,
    incoming: Vec<Conversation>,
) -> (Vec<Conversation>, Counts) {
    let mut counts = Counts::default();
    let mut taken = vec![false; stored.len()];
    for conversation in incoming {
        let hit = open_slot(stored, &taken, &conversation);
        let Some(at) = hit else {
            stored.push(conversation);
            counts.added = counts.added.saturating_add(1);
            continue;
        };
        take_over(stored, &mut taken, at, conversation);
        counts.replaced = counts.replaced.saturating_add(1);
    }
    (core::mem::take(stored), counts)
}

/// The index of the first untaken stored row `incoming` replaces: the
/// first row no earlier incoming conversation already took over, whose
/// actor and id match. `None` when no stored row matches, so the
/// incoming conversation appends.
fn open_slot(stored: &[Conversation], taken: &[bool], incoming: &Conversation) -> Option<usize> {
    stored
        .iter()
        .enumerate()
        .position(|(at, row)| taken.get(at).is_none_or(|held| !*held) && same_key(row, incoming))
}

/// Puts `conversation` into stored row `at` and marks the row taken, so
/// no later incoming conversation replaces it twice.
fn take_over(
    stored: &mut [Conversation],
    taken: &mut [bool],
    at: usize,
    conversation: Conversation,
) {
    if let Some(row) = stored.get_mut(at) {
        *row = conversation;
    }
    if let Some(flag) = taken.get_mut(at) {
        *flag = true;
    }
}

/// Whether an incoming conversation replaces a stored one: the same
/// actor, matched case-insensitively as `ZDoom` class names are, and the
/// same id (`None` matching `None`).
fn same_key(stored: &Conversation, incoming: &Conversation) -> bool {
    stored.actor.eq_ignore_ascii_case(&incoming.actor) && stored.id == incoming.id
}

/// Refuses the conversations a dialogue can never hold, each refusal
/// naming the wire path of the row that broke: an empty `actor`, a
/// choice without `text`, over [`MAX_ARGS`] arguments, and a `nextpage`
/// or `link` outside the conversation's pages.
///
/// # Errors
///
/// [`CyberError::InvalidArgument`] for the first broken row found, in
/// conversation order.
pub(super) fn validate(conversations: &[Conversation]) -> Result<(), CyberError> {
    for (index, conversation) in conversations.iter().enumerate() {
        let path = format!("conversations[{index}]");
        if conversation.actor.is_empty() {
            return Err(invalid(format!(
                "{path}: the conversation has no actor: pass the class name that speaks it"
            )));
        }
        validate_pages(&path, conversation)?;
    }
    Ok(())
}

/// The per-page and per-choice checks of one conversation's rows.
fn validate_pages(path: &str, conversation: &Conversation) -> Result<(), CyberError> {
    let pages = conversation.pages.len();
    for (page_index, page) in conversation.pages.iter().enumerate() {
        let page_path = format!("{path}.pages[{page_index}]");
        check_page_link(&page_path, page, pages)?;
        for (choice_index, choice) in page.choices.iter().enumerate() {
            let choice_path = format!("{page_path}.choices[{choice_index}]");
            validate_choice(&choice_path, choice, pages)?;
        }
    }
    Ok(())
}

/// The `link` check of one page: when the page names a link, it must
/// name one of the conversation's pages.
fn check_page_link(path: &str, page: &Page, pages: usize) -> Result<(), CyberError> {
    if let Some(link) = page.link {
        if !page_in_range(link, pages) {
            return Err(out_of_range(path, "link", link, pages));
        }
    }
    Ok(())
}

/// The checks of one choice row: its text, its argument count and its
/// `nextpage`.
fn validate_choice(path: &str, choice: &Choice, pages: usize) -> Result<(), CyberError> {
    if choice.text.is_empty() {
        return Err(invalid(format!(
            "{path}: the choice has no text: pass what the player answers"
        )));
    }
    if choice.args.len() > MAX_ARGS {
        return Err(invalid(format!(
            "{path}: a choice carries at most five arguments (arg0..arg4), \
             this one carries {}",
            choice.args.len()
        )));
    }
    if let Some(nextpage) = choice.nextpage {
        if !page_in_range(nextpage, pages) {
            return Err(out_of_range(path, "nextpage", nextpage, pages));
        }
    }
    Ok(())
}

/// Whether a page reference names one of a conversation's `pages` pages:
/// `1..=pages`, a negative value's magnitude counting as written (it
/// means "go there and close"), `0` naming nothing. Mirrors the range
/// [`crate::wad::usdf::check`] warns about.
fn page_in_range(target: i64, pages: usize) -> bool {
    let count = u64::try_from(pages).unwrap_or(0_u64);
    let magnitude = target.unsigned_abs();
    magnitude != 0_u64 && magnitude <= count
}

/// The refusal for a page reference outside a conversation's pages.
fn out_of_range(path: &str, field: &str, value: i64, pages: usize) -> CyberError {
    invalid(format!(
        "{path}: {field} {value} is outside the conversation's {pages} pages \
         ({})",
        range_hint(pages)
    ))
}

/// The range wording of one conversation's page count. A reference
/// always sits inside a page, so the count is never zero here.
fn range_hint(pages: usize) -> String {
    format!("pages are numbered 1..={pages}")
}

/// A plain [`CyberError::InvalidArgument`].
const fn invalid(message: String) -> CyberError {
    CyberError::InvalidArgument(message)
}

/// The document the block's `DIALOGUE` lump holds, `None` when the block
/// carries no such lump.
///
/// # Errors
///
/// [`CyberError::Format`] when the lump's bytes are no `UTF-8` or
/// [`parse_usdf`] rejects its grammar; the parse refusal names the
/// `DIALOGUE line:column` and carries the overwrite hint.
pub(super) fn stored_dialogue(map: &Map) -> Result<Option<Dialogue>, CyberError> {
    let Some(lump) = map.other.iter().find(|lump| lump.name == lumps::DIALOGUE) else {
        return Ok(None);
    };
    let text = core::str::from_utf8(&lump.data).map_err(|_error| {
        CyberError::Format("the DIALOGUE lump is no valid UTF-8".to_owned())
            .with_hint("re-save the lump as plain text; set_dialogue overwrites it")
    })?;
    parse_usdf(text)
        .map(Some)
        .map_err(|error| error.with_hint(OVERWRITE_HINT))
}

/// The hint a stored-lump refusal carries: the lump is ordinary working
/// archive data now, so the fix is to overwrite it.
const OVERWRITE_HINT: &str = "set_dialogue with mode: \"replace_all\" and a valid conversations \
                              list overwrites the lump";

/// Stores `dialogue` as the block's `DIALOGUE` lump: in place when the
/// block already carries one, appended after the other members (which
/// the `UDMF` writer emits before `ENDMAP`) when it does not.
pub(super) fn store_dialogue(map: &mut Map, dialogue: &Dialogue) {
    let written = Lump::new(lumps::DIALOGUE, write_usdf(dialogue).into_bytes());
    let at = map
        .other
        .iter()
        .position(|existing| existing.name == lumps::DIALOGUE);
    if let Some(slot) = at.and_then(|index| map.other.get_mut(index)) {
        *slot = written;
        return;
    }
    map.other.push(written);
}

/// Drops the block's `DIALOGUE` lump, when it carries one.
pub(super) fn drop_dialogue(map: &mut Map) {
    map.other.retain(|lump| lump.name != lumps::DIALOGUE);
}

/// The class names the session's custom sources define, lowercased: the
/// DECORATE actors and `ZScript` classes the readers parse, plus the
/// class names the MAPINFO `DoomEdNums` entries reference. Empty when
/// the session defines no custom classes.
pub(super) fn known_classes(sources: &CustomSources) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for text in &sources.decorate {
        let (classes, _warnings) = decorate::parse_decorate(text);
        names.extend(classes.iter().map(|class| class.name.to_lowercase()));
    }
    for text in &sources.zscript {
        let (classes, _warnings) = zscript::parse(text);
        names.extend(classes.iter().map(|class| class.name.to_lowercase()));
    }
    for text in &sources.mapinfo {
        let (entries, _warnings) = mapinfo::doom_ed_nums(text);
        names.extend(entries.iter().map(|entry| entry.class.to_lowercase()));
    }
    names
}

/// The warnings for the conversations whose actor none of `known`
/// names: one per unknown actor, naming the conversation's path and the
/// session's custom classes (capped). Empty when `known` is empty —
/// the check is skipped rather than guessed when the session defines no
/// custom classes at all.
pub(super) fn actor_warnings(
    conversations: &[Conversation],
    known: &BTreeSet<String>,
) -> Vec<String> {
    if known.is_empty() {
        return Vec::new();
    }
    let listed = class_list(known);
    let mut warnings = Vec::new();
    for (index, conversation) in conversations.iter().enumerate() {
        if conversation.actor.is_empty() || known.contains(&conversation.actor.to_lowercase()) {
            continue;
        }
        warnings.push(format!(
            "conversations[{index}]: actor '{}' is not a known class; \
             the session's custom classes are {listed}",
            conversation.actor
        ));
    }
    warnings
}

/// The known class names as a comma-separated list, capped with a tail
/// counting the rest.
fn class_list(known: &BTreeSet<String>) -> String {
    let shown = known
        .iter()
        .take(LISTED_CLASSES)
        .map(String::as_str)
        .collect::<Vec<&str>>()
        .join(", ");
    let rest = known.len().saturating_sub(LISTED_CLASSES);
    if rest == 0_usize {
        shown
    } else {
        format!("{shown} (+{rest} more)")
    }
}

/// The warnings one dialogue reports: [`crate::wad::usdf::check`]'s
/// rows over its conversations, plus the unknown-actor warnings against
/// the session's custom classes `known` holds.
#[must_use]
pub(super) fn warnings_for(dialogue: &Dialogue, known: &BTreeSet<String>) -> Vec<String> {
    let mut warnings = check(dialogue);
    warnings.extend(actor_warnings(&dialogue.conversations, known));
    warnings
}
