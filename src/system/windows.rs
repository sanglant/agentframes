//! Windows.

use std::ffi::OsStr;
use std::fs::FileTimes;
use std::io;
use std::mem::{size_of, zeroed};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::ptr::{null, null_mut};
use std::time::{Duration, SystemTime};

use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_BROKEN_PIPE, ERROR_LOCK_VIOLATION, ERROR_NO_DATA, ERROR_SHARING_VIOLATION, FILETIME, HANDLE,
    INVALID_HANDLE_VALUE, WAIT_TIMEOUT,
};
use windows_sys::Win32::Storage::FileSystem::{
    GetFileInformationByHandle, GetLogicalDrives, BY_HANDLE_FILE_INFORMATION, DELETE, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_SYSTEM,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_WRITE_ATTRIBUTES,
};
use windows_sys::Win32::System::Console::GetConsoleCP;
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Thread32First, Thread32Next, TH32CS_SNAPTHREAD, THREADENTRY32,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject, TerminateJobObject,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK,
};
use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows_sys::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, OpenThread, ResumeThread, WaitForSingleObject, CREATE_NO_WINDOW, CREATE_SUSPENDED,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, THREAD_SUSPEND_RESUME,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use super::Ends;

/// How the file of a program can end. npm also leaves a script for other shells without an end, which cannot be started here.
pub const NAMES: [&str; 3] = [".exe", ".cmd", ".bat"];

pub fn without_window(command: &mut Command) {
    // SAFETY: only asks.
    let has_console = unsafe { GetConsoleCP() } != 0;
    // One that is shared starts faster, and Ctrl+C reaches all programs in it.
    if !has_console {
        command.creation_flags(CREATE_NO_WINDOW);
    }
}

/// Tries again for about half a second: a virus scanner or the search index opens new files without letting others move them.
pub fn patiently<T>(mut work: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let is_held = |e: &io::Error| {
        [ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION].iter().any(|code| e.raw_os_error() == Some(*code as i32))
    };
    for wait in [5, 10, 20, 40, 80, 160, 320] {
        match work() {
            Err(e) if is_held(&e) => std::thread::sleep(Duration::from_millis(wait)),
            done => return done,
        }
    }
    work()
}

fn told(is_done: i32) -> io::Result<()> {
    if is_done == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Takes a handle that this process has to close.
fn owned(handle: HANDLE) -> io::Result<OwnedHandle> {
    if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the handle is new and nobody else has it.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

/// A job object. All that belongs to it ends when its only handle is closed, however this process ends.
#[derive(Debug)]
pub struct Group {
    job: OwnedHandle,
}

fn limit(job: &OwnedHandle, flags: u32) -> io::Result<()> {
    // SAFETY: the structure is plain numbers and is given with its size.
    unsafe {
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = zeroed();
        limits.BasicLimitInformation.LimitFlags = flags;
        let size = size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;
        told(SetInformationJobObject(job.as_raw_handle(), JobObjectExtendedLimitInformation, (&raw const limits).cast(), size))
    }
}

/// Starts a program that ends with this process.
pub fn start(command: &mut Command, ends: Ends) -> io::Result<(Child, Group)> {
    // SAFETY: a new job without a name.
    let job = owned(unsafe { CreateJobObjectW(null(), null()) })?;
    limit(&job, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | if ends == Ends::Alone { JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK } else { 0 })?;
    // It stands still until it belongs to the job, or what it starts at once would not.
    let mut child = command.creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED).spawn()?;
    let begun = told(unsafe { AssignProcessToJobObject(job.as_raw_handle(), child.as_raw_handle()) }).and_then(|()| resume(child.id()));
    if let Err(e) = begun {
        let _ = child.kill();
        let _ = child.wait();
        return Err(e);
    }
    Ok((child, Group { job }))
}

/// Lets the threads of a process run that was started suspended. It has one.
fn resume(process: u32) -> io::Result<()> {
    // SAFETY: the snapshot is read as its documentation says, with the size of the structure set.
    unsafe {
        let threads = owned(CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0))?;
        let mut entry: THREADENTRY32 = zeroed();
        entry.dwSize = size_of::<THREADENTRY32>() as u32;
        let mut is_there = Thread32First(threads.as_raw_handle(), &mut entry) != 0;
        let mut count = 0;
        while is_there {
            if entry.th32OwnerProcessID == process {
                let thread = owned(OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID))?;
                if ResumeThread(thread.as_raw_handle()) == u32::MAX {
                    return Err(io::Error::last_os_error());
                }
                count += 1;
            }
            is_there = Thread32Next(threads.as_raw_handle(), &mut entry) != 0;
        }
        if count == 0 {
            return Err(io::Error::other("the program has no thread"));
        }
        Ok(())
    }
}

impl Group {
    /// Lets what it started go on alone.
    pub fn release(&self) {
        let _ = limit(&self.job, 0);
    }

    /// Ends it at once. A program without a window cannot be asked to end by itself.
    pub fn end(&self) {
        // SAFETY: the job was made for this.
        unsafe { TerminateJobObject(self.job.as_raw_handle(), 1) };
    }
}

