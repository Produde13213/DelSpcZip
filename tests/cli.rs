//! End-to-end tests for the `dzip` binary.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn dzip() -> Command {
    Command::new(env!("CARGO_BIN_EXE_dzip"))
}

fn scratch(tag: &str) -> PathBuf {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("dzip-test-{}-{tag}-{id}", std::process::id()));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).expect("create scratch dir");
    path
}

fn run(command: &mut Command) -> Output {
    command.output().expect("run dzip")
}

fn ok(output: &Output) {
    assert!(
        output.status.success(),
        "command failed\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn write(path: &Path, contents: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create parent");
    }
    fs::write(path, contents).expect("write file");
}

fn read(path: &Path) -> Vec<u8> {
    fs::read(path).unwrap_or_else(|err| panic!("read {}: {err}", path.display()))
}

fn sample_tree(root: &Path) {
    write(&root.join("input/hello.txt"), b"hello world\n");
    write(
        &root.join("input/nested/deeper/data.bin"),
        &vec![7u8; 64 * 1024],
    );
    write(&root.join("input/empty.txt"), b"");
}

#[test]
fn round_trip_plain() {
    let root = scratch("plain");
    sample_tree(&root);
    let archive = root.join("bundle.zip");
    let out = root.join("out");

    ok(&run(dzip()
        .arg("create")
        .arg(&archive)
        .arg(root.join("input"))
        .arg("--quiet")));

    ok(&run(dzip()
        .arg("extract")
        .arg(&archive)
        .arg("-o")
        .arg(&out)
        .arg("--quiet")));

    assert_eq!(read(&out.join("input/hello.txt")), b"hello world\n");
    assert_eq!(
        read(&out.join("input/nested/deeper/data.bin")),
        vec![7u8; 64 * 1024]
    );
    assert!(out.join("input/empty.txt").exists());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn round_trip_aes_and_zipcrypto() {
    let root = scratch("crypto");
    sample_tree(&root);

    for (tag, extra) in [("aes", Some("--aes")), ("zipcrypto", None)] {
        let archive = root.join(format!("{tag}.zip"));
        let out = root.join(format!("out-{tag}"));

        let mut create = dzip();
        create
            .arg("create")
            .arg(&archive)
            .arg(root.join("input"))
            .arg("-p")
            .arg("hunter2")
            .arg("--quiet");
        if let Some(extra) = extra {
            create.arg(extra);
        }
        ok(&run(&mut create));

        ok(&run(dzip()
            .arg("extract")
            .arg(&archive)
            .arg("-o")
            .arg(&out)
            .arg("-p")
            .arg("hunter2")
            .arg("--quiet")));
        assert_eq!(
            read(&out.join("input/hello.txt")),
            b"hello world\n",
            "{tag}"
        );

        // The payload is gone once it has been released, so a fresh archive is needed
        // for the wrong-password check.
        let archive = root.join(format!("{tag}-2.zip"));
        let mut create = dzip();
        create
            .arg("create")
            .arg(&archive)
            .arg(root.join("input"))
            .arg("-p")
            .arg("hunter2")
            .arg("--quiet");
        if let Some(extra) = extra {
            create.arg(extra);
        }
        ok(&run(&mut create));

        let output = run(dzip()
            .arg("extract")
            .arg(&archive)
            .arg("-o")
            .arg(root.join(format!("bad-{tag}")))
            .arg("-p")
            .arg("wrong")
            .arg("--quiet"));
        assert!(
            !output.status.success(),
            "wrong password must fail for {tag}"
        );
    }

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn zip_slip_is_refused() {
    let root = scratch("slip");
    let archive = root.join("evil.zip");

    let file = fs::File::create(&archive).expect("create archive");
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    use std::io::Write;
    writer
        .start_file("../escaped.txt", options)
        .expect("start file");
    writer.write_all(b"nope").expect("write");
    writer.start_file("safe.txt", options).expect("start file");
    writer.write_all(b"safe").expect("write");
    writer.finish().expect("finish archive");

    let out = root.join("out/nested");
    ok(&run(dzip()
        .arg("extract")
        .arg(&archive)
        .arg("-o")
        .arg(&out)
        .arg("--quiet")));

    assert!(out.join("safe.txt").exists());
    assert!(!root.join("out/escaped.txt").exists());
    assert!(!root.join("escaped.txt").exists());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn absolute_entry_paths_are_refused() {
    let root = scratch("absolute");
    let archive = root.join("absolute.zip");

    let file = fs::File::create(&archive).expect("create archive");
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    use std::io::Write;
    writer
        .start_file("C:/absolute.txt", options)
        .expect("start file");
    writer.write_all(b"nope").expect("write");
    writer
        .start_file("/rooted.txt", options)
        .expect("start file");
    writer.write_all(b"nope").expect("write");
    writer.start_file("safe.txt", options).expect("start file");
    writer.write_all(b"safe").expect("write");
    writer.finish().expect("finish archive");

    let out = root.join("out");
    ok(&run(dzip()
        .arg("extract")
        .arg(&archive)
        .arg("-o")
        .arg(&out)
        .arg("--quiet")));

    assert!(out.join("safe.txt").exists());
    for path in [
        out.join("absolute.txt"),
        out.join("rooted.txt"),
        root.join("absolute.txt"),
    ] {
        assert!(!path.exists(), "{} must not be written", path.display());
    }

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn existing_files_are_skipped_without_force() {
    let root = scratch("exists");
    sample_tree(&root);
    let archive = root.join("bundle.zip");
    let out = root.join("out");

    ok(&run(dzip()
        .arg("create")
        .arg(&archive)
        .arg(root.join("input"))
        .arg("--quiet")));
    ok(&run(dzip()
        .arg("extract")
        .arg(&archive)
        .arg("-o")
        .arg(&out)
        .arg("--quiet")));

    write(&out.join("input/hello.txt"), b"local change\n");
    let output = run(dzip()
        .arg("extract")
        .arg(&archive)
        .arg("-o")
        .arg(&out)
        .arg("--quiet"));
    ok(&output);
    assert_eq!(read(&out.join("input/hello.txt")), b"local change\n");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn stores_and_lists_sizes() {
    let root = scratch("list");
    sample_tree(&root);
    let archive = root.join("bundle.zip");

    ok(&run(dzip()
        .arg("create")
        .arg(&archive)
        .arg(root.join("input"))
        .arg("--quiet")));

    let output = run(dzip().arg("list").arg(&archive));
    ok(&output);
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("input/hello.txt"), "{text}");
    assert!(text.contains("input/nested/deeper/data.bin"), "{text}");

    let output = run(dzip().arg("info").arg(&archive));
    ok(&output);
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("Encryption   none"), "{text}");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn verifies_an_archive_it_can_still_read() {
    let root = scratch("test");
    sample_tree(&root);
    let archive = root.join("bundle.zip");

    ok(&run(dzip()
        .arg("create")
        .arg(&archive)
        .arg(root.join("input"))
        .arg("--quiet")));
    let output = run(dzip().arg("test").arg(&archive));
    ok(&output);
    assert!(String::from_utf8_lossy(&output.stdout).contains("verified"));

    let _ = fs::remove_dir_all(&root);
}
