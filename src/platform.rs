//! What macOS, Windows and Linux do differently. The rest of Downspout asks here.

use std::{
    fs::{self, OpenOptions},
    io,
    path::{Path, PathBuf},
};

pub const TRASH: &str = if cfg!(windows) { "Recycle Bin" } else { "Trash" };

/// Where the lists and settings are. `DOWNSPOUT_DATA_DIR` keeps a trial apart from the real downloads.
pub fn data_folder() -> PathBuf {
    if let Some(folder) = std::env::var_os("DOWNSPOUT_DATA_DIR").filter(|folder| !folder.is_empty()) {
        return folder.into();
    }
    home().join(if cfg!(windows) {
        r"AppData\Local\Downspout"
    } else if cfg!(target_os = "macos") {
        "Library/Application Support/Downspout"
    } else {
        ".local/share/downspout"
    })
}

/// The program with the window, also when the one for the terminal asks.
pub fn program() -> anyhow::Result<PathBuf> {
    use anyhow::Context as _;
    let program = std::env::current_exe().context("Could not find out where Downspout is")?;
    // On a Mac a link in another folder may lead into the app.
    Ok(if cfg!(windows) { program.with_extension("exe") } else { program.canonicalize().unwrap_or(program) })
}

pub fn home() -> PathBuf {
    std::env::home_dir().unwrap_or_default()
}

pub fn downloads_folder() -> PathBuf {
    // shortcut: a downloads folder that was moved or translated is not found, ask the system if someone misses it.
    // The settings can name another one.
    home().join("Downloads")
}

/// Opens files that only this user can read when it makes them.
pub fn private_file() -> OpenOptions {
    #[cfg_attr(windows, expect(unused_mut))]
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
}

/// Makes the folder and those above it. One that is there already is closed to others too.
pub fn make_private_folder(folder: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.recursive(true).create(folder)?;
    #[cfg(unix)]
    fs::set_permissions(folder, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
    Ok(())
}

/// Moves files to where the person can get them back.
pub fn move_to_trash(files: &[PathBuf]) -> anyhow::Result<()> {
    #[cfg_attr(not(target_os = "macos"), expect(unused_mut))]
    let mut context = trash::TrashContext::default();
    // The other way asks the Finder, and then macOS asks the person whether Downspout may control it.
    #[cfg(target_os = "macos")]
    trash::macos::TrashContextExtMacos::set_delete_method(
        &mut context,
        trash::macos::DeleteMethod::NsFileManager,
    );
    context
        .delete_all(files)
        .map_err(|error| anyhow::anyhow!("The file could not be moved to the {TRASH}: {error}"))
}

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

/// How much of the disk a file has already. Less than its size when it has holes.
pub fn allocated(file: &Path) -> io::Result<u64> {
    #[cfg(unix)]
    return Ok(std::os::unix::fs::MetadataExt::blocks(&fs::metadata(file)?) * 512);
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt as _;
        let name: Vec<u16> = file.as_os_str().encode_wide().chain([0]).collect();
        let mut high = 0;
        // SAFETY: the name ends with a zero, and both live until the call returns.
        let low = unsafe {
            windows_sys::Win32::Storage::FileSystem::GetCompressedFileSizeW(name.as_ptr(), &mut high)
        };
        if low == u32::MAX {
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(0) {
                return Err(error);
            }
        }
        Ok(u64::from(high) << 32 | u64::from(low))
    }
}

/// Whether two folders share their free space.
pub fn is_same_disk(one: &Path, other: &Path) -> bool {
    #[cfg(unix)]
    {
        let disk =
            |folder: &Path| fs::metadata(folder).ok().map(|data| std::os::unix::fs::MetadataExt::dev(&data));
        disk(one) == disk(other)
    }
    #[cfg(windows)]
    {
        one.components().next() == other.components().next()
    }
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

/// Tells the system that a file came from the internet, as browsers do. macOS then checks a program before it opens,
/// and Windows warns. A disk that cannot keep the mark is no reason to lose the download.
#[cfg_attr(target_os = "linux", expect(unused_variables))]
pub fn mark_as_downloaded(file: &Path) {
    #[cfg(target_os = "macos")]
    {
        let seconds = jiff::Timestamp::now().as_second();
        let mark = format!("0081;{seconds:x};Downspout;");
        let flags = rustix::fs::XattrFlags::empty();
        _ = rustix::fs::setxattr(file, c"com.apple.quarantine", mark.as_bytes(), flags);
    }
    #[cfg(windows)]
    {
        let mut stream = file.as_os_str().to_owned();
        stream.push(":Zone.Identifier");
        _ = fs::write(stream, "[ZoneTransfer]\r\nZoneId=3\r\n");
    }
}

/// What happens to the computer when every download is there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Power {
    Sleep,
    ShutDown,
}

