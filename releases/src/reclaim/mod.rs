//! Giving archive bytes back to the filesystem.
//!
//! A ZIP is one contiguous file, so a byte range that has already been extracted can
//! never be needed again. Instead of rewriting the file (which would cost another full
//! copy), the range is turned into a hole: the file keeps its size and layout, later
//! entries stay readable, and the clusters go back to the volume.
//!
//! Only an entry's *payload* is released. Local headers and the central directory stay
//! intact, so an interrupted run can still be scanned and resumed.

use std::fs::{File, OpenOptions};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context, Result};

use crate::disk;

#[cfg(windows)]
#[path = "windows.rs"]
mod imp;
#[cfg(unix)]
#[path = "unix.rs"]
mod imp;

/// Whether this volume can give space back while the file stays open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Support {
    /// Hole punching is available on this filesystem.
    Sparse(String),
    /// Not available, with the reason to show the user.
    Unsupported(String),
}

impl Support {
    pub fn is_supported(&self) -> bool {
        matches!(self, Support::Sparse(_))
    }

    pub fn describe(&self) -> String {
        match self {
            Support::Sparse(fs) => format!("supported ({fs})"),
            Support::Unsupported(reason) => format!("not supported ({reason})"),
        }
    }
}

/// Check whether the archive lives on a filesystem that supports hole punching.
pub fn support(archive: &Path) -> Support {
    match disk::filesystem_name(archive) {
        Some(name) if disk::supports_sparse(archive) == Some(true) => Support::Sparse(name),
        Some(name) => Support::Unsupported(name),
        None => Support::Unsupported("unknown filesystem".to_string()),
    }
}

/// A handle that hands consumed ranges of an archive back to the volume.
#[derive(Debug)]
pub struct Reclaimer {
    file: File,
    released: AtomicU64,
}

impl Reclaimer {
    /// Open the archive for writing and mark it sparse where the platform requires it.
    pub fn attach(archive: &Path) -> Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(archive)
            .with_context(|| {
                format!(
                    "cannot open {} for writing, which is required to release space",
                    archive.display()
                )
            })?;
        imp::prepare(&file)
            .with_context(|| format!("cannot enable sparse mode on {}", archive.display()))?;
        Ok(Self {
            file,
            released: AtomicU64::new(0),
        })
    }

    /// Total bytes handed back so far.
    pub fn released(&self) -> u64 {
        self.released.load(Ordering::Relaxed)
    }

    /// Release `[start, start + len)`. Safe to call from several threads at once:
    /// the ranges are disjoint by construction.
    pub fn punch(&self, start: u64, len: u64) -> Result<()> {
        if len == 0 {
            return Ok(());
        }
        imp::punch(&self.file, start, len)
            .with_context(|| format!("cannot release archive bytes {start}..{}", start + len))?;
        self.released.fetch_add(len, Ordering::Relaxed);
        Ok(())
    }
}
