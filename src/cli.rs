//! Command line surface.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};

const LONG_ABOUT: &str = "A fast ZIP archive tool built around one idea: you should not need twice the disc space to unpack a download.\n\nWhile extracting, dzip releases the bytes it has already consumed, so the archive shrinks on disk as the files appear.";

#[derive(Debug, Parser)]
#[command(
    name = "dzip",
    version,
    about = "ZIP/unZIP that frees disk space as it extracts",
    long_about = LONG_ABOUT,
    arg_required_else_help = true,
    disable_help_subcommand = true
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Extract an archive, freeing its disk space as it goes
    #[command(visible_alias = "x")]
    Extract(ExtractArgs),
    /// Create a .zip archive, optionally password protected
    #[command(visible_alias = "c")]
    Create(CreateArgs),
    /// List the contents of an archive
    #[command(visible_alias = "l")]
    List(ListArgs),
    /// Verify every entry against its CRC-32
    #[command(visible_alias = "t")]
    Test(ListArgs),
    /// Show archive statistics and how much space dzip can reclaim
    Info(ListArgs),
    /// Add or remove Windows Explorer context-menu entries
    #[cfg(windows)]
    Shell(ShellArgs),
}

#[derive(Debug, Args)]
pub struct ExtractArgs {
    /// The .zip file to unpack
    pub archive: PathBuf,

    /// Directory to extract into (default: a folder named after the archive)
    #[arg(short, long, value_name = "DIR")]
    pub out: Option<PathBuf>,

    /// Extract into the archive's own folder instead of a sub folder
    #[arg(long)]
    pub here: bool,

    /// Archive password (omit to be prompted when the archive is encrypted)
    #[arg(short, long, value_name = "PASSWORD")]
    pub password: Option<String>,

    /// Overwrite files that already exist
    #[arg(short, long)]
    pub force: bool,

    /// Number of decompression threads (default: up to 4)
    #[arg(short, long, value_name = "N")]
    pub jobs: Option<usize>,

    /// Do not release archive bytes; just extract normally
    #[arg(long)]
    pub no_reclaim: bool,

    /// Ignore an existing resume journal and start over
    #[arg(long)]
    pub reset: bool,

    /// Extract even when the space estimate says it will not fit
    #[arg(long)]
    pub ignore_space: bool,

    /// Suppress progress output
    #[arg(short, long)]
    pub quiet: bool,
}

#[derive(Debug, Args)]
pub struct CreateArgs {
    /// Output archive followed by files/folders, or just files/folders with --auto
    #[arg(required = true, value_name = "PATHS")]
    pub paths: Vec<PathBuf>,

    /// Name the archive after the single input (<name>.zip next to it)
    #[arg(long)]
    pub auto: bool,

    /// Encrypt with the given password
    #[arg(short, long, value_name = "PASSWORD")]
    pub password: Option<String>,

    /// Ask for the password interactively
    #[arg(long)]
    pub ask_password: bool,

    /// Use AES-256 instead of the (weak) ZipCrypto algorithm
    #[arg(long)]
    pub aes: bool,

    /// Compression method: store, deflate, bzip2, zstd, xz, ppmd
    #[arg(short, long, default_value = "deflate", value_name = "METHOD")]
    pub method: String,

    /// Compression level (method specific)
    #[arg(short, long, value_name = "LEVEL")]
    pub level: Option<i64>,

    /// Overwrite an existing archive
    #[arg(short, long)]
    pub force: bool,

    /// Suppress progress output
    #[arg(short, long)]
    pub quiet: bool,
}

#[derive(Debug, Args)]
pub struct ListArgs {
    /// The .zip file to inspect
    pub archive: PathBuf,

    /// Archive password
    #[arg(short, long, value_name = "PASSWORD")]
    pub password: Option<String>,
}

#[cfg(windows)]
#[derive(Debug, Args)]
pub struct ShellArgs {
    #[command(subcommand)]
    pub command: ShellCmd,
}

#[cfg(windows)]
#[derive(Debug, Subcommand)]
pub enum ShellCmd {
    /// Register "Extract here" / "Compress to .zip" in the Explorer menu
    Install {
        /// Path to the dzip executable (default: this binary)
        #[arg(long, value_name = "EXE")]
        exe: Option<PathBuf>,
    },
    /// Remove the Explorer menu entries
    Uninstall,
    /// Show whether the menu entries are installed
    Status,
}
