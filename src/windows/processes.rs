//! What Windows knows about the running programs.

use std::collections::BTreeSet;
use std::io;
use std::iter;
use std::mem;
use std::net::SocketAddr;
use std::ptr;

use doorman::{AppPath, Origin};
use doorman_network::windows::{Opening, Program};
use windows_sys::Wdk::System::Threading::{NtQueryInformationProcess, ProcessBasicInformation};
use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows_sys::Win32::System::ProcessStatus::EnumProcesses;
use windows_sys::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_BASIC_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION,
};

/// With these, Windows starts what people open, and what runs by itself.
const STARTERS: [&str; 6] = [
    r"C:\Windows\explorer.exe",
    r"C:\Windows\System32\services.exe",
    r"C:\Windows\System32\svchost.exe",
    r"C:\Windows\System32\userinit.exe",
    r"C:\Windows\System32\wininit.exe",
    r"C:\Windows\System32\winlogon.exe",
];

/// Who has opened a connection. The network has found the program already.
pub fn origin(opening: Opening) -> io::Result<Option<Origin>> {
    let address: SocketAddr = opening.ends.destination;
    let unknown = || io::Error::other(format!("Windows doesn't say who it is, found one to {address}"));
    let Program { process, path } = opening.app.ok_or_else(unknown)?;
    let app: AppPath = path.parse().map_err(|_| unknown())?;
    let lineage = lineage(process);
    let started_by = names(&lineage[1..]);
    let processes = lineage.into_iter().map(u32::cast_signed).collect();
    Ok(Some(Origin { app, started_by, processes, address }))
}

/// The program itself, unless it is the `doorman` command, and those that led to it.
pub fn with_origin(process: u32) -> String {
    let lineage = lineage(process);
    let own = Program::of(std::process::id()).map(|own| own.path);
    let is_command = Program::of(process).map(|program| program.path) == own;
    names(&lineage[usize::from(is_command)..])
}

/// Whether any of the app's programs runs.
pub fn is_running(app: &AppPath) -> bool {
    let is_of_app = |path: String| path.parse().is_ok_and(|program| app.contains(&program));
    all().into_iter().filter_map(Program::of).any(|program| is_of_app(program.path))
}

/// The programs that run right now.
pub fn programs() -> Vec<AppPath> {
    let programs: BTreeSet<String> = all().into_iter().filter_map(Program::of).map(|program| program.path).collect();
    programs.into_iter().filter_map(|path| path.parse().ok()).collect()
}

/// The nearest first.
fn names(processes: &[u32]) -> String {
    let programs = processes.iter().map_while(|process| Program::of(*process));
    programs.map(|program| program.path).collect::<Vec<_>>().join(" < ")
}

/// A process and those that led to it, the nearest first. Ends at what Windows starts everything else with.
fn lineage(process: u32) -> Vec<u32> {
    const LIMIT: usize = 8;
    let is_starter = |process: u32| {
        Program::of(process).is_none_or(|program| STARTERS.iter().any(|it| program.path.eq_ignore_ascii_case(it)))
    };
    let next = |&process: &u32| parent(process).filter(|&parent| !is_starter(parent));
    iter::successors(Some(process), next).take(LIMIT).collect()
}

/// None if it is gone. Another process can have its number by now, but that one has started later.
fn parent(process: u32) -> Option<u32> {
    let child = Process::open(process)?;
    let parent = child.parent()?;
    (Process::open(parent)?.start()? <= child.start()?).then_some(parent)
}

fn all() -> Vec<u32> {
    let mut processes = vec![0u32; 4096]; // more than any PC runs
    let (size, mut length) = (size_of_val(processes.as_slice()) as u32, 0);
    // SAFETY: the buffer has the stated size.
    let result = unsafe { EnumProcesses(processes.as_mut_ptr(), size, &mut length) };
    processes.truncate(if result == 0 { 0 } else { length as usize / size_of::<u32>() });
    processes
}

struct Process(HANDLE);

impl Process {
    fn open(process: u32) -> Option<Self> {
        // SAFETY: this only returns a handle.
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process) };
        (!handle.is_null()).then_some(Self(handle))
    }

    fn parent(&self) -> Option<u32> {
        const SIZE: u32 = size_of::<PROCESS_BASIC_INFORMATION>() as u32;
        // SAFETY: the buffer has the stated size, and all zeros are valid in it.
        let (information, result) = unsafe {
            let mut information: PROCESS_BASIC_INFORMATION = mem::zeroed();
            let (kind, buffer) = (ProcessBasicInformation, (&raw mut information).cast());
            let result = NtQueryInformationProcess(self.0, kind, buffer, SIZE, ptr::null_mut());
            (information, result)
        };
        (result == 0).then_some(information.InheritedFromUniqueProcessId as u32)
    }

    /// When it has started.
    fn start(&self) -> Option<u64> {
        const NEVER: FILETIME = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let [mut start, mut end, mut kernel, mut user] = [NEVER; 4];
        // SAFETY: Windows fills the times.
        let result = unsafe { GetProcessTimes(self.0, &mut start, &mut end, &mut kernel, &mut user) };
        (result != 0).then(|| u64::from(start.dwHighDateTime) << 32 | u64::from(start.dwLowDateTime))
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: the handle is open, and is closed once.
        unsafe { CloseHandle(self.0) };
    }
}
