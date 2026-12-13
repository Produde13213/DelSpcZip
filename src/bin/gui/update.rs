//! Automatic update checking for the GUI application.

use std::time::{Duration, Instant};
use std::sync::Arc;
use std::thread;
use std::sync::mpsc::{channel, Receiver, Sender};
use serde::{Deserialize, Serialize};
use semver::Version;

const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
const REPO_OWNER: &str = "Produde13213";
const REPO_NAME: &str = "DelSpcZip";
const UPDATE_CHECK_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60); // 24 hours

#[derive(Debug, Clone, Serialize, Deserialize)]
struct GitHubRelease {
    tag_name: String,
    name: String,
    body: String,
    html_url: String,
    published_at: String,
    prerelease: bool,
    draft: bool,
    assets: Vec<GitHubAsset>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
    size: u64,
    content_type: String,
}

pub struct UpdateChecker {
    pub rx: Option<Receiver<UpdateCheckResult>>,
    pub last_check: Option<Instant>,
    pub checking: bool,
}

#[derive(Debug, Clone)]
pub enum UpdateCheckResult {
    Available { version: String, url: String, notes: String },
    UpToDate,
    Error(String),
}

impl UpdateChecker {
    pub fn new() -> Self {
        Self {
            rx: None,
            last_check: None,
            checking: false,
        }
    }

    pub fn check_now(&mut self) {
        if self.checking {
            return;
        }
        self.checking = true;
        let (tx, rx) = channel();
        self.rx = Some(rx);
        thread::spawn(move || {
            let result = Self::fetch_latest_release();
            let _ = tx.send(result);
        });
    }

    pub fn poll(&mut self) -> Option<UpdateCheckResult> {
        if let Some(rx) = &self.rx {
            match rx.try_recv() {
                Ok(result) => {
                    self.checking = false;
                    self.rx = None;
                    self.last_check = Some(Instant::now());
                    return Some(result);
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.checking = false;
                    self.rx = None;
                    return Some(UpdateCheckResult::Error("Channel disconnected".into()));
                }
            }
        }
        None
    }

    pub fn should_check(&self, last_check: Option<&String>) -> bool {
        if self.checking {
            return false;
        }
        if let Some(last_check_str) = last_check {
            if let Ok(last) = chrono::DateTime::parse_from_rfc3339(last_check_str) {
                let elapsed = chrono::Utc::now().signed_duration_since(last.with_timezone(&chrono::Utc));
                if elapsed < chrono::Duration::hours(24) {
                    return false;
                }
            }
        }
        true
    }

    fn fetch_latest_release() -> UpdateCheckResult {
        let url = format!("https://api.github.com/repos/{}/{}/releases/latest", REPO_OWNER, REPO_NAME);
        let client = match reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(10))
            .user_agent("DelSpcZip-Updater")
            .build() {
            Ok(c) => c,
            Err(e) => return UpdateCheckResult::Error(format!("Client build failed: {}", e)),
        };

        let response = match client.get(&url).send() {
            Ok(r) => r,
            Err(e) => return UpdateCheckResult::Error(format!("Request failed: {}", e)),
        };

        if !response.status().is_success() {
            return UpdateCheckResult::Error(format!("HTTP {}", response.status()));
        }

        let release: GitHubRelease = match response.json() {
            Ok(r) => r,
            Err(e) => return UpdateCheckResult::Error(format!("JSON parse failed: {}", e)),
        };

        // Skip drafts and prereleases unless we're on a prerelease version
        if release.draft || (release.prerelease && !CURRENT_VERSION.contains('-')) {
            return UpdateCheckResult::UpToDate;
        }

        let current_version = Version::parse(CURRENT_VERSION).ok();
        let latest_version = Version::parse(&release.tag_name.trim_start_matches('v')).ok();

        match (current_version, latest_version) {
            (Some(current), Some(latest)) if latest > current => {
                // Find the appropriate asset for this platform
                let asset_name = Self::expected_asset_name();
                let download_url = release.assets.iter()
                    .find(|a| a.name == asset_name)
                    .map(|a| a.browser_download_url.clone())
                    .unwrap_or(release.html_url.clone());

                UpdateCheckResult::Available {
                    version: latest.to_string(),
                    url: download_url,
                    notes: release.body,
                }
            }
            _ => UpdateCheckResult::UpToDate,
        }
    }

    fn expected_asset_name() -> String {
        let os = if cfg!(target_os = "windows") { "windows" }
        else if cfg!(target_os = "macos") { "macos" }
        else { "linux" };

        let arch = if cfg!(target_arch = "x86_64") { "x86_64" }
        else if cfg!(target_arch = "aarch64") { "aarch64" }
        else { "unknown" };

        if cfg!(target_os = "windows") {
            format!("dzip-gui-{}-{}.zip", os, arch)
        } else {
            format!("dzip-gui-{}-{}.tar.gz", os, arch)
        }
    }
}