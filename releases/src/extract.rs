//! The extraction engine: write, verify, then release.

use std::fs::{self, File};
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use indicatif::ProgressBar;
use zip::ZipArchive;

use crate::archive::{self, ArchiveScan, EntryInfo};
use crate::disk;
use crate::journal::{journal_path, Journal};
use crate::reclaim::{self, Reclaimer};
use crate::timeutil;
use crate::ui;

/// How an archive should be unpacked.
#[derive(Clone)]
pub struct ExtractOptions {
    pub output: PathBuf,
    pub password: Option<Vec<u8>>,
    pub force: bool,
    pub jobs: usize,
    pub reclaim: bool,
    pub reset_journal: bool,
    pub ignore_space: bool,
    pub quiet: bool,
    /// Cooperative cancellation, polled between entries and every megabyte.
    pub cancel: Option<Arc<AtomicBool>>,
    /// Progress sink used by the GUI; the CLI leaves this empty and uses a bar.
    pub listener: Option<ExtractListener>,
}

/// One step of an extraction, reported to a [`ExtractListener`].
#[derive(Debug, Clone)]
pub enum ExtractEvent {
    /// Work already on disk from an earlier run, restored from the journal.
    Resumed {
        bytes: u64,
        files: usize,
    },
    EntryStarted {
        name: String,
    },
    EntryDone {
        name: String,
        bytes: u64,
        released: u64,
    },
    Skipped {
        name: String,
        bytes: u64,
        released: u64,
    },
}

pub type ExtractListener = Arc<dyn Fn(ExtractEvent) + Send + Sync>;

/// What the extraction actually did.
#[derive(Debug, Default)]
pub struct ExtractReport {
    pub files: usize,
    pub skipped: usize,
    pub dirs: usize,
    pub bytes: u64,
    pub reclaimed: u64,
    pub elapsed: Duration,
}

