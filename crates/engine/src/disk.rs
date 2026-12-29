//! What macOS, Windows and Linux do differently with files.

use std::{fs, io, path::Path};

/// How many bytes this user can still write to the disk of the folder.
pub fn free_space(folder: &Path) -> io::Result<u64> {
    #[cfg(unix)]
    {
        let disk = rustix::fs::statvfs(folder)?;
        Ok(disk.f_bavail * disk.f_frsize)
    }
    #[cfg(windows)]
    {
        use std::{os::windows::ffi::OsStrExt as _, ptr::null_mut};
        let name: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
        let mut free = 0;
        // SAFETY: the name ends with a zero, and both live until the call returns.
        let is_known = unsafe {
            windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
                name.as_ptr(),
                &mut free,
                null_mut(),
                null_mut(),
            )
        };
        if is_known == 0 { Err(io::Error::last_os_error()) } else { Ok(free) }
    }
}

/// Gives the file its size, and where the system can do that at once also the place on the disk, so that nothing else
/// takes it meanwhile. Fails when there is no room. The place is free again when the file is deleted.
pub fn reserve(file: &fs::File, size: u64) -> io::Result<()> {
    #[cfg(unix)]
    if size > 0 {
        use rustix::io::Errno;
        match rustix::fs::fallocate(file, rustix::fs::FallocateFlags::empty(), 0, size) {
            Ok(()) => return Ok(()),
            Err(error) if [Errno::NOSPC, Errno::DQUOT, Errno::FBIG].contains(&error) => {
                return Err(error.into());
            }
            // This disk cannot promise it.
            Err(_) => {}
        }
    }
    allow_holes(file);
    file.set_len(size)
}

/// Without this Windows fills everything before a place with zeros when a connection writes there first, so that most of
/// a file is written twice. A disk that knows no holes only stays slower. The other systems leave holes by themselves.
#[cfg_attr(unix, expect(unused_variables))]
fn allow_holes(file: &fs::File) {
    #[cfg(windows)]
    {
        use std::{
            os::windows::io::AsRawHandle as _,
            ptr::{null, null_mut},
        };
        use windows_sys::Win32::System::{IO::DeviceIoControl, Ioctl::FSCTL_SET_SPARSE};
        let mut count = 0;
        // SAFETY: the handle lives as long as the file, and nothing but the count is written.
        unsafe {
            DeviceIoControl(
                file.as_raw_handle(),
                FSCTL_SET_SPARSE,
                null(),
                0,
                null_mut(),
                0,
                &mut count,
                null_mut(),
            );
        }
    }
}

/// Writes at a place in the file, whatever other connections write elsewhere meanwhile.
pub fn write_at(file: &fs::File, content: &[u8], place: u64) -> io::Result<()> {
    #[cfg(unix)]
    std::os::unix::fs::FileExt::write_all_at(file, content, place)?;
    #[cfg(windows)]
    {
        let mut written = 0;
        while written < content.len() {
            let place = place + written as u64;
            match std::os::windows::fs::FileExt::seek_write(file, &content[written..], place)? {
                0 => return Err(io::ErrorKind::WriteZero.into()),
                count => written += count,
            }
        }
    }
    Ok(())
}
