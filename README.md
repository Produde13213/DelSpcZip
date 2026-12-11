<div align="center">

# dzip

**Unpack a ZIP without needing twice the disk space.**

dzip frees every part of an archive as soon as it has been extracted, verified and
flushed, so the archive shrinks on disk while the files appear next to it.

[![CI](https://github.com/Produde13213/DelSpcZip/actions/workflows/ci.yml/badge.svg)](https://github.com/Produde13213/DelSpcZip/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-1.89%2B-orange.svg)](https://www.rust-lang.org)

</div>

---

## Support this project

If dzip saves you disk space, consider supporting development:

[![Donate](https://img.shields.io/badge/Support-DelSpcZip-blue)](https://github.com/Produde13213/DelSpcZip)

The GUI has a **Donate** button in the header and in the sidebar; it opens the
repository page where contributions are welcome.

---

## The problem

A ZIP is one big file. Explorer, 7-Zip and `unzip` keep the whole archive open while
they write the output, so unpacking a 100 GB download needs another 100 GB of free
space. On a laptop with a 100 GB download, 250 GB total and 150 GB free, that fails
even though the files themselves would fit.

dzip extracts in the order the bytes are stored, checks each file as it is written,
and then hands the consumed bytes of the archive back to the filesystem. The archive
is still valid for reading: only the payload of files that are already unpacked is
gone.

## How much space it needs

Without dzip, peak usage is `archive + contents`. With dzip it is:

```
archive size at the start
plus the largest amount of not-yet-released payload at any moment
```

In practice that means the extra free space you need is about **one entry**, not the
whole contents. For an archive of many files that is a few megabytes; for an archive
that is one single 100 GB disk image it is the whole 100 GB, because nothing can be
released until that one file has been verified.

| Archive | Unpacks to | Entries | Free space needed, ordinary tools | Free space needed, dzip |
|--------:|-----------:|--------:|---------------------------------:|------------------------:|
| 100 GB  | 100 GB     | many    | 100 GB                           | about one file          |
| 100 GB  | 100 GB     | one     | 100 GB                           | 100 GB                  |
| 20 GB   | 60 GB      | many    | 60 GB                            | about one file          |
| 100 GB  | 30 GB      | many    | 30 GB                            | 0                       |

`dzip info archive.zip` prints the exact figure for a specific archive before you
start, and `dzip extract` refuses to begin if that number does not fit.

## Install

Prebuilt binaries for Windows, Linux and macOS are on the
[releases page](https://github.com/Produde13213/DelSpcZip/releases).

With Cargo:

```sh
cargo install --git https://github.com/Produde13213/DelSpcZip --locked
```

From source:

```sh
git clone https://github.com/Produde13213/DelSpcZip
cd DelSpcZip
cargo build --release
# binary: target/release/dzip  (dzip.exe on Windows)
```

## Quick start

```sh
# unpack next to the archive, into a folder named after it
dzip extract big.zip

# unpack straight into the current folder
dzip extract big.zip --here

# choose the destination
dzip extract big.zip -o D:\games

# look before you leap
dzip info big.zip
dzip list big.zip

# create an archive (output first, then the files)
dzip create photos.zip photos
dzip create --auto photos          # photos.zip next to the folder

# verify an archive without extracting it
dzip test big.zip
```

Short aliases: `x`, `c`, `l`, `t`.

## Windows Explorer menu

```sh
dzip shell install     # add "Extract here", "Extract to folder", "Compress to .zip"
dzip shell status
dzip shell uninstall
```

The entries are written to `HKCU\Software\Classes`, so no administrator rights are
needed and uninstalling is clean. Windows 11 shows them under **Show more options**.

## Passwords

```sh
dzip create secret.zip photos -p "correct horse battery staple" --aes
dzip extract secret.zip -p "correct horse battery staple"
dzip create secret.zip photos --ask-password       # prompt, no shell history
```

AES-256 (WinZip AE-2) is the default recommendation and is what `--aes` selects.
ZipCrypto is still supported for compatibility, both for reading and writing, but it
is weak and dzip warns when you create one. When no password is given, `dzip extract`
prompts as soon as it sees an encrypted archive.

## If it crashes

Progress is journalled next to the archive as `archive.zip.dzip-journal`. Run the same
command again and dzip skips what is already on disk:

```sh
dzip extract big.zip -o out
# interrupted (power cut, Ctrl-C, out of space)
dzip extract big.zip -o out     # resumes exactly where it stopped
```

The journal is deleted when the extraction finishes. It is only a hint: if it is
missing, dzip simply starts from the beginning and skips existing files.

`--reset` throws the journal away, but it is refused once part of the archive has
already been released: those bytes are gone, so resuming is the only option.

## Commands

| Command | What it does |
|---------|--------------|
| `dzip extract <archive>` | Unpack, releasing space as it goes (`x`) |
| `dzip create <out.zip> <paths>...` | Create an archive (`c`), optional AES-256 |
| `dzip list <archive>` | Show sizes, method and encryption of every entry (`l`) |
| `dzip test <archive>` | Read every entry and verify its CRC-32 (`t`) |
| `dzip info <archive>` | Sizes, filesystem support and the exact space dzip will need |
| `dzip shell <install\|uninstall\|status>` | Windows Explorer context menu |

`dzip <command> --help` has the full flag list.

## How it works

1. **Scan.** Read the central directory and turn every entry into a byte range of the
   archive: `header_start`, `data_start`, `compressed_size`. The central directory is
   not encrypted, so this works without a password.
2. **Order.** Sort entries by their physical offset. Extracting in physical order is
   what makes early release possible: once an entry is done, every byte before the
   next entry is dead weight.
3. **Extract.** A pool of workers decompresses in parallel (`--jobs`, default up to
   four). Each file is written to a temporary name, CRC-32 checked, flushed to disk,
   and only then renamed into place.
4. **Release.** The verified entry is written to the journal, and only then is its
   compressed payload handed back to the filesystem:
   - **Windows** - the archive is marked sparse (`FSCTL_SET_SPARSE`) and the range is
     zeroed (`FSCTL_SET_ZERO_DATA`). On NTFS and ReFS the clusters go back to the
     volume while the file keeps its size and offsets.
   - **Linux** - `fallocate(FALLOC_FL_PUNCH_HOLE | FALLOC_FL_KEEP_SIZE)`.
   - **macOS** - `fcntl(F_PUNCHHOLE)`.
5. **Repeat** until only the central directory (a few kilobytes) is left.

### Safety rules

- **Verify, then free.** A payload is never released before the file has been written,
  CRC-checked and the journal recorded it. A damaged entry aborts the run and leaves
  the archive untouched from that point on.
- **Only payloads are released.** Local headers and the central directory stay intact,
  so a partially released archive can still be scanned and resumed.
- **Nothing escapes the output folder.** Entries with `..` components or absolute
  paths are skipped, and symlinks are only recreated on Unix when their target stays
  relative.
- **No half-written files.** Output goes to `.<name>.dzip-part` and is renamed only
  after the checksum matches.

## Supported filesystems

| Platform | Filesystem | Space release |
|----------|------------|---------------|
| Windows | NTFS, ReFS | yes |
| Windows | exFAT, FAT32 | no, dzip extracts normally and says so |
| Linux | ext4, xfs, btrfs, f2fs, tmpfs | yes |
| macOS | APFS | yes |

`--no-reclaim` always extracts without touching the archive.

## Limits, honestly

- **The archive is destroyed as it is consumed.** That is the point, but it means you
  cannot unpack the same zip twice. Keep a copy or use `--no-reclaim` when you care
  about the archive more than the disk space.
- **One giant entry gains nothing.** Space can only be released per entry, after the
  entry has been verified. A zip holding a single 100 GB image still needs 2x. Run
  `dzip info` first; it tells you the exact number and names the largest file.
- **Multi-volume and split archives are not supported**, and neither are RAR or 7z.
- **File names are not hidden** in encrypted archives; that is how ZIP encryption
  works. The contents are encrypted, the directory listing is not.
- **The Explorer menu is Windows-only.** Linux and macOS get the CLI.

## Performance

On a Ryzen laptop with an NVMe SSD, a 600 MiB stored archive extracts in about a
second (~610 MB/s); deflate is bound by decompression and parallelises across
entries. The release step is a metadata operation: `FSCTL_SET_ZERO_DATA` frees
clusters without copying anything.

## Comparison

| | Explorer / 7-Zip / unzip | dzip |
|---|---|---|
| Peak disk usage | archive + contents | archive + one entry |
| Interrupted run | starts over | resumes |
| Encrypted archives | yes | yes (AES-256, ZipCrypto) |
| Context menu | yes | yes (opt-in, per user) |
| Scriptable | yes | yes |

## Development

```sh
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test
```

The integration tests build real archives, round-trip them, and check that zip-slip
names are refused. Tests that interrupt a process mid-extraction are described in
`docs/TESTING.md`.

## License

MIT. See [LICENSE](LICENSE).

Built with [zip-rs](https://github.com/zip-rs/zip2), [clap](https://clap.rs) and
[indicatif](https://github.com/console-rs/indicatif).
