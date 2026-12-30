//! On Windows, the firewall starts this program on the desktop of a person. It shows a question or a notice there, and gives the
//! firewall the answer. The firewall ends it as soon as it knows enough.

mod alert;
mod front;

use std::env;
use std::error::Error;
use std::io::{self, stdin};
use std::ptr;
use std::slice;

use doorman::{Alert, Ask, SignIn};
use doorman_network::windows::wide;
use windows_sys::Win32::Foundation::{ERROR_CANCELLED, ERROR_SUCCESS, HWND, LPARAM, WPARAM};
use windows_sys::Win32::Security::Credentials::{
    CREDUI_INFOW, CREDUIWIN_ENUMERATE_ADMINS, CredUIPromptForWindowsCredentialsW,
};
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::EM_SETSEL;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DialogBoxParamW, EndDialog, GetDlgItem, ICON_SMALL, IDCANCEL, IDOK, LoadIconW, SendMessageW, SetDlgItemTextW,
    WM_COMMAND, WM_INITDIALOG, WM_SETICON,
};
use windows_sys::w;

/// Its first word says what this is about, and its first line what to show.
pub fn run() -> Result<(), Box<dyn Error>> {
    let kind = env::args().nth(1).unwrap_or_default();
    let mut lines = stdin().lines();
    let mut line = || lines.next().ok_or("Doorman starts this program by itself.");
    match kind.as_str() {
        "approve" => approve(&line()??, lines),
        "alert" => {
            println!("{}", alert::ask(&Alert::decode(&line()??).ok_or("Which app?")?)?);
            Ok(())
        }
        "notice" => Ok(alert::tell(&Alert::decode(&line()??).ok_or("Which program?")?)?),
        _ => Err("Doorman starts this program by itself.".into()),
    }
}

/// Shows Windows' own sign-in dialog, and writes what someone has entered. If that was wrong, the firewall answers with a number
/// of an error, and the dialog shows it and asks again.
fn approve(question: &str, mut answers: impl Iterator<Item = io::Result<String>>) -> Result<(), Box<dyn Error>> {
    let (ask, owner) = (Ask::decode(question), front::owner_with_keyboard()?);
    let wants_to = ask.question.list.as_ref().is_none_or(|list| has_read(owner, list));
    let text = ask.question.for_password(true)?;
    let mut last_error = ERROR_SUCCESS;
    loop {
        let sign_in = if wants_to { sign_in(owner, &text, last_error) } else { Ok(None) };
        println!(
            "{}",
            match sign_in {
                Ok(Some(sign_in)) => sign_in.encode(),
                Ok(None) => ask.reply(Ok(false)),
                Err(error) => ask.reply(Err(error.to_string())),
            }
        );
        let Some(line) = answers.next() else { return Ok(()) };
        last_error = line?.parse()?;
    }
}

/// Windows decides what it offers: a PIN, a fingerprint, a face or the password. It lists the administrators of this PC, and
/// starts with whoever uses it. None if someone cancels it.
fn sign_in(owner: HWND, text: &str, last_error: u32) -> io::Result<Option<SignIn>> {
    front::take_keyboard(owner); // the last dialog can have given it to somebody else
    front::lift_sign_in();
    let text = wide(text);
    let about = CREDUI_INFOW {
        cbSize: size_of::<CREDUI_INFOW>() as u32,
        hwndParent: owner,
        pszMessageText: text.as_ptr(),
        pszCaptionText: w!("Doorman"),
        hbmBanner: ptr::null_mut(),
    };
    let (mut package, mut entered, mut length) = (0, ptr::null_mut(), 0);
    // SAFETY: the texts end with a 0 and outlive the call. Windows hands over so many bytes, and takes them back once.
    unsafe {
        let (nothing, no_box) = (ptr::null(), ptr::null_mut());
        let result = CredUIPromptForWindowsCredentialsW(
            &about,
            last_error,
            &mut package,
            nothing,
            0,
            &mut entered,
            &mut length,
            no_box,
            CREDUIWIN_ENUMERATE_ADMINS,
        );
        match result {
            ERROR_SUCCESS => {}
            ERROR_CANCELLED => return Ok(None),
            error => return Err(io::Error::from_raw_os_error(error as i32)),
        }
        let bytes = slice::from_raw_parts_mut(entered.cast::<u8>(), length as usize);
        let sign_in = SignIn { package, credentials: bytes.to_vec() };
        bytes.fill(0);
        CoTaskMemFree(entered);
        Ok(Some(sign_in))
    }
}

/// These numbers are in `doorman.rc`.
const ICON: u16 = 1;
const LIST: u16 = 100;
const TEXT: i32 = 101;

/// Windows' own dialog has little room, so people read many changes here before. Says whether they want to go on.
fn has_read(owner: HWND, list: &str) -> bool {
    let list = wide(&list.replace('\n', "\r\n"));
    // SAFETY: the dialog is a part of this program. The text ends with a 0, and outlives the call.
    let answer = unsafe {
        let program = GetModuleHandleW(ptr::null());
        DialogBoxParamW(program, LIST as *const u16, owner, Some(on_message), list.as_ptr() as LPARAM)
    };
    answer == IDOK as isize
}

unsafe extern "system" fn on_message(dialog: HWND, message: u32, what: WPARAM, value: LPARAM) -> isize {
    // SAFETY: Windows calls this with the dialog, and with the text of `has_read` at first.
    unsafe {
        match (message, (what & 0xffff) as i32) {
            (WM_INITDIALOG, _) => {
                SetDlgItemTextW(dialog, TEXT, value as *const u16);
                let icon = LoadIconW(GetModuleHandleW(ptr::null()), ICON as *const u16);
                SendMessageW(dialog, WM_SETICON, ICON_SMALL as usize, icon as LPARAM);
                let text = GetDlgItem(dialog, TEXT);
                SetFocus(text); // so that the arrows scroll
                SendMessageW(text, EM_SETSEL, 0, 0);
                0
            }
            (WM_COMMAND, answer @ (IDOK | IDCANCEL)) => {
                EndDialog(dialog, answer as isize);
                1
            }
            _ => 0,
        }
    }
}
