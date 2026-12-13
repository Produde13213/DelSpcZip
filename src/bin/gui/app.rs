//! The DelSpcZip desktop window: extract with live space release, or build an archive.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use delspczip::archive;
use delspczip::create::{self, CreateEvent, CreateOptions, CreateReport};
use delspczip::disk;
use delspczip::extract::{self, ExtractEvent, ExtractListener, ExtractOptions, ExtractReport};
use delspczip::ui as fmt;
use eframe::egui::{
    self, Align, Align2, Button, Color32, CornerRadius, DragValue, FontId, Frame, Label, Layout,
    Margin, Pos2, RichText, ScrollArea, Sense, Stroke, TextEdit, TextStyle, Ui, Vec2,
};
use zip::CompressionMethod;

use crate::theme::{self, Icon};
use crate::settings::{Settings, CompressionMethodSetting, SmartExtractMode};
use crate::update::{UpdateChecker, UpdateCheckResult};
use crate::smart_extract::{ArchiveRootStructure, SmartExtractMode as SmartExtractModeInternal};

const SIDEBAR_W: f32 = 232.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Extract,
    Create,
    Browse,
    Settings,
    About,
}

pub struct Startup {
    pub view: Option<String>,
    pub archive: Option<PathBuf>,
    pub screenshot: Option<PathBuf>,
}

pub struct App {
    view: View,
    extract: ExtractState,
    create: CreateState,
    hover_drop: bool,
    free_cache: Option<(Instant, u64)>,
    shot: Option<Shot>,
    frames: u64,
    settings: Settings,
    pending_settings_save: bool,
    update_checker: Option<UpdateChecker>,
    show_update_available: bool,
    show_shortcuts_help: bool,
}

struct Shot {
    path: PathBuf,
    requested: bool,
}

#[derive(Default, Clone)]
struct Space {
    needed: u64,
    free: Option<u64>,
    reclaiming: bool,
}

impl Space {
    fn fits(&self) -> bool {
        match self.free {
            Some(free) => self.needed <= free,
            None => true,
        }
    }
}

struct Loaded {
    path: PathBuf,
    len: u64,
    peak: u64,
    total: u64,
    files: usize,
    dirs: usize,
    rows: Vec<Row>,
    more: usize,
    largest: Option<(String, u64)>,
    encrypted: bool,
    aes: bool,
    unsafe_paths: usize,
}

#[derive(Clone)]
struct Row {
    name: String,
    size: u64,
    method: &'static str,
    encrypted: bool,
}

enum ScanState {
    Empty,
    Scanning,
    Ready(Box<Loaded>),
    Failed(String),
}

#[derive(Default, Clone)]
struct ExtractProgress {
    total: u64,
    done: u64,
    released: u64,
    files: usize,
    skipped: usize,
    current: String,
    started: Option<Instant>,
}

enum Outcome {
    Done(ExtractReport),
    Cancelled,
    Failed(String),
}

struct ExtractState {
    archive: Option<PathBuf>,
    scan: ScanState,
    scan_rx: Option<Receiver<Result<Loaded, String>>>,
    job_rx: Option<Receiver<ExtractMsg>>,
    running: bool,
    cancel: Arc<AtomicBool>,
    progress: ExtractProgress,
    outcome: Option<Outcome>,
    password: String,
    focus_password: bool,
    output: String,
    last_output: Option<PathBuf>,
    force: bool,
    reclaim: bool,
    jobs: usize,
    ignore_space: bool,
    space: Option<Space>,
    error: Option<String>,
}

impl ExtractState {
    fn new() -> Self {
        Self {
            archive: None,
            scan: ScanState::Empty,
            scan_rx: None,
            job_rx: None,
            running: false,
            cancel: Arc::new(AtomicBool::new(false)),
            progress: ExtractProgress::default(),
            outcome: None,
            password: String::new(),
            focus_password: false,
            output: String::new(),
            last_output: None,
            force: false,
            reclaim: true,
            jobs: default_jobs(),
            ignore_space: false,
            space: None,
            error: None,
        }
    }

    fn loaded(&self) -> Option<&Loaded> {
        match &self.scan {
            ScanState::Ready(loaded) => Some(loaded),
            _ => None,
        }
    }

    fn reset(&mut self) {
        let jobs = self.jobs;
        let reclaim = self.reclaim;
        *self = Self::new();
        self.jobs = jobs;
        self.reclaim = reclaim;
    }

    fn refresh_space(&mut self) {
        let Some(loaded) = self.loaded() else {
            self.space = None;
            return;
        };
        let archive = loaded.path.clone();
        let total = loaded.total;
        let peak = loaded.peak;
        let output = self.output_path();
        let free = disk::free_space(&output);
        let same = disk::same_volume(&archive, &output);
        let reclaiming = self.reclaim && same;
        let needed = if reclaiming { peak } else { total };
        self.space = Some(Space {
            needed,
            free,
            reclaiming,
        });
    }

    fn output_path(&self) -> PathBuf {
        let trimmed = self.output.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
        match &self.scan {
            ScanState::Ready(loaded) => loaded
                .path
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| PathBuf::from(".")),
            _ => PathBuf::from("."),
        }
    }
}

enum ExtractMsg {
    Event(ExtractEvent),
    Done(Result<ExtractReport, String>),
}

#[derive(Default)]
struct CreateProgress {
    total: u64,
    done: u64,
    files: usize,
    total_files: usize,
    current: String,
    started: Option<Instant>,
}

enum CreateOutcome {
    Done(CreateReport),
    Cancelled,
    Failed(String),
}

struct CreateState {
    input: Option<PathBuf>,
    output: String,
    output_touched: bool,
    method: CompressionMethodSetting,
    protect: bool,
    password: String,
    aes: bool,
    force: bool,
    job_rx: Option<Receiver<CreateMsg>>,
    running: bool,
    cancel: Arc<AtomicBool>,
    progress: CreateProgress,
    outcome: Option<CreateOutcome>,
    error: Option<String>,
    focus_password: bool,
}

impl CreateState {
    fn new() -> Self {
        Self {
            input: None,
            output: String::new(),
            output_touched: false,
            method: CompressionMethodSetting::Deflate,
            protect: false,
            password: String::new(),
            focus_password: false,
            aes: true,
            force: false,
            job_rx: None,
            running: false,
            cancel: Arc::new(AtomicBool::new(false)),
            progress: CreateProgress::default(),
            outcome: None,
            error: None,
        }
    }
}

enum CreateMsg {
    Event(CreateEvent),
    Done(Result<CreateReport, String>),
}

fn default_jobs() -> usize {
    thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(1, 8)
}

fn method_label(method: CompressionMethod) -> &'static str {
    match method {
        CompressionMethod::Stored => "Store",
        CompressionMethod::Deflated => "Deflate",
        CompressionMethod::Bzip2 => "Bzip2",
        CompressionMethod::Zstd => "Zstd",
        CompressionMethod::Xz => "Xz",
        CompressionMethod::Ppmd => "Ppmd",
        _ => "Other",
    }
}

fn scan_archive(path: &Path) -> Result<Loaded, String> {
    let scan = archive::scan(path).map_err(|err| format!("{err:#}"))?;
    let total = scan.total_uncompressed();
    let peak = scan.peak_extra();
    let files = scan.file_count();
    let dirs = scan.entries.iter().filter(|entry| entry.is_dir).count();
    let encrypted = scan.has_encrypted();
    let aes = scan.entries.iter().any(|entry| entry.aes);
    let unsafe_paths = scan
        .entries
        .iter()
        .filter(|entry| !entry.is_dir && entry.rel_path.is_none())
        .count();
    let largest = scan
        .entries
        .iter()
        .filter(|entry| !entry.is_dir)
        .max_by_key(|entry| entry.size)
        .map(|entry| (entry.name.clone(), entry.size));
    let mut rows = Vec::new();
    for entry in scan.entries.iter().filter(|entry| !entry.is_dir).take(300) {
        rows.push(Row {
            name: entry.name.clone(),
            size: entry.size,
            method: method_label(entry.method),
            encrypted: entry.encrypted,
        });
    }
    let more = files.saturating_sub(rows.len());
    Ok(Loaded {
        path: path.to_path_buf(),
        len: scan.len,
        peak,
        total,
        files,
        dirs,
        rows,
        more,
        largest,
        encrypted,
        aes,
        unsafe_paths,
    })
}

