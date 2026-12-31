//! Linux.

use std::ffi::OsStr;
use std::fs::File;
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::LazyLock;
use std::time::Duration;

use super::Ends;

/// How the file of a program can end.
pub const NAMES: [&str; 1] = [""];
/// How long a program may take to end by itself once it was told to.
const GRACE: Duration = Duration::from_secs(3);

pub fn without_window(_: &mut Command) {}

pub fn patiently<T>(mut work: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    work()
}

/// A program that was started, or with it the group of processes that was made for it.
#[derive(Debug)]
pub struct Group {
    process: i32,
}

/// Starts a program that ends when the thread that starts it does, and with it this process.
pub fn start(command: &mut Command, ends: Ends) -> io::Result<(Child, Group)> {
    if ends == Ends::WithAll {
        command.process_group(0);
    }
    // SAFETY: only a system call that may be made between fork and exec.
    unsafe {
        command.pre_exec(|| match libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) {
            0 => Ok(()),
            _ => Err(io::Error::last_os_error()),
        });
    }
    let child = command.spawn()?;
    let process = child.id() as i32;
    Ok((child, Group { process: if ends == Ends::WithAll { -process } else { process } }))
}

impl Group {
    /// Lets what it started go on alone, as it does here anyway.
    pub fn release(&self) {}

    /// Tells it to end, and makes it if it does not.
    pub fn end(&self) {
        let process = self.process;
        // SAFETY: a signal to what was started for this.
        unsafe { libc::kill(process, libc::SIGTERM) };
        std::thread::spawn(move || {
            std::thread::sleep(GRACE);
            unsafe { libc::kill(process, libc::SIGKILL) };
        });
    }
}

/// When a process began, which tells it from a later one with the same number. `None` once it is gone.
pub fn born(process: &str) -> Option<String> {
    let stat = std::fs::read_to_string(format!("/proc/{process}/stat")).ok()?;
    stat.rsplit_once(')')?.1.split_whitespace().nth(19).map(String::from)
}

/// The most memory a child had until now, in MB.
pub fn most_memory(child: &Child) -> Option<f64> {
    let status = std::fs::read_to_string(format!("/proc/{}/status", child.id())).ok()?;
    let most = status.lines().find_map(|line| line.strip_prefix("VmHWM:")?.trim().strip_suffix(" kB")?.trim().parse::<f64>().ok())?;
    Some(most / 1024.0)
}

/// Frames of videos go back to the system as soon as they are not needed. By itself glibc begins to keep blocks of that size after
/// the first ones, and an editor that is open for long would hold twice the memory.
pub fn give_back_memory() {
    #[cfg(target_env = "gnu")]
    // SAFETY: this only sets a number of the allocator.
    unsafe {
        libc::mallopt(libc::M_MMAP_THRESHOLD, 1 << 20);
    }
}

/// Lets others go first from now on, before this thread and what it starts, threads and programs.
pub fn step_back() {
    // SAFETY: only a system call. If it is refused, the work only takes more of the computer.
    unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, 10) };
}

/// The program that runs, also after its file was replaced.
pub fn own_file() -> io::Result<Vec<u8>> {
    std::fs::read("/proc/self/exe")
}

/// Whether a file that is there could be replaced now. Here an open one can.
pub fn can_replace(_: &Path) -> bool {
    true
}

/// Notes that a file was used, where the system does not do it.
pub fn touch(_: &Path) {}

/// Where the folders begin, if in several places.
pub fn drives() -> Vec<String> {
    Vec::new()
}

/// Whether a file is hidden although its name does not say so.
pub fn is_hidden(_: &std::fs::DirEntry) -> bool {
    false
}

/// The same for two names of one file.
pub fn identity(path: &Path) -> Option<(u64, u64)> {
    std::fs::metadata(path).map(|data| (data.dev(), data.ino())).ok()
}

/// A frame is megabytes; the default pipe holds 64 KB and would switch processes for each piece.
pub fn widen(pipe: &impl AsRawFd) {
    // SAFETY: plain fcntl on a descriptor we own. A refusal only leaves the pipe small.
    unsafe { libc::fcntl(pipe.as_raw_fd(), libc::F_SETPIPE_SZ, 1 << 20) };
}

/// Whoever has read enough of what this program prints, such as `head`, may end it.
pub fn end_quietly() {
    // SAFETY: called before anything else runs that could rely on the signal being ignored.
    unsafe { libc::signal(libc::SIGPIPE, libc::SIG_DFL) };
}

/// Where programs keep files for this person.
pub fn data_folder() -> PathBuf {
    let given = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|path| path.is_absolute());
    given.unwrap_or_else(|| super::home().unwrap_or_default().join(".local/share"))
}

/// Shows an address in the browser, or a folder in the file manager.
pub fn show(target: &OsStr) -> io::Result<()> {
    Command::new("xdg-open").arg(target).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map(drop)
}

/// Whether this is a Linux inside of Windows, whose programs and logins are not those of Windows.
pub fn is_wsl() -> bool {
    static IS: LazyLock<bool> =
        LazyLock::new(|| std::fs::read_to_string("/proc/sys/kernel/osrelease").is_ok_and(|name| name.to_lowercase().contains("microsoft")));
    *IS
}

pub fn sync_folder(folder: &Path) -> io::Result<()> {
    File::open(folder)?.sync_all()
}
