//! What the pages need from a PC, besides the firewall.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::{env, fs, slice};

use doorman::{
    ACTIVITY_SOCKET, AppPath, Days, Desktop, InBackground, Log, LoggedConnection, NotChanged, read_text, wait_for,
};
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FOLDERID_ProgramFiles, FOS_FORCEFILESYSTEM, FileOpenDialog, FileSaveDialog, IFileDialog, IShellItem,
    KF_FLAG_DEFAULT, SHGetKnownFolderItem, SIGDN_FILESYSPATH, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow, SW_SHOWNORMAL};
use windows::core::{Error, GUID, HSTRING, PCWSTR, Result, w};

use super::app::App;
use super::events::handle_event;

pub struct Pc {
    window: HWND,
    app: Rc<App>,
}

impl Pc {
    pub fn new(window: HWND, app: &Rc<App>) -> Self {
        Self { window, app: app.clone() }
    }

    /// Does something for which people have to click elsewhere. The menu stays open meanwhile.
    fn meanwhile<T>(&self, work: impl FnOnce() -> T) -> T {
        self.app.keep_menu(true);
        let result = work();
        self.app.keep_menu(false);
        result
    }

    /// The firewall is off, or doesn't listen to this user. Then the command asks Windows for an administrator.
    fn change_without_firewall(&self, words: &[&str]) -> std::result::Result<bool, String> {
        match run(words) {
            Ok(_) => Ok(true),
            Err(problem) if problem == NotChanged::Cancelled.to_string() => Ok(false),
            Err(problem) => Err(problem),
        }
    }

    /// Has the user pick a file. None if they cancel.
    fn choose(&self, dialog: &GUID, prepare: impl FnOnce(&IFileDialog) -> Result<()>) -> Option<PathBuf> {
        let choose = || {
            // SAFETY: this is the thread of the windows. The text goes back once.
            unsafe {
                let dialog: IFileDialog = CoCreateInstance(dialog, None, CLSCTX_INPROC_SERVER)?;
                dialog.SetOptions(dialog.GetOptions()? | FOS_FORCEFILESYSTEM)?;
                prepare(&dialog)?;
                dialog.Show(Some(self.window))?;
                let name = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
                let path = name.to_string().map(PathBuf::from);
                CoTaskMemFree(Some(name.0.cast()));
                Ok::<_, Error>(path.ok())
            }
        };
        self.meanwhile(choose).ok().flatten()
    }
}