fn human(bytes: u64) -> String {
    fmt::human_bytes(bytes)
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, startup: Startup, settings: Settings) -> Self {
        theme::apply(&cc.egui_ctx);
        let mut app = Self {
            view: View::Extract,
            extract: ExtractState::new(),
            create: CreateState::new(),
            hover_drop: false,
            free_cache: None,
            shot: startup.screenshot.map(|path| Shot {
                path,
                requested: false,
            }),
            frames: 0,
            settings,
            pending_settings_save: false,
            update_checker: None,
            show_update_available: false,
            show_shortcuts_help: false,
        };

        // Apply settings to extract state
        app.extract.reclaim = app.settings.default_reclaim;
        app.extract.jobs = if app.settings.default_jobs == 0 {
            default_jobs()
        } else {
            app.settings.default_jobs
        };
        app.extract.force = app.settings.default_force;
        app.extract.ignore_space = app.settings.default_ignore_space;
        if let Some(output) = &app.settings.default_output_path {
            app.extract.output = output.to_string_lossy().into_owned();
        }

        // Apply settings to create state
        app.create.method = app.settings.default_compression;
        app.create.aes = app.settings.default_aes;
        app.create.protect = app.settings.default_protect;
        if let Some(output) = &app.settings.default_create_output {
            app.create.output = output.to_string_lossy().into_owned();
            app.create.output_touched = true;
        }

        if let Some(view) = startup.view.as_deref() {
            app.view = match view {
                "create" => View::Create,
                "about" => View::About,
                _ => View::Extract,
            };
        }
        if let Some(archive) = startup.archive {
            app.load_archive(archive);
        }

        // Start update checker if enabled
        if app.settings.check_updates_on_startup {
            app.update_checker = Some(UpdateChecker::new());
        }

        app
    }

    fn load_archive(&mut self, path: PathBuf) {
        self.view = View::Extract;
        let previous_jobs = self.extract.jobs;
        let previous_reclaim = self.extract.reclaim;
        self.extract = ExtractState::new();
        self.extract.jobs = previous_jobs;
        self.extract.reclaim = previous_reclaim;
        self.extract.archive = Some(path.clone());
        self.extract.scan = ScanState::Scanning;
        self.extract.output = path
            .parent()
            .map(|parent| parent.to_string_lossy().into_owned())
            .unwrap_or_default();
        
        // Track recent files
        self.settings.add_recent_archive(path.clone());
        self.mark_settings_dirty();
        
        let (tx, rx) = channel();
        self.extract.scan_rx = Some(rx);
        thread::spawn(move || {
            let result = scan_archive(&path);
            let _ = tx.send(result);
        });
    }

    fn pick_archive(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("ZIP archives", &["zip"])
            .pick_file()
        {
            self.load_archive(path);
        }
    }

    fn pick_output(&mut self) {
        let start = self.extract.output_path();
        let mut dialog = rfd::FileDialog::new();
        if start.exists() {
            dialog = dialog.set_directory(&start);
        }
        if let Some(path) = dialog.pick_folder() {
            self.extract.output = path.to_string_lossy().into_owned();
            self.extract.refresh_space();
            
            // Track recent output directory
            self.settings.add_recent_output_dir(path);
            self.mark_settings_dirty();
        }
    }

    fn set_create_input(&mut self, path: PathBuf) {
        self.view = View::Create;
        if !self.create.output_touched || self.create.output.is_empty() {
            self.create.output = create::auto_output(&path).to_string_lossy().into_owned();
        }
        self.create.input = Some(path.clone());
        self.create.error = None;
        
        // Track recent files
        self.settings.add_recent_create_input(path);
        self.mark_settings_dirty();
    }

    fn start_extract(&mut self) {
        let Some(loaded) = self.extract.loaded() else {
            return;
        };
        let archive = loaded.path.clone();
        let total = loaded.total;
        let encrypted = loaded.encrypted;
        if encrypted && self.extract.password.is_empty() {
            self.extract.error =
                Some("This archive is encrypted; enter its password first.".into());
            self.extract.focus_password = true;
            return;
        }
        
        // Determine output path with smart extraction
        let base_output = self.extract.output_path();
        if base_output.as_os_str().is_empty() {
            self.extract.error = Some("Choose an output folder first.".into());
            return;
        }
        
        let output = if self.settings.smart_extract_mode != SmartExtractMode::Never {
            // Use smart extraction to determine the actual output path
            let scan = archive::scan(&archive).ok();
            if let Some(scan) = scan {
                let structure = ArchiveRootStructure::from_scan(&scan);
                // Only apply smart extraction if mode is Always or (SingleRootOnly and single root)
                let should_smart = match self.settings.smart_extract_mode {
                    SmartExtractMode::Always => true,
                    SmartExtractMode::SingleRootOnly => {
                        matches!(structure, ArchiveRootStructure::SingleFile(_) | ArchiveRootStructure::SingleDirectory(_))
                    }
                    SmartExtractMode::Never => false,
                };
                if should_smart {
                    structure.smart_destination(&archive, &base_output)
                } else {
                    base_output
                }
            } else {
                base_output
            }
        } else {
            base_output
        };
        
        let password = if self.extract.password.is_empty() {
            None
        } else {
            Some(self.extract.password.clone().into_bytes())
        };
        let cancel = Arc::new(AtomicBool::new(false));
        self.extract.cancel = cancel.clone();
        self.extract.progress = ExtractProgress {
            total,
            started: Some(Instant::now()),
            ..Default::default()
        };
        self.extract.outcome = None;
        self.extract.error = None;
        self.extract.running = true;
        self.extract.last_output = Some(output.clone());
        let options = ExtractOptions {
            output,
            password,
            force: self.extract.force,
            jobs: self.extract.jobs,
            reclaim: self.extract.reclaim,
            reset_journal: false,
            ignore_space: self.extract.ignore_space,
            quiet: true,
            cancel: Some(cancel),
            listener: None,
        };
        let (tx, rx) = channel();
        self.extract.job_rx = Some(rx);
        let listener: ExtractListener = {
            let tx = tx.clone();
            Arc::new(move |event| {
                let _ = tx.send(ExtractMsg::Event(event));
            })
        };
        let mut options = options;
        options.listener = Some(listener);
        thread::spawn(move || {
            let result = extract::run(&archive, options).map_err(|err| format!("{err:#}"));
            let _ = tx.send(ExtractMsg::Done(result));
        });
    }

    fn start_create(&mut self) {
        let Some(input) = self.create.input.clone() else {
            return;
        };
        let output = PathBuf::from(self.create.output.trim());
        if output.as_os_str().is_empty() {
            self.create.error = Some("Choose where the archive should be written.".into());
            return;
        }
        if self.create.protect && self.create.password.is_empty() {
            self.create.error = Some("Enter a password, or turn protection off.".into());
            return;
        }
        if output.exists() && !self.create.force {
            self.create.error = Some(format!(
                "{} already exists. Tick 'Replace' to overwrite it.",
                output.display()
            ));
            return;
        }
        let password = if self.create.protect {
            Some(self.create.password.clone().into_bytes())
        } else {
            None
        };
        let cancel = Arc::new(AtomicBool::new(false));
        self.create.cancel = cancel.clone();
        self.create.progress = CreateProgress {
            started: Some(Instant::now()),
            ..Default::default()
        };
        self.create.outcome = None;
        self.create.error = None;
        self.create.running = true;
        let options = CreateOptions {
            output,
            inputs: vec![input],
            password,
            aes: self.create.aes,
            method: self.create.method.to_zip_method(),
            level: None,
            force: self.create.force,
            quiet: true,
            cancel: Some(cancel),
            listener: None,
        };
        let (tx, rx) = channel();
        self.create.job_rx = Some(rx);
        let listener: create::CreateListener = {
            let tx = tx.clone();
            Arc::new(move |event| {
                let _ = tx.send(CreateMsg::Event(event));
            })
        };
        let mut options = options;
        options.listener = Some(listener);
        thread::spawn(move || {
            let result = create::run(options).map_err(|err| format!("{err:#}"));
            let _ = tx.send(CreateMsg::Done(result));
        });
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let mut scan_result = None;
        if let Some(rx) = &self.extract.scan_rx {
            match rx.try_recv() {
                Ok(result) => scan_result = Some(result),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    scan_result = Some(Err("the scan stopped unexpectedly".into()));
                }
            }
        }
        if let Some(result) = scan_result {
            self.extract.scan_rx = None;
            match result {
                Ok(loaded) => {
                    self.extract.focus_password = loaded.encrypted;
                    self.extract.scan = ScanState::Ready(Box::new(loaded));
                    self.extract.refresh_space();
                }
                Err(err) => self.extract.scan = ScanState::Failed(err),
            }
        }

        let mut messages = Vec::new();
        let mut extract_dead = false;
        if let Some(rx) = &self.extract.job_rx {
            loop {
                match rx.try_recv() {
                    Ok(message) => messages.push(message),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        extract_dead = true;
                        break;
                    }
                }
            }
        }
        for message in messages {
            match message {
                ExtractMsg::Event(ExtractEvent::Resumed { bytes, files }) => {
                    self.extract.progress.done = self.extract.progress.done.max(bytes);
                    self.extract.progress.files = self.extract.progress.files.max(files);
                }
                ExtractMsg::Event(ExtractEvent::EntryStarted { name }) => {
                    self.extract.progress.current = name;
                }
                ExtractMsg::Event(ExtractEvent::EntryDone {
                    name,
                    bytes,
                    released,
                }) => {
                    self.extract.progress.done += bytes;
                    self.extract.progress.released += released;
                    self.extract.progress.files += 1;
                    self.extract.progress.current = name;
                }
                ExtractMsg::Event(ExtractEvent::Skipped {
                    name,
                    bytes,
                    released,
                }) => {
                    self.extract.progress.done += bytes;
                    self.extract.progress.released += released;
                    self.extract.progress.skipped += 1;
                    self.extract.progress.current = name;
                }
                ExtractMsg::Done(result) => {
                    self.extract.job_rx = None;
                    self.extract.running = false;
                    let cancelled = self.extract.cancel.load(Ordering::Relaxed);
                    self.extract.outcome = Some(match result {
                        Ok(report) => Outcome::Done(report),
                        Err(_) if cancelled => Outcome::Cancelled,
                        Err(err) => Outcome::Failed(err),
                    });
                }
            }
        }

        if extract_dead && self.extract.running {
            self.extract.job_rx = None;
            self.extract.running = false;
            self.extract.outcome = Some(Outcome::Failed(
                "the extraction worker stopped unexpectedly".into(),
            ));
        }

        let mut create_messages = Vec::new();
        let mut create_dead = false;
        if let Some(rx) = &self.create.job_rx {
            loop {
                match rx.try_recv() {
                    Ok(message) => create_messages.push(message),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        create_dead = true;
                        break;
                    }
                }
            }
        }
        for message in create_messages {
            match message {
                CreateMsg::Event(CreateEvent::Planned { files, bytes }) => {
                    self.create.progress.total_files = files;
                    self.create.progress.total = bytes;
                }
                CreateMsg::Event(CreateEvent::FileStarted { name }) => {
                    self.create.progress.current = name;
                }
                CreateMsg::Event(CreateEvent::Progress { bytes }) => {
                    self.create.progress.done += bytes;
                }
                CreateMsg::Event(CreateEvent::FileDone { .. }) => {
                    self.create.progress.files += 1;
                }
                CreateMsg::Done(result) => {
                    self.create.job_rx = None;
                    self.create.running = false;
                    let cancelled = self.create.cancel.load(Ordering::Relaxed);
                    self.create.outcome = Some(match result {
                        Ok(report) => CreateOutcome::Done(report),
                        Err(_) if cancelled => CreateOutcome::Cancelled,
                        Err(err) => CreateOutcome::Failed(err),
                    });
                }
            }
        }

        if create_dead && self.create.running {
            self.create.job_rx = None;
            self.create.running = false;
            self.create.outcome = Some(CreateOutcome::Failed(
                "the archive worker stopped unexpectedly".into(),
            ));
        }

        if self.extract.running || self.create.running {
            ctx.request_repaint_after(Duration::from_millis(80));
        }
    }

    fn handle_drops(&mut self, ctx: &egui::Context) {
        let (hovered, dropped) = ctx.input(|input| {
            (
                !input.raw.hovered_files.is_empty(),
                input.raw.dropped_files.clone(),
            )
        });
        self.hover_drop = hovered;
        for file in dropped {
            let Some(path) = file.path else { continue };
            if path.is_dir() || (self.view == View::Create && self.create.input.is_none()) {
                self.set_create_input(path);
            } else {
                self.load_archive(path);
            }
        }
    }

    fn cached_free(&mut self) -> Option<u64> {
        let fresh = self
            .free_cache
            .map(|(at, _)| at.elapsed() < Duration::from_secs(3))
            .unwrap_or(false);
        if !fresh {
            let free = disk::free_space(Path::new("."));
            if let Some(free) = free {
                self.free_cache = Some((Instant::now(), free));
            }
            return free;
        }
        self.free_cache.map(|(_, free)| free)
    }

    pub fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.frames += 1;
        self.poll(ctx);
        self.handle_drops(ctx);
        self.shortcuts(ctx);
        self.show_shortcuts_help(ctx);

        // Periodic settings save (every 30 seconds)
        if self.pending_settings_save && self.frames % 1800 == 0 {
            self.save_settings();
        }

        // Update checker
        let checker = self.update_checker.take();
        if let Some(mut checker) = checker {
            if let Some(result) = checker.poll() {
                match result {
                    UpdateCheckResult::Available { version: _, url: _, notes: _ } => {
                        self.show_update_available = true;
                        self.settings.last_update_check = Some(chrono::Utc::now().to_rfc3339());
                        self.pending_settings_save = true;
                        // Store update info for display - create a fresh checker
                        checker = UpdateChecker {
                            rx: None,
                            last_check: Some(std::time::Instant::now()),
                            checking: false,
                        };
                    }
                    UpdateCheckResult::UpToDate => {
                        self.settings.last_update_check = Some(chrono::Utc::now().to_rfc3339());
                        self.pending_settings_save = true;
                    }
                    UpdateCheckResult::Error(e) => {
                        log::warn!("Update check failed: {}", e);
                    }
                }
            }
            // Periodic check
            if checker.should_check(self.settings.last_update_check.as_ref()) {
                checker.check_now();
            }
            self.update_checker = Some(checker);
        }

        self.sidebar(ctx);
        self.main(ctx);
        self.screenshot(ctx);

        // Save window state on close
        if ctx.input(|i| i.viewport().close_requested()) {
            self.save_window_state(ctx);
            self.save_settings();
        }
    }

    fn save_window_state(&mut self, _ctx: &egui::Context) {
        // eframe doesn't expose a simple way to get current window size from here
        // The size is persisted via the viewport builder on startup
        // We could use a custom viewport handler, but for now this is a no-op
    }

    fn save_settings(&mut self) {
        self.settings.save();
        self.pending_settings_save = false;
    }

    fn mark_settings_dirty(&mut self) {
        self.pending_settings_save = true;
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        let typing = ctx.memory(|memory| memory.focused().is_some());
        let (open, settings, quit, enter, escape) = ctx.input(|input| {
            (
                input.modifiers.command && input.key_pressed(egui::Key::O),
                input.modifiers.command && input.key_pressed(egui::Key::S),
                input.modifiers.command && input.key_pressed(egui::Key::Q),
                input.key_pressed(egui::Key::Enter),
                input.key_pressed(egui::Key::Escape),
            )
        });
        if open {
            self.pick_archive();
            return;
        }
        if settings {
            self.view = View::Settings;
            return;
        }
        if quit {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if typing {
            return;
        }
        match self.view {
            View::Extract => {
                if escape && self.extract.running {
                    self.extract.cancel.store(true, Ordering::Relaxed);
                } else if enter && !self.extract.running && self.extract.loaded().is_some() {
                    self.start_extract();
                }
            }
            View::Create => {
                if escape && self.create.running {
                    self.create.cancel.store(true, Ordering::Relaxed);
                } else if enter && !self.create.running && self.create.input.is_some() {
                    self.start_create();
                }
            }
            View::Settings => {}
            View::Browse => {}
            View::About => {}
        }
    }

    fn show_shortcuts_help(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.key_pressed(egui::Key::F1) || (i.modifiers.command && i.key_pressed(egui::Key::Slash))) {
            self.show_shortcuts_help = true;
        }
        if self.show_shortcuts_help {
            egui::Window::new("Keyboard Shortcuts")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.set_width(400.0);
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new("Keyboard Shortcuts").size(18.0).strong());
                        ui.add_space(16.0);
                    });
                    let shortcuts = [
                        ("Ctrl+O", "Open archive"),
                        ("Ctrl+N", "New archive (Create view)"),
                        ("Enter", "Start extract / create"),
                        ("Escape", "Cancel operation"),
                        ("F1 / Ctrl+/", "Show this help"),
                        ("Ctrl+S", "Open settings"),
                        ("Ctrl+Q", "Quit"),
                        ("Drag & Drop", "Drop archive or folder"),
                    ];
                    for (key, desc) in shortcuts {
                        ui.horizontal(|ui| {
                            ui.add_space(20.0);
                            theme::kbd(ui, key, 80.0);
                            ui.add_space(12.0);
                            ui.label(RichText::new(desc).size(13.0).color(theme::TEXT));
                        });
                        ui.add_space(4.0);
                    }
                    ui.add_space(16.0);
                    ui.vertical_centered(|ui| {
                        if theme::primary_button(ui, "Close", 100.0).clicked() {
                            self.show_shortcuts_help = false;
                        }
                    });
                });
        }
    }

    fn screenshot(&mut self, ctx: &egui::Context) {
        if self.shot.is_none() {
            return;
        }
        ctx.request_repaint();
        let Some(shot) = self.shot.as_mut() else {
            return;
        };
        if self.frames == 2 {
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::new(1180.0, 760.0)));
        }
        let ready = self.frames > 24 && self.extract.scan_rx.is_none();

        if ready && !shot.requested {
            shot.requested = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
            ctx.request_repaint();
        } else if shot.requested {
            ctx.request_repaint();
        }
        let image = ctx.input(|input| {
            input.events.iter().find_map(|event| match event {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(image) = image {
            let path = shot.path.clone();
            save_png(&path, &image);
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else if shot.requested && self.frames > 240 {
            eprintln!("dzip-gui: no screenshot arrived; closing");
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn sidebar(&mut self, ctx: &egui::Context) {
        let free = self.cached_free();
        egui::SidePanel::left("sidebar")
            .exact_width(SIDEBAR_W)
            .resizable(false)
            .frame(
                Frame::NONE
                    .fill(theme::SIDEBAR)
                    .inner_margin(Margin::symmetric(16, 22)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::hover());
                    ui.painter()
                        .rect_filled(rect, CornerRadius::same(11), theme::ACCENT);
                    theme::icon(
                        ui.painter(),
                        rect.shrink(8.0),
                        Icon::Archive,
                        Color32::from_rgb(10, 13, 22),
                    );
                    ui.add_space(2.0);
                    ui.vertical(|ui| {
                        ui.label(RichText::new("DelSpcZip").size(16.0).strong());
                        ui.label(
                            RichText::new("space-aware archiver")
                                .size(10.5)
                                .color(theme::FAINT),
                        );
                    });
                });
                ui.add_space(26.0);
                if self.nav_item(ui, View::Extract, Icon::Extract, "Extract") {
                    self.view = View::Extract;
                }
                if self.nav_item(ui, View::Create, Icon::Create, "Create") {
                    self.view = View::Create;
                }
                if self.nav_item(ui, View::Browse, Icon::Browse, "Browse") {
                    self.view = View::Browse;
                }
                if self.nav_item(ui, View::Settings, Icon::Settings, "Settings") {
                    self.view = View::Settings;
                }
                if self.nav_item(ui, View::About, Icon::About, "About") {
                    self.view = View::About;
                }

                // Recent files section
                ui.add_space(16.0);
                self.recent_files_section(ui);

                let remaining = ui.available_height() - 128.0;
                if remaining > 0.0 {
                    ui.add_space(remaining);
                }
                theme::flat_card().show(ui, |ui| {
                    theme::section(ui, "Free space");
                    ui.add_space(2.0);
                    ui.label(
                        RichText::new(free.map(human).unwrap_or_else(|| "unknown".into()))
                            .size(17.0)
                            .strong()
                            .color(theme::TEXT),
                    );
                    ui.label(
                        RichText::new("on this drive")
                            .size(11.0)
                            .color(theme::MUTED),
                    );
                });
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                            .size(11.0)
                            .color(theme::FAINT),
                    );
                    ui.label(RichText::new("MIT").size(11.0).color(theme::FAINT));
                });
                ui.label(
                    RichText::new("by Produde13213")
                        .size(11.0)
                        .color(theme::FAINT),
                );
                let sctx = ctx.clone();
                ui.add_space(14.0);
                // A small donate strip so the action is visible but unobtrusive.
                let r = ui
                    .allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::click())
                    .0;
                let painter = ui.painter();
                let hovered = ui.rect_contains_pointer(r);
                painter.rect_filled(
                    r,
                    CornerRadius::same(9),
                    if hovered {
                        theme::CARD_HOVER
                    } else {
                        theme::CARD
                    },
                );
                painter.rect_stroke(
                    r,
                    CornerRadius::same(9),
                    Stroke::new(1.0_f32, theme::BORDER),
                    egui::StrokeKind::Inside,
                );
                let label_pos = egui::Pos2::new(r.left() + 12.0, r.center().y - 6.0);
                painter.text(
                    label_pos,
                    Align2::LEFT_CENTER,
                    "Support this tool",
                    FontId::proportional(12.0),
                    theme::MUTED,
                );
                let url_pos = egui::Pos2::new(r.left() + 12.0, r.center().y + 6.0);
                painter.text(
                    url_pos,
                    Align2::LEFT_CENTER,
                    theme::DONATE_URL,
                    FontId::proportional(10.5),
                    theme::ACCENT_TEXT,
                );
                if ui
                    .interact(r, ui.id().with("donate"), Sense::click())
                    .clicked()
                {
                    sctx.open_url(egui::OpenUrl::new_tab(theme::DONATE_URL));
                }
            });
    }

    fn nav_item(&mut self, ui: &mut Ui, target: View, icon: Icon, label: &str) -> bool {
        let active = self.view == target;
        let (rect, response) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 42.0), Sense::click());
        let painter = ui.painter();
        if active {
            painter.rect_filled(rect, CornerRadius::same(10), theme::ACCENT_DIM);
            painter.rect_filled(
                egui::Rect::from_min_size(rect.min + Vec2::new(0.0, 10.0), Vec2::new(3.0, 22.0)),
                CornerRadius::same(2),
                theme::ACCENT,
            );
        } else if response.hovered() {
            painter.rect_filled(rect, CornerRadius::same(10), theme::CARD);
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let icon_rect =
            egui::Rect::from_min_size(rect.min + Vec2::new(14.0, 11.5), Vec2::splat(19.0));
        theme::icon(
            painter,
            icon_rect,
            icon,
            if active {
                theme::ACCENT_TEXT
            } else {
                theme::MUTED
            },
        );
        painter.text(
            egui::Pos2::new(rect.left() + 46.0, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(14.0),
            if active { theme::TEXT } else { theme::MUTED },
        );
        response.clicked()
    }

    fn recent_files_section(&mut self, ui: &mut Ui) {
        let recent = self.settings.get_recent_archives();
        if recent.is_empty() {
            return;
        }
        theme::section(ui, "Recent");
        ui.add_space(4.0);
        for path in recent.iter().take(5) {
            let name = path.file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| path.display().to_string());
            let truncated = if name.len() > 30 {
                format!("{}â€¦", &name[..27])
            } else {
                name
            };
            let response = ui.add(
                egui::Button::new(RichText::new(truncated).size(12.0).color(theme::MUTED))
                    .fill(Color32::TRANSPARENT)
                    .stroke(Stroke::NONE)
                    .min_size(Vec2::new(ui.available_width(), 28.0))
                    .corner_radius(CornerRadius::same(6))
            ).on_hover_text(path.display().to_string());
            if response.clicked() {
                self.load_archive(path.clone());
            }
            if response.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
        }
        ui.add_space(8.0);
    }

    fn main(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(
                Frame::NONE
                    .fill(theme::BG)
                    .inner_margin(Margin::symmetric(30, 24)),
            )
            .show(ctx, |ui| match self.view {
                View::Extract => self.extract_view(ui),
                View::Create => self.create_view(ui),
                View::Browse => self.browse_view(ui),
                View::Settings => self.settings_view(ui),
                View::About => self.about_view(ui),
            });

        if self.hover_drop {
            let rect = ctx.content_rect().shrink(7.0);
            let painter = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new("drop_ring"),
            ));
            painter.rect_stroke(
                rect,
                CornerRadius::same(14),
                Stroke::new(2.0_f32, theme::ACCENT),
                egui::StrokeKind::Inside,
            );
        }
    }

    fn header(&mut self, ui: &mut Ui, title: &str, subtitle: &str) {
        let ctx = ui.ctx().clone();
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new(title).size(26.0).strong().color(theme::TEXT));
                ui.label(RichText::new(subtitle).size(12.5).color(theme::MUTED));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.view == View::Extract
                    && theme::ghost_button(ui, "Open archive")
                        .on_hover_text("Ctrl+O")
                        .clicked()
                {
                    self.pick_archive();
                }
                if theme::donate_button(ui).clicked() {
                    ctx.open_url(egui::OpenUrl::new_tab(theme::DONATE_URL));
                }
            });
        });
    }

    fn extract_view(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.header(
            ui,
            "Extract",
            "Unpack an archive while giving its disk space back as you go.",
        );
        ui.add_space(16.0);

        match &self.extract.scan {
            ScanState::Empty => {
                self.extract_hero(ui, &ctx);
                return;
            }
            ScanState::Scanning => {
                self.scanning_card(ui);
                return;
            }
            ScanState::Failed(err) => {
                let err = err.clone();
                self.failure_card(ui, "Could not read that archive", &err);
                return;
            }
            ScanState::Ready(_) => {}
        }

        if self.extract.running {
            self.extract_progress(ui);
            return;
        }
        if let Some(outcome) = &self.extract.outcome {
            match outcome {
                Outcome::Done(_) => {
                    self.extract_success(ui);
                    return;
                }
                Outcome::Cancelled => {
                    self.extract_cancelled(ui);
                    return;
                }
                Outcome::Failed(_) => {
                    self.extract_failed(ui);
                    return;
                }
            }
        }
        self.extract_detail(ui);
    }

    fn extract_hero(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let height = (ui.available_height() - 92.0).clamp(280.0, 560.0);
        let (rect, response) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
        let active = self.hover_drop;
        let painter = ui.painter().clone();
        painter.rect_filled(
            rect,
            CornerRadius::same(16),
            if active {
                theme::CARD_HOVER
            } else {
                theme::CARD
            },
        );
        theme::dashed_rect(
            &painter,
            rect.shrink(1.0),
            16.0,
            if active { theme::ACCENT } else { theme::BORDER },
            7.0,
            6.0,
        );
        let center = rect.center();
        let icon_center = center + Vec2::new(0.0, -92.0);
        painter.circle_filled(icon_center, 32.0, theme::ACCENT_DIM);
        painter.circle_stroke(icon_center, 32.0, Stroke::new(1.0_f32, theme::ACCENT));
        theme::icon(
            &painter,
            egui::Rect::from_center_size(icon_center, Vec2::splat(26.0)),
            Icon::Archive,
            theme::ACCENT_TEXT,
        );
        painter.text(
            center + Vec2::new(0.0, -24.0),
            Align2::CENTER_CENTER,
            if active {
                "Drop it right here"
            } else {
                "Drop a .zip archive"
            },
            FontId::proportional(24.0),
            theme::TEXT,
        );
        painter.text(
            center + Vec2::new(0.0, 4.0),
            Align2::CENTER_CENTER,
            "It unpacks into about the size of the archive, not twice of it.",
            FontId::proportional(13.0),
            theme::MUTED,
        );
        let button_rect =
            egui::Rect::from_center_size(center + Vec2::new(0.0, 60.0), Vec2::new(200.0, 44.0));
        let button = Button::new(
            RichText::new("Choose archive")
                .size(14.5)
                .strong()
                .color(Color32::from_rgb(12, 16, 28)),
        )
        .fill(theme::ACCENT)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(11));
        if ui
            .put(button_rect, button)
            .on_hover_text("Ctrl+O")
            .clicked()
        {
            self.pick_archive();
        }
        if response.hovered() && !ui.rect_contains_pointer(button_rect) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Default);
        }
        let notes = [
            "Verified before release",
            "AES-256 + ZipCrypto",
            "Resumes after a crash",
        ];
        let widths: Vec<f32> = notes
            .iter()
            .map(|note| {
                ui.painter()
                    .layout_no_wrap(
                        (**note).to_string(),
                        FontId::proportional(11.0),
                        theme::MUTED,
                    )
                    .size()
                    .x
            })
            .collect();
        let gap = 22.0;
        let total = widths.iter().sum::<f32>() + gap * (notes.len() - 1) as f32;
        let mut x = center.x - total / 2.0;
        let y = center.y + 116.0;
        for (note, width) in notes.iter().zip(widths) {
            painter.circle_filled(egui::Pos2::new(x + 3.0, y), 2.6, theme::GREEN);
            painter.text(
                egui::Pos2::new(x + 12.0, y),
                Align2::LEFT_CENTER,
                *note,
                FontId::proportional(11.0),
                theme::FAINT,
            );
            x += width + 12.0 + gap;
        }
        if self.hover_drop {
            ctx.request_repaint();
        }
    }

    fn scanning_card(&mut self, ui: &mut Ui) {
        theme::card().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new("Reading the archive directory...").size(14.0));
            });
        });
    }

    fn extract_detail(&mut self, ui: &mut Ui) {
        // Extract all needed data from loaded to avoid borrow issues in closures
        let (name, parent, len, total, files, dirs, encrypted, aes, unsafe_paths, largest, rows, more, archive_path, smart_extract_desc) = {
            let Some(loaded) = self.extract.loaded() else {
                return;
            };
            let name = loaded
                .path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| loaded.path.display().to_string());
            let parent = loaded
                .path
                .parent()
                .map(|path| path.display().to_string())
                .unwrap_or_default();
            let len = loaded.len;
            let total = loaded.total;
            let files = loaded.files;
            let dirs = loaded.dirs;
            let encrypted = loaded.encrypted;
            let aes = loaded.aes;
            let unsafe_paths = loaded.unsafe_paths;
            let largest = loaded.largest.clone();
            let rows: Vec<Row> = loaded.rows.clone();
            let more = loaded.more;
            let archive_path = loaded.path.clone();
            
            // Compute smart extraction description
            let smart_extract_desc = if self.settings.smart_extract_mode != SmartExtractMode::Never {
                archive::scan(&archive_path).ok().and_then(|scan| {
                    let structure = ArchiveRootStructure::from_scan(&scan);
                    let should_smart = match self.settings.smart_extract_mode {
                        SmartExtractMode::Always => true,
                        SmartExtractMode::SingleRootOnly => {
                            matches!(structure, ArchiveRootStructure::SingleFile(_) | ArchiveRootStructure::SingleDirectory(_))
                        }
                        SmartExtractMode::Never => false,
                    };
                    if should_smart {
                        Some(structure.description())
                    } else {
                        None
                    }
                })
            } else {
                None
            };
            
            (name, parent, len, total, files, dirs, encrypted, aes, unsafe_paths, largest, rows, more, archive_path, smart_extract_desc)
        };

        let mut change = false;
        let mut browse = false;
        let mut start = false;
        let mut toggle_reclaim = false;
        let mut output_changed = false;

        let space = self.extract.space.clone();
        let ready = !(encrypted && self.extract.password.is_empty());
        let note = if !ready {
            Some(("Enter the password to continue", theme::AMBER))
        } else if space.as_ref().map(|s| s.reclaiming).unwrap_or(true) {
            Some((
                "Each file is released from the archive only after it is verified.",
                theme::GREEN,
            ))
        } else {
            Some((
                "Space release is off: this run needs the full unpacked size.",
                theme::AMBER,
            ))
        };

        let footer = egui::TopBottomPanel::bottom("extract_footer")
            .frame(Frame::NONE)
            .show_inside(ui, |ui| {
                ui.add_space(8.0);
                theme::card().show(ui, |ui| {
                    inner_card(ui);
                    ui.horizontal(|ui| {
                        if let Some((note, tint)) = note {
                            let (dot, _) = ui.allocate_exact_size(Vec2::splat(7.0), Sense::hover());
                            ui.painter().circle_filled(dot.center(), 3.0, tint);
                            ui.label(RichText::new(note).size(11.5).color(theme::MUTED));
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let response = ui
                                .add_enabled_ui(ready, |ui| {
                                    theme::primary_button(
                                        ui,
                                        &format!("Extract {}", human(total)),
                                        220.0,
                                    )
                                    .on_hover_text("Enter")
                                })
                                .inner;
                            if response.clicked() {
                                start = true;
                            }
                            ui.add_space(6.0);
                            if theme::ghost_button(ui, "Cancel")
                                .on_hover_text("Esc")
                                .clicked()
                            {
                                change = true;
                            }
                            ui.add_space(10.0);
                            ui.label(
                                RichText::new(format!(
                                    "into {}",
                                    theme::middle_truncate(&self.extract.output, 40)
                                ))
                                .size(11.0)
                                .color(theme::FAINT),
                            );
                        });
                    });
                });
            });

        let scroll = ScrollArea::vertical()
            .auto_shrink([false, false])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
            .show(ui, |ui| {
                theme::card().show(ui, |ui| {
                    inner_card(ui);
                    ui.horizontal(|ui| {
                        let (icon_rect, _) =
                            ui.allocate_exact_size(Vec2::splat(44.0), Sense::hover());
                        ui.painter().rect_filled(
                            icon_rect,
                            CornerRadius::same(12),
                            theme::ACCENT_DIM,
                        );
                        theme::icon(
                            ui.painter(),
                            icon_rect.shrink(10.0),
                            Icon::Archive,
                            theme::ACCENT_TEXT,
                        );
                        ui.add_space(4.0);
                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                ui.add(
                                    Label::new(
                                        RichText::new(&name).size(18.0).strong().color(theme::TEXT),
                                    )
                                    .truncate(),
                                );
                                if encrypted {
                                    theme::badge(
                                        ui,
                                        if aes { "AES-256" } else { "ZIPCRYPTO" },
                                        theme::AMBER,
                                        Color32::from_rgb(46, 36, 16),
                                    );
                                }
                            });
                            ui.add(
                                Label::new(
                                    RichText::new(&parent).size(11.5).color(theme::FAINT),
                                )
                                .truncate(),
                            );
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if theme::ghost_button(ui, "Change").clicked() {
                                change = true;
                            }
                        });
                    });
                    if encrypted {
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            theme::icon(
                                ui.painter(),
                                egui::Rect::from_min_size(
                                    ui.cursor().min + Vec2::new(1.0, 10.0),
                                    Vec2::splat(15.0),
                                ),
                                Icon::Lock,
                                theme::AMBER,
                            );
                            ui.add_space(18.0);
                            ui.label(RichText::new("Password").size(12.5).color(theme::MUTED));
                            let response = ui.add_sized(
                                [260.0, 34.0],
                                TextEdit::singleline(&mut self.extract.password)
                                    .password(true)
                                    .margin(Margin::symmetric(10, 7))
                                    .hint_text("Archive password"),
                            );
                            if std::mem::take(&mut self.extract.focus_password) {
                                response.request_focus();
                            }
                            ui.label(
                                RichText::new(if aes { "AES-256" } else { "ZipCrypto" })
                                    .size(10.5)
                                    .color(theme::FAINT),
                            );
                        });
                    }
                });
                ui.add_space(12.0);

                let stat_width = (ui.available_width() - 28.0) / 3.0;
                let needed = space.as_ref().map(|s| s.needed).unwrap_or(total);
                let fits = space.as_ref().map(|s| s.fits()).unwrap_or(true);
                let free = space.as_ref().and_then(|s| s.free);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 14.0;
                    theme::stat_card(
                        ui,
                        stat_width,
                        "ARCHIVE",
                        &human(len),
                        &format!("{} files, {} folders", files, dirs),
                        theme::TEXT,
                    );
                    theme::stat_card(
                        ui,
                        stat_width,
                        "UNPACKS TO",
                        &human(total),
                        largest
                            .as_ref()
                            .map(|(name, _)| format!("largest {}", theme::end_truncate(name, 22)))
                            .unwrap_or_default()
                            .as_str(),
                        theme::TEXT,
                    );
                    theme::stat_card(
                        ui,
                        stat_width,
                        "FREE SPACE NEEDED",
                        &human(needed),
                        &match free {
                            Some(free) => format!("{} free on target", human(free)),
                            None => "free space unknown".to_string(),
                        },
                        if fits { theme::GREEN } else { theme::RED },
                    );
                });
                ui.add_space(12.0);

                // Smart extraction preview - use pre-computed description
                if let Some(desc) = smart_extract_desc {
                    theme::flat_card().show(ui, |ui| {
                        ui.horizontal(|ui| {
                            theme::icon(ui.painter(), egui::Rect::from_min_size(ui.cursor().min + Vec2::new(0.0, 2.0), Vec2::splat(16.0)), Icon::Extract, theme::GREEN);
                            ui.add_space(8.0);
                            ui.vertical(|ui| {
                                ui.label(RichText::new("Smart extraction").size(12.0).strong().color(theme::GREEN));
                                ui.label(RichText::new(desc).size(11.0).color(theme::MUTED));
                            });
                        });
                    });
                    ui.add_space(8.0);
                }

                theme::card().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        theme::section(ui, "Contents");
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!(
                                    "{}{}",
                                    rows.len(),
                                    if more > 0 {
                                        format!(" of {} entries", rows.len() + more)
                                    } else {
                                        " entries".to_string()
                                    }
                                ))
                                .size(10.5)
                                .color(theme::FAINT),
                            );
                        });
                    });
                    ui.add_space(4.0);
                    for row in &rows {
                        row_line(ui, row);
                    }
                    if more > 0 {
                        ui.add_space(2.0);
                        ui.label(
                            RichText::new(format!("and {} more entries...", more))
                                .size(11.0)
                                .color(theme::FAINT),
                        );
                    }
                });
                ui.add_space(12.0);

                theme::card().show(ui, |ui| {
                    theme::section(ui, "Options");
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Extract to").size(12.5).color(theme::MUTED));
                        let width = (ui.available_width() - 106.0).max(160.0);
                        let response = ui.add_sized(
                            [width, 34.0],
                            TextEdit::singleline(&mut self.extract.output)
                                .font(TextStyle::Body)
                                .margin(Margin::symmetric(10, 7))
                                .hint_text("Folder to unpack into"),
                        );
                        if response.changed() {
                            output_changed = true;
                        }
                        if theme::ghost_button(ui, "Browse").clicked() {
                            browse = true;
                        }
                    });
                    ui.add_space(8.0);
                    if theme::switch_row(
                        ui,
                        &mut self.extract.force,
                        "Overwrite existing files",
                        "Replace files already sitting in the output folder",
                    ) {
                        output_changed = true;
                    }
                    if theme::switch_row(
                        ui,
                        &mut self.extract.reclaim,
                        "Give space back while it unpacks",
                        "Delete archive bytes that are already safely on disk",
                    ) {
                        toggle_reclaim = true;
                    }
                    ui.add_space(2.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Workers").size(12.0).color(theme::MUTED));
                        ui.add(DragValue::new(&mut self.extract.jobs).range(1..=16));
                        ui.label(
                            RichText::new("threads unpacking at once")
                                .size(11.0)
                                .color(theme::FAINT),
                        );
                    });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Smart extraction").size(12.5).color(theme::MUTED));
                        ui.add_space(8.0);
                        egui::ComboBox::from_label("")
                            .selected_text(self.settings.smart_extract_mode.label())
                            .show_ui(ui, |ui| {
                                for mode in SmartExtractMode::all() {
                                    ui.selectable_value(
                                        &mut self.settings.smart_extract_mode,
                                        *mode,
                                        mode.label(),
                                    );
                                }
                            });
                    });
                    ui.add_space(2.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Open folder after extract").size(12.5).color(theme::MUTED));
                        ui.add_space(8.0);
                        let mut open_after = self.settings.open_folder_after_extract;
                        if ui.checkbox(&mut open_after, "").changed() {
                            self.settings.open_folder_after_extract = open_after;
                            self.mark_settings_dirty();
                        }
                    });
                    if unsafe_paths > 0 {
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(format!(
                                "{} unsafe path(s) will be skipped",
                                unsafe_paths
                            ))
                            .size(11.5)
                            .color(theme::AMBER),
                        );
                    }
                });
                ui.add_space(12.0);

                if let Some(err) = &self.extract.error {
                    error_card(ui, err);
                    ui.add_space(10.0);
                }

                let space = self.extract.space.clone();
                if let Some(space) = &space {
                    if !space.fits() {
                        Frame::NONE
                            .fill(Color32::from_rgb(42, 31, 14))
                            .stroke(Stroke::new(1.0_f32, Color32::from_rgb(87, 64, 25)))
                            .corner_radius(CornerRadius::same(12))
                            .inner_margin(Margin::symmetric(14, 12))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new("Not enough free space on the target drive")
                                        .size(13.0)
                                        .strong()
                                        .color(theme::AMBER),
                                );
                                ui.label(
                                    RichText::new(format!(
                                        "This run needs about {}, only {} is free. Extracting with release on a different drive uses the full {}.",
                                        human(space.needed),
                                        space.free.map(human).unwrap_or_else(|| "0 B".into()),
                                        human(total)
                                    ))
                                    .size(11.5)
                                    .color(theme::MUTED),
                                );
                                ui.add_space(4.0);
                                theme::check(ui, &mut self.extract.ignore_space, "Extract anyway");
                            });
                        ui.add_space(10.0);
                    }
                }

            });

        if scroll.content_size.y > scroll.inner_rect.height() {
            let bottom = scroll.inner_rect.bottom().min(footer.response.rect.top());
            scroll_fade(
                ui,
                egui::Rect::from_min_max(
                    egui::Pos2::new(scroll.inner_rect.left(), bottom - 30.0),
                    egui::Pos2::new(scroll.inner_rect.right(), bottom),
                ),
            );
        }
        if change {
            self.extract.reset();
            self.extract.scan = ScanState::Empty;
            self.extract.refresh_space();
        }
        if browse {
            self.pick_output();
        }
        if start {
            self.start_extract();
        }
    }

    fn extract_progress(&mut self, ui: &mut Ui) {
        let Some(loaded) = self.extract.loaded() else {
            return;
        };
        let name = loaded
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let progress = self.extract.progress.clone();
        let fraction = if progress.total > 0 {
            (progress.done as f32 / progress.total as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let elapsed = progress.started.map(|at| at.elapsed()).unwrap_or_default();
        let speed = progress.done as f64 / elapsed.as_secs_f64().max(0.001);
        let current = progress.current.clone();
        let done = progress.done;
        let total = progress.total;
        let released = progress.released;
        let files = progress.files;
        let skipped = progress.skipped;
        let eta = (speed > 2048.0)
            .then(|| Duration::from_secs_f64(total.saturating_sub(done) as f64 / speed.max(1.0)));
        let cancelling = self.extract.cancel.load(Ordering::Relaxed);

        theme::card().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("Extracting {}", theme::end_truncate(&name, 52)))
                        .size(14.0)
                        .strong(),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{} files done", files))
                            .size(11.0)
                            .color(theme::FAINT),
                    );
                });
            });
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("{:.0}%", fraction * 100.0))
                        .size(42.0)
                        .strong()
                        .color(theme::TEXT),
                );
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(format!("{} of {}", human(done), human(total)))
                            .size(12.0)
                            .color(theme::MUTED),
                    );
                    ui.label(
                        RichText::new(format!("{} freed from the archive", human(released)))
                            .size(12.0)
                            .color(theme::GREEN),
                    );
                });
            });
            ui.add_space(10.0);
            theme::progress_bar(ui, fraction, 10.0);
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Now").size(11.0).color(theme::FAINT));
                ui.add(
                    Label::new(
                        RichText::new(theme::end_truncate(&current, 70))
                            .size(12.0)
                            .color(theme::TEXT),
                    )
                    .truncate(),
                );
            });
            ui.add_space(12.0);
            let width = (ui.available_width() - 42.0) / 4.0;
            ui.spacing_mut().item_spacing.x = 14.0;
            let files_hint = if skipped > 0 {
                format!("{} skipped", skipped)
            } else {
                "all new".to_string()
            };
            ui.horizontal(|ui| {
                theme::stat_card(ui, width, "WRITTEN", &human(done), "", theme::TEXT);
                theme::stat_card(
                    ui,
                    width,
                    "RELEASED",
                    &human(released),
                    "archive space back",
                    theme::GREEN,
                );
                theme::stat_card(
                    ui,
                    width,
                    "SPEED",
                    &format!("{}/s", human(speed as u64)),
                    &eta.map(|left| format!("{} left", fmt::human_duration(left)))
                        .unwrap_or_else(|| format!("{} elapsed", fmt::human_duration(elapsed))),
                    theme::TEXT,
                );
                theme::stat_card(
                    ui,
                    width,
                    "FILES",
                    &format!("{}", files),
                    &files_hint,
                    theme::TEXT,
                );
            });
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if cancelling {
                    ui.add_enabled_ui(false, |ui| theme::danger_button(ui, "Cancelling..."));
                    ui.label(
                        RichText::new(
                            "Letting the file in flight finish so nothing is left half written.",
                        )
                        .size(11.0)
                        .color(theme::AMBER),
                    );
                } else {
                    if theme::danger_button(ui, "Cancel")
                        .on_hover_text("Esc")
                        .clicked()
                        && !self.extract.cancel.load(Ordering::Relaxed)
                    {
                        self.extract.cancel.store(true, Ordering::Relaxed);
                    }
                    ui.label(
                        RichText::new(
                            "Cancelling keeps every finished file; run it again to resume.",
                        )
                        .size(11.0)
                        .color(theme::FAINT),
                    );
                }
            });
        });
    }

    fn extract_success(&mut self, ui: &mut Ui) {
        let Some(Outcome::Done(report)) = &self.extract.outcome else {
            return;
        };
        let files = report.files;
        let skipped = report.skipped;
        let bytes = report.bytes;
        let reclaimed = report.reclaimed;
        let elapsed = report.elapsed;
        let output_path = self.extract.last_output.clone().unwrap_or_default();
        let output = output_path.display().to_string();
        let mut again = false;
        let mut open = false;
        
        // Auto-open if setting is enabled
        if self.settings.open_folder_after_extract && !open {
            open_in_explorer(&output_path);
        }
        
        theme::card().show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(10.0);
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(56.0), Sense::hover());
                ui.painter()
                    .circle_filled(rect.center(), 28.0, Color32::from_rgb(20, 48, 39));
                theme::icon(ui.painter(), rect.shrink(14.0), Icon::Check, theme::GREEN);
                ui.add_space(10.0);
                ui.label(
                    RichText::new("Extraction complete")
                        .size(23.0)
                        .strong()
                        .color(theme::TEXT),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!(
                        "{} files written - {} freed from the archive",
                        files,
                        human(reclaimed)
                    ))
                    .size(13.0)
                    .color(theme::MUTED),
                );
                ui.add_space(18.0);
                let width = (ui.available_width() - 28.0) / 3.0;
                ui.spacing_mut().item_spacing.x = 14.0;
                let skipped_hint = if skipped > 0 {
                    format!("{} skipped", skipped)
                } else {
                    "verified".to_string()
                };
                ui.horizontal(|ui| {
                    theme::stat_card(ui, width, "WRITTEN", &human(bytes), "", theme::TEXT);
                    theme::stat_card(
                        ui,
                        width,
                        "RELEASED",
                        &human(reclaimed),
                        "space returned",
                        theme::GREEN,
                    );
                    theme::stat_card(
                        ui,
                        width,
                        "TOOK",
                        &fmt::human_duration(elapsed),
                        &skipped_hint,
                        theme::TEXT,
                    );
                });
                ui.add_space(10.0);
                ui.label(
                    RichText::new(format!("Into {}", output))
                        .size(11.5)
                        .color(theme::FAINT),
                );
                ui.add_space(18.0);
                let ghost_w = ui
                    .painter()
                    .layout_no_wrap(
                        "Extract another".to_owned(),
                        FontId::proportional(13.5),
                        theme::TEXT,
                    )
                    .size()
                    .x
                    + 30.0;
                let row_w = 190.0 + 8.0 + ghost_w;
                ui.horizontal(|ui| {
                    ui.add_space(((ui.available_width() - row_w) * 0.5).max(0.0));
                    if theme::primary_button(ui, "Open folder", 190.0)
                        .on_hover_text("Show the extracted files in Explorer")
                        .clicked()
                    {
                        open = true;
                    }
                    ui.add_space(8.0);
                    if theme::ghost_button(ui, "Extract another").clicked() {
                        again = true;
                    }
                });
                ui.add_space(6.0);
            });
        });
        if open {
            open_in_explorer(&output_path);
        }
        if again {
            self.extract.reset();
            self.extract.scan = ScanState::Empty;
        }
    }

    fn extract_cancelled(&mut self, ui: &mut Ui) {
        let mut resume = false;
        let mut again = false;
        theme::card().show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(16.0);
                ui.label(
                    RichText::new("Extraction cancelled")
                        .size(22.0)
                        .strong()
                        .color(theme::AMBER),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(
                        "Every finished file is safe. Running it again continues where it stopped.",
                    )
                    .size(12.5)
                    .color(theme::MUTED),
                );
                ui.add_space(18.0);
                ui.horizontal(|ui| {
                    if theme::primary_button(ui, "Resume", 180.0).clicked() {
                        resume = true;
                    }
                    ui.add_space(8.0);
                    if theme::ghost_button(ui, "Choose another").clicked() {
                        again = true;
                    }
                });
                ui.add_space(16.0);
            });
        });
        if resume {
            self.extract.outcome = None;
            self.start_extract();
        }
        if again {
            self.extract.reset();
            self.extract.scan = ScanState::Empty;
        }
    }

    fn extract_failed(&mut self, ui: &mut Ui) {
        let message = match &self.extract.outcome {
            Some(Outcome::Failed(message)) => message.clone(),
            _ => String::new(),
        };
        let destination = self
            .extract
            .last_output
            .clone()
            .unwrap_or_else(|| self.extract.output_path())
            .display()
            .to_string();
        let mut retry = false;
        let mut again = false;
        theme::card().show(ui, |ui| {
            ui.horizontal_top(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(46.0), Sense::hover());
                ui.painter()
                    .circle_filled(rect.center(), 23.0, Color32::from_rgb(48, 22, 26));
                theme::icon(ui.painter(), rect.shrink(13.0), Icon::Alert, theme::RED);
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new("Extraction stopped")
                            .size(19.0)
                            .strong()
                            .color(theme::RED),
                    );
                    ui.add_space(2.0);
                    ui.label(
                        RichText::new(format!("while writing into {}", destination))
                            .size(11.0)
                            .color(theme::FAINT),
                    );
                });
            });
            ui.add_space(12.0);
            ui.add(Label::new(RichText::new(&message).size(12.0).color(theme::MUTED)).wrap());
            ui.add_space(10.0);
            ui.label(
                RichText::new(
                    "The archive is untouched. Retrying resumes from the first unfinished file.",
                )
                .size(11.0)
                .color(theme::FAINT),
            );
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                if theme::primary_button(ui, "Retry", 150.0)
                    .on_hover_text("Enter")
                    .clicked()
                {
                    retry = true;
                }
                ui.add_space(8.0);
                if theme::ghost_button(ui, "Choose another").clicked() {
                    again = true;
                }
            });
        });
        if retry {
            self.extract.outcome = None;
            self.start_extract();
        }
        if again {
            self.extract.reset();
            self.extract.scan = ScanState::Empty;
        }
    }

    fn failure_card(&mut self, ui: &mut Ui, title: &str, message: &str) {
        let mut again = false;
        theme::card().show(ui, |ui| {
            ui.label(RichText::new(title).size(19.0).strong().color(theme::RED));
            ui.add_space(6.0);
            ui.add(Label::new(RichText::new(message).size(12.0).color(theme::MUTED)).wrap());
            ui.add_space(14.0);
            if theme::ghost_button(ui, "Choose another archive").clicked() {
                again = true;
            }
        });
        if again {
            self.extract.reset();
            self.extract.scan = ScanState::Empty;
        }
    }
    
    // Archive browser view
    fn browse_view(&mut self, ui: &mut Ui) {
        self.header(
            ui,
            "Browse Archive",
            "Explore archive contents like a file manager. Double-click to extract individual files.",
        );
        ui.add_space(16.0);
        
        // Check if we have a loaded archive
        let Some(loaded) = self.extract.loaded() else {
            theme::card().show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(40.0);
                    theme::icon(ui.painter(), egui::Rect::from_min_size(ui.cursor().min, Vec2::splat(64.0)), Icon::Archive, theme::MUTED);
                    ui.add_space(16.0);
                    ui.label(RichText::new("No archive loaded").size(20.0).strong().color(theme::TEXT));
                    ui.add_space(8.0);
                    ui.label(RichText::new("Load an archive from the Extract tab or drag & drop a .zip file here").size(13.0).color(theme::MUTED));
                    ui.add_space(24.0);
                    if theme::primary_button(ui, "Open Archive", 200.0).clicked() {
                        self.pick_archive();
                    }
                    ui.add_space(40.0);
                });
            });
            return;
        };
        
        // Scan the archive to get full entry list
        let scan = match delspczip::archive::scan(&loaded.path) {
            Ok(s) => s,
            Err(e) => {
                error_card(ui, &format!("Failed to read archive: {}", e));
                return;
            }
        };
        
        // Build tree structure
        let tree = crate::archive_browser::build_archive_tree(&scan);
        let mut flat_entries = Vec::new();
        crate::archive_browser::flatten_tree(&tree, 0, &mut flat_entries);
        
        // Search/filter state
        let mut search_query = String::new();
        ui.horizontal(|ui| {
            ui.label(RichText::new("Search:").size(13.0).color(theme::MUTED));
            ui.add_space(8.0);
            let response = ui.add_sized(
                [300.0, 34.0],
                TextEdit::singleline(&mut search_query)
                    .hint_text("Filter by name...")
                    .font(TextStyle::Body)
                    .margin(Margin::symmetric(10, 7)),
            );
            if response.changed() {
                // Search will be applied below
            }
        });
        ui.add_space(8.0);
        
        // Filter entries
        let filtered_entries: Vec<(usize, &crate::archive_browser::ArchiveEntry)> = if search_query.is_empty() {
            flat_entries
        } else {
            let mut temp = Vec::new();
            for (depth, entry) in &flat_entries {
                if entry.name.to_lowercase().contains(&search_query.to_lowercase()) {
                    temp.push((*depth, *entry));
                }
            }
            temp
        };
        
        // Toolbar
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{} items", filtered_entries.len())).size(11.0).color(theme::FAINT));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if theme::ghost_button(ui, "Extract All").clicked() {
                    self.view = View::Extract;
                }
                ui.add_space(8.0);
                if theme::ghost_button(ui, "Extract Selected").clicked() {
                    // TODO: Implement selected extraction
                }
            });
        });
        ui.add_space(4.0);
        
        // File list
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                theme::card().show(ui, |ui| {
                    inner_card(ui);
                    
                    // Header row
                    ui.horizontal(|ui| {
                        ui.add_space(4.0);
                        ui.label(RichText::new("Name").size(11.0).strong().color(theme::MUTED));
                        ui.add_space(16.0);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(RichText::new("Modified").size(11.0).strong().color(theme::MUTED));
                            ui.add_space(16.0);
                            ui.label(RichText::new("Size").size(11.0).strong().color(theme::MUTED));
                            ui.add_space(16.0);
                            ui.label(RichText::new("Packed").size(11.0).strong().color(theme::MUTED));
                            ui.add_space(16.0);
                            ui.label(RichText::new("Method").size(11.0).strong().color(theme::MUTED));
                        });
                    });
                    ui.add_space(4.0);
                    ui.painter().line_segment([
                        ui.cursor().min,
                        Pos2::new(ui.cursor().max.x, ui.cursor().min.y),
                    ], Stroke::new(1.0, theme::BORDER_SOFT));
                    ui.add_space(4.0);
                    
                    for (depth, entry) in &filtered_entries {
                        let indent = *depth as f32 * 20.0;
                        let row_height = 28.0;
                        let (rect, response) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), row_height),
                            Sense::click(),
                        );
                        
                        if response.hovered() {
                            ui.painter().rect_filled(rect, 0.0, theme::CARD_HOVER);
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        
                        if response.double_clicked() && !entry.is_dir {
                            // Extract single file
                            // TODO: Implement single file extraction
                        }
                        
                        let painter = ui.painter();
                        let text_y = rect.center().y;
                        
                        // Indentation
                        let name_x = rect.left() + 4.0 + indent;
                        
                        // Icon
                        let icon_color = if entry.is_dir { theme::AMBER } else { theme::MUTED };
                        let icon = if entry.is_dir { Icon::Archive } else { Icon::Check };
                        theme::icon(painter, egui::Rect::from_min_size(Pos2::new(name_x, text_y - 8.0), Vec2::splat(16.0)), icon, icon_color);
                        
                        // Name
                        let name_text = if entry.is_dir { format!("📁 {}", entry.name) } else { entry.name.clone() };
                        painter.text(
                            Pos2::new(name_x + 20.0, text_y),
                            Align2::LEFT_CENTER,
                            name_text,
                            FontId::proportional(12.0),
                            if entry.is_dir { theme::TEXT } else { theme::MUTED },
                        );
                        
                        // Modified
                        if let Some(modified) = entry.modified {
                            let datetime: chrono::DateTime<chrono::Local> = modified.into();
                            painter.text(
                                Pos2::new(rect.right() - 180.0, text_y),
                                Align2::RIGHT_CENTER,
                                datetime.format("%Y-%m-%d %H:%M").to_string(),
                                FontId::proportional(11.0),
                                theme::FAINT,
                            );
                        }
                        
                        // Size
                        if !entry.is_dir {
                            painter.text(
                                Pos2::new(rect.right() - 110.0, text_y),
                                Align2::RIGHT_CENTER,
                                crate::archive_browser::format_size(entry.size),
                                FontId::proportional(11.0),
                                theme::MUTED,
                            );
                            
                            // Packed size
                            painter.text(
                                Pos2::new(rect.right() - 60.0, text_y),
                                Align2::RIGHT_CENTER,
                                crate::archive_browser::format_size(entry.compressed_size),
                                FontId::proportional(11.0),
                                theme::FAINT,
                            );
                            
                            // Method
                            painter.text(
                                Pos2::new(rect.right() - 10.0, text_y),
                                Align2::RIGHT_CENTER,
                                entry.method.clone(),
                                FontId::proportional(10.0),
                                theme::FAINT,
                            );
                        } else {
                            // Directory - show total size
                            let total_size = crate::archive_browser::get_dir_size(entry);
                            if total_size > 0 {
                                painter.text(
                                    Pos2::new(rect.right() - 110.0, text_y),
                                    Align2::RIGHT_CENTER,
                                    crate::archive_browser::format_size(total_size),
                                    FontId::proportional(11.0),
                                    theme::FAINT,
                                );
                            }
                        }
                        
                        // Separator line
                        if response.hovered() || response.clicked() {
                            painter.line_segment([
                                Pos2::new(rect.left() + indent, rect.bottom()),
                                Pos2::new(rect.right(), rect.bottom()),
                            ], Stroke::new(1.0, theme::BORDER_SOFT));
                        }
                    }
                    
                    if filtered_entries.is_empty() {
                        ui.vertical_centered(|ui| {
                            ui.add_space(40.0);
                            ui.label(RichText::new("No matching files found").size(14.0).color(theme::FAINT));
                            ui.add_space(40.0);
                        });
                    }
                });
            });
    }
}

