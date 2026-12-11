# Testing dzip

The automated suite covers the happy path, both encryption formats, zip-slip and the
file-exists rule:

```sh
cargo test
```

The interesting guarantees need a real filesystem and a big file, so they are checked
by hand with the scripts below. On Windows, run them from PowerShell.

## 1. Space is really released

```powershell
$t = "D:\dzip-test"; New-Item -ItemType Directory -Force $t | Out-Null

# 600 MiB of incompressible data, stored (not deflated) for a fast test
python -c "import os;f=open(r'D:\dzip-test\big.bin','wb');[f.write(os.urandom(1<<20)) for _ in range(600)];f.close()"
dzip create "$t\big.zip" -m store "$t\big.bin"

# extract and watch the archive
dzip extract "$t\big.zip" -o "$t\out"
fsutil sparse queryflag "$t\big.zip"      # -> This file is set as sparse
```

After the run the archive still has its original length but almost no clusters: the
only allocated bytes left are the central directory. `dzip info` on a fresh copy of
the same archive reports what was released.

For an archive of many files, sample the free space while it runs:

```powershell
function Free { (New-Object System.IO.DriveInfo "D").AvailableFreeSpace }
$f0 = Free
$p = Start-Process dzip -ArgumentList @("extract", "$t\many.zip", "-o", "$t\out2") -PassThru
$min = $f0
while (-not $p.HasExited) { $v = Free; if ($v -lt $min) { $min = $v }; Start-Sleep -Milliseconds 20 }
"peak extra usage: {0:N1} MiB" -f (($f0 - $min) / 1MB)
```

## 2. Crash and resume

```powershell
$p = Start-Process dzip -ArgumentList @("extract", "$t\many.zip", "-o", "$t\out3", "--jobs", "1") -PassThru
Start-Sleep -Milliseconds 700
Stop-Process -Id $p.Id -Force
Get-Content "$t\many.zip.dzip-journal"     # one { "i": n } line per finished file
dzip extract "$t\many.zip" -o "$t\out3" --jobs 1
```

The second run only unpacks what is missing and removes the journal when it is done.
Compare hashes of the source and the extracted tree afterwards.

## 3. Encrypted archives

```powershell
dzip create "$t\aes.zip" --aes -p secret "$t\many"
dzip test "$t\aes.zip" -p secret           # every entry verified
dzip extract "$t\aes.zip" -o "$t\aes-out" -p secret
dzip extract "$t\aes.zip" -o "$t\bad" -p wrong   # exits non-zero, writes nothing
```

Repeat with `-p secret` and no `--aes` for ZipCrypto.

## 4. Explorer menu

```powershell
dzip shell install
dzip shell status
reg query "HKCU\Software\Classes\SystemFileAssociations\.zip\shell\DelSpcZip.ExtractHere\command" /ve
dzip shell uninstall
```

Right-click a `.zip` after installing: the three entries appear under **Show more
options** on Windows 11 and directly in the menu on Windows 10.
