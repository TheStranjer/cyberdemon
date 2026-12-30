//! Unit tests of the engine overlays: the `UZDoom` special table parsing
//! with unique, sorted numbers the `Hexen` table lacks and the Hexen
//! table's category words, the lineage fold of [`hexen_specials_for`] for
//! both registered engines, the owner lookup the lookup warning and
//! the validation message name, and the `UZDoom` thing overlay: its rows
//! parsing with unique, sorted numbers and marker sprites, the ticket's
//! example lights, the category groups, the thing fold keeping the game
//! rows, and the thing owner lookup.

use super::{
    definitions_for_engine, engine_special_owner, engine_specials, engine_thing_owner,
    engine_things, hexen_specials_for,
};
use crate::defs::registry::definitions_for;
use crate::defs::table::Category;
use crate::engine::Engine;
use crate::wad::game::Game;
use alloc::collections::BTreeSet;

/// The number of rows the shipped `UZDoom` overlay carries.
const UZDOOM_ROWS: usize = 176;

/// The number of rows the shipped `UZDoom` thing overlay carries.
const UZDOOM_THING_ROWS: usize = 268;

/// The number of rows the shipped `Hexen` specials table carries.
const HEXEN_ROWS: usize = 86;

/// The eighteen category words the overlay table may carry: the Hexen
/// table's vocabulary, plus the ten words the remaining rows keep
/// (`Floors`, `Ceilings`, `Doors`, `Lines`, `Things`, `Exits`,
/// `PolyObjects`, `Portals`, `Slopes`, `Misc`).
const CATEGORY_WORDS: [&str; 18] = [
    "Ceilings",
    "Doors",
    "Exits",
    "Floors",
    "Floors & Ceilings",
    "Lighting",
    "Lines",
    "Misc",
    "Platforms & Lifts",
    "PolyObjects",
    "Portals",
    "Scripting",
    "Scrollers",
    "Sector",
    "Slopes",
    "Stair Builders",
    "Teleporters",
    "Things",
];

/// Whether `numbers` are in ascending order.
fn is_ascending(numbers: &[u32]) -> bool {
    let mut sorted = numbers.to_vec();
    sorted.sort_unstable();
    sorted == *numbers
}

/// Whether `numbers` hold no repeated value.
fn all_unique(numbers: &[u32]) -> bool {
    let unique: BTreeSet<u32> = numbers.iter().copied().collect();
    unique.len() == numbers.len()
}

#[test]
fn the_uzdoom_table_parses_with_unique_sorted_numbers() {
    let rows = engine_specials(Engine::Uzdoom).expect("the embedded overlay is valid");
    assert_eq!(rows.len(), UZDOOM_ROWS, "the shipped overlay rows");
    assert!(
        rows.iter().all(|row| row.engine == Some(Engine::Uzdoom)),
        "every row carries its engine"
    );
    assert!(
        rows.iter().all(|row| row.game == "zdoom"),
        "every row names the zdoom game column"
    );
    let numbers: Vec<u32> = rows.iter().map(|row| row.number).collect();
    assert!(is_ascending(&numbers), "the file writes the numbers sorted");
    assert!(all_unique(&numbers), "no number repeats");
}

#[test]
fn the_overlay_numbers_are_absent_from_the_hexen_table() {
    let hexen = definitions_for(Game::Hexen).expect("the embedded table is valid");
    let rows = engine_specials(Engine::Uzdoom).expect("the embedded overlay is valid");
    for row in rows {
        assert!(
            hexen.special(row.number).is_none(),
            "special {} collides with a Hexen row",
            row.number
        );
    }
}

#[test]
fn every_row_names_a_known_category_word() {
    let rows = engine_specials(Engine::Uzdoom).expect("the embedded overlay is valid");
    let allowed: BTreeSet<&str> = CATEGORY_WORDS.iter().copied().collect();
    for row in rows {
        assert!(
            allowed.contains(row.category.as_str()),
            "category {:?} is not one of the table's words",
            row.category
        );
    }
}