impl App {
    fn create_view(&mut self, ui: &mut Ui) {
        self.header(
            ui,
            "Create",
            "Pack a folder into a zip, with optional AES-256 protection.",
        );
        ui.add_space(16.0);
        if self.create.running {
            self.create_progress(ui);
            return;
        }
        if let Some(outcome) = &self.create.outcome {
            match outcome {
                CreateOutcome::Done(_) => {
                    self.create_success(ui);
                    return;
                }
                CreateOutcome::Cancelled => {
                    self.create_cancelled(ui);
                    return;
                }
                CreateOutcome::Failed(_) => {
                    self.create_failed(ui);
                    return;
                }
            }
        }
        self.create_form(ui);
    }

    fn create_form(&mut self, ui: &mut Ui) {
        let input = self.create.input.clone();
        let mut choose_folder = false;
        let mut change = false;
        let mut browse = false;
        let mut start = false;
        let ready = input.is_some() && !(self.create.protect && self.create.password.is_empty());
        let note = if input.is_none() {
            Some(("Pick a folder or file to pack first", theme::AMBER))
        } else if self.create.protect && self.create.password.is_empty() {
            Some(("Enter a password to continue", theme::AMBER))
        } else if self.create.aes && self.create.protect {
            Some((
                "AES-256 opens in 7-Zip, WinRAR and most modern tools.",
                theme::GREEN,
            ))
        } else {
            Some((
                "The archive is written once and checked when done.",
                theme::GREEN,
            ))
        };

        let footer = egui::TopBottomPanel::bottom("create_footer")
            .frame(Frame::NONE)
            .show_inside(ui, |ui| {
                ui.add_space(8.0);
                theme::card().show(ui, |ui| {
                    inner_card(ui);
                    ui.horizontal(|ui| {
                        if let Some((note, tint)) = note {
                            let (dot, _) = ui.allocate_exact_size(Vec2::splat(7.0), Sense::hover());
                            ui.painter().circle_filled(dot.center(), 3.0, tint);
                            ui.label(RichText::new(note).size(11.5).color(theme::MUTED));
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let response = ui
                                .add_enabled_ui(ready, |ui| {
                                    theme::primary_button(ui, "Create archive", 220.0)
                                        .on_hover_text("Enter")
                                })
                                .inner;
                            if response.clicked() {
                                start = true;
                            }
                            ui.add_space(10.0);
                            if !self.create.output.is_empty() {
                                ui.label(
                                    RichText::new(format!(
                                        "to {}",
                                        theme::middle_truncate(&self.create.output, 44)
                                    ))
                                    .size(11.0)
                                    .color(theme::FAINT),
                                );
                            }
                        });
                    });
                });
            });