/// Extract `archive` into `opts.output`, releasing consumed archive bytes as it goes.
pub fn run(archive: &Path, opts: ExtractOptions) -> Result<ExtractReport> {
    let started = Instant::now();
    let scan = archive::scan(archive)?;
    if scan.has_encrypted() && opts.password.is_none() {
        bail!("{} is encrypted; pass --password", archive.display());
    }

    // If most of the archive is already released, a checksum failure below is almost
    // certainly not damage: the payload is gone by design. Remember that for the hint.
    let allocated = disk::allocated(archive);
    let released_before = allocated
        .map(|allocated| scan.len > 0 && allocated < scan.len / 2)
        .unwrap_or(false);

    // Starting over needs the released bytes back, which is only possible while the
    // archive is still intact. Resuming is the only option once anything was freed.
    if opts.reset_journal
        && allocated
            .map(|allocated| scan.len > 0 && allocated.saturating_add(1 << 20) < scan.len)
            .unwrap_or(false)
    {
        bail!(
            "cannot start over: part of this archive was already released by an earlier run.\n\
             Re-run without --reset to resume instead."
        );
    }

    fs::create_dir_all(&opts.output)
        .with_context(|| format!("cannot create {}", opts.output.display()))?;

    let support = reclaim::support(archive);
    let reclaiming = opts.reclaim && support.is_supported();
    if opts.reclaim && !support.is_supported() && !opts.quiet {
        eprintln!(
            "warning: space release is {}; extracting normally (the archive stays on disk)",
            support.describe()
        );
    }

    let total = scan.total_uncompressed();

    // Peak space estimate. With reclaim on the same volume, the archive shrinks while the
    // output grows, so only the difference has to fit at any point in time.
    let free = disk::free_space(&opts.output).unwrap_or(u64::MAX);
    let same_volume = disk::same_volume(archive, &opts.output);
    let needed = if reclaiming && same_volume {
        scan.peak_extra()
    } else {
        total
    };
    if needed > free && !opts.ignore_space {
        bail!(
            "not enough free space: {} needs about {}, only {} is available.\n\
             Hint: space release is on by default on NTFS/ReFS/ext4/xfs/APFS; extracting to\n\
             another drive cannot release the archive early.",
            opts.output.display(),
            ui::human_bytes(needed),
            ui::human_bytes(free)
        );
    }

    let progress = if opts.quiet {
        None
    } else {
        Some(ui::bar(total, "extracting"))
    };

    let journal = open_journal(archive, &scan, opts.reset_journal)?;
    let journal = Arc::new(Mutex::new(journal));

    let reclaimer = if reclaiming {
        match Reclaimer::attach(archive) {
            Ok(reclaimer) => Some(Arc::new(reclaimer)),
            Err(err) => {
                if !opts.quiet {
                    eprintln!("warning: {err:#}; extracting without releasing space");
                }
                None
            }
        }
    } else {
        None
    };

    if let Some(listener) = opts.listener.as_ref() {
        let mut bytes = 0u64;
        let mut files = 0usize;
        let journal = lock(&journal);
        for entry in scan.entries.iter().filter(|entry| !entry.is_dir) {
            if journal.is_done(entry.index) {
                bytes += entry.size;
                files += 1;
            }
        }
        if files > 0 {
            listener(ExtractEvent::Resumed { bytes, files });
        }
    }

    // Directories first, so parallel writers never race on `create_dir_all`.
    let mut dirs = 0usize;
    for entry in &scan.entries {
        if entry.is_dir {
            if let Some(rel) = entry.rel_path.as_ref() {
                fs::create_dir_all(opts.output.join(rel))
                    .with_context(|| format!("cannot create directory {}", entry.name))?;
                dirs += 1;
            }
        }
    }

    for entry in scan
        .entries
        .iter()
        .filter(|entry| !entry.is_dir && entry.rel_path.is_none())
    {
        if !opts.quiet {
            eprintln!("skipping unsafe entry path: {}", entry.name);
        }
    }

    let order = scan.physical_order();
    let mut done: Vec<AtomicBool> = (0..order.len()).map(|_| AtomicBool::new(false)).collect();
    {
        let journal = lock(&journal);
        for (slot, index) in order.iter().enumerate() {
            if journal.is_done(scan.entries[*index].index) {
                done[slot] = AtomicBool::new(true);
            }
        }
    }

    let ctx = Arc::new(Job {
        archive: archive.to_path_buf(),
        output: opts.output.clone(),
        password: opts.password.clone(),
        force: opts.force,
        entries: scan.entries.clone(),
        order: order.clone(),
        next: AtomicUsize::new(0),
        done,
        abort: AtomicBool::new(false),
        error: Mutex::new(None),
        journal,
        progress: progress.clone(),
        bytes: AtomicU64::new(0),
        files: AtomicUsize::new(0),
        skipped: AtomicUsize::new(0),
        reclaimer,
        release_warned: AtomicBool::new(false),
        quiet: opts.quiet,
        cancel: opts.cancel,
        listener: opts.listener,
    });

    let threads = opts.jobs.clamp(1, 16).min(order.len().max(1));
    let mut handles = Vec::with_capacity(threads);
    for _ in 0..threads {
        let ctx = Arc::clone(&ctx);
        handles.push(thread::spawn(move || worker(ctx)));
    }
    for handle in handles {
        let _ = handle.join();
    }

    if let Some(err) = lock(&ctx.error).take() {
        if let Some(progress) = progress.as_ref() {
            progress.abandon_with_message("extraction failed");
        }
        let mut message = format!("extraction stopped; re-run to resume from the journal: {err:#}");
        if released_before && message.to_ascii_lowercase().contains("checksum") {
            message.push_str(
                "\nHint: this archive is mostly released already; download it again to unpack it.",
            );
        }
        return Err(anyhow::anyhow!(message));
    }

    let journal = std::mem::replace(&mut *lock(&ctx.journal), Journal::memory_only());
    let all_done = (0..order.len()).all(|slot| ctx.done[slot].load(Ordering::Acquire));
    if all_done {
        journal.finish()?;
    }

    if let Some(progress) = progress {
        progress.finish_and_clear();
    }

    Ok(ExtractReport {
        files: ctx.files.load(Ordering::Relaxed),
        skipped: ctx.skipped.load(Ordering::Relaxed),
        dirs,
        bytes: ctx.bytes.load(Ordering::Relaxed),
        reclaimed: ctx.reclaimer.as_ref().map(|r| r.released()).unwrap_or(0),
        elapsed: started.elapsed(),
    })
}

fn open_journal(archive: &Path, scan: &ArchiveScan, reset: bool) -> Result<Journal> {
    let path = journal_path(archive);
    match Journal::open(archive, scan.len, reset) {
        Ok(journal) => Ok(journal),
        Err(err) if !path.exists() => {
            eprintln!("warning: {err:#}; this run cannot be resumed");
            Ok(Journal::memory_only())
        }
        Err(err) => Err(err),
    }
}

struct Job {
    archive: PathBuf,
    output: PathBuf,
    password: Option<Vec<u8>>,
    force: bool,
    entries: Vec<EntryInfo>,
    order: Vec<usize>,
    next: AtomicUsize,
    done: Vec<AtomicBool>,
    abort: AtomicBool,
    error: Mutex<Option<anyhow::Error>>,
    journal: Arc<Mutex<Journal>>,
    progress: Option<ProgressBar>,
    bytes: AtomicU64,
    files: AtomicUsize,
    skipped: AtomicUsize,
    reclaimer: Option<Arc<Reclaimer>>,
    release_warned: AtomicBool,
    quiet: bool,
    cancel: Option<Arc<AtomicBool>>,
    listener: Option<ExtractListener>,
}

