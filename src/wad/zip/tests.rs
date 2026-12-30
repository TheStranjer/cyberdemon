//! Tests for the `ZIP`/`PK3` core: [`read`] walks archives built by hand
//! through the reader, and [`write`] turns entries into archives, reads
//! them back, checks the byte layout and works every refusal.

mod read;
mod write;