        let scroll = ScrollArea::vertical()
            .auto_shrink([false, false])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
            .show(ui, |ui| {
                if let Some(input) = &input {
                    let name = input
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_else(|| input.display().to_string());
                    let folder = input.is_dir();
                    let parent = input
                        .parent()
                        .map(|path| path.display().to_string())
                        .unwrap_or_default();
                    theme::card().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            let (rect, _) =
                                ui.allocate_exact_size(Vec2::splat(44.0), Sense::hover());
                            ui.painter().rect_filled(
                                rect,
                                CornerRadius::same(12),
                                theme::ACCENT_DIM,
                            );
                            theme::icon(
                                ui.painter(),
                                rect.shrink(10.0),
                                Icon::Create,
                                theme::ACCENT_TEXT,
                            );
                            ui.add_space(4.0);
                            ui.vertical(|ui| {
                                ui.label(RichText::new(&name).size(17.0).strong());
                                ui.add(
                                    Label::new(
                                        RichText::new(&parent).size(11.5).color(theme::FAINT),
                                    )
                                    .truncate(),
                                );
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if theme::ghost_button(ui, "Change").clicked() {
                                    change = true;
                                }
                                theme::badge(
                                    ui,
                                    if folder { "FOLDER" } else { "FILE" },
                                    theme::ACCENT_TEXT,
                                    theme::ACCENT_DIM,
                                );
                            });
                        });
                    });
                } else {
                    let height = 176.0;
                    let (rect, _) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width(), height),
                        Sense::hover(),
                    );
                    let painter = ui.painter().clone();
                    painter.rect_filled(rect, CornerRadius::same(16), theme::CARD);
                    theme::dashed_rect(
                        &painter,
                        rect.shrink(1.0),
                        16.0,
                        if self.hover_drop {
                            theme::ACCENT
                        } else {
                            theme::BORDER
                        },
                        7.0,
                        6.0,
                    );
                    let center = rect.center();
                    painter.circle_filled(center + Vec2::new(0.0, -44.0), 22.0, theme::ACCENT_DIM);
                    theme::icon(
                        &painter,
                        egui::Rect::from_center_size(
                            center + Vec2::new(0.0, -44.0),
                            Vec2::splat(21.0),
                        ),
                        Icon::Create,
                        theme::ACCENT_TEXT,
                    );
                    painter.text(
                        center + Vec2::new(0.0, -4.0),
                        Align2::CENTER_CENTER,
                        "Drop a folder to zip",
                        FontId::proportional(20.0),
                        theme::TEXT,
                    );
                    let button_rect = egui::Rect::from_center_size(
                        center + Vec2::new(0.0, 36.0),
                        Vec2::new(176.0, 40.0),
                    );
                    let button =
                        ui.interact(button_rect, ui.id().with("choose_folder"), Sense::click());
                    let fill = if button.is_pointer_button_down_on() {
                        theme::ACCENT
                    } else if button.hovered() {
                        theme::ACCENT_HOVER
                    } else {
                        theme::ACCENT
                    };
                    painter.rect_filled(button_rect, CornerRadius::same(11), fill);
                    painter.text(
                        button_rect.center(),
                        Align2::CENTER_CENTER,
                        "Choose folder",
                        FontId::proportional(14.0),
                        Color32::from_rgb(12, 16, 28),
                    );
                    if button.clicked() {
                        choose_folder = true;
                    }
                    if button.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    painter.text(
                        center + Vec2::new(0.0, 70.0),
                        Align2::CENTER_CENTER,
                        "or drag in a folder or a single file",
                        FontId::proportional(11.0),
                        theme::FAINT,
                    );
                }

                ui.add_space(12.0);
                theme::card().show(ui, |ui| {
                    theme::section(ui, "Archive");
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Write to").size(12.5).color(theme::MUTED));
                        let width = (ui.available_width() - 108.0).max(200.0);
                        let response = ui.add_sized(
                            [width, 34.0],
                            TextEdit::singleline(&mut self.create.output)
                                .font(TextStyle::Body)
                                .margin(Margin::symmetric(10, 7))
                                .hint_text("Path of the .zip to create"),
                        );
                        if response.changed() {
                            self.create.output_touched = true;
                        }
                        if theme::ghost_button(ui, "Save as").clicked() {
                            browse = true;
                        }
                    });
                    ui.add_space(8.0);
                    theme::section(ui, "Compression");
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        for method in CompressionMethodSetting::all() {
                            if theme::chip(ui, self.create.method == *method, method.label())
                                .clicked()
                            {
                                self.create.method = *method;
                            }
                        }
                    });
                    ui.add_space(2.0);
                    ui.label(
                        RichText::new(method_hint(self.create.method))
                            .size(11.0)
                            .color(theme::FAINT),
                    );
                    ui.add_space(8.0);
                    theme::switch_row(
                        ui,
                        &mut self.create.force,
                        "Replace an existing file",
                        "Overwrite the .zip when that path already exists",
                    );
                    if theme::switch_row(
                        ui,
                        &mut self.create.protect,
                        "Password protect",
                        "Encrypt every entry in the new archive",
                    ) && self.create.protect
                    {
                        self.create.aes = true;
                        self.create.focus_password = true;
                    }
                    if self.create.protect {
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            theme::icon(
                                ui.painter(),
                                egui::Rect::from_min_size(
                                    ui.cursor().min + Vec2::new(1.0, 10.0),
                                    Vec2::splat(15.0),
                                ),
                                Icon::Lock,
                                theme::AMBER,
                            );
                            ui.add_space(18.0);
                            let response = ui.add_sized(
                                [250.0, 34.0],
                                TextEdit::singleline(&mut self.create.password)
                                    .password(true)
                                    .margin(Margin::symmetric(10, 7))
                                    .hint_text("Password for the archive"),
                            );
                            if std::mem::take(&mut self.create.focus_password) {
                                response.request_focus();
                            }
                            if theme::chip(ui, self.create.aes, "AES-256").clicked() {
                                self.create.aes = true;
                            }
                            if theme::chip(ui, !self.create.aes, "ZipCrypto").clicked() {
                                self.create.aes = false;
                            }
                        });
                        ui.add_space(2.0);
                        ui.label(
                            RichText::new(if self.create.aes {
                                "AES-256 is the strong option and needs a recent unzip tool."
                            } else {
                                "ZipCrypto is weak and should only be used for compatibility."
                            })
                            .size(11.0)
                            .color(theme::FAINT),
                        );
                    }
                });
                ui.add_space(12.0);
                if let Some(err) = &self.create.error {
                    error_card(ui, err);
                    ui.add_space(10.0);
                }
            });

        if scroll.content_size.y > scroll.inner_rect.height() {
            let bottom = scroll.inner_rect.bottom().min(footer.response.rect.top());
            scroll_fade(
                ui,
                egui::Rect::from_min_max(
                    egui::Pos2::new(scroll.inner_rect.left(), bottom - 30.0),
                    egui::Pos2::new(scroll.inner_rect.right(), bottom),
                ),
            );
        }

        if choose_folder {
            if let Some(path) = rfd::FileDialog::new().pick_folder() {
                self.set_create_input(path);
            }
        }
        if change {
            self.create.input = None;
            self.create.output.clear();
            self.create.output_touched = false;
            self.create.outcome = None;
            self.create.error = None;
        }
        if browse {
            let name = input
                .as_ref()
                .and_then(|path| path.file_name())
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| "archive.zip".into());
            let mut dialog = rfd::FileDialog::new()
                .add_filter("ZIP archive", &["zip"])
                .set_file_name(format!("{}.zip", name.trim_end_matches(".zip")));
            if let Some(path) = input
                .as_ref()
                .and_then(|path| path.parent())
                .filter(|path| path.exists())
            {
                dialog = dialog.set_directory(path);
            }
            if let Some(path) = dialog.save_file() {
                self.create.output = path.to_string_lossy().into_owned();
                self.create.output_touched = true;
            }
        }
        if start {
            self.start_create();
        }
    }

    fn create_progress(&mut self, ui: &mut Ui) {
        let progress = &self.create.progress;
        let fraction = if progress.total > 0 {
            (progress.done as f32 / progress.total as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let elapsed = progress.started.map(|at| at.elapsed()).unwrap_or_default();
        let speed = progress.done as f64 / elapsed.as_secs_f64().max(0.001);
        let (done, total, files, total_files, current) = (
            progress.done,
            progress.total,
            progress.files,
            progress.total_files,
            progress.current.clone(),
        );
        let eta = (speed > 2048.0)
            .then(|| Duration::from_secs_f64(total.saturating_sub(done) as f64 / speed.max(1.0)));
        let cancelling = self.create.cancel.load(Ordering::Relaxed);
        let target = self.create.output.clone();
        theme::card().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Building archive").size(15.0).strong());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{} of {} files", files, total_files))
                            .size(11.0)
                            .color(theme::FAINT),
                    );
                });
            });
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("{:.0}%", fraction * 100.0))
                        .size(42.0)
                        .strong(),
                );
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(format!("{} of {}", human(done), human(total)))
                            .size(12.0)
                            .color(theme::MUTED),
                    );
                    ui.label(
                        RichText::new(match eta {
                            Some(left) => format!(
                                "{}/s - {} left",
                                human(speed as u64),
                                fmt::human_duration(left)
                            ),
                            None => format!("{}/s", human(speed as u64)),
                        })
                        .size(12.0)
                        .color(theme::GREEN),
                    );
                });
            });
            ui.add_space(10.0);
            theme::progress_bar(ui, fraction, 10.0);
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Now").size(11.0).color(theme::FAINT));
                ui.add(
                    Label::new(
                        RichText::new(theme::end_truncate(&current, 70))
                            .size(12.0)
                            .color(theme::TEXT),
                    )
                    .truncate(),
                );
            });
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!("Into {}", target))
                    .size(11.0)
                    .color(theme::FAINT),
            );
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if cancelling {
                    ui.add_enabled_ui(false, |ui| theme::danger_button(ui, "Cancelling..."));
                    ui.label(
                        RichText::new(
                            "The half-written archive is removed once the current file ends.",
                        )
                        .size(11.0)
                        .color(theme::AMBER),
                    );
                } else {
                    if theme::danger_button(ui, "Cancel")
                        .on_hover_text("Esc")
                        .clicked()
                        && !self.create.cancel.load(Ordering::Relaxed)
                    {
                        self.create.cancel.store(true, Ordering::Relaxed);
                    }
                    ui.label(
                        RichText::new("A partial archive is removed if you cancel.")
                            .size(11.0)
                            .color(theme::FAINT),
                    );
                }
            });
        });
    }

    fn create_success(&mut self, ui: &mut Ui) {
        let Some(CreateOutcome::Done(report)) = &self.create.outcome else {
            return;
        };
        let entries = report.entries;
        let bytes = report.bytes;
        let elapsed = report.elapsed;
        let output = report.output.clone();
        let archive_len = std::fs::metadata(&output)
            .map(|meta| meta.len())
            .unwrap_or(0);
        let mut again = false;
        let mut open = false;
        theme::card().show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(10.0);
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(56.0), Sense::hover());
                ui.painter()
                    .circle_filled(rect.center(), 28.0, theme::GREEN_DIM);
                theme::icon(ui.painter(), rect.shrink(14.0), Icon::Check, theme::GREEN);
                ui.add_space(10.0);
                ui.label(RichText::new("Archive created").size(23.0).strong());
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!(
                        "{} files packed into {}",
                        entries,
                        human(archive_len)
                    ))
                    .size(13.0)
                    .color(theme::MUTED),
                );
                ui.add_space(18.0);
                let width = (ui.available_width() - 28.0) / 3.0;
                ui.spacing_mut().item_spacing.x = 14.0;
                let ratio_hint = if bytes > 0 {
                    format!(
                        "{:.0}% of original",
                        archive_len as f64 / bytes as f64 * 100.0
                    )
                } else {
                    String::new()
                };
                ui.horizontal(|ui| {
                    theme::stat_card(
                        ui,
                        width,
                        "ARCHIVE",
                        &human(archive_len),
                        "on disk",
                        theme::TEXT,
                    );
                    theme::stat_card(
                        ui,
                        width,
                        "CONTENTS",
                        &human(bytes),
                        &ratio_hint,
                        theme::TEXT,
                    );
                    theme::stat_card(
                        ui,
                        width,
                        "TOOK",
                        &fmt::human_duration(elapsed),
                        "",
                        theme::TEXT,
                    );
                });
                ui.add_space(10.0);
                ui.add(
                    Label::new(
                        RichText::new(format!("Saved to {}", output.display()))
                            .size(11.5)
                            .color(theme::FAINT),
                    )
                    .truncate(),
                );
                ui.add_space(18.0);
                ui.horizontal(|ui| {
                    if theme::primary_button(ui, "Show in Explorer", 210.0).clicked() {
                        open = true;
                    }
                    ui.add_space(8.0);
                    if theme::ghost_button(ui, "Create another").clicked() {
                        again = true;
                    }
                });
                ui.add_space(6.0);
            });
        });
        if open {
            open_in_explorer(&output);
        }
        if again {
            self.create = CreateState::new();
        }
    }

    fn create_cancelled(&mut self, ui: &mut Ui) {
        let mut again = false;
        theme::card().show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(14.0);
                ui.label(
                    RichText::new("Archive cancelled")
                        .size(21.0)
                        .strong()
                        .color(theme::AMBER),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(
                        "The partial file was removed; nothing half-written is left behind.",
                    )
                    .size(12.5)
                    .color(theme::MUTED),
                );
                ui.add_space(16.0);
                if theme::primary_button(ui, "Start over", 180.0).clicked() {
                    again = true;
                }
                ui.add_space(14.0);
            });
        });
        if again {
            self.create.outcome = None;
        }
    }

    fn create_failed(&mut self, ui: &mut Ui) {
        let message = match &self.create.outcome {
            Some(CreateOutcome::Failed(message)) => message.clone(),
            _ => String::new(),
        };
        let mut retry = false;
        theme::card().show(ui, |ui| {
            ui.label(
                RichText::new("Could not create the archive")
                    .size(19.0)
                    .strong()
                    .color(theme::RED),
            );
            ui.add_space(6.0);
            ui.add(Label::new(RichText::new(&message).size(12.0).color(theme::MUTED)).wrap());
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                if theme::primary_button(ui, "Try again", 150.0).clicked() {
                    retry = true;
                }
                ui.add_space(8.0);
                if theme::ghost_button(ui, "Back").clicked() {
                    retry = false;
                }
            });
        });
        if retry {
            self.create.outcome = None;
        }
    }

    fn about_view(&mut self, ui: &mut Ui) {
        self.header(
            ui,
            "About",
            "A small tool that unzips big archives without needing a second disk.",
        );
        ui.add_space(16.0);
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                theme::card().show(ui, |ui| {
                    inner_card(ui);
                    ui.horizontal(|ui| {
                        let (rect, _) =
                            ui.allocate_exact_size(Vec2::splat(56.0), Sense::hover());
                        ui.painter()
                            .rect_filled(rect, CornerRadius::same(15), theme::ACCENT);
                        theme::icon(
                            ui.painter(),
                            rect.shrink(13.0),
                            Icon::Archive,
                            Color32::from_rgb(10, 13, 22),
                        );
                        ui.add_space(4.0);
                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("DelSpcZip").size(24.0).strong());
                                theme::badge(
                                    ui,
                                    &format!("v{}", env!("CARGO_PKG_VERSION")),
                                    theme::MUTED,
                                    theme::FIELD,
                                );
                            });
                            ui.label(
                                RichText::new(
                                    "Space-aware ZIP extraction with Explorer integration. No telemetry, no network calls.",
                                )
                                .size(12.5)
                                .color(theme::MUTED),
                            );
                        });
                    });
                });
                ui.add_space(12.0);
                ui.horizontal_top(|ui| {
                    let gap = 14.0;
                    ui.spacing_mut().item_spacing.x = gap;
                    let total = ui.available_width();
                    let left_w = (total - gap) * 0.6;
                    let right_w = total - gap - left_w;
                    ui.allocate_ui_with_layout(
                        Vec2::new(left_w, 0.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            theme::card().show(ui, |ui| {
                                inner_card(ui);
                                theme::section(ui, "How the space is saved");
                                ui.add_space(8.0);
                                for (number, title, body) in [
                                    (
                                        "1",
                                        "Read in physical order",
                                        "Entries are unpacked in the order they sit inside the zip, so consumed bytes stay contiguous.",
                                    ),
                                    (
                                        "2",
                                        "Verify, then release",
                                        "Every file is CRC-checked and flushed to disk before the archive's copy of it is punched out.",
                                    ),
                                    (
                                        "3",
                                        "Resume, never restart",
                                        "A small journal remembers finished files, so a crash costs seconds, not gigabytes.",
                                    ),
                                ] {
                                    ui.horizontal(|ui| {
                                        let (rect, _) = ui.allocate_exact_size(
                                            Vec2::splat(28.0),
                                            Sense::hover(),
                                        );
                                        ui.painter().circle_filled(
                                            rect.center(),
                                            14.0,
                                            theme::ACCENT_DIM,
                                        );
                                        ui.painter().text(
                                            rect.center(),
                                            Align2::CENTER_CENTER,
                                            number,
                                            FontId::proportional(12.5),
                                            theme::ACCENT_TEXT,
                                        );
                                        ui.vertical(|ui| {
                                            ui.label(RichText::new(title).size(13.0).strong());
                                            ui.label(
                                                RichText::new(body).size(11.5).color(theme::MUTED),
                                            );
                                        });
                                    });
                                    ui.add_space(6.0);
                                }
                            });
                            ui.add_space(12.0);
                            theme::card().show(ui, |ui| {
                                inner_card(ui);
                                theme::section(ui, "Links");
                                ui.add_space(6.0);
                                ui.hyperlink_to(
                                    RichText::new("github.com/Produde13213/DelSpcZip").size(12.5),
                                    "https://github.com/Produde13213/DelSpcZip",
                                );
                                ui.hyperlink_to(
                                    RichText::new("MIT license").size(12.5),
                                    "https://github.com/Produde13213/DelSpcZip/blob/main/LICENSE",
                                );
                                ui.add_space(4.0);
                                if theme::donate_button(ui).clicked() {
                                    ui.ctx().open_url(egui::OpenUrl::new_tab(theme::DONATE_URL));
                                }
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(
                                        "Built with Rust, egui and the zip crate.",
                                    )
                                    .size(11.0)
                                    .color(theme::FAINT),
                                );
                            });
                        },
                    );
                    ui.allocate_ui_with_layout(
                        Vec2::new(right_w, 0.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            theme::stat_card(
                                ui,
                                right_w,
                                "ARCHIVE FORMAT",
                                "ZIP",
                                "ZIP64, AES-256, ZipCrypto",
                                theme::TEXT,
                            );
                            ui.add_space(12.0);
                            theme::stat_card(
                                ui,
                                right_w,
                                "PLATFORMS",
                                "Windows, Linux, macOS",
                                "Explorer menu on Windows",
                                theme::TEXT,
                            );
                            ui.add_space(12.0);
                            theme::card().show(ui, |ui| {
                                inner_card(ui);
                                theme::section(ui, "Keyboard");
                                ui.add_space(6.0);
                                for (keys, what) in [
                                    ("Ctrl+O", "Open an archive"),
                                    ("Enter", "Start the current job"),
                                    ("Esc", "Cancel a running job"),
                                ] {
                                    ui.horizontal(|ui| {
                                        theme::kbd(ui, keys, 54.0);
                                        ui.add_space(4.0);
                                        ui.label(
                                            RichText::new(what).size(12.0).color(theme::MUTED),
                                        );
                                    });
                                    ui.add_space(4.0);
                                }
                            });
                        },
                    );
                });

                ui.add_space(8.0);
            });
    }

    fn settings_view(&mut self, ui: &mut Ui) {
        self.header(
            ui,
            "Settings",
            "Configure DelSpcZip behavior and appearance.",
        );
        ui.add_space(16.0);
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // General settings
                theme::card().show(ui, |ui| {
                    inner_card(ui);
                    theme::section(ui, "General");
                    ui.add_space(8.0);
                    theme::switch_row(
                        ui,
                        &mut self.settings.confirm_overwrite,
                        "Confirm before overwriting",
                        "Ask before replacing existing files during extraction",
                    );
                    ui.add_space(4.0);
                    theme::switch_row(
                        ui,
                        &mut self.settings.auto_open_output,
                        "Open output folder after extraction",
                        "Automatically open the destination folder when extraction completes",
                    );
                    ui.add_space(4.0);
                    theme::switch_row(
                        ui,
                        &mut self.settings.check_updates_on_startup,
                        "Check for updates on startup",
                        "Automatically check GitHub for new releases when the app starts",
                    );
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Log level").size(13.0).color(theme::TEXT));
                        ui.add_space(8.0);
                        egui::ComboBox::from_label("")
                            .selected_text(format!("{:?}", self.settings.log_level))
                            .show_ui(ui, |ui| {
                                for level in [
                                    crate::settings::LogLevel::Error,
                                    crate::settings::LogLevel::Warn,
                                    crate::settings::LogLevel::Info,
                                    crate::settings::LogLevel::Debug,
                                    crate::settings::LogLevel::Trace,
                                ] {
                                    ui.selectable_value(
                                        &mut self.settings.log_level,
                                        level,
                                        format!("{:?}", level),
                                    );
                                }
                            });
                    });
                    ui.add_space(4.0);
                    if theme::switch_row(
                        ui,
                        &mut self.settings.enable_experimental,
                        "Enable experimental features",
                        "Enable features that are not yet fully tested",
                    ) {
                        self.mark_settings_dirty();
                    }
                });
                ui.add_space(12.0);

                // Appearance settings
                theme::card().show(ui, |ui| {
                    inner_card(ui);
                    theme::section(ui, "Appearance");
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Theme").size(13.0).color(theme::TEXT));
                        ui.add_space(8.0);
                        egui::ComboBox::from_label("")
                            .selected_text(format!("{:?}", self.settings.theme_mode))
                            .show_ui(ui, |ui| {
                                for mode in [
                                    crate::settings::ThemeMode::System,
                                    crate::settings::ThemeMode::Dark,
                                    crate::settings::ThemeMode::Light,
                                ] {
                                    ui.selectable_value(
                                        &mut self.settings.theme_mode,
                                        mode,
                                        format!("{:?}", mode),
                                    );
                                }
                            });
                    });
                    ui.add_space(4.0);
                    ui.label(RichText::new("Light theme and custom accent colors coming soon").size(11.0).color(theme::FAINT));
                });
                ui.add_space(12.0);

                // Extraction defaults
                theme::card().show(ui, |ui| {
                    inner_card(ui);
                    theme::section(ui, "Extraction Defaults");
                    ui.add_space(8.0);
                    theme::switch_row(
                        ui,
                        &mut self.settings.default_reclaim,
                        "Release space by default",
                        "Free disk space as files are extracted (requires NTFS/ReFS/APFS/ext4)",
                    );
                    ui.add_space(4.0);
                    theme::switch_row(
                        ui,
                        &mut self.settings.default_force,
                        "Overwrite existing files by default",
                        "Skip the confirmation prompt when files already exist",
                    );
                    ui.add_space(4.0);
                    theme::switch_row(
                        ui,
                        &mut self.settings.default_ignore_space,
                        "Ignore space checks by default",
                        "Start extraction even if the space check fails",
                    );
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Default threads").size(13.0).color(theme::TEXT));
                        ui.add_space(8.0);
                        let jobs = if self.settings.default_jobs == 0 {
                            default_jobs()
                        } else {
                            self.settings.default_jobs
                        };
                        let mut job_count = jobs;
                        ui.add(egui::DragValue::new(&mut job_count).range(1..=16).speed(1.0).suffix(" threads"));
                        if job_count != self.settings.default_jobs {
                            self.settings.default_jobs = if job_count == default_jobs() { 0 } else { job_count };
                            self.mark_settings_dirty();
                        }
                    });
                });
                ui.add_space(12.0);

                // Creation defaults
                theme::card().show(ui, |ui| {
                    inner_card(ui);
                    theme::section(ui, "Creation Defaults");
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Compression method").size(13.0).color(theme::TEXT));
                        ui.add_space(8.0);
                        egui::ComboBox::from_label("")
                            .selected_text(self.settings.default_compression.label())
                            .show_ui(ui, |ui| {
                                for method in CompressionMethodSetting::all() {
                                    ui.selectable_value(
                                        &mut self.settings.default_compression,
                                        *method,
                                        method.label(),
                                    );
                                }
                            });
                    });
                    ui.add_space(4.0);
                    theme::switch_row(
                        ui,
                        &mut self.settings.default_aes,
                        "Use AES-256 encryption by default",
                        "Stronger encryption than legacy ZipCrypto",
                    );
                    ui.add_space(4.0);
                    theme::switch_row(
                        ui,
                        &mut self.settings.default_protect,
                        "Password-protect new archives by default",
                        "Prompt for a password when creating new archives",
                    );
                });
                ui.add_space(12.0);

                // About/Version info
                theme::flat_card().show(ui, |ui| {
                    theme::section(ui, "About");
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Version").size(12.0).color(theme::MUTED));
                        ui.add_space(8.0);
                        ui.label(RichText::new(format!("v{}", env!("CARGO_PKG_VERSION"))).size(12.0).strong());
                    });
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Built with").size(12.0).color(theme::MUTED));
                        ui.add_space(8.0);
                        ui.hyperlink_to(
                            RichText::new("Rust").size(12.0).color(theme::ACCENT_TEXT),
                            "https://www.rust-lang.org/",
                        );
                        ui.label(RichText::new("Â·").size(12.0).color(theme::FAINT));
                        ui.hyperlink_to(
                            RichText::new("egui").size(12.0).color(theme::ACCENT_TEXT),
                            "https://github.com/emilk/egui",
                        );
                        ui.label(RichText::new("Â·").size(12.0).color(theme::FAINT));
                        ui.hyperlink_to(
                            RichText::new("zip-rs").size(12.0).color(theme::ACCENT_TEXT),
                            "https://github.com/zip-rs/zip2",
                        );
                    });
                });
                ui.add_space(12.0);

                // Data management
                theme::card().show(ui, |ui| {
                    inner_card(ui);
                    theme::section(ui, "Data");
                    ui.add_space(8.0);
                    if ui.button(RichText::new("Open settings folder").size(13.0)).clicked() {
                        if let Some(dir) = crate::settings::settings_dir() {
                            let _ = std::process::Command::new("explorer").arg(dir).spawn();
                        }
                    }
                    ui.add_space(4.0);
                    if ui.button(RichText::new("Reset all settings to defaults").size(13.0).color(theme::RED)).clicked() {
                        self.settings = crate::settings::Settings::default();
                        self.mark_settings_dirty();
                    }
                });
            });
    }
}

