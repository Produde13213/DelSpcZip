//! Archive creation, with optional ZipCrypto or AES-256 encryption.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, UNIX_EPOCH};

use anyhow::{bail, Context, Result};
use walkdir::WalkDir;
use zip::write::{FileOptions, SimpleFileOptions};
use zip::{AesMode, CompressionMethod, ZipWriter};

use crate::timeutil;
use crate::ui;

/// How an archive should be produced.
#[derive(Clone)]
pub struct CreateOptions {
    pub output: PathBuf,
    pub inputs: Vec<PathBuf>,
    pub password: Option<Vec<u8>>,
    pub aes: bool,
    pub method: CompressionMethod,
    pub level: Option<i64>,
    pub force: bool,
    pub quiet: bool,
    /// Cooperative cancellation, polled between files and every megabyte.
    pub cancel: Option<Arc<AtomicBool>>,
    /// Progress sink used by the GUI.
    pub listener: Option<CreateListener>,
}

/// One step of an archive being built, reported to a [`CreateListener`].
#[derive(Debug, Clone)]
pub enum CreateEvent {
    Planned { files: usize, bytes: u64 },
    FileStarted { name: String },
    Progress { bytes: u64 },
    FileDone { name: String, bytes: u64 },
}

pub type CreateListener = Arc<dyn Fn(CreateEvent) + Send + Sync>;

#[derive(Debug, Default)]
pub struct CreateReport {
    pub entries: usize,
    pub bytes: u64,
    pub elapsed: Duration,
    pub output: PathBuf,
}

/// Parse a compression method name from the command line.
pub fn parse_method(name: &str) -> Result<CompressionMethod> {
    let method = match name.to_ascii_lowercase().as_str() {
        "store" | "stored" | "none" => CompressionMethod::Stored,
        "deflate" => CompressionMethod::Deflated,
        "bzip2" | "bz2" => CompressionMethod::Bzip2,
        "zstd" | "zst" => CompressionMethod::Zstd,
        "xz" => CompressionMethod::Xz,
        "ppmd" => CompressionMethod::Ppmd,
        other => bail!(
            "unknown compression method `{other}`; use store, deflate, bzip2, zstd, xz or ppmd"
        ),
    };
    Ok(method)
}

/// `<name>.zip` next to the single input, used by the Explorer menu entry.
pub fn auto_output(input: &Path) -> PathBuf {
    let stem = input
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "archive".to_string());
    let parent = input
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    parent.join(format!("{stem}.zip"))
}

struct Item {
    disk: PathBuf,
    name: String,
    size: u64,
    modified: Option<i64>,
    mode: Option<u32>,
}