/// When a process began, which tells it from a later one with the same number. `None` once it is gone.
pub fn born(process: &str) -> Option<String> {
    let number = process.parse().ok()?;
    // SAFETY: the times are plain numbers that the call fills.
    unsafe {
        let process = owned(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, 0, number)).ok()?;
        // One that has ended can still be opened as long as somebody has a handle to it.
        if WaitForSingleObject(process.as_raw_handle(), 0) != WAIT_TIMEOUT {
            return None;
        }
        let mut times: [FILETIME; 4] = zeroed();
        let [begun, ended, kernel, user] = &mut times;
        told(GetProcessTimes(process.as_raw_handle(), begun, ended, kernel, user)).ok()?;
        Some((u64::from(begun.dwHighDateTime) << 32 | u64::from(begun.dwLowDateTime)).to_string())
    }
}

/// The most memory a child had until now, in MB.
pub fn most_memory(child: &Child) -> Option<f64> {
    // SAFETY: the counters are plain numbers that the call fills.
    unsafe {
        let mut counters: PROCESS_MEMORY_COUNTERS = zeroed();
        let size = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        told(K32GetProcessMemoryInfo(child.as_raw_handle(), &mut counters, size)).ok()?;
        Some(counters.PeakWorkingSetSize as f64 / 1024.0 / 1024.0)
    }
}

/// Windows gives large blocks back by itself.
pub fn give_back_memory() {}

/// Nothing yet: threads and programs do not take over the priority of the thread that starts them here.
pub fn step_back() {}

pub fn own_file() -> io::Result<Vec<u8>> {
    std::fs::read(std::env::current_exe()?)
}

/// Whether a file that is there could be replaced now, or a player or another program holds it.
pub fn can_replace(file: &Path) -> bool {
    let held = [ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION].map(|code| Some(code as i32));
    patiently(|| std::fs::OpenOptions::new().access_mode(DELETE).open(file)).map_or_else(|e| !held.contains(&e.raw_os_error()), |_| true)
}

/// Notes that a file was used. Windows does not on most computers, and what was not used for long is cleared away.
pub fn touch(file: &Path) {
    let now = SystemTime::now();
    let is_known = |used: SystemTime| now.duration_since(used).is_ok_and(|age| age < Duration::from_secs(600));
    if !std::fs::metadata(file).and_then(|data| data.accessed()).is_ok_and(is_known) {
        let opened = std::fs::OpenOptions::new().access_mode(FILE_WRITE_ATTRIBUTES).open(file);
        // It only keeps a file longer.
        let _ = opened.and_then(|file| file.set_times(FileTimes::new().set_accessed(now)));
    }
}

/// `C:\` and the like.
pub fn drives() -> Vec<String> {
    // SAFETY: only asks.
    let there = unsafe { GetLogicalDrives() };
    (b'A'..=b'Z').filter(|letter| there >> (letter - b'A') & 1 == 1).map(|letter| format!("{}:\\", letter as char)).collect()
}

/// Whether a file is hidden although its name does not say so.
pub fn is_hidden(entry: &std::fs::DirEntry) -> bool {
    entry.metadata().is_ok_and(|data| data.file_attributes() & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM) != 0)
}

/// The same for two names of one file.
pub fn identity(path: &Path) -> Option<(u64, u64)> {
    // No access is needed to ask, so a file that another program writes can be asked about, too. The flag also opens folders.
    let file = std::fs::OpenOptions::new().access_mode(0).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(path).ok()?;
    // SAFETY: the structure is plain numbers that the call fills.
    unsafe {
        let mut found: BY_HANDLE_FILE_INFORMATION = zeroed();
        told(GetFileInformationByHandle(file.as_raw_handle(), &mut found)).ok()?;
        Some((found.dwVolumeSerialNumber.into(), u64::from(found.nFileIndexHigh) << 32 | u64::from(found.nFileIndexLow)))
    }
}

/// A pipe has the size here that it was made with.
pub fn widen<T>(_: &T) {}

/// Whoever has read enough of what this program prints may close the pipe, which is no fault to report.
pub fn end_quietly() {
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let is_closed = |text: &String| {
            let codes = [ERROR_BROKEN_PIPE, ERROR_NO_DATA].map(|code| format!("(os error {code})"));
            text.starts_with("failed printing to stdout") && codes.iter().any(|code| text.contains(code))
        };
        if info.payload().downcast_ref::<String>().is_some_and(is_closed) {
            std::process::exit(0);
        }
        usual(info);
    }));
}

/// Where programs keep files for this person.
pub fn data_folder() -> PathBuf {
    let given = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).filter(|path| path.is_absolute());
    given.unwrap_or_else(|| super::home().unwrap_or_default().join("AppData").join("Local"))
}

/// Shows an address in the browser, or a folder in the file manager.
pub fn show(target: &OsStr) -> io::Result<()> {
    let wide = |text: &OsStr| text.encode_wide().chain([0]).collect::<Vec<u16>>();
    let (verb, target) = (wide(OsStr::new("open")), wide(target));
    // SAFETY: both texts end with a zero and live until the call is over.
    let answer = unsafe { ShellExecuteW(null_mut(), verb.as_ptr(), target.as_ptr(), null(), null(), SW_SHOWNORMAL) };
    // Anything up to 32 is an error.
    if answer as usize > 32 {
        return Ok(());
    }
    Err(io::Error::last_os_error())
}

pub fn is_wsl() -> bool {
    false
}

/// Windows opens no folder as a file, and writes such a change to its journal by itself.
pub fn sync_folder(_: &Path) -> io::Result<()> {
    Ok(())
}
