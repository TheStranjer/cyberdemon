//! WAD format building blocks: lump names, little-endian byte access and
//! the in-memory archive.
//!
//! [`name::LumpName`] is the eight-character, case-insensitive identity a
//! WAD directory entry carries; [`bytes::Reader`], [`bytes::Writer`] and the
//! free helpers there are the bounds-checked little-endian cursor and sink
//! every format parser composes. [`archive::Wad`] ties both into a whole
//! archive: [`Wad::parse`], [`Wad::to_bytes`] and [`Wad::read_file`] read
//! and write real files. [`classify::analyze`] walks a directory and reports
//! every lump's namespace, map membership and type hint, and
//! [`game::detect_game`] names the game a directory of lump names
//! identifies. [`map`] holds the typed, format-neutral map model with its
//! binary `Doom` and `Hexen` codecs and its `UDMF` mapping, [`mod@diff`]
//! compares two directories lump by lump and map block by map block,
//! [`optimize`] plans the working archive's redundant-lump cleanup over
//! the base and merged snapshots, [`acs`] lists a compiled `ACS`
//! `BEHAVIOR` lump's scripts, functions and libraries,
//! [`udmf`] the `UDMF` `TEXTMAP` grammar as a
//! document of blocks and key/value pairs, [`usdf`] the `USDF` dialogue
//! core: the typed conversation model of a map's `DIALOGUE` lump with its
//! parser, writer and checks, [`zip`] the pure `ZIP`/`PK3`
//! archive reader that turns a `PK3` into a list of paths and payloads, and
//! [`lumps`] the well-known lump names with the named sets of them that
//! carry engine meaning. Nothing in this module knows
//! about MCP or sessions; it is pure data.

pub mod acs;
pub mod archive;
pub mod bytes;
pub mod classify;
pub mod diff;
pub mod game;
pub mod lumps;
pub mod map;
pub mod name;
pub mod optimize;
pub mod textures;
pub mod udmf;
pub mod usdf;
pub mod zip;

pub use acs::{AcsModule, AcsScript, parse_behavior};
pub use archive::{Lump, Wad, WadKind};
pub use classify::{
    Analysis, LumpInfo, LumpKind, MapBlock, MapFormat, Namespace, analyze, is_doom_patch,
};
pub use diff::{
    Diff, LumpDiff, MapCounts, MapDiff, Mode, Status, Summary, diff, fnv1a64, same_content,
};
pub use game::{Game, detect_game, sky_flat};
pub use name::LumpName;
pub use textures::{
    PatchRef, TextureDef, TextureLayout, TextureLump, dropped_references, parse_pnames,
    parse_texture_lump, remap_patches, write_pnames, write_texture_lump,
};
pub use udmf::{
    UdmfBlock, UdmfDoc, UdmfValue, decimal_to_rounded_int, has_fraction, parse_udmf, write_udmf,
};
pub use usdf::{Choice, Conversation, Dialogue, ItemAmount, Page, check, parse_usdf, write_usdf};
pub use zip::{ZipEntry, is_zip, read_zip};
