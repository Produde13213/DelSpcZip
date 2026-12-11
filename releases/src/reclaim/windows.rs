//! Windows implementation: sparse files plus `FSCTL_SET_ZERO_DATA`.
//!
//! The archive is first marked sparse (`FSCTL_SET_SPARSE`), then every consumed range
//! is zeroed (`FSCTL_SET_ZERO_DATA`). On NTFS and ReFS zeroing a sparse range
//! deallocates its clusters: the file keeps its length and later offsets stay valid,
//! but the volume gets the space back.

use std::fs::File;
use std::io;
use std::os::windows::io::AsRawHandle;

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::IO::DeviceIoControl;

const FSCTL_SET_SPARSE: u32 = 0x0009_00C4;
const FSCTL_SET_ZERO_DATA: u32 = 0x0009_80C8;

#[repr(C)]
struct FileZeroDataInformation {
    file_offset: i64,
    beyond_final_zero: i64,
}

pub fn prepare(file: &File) -> io::Result<()> {
    let mut returned = 0u32;
    let ok = unsafe {
        DeviceIoControl(
            file.as_raw_handle() as HANDLE,
            FSCTL_SET_SPARSE,
            std::ptr::null(),
            0,
            std::ptr::null_mut(),
            0,
            &mut returned,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

pub fn punch(file: &File, start: u64, len: u64) -> io::Result<()> {
    if len == 0 {
        return Ok(());
    }
    let info = FileZeroDataInformation {
        file_offset: start as i64,
        beyond_final_zero: (start + len) as i64,
    };
    let mut returned = 0u32;
    let ok = unsafe {
        DeviceIoControl(
            file.as_raw_handle() as HANDLE,
            FSCTL_SET_ZERO_DATA,
            &info as *const _ as *const core::ffi::c_void,
            std::mem::size_of::<FileZeroDataInformation>() as u32,
            std::ptr::null_mut(),
            0,
            &mut returned,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}