impl Power {
    /// Asks the system. Programs with unsaved work can still hold a shutdown back, as when a person asks for it.
    pub fn run(self) -> anyhow::Result<()> {
        #[cfg(target_os = "linux")]
        return ask("systemctl", &[if self == Self::Sleep { "suspend" } else { "poweroff" }]);
        #[cfg(target_os = "macos")]
        return match self {
            Self::Sleep => ask("/usr/bin/pmset", &["sleepnow"]),
            Self::ShutDown => tell_system_events("shut down"),
        };
        #[cfg(windows)]
        match self {
            Self::Sleep => {
                // SAFETY: it takes flags only.
                let sleeps =
                    unsafe { windows_sys::Win32::System::Power::SetSuspendState(false, false, false) };
                anyhow::ensure!(sleeps, "The computer refused: {}", io::Error::last_os_error());
                Ok(())
            }
            Self::ShutDown => ask("shutdown.exe", &["/s", "/t", "0"]),
        }
    }

    /// macOS asks the person once whether Downspout may do this. That has to happen while somebody is there, not in the
    /// night when the downloads are finished.
    pub fn prepare(self) -> anyhow::Result<()> {
        #[cfg(target_os = "macos")]
        if self == Self::ShutDown {
            return tell_system_events("get name");
        }
        Ok(())
    }
}

#[cfg(target_os = "macos")]
fn tell_system_events(what: &str) -> anyhow::Result<()> {
    ask("/usr/bin/osascript", &["-e", &format!("tell application \"System Events\" to {what}")])
}

fn ask(program: &str, arguments: &[&str]) -> anyhow::Result<()> {
    let mut command = std::process::Command::new(program);
    command.args(arguments);
    // Otherwise a black window flashes up.
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    let answer = command.output().map_err(|error| anyhow::anyhow!("The computer refused: {error}"))?;
    let reason = String::from_utf8_lossy(&answer.stderr);
    anyhow::ensure!(answer.status.success(), "The computer refused: {}", reason.trim());
    Ok(())
}

/// While this lives, the computer does not fall asleep by itself, and a Mac does not slow the app down when its
/// window is covered.
// shortcut: nothing on Linux, ask the login manager over D-Bus when someone misses it.
pub struct StaysAwake {
    #[cfg(target_os = "macos")]
    activity: objc2::rc::Retained<objc2::runtime::ProtocolObject<dyn objc2_foundation::NSObjectProtocol>>,
}

impl StaysAwake {
    /// Only from the thread of the window: Windows ties the wish to the thread.
    pub fn new() -> Self {
        #[cfg(windows)]
        // SAFETY: it takes flags only.
        unsafe {
            use windows_sys::Win32::System::Power::{
                ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
            };
            SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED);
        }
        Self {
            #[cfg(target_os = "macos")]
            activity: objc2_foundation::NSProcessInfo::processInfo().beginActivityWithOptions_reason(
                objc2_foundation::NSActivityOptions::UserInitiated,
                &objc2_foundation::NSString::from_str("Downloading"),
            ),
        }
    }
}

impl Default for StaysAwake {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for StaysAwake {
    fn drop(&mut self) {
        #[cfg(target_os = "macos")]
        // SAFETY: it is what `beginActivityWithOptions_reason` gave, and it ends once.
        unsafe {
            objc2_foundation::NSProcessInfo::processInfo().endActivity(&self.activity);
        }
        #[cfg(windows)]
        // SAFETY: it takes flags only.
        unsafe {
            use windows_sys::Win32::System::Power::{ES_CONTINUOUS, SetThreadExecutionState};
            SetThreadExecutionState(ES_CONTINUOUS);
        }
    }
}