fn method_hint(method: CompressionMethodSetting) -> &'static str {
    method.hint()
}

/// Soft fade at the bottom of a scrolling page so a half-cut row reads as
/// "there is more below" instead of as clipping.
fn scroll_fade(ui: &Ui, viewport: egui::Rect) {
    let fade_h = 30.0;
    let rect = egui::Rect::from_min_max(
        egui::Pos2::new(viewport.left(), viewport.bottom() - fade_h),
        egui::Pos2::new(viewport.right(), viewport.bottom()),
    );
    let steps = 15;
    let bg = theme::BG;
    for i in 0..steps {
        let t0 = i as f32 / steps as f32;
        let t1 = (i + 1) as f32 / steps as f32;
        let alpha = (t1 * t1 * 252.0) as u8;
        let strip = egui::Rect::from_min_max(
            egui::Pos2::new(rect.left(), rect.top() + rect.height() * t0),
            egui::Pos2::new(rect.right(), rect.top() + rect.height() * t1),
        );
        ui.painter().rect_filled(
            strip,
            0.0,
            Color32::from_rgba_unmultiplied(bg.r(), bg.g(), bg.b(), alpha),
        );
    }
}

fn row_line(ui: &mut Ui, row: &Row) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 26.0), Sense::hover());
    let painter = ui.painter().clone();
    if ui.rect_contains_pointer(rect) {
        painter.rect_filled(
            rect.expand2(Vec2::new(6.0, 0.0)),
            CornerRadius::same(7),
            theme::CARD_HOVER,
        );
    }
    let text_y = rect.center().y;
    let name_left = rect.left() + 4.0;
    let icon_w = if row.encrypted { 16.0 } else { 6.0 };
    if row.encrypted {
        theme::icon(
            &painter,
            egui::Rect::from_center_size(
                egui::Pos2::new(rect.left() + 6.0, text_y),
                Vec2::splat(12.0),
            ),
            Icon::Lock,
            theme::AMBER,
        );
    }
    let size_right = rect.right() - 14.0;
    let method_right = size_right - 54.0;
    painter.text(
        egui::Pos2::new(size_right, text_y),
        Align2::RIGHT_CENTER,
        human(row.size),
        FontId::proportional(11.5),
        theme::MUTED,
    );
    painter.text(
        egui::Pos2::new(method_right, text_y),
        Align2::RIGHT_CENTER,
        row.method,
        FontId::proportional(10.0),
        theme::FAINT,
    );
    let method_w = painter
        .layout_no_wrap(
            row.method.to_string(),
            FontId::proportional(10.0),
            theme::FAINT,
        )
        .size()
        .x;
    let room = (method_right - method_w - name_left - icon_w - 24.0).max(40.0);
    let mut name = row.name.clone();
    let galley = painter.layout_no_wrap(name.clone(), FontId::proportional(12.0), theme::TEXT);
    if galley.size().x > room {
        let keep = ((room / galley.size().x) * name.chars().count() as f32) as usize;
        name = theme::end_truncate(&name, keep.max(8));
    }
    painter.text(
        egui::Pos2::new(name_left + icon_w, text_y),
        Align2::LEFT_CENTER,
        name,
        FontId::proportional(12.0),
        theme::TEXT,
    );
}

