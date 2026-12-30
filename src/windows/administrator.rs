//! Runs a command as an administrator, while there is no firewall that could ask. Windows shows its own question for that
//! (UAC), which says the name of the program, but not what it is for.

use std::env;
use std::io;
use std::os::windows::io::{FromRawHandle, OwnedHandle};

use doorman::command_line::join_for_windows;
use doorman_network::windows::wide;
use windows_sys::Win32::Foundation::{ERROR_CANCELLED, WAIT_OBJECT_0};
use windows_sys::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
use windows_sys::Win32::UI::Shell::{SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows_sys::w;

/// Returns once the command has ended. Windows keeps apart what an administrator's program says, so there is only an answer to
/// whether it has worked.
pub fn run(words: &[&str]) -> io::Result<()> {
    let program = wide(&env::current_exe()?.display().to_string());
    let words = wide(&join_for_windows(words));
    let mut about = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: program.as_ptr(),
        lpParameters: words.as_ptr(),
        nShow: SW_HIDE,
        ..Default::default()
    };
    let mut code = 0;
    // SAFETY: the texts end with a 0, and outlive the call. Windows hands over the process, which has one owner.
    unsafe {
        if ShellExecuteExW(&mut about) == 0 {
            let error = io::Error::last_os_error();
            let is_no = error.raw_os_error() == Some(ERROR_CANCELLED as i32);
            return Err(if is_no { io::Error::other("cancelled, so nothing has changed") } else { error });
        }
        let _process = OwnedHandle::from_raw_handle(about.hProcess);
        let has_ended = WaitForSingleObject(about.hProcess, INFINITE) == WAIT_OBJECT_0;
        if !has_ended || GetExitCodeProcess(about.hProcess, &mut code) == 0 {
            return Err(io::Error::last_os_error());
        }
    }
    let advice = "It didn’t work. To see why, open the terminal as an administrator, and try again.";
    if code == 0 { Ok(()) } else { Err(io::Error::other(advice)) }
}
