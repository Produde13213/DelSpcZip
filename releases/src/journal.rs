//! A tiny append-only journal so an interrupted extraction can be resumed.
//!
//! Space is released *after* an entry has been written, flushed and CRC-checked, and
//! the journal records that entry *before* its bytes are released. A crash therefore
//! loses at most some reclaimable space, never data.

use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde_json::{json, Value};

const FORMAT_VERSION: u32 = 1;

/// Journal file placed next to the archive: `<archive>.dzip-journal`.
pub fn journal_path(archive: &Path) -> PathBuf {
    let mut name = archive.as_os_str().to_owned();
    name.push(".dzip-journal");
    PathBuf::from(name)
}

#[derive(Debug)]
pub struct Journal {
    path: PathBuf,
    out: Option<File>,
    done: HashSet<usize>,
}

impl Journal {
    /// Open (or create) the journal for `archive`.
    ///
    /// When `reset` is set, or no journal exists, a new one is written. When one exists
    /// it must describe the same archive, otherwise the run is refused.
    pub fn open(archive: &Path, archive_len: u64, reset: bool) -> Result<Self> {
        let path = journal_path(archive);
        let mut done = HashSet::new();

        if path.exists() && !reset {
            let existing = std::fs::read_to_string(&path)
                .with_context(|| format!("cannot read {}", path.display()))?;
            let mut lines = existing.lines().filter(|line| !line.trim().is_empty());
            let header: Option<Value> = lines
                .next()
                .and_then(|line| serde_json::from_str(line).ok());
            match header {
                Some(value)
                    if value.get("v").and_then(Value::as_u64) == Some(FORMAT_VERSION as u64) =>
                {
                    let recorded_len = value.get("len").and_then(Value::as_u64).unwrap_or(0);
                    if recorded_len != archive_len {
                        bail!(
                            "the resume journal {} belongs to a different archive size ({} vs {} bytes); re-run with --reset to start over",
                            path.display(),
                            recorded_len,
                            archive_len
                        );
                    }
                    for line in lines {
                        let Ok(value) = serde_json::from_str::<Value>(line) else {
                            continue;
                        };
                        if let Some(index) = value.get("i").and_then(Value::as_u64) {
                            done.insert(index as usize);
                        }
                    }
                }
                _ => bail!(
                    "cannot understand the resume journal {}; re-run with --reset to start over",
                    path.display()
                ),
            }
        } else {
            let mut fresh = OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .open(&path)
                .with_context(|| format!("cannot create {}", path.display()))?;
            writeln!(
                fresh,
                "{}",
                json!({ "v": FORMAT_VERSION, "len": archive_len })
            )?;
            fresh.flush()?;
        }

        let out = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .with_context(|| format!("cannot open {}", path.display()))?;

        Ok(Self {
            path,
            out: Some(out),
            done,
        })
    }

    /// A journal that lives only in memory; used when the archive directory is read-only.
    pub fn memory_only() -> Self {
        Self {
            path: PathBuf::new(),
            out: None,
            done: HashSet::new(),
        }
    }

    pub fn is_done(&self, index: usize) -> bool {
        self.done.contains(&index)
    }

    /// Record that an entry has been written and verified.
    pub fn mark_done(&mut self, index: usize) -> Result<()> {
        if !self.done.insert(index) {
            return Ok(());
        }
        if let Some(out) = self.out.as_mut() {
            writeln!(out, "{}", json!({ "i": index }))?;
            out.flush()?;
        }
        Ok(())
    }

    /// Remove the journal once the archive has been fully unpacked.
    pub fn finish(mut self) -> Result<()> {
        self.out.take();
        if self.path.as_os_str().is_empty() {
            return Ok(());
        }
        match std::fs::remove_file(&self.path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(err).with_context(|| format!("cannot remove {}", self.path.display())),
        }
    }
}
