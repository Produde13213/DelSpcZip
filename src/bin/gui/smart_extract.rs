//! Smart extraction logic - organizes extracted files intelligently.

use std::path::{Path, PathBuf};
use std::collections::HashMap;
use delspczip::archive::{ArchiveScan, EntryInfo};

/// Represents the root structure of an archive
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArchiveRootStructure {
    /// Single file at root (e.g., "file.txt")
    SingleFile(String),
    /// Single directory at root (e.g., "folder/file.txt")
    SingleDirectory(String),
    /// Multiple items at root (e.g., "file1.txt", "folder/", "file2.txt")
    MultipleItems(Vec<String>),
}

impl ArchiveRootStructure {
    /// Analyze the archive scan to determine root structure
    pub fn from_scan(scan: &ArchiveScan) -> Self {
        let mut root_items: HashMap<String, (usize, bool)> = HashMap::new(); // name -> (count, is_dir)
        
        for entry in &scan.entries {
            // Get the first path component
            let first_component = entry.name.split('/').next().unwrap_or(&entry.name).to_string();
            let is_dir = entry.is_dir;
            let count = root_items.entry(first_component.clone()).or_insert((0, is_dir));
            count.0 += 1;
        }
        
        let items: Vec<String> = root_items.keys().cloned().collect();
        
        match items.len() {
            0 => ArchiveRootStructure::MultipleItems(vec![]),
            1 => {
                let name = items[0].clone();
                let (_, is_dir) = root_items[&name];
                if is_dir {
                    ArchiveRootStructure::SingleDirectory(name)
                } else {
                    ArchiveRootStructure::SingleFile(name)
                }
            }
            _ => ArchiveRootStructure::MultipleItems(items),
        }
    }
    
    /// Determine the smart extraction destination
    pub fn smart_destination(&self, archive_path: &Path, output_base: &Path) -> PathBuf {
        let archive_stem = archive_path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "archive".to_string());
        
        match self {
            ArchiveRootStructure::SingleFile(name) => {
                // Single file: extract to parent directory with the file's name
                output_base.join(name)
            }
            ArchiveRootStructure::SingleDirectory(name) => {
                // Single directory: extract to parent directory (contents go directly there)
                output_base.join(name)
            }
            ArchiveRootStructure::MultipleItems(_) => {
                // Multiple items: create a folder named after the archive
                output_base.join(archive_stem)
            }
        }
    }
    
    /// Get a user-friendly description of what will happen
    pub fn description(&self) -> String {
        match self {
            ArchiveRootStructure::SingleFile(name) => {
                format!("Single file '{}' will be extracted directly to the destination folder", name)
            }
            ArchiveRootStructure::SingleDirectory(name) => {
                format!("Single folder '{}' contents will be extracted directly to the destination folder", name)
            }
            ArchiveRootStructure::MultipleItems(items) => {
                format!("{} items at root — a folder will be created to keep them organized", items.len())
            }
        }
    }
}

/// Options for smart extraction behavior
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmartExtractMode {
    /// Always use smart extraction
    Always,
    /// Use smart extraction only for single-root archives
    SingleRootOnly,
    /// Never use smart extraction (traditional behavior)
    Never,
}

impl Default for SmartExtractMode {
    fn default() -> Self {
        SmartExtractMode::Always
    }
}

impl SmartExtractMode {
    pub fn label(&self) -> &'static str {
        match self {
            SmartExtractMode::Always => "Always (recommended)",
            SmartExtractMode::SingleRootOnly => "Only for single-root archives",
            SmartExtractMode::Never => "Never (traditional)",
        }
    }
    
    pub fn hint(&self) -> &'static str {
        match self {
            SmartExtractMode::Always => "Automatically organize extracted files: single files/folders go directly, multiple items get a folder",
            SmartExtractMode::SingleRootOnly => "Only apply smart extraction when archive has a single root item",
            SmartExtractMode::Never => "Always extract into a folder named after the archive",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use delspczip::archive::{ArchiveScan, EntryInfo};
    use zip::DateTime;
    
    fn make_entry(name: &str, is_dir: bool) -> EntryInfo {
        let now = DateTime::default();
        EntryInfo {
            name: name.to_string(),
            size: 100,
            compressed_size: 50,
            method: zip::CompressionMethod::Deflated,
            encrypted: false,
            aes: false,
            is_dir,
            modified: Some(now),
            crc32: 0,
            rel_path: Some(std::path::PathBuf::from(name)),
            index: 0,
            is_symlink: false,
            header_start: 0,
            data_start: 0,
            unix_mode: None,
        }
    }
    
    #[test]
    fn test_single_file() {
        let scan = ArchiveScan {
            path: std::path::PathBuf::from("test.zip"),
            len: 1000,
            entries: vec![make_entry("file.txt", false)],
            central_directory_start: 0,
        };
        let structure = ArchiveRootStructure::from_scan(&scan);
        assert_eq!(structure, ArchiveRootStructure::SingleFile("file.txt".to_string()));
    }
    
    #[test]
    fn test_single_directory() {
        let scan = ArchiveScan {
            path: std::path::PathBuf::from("test.zip"),
            len: 1000,
            entries: vec![
                make_entry("folder/", true),
                make_entry("folder/file1.txt", false),
                make_entry("folder/file2.txt", false),
            ],
            central_directory_start: 0,
        };
        let structure = ArchiveRootStructure::from_scan(&scan);
        assert_eq!(structure, ArchiveRootStructure::SingleDirectory("folder".to_string()));
    }
    
    #[test]
    fn test_multiple_items() {
        let scan = ArchiveScan {
            path: std::path::PathBuf::from("test.zip"),
            len: 1000,
            entries: vec![
                make_entry("file1.txt", false),
                make_entry("file2.txt", false),
                make_entry("folder/", true),
                make_entry("folder/file3.txt", false),
            ],
            central_directory_start: 0,
        };
        let structure = ArchiveRootStructure::from_scan(&scan);
        assert!(matches!(structure, ArchiveRootStructure::MultipleItems(_)));
    }
}