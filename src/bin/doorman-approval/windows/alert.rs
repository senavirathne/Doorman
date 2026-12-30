//! Asks about an app that wants to connect, or says something that stays until someone closes it.

use std::io;
use std::ptr;

use doorman::{Action, Alert};
use doorman_network::windows::wide;
use windows_sys::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows_sys::Win32::UI::Controls::{
    TASKDIALOG_BUTTON, TASKDIALOGCONFIG, TD_WARNING_ICON, TDCBF_OK_BUTTON, TDF_ALLOW_DIALOG_CANCELLATION,
    TDF_USE_HICON_MAIN, TDN_CREATED, TaskDialogIndirect,
};
use windows_sys::Win32::UI::Shell::{SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGetFileInfoW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    HICON, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos,
};
use windows_sys::core::HRESULT;
use windows_sys::w;

const BLOCK: i32 = 100;
const ALLOW: i32 = 101;

/// Returns what to say to the firewall. It is empty if someone closes the question without an answer.
pub fn ask(alert: &Alert) -> io::Result<String> {
    let button = |number: i32, text: *const u16| TASKDIALOG_BUTTON { nButtonID: number, pszButtonText: text };
    // The first button answers to the Return key, so a stray key press must not let an app through.
    let buttons = [button(BLOCK, w!("Block")), button(ALLOW, w!("Allow"))];
    let labels: Vec<Vec<u16>> = alert.choices.iter().map(|(label, _)| wide(label)).collect();
    let choices: Vec<_> = (0..).zip(&labels).map(|(number, label)| button(number, label.as_ptr())).collect();
    let (title, text, icon) = (wide(&alert.title), wide(&alert.text), icon_of(alert.program.as_str()));
    let mut about = config(&title, &text);
    about.cButtons = buttons.len() as u32;
    about.pButtons = buttons.as_ptr();
    about.nDefaultButton = BLOCK;
    about.cRadioButtons = choices.len() as u32;
    about.pRadioButtons = choices.as_ptr();
    if !icon.is_null() {
        about.dwFlags |= TDF_USE_HICON_MAIN;
        about.Anonymous1.hMainIcon = icon;
    }
    let (button, choice) = show(&about)?;
    let choice = usize::try_from(choice).unwrap_or_default();
    Ok(match button {
        BLOCK => Alert::reply(Action::Block, choice),
        ALLOW => Alert::reply(Action::Allow, choice),
        _ => String::new(),
    })
}

/// Returns once someone has closed it.
pub fn tell(notice: &Alert) -> io::Result<()> {
    let (title, text) = (wide(&notice.title), wide(&notice.text));
    let mut about = config(&title, &text);
    about.dwCommonButtons = TDCBF_OK_BUTTON;
    about.Anonymous1.pszMainIcon = TD_WARNING_ICON;
    show(&about).map(drop)
}

fn config(title: &[u16], text: &[u16]) -> TASKDIALOGCONFIG {
    TASKDIALOGCONFIG {
        cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION,
        pszWindowTitle: w!("Doorman"),
        pszMainInstruction: title.as_ptr(),
        pszContent: text.as_ptr(),
        pfCallback: Some(on_event),
        ..Default::default()
    }
}

/// Returns the numbers of the button and of the choice.
fn show(about: &TASKDIALOGCONFIG) -> io::Result<(i32, i32)> {
    let (mut button, mut choice) = (0, 0);
    // SAFETY: everything that the structure points to outlives the call.
    let result = unsafe { TaskDialogIndirect(about, &mut button, &mut choice, ptr::null_mut()) };
    if result == 0 { Ok((button, choice)) } else { Err(io::Error::from_raw_os_error(result)) }
}

/// It is above other windows, and doesn't take the keyboard away from someone who types.
unsafe extern "system" fn on_event(dialog: HWND, event: u32, _: WPARAM, _: LPARAM, _: isize) -> HRESULT {
    if event == TDN_CREATED as u32 {
        // SAFETY: Windows calls this with the window of the dialog.
        unsafe { SetWindowPos(dialog, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
    }
    0
}

/// The one that Explorer shows. Null if there is none.
fn icon_of(program: &str) -> HICON {
    let (program, mut about) = (wide(program), SHFILEINFOW::default());
    let (size, what) = (size_of::<SHFILEINFOW>() as u32, SHGFI_ICON | SHGFI_LARGEICON);
    // SAFETY: the text ends with a 0, and the structure has the stated size. The icon stays until this program ends.
    unsafe { SHGetFileInfoW(program.as_ptr(), 0, &mut about, size, what) };
    about.hIcon
}
