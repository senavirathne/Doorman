//! What Windows knows about the running programs.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::env;
use std::io;
use std::iter;
use std::mem;
use std::net::SocketAddr;
use std::ptr;
use std::slice;

use doorman::{AppPath, Origin, script_on_windows};
use doorman_network::windows::{Look, Opening, Program, wide};

use super::services;
use windows_sys::Wdk::System::Threading::{
    NtQueryInformationProcess, ProcessBasicInformation, ProcessCommandLineInformation,
};
use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, LocalFree, UNICODE_STRING};
use windows_sys::Win32::System::ProcessStatus::EnumProcesses;
use windows_sys::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_BASIC_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::Shell::CommandLineToArgvW;

/// With these, Windows starts what people open, and what runs by itself.
const STARTERS: [&str; 6] = [
    r"C:\Windows\explorer.exe",
    r"C:\Windows\System32\services.exe",
    r"C:\Windows\System32\svchost.exe",
    r"C:\Windows\System32\userinit.exe",
    r"C:\Windows\System32\wininit.exe",
    r"C:\Windows\System32\winlogon.exe",
];

const LONGEST_LINEAGE: usize = 8;

/// Who has opened a connection. The network has found the program already.
pub fn origin(opening: Opening) -> io::Result<Option<Origin>> {
    let address: SocketAddr = opening.ends.destination;
    let unknown = || io::Error::other(format!("Windows doesn't say who it is, found one to {address}"));
    let Program { process, path } = app_behind(opening.app.ok_or_else(unknown)?);
    let app: AppPath = path.parse().map_err(|_| unknown())?;
    let lineage = lineage(process);
    let is_from_inside = path == Program::FOR_VIRTUAL_MACHINES;
    let started_by =
        if is_from_inside { "a virtual machine, a container or WSL".to_string() } else { started_by(&lineage) };
    let processes = lineage.into_iter().map(u32::cast_signed).collect();
    Ok(Some(Origin { app, started_by, processes, address }))
}

/// Many apps show a page with WebView2, which is a part of Edge. Each has processes of its own for that, and so their
/// connections are the app's. Any other program is an app itself.
pub fn app_behind(program: Program) -> Program {
    if !is_web_view(&program.path) {
        return program;
    }
    let parents = iter::successors(parent(program.process), |process| parent(*process)).map_while(Program::of);
    let mut parents = parents.take(LONGEST_LINEAGE).take_while(|parent| !is_starter(parent));
    parents.find(|parent| !is_web_view(&parent.path)).unwrap_or(program)
}

fn ports_of_web_views() -> BTreeSet<(AppPath, u16)> {
    let ports = Look::default().udp_ports().into_iter().filter(|(program, _)| is_web_view(&program.path));
    ports.filter_map(|(program, port)| Some((app_behind(program).path.parse().ok()?, port))).collect()
}

fn is_web_view(path: &str) -> bool {
    path.to_lowercase().ends_with(r"\msedgewebview2.exe")
}

/// Whether this is Doorman's own menu, which only administrators can replace.
pub fn is_menu(process: u32) -> bool {
    let menu = env::current_exe().map(|own| own.with_file_name("doorman-menu.exe").display().to_string());
    menu.is_ok_and(|menu| Program::of(process).is_some_and(|program| program.path.eq_ignore_ascii_case(&menu)))
}

/// The program itself, unless it is the `doorman` command, and those that led to it.
pub fn with_origin(process: u32) -> String {
    let lineage = lineage(process);
    let own = Program::of(std::process::id()).map(|own| own.path);
    let program = Program::of(process).map(|program| program.path).filter(|path| Some(path) != own.as_ref());
    // A script says more than the program that runs it, and is there already.
    let program = program.filter(|_| script(process).is_none());
    let parts = [program, Some(started_by(&lineage))].into_iter().flatten().filter(|part| !part.is_empty());
    parts.collect::<Vec<_>>().join(" < ")
}

/// The scripts and programs that led to the first of these processes, the nearest first.
fn started_by(lineage: &[u32]) -> String {
    let name = |process: &u32| {
        let program = Program::of(*process)?.path;
        Some(script(*process).map_or(program.clone(), |script| format!("{script} ({program})")))
    };
    let own = lineage.first().and_then(|process| script(*process).or_else(|| services(*process)));
    own.into_iter().chain(lineage.iter().skip(1).map_while(name)).collect::<Vec<_>>().join(" < ")
}

