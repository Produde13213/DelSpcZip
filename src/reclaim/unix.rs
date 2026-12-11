//! Linux and macOS implementation.

use std::fs::File;
use std::io;
use std::os::unix::io::AsRawFd;

/// Unix filesystems do not need a per-file opt-in flag.
pub fn prepare(_file: &File) -> io::Result<()> {
    Ok(())
}

#[cfg(target_os = "linux")]
pub fn punch(file: &File, start: u64, len: u64) -> io::Result<()> {
    if len == 0 {
        return Ok(());
    }
    let flags = libc::FALLOC_FL_PUNCH_HOLE | libc::FALLOC_FL_KEEP_SIZE;
    let rc = unsafe {
        libc::fallocate(
            file.as_raw_fd(),
            flags,
            start as libc::off_t,
            len as libc::off_t,
        )
    };
    if rc < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(target_os = "macos")]
pub fn punch(file: &File, start: u64, len: u64) -> io::Result<()> {
    if len == 0 {
        return Ok(());
    }

    #[repr(C)]
    struct PunchHole {
        fp_flags: u32,
        reserved: u32,
        fp_offset: i64,
        fp_length: i64,
    }

    // F_PUNCHHOLE from <sys/fcntl.h>.
    const F_PUNCHHOLE: libc::c_int = 99;

    let mut request = PunchHole {
        fp_flags: 0,
        reserved: 0,
        fp_offset: start as i64,
        fp_length: len as i64,
    };
    let rc = unsafe { libc::fcntl(file.as_raw_fd(), F_PUNCHHOLE, &mut request) };
    if rc < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub fn punch(_file: &File, _start: u64, _len: u64) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "hole punching is not implemented for this platform",
    ))
}
