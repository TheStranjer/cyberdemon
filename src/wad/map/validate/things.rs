//! Thing checks over a decoded [`Map`]: the player starts a map needs to
//! spawn anyone at all, the coop starts it is better to have, thing types
//! the session's definitions do not know, and things standing in the void
//! outside every sector.
//!
//! The type check uses [`Context::definitions`] - the built-in game table
//! folded with the session engine's thing rows and the loaded archives'
//! DEHACKED, DECORATE/`ZScript` and MAPINFO customs - so a total
//! conversion's own numbers stay quiet. A type the consulted table lacks
//! but another engine's overlay knows is reported with the engine that
//! carries it and the `set_engine` call that folds it in.

use alloc::format;
use alloc::vec;
use alloc::vec::Vec;

use super::{Context, Issue, Severity, listed};
use crate::defs::engine_thing_owner;
use crate::named::Named as _;
use crate::wad::map::consts::PLAYER1_START;
use crate::wad::map::geometry::SectorIndex;
use crate::wad::map::model::Map;

/// The cooperative starts a map without them cannot host `coop`.
const COOP_STARTS: [i32; 3] = [2, 3, 4];

/// Whether the map holds a thing of type `kind`.
fn holds_thing(map: &Map, kind: i32) -> bool {
    map.things.iter().any(|placed| placed.kind == kind)
}

/// Maps without any thing of type 1.
pub(super) fn no_player1_start(map: &Map) -> Vec<Issue> {
    if holds_thing(map, PLAYER1_START) {
        return Vec::new();
    }
    vec![Issue::new(
        Severity::Error,
        format!(
            "no player 1 start: the map holds no thing of type {PLAYER1_START}, so no player can \
             spawn; add thing type 1 standing inside a sector (add_thing), then validate again"
        ),
    )]
}

/// Maps missing one or more of the coop starts (types 2 to 4).
pub(super) fn missing_coop_starts(map: &Map) -> Vec<Issue> {
    let missing: Vec<i32> = COOP_STARTS
        .into_iter()
        .filter(|kind| !holds_thing(map, *kind))
        .collect();
    if missing.is_empty() {
        return Vec::new();
    }
    vec![Issue::new(
        Severity::Info,
        format!(
            "coop starts are missing: no thing of type {}, so the map hosts one player only; \
             add one thing of each missing type near the player 1 start (add_thing) to host coop",
            listed(&missing)
        ),
    )]
}

/// Things whose type number no session definition lists.
pub(super) fn unknown_thing_type(map: &Map, context: &Context<'_>) -> Vec<Issue> {
    map.things
        .iter()
        .enumerate()
        .filter(|&(_, placed)| {
            !u32::try_from(placed.kind).is_ok_and(|kind| context.definitions.thing(kind).is_some())
        })
        .map(|(index, placed)| {
            Issue::new(Severity::Warning, unknown_thing_message(index, placed.kind))
                .thing(&[index])
                .at(placed.x, placed.y)
        })
        .collect()
}

/// The [`unknown_thing_type`] message for one thing: the plain refusal,
/// plus — when another engine's overlay table knows the type — the engine
/// that carries it and the `set_engine` call that folds its rows in. The
/// session engine's own rows already stand in the consulted table, so a
/// found owner is always another engine.
fn unknown_thing_message(index: usize, kind: i32) -> String {
    let base =
        format!("thing {index} has type {kind}, which the session's definitions do not list");
    let Ok(number) = u32::try_from(kind) else {
        return base;
    };
    match engine_thing_owner(number) {
        Some((owner, row)) => format!(
            "{base}; type {number} is {} in {}: call set_engine with \"{}\"",
            row.name,
            owner.label(),
            owner.name()
        ),
        None => base,
    }
}

/// One sector's bounding box `(min_x, min_y, max_x, max_y)`.
type Box4 = (i32, i32, i32, i32);

/// Whether any sector's bounding box holds the point: containment
/// implies the box, so the exact even-odd test only ever runs where a
/// box already passes.
fn in_some_bbox(boxes: &[Option<Box4>], x: i32, y: i32) -> bool {
    boxes
        .iter()
        .flatten()
        .any(|&(min_x, min_y, max_x, max_y)| min_x <= x && x <= max_x && min_y <= y && y <= max_y)
}