/// The parts of Windows and others that run in this process, such as `service wuauserv (Windows Update)`.
fn services(process: u32) -> Option<String> {
    let services = services::of(process);
    let name = |(name, title): &(String, String)| format!("service {name} ({title})");
    (!services.is_empty()).then(|| services.iter().map(name).collect::<Vec<_>>().join(", "))
}

/// The script that the process runs, if it is a shell or another interpreter.
fn script(process: u32) -> Option<String> {
    script_on_windows(&words(&Process::open(process)?.command_line()?))
}

/// The parts of a command line, as Windows divides it.
fn words(command_line: &str) -> Vec<String> {
    let (line, mut count) = (wide(command_line), 0);
    // SAFETY: the line ends with a 0. Windows hands over so many texts that end with a 0 too, and takes them back once.
    unsafe {
        let words = CommandLineToArgvW(line.as_ptr(), &mut count);
        if words.is_null() {
            return Vec::new();
        }
        let word = |at: usize| {
            let word = *words.add(at);
            let length = (0..).take_while(|&at| *word.add(at) != 0).count();
            String::from_utf16_lossy(slice::from_raw_parts(word, length))
        };
        let result = (0..count.max(0) as usize).map(word).collect();
        LocalFree(words.cast());
        result
    }
}

/// Whether any of the app's programs runs.
pub fn is_running(app: &AppPath) -> bool {
    let is_of_app = |path: String| path.parse().is_ok_and(|program| app.contains(&program));
    all().into_iter().filter_map(Program::of).any(|program| is_of_app(program.path))
}

/// The programs that run. It looks closer only at the processes that are new since the last time.
#[derive(Default)]
pub struct Running {
    /// By the process. None if Windows doesn't say what it is.
    programs: HashMap<u32, Option<AppPath>>,
    /// The ports that apps use for calls and the like in their web views.
    web_views: BTreeSet<(AppPath, u16)>,
}

impl Running {
    /// Returns whether anything has changed.
    pub fn look(&mut self) -> bool {
        let processes: HashSet<u32> = all().into_iter().collect();
        let count = self.programs.len();
        self.programs.retain(|process, _| processes.contains(process));
        let mut has_changed = self.programs.len() < count;
        for process in processes {
            self.programs.entry(process).or_insert_with(|| {
                has_changed = true;
                Program::of(process)?.path.parse().ok()
            });
        }
        let has_web_views = self.programs.values().flatten().any(|program| is_web_view(program.as_str()));
        let web_views = if has_web_views { ports_of_web_views() } else { BTreeSet::new() };
        has_changed |= web_views != self.web_views;
        self.web_views = web_views;
        has_changed
    }

    pub fn programs(&self) -> Vec<AppPath> {
        let programs: BTreeSet<&AppPath> = self.programs.values().flatten().collect();
        programs.into_iter().cloned().collect()
    }

    pub fn web_views(&self) -> &BTreeSet<(AppPath, u16)> {
        &self.web_views
    }
}

/// A process and those that led to it, the nearest first. Ends at what Windows starts everything else with.
fn lineage(process: u32) -> Vec<u32> {
    let is_start = |process: u32| Program::of(process).is_none_or(|program| is_starter(&program));
    let next = |&process: &u32| parent(process).filter(|&parent| !is_start(parent));
    iter::successors(Some(process), next).take(LONGEST_LINEAGE).collect()
}

fn is_starter(program: &Program) -> bool {
    STARTERS.iter().any(|it| program.path.eq_ignore_ascii_case(it))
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

    /// None if nobody may know it, as for parts of Windows.
    fn command_line(&self) -> Option<String> {
        const MOST: usize = 65_536; // bytes, more than a line can have
        let (mut buffer, mut length) = (vec![0u64; MOST / 8 + 2], 0);
        // SAFETY: the buffer has the stated size. Windows writes the place and the length of the text in front of the text.
        unsafe {
            let (kind, size) = (ProcessCommandLineInformation, size_of_val(buffer.as_slice()) as u32);
            let result = NtQueryInformationProcess(self.0, kind, buffer.as_mut_ptr().cast(), size, &mut length);
            let text = buffer.as_ptr().cast::<UNICODE_STRING>().read();
            if result != 0 || text.Buffer.is_null() {
                return None;
            }
            Some(String::from_utf16_lossy(slice::from_raw_parts(text.Buffer, usize::from(text.Length) / 2)))
        }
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