fn cancelled(ctx: &Job) -> bool {
    ctx.cancel
        .as_ref()
        .map(|flag| flag.load(Ordering::Relaxed))
        .unwrap_or(false)
}

fn notify(ctx: &Job, event: ExtractEvent) {
    if let Some(listener) = ctx.listener.as_ref() {
        listener(event);
    }
}

fn released_total(ctx: &Job) -> u64 {
    ctx.reclaimer.as_ref().map(|r| r.released()).unwrap_or(0)
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn worker(ctx: Arc<Job>) {
    let file = match File::open(&ctx.archive) {
        Ok(file) => file,
        Err(err) => return fail(&ctx, err.into()),
    };
    let mut zip = match ZipArchive::new(file) {
        Ok(zip) => zip,
        Err(err) => return fail(&ctx, err.into()),
    };

    loop {
        if ctx.abort.load(Ordering::Relaxed) {
            break;
        }
        if cancelled(&ctx) {
            fail(&ctx, anyhow::anyhow!("cancelled by user"));
            break;
        }
        let slot = ctx.next.fetch_add(1, Ordering::Relaxed);
        if slot >= ctx.order.len() {
            break;
        }
        if ctx.done[slot].load(Ordering::Acquire) {
            continue;
        }
        let entry = ctx.entries[ctx.order[slot]].clone();
        match extract_one(&mut zip, &ctx, &entry) {
            Ok(()) => ctx.done[slot].store(true, Ordering::Release),
            Err(err) => {
                fail(&ctx, err);
                break;
            }
        }
    }
}

fn fail(ctx: &Job, err: anyhow::Error) {
    ctx.abort.store(true, Ordering::SeqCst);
    let mut slot = lock(&ctx.error);
    if slot.is_none() {
        *slot = Some(err);
    }
}

fn extract_one(zip: &mut ZipArchive<File>, ctx: &Job, entry: &EntryInfo) -> Result<()> {
    if cancelled(ctx) {
        bail!("cancelled by user");
    }
    let Some(rel) = entry.rel_path.as_ref() else {
        ctx.skipped.fetch_add(1, Ordering::Relaxed);
        bump_progress(ctx, entry.size);
        let before = released_total(ctx);
        lock(&ctx.journal).mark_done(entry.index)?;
        release(ctx, entry);
        notify(
            ctx,
            ExtractEvent::Skipped {
                name: entry.name.clone(),
                bytes: entry.size,
                released: released_total(ctx).saturating_sub(before),
            },
        );
        return Ok(());
    };

    let target = ctx.output.join(rel);

    if entry.is_symlink {
        notify(
            ctx,
            ExtractEvent::EntryStarted {
                name: entry.name.clone(),
            },
        );
        let before = released_total(ctx);
        let result = extract_symlink(zip, ctx, entry, &target);
        if result.is_ok() {
            notify(
                ctx,
                ExtractEvent::EntryDone {
                    name: entry.name.clone(),
                    bytes: 0,
                    released: released_total(ctx).saturating_sub(before),
                },
            );
        }
        return result;
    }

    if target.exists() && !ctx.force {
        ctx.skipped.fetch_add(1, Ordering::Relaxed);
        bump_progress(ctx, entry.size);
        let before = released_total(ctx);
        lock(&ctx.journal).mark_done(entry.index)?;
        release(ctx, entry);
        notify(
            ctx,
            ExtractEvent::Skipped {
                name: entry.name.clone(),
                bytes: entry.size,
                released: released_total(ctx).saturating_sub(before),
            },
        );
        return Ok(());
    }

    notify(
        ctx,
        ExtractEvent::EntryStarted {
            name: entry.name.clone(),
        },
    );
    let mut reader = open_entry(zip, ctx, entry)?;

    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("cannot create {}", parent.display()))?;
    }

    let temp = temp_path(&target);
    let file = File::create(&temp).with_context(|| format!("cannot create {}", temp.display()))?;
    let mut writer = BufWriter::with_capacity(1 << 20, file);
    let mut hasher = crc32fast::Hasher::new();
    let mut buffer = vec![0u8; 1 << 20];
    let mut written = 0u64;

    let result = (|| -> Result<()> {
        loop {
            if cancelled(ctx) {
                bail!("cancelled by user");
            }
            let read = reader.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
            writer.write_all(&buffer[..read])?;
            written += read as u64;
            if let Some(progress) = ctx.progress.as_ref() {
                progress.inc(read as u64);
            }
        }
        writer.flush()?;
        let file = writer.into_inner().map_err(|err| err.into_error())?;
        file.sync_all()?;
        Ok(())
    })();

    if let Err(err) = result {
        let _ = fs::remove_file(&temp);
        return Err(err).with_context(|| format!("cannot extract {}", entry.name));
    }

    let computed = hasher.finalize();
    if entry.crc32 != 0 && computed != entry.crc32 {
        let _ = fs::remove_file(&temp);
        bail!(
            "CRC mismatch for {} (expected {:08x}, got {:08x}); the archive is damaged",
            entry.name,
            entry.crc32,
            computed
        );
    }

    if ctx.force && target.exists() {
        let _ = fs::remove_file(&target);
    }
    fs::rename(&temp, &target)
        .with_context(|| format!("cannot move {} into place", target.display()))?;

    if let Some(modified) = entry.modified.and_then(timeutil::dos_to_unix) {
        let stamp = std::time::UNIX_EPOCH + Duration::from_secs(modified.max(0) as u64);
        let times = std::fs::FileTimes::new().set_modified(stamp);
        let _ = std::fs::OpenOptions::new()
            .write(true)
            .open(&target)
            .and_then(|file| file.set_times(times));
    }

    lock(&ctx.journal).mark_done(entry.index)?;
    ctx.files.fetch_add(1, Ordering::Relaxed);
    ctx.bytes.fetch_add(written, Ordering::Relaxed);
    let before = released_total(ctx);
    release(ctx, entry);
    notify(
        ctx,
        ExtractEvent::EntryDone {
            name: entry.name.clone(),
            bytes: written,
            released: released_total(ctx).saturating_sub(before),
        },
    );
    Ok(())
}