impl Desktop for Pc {
    fn connections(&self, days: Days) -> Option<Box<dyn Iterator<Item = LoggedConnection> + '_>> {
        Some(Box::new(InBackground::new(Log::read(ACTIVITY_SOCKET, days).ok()?, handle_event)))
    }

    fn change(&self, words: &[String]) -> std::result::Result<bool, String> {
        let request = words.to_vec();
        self.meanwhile(|| {
            // SAFETY: this only says that the sign-in dialog may come to the front, although another program shows it.
            let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
            match wait_for(move || doorman::change(ACTIVITY_SOCKET, &request), handle_event) {
                Ok(_) => Ok(true),
                Err(NotChanged::Cancelled) => Ok(false),
                Err(NotChanged::Unheard(_)) => {
                    self.change_without_firewall(&words.iter().map(String::as_str).collect::<Vec<_>>())
                }
                Err(problem) => Err(problem.to_string()),
            }
        })
    }

    fn start(&self) -> std::result::Result<(), String> {
        self.meanwhile(|| self.change_without_firewall(&["start"])).map(drop)
    }

    fn choose_app(&self) -> Option<AppPath> {
        let program = COMDLG_FILTERSPEC { pszName: w!("Apps"), pszSpec: w!("*.exe") };
        let path = self.choose(&FileOpenDialog, |dialog| {
            // SAFETY: this is the thread of the windows, and the texts are constants.
            unsafe {
                dialog.SetFileTypes(&[program])?;
                let programs: IShellItem = SHGetKnownFolderItem(&FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, None)?;
                dialog.SetDefaultFolder(&programs)
            }
        });
        path?.to_str()?.parse().ok()
    }

    fn output(&self, words: &[&str]) -> std::result::Result<String, String> {
        run(words)
    }

    fn copy(&self, text: &str) {
        let text: Vec<u16> = text.replace('\n', "\r\n").encode_utf16().chain([0]).collect();
        let _ = with_clipboard(self.window, || {
            // SAFETY: the memory has room for the text. The clipboard takes it over, or it goes back once.
            unsafe {
                EmptyClipboard()?;
                let memory = GlobalAlloc(GMEM_MOVEABLE, size_of_val(text.as_slice()))?;
                let place = GlobalLock(memory).cast::<u16>();
                place.copy_from_nonoverlapping(text.as_ptr(), text.len());
                let _ = GlobalUnlock(memory);
                SetClipboardData(CF_UNICODETEXT.0.into(), Some(HANDLE(memory.0))).inspect_err(|_| {
                    let _ = GlobalFree(Some(memory));
                })
            }
        });
    }

    fn paste(&self) -> Option<String> {
        let read = || {
            // SAFETY: the clipboard keeps the text, which ends with a 0, until it closes.
            unsafe {
                let memory = HGLOBAL(GetClipboardData(CF_UNICODETEXT.0.into())?.0);
                let text = GlobalLock(memory).cast::<u16>();
                let length = (0..).take_while(|&at| *text.add(at) != 0).count();
                let text = String::from_utf16_lossy(slice::from_raw_parts(text, length));
                let _ = GlobalUnlock(memory);
                Ok(text.replace("\r\n", "\n"))
            }
        };
        with_clipboard(self.window, read).ok()
    }

    fn open_file(&self) -> std::result::Result<Option<String>, String> {
        let file = self.choose(&FileOpenDialog, |_| Ok(()));
        file.map(|file| read_text(&file)).transpose().map_err(|error| error.to_string())
    }

    fn save(&self, name: &str, contents: &str) -> std::result::Result<bool, String> {
        let kind = Path::new(name).extension().unwrap_or_default().to_os_string();
        let file = self.choose(&FileSaveDialog, |dialog| {
            // SAFETY: this is the thread of the windows, and the texts outlive the calls.
            unsafe {
                dialog.SetFileName(&HSTRING::from(name))?;
                dialog.SetDefaultExtension(&HSTRING::from(kind.as_os_str()))
            }
        });
        let Some(file) = file else { return Ok(false) };
        fs::write(file, contents).map(|()| true).map_err(|error| error.to_string())
    }

    fn quit(&self) {
        self.app.quit()
    }
}

/// Runs the command, which is next to this program, and returns what it says.
fn run(words: &[&str]) -> std::result::Result<String, String> {
    let program = env::current_exe().unwrap_or_default().with_file_name("doorman.exe");
    let words: Vec<String> = words.iter().map(ToString::to_string).collect();
    let work = move || Command::new(program).args(words).creation_flags(CREATE_NO_WINDOW.0).output();
    let output = wait_for(work, handle_event).map_err(|error| error.to_string())?;
    let [text, problem] = [output.stdout, output.stderr].map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
    if output.status.success() { Ok(text) } else { Err(problem.trim().trim_start_matches("doorman: ").to_string()) }
}

/// Another program can have it for a moment.
fn with_clipboard<T>(window: HWND, work: impl FnOnce() -> Result<T>) -> Result<T> {
    // SAFETY: the window belongs to this program. The clipboard closes once.
    unsafe {
        let mut opened = OpenClipboard(Some(window));
        for _ in 0..10 {
            if opened.is_ok() {
                break;
            }
            handle_event(std::time::Duration::from_millis(20));
            opened = OpenClipboard(Some(window));
        }
        opened?;
        let result = work();
        let _ = CloseClipboard();
        result
    }
}

/// A page on the web, in the browser.
pub fn open(page: &str) {
    // SAFETY: the texts outlive the call. This is one of the pages that Doorman knows.
    unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(page), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
}

/// The folder with the licenses of all that is in this program.
pub fn open_licenses() {
    let folder = env::current_exe().unwrap_or_default().with_file_name("Licenses");
    open(&folder.display().to_string());
}
