//! Windows Explorer context-menu integration.
//!
//! Everything is written under `HKCU\Software\Classes`, so no elevation is needed and
//! `dzip shell uninstall` removes it cleanly. On Windows 11 these verbs appear in the
//! classic menu ("Show more options"), which is what Explorer extensions written
//! against the registry get without a COM shell extension.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};

const EXTRACT_HERE: &str =
    r"Software\Classes\SystemFileAssociations\.zip\shell\DelSpcZip.ExtractHere";
const EXTRACT_TO: &str = r"Software\Classes\SystemFileAssociations\.zip\shell\DelSpcZip.ExtractTo";
const COMPRESS: &str = r"Software\Classes\Directory\shell\DelSpcZip.Compress";

fn reg(args: &[&str]) -> Result<()> {
    let status = Command::new("reg")
        .args(args)
        .status()
        .context("cannot run reg.exe")?;
    if !status.success() {
        bail!("reg.exe failed with {status}");
    }
    Ok(())
}

/// Windows `canonicalize` returns `\\?\C:\...` paths, which Explorer cannot launch.
fn plain_path(path: &Path) -> String {
    let text = path.to_string_lossy().into_owned();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        text
    }
}

fn add_verb(key: &str, label: &str, command: &str, icon: &str) -> Result<()> {
    let full = format!(r"HKCU\{key}");
    reg(&["add", &full, "/ve", "/d", label, "/f"])?;
    reg(&["add", &full, "/v", "Icon", "/d", icon, "/f"])?;
    let command_key = format!(r"HKCU\{key}\command");
    reg(&["add", &command_key, "/ve", "/d", command, "/f"])?;
    Ok(())
}

fn delete_verb(key: &str) {
    let full = format!(r"HKCU\{key}");
    let _ = Command::new("reg").args(["delete", &full, "/f"]).status();
}

/// Register the Explorer menu entries for `exe`.
pub fn install(exe: &Path) -> Result<()> {
    let exe: PathBuf = exe.canonicalize().unwrap_or_else(|_| exe.to_path_buf());
    let quoted = format!("\"{}\"", plain_path(&exe));
    let icon = format!("{quoted},0");

    add_verb(
        EXTRACT_HERE,
        "Extract here (DelSpcZip)",
        &format!("{quoted} extract --here \"%1\""),
        &icon,
    )?;
    add_verb(
        EXTRACT_TO,
        "Extract to folder (DelSpcZip)",
        &format!("{quoted} extract \"%1\""),
        &icon,
    )?;
    add_verb(
        COMPRESS,
        "Compress to .zip (DelSpcZip)",
        &format!("{quoted} create --auto \"%1\""),
        &icon,
    )?;

    println!("Installed Explorer menu entries for {}.", plain_path(&exe));
    println!("On Windows 11 they live under \"Show more options\".");
    Ok(())
}

/// Remove the Explorer menu entries.
pub fn uninstall() -> Result<()> {
    delete_verb(EXTRACT_HERE);
    delete_verb(EXTRACT_TO);
    delete_verb(COMPRESS);
    println!("Removed DelSpcZip Explorer menu entries.");
    Ok(())
}

/// Report whether the menu entries are present.
pub fn status() -> Result<()> {
    let keys = [
        ("Extract here", EXTRACT_HERE),
        ("Extract to folder", EXTRACT_TO),
        ("Compress to .zip", COMPRESS),
    ];

    for (label, key) in keys {
        let full = format!(r"HKCU\{key}");
        let output = Command::new("reg")
            .args(["query", &full, "/ve"])
            .output()
            .context("cannot run reg.exe")?;
        let installed = output.status.success();
        println!(
            "{:<20} {}",
            label,
            if installed {
                "installed"
            } else {
                "not installed"
            }
        );
    }

    Ok(())
}
