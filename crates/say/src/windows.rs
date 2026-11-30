//! What more than one module asks of Windows.

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

/// The system directory, `C:\Windows\System32` as a rule, as Windows
/// gives it and not as the environment does. A program callbox runs is named
/// by its full path under here, `schtasks.exe` or `tar.exe`, so that it is
/// the system's own whatever PATH holds or sits beside callbox.
pub fn system_dir() -> Option<PathBuf> {
    let mut dir = [0u16; 260];
    // SAFETY: `dir` is valid for writes of `dir.len()` UTF-16 units, the
    // size given.
    let written = unsafe { GetSystemDirectoryW(dir.as_mut_ptr(), dir.len() as u32) } as usize;
    // 0 is a failure, and a count that does not fit is the size it wants.
    (written > 0 && written < dir.len()).then(|| OsString::from_wide(&dir[..written]).into())
}

/// `program`, such as `schtasks.exe`, in the system directory.
pub fn system(program: &str) -> Option<PathBuf> {
    Some(system_dir()?.join(program))
}
