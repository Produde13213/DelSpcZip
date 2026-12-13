//! Persistent settings for the GUI application.

use std::path::{Path, PathBuf};
use std::collections::VecDeque;
use serde::{Deserialize, Serialize};
use directories::ProjectDirs;

const MAX_RECENT_FILES: usize = 10;
const SETTINGS_FILE: &str = "settings.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    // Window state
    pub window_width: f32,
    pub window_height: f32,
    pub window_maximized: bool,

    // Theme
    pub theme_mode: ThemeMode,
    pub accent_color: Option<String>, // Hex color for custom accent

    // Extraction defaults
    pub default_output_path: Option<PathBuf>,
    pub default_reclaim: bool,
    pub default_jobs: usize,
    pub default_force: bool,
    pub default_ignore_space: bool,
    pub smart_extract_mode: SmartExtractMode,
    pub open_folder_after_extract: bool,

    // Creation defaults
    pub default_create_output: Option<PathBuf>,
    pub default_compression: CompressionMethodSetting,
    pub default_aes: bool,
    pub default_protect: bool,

    // Behavior
    pub confirm_overwrite: bool,
    pub auto_open_output: bool,
    pub minimize_to_tray: bool,
    pub check_updates_on_startup: bool,
    pub last_update_check: Option<String>, // ISO 8601 timestamp

    // Recent files
    pub recent_archives: VecDeque<PathBuf>,
    pub recent_create_inputs: VecDeque<PathBuf>,
    pub recent_output_dirs: VecDeque<PathBuf>,

    // Advanced
    pub log_level: LogLevel,
    pub enable_experimental: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            window_width: 1180.0,
            window_height: 760.0,
            window_maximized: false,
            theme_mode: ThemeMode::System,
            accent_color: None,
            default_output_path: None,
            default_reclaim: true,
            default_jobs: 0, // 0 = auto
            default_force: false,
            default_ignore_space: false,
            smart_extract_mode: SmartExtractMode::Always,
            open_folder_after_extract: true,
            default_create_output: None,
            default_compression: CompressionMethodSetting::Deflate,
            default_aes: true,
            default_protect: false,
            confirm_overwrite: true,
            auto_open_output: true,
            minimize_to_tray: false,
            check_updates_on_startup: true,
            last_update_check: None,
            recent_archives: VecDeque::new(),
            recent_create_inputs: VecDeque::new(),
            recent_output_dirs: VecDeque::new(),
            log_level: LogLevel::Info,
            enable_experimental: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    Light,
    Dark,
    System,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CompressionMethodSetting {
    Store,
    Deflate,
    Bzip2,
    Zstd,
    Xz,
    Ppmd,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SmartExtractMode {
    Always,
    SingleRootOnly,
    Never,
}

impl Default for SmartExtractMode {
    fn default() -> Self {
        SmartExtractMode::Always
    }
}

impl SmartExtractMode {
    pub fn all() -> &'static [SmartExtractMode] {
        &[
            SmartExtractMode::Always,
            SmartExtractMode::SingleRootOnly,
            SmartExtractMode::Never,
        ]
    }
    
    pub fn label(self) -> &'static str {
        match self {
            SmartExtractMode::Always => "Always (recommended)",
            SmartExtractMode::SingleRootOnly => "Only for single-root archives",
            SmartExtractMode::Never => "Never (traditional)",
        }
    }
    
    pub fn hint(self) -> &'static str {
        match self {
            SmartExtractMode::Always => "Automatically organize extracted files: single files/folders go directly, multiple items get a folder",
            SmartExtractMode::SingleRootOnly => "Only apply smart extraction when archive has a single root item",
            SmartExtractMode::Never => "Always extract into a folder named after the archive",
        }
    }
}

