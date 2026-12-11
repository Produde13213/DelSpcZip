//! `delspczip` — ZIP tooling that gives you back the disk space it eats.
//!
//! The headline feature is [`extract`]: while an archive is being unpacked, the
//! bytes that have already been consumed are released on disk, so peak usage
//! stays near `max(archive, contents)` instead of `archive + contents`.

pub mod archive;
pub mod cli;
pub mod create;
pub mod disk;
pub mod extract;
pub mod journal;
pub mod reclaim;
pub mod timeutil;
pub mod ui;

#[cfg(windows)]
pub mod shell;

pub use extract::{run as extract_archive, ExtractOptions, ExtractReport};