/// Hand this entry's payload back to the filesystem.
///
/// Called only after the journal records the entry as verified, so a crash here can
/// only waste space, never data.
fn release(ctx: &Job, entry: &EntryInfo) {
    let Some(reclaimer) = ctx.reclaimer.as_ref() else {
        return;
    };
    if let Err(err) = reclaimer.punch(entry.data_start, entry.compressed_size) {
        if !ctx.release_warned.swap(true, Ordering::Relaxed) && !ctx.quiet {
            eprintln!("warning: cannot release archive space: {err:#}");
        }
    }
}

fn extract_symlink(
    zip: &mut ZipArchive<File>,
    ctx: &Job,
    entry: &EntryInfo,
    target: &Path,
) -> Result<()> {
    #[cfg(unix)]
    {
        let mut reader = open_entry(zip, ctx, entry)?;
        let mut link = String::new();
        reader.read_to_string(&mut link)?;
        let escapes = link.starts_with('/') || link.split(['/', '\\']).any(|part| part == "..");
        if escapes {
            if !ctx.quiet {
                eprintln!(
                    "skipping symlink with absolute or parent path: {}",
                    entry.name
                );
            }
            ctx.skipped.fetch_add(1, Ordering::Relaxed);
            bump_progress(ctx, entry.size);
            lock(&ctx.journal).mark_done(entry.index)?;
            release(ctx, entry);
            return Ok(());
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        let _ = fs::remove_file(target);
        std::os::unix::fs::symlink(&link, target)
            .with_context(|| format!("cannot create symlink {}", target.display()))?;
        lock(&ctx.journal).mark_done(entry.index)?;
        ctx.files.fetch_add(1, Ordering::Relaxed);
        bump_progress(ctx, entry.size);
        release(ctx, entry);
        Ok(())
    }

    #[cfg(not(unix))]
    {
        let _ = (zip, target);
        if !ctx.quiet {
            eprintln!(
                "skipping symlink (not supported on this platform): {}",
                entry.name
            );
        }
        ctx.skipped.fetch_add(1, Ordering::Relaxed);
        bump_progress(ctx, entry.size);
        lock(&ctx.journal).mark_done(entry.index)?;
        release(ctx, entry);
        Ok(())
    }
}

fn open_entry<'a>(
    zip: &'a mut ZipArchive<File>,
    ctx: &Job,
    entry: &EntryInfo,
) -> Result<zip::read::ZipFile<'a, File>> {
    let opened = match ctx.password.as_deref() {
        Some(password) => zip.by_index_decrypt(entry.index, password),
        None => zip.by_index(entry.index),
    };
    opened.map_err(|err| archive::entry_error(&entry.name, entry.encrypted, err))
}

fn bump_progress(ctx: &Job, bytes: u64) {
    if let Some(progress) = ctx.progress.as_ref() {
        progress.inc(bytes);
    }
}

fn temp_path(target: &Path) -> PathBuf {
    let name = target
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    target.with_file_name(format!(".{name}.dzip-part"))
}