#[test]
fn vanilla_builds_the_plain_hexen_table() {
    let defs = hexen_specials_for(Engine::Vanilla).expect("the fold over the root");
    assert_eq!(defs.game, Game::Hexen, "the table stays Hexen's");
    assert_eq!(defs.specials.len(), HEXEN_ROWS, "the Hexen rows alone");
    assert!(
        defs.specials.iter().all(|row| row.engine.is_none()),
        "no engine row folds into vanilla"
    );
    let numbers: Vec<u32> = defs.specials.iter().map(|row| row.number).collect();
    assert!(is_ascending(&numbers), "special numbers ascend");
    assert!(all_unique(&numbers), "no number repeats");
}

#[test]
fn uzdoom_folds_its_rows_into_the_hexen_table() {
    let defs = hexen_specials_for(Engine::Uzdoom).expect("the fold over UZDoom");
    let expected = HEXEN_ROWS
        .checked_add(UZDOOM_ROWS)
        .expect("the row counts fit");
    assert_eq!(defs.specials.len(), expected, "both tables' rows");
    let floor = defs.special(160).expect("Sector_Set3DFloor folds in");
    assert_eq!(floor.name, "Sector_Set3DFloor", "the folded row's name");
    assert_eq!(floor.engine, Some(Engine::Uzdoom), "the row's engine");
    let locked = defs.special(13).expect("the Hexen rows keep their place");
    assert_eq!(locked.engine, None, "a Hexen row carries no engine");
    let numbers: Vec<u32> = defs.specials.iter().map(|row| row.number).collect();
    assert!(is_ascending(&numbers), "the merged table stays sorted");
    assert!(all_unique(&numbers), "no number repeats");
}

#[test]
fn the_owner_lookup_names_the_engine_holding_a_number() {
    let (owner, row) = engine_special_owner(160).expect("UZDoom knows 160");
    assert_eq!(owner, Engine::Uzdoom, "the owning engine");
    assert_eq!(row.name, "Sector_Set3DFloor", "the owning row");
    assert!(
        engine_special_owner(13).is_none(),
        "a Hexen number stands in no overlay"
    );
    assert!(
        engine_special_owner(4321).is_none(),
        "no engine knows an invented number"
    );
}

#[test]
fn the_uzdoom_thing_table_parses_with_unique_sorted_numbers() {
    let rows = engine_things(Engine::Uzdoom).expect("the embedded overlay is valid");
    assert_eq!(rows.len(), UZDOOM_THING_ROWS, "the shipped overlay rows");
    assert!(
        rows.iter().all(|row| row.engine == Some(Engine::Uzdoom)),
        "every row carries its engine"
    );
    assert!(
        rows.iter().all(|row| row.game == "zdoom"),
        "every row names the zdoom game column"
    );
    let kinds: Vec<u32> = rows.iter().map(|row| row.kind).collect();
    assert!(is_ascending(&kinds), "the file writes the numbers sorted");
    assert!(all_unique(&kinds), "no number repeats");
    let names: BTreeSet<&str> = rows.iter().map(|row| row.name.as_str()).collect();
    assert_eq!(names.len(), rows.len(), "no name repeats");
}

#[test]
fn the_engine_things_draw_as_markers() {
    let rows = engine_things(Engine::Uzdoom).expect("the embedded overlay is valid");
    assert!(
        rows.iter()
            .all(|row| row.sprite.is_empty() && row.frame == '-' && !row.hanging),
        "the dash sprite parses to no sprite, the dash frame and flag pass through"
    );
}

