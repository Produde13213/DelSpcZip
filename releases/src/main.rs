//! `dzip` — command line entry point.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{bail, Context, Result};
use clap::Parser;
use zip::{CompressionMethod, ZipArchive};

use delspczip::cli::{Cli, Command, CreateArgs, ExtractArgs, ListArgs};
use delspczip::create::CreateOptions;
use delspczip::extract::ExtractOptions;
use delspczip::{archive, create, disk, extract, reclaim, ui};

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<()> {
    match cli.command {
        Command::Extract(args) => extract_cmd(args),
        Command::Create(args) => create_cmd(args),
        Command::List(args) => list_cmd(args),
        Command::Test(args) => test_cmd(args),
        Command::Info(args) => info_cmd(args),
        #[cfg(windows)]
        Command::Shell(args) => match args.command {
            delspczip::cli::ShellCmd::Install { exe } => {
                let exe = match exe {
                    Some(path) => path,
                    None => std::env::current_exe().context("cannot find the dzip executable")?,
                };
                delspczip::shell::install(&exe)
            }
            delspczip::cli::ShellCmd::Uninstall => delspczip::shell::uninstall(),
            delspczip::cli::ShellCmd::Status => delspczip::shell::status(),
        },
    }
}

fn extract_cmd(args: ExtractArgs) -> Result<()> {
    // The central directory is never encrypted, so one scan tells us up front whether a
    // password will be needed, before any file is touched.
    let scan = archive::scan(&args.archive)?;
    let mut password = args.password.clone().map(String::into_bytes);
    if password.is_none() && scan.has_encrypted() {
        password = Some(prompt_password("Archive password: ")?);
    }

    let output = resolve_output(&args);
    let support = reclaim::support(&args.archive);
    let reclaiming = !args.no_reclaim && support.is_supported();

    if !args.quiet {
        if reclaiming {
            println!(
                "Releasing archive space as we go: peak usage stays around {}.",
                ui::human_bytes(scan.len.saturating_add(scan.peak_extra()))
            );
        }
        println!(
            "{} entries, {} packed -> {} ({} free on target)",
            scan.file_count(),
            ui::human_bytes(scan.len),
            ui::human_bytes(scan.total_uncompressed()),
            ui::human_bytes(disk::free_space(&output).unwrap_or(0)),
        );
    }

    let options = ExtractOptions {
        output: output.clone(),
        password,
        force: args.force,
        jobs: args.jobs.unwrap_or_else(default_jobs),
        reclaim: !args.no_reclaim,
        reset_journal: args.reset,
        ignore_space: args.ignore_space,
        quiet: args.quiet,
        cancel: None,
        listener: None,
    };

    let report = extract::run(&args.archive, options)?;

    if !args.quiet {
        let seconds = report.elapsed.as_secs_f64().max(0.001);
        println!(
            "\nUnpacked {} files ({}) into {}",
            report.files,
            ui::human_bytes(report.bytes),
            output.display()
        );
        println!(
            "  skipped {} existing, {} directories, {} in {}",
            report.skipped,
            report.dirs,
            ui::human_duration(report.elapsed),
            ui::human_bytes((report.bytes as f64 / seconds) as u64) + "/s",
        );
        if report.reclaimed > 0 {
            let left = std::fs::metadata(&args.archive)
                .map(|m| m.len())
                .unwrap_or(0);
            println!(
                "  released {} of the archive; {} still nominally there (only the central directory is kept)",
                ui::human_bytes(report.reclaimed),
                ui::human_bytes(left)
            );
        }
    }

    Ok(())
}

fn create_cmd(args: CreateArgs) -> Result<()> {
    let (output, inputs) = if args.auto {
        if args.paths.len() != 1 {
            bail!("--auto takes exactly one input");
        }
        (create::auto_output(&args.paths[0]), args.paths.clone())
    } else {
        if args.paths.len() < 2 {
            bail!("give an output archive followed by at least one file or folder");
        }
        (args.paths[0].clone(), args.paths[1..].to_vec())
    };

    let password = if args.ask_password {
        let first = rpassword::prompt_password("New password: ").context("cannot read password")?;
        let second =
            rpassword::prompt_password("Repeat password: ").context("cannot read password")?;
        if first != second {
            bail!("passwords do not match");
        }
        if first.is_empty() {
            bail!("refusing an empty password");
        }
        Some(first.into_bytes())
    } else {
        args.password.map(String::into_bytes)
    };

    if password.is_some() && !args.aes && !args.quiet {
        eprintln!("warning: ZipCrypto is weak; add --aes for AES-256");
    }

    let options = CreateOptions {
        output: output.clone(),
        inputs,
        password,
        aes: args.aes,
        method: create::parse_method(&args.method)?,
        level: args.level,
        force: args.force,
        quiet: args.quiet,
        cancel: None,
        listener: None,
    };

    let report = create::run(options)?;

    if !args.quiet {
        let size = std::fs::metadata(&output).map(|m| m.len()).unwrap_or(0);
        println!(
            "Packed {} files ({}) into {} ({}) in {}",
            report.entries,
            ui::human_bytes(report.bytes),
            output.display(),
            ui::human_bytes(size),
            ui::human_duration(report.elapsed),
        );
    }

    Ok(())
}