/// Things standing outside every sector: the engine spawns them into the
/// void, no floor is found under them and editors cannot place the camera
/// on them in `3D`.
///
/// One [`SectorIndex`] answers both the sector-bbox pre-filter and every
/// thing's containment; nothing is scanned per thing or per sector.
pub(super) fn thing_outside_map(map: &Map) -> Vec<Issue> {
    let geometry = SectorIndex::new(map);
    let boxes: Vec<Option<Box4>> = map
        .sectors
        .iter()
        .enumerate()
        .map(|(sector, _)| geometry.bbox(sector))
        .collect();
    map.things
        .iter()
        .enumerate()
        .filter(|&(_, placed)| {
            !in_some_bbox(&boxes, placed.x, placed.y)
                || geometry
                    .point_in_sector(i64::from(placed.x), i64::from(placed.y))
                    .is_none()
        })
        .map(|(index, placed)| {
            Issue::new(
                Severity::Warning,
                format!(
                    "thing {index} at x {}, y {} stands outside every sector: nothing holds \
                     it; move it into a room (edit_thing) or remove it",
                    placed.x, placed.y,
                ),
            )
            .thing(&[index])
            .at(placed.x, placed.y)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::{missing_coop_starts, no_player1_start, thing_outside_map, unknown_thing_type};
    use crate::defs::{definitions_for, definitions_for_engine};
    use crate::engine::Engine;
    use crate::wad::classify::MapFormat;
    use crate::wad::game::Game;
    use crate::wad::map::common::fixtures::{name, room, side, solid_line, vertex};
    use crate::wad::map::model::{Map, Thing};
    use crate::wad::map::validate::{Context, ResourceIndex};
    use crate::wad::name::LumpName;

    /// A thing of `kind` at `x`/`y`.
    const fn thing_at(kind: i32, x: i32, y: i32) -> Thing {
        Thing {
            tid: 0,
            x,
            y,
            z: 0,
            angle: 0,
            kind,
            flags: 7,
            special: 0,
            args: [0; 5],
            extra: alloc::collections::BTreeMap::new(),
        }
    }

    /// A `Doom` map holding only `things`.
    fn map_with(things: Vec<Thing>) -> Map {
        Map {
            name: LumpName::parse("MAP01").expect("test names are valid"),
            format: MapFormat::Doom,
            udmf_namespace: None,
            things,
            ..Default::default()
        }
    }

    /// The built-in DOOM II and `Hexen` rows every context test needs.
    fn tables() -> (crate::defs::Definitions, crate::defs::Definitions) {
        (
            definitions_for(Game::Doom2).expect("the embedded Doom II table is valid"),
            definitions_for(Game::Hexen).expect("the embedded Hexen table is valid"),
        )
    }

    #[test]
    fn no_player1_start_reports_maps_without_type_1() {
        let empty = map_with(Vec::new());
        let issues = no_player1_start(&empty);
        let issue = issues.first().expect("no start, one error");
        assert!(issue.things.is_empty(), "nothing to point at");
        assert!(
            issue.message.contains("no player 1 start") && issue.message.contains("type 1"),
            "the message names the missing start and its number: {}",
            issue.message
        );
        assert!(
            issue.message.contains("add thing type 1") && issue.message.contains("add_thing"),
            "the message says what to do and with which tool: {}",
            issue.message
        );
        let monster = map_with(vec![thing_at(3001, 100, 100)]);
        assert_eq!(no_player1_start(&monster).len(), 1, "an imp is not a start");
        let solo = map_with(vec![thing_at(3001, 100, 100), thing_at(1, 64, 64)]);
        assert!(no_player1_start(&solo).is_empty(), "the start settles it");
    }

    #[test]
    fn missing_coop_starts_lists_only_the_absent_numbers() {
        let solo = map_with(vec![thing_at(1, 64, 64)]);
        let issues = missing_coop_starts(&solo);
        let issue = issues.first().expect("a solo start misses the coop set");
        assert!(
            issue.message.contains("2, 3, 4"),
            "all three numbers are missing: {}",
            issue.message
        );
        assert!(
            issue.message.contains("add_thing"),
            "the row names the tool that fixes it: {}",
            issue.message
        );
        let mut partial = solo;
        partial.things.push(thing_at(2, 64, 96));
        partial.things.push(thing_at(4, 64, 128));
        let fewer = missing_coop_starts(&partial);
        let row = fewer.first().expect("type 3 is still missing");
        assert!(
            row.message.contains("no thing of type 3"),
            "only 3 is named: {}",
            row.message
        );
        partial.things.push(thing_at(3, 64, 160));
        assert!(
            missing_coop_starts(&partial).is_empty(),
            "types 1 to 4 present: nothing to say"
        );
    }

    #[test]
    fn unknown_thing_type_names_the_unlisted_numbers() {
        let (doom, hexen) = tables();
        let resources = ResourceIndex::default();
        let context = Context {
            definitions: &doom,
            hexen_specials: &hexen,
            resources: &resources,
            sky_flat: crate::wad::map::consts::SKY_FLAT,
        };
        let mut map = map_with(vec![thing_at(1, 64, 64), thing_at(3001, 384, 128)]);
        assert!(
            unknown_thing_type(&map, &context).is_empty(),
            "types 1 and 3001 are DOOM II rows"
        );
        map.things.push(thing_at(30_010, 10, 10));
        let issues = unknown_thing_type(&map, &context);
        let issue = issues.first().expect("30010 is not a DOOM II type");
        assert_eq!(issue.things, vec![2], "the offending thing is attached");
        assert_eq!(issue.x, Some(10_i32), "and its position");
        assert_eq!(issue.y, Some(10_i32), "in map units");
        assert!(
            issue.message.contains("30010"),
            "the message names the type: {}",
            issue.message
        );
        map.things.push(thing_at(-5, 20, 20));
        let more = unknown_thing_type(&map, &context);
        assert_eq!(more.len(), 2, "a negative type cannot be a row");
    }

    #[test]
    fn a_type_another_engine_knows_names_that_engine() {
        let (doom, hexen) = tables();
        let resources = ResourceIndex::default();
        let context = Context {
            definitions: &doom,
            hexen_specials: &hexen,
            resources: &resources,
            sky_flat: crate::wad::map::consts::SKY_FLAT,
        };
        let map = map_with(vec![thing_at(1, 64, 64), thing_at(9_025, 10, 10)]);
        let issues = unknown_thing_type(&map, &context);
        let issue = issues.first().expect("9025 is no DOOM II type");
        assert!(
            issue.message.contains("SecurityCamera")
                && issue.message.contains("UZDoom")
                && issue.message.contains("set_engine"),
            "the message names the engine and the call that folds it in: {}",
            issue.message
        );
        let invented = map_with(vec![thing_at(4_242, 10, 10)]);
        let plain = unknown_thing_type(&invented, &context);
        let first = plain.first().expect("one issue");
        assert!(
            first.message.ends_with("do not list"),
            "a type no engine knows keeps the plain message: {}",
            first.message
        );
    }

    #[test]
    fn an_engine_type_the_session_engine_knows_stays_quiet() {
        let folded = definitions_for_engine(Game::Doom2, Engine::Uzdoom).expect("the fold builds");
        let (_, hexen) = tables();
        let resources = ResourceIndex::default();
        let context = Context {
            definitions: &folded,
            hexen_specials: &hexen,
            resources: &resources,
            sky_flat: crate::wad::map::consts::SKY_FLAT,
        };
        let map = map_with(vec![thing_at(1, 64, 64), thing_at(9_025, 10, 10)]);
        assert!(
            unknown_thing_type(&map, &context).is_empty(),
            "the uzdoom fold lists the camera"
        );
    }

    /// A closed 128-square room on sector 0 holding `things`, for the
    /// containment check.
    fn ring(things: Vec<Thing>) -> Map {
        Map {
            name: name("MAP01"),
            format: MapFormat::Doom,
            things,
            vertices: vec![
                vertex(0, 0),
                vertex(128, 0),
                vertex(128, 128),
                vertex(0, 128),
            ],
            linedefs: vec![
                solid_line(0, 1, 0),
                solid_line(1, 2, 0),
                solid_line(2, 3, 0),
                solid_line(3, 0, 0),
            ],
            sidedefs: vec![side("-", "-", "WALL1", 0)],
            sectors: vec![room(0, 128, 160, 0)],
            ..Default::default()
        }
    }

    #[test]
    fn thing_outside_map_finds_only_the_spawn_in_the_void() {
        let placed = ring(vec![
            thing_at(1, 64, 64),
            thing_at(3001, 200, 64),
            thing_at(2, 0, 64),
        ]);
        let issues = thing_outside_map(&placed);
        let issue = issues.first().expect("the void thing reports");
        assert_eq!(issues.len(), 1, "only the thing at x 200: {issues:?}");
        assert_eq!(issue.things, vec![1_usize], "the void spawn");
        assert_eq!(issue.x, Some(200_i32), "and its place in the void");
        assert_eq!(issue.y, Some(64_i32), "in map units");
        assert!(
            issue.message.contains("outside every sector"),
            "the message explains: {}",
            issue.message
        );
        let inside_only = ring(vec![thing_at(1, 64, 64)]);
        assert!(
            thing_outside_map(&inside_only).is_empty(),
            "a spawn in the room sits on a floor"
        );
        let nowhere = map_with(vec![thing_at(1, 10, 10)]);
        assert_eq!(
            thing_outside_map(&nowhere).len(),
            1,
            "a map without geometry holds nothing"
        );
    }

    #[test]
    fn a_sector_whose_boundary_never_resolves_holds_nobody() {
        let mut broken = ring(vec![thing_at(1, 64, 64)]);
        for line in &mut broken.linedefs {
            line.v2 = 999;
        }
        assert_eq!(
            thing_outside_map(&broken).len(),
            1,
            "no endpoint resolves: the indexed bbox arm reports the spawn \
             lost exactly as the old per-sector scan did"
        );
    }

    #[test]
    fn a_thing_exactly_on_the_front_wall_stands_inside() {
        let on_wall = ring(vec![thing_at(1, 0, 64), thing_at(2, 128, 64)]);
        assert!(
            thing_outside_map(&on_wall).is_empty(),
            "the shared-wall point belongs to the sector that fronts the \
             line: the index's front-side rule keeps both spawns inside"
        );
    }
}