impl CompressionMethodSetting {
    pub fn all() -> &'static [CompressionMethodSetting] {
        &[
            CompressionMethodSetting::Store,
            CompressionMethodSetting::Deflate,
            CompressionMethodSetting::Bzip2,
            CompressionMethodSetting::Zstd,
            CompressionMethodSetting::Xz,
            CompressionMethodSetting::Ppmd,
        ]
    }

    pub fn label(self) -> &'static str {
        match self {
            CompressionMethodSetting::Store => "Store (no compression)",
            CompressionMethodSetting::Deflate => "Deflate (compatible, fast)",
            CompressionMethodSetting::Bzip2 => "Bzip2 (good for text)",
            CompressionMethodSetting::Zstd => "Zstd (fast & compact)",
            CompressionMethodSetting::Xz => "XZ (smallest, slow)",
            CompressionMethodSetting::Ppmd => "PPMd (text/source code)",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            CompressionMethodSetting::Store => "Fastest to create and extract, largest output",
            CompressionMethodSetting::Deflate => "Works everywhere, good balance",
            CompressionMethodSetting::Bzip2 => "Better compression for text, slower",
            CompressionMethodSetting::Zstd => "Modern, fast decompression, needs newer tools",
            CompressionMethodSetting::Xz => "Maximum compression, slowest",
            CompressionMethodSetting::Ppmd => "Specialized for source code and text",
        }
    }

    pub fn to_zip_method(self) -> zip::CompressionMethod {
        match self {
            CompressionMethodSetting::Store => zip::CompressionMethod::Stored,
            CompressionMethodSetting::Deflate => zip::CompressionMethod::Deflated,
            CompressionMethodSetting::Bzip2 => zip::CompressionMethod::Bzip2,
            CompressionMethodSetting::Zstd => zip::CompressionMethod::Zstd,
            CompressionMethodSetting::Xz => zip::CompressionMethod::Xz,
            CompressionMethodSetting::Ppmd => zip::CompressionMethod::Ppmd,
        }
    }

    pub fn from_zip_method(method: zip::CompressionMethod) -> Self {
        match method {
            zip::CompressionMethod::Stored => CompressionMethodSetting::Store,
            zip::CompressionMethod::Deflated => CompressionMethodSetting::Deflate,
            zip::CompressionMethod::Bzip2 => CompressionMethodSetting::Bzip2,
            zip::CompressionMethod::Zstd => CompressionMethodSetting::Zstd,
            zip::CompressionMethod::Xz => CompressionMethodSetting::Xz,
            zip::CompressionMethod::Ppmd => CompressionMethodSetting::Ppmd,
            _ => CompressionMethodSetting::Deflate,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Error,
    Warn,
    Info,
    Debug,
    Trace,
}

impl Settings {
    pub fn load() -> Self {
        if let Some(dirs) = ProjectDirs::from("com", "produde13213", "DelSpcZip") {
            let path = dirs.config_dir().join(SETTINGS_FILE);
            if path.exists() {
                if let Ok(content) = std::fs::read_to_string(&path) {
                    if let Ok(mut settings) = serde_json::from_str::<Settings>(&content) {
                        // Migrate/clean recent files (remove non-existent)
                        settings.recent_archives.retain(|p| p.exists());
                        settings.recent_create_inputs.retain(|p| p.exists());
                        settings.recent_output_dirs.retain(|p| p.exists());
                        return settings;
                    }
                }
            }
        }
        Settings::default()
    }

    pub fn save(&self) {
        if let Some(dirs) = ProjectDirs::from("com", "produde13213", "DelSpcZip") {
            let config_dir = dirs.config_dir();
            let _ = std::fs::create_dir_all(config_dir);
            let path = config_dir.join(SETTINGS_FILE);
            if let Ok(json) = serde_json::to_string_pretty(self) {
                let _ = std::fs::write(path, json);
            }
        }
    }

    pub fn add_recent_archive(&mut self, path: PathBuf) {
        self.recent_archives.retain(|p| p != &path);
        self.recent_archives.push_front(path);
        if self.recent_archives.len() > MAX_RECENT_FILES {
            self.recent_archives.pop_back();
        }
    }

    pub fn add_recent_create_input(&mut self, path: PathBuf) {
        self.recent_create_inputs.retain(|p| p != &path);
        self.recent_create_inputs.push_front(path);
        if self.recent_create_inputs.len() > MAX_RECENT_FILES {
            self.recent_create_inputs.pop_back();
        }
    }

    pub fn add_recent_output_dir(&mut self, path: PathBuf) {
        self.recent_output_dirs.retain(|p| p != &path);
        self.recent_output_dirs.push_front(path);
        if self.recent_output_dirs.len() > MAX_RECENT_FILES {
            self.recent_output_dirs.pop_back();
        }
    }

    pub fn get_recent_archives(&self) -> Vec<PathBuf> {
        self.recent_archives.iter().cloned().collect()
    }

    pub fn get_recent_create_inputs(&self) -> Vec<PathBuf> {
        self.recent_create_inputs.iter().cloned().collect()
    }

    pub fn get_recent_output_dirs(&self) -> Vec<PathBuf> {
        self.recent_output_dirs.iter().cloned().collect()
    }
}

pub fn settings_dir() -> Option<PathBuf> {
    ProjectDirs::from("com", "produde13213", "DelSpcZip").map(|d| d.config_dir().to_path_buf())
}

pub fn data_dir() -> Option<PathBuf> {
    ProjectDirs::from("com", "produde13213", "DelSpcZip").map(|d| d.data_dir().to_path_buf())
}

pub fn cache_dir() -> Option<PathBuf> {
    ProjectDirs::from("com", "produde13213", "DelSpcZip").map(|d| d.cache_dir().to_path_buf())
}