//! The pure `ZIP`/`PK3` archive core: the entry type, the safety limits
//! and the re-exports of the reading and writing entry points.
//!
//! `UZDoom` loads mods as `PK3` files, which are plain `ZIP` archives, so
//! [`read_zip`] turns the bytes of one into a `Vec` of [`ZipEntry`]s — the
//! normalized path and the decompressed bytes of every file in the central
//! directory, in directory order — [`write_zip`] turns entries back into
//! the deterministic bytes of one, and [`is_zip`] answers whether a buffer
//! even looks like a `ZIP`. The walking itself lives in the private `read`
//! and `write` submodules; opening a `PK3` through a tool is a later
//! ticket, and nothing here knows about MCP or sessions.
//!
//! The limits below bound what one archive may ask the reader to hold:
//! beyond them [`read_zip`] reports
//! [`crate::error::CyberError::LimitExceeded`] instead of growing.

mod read;
mod write;

#[cfg(test)]
mod tests;

pub use read::{is_zip, read_zip};
pub use write::write_zip;

/// The most entries one archive may declare.
pub const MAX_ENTRIES: usize = 0xFFFE;

/// The most uncompressed bytes one entry may declare.
pub const MAX_UNCOMPRESSED_PER_ENTRY: usize = 256 * 1024 * 1024;

/// The most uncompressed bytes every entry together may add up to.
pub const MAX_TOTAL_UNCOMPRESSED: usize = 1024 * 1024 * 1024;

/// One file inside a `ZIP`/`PK3` archive: its path and its bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ZipEntry {
    /// The normalized `UTF-8` path: backslashes turned into slashes,
    /// leading slashes and `./` stripped, never a `..` segment.
    pub path: String,
    /// The decompressed payload, checked against the central header's
    /// size and `CRC32`.
    pub data: Vec<u8>,
}