#[test]
fn the_example_lights_read_as_ticketed() {
    let rows = engine_things(Engine::Uzdoom).expect("the embedded overlay is valid");
    let examples: [(u32, &str); 6] = [
        (9800, "PointLight"),
        (9811, "PointLightPulseAdditive"),
        (9833, "SectorPointLightAttenuated"),
        (9840, "SpotLight"),
        (9843, "SectorSpotLight"),
        (9874, "SpotLightFlickerRandomAttenuated"),
    ];
    for (kind, name) in examples {
        let row = rows
            .iter()
            .find(|row| row.kind == kind)
            .unwrap_or_else(|| panic!("type {kind} is in the table"));
        assert_eq!(row.name, name, "type {kind}");
    }
}

#[test]
fn the_thing_categories_group_as_the_ticket_names() {
    let rows = engine_things(Engine::Uzdoom).expect("the embedded overlay is valid");
    let words: BTreeSet<&str> = rows.iter().map(|row| row.category.as_str()).collect();
    let expected: BTreeSet<&str> = [
        "Slopes",
        "Cameras",
        "Portals",
        "Polyobjects",
        "Bridges",
        "Map Spots",
        "Effects",
        "Monsters",
        "Sector Actions",
        "Sounds",
        "Lights",
    ]
    .into_iter()
    .collect();
    assert_eq!(words, expected, "the file carries the group titles");
    for row in rows {
        let group = if row.category == "Monsters" {
            Category::Monsters
        } else {
            Category::Other
        };
        assert_eq!(
            row.group, group,
            "{:?} groups as the parser decides once",
            row.category
        );
    }
}

#[test]
fn the_thing_fold_keeps_the_game_rows_and_adds_the_rest() {
    let doom = definitions_for(Game::Doom2).expect("the embedded table is valid");
    let folded = definitions_for_engine(Game::Doom2, Engine::Uzdoom).expect("the fold builds");
    assert_eq!(
        folded.things.len(),
        doom.things
            .len()
            .checked_add(UZDOOM_THING_ROWS)
            .expect("the row counts fit"),
        "the Doom table knows none of the overlay numbers"
    );
    let camera = folded.thing(9025).expect("the overlay row folds in");
    assert_eq!(camera.name, "SecurityCamera", "the folded row");
    assert_eq!(camera.engine, Some(Engine::Uzdoom), "its engine");
    let imp = folded.thing(3001).expect("the game row stands");
    assert!(imp.engine.is_none(), "a game row carries no engine");
    let kinds: Vec<u32> = folded.things.iter().map(|row| row.kind).collect();
    assert!(is_ascending(&kinds), "the merged table stays sorted");
    assert!(all_unique(&kinds), "no number repeats");
}

#[test]
fn the_thing_fold_lets_the_game_table_win_a_shared_number() {
    let hexen = definitions_for(Game::Hexen).expect("the embedded table is valid");
    let folded = definitions_for_engine(Game::Hexen, Engine::Uzdoom).expect("the fold builds");
    let bridge = folded.thing(118).expect("Hexen knows 118");
    assert_eq!(
        bridge.name, "Glitter Bridge",
        "the Hexen row stays over the engine's ZBridge"
    );
    assert!(bridge.engine.is_none(), "the game row carries no engine");
    assert_eq!(
        folded.things.len(),
        hexen
            .things
            .len()
            .checked_add(UZDOOM_THING_ROWS)
            .expect("the row counts fit")
            .checked_sub(1)
            .expect("one number is shared"),
        "every overlay row but 118 joins the Hexen table"
    );
}

#[test]
fn the_thing_owner_lookup_names_the_engine_holding_a_type() {
    let (owner, row) = engine_thing_owner(9025).expect("UZDoom knows 9025");
    assert_eq!(owner, Engine::Uzdoom, "the owning engine");
    assert_eq!(row.name, "SecurityCamera", "the owning row");
    assert!(
        engine_thing_owner(3001).is_none(),
        "a game number stands in no overlay"
    );
    assert!(
        engine_thing_owner(4242).is_none(),
        "no engine knows an invented type"
    );
}