fn list_cmd(args: ListArgs) -> Result<()> {
    let scan = archive::scan(&args.archive)?;

    println!("Archive: {}", args.archive.display());
    println!(
        "{:>10}  {:>10}  {:<8} {:<3} Name",
        "Size", "Packed", "Method", "Enc"
    );
    for entry in &scan.entries {
        println!(
            "{:>10}  {:>10}  {:<8} {:<3} {}",
            ui::human_bytes(entry.size),
            ui::human_bytes(entry.compressed_size),
            method_name(entry.method),
            if entry.encrypted { "yes" } else { "" },
            entry.name
        );
    }
    println!(
        "\n{} entries, {} packed -> {}",
        scan.file_count(),
        ui::human_bytes(scan.len),
        ui::human_bytes(scan.total_uncompressed())
    );

    Ok(())
}

fn test_cmd(args: ListArgs) -> Result<()> {
    let (scan, password) = scan_with_password(&args.archive, args.password.clone())?;
    let file = File::open(&args.archive)?;
    let mut zip = ZipArchive::new(file).context("cannot open archive")?;
    let mut failures = 0usize;

    for entry in &scan.entries {
        if entry.is_dir {
            continue;
        }
        let opened = match password.as_deref() {
            Some(password) => zip.by_index_decrypt(entry.index, password),
            None => zip.by_index(entry.index),
        };
        let mut reader = match opened {
            Ok(reader) => reader,
            Err(err) => {
                let err = archive::entry_error(&entry.name, entry.encrypted, err);
                println!("FAILED {err}");
                failures += 1;
                continue;
            }
        };
        match std::io::copy(&mut reader, &mut std::io::sink()) {
            Ok(_) => {}
            Err(err) => {
                println!("FAILED {}: {err}", entry.name);
                failures += 1;
            }
        }
    }

    if failures == 0 {
        println!("All {} entries verified.", scan.file_count());
        Ok(())
    } else {
        bail!(
            "{failures} of {} entries failed verification",
            scan.file_count()
        );
    }
}

fn info_cmd(args: ListArgs) -> Result<()> {
    let scan = archive::scan(&args.archive)?;
    let filesystem = disk::filesystem_name(&args.archive).unwrap_or_else(|| "unknown".into());
    let support = reclaim::support(&args.archive);
    let total = scan.total_uncompressed();
    let dirs = scan.entries.iter().filter(|e| e.is_dir).count();

    let encryption = if !scan.has_encrypted() {
        "none"
    } else if scan.entries.iter().any(|e| e.aes) {
        "AES"
    } else {
        "ZipCrypto"
    };

    println!("Archive      {}", args.archive.display());
    println!(
        "Entries      {} files, {dirs} directories",
        scan.file_count()
    );
    println!("Archive size {}", ui::human_bytes(scan.len));
    if let Some(allocated) = disk::allocated(&args.archive) {
        if allocated < scan.len {
            println!(
                "On disk      {} (released payload)",
                ui::human_bytes(allocated)
            );
        }
    }
    println!("Contents     {}", ui::human_bytes(total));
    if let Some(largest) = scan.entries.iter().max_by_key(|entry| entry.size) {
        println!(
            "Largest file {} ({})",
            ui::human_bytes(largest.size),
            largest.name
        );
    }
    println!("Encryption   {encryption}");
    println!("Filesystem   {filesystem}");
    println!("Space release {}", support.describe());
    println!(
        "Peak without dzip  {} (archive + contents)",
        ui::human_bytes(scan.len.saturating_add(total))
    );
    if support.is_supported() {
        println!(
            "Peak with dzip     {} (needs {} free)",
            ui::human_bytes(scan.len.saturating_add(scan.peak_extra())),
            ui::human_bytes(scan.peak_extra())
        );
    }

    Ok(())
}

fn scan_with_password(
    path: &Path,
    password: Option<String>,
) -> Result<(archive::ArchiveScan, Option<Vec<u8>>)> {
    let scan = archive::scan(path)?;
    let mut password = password.map(String::into_bytes);
    if password.is_none() && scan.has_encrypted() {
        password = Some(prompt_password("Archive password: ")?);
    }
    Ok((scan, password))
}

fn prompt_password(prompt: &str) -> Result<Vec<u8>> {
    let password = rpassword::prompt_password(prompt).context("cannot read password")?;
    if password.is_empty() {
        bail!("refusing an empty password");
    }
    Ok(password.into_bytes())
}

fn method_name(method: CompressionMethod) -> String {
    match method {
        CompressionMethod::Stored => "store".into(),
        CompressionMethod::Deflated => "deflate".into(),
        CompressionMethod::Bzip2 => "bzip2".into(),
        CompressionMethod::Zstd => "zstd".into(),
        CompressionMethod::Xz => "xz".into(),
        CompressionMethod::Ppmd => "ppmd".into(),
        CompressionMethod::Aes => "aes".into(),
        other => format!("{other:?}").to_lowercase(),
    }
}

fn resolve_output(args: &ExtractArgs) -> PathBuf {
    if let Some(dir) = args.out.as_ref() {
        return dir.clone();
    }
    let parent = args
        .archive
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    if args.here {
        return parent;
    }
    let stem = args
        .archive
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| "extracted".to_string());
    let candidate = parent.join(&stem);
    if candidate == args.archive {
        parent.join(format!("{stem}-extracted"))
    } else {
        candidate
    }
}

fn default_jobs() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2)
        .clamp(1, 4)
}
