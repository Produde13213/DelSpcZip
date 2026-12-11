//! Free space and volume identity, per platform.

use std::path::Path;

/// Free bytes available to the current user on the volume holding `path`.
pub fn free_space(path: &Path) -> Option<u64> {
    imp::free_space(path)
}

/// Bytes actually allocated to `path` on disk; smaller than the file length for
/// sparse files whose data has been released.
pub fn allocated(path: &Path) -> Option<u64> {
    imp::allocated(path)
}

/// Name of the filesystem, e.g. `NTFS`, `exFAT`, `ext4`, `APFS`.
pub fn filesystem_name(path: &Path) -> Option<String> {
    imp::filesystem_name(path)
}

/// Whether two paths live on the same volume.
pub fn same_volume(a: &Path, b: &Path) -> bool {
    imp::same_volume(a, b)
}

/// `true` when the volume is known to support sparse files / hole punching.
pub fn supports_sparse(path: &Path) -> Option<bool> {
    let fs = filesystem_name(path)?;
    let fs = fs.to_ascii_lowercase();
    let ok = matches!(
        fs.as_str(),
        "ntfs"
            | "refs"
            | "ext2"
            | "ext3"
            | "ext4"
            | "xfs"
            | "btrfs"
            | "zfs"
            | "apfs"
            | "f2fs"
            | "tmpfs"
    );
    Some(ok)
}

#[cfg(windows)]
mod imp {
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Component, Path, PathBuf};

    use windows_sys::Win32::Foundation::GetLastError;
    use windows_sys::Win32::Storage::FileSystem::{
        GetCompressedFileSizeW, GetDiskFreeSpaceExW, GetVolumeInformationW,
    };

    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    pub(super) fn volume_root(path: &Path) -> PathBuf {
        let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        match absolute.components().next() {
            Some(Component::Prefix(prefix)) => {
                let mut root = PathBuf::from(prefix.as_os_str());
                root.push("\\");
                root
            }
            _ => PathBuf::from("\\"),
        }
    }

    pub fn free_space(path: &Path) -> Option<u64> {
        let root = wide(&volume_root(path));
        let mut free_to_caller: u64 = 0;
        let mut total: u64 = 0;
        let mut free_total: u64 = 0;
        let ok = unsafe {
            GetDiskFreeSpaceExW(
                root.as_ptr(),
                &mut free_to_caller,
                &mut total,
                &mut free_total,
            )
        };
        (ok != 0).then_some(free_to_caller)
    }

    pub fn allocated(path: &Path) -> Option<u64> {
        let name = wide(path);
        let mut high: u32 = 0;
        let low = unsafe { GetCompressedFileSizeW(name.as_ptr(), &mut high) };
        if low == u32::MAX && unsafe { GetLastError() } != 0 {
            return None;
        }
        Some(((high as u64) << 32) | u64::from(low))
    }

    pub fn filesystem_name(path: &Path) -> Option<String> {
        let root = wide(&volume_root(path));
        let mut buffer = [0u16; 64];
        let ok = unsafe {
            GetVolumeInformationW(
                root.as_ptr(),
                std::ptr::null_mut(),
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                buffer.as_mut_ptr(),
                buffer.len() as u32,
            )
        };
        if ok == 0 {
            return None;
        }
        let end = buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len());
        Some(String::from_utf16_lossy(&buffer[..end]))
    }

    pub fn same_volume(a: &Path, b: &Path) -> bool {
        volume_root(a) == volume_root(b)
    }
}

#[cfg(unix)]
mod imp {
    use std::os::unix::fs::MetadataExt;
    use std::path::Path;

    pub fn free_space(path: &Path) -> Option<u64> {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;

        let c = CString::new(path.as_os_str().as_bytes()).ok()?;
        let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
        let rc = unsafe { libc::statvfs(c.as_ptr(), &mut stat) };
        if rc != 0 {
            return None;
        }
        Some(stat.f_bavail as u64 * stat.f_frsize as u64)
    }

    pub fn allocated(path: &Path) -> Option<u64> {
        let meta = std::fs::metadata(path).ok()?;
        Some(meta.blocks() * 512)
    }

    pub fn filesystem_name(path: &Path) -> Option<String> {
        use std::os::unix::ffi::OsStrExt;

        let c = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
        let mut stat: libc::statfs = unsafe { std::mem::zeroed() };
        let rc = unsafe { libc::statfs(c.as_ptr(), &mut stat) };
        if rc != 0 {
            return None;
        }
        // The magic number is the portable answer; names are not exposed here.
        let magic = stat.f_type as i64;
        let name = match magic {
            0x0000_EF53 => "ext4",
            0x5846_5342 => "xfs",
            0x9123_683E => "btrfs",
            0x2FC1_2FC1 => "zfs",
            0x0102_1997 => "apfs",
            0x1A95_2877 => "f2fs",
            0x0102_1994 => "hfs",
            0x0000_0100 => "tmpfs",
            0x2011_BAB0 => "exfat",
            0x0000_4D44 => "vfat",
            0x0000_6969 => "nfs",
            _ => "unknown",
        };
        Some(name.to_string())
    }

    pub fn same_volume(a: &Path, b: &Path) -> bool {
        match (std::fs::metadata(a), std::fs::metadata(b)) {
            (Ok(ma), Ok(mb)) => ma.dev() == mb.dev(),
            _ => false,
        }
    }
}
