//! Scanning an archive: entry metadata plus where every entry physically lives.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};

use anyhow::{anyhow, bail, Context, Result};
use zip::result::ZipError;
use zip::{CompressionMethod, DateTime, ExtraField, ZipArchive};

/// One archive entry, with the byte range it occupies inside the archive.
#[derive(Debug, Clone)]
pub struct EntryInfo {
    /// Index inside the central directory.
    pub index: usize,
    /// Name as stored, for display.
    pub name: String,
    /// Sanitised relative path (`None` for entries that would escape the output directory).
    pub rel_path: Option<PathBuf>,
    pub is_dir: bool,
    pub is_symlink: bool,
    pub encrypted: bool,
    /// True when the entry uses WinZip AES rather than the legacy ZipCrypto.
    pub aes: bool,
    pub method: CompressionMethod,
    pub crc32: u32,
    pub size: u64,
    pub compressed_size: u64,
    /// Offset of the local file header.
    pub header_start: u64,
    /// Offset of the first compressed byte.
    pub data_start: u64,
    pub unix_mode: Option<u32>,
    pub modified: Option<DateTime>,
}

impl EntryInfo {
    /// Offset just past the compressed payload of this entry.
    pub fn data_end(&self) -> u64 {
        self.data_start.saturating_add(self.compressed_size)
    }
}

/// Everything `dzip` needs to know about an archive before touching it.
#[derive(Debug)]
pub struct ArchiveScan {
    pub path: PathBuf,
    /// Length of the archive file in bytes.
    pub len: u64,
    /// Offset where the central directory starts; the last useful boundary for reclaiming.
    pub central_directory_start: u64,
    pub entries: Vec<EntryInfo>,
}

impl ArchiveScan {
    pub fn has_encrypted(&self) -> bool {
        self.entries.iter().any(|e| e.encrypted)
    }

    pub fn file_count(&self) -> usize {
        self.entries.iter().filter(|e| !e.is_dir).count()
    }

    pub fn total_uncompressed(&self) -> u64 {
        self.entries
            .iter()
            .filter(|e| !e.is_dir)
            .map(|e| e.size)
            .sum()
    }

    pub fn total_compressed(&self) -> u64 {
        self.entries.iter().map(|e| e.compressed_size).sum()
    }

    /// Extra free space that extracting with space release needs, on the same volume.
    ///
    /// While entry `j` is being written, the disk holds the archive minus everything
    /// already released, plus everything written so far. The peak of that sum is what
    /// has to fit. Computed from the real entry layout, not a ratio.
    pub fn peak_extra(&self) -> u64 {
        let mut compressed_before = 0u64;
        let mut peak = 0u64;
        for index in self.physical_order() {
            let entry = &self.entries[index];
            peak = peak.max(entry.size.saturating_sub(compressed_before));
            compressed_before += entry.compressed_size;
        }
        peak
    }

    /// File entries in the order their bytes appear on disk.
    ///
    /// Extracting in this order is what makes early space release possible: once an
    /// entry has been written, every byte before the next entry is dead weight.
    pub fn physical_order(&self) -> Vec<usize> {
        let mut order: Vec<usize> = (0..self.entries.len())
            .filter(|i| !self.entries[*i].is_dir && self.entries[*i].rel_path.is_some())
            .collect();
        order.sort_by_key(|i| (self.entries[*i].data_start, self.entries[*i].index));
        order
    }
}

/// Read the central directory and resolve the physical location of every entry.
///
/// No password is needed: the central directory is not encrypted. Only reading an
/// entry's payload requires one.
pub fn scan(path: &Path) -> Result<ArchiveScan> {
    let len = std::fs::metadata(path)
        .with_context(|| format!("cannot read {}", path.display()))?
        .len();
    if len < 22 {
        bail!("{} is too small to be a ZIP archive", path.display());
    }

    let file = File::open(path).with_context(|| format!("cannot open {}", path.display()))?;
    let mut zip = ZipArchive::new(file)
        .with_context(|| format!("{} is not a readable ZIP archive", path.display()))?;
    let central_directory_start = zip.central_directory_start();

    // A second handle, used only to read local headers when the crate has not cached their offset.
    let mut raw = File::open(path).with_context(|| format!("cannot open {}", path.display()))?;

    let mut entries = Vec::with_capacity(zip.len());
    for index in 0..zip.len() {
        let file = zip
            .by_index_raw(index)
            .with_context(|| format!("cannot read entry #{index} of {}", path.display()))?;

        let header_start = file.header_start();
        let name = file
            .mangled_name()
            .map(|path| path.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| String::from_utf8_lossy(file.name_raw()).into_owned());
        // `enclosed_name` strips the root and drive, so look at the raw name: an entry
        // with an absolute path is not something a real archiver writes. Refuse it like
        // zip-slip instead of silently rewriting it.
        let raw_name = String::from_utf8_lossy(file.name_raw()).replace('\\', "/");
        let rel_path = file
            .enclosed_name()
            .filter(|_| !is_absolute_name(&raw_name));
        let data_start = match file.data_start() {
            Some(offset) => offset,
            None => resolve_data_start(&mut raw, header_start)?,
        };
        let aes = file
            .extra_data_fields()
            .any(|field| matches!(field, ExtraField::AeXEncryption(_)));

        entries.push(EntryInfo {
            index,
            name,
            rel_path,
            is_dir: file.is_dir(),
            is_symlink: file.is_symlink(),
            encrypted: file.encrypted(),
            aes,
            method: file.compression(),
            crc32: file.crc32(),
            size: file.size(),
            compressed_size: file.compressed_size(),
            header_start,
            data_start,
            unix_mode: file.unix_mode(),
            modified: file.last_modified(),
        });
    }

    Ok(ArchiveScan {
        path: path.to_path_buf(),
        len,
        central_directory_start,
        entries,
    })
}

/// Compute the offset of an entry's payload from its local file header.
fn is_absolute_name(name: &str) -> bool {
    let path = Path::new(name);
    path.is_absolute()
        || matches!(
            path.components().next(),
            Some(Component::RootDir | Component::Prefix(_))
        )
}

fn resolve_data_start(raw: &mut File, header_start: u64) -> Result<u64> {
    raw.seek(SeekFrom::Start(header_start))?;
    let mut header = [0u8; 30];
    raw.read_exact(&mut header)
        .with_context(|| format!("truncated local header at offset {header_start}"))?;
    if &header[..4] != b"PK\x03\x04" {
        bail!("corrupt local file header at offset {header_start}");
    }
    let name_len = u16::from_le_bytes([header[26], header[27]]) as u64;
    let extra_len = u16::from_le_bytes([header[28], header[29]]) as u64;
    Ok(header_start + 30 + name_len + extra_len)
}

/// Turn a `zip` error for one entry into a message a user can act on.
pub fn entry_error(name: &str, encrypted: bool, err: ZipError) -> anyhow::Error {
    match err {
        ZipError::InvalidPassword => anyhow!("wrong password for {name}"),
        other if encrypted => anyhow!("cannot read {name}: {other} (wrong password?)"),
        other => anyhow!("cannot read {name}: {other}"),
    }
}
