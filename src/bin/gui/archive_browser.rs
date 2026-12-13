//! Archive browser - browse inside archives like a file manager.

use std::path::{Path, PathBuf};
use std::collections::HashMap;
use delspczip::archive::{ArchiveScan, EntryInfo};

#[derive(Debug, Clone)]
pub struct ArchiveEntry {
    pub name: String,
    pub path: PathBuf,
    pub size: u64,
    pub compressed_size: u64,
    pub is_dir: bool,
    pub method: String,
    pub encrypted: bool,
    pub modified: Option<std::time::SystemTime>,
    pub children: Vec<ArchiveEntry>,
    pub parent: Option<PathBuf>,
}

impl ArchiveEntry {
    pub fn new(name: String, path: PathBuf, is_dir: bool) -> Self {
        Self {
            name,
            path,
            size: 0,
            compressed_size: 0,
            is_dir,
            method: String::new(),
            encrypted: false,
            modified: None,
            children: Vec::new(),
            parent: None,
        }
    }
    
    pub fn from_entry_info(entry: &EntryInfo, archive_path: &Path) -> Self {
        let mut e = Self::new(entry.name.clone(), PathBuf::from(&entry.name), entry.is_dir);
        e.size = entry.size;
        e.compressed_size = entry.compressed_size;
        e.method = match entry.method {
            zip::CompressionMethod::Stored => "Store".to_string(),
            zip::CompressionMethod::Deflated => "Deflate".to_string(),
            zip::CompressionMethod::Bzip2 => "Bzip2".to_string(),
            zip::CompressionMethod::Zstd => "Zstd".to_string(),
            zip::CompressionMethod::Xz => "XZ".to_string(),
            zip::CompressionMethod::Ppmd => "PPMd".to_string(),
            _ => "Other".to_string(),
        };
        e.encrypted = entry.encrypted;
        e.modified = entry.modified.map(|dt| {
            // zip::DateTime has year, month, day, hour, minute, second fields
            use chrono::{TimeZone, Utc};
            Utc.with_ymd_and_hms(dt.year() as i32, dt.month() as u32, dt.day() as u32, 
                                  dt.hour() as u32, dt.minute() as u32, dt.second() as u32)
                .single()
                .map(|dt| std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(dt.timestamp() as u64))
                .unwrap_or(std::time::SystemTime::now())
        });
        e
    }
}

/// Build a tree structure from flat archive entries
pub fn build_archive_tree(scan: &ArchiveScan) -> ArchiveEntry {
    let mut root = ArchiveEntry::new("".to_string(), PathBuf::from(""), true);
    let mut path_map: HashMap<PathBuf, usize> = HashMap::new();
    path_map.insert(PathBuf::from(""), 0);
    
    // Sort entries by path depth (parents before children)
    let mut sorted_entries: Vec<&EntryInfo> = scan.entries.iter().collect();
    sorted_entries.sort_by_key(|e| e.name.matches('/').count());
    
    let mut all_entries = vec![root];
    
    for entry in sorted_entries {
        let entry_node = ArchiveEntry::from_entry_info(entry, Path::new(""));
        let parent_path = entry_node.path.parent().unwrap_or(Path::new(""));
        
        if let Some(&parent_idx) = path_map.get(parent_path) {
            let new_idx = all_entries.len();
            let entry_path = entry_node.path.clone();
            let entry_clone = entry_node.clone();
            all_entries.push(entry_node);
            all_entries[parent_idx].children.push(entry_clone);
            if !entry.is_dir {
                // For files, we don't need to track in path_map
            } else {
                path_map.insert(entry_path, new_idx);
            }
        }
    }
    
    // The dummy root's children are the actual top-level entries
    let mut top_level = std::mem::take(&mut all_entries[0].children);
    
    // Reconstruct single root
    match top_level.len() {
        0 => ArchiveEntry::new("archive".to_string(), PathBuf::from("archive"), true),
        1 => top_level.remove(0),
        _ => {
            let mut combined_root = ArchiveEntry::new("archive".to_string(), PathBuf::from("archive"), true);
            combined_root.children = top_level;
            combined_root
        }
    }
}

/// Flatten tree for display with indentation
pub fn flatten_tree<'a>(entry: &'a ArchiveEntry, depth: usize, result: &mut Vec<(usize, &'a ArchiveEntry)>) {
    result.push((depth, entry));
    if entry.is_dir {
        for child in &entry.children {
            flatten_tree(child, depth + 1, result);
        }
    }
}