/// Pin a card's contents to the width the card was given. Inside a scroll
/// area egui offers an unbounded width, so the frame would otherwise find no
/// RESPONSIVE space to expand into.
fn inner_card(ui: &mut Ui) {
    let width = ui.available_width();
    if width.is_finite() && width > 0.0 {
        ui.set_width(width);
    }
}

fn error_card(ui: &mut Ui, message: &str) {
    Frame::NONE
        .fill(theme::RED_DIM)
        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(96, 40, 48)))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.label(
                RichText::new("Something went wrong")
                    .size(12.5)
                    .strong()
                    .color(theme::RED),
            );
            ui.add(Label::new(RichText::new(message).size(11.5).color(theme::MUTED)).wrap());
        });
}

fn save_png(path: &Path, image: &egui::ColorImage) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut buffer = Vec::with_capacity(image.pixels.len() * 4);
    for pixel in &image.pixels {
        buffer.extend_from_slice(&[pixel.r(), pixel.g(), pixel.b(), pixel.a()]);
    }
    if let Err(err) = image::save_buffer(
        path,
        &buffer,
        image.width() as u32,
        image.height() as u32,
        image::ExtendedColorType::Rgba8,
    ) {
        eprintln!("could not save screenshot: {err}");
    }
}

fn open_in_explorer(path: &Path) {
    if path.as_os_str().is_empty() {
        return;
    }
    let target = if path.is_dir() {
        path.to_path_buf()
    } else {
        path.parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| path.to_path_buf())
    };
    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("explorer").arg(target).spawn();
    }
    #[cfg(target_os = "linux")]
    {
        let _ = std::process::Command::new("xdg-open").arg(target).spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(target).spawn();
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        App::update(self, ctx, frame);
    }
}