/// Create the archive described by `opts`.
pub fn run(opts: CreateOptions) -> Result<CreateReport> {
    let started = Instant::now();
    if opts.inputs.is_empty() {
        bail!("nothing to archive: give at least one file or folder");
    }
    if opts.output.exists() && !opts.force {
        bail!(
            "{} already exists; pass --force to overwrite",
            opts.output.display()
        );
    }
    if let Some(parent) = opts.output.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .with_context(|| format!("cannot create {}", parent.display()))?;
        }
    }

    let items = plan(&opts.inputs, &opts.output, opts.quiet)?;
    if items.is_empty() {
        bail!("nothing to archive: the inputs contained no files");
    }

    let total: u64 = items.iter().map(|item| item.size).sum();
    if let Some(listener) = opts.listener.as_ref() {
        listener(CreateEvent::Planned {
            files: items.len(),
            bytes: total,
        });
    }
    let progress = if opts.quiet {
        None
    } else {
        Some(ui::bar(total, "compressing"))
    };

    // The output file is created only after planning, so an archive placed inside a
    // folder being archived never ends up containing itself.
    let file = File::create(&opts.output)
        .with_context(|| format!("cannot create {}", opts.output.display()))?;
    let mut writer = ZipWriter::new(file);
    let mut bytes = 0u64;

    let mut cancelled = false;
    'items: for item in &items {
        if is_cancelled(&opts) {
            cancelled = true;
            break;
        }
        if let Some(progress) = progress.as_ref() {
            progress.set_message(item.name.clone());
        }
        if let Some(listener) = opts.listener.as_ref() {
            listener(CreateEvent::FileStarted {
                name: item.name.clone(),
            });
        }

        let mut options: FileOptions<'_, '_, ()> = SimpleFileOptions::default()
            .compression_method(opts.method)
            .compression_level(opts.level)
            .large_file(item.size >= zip::ZIP64_BYTES_THR);

        if let Some(modified) = item.modified.and_then(timeutil::unix_to_dos) {
            options = options.last_modified_time(modified);
        }
        if let Some(mode) = item.mode {
            options = options.unix_permissions(mode);
        }
        if let Some(password) = opts.password.as_deref() {
            options = if opts.aes {
                options.with_aes_encryption_bytes(AesMode::Aes256, password)
            } else {
                use zip::unstable::write::FileOptionsExt;
                options.with_deprecated_encryption(password)?
            };
        }

        writer
            .start_file(item.name.as_str(), options)
            .with_context(|| format!("cannot add {}", item.name))?;
        let mut source = File::open(&item.disk)
            .with_context(|| format!("cannot read {}", item.disk.display()))?;
        let mut buffer = vec![0u8; 1 << 20];
        let mut copied = 0u64;
        loop {
            if is_cancelled(&opts) {
                cancelled = true;
                break 'items;
            }
            let read = source
                .read(&mut buffer)
                .with_context(|| format!("cannot compress {}", item.disk.display()))?;
            if read == 0 {
                break;
            }
            writer
                .write_all(&buffer[..read])
                .with_context(|| format!("cannot compress {}", item.disk.display()))?;
            copied += read as u64;
            bytes += read as u64;
            if let Some(progress) = progress.as_ref() {
                progress.inc(read as u64);
            }
            if let Some(listener) = opts.listener.as_ref() {
                listener(CreateEvent::Progress { bytes: read as u64 });
            }
        }
        if let Some(listener) = opts.listener.as_ref() {
            listener(CreateEvent::FileDone {
                name: item.name.clone(),
                bytes: copied,
            });
        }
    }

    if cancelled {
        drop(writer);
        let _ = fs::remove_file(&opts.output);
        bail!("cancelled by user");
    }

    let mut file = writer.finish().context("cannot finish the archive")?;
    file.flush()?;
    file.sync_all().ok();
    drop(file);

    if let Some(progress) = progress {
        progress.finish_and_clear();
    }

    Ok(CreateReport {
        entries: items.len(),
        bytes,
        elapsed: started.elapsed(),
        output: opts.output,
    })
}

fn is_cancelled(opts: &CreateOptions) -> bool {
    opts.cancel
        .as_ref()
        .map(|flag| flag.load(Ordering::Relaxed))
        .unwrap_or(false)
}

fn plan(inputs: &[PathBuf], output: &Path, quiet: bool) -> Result<Vec<Item>> {
    let mut items = Vec::new();

    for input in inputs {
        let meta = fs::symlink_metadata(input)
            .with_context(|| format!("cannot read {}", input.display()))?;
        let base = input
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "archive".to_string());

        if meta.is_dir() {
            for entry in WalkDir::new(input).sort_by_file_name() {
                let entry = entry.with_context(|| format!("cannot walk {}", input.display()))?;
                let path = entry.path();
                if path == output {
                    continue;
                }
                let file_type = entry.file_type();
                if file_type.is_dir() {
                    continue;
                }
                if file_type.is_symlink() {
                    if !quiet {
                        eprintln!("skipping symlink {}", path.display());
                    }
                    continue;
                }

                let relative = path.strip_prefix(input).unwrap_or(path);
                let name = format!("{}/{}", base, relative.to_string_lossy().replace('\\', "/"));
                items.push(item(path, name)?);
            }
        } else if meta.is_file() {
            items.push(item(input, base)?);
        } else {
            bail!("{} is not a file or folder", input.display());
        }
    }

    items.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(items)
}

fn item(disk: &Path, name: String) -> Result<Item> {
    let meta = fs::metadata(disk).with_context(|| format!("cannot read {}", disk.display()))?;
    let modified = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|delta| delta.as_secs() as i64);

    #[cfg(unix)]
    let mode = {
        use std::os::unix::fs::PermissionsExt;
        Some(meta.permissions().mode() & 0o777)
    };
    #[cfg(not(unix))]
    let mode = None;

    Ok(Item {
        disk: disk.to_path_buf(),
        name,
        size: meta.len(),
        modified,
        mode,
    })
}