/// Search/filter entries
pub fn filter_entries<'a>(entries: &'a [ArchiveEntry], query: &str) -> Vec<&'a ArchiveEntry> {
    let query_lower = query.to_lowercase();
    let mut results = Vec::new();
    
    fn search_recursive<'a>(entry: &'a ArchiveEntry, query: &str, results: &mut Vec<&'a ArchiveEntry>) {
        if entry.name.to_lowercase().contains(query) {
            results.push(entry);
        }
        if entry.is_dir {
            for child in &entry.children {
                search_recursive(child, query, results);
            }
        }
    }
    
    for entry in entries {
        search_recursive(entry, &query_lower, &mut results);
    }
    
    results
}

/// Get total size of directory (recursive)
pub fn get_dir_size(entry: &ArchiveEntry) -> u64 {
    if entry.is_dir {
        entry.children.iter().map(get_dir_size).sum()
    } else {
        entry.size
    }
}

/// Format size for display
pub fn format_size(size: u64) -> String {
    const UNITS: &[&str] = &["B", "KB", "MB", "GB", "TB"];
    let mut size_f = size as f64;
    let mut unit_idx = 0;
    while size_f >= 1024.0 && unit_idx < UNITS.len() - 1 {
        size_f /= 1024.0;
        unit_idx += 1;
    }
    if unit_idx == 0 {
        format!("{} {}", size, UNITS[unit_idx])
    } else {
        format!("{:.1} {}", size_f, UNITS[unit_idx])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use delspczip::archive::{ArchiveScan, EntryInfo};
    use zip::DateTime;
    
    fn make_entry(name: &str, is_dir: bool, size: u64) -> EntryInfo {
        let now = DateTime::default();
        EntryInfo {
            name: name.to_string(),
            size,
            compressed_size: size / 2,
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
    fn test_build_tree() {
        let scan = ArchiveScan {
            path: std::path::PathBuf::from("test.zip"),
            len: 1000,
            entries: vec![
                make_entry("folder/", true, 0),
                make_entry("folder/file1.txt", false, 100),
                make_entry("folder/file2.txt", false, 200),
                make_entry("file3.txt", false, 300),
            ],
            central_directory_start: 0,
        };
        
        let tree = build_archive_tree(&scan);
        assert!(tree.is_dir);
        assert_eq!(tree.children.len(), 2); // folder and file3.txt
    }
    
    #[test]
    fn test_flatten_tree() {
        let entry = ArchiveEntry::new("root".to_string(), PathBuf::from("root"), true);
        let mut children = vec![
            ArchiveEntry::new("file1.txt".to_string(), PathBuf::from("file1.txt"), false),
            ArchiveEntry::new("dir1".to_string(), PathBuf::from("dir1"), true),
        ];
        children[1].children.push(ArchiveEntry::new("file2.txt".to_string(), PathBuf::from("dir1/file2.txt"), false));
        let mut root = entry;
        root.children = children;
        
        let mut result = Vec::new();
        flatten_tree(&root, 0, &mut result);
        
        assert_eq!(result.len(), 4); // root, file1, dir1, file2
        assert_eq!(result[0].0, 0); // root depth 0
        assert_eq!(result[1].0, 1); // file1 depth 1
        assert_eq!(result[2].0, 1); // dir1 depth 1
        assert_eq!(result[3].0, 2); // file2 depth 2
    }
    
    #[test]
    fn test_filter_entries() {
        let mut root = ArchiveEntry::new("root".to_string(), PathBuf::from("root"), true);
        root.children.push(ArchiveEntry::new("test.txt".to_string(), PathBuf::from("test.txt"), false));
        root.children.push(ArchiveEntry::new("other.log".to_string(), PathBuf::from("other.log"), false));
        let mut dir = ArchiveEntry::new("subdir".to_string(), PathBuf::from("subdir"), true);
        dir.children.push(ArchiveEntry::new("test2.txt".to_string(), PathBuf::from("subdir/test2.txt"), false));
        root.children.push(dir);
        
        let entries = [root];
        let results = filter_entries(&entries, "test");
        assert_eq!(results.len(), 2); // test.txt and test2.txt
    }
}