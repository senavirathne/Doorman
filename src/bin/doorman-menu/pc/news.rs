//! What happens outside of the windows: the firewall has news, somebody clicks a notification or changes the settings.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::time::Duration;
use std::{fs, io, mem, thread};

use doorman::{
    ACTIVITY_SOCKET, Dismissed, Moment, News, Notice, Profiles, Protection, Settings, Warning, Warnings, rules_path,
    user_folder,
};
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
use windows::Win32::Foundation::{HWND, LPARAM, WAIT_OBJECT_0, WPARAM};
use windows::Win32::Storage::FileSystem::{
    FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FindFirstChangeNotificationW,
    FindNextChangeNotification,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW};
use windows::Win32::System::Threading::{INFINITE, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::{HSTRING, Result, w};

use super::app::TIDINGS;

/// While the firewall is off.
const RETRY_INTERVAL: Duration = Duration::from_secs(3);
/// Windows shows notifications only for apps that it knows by a name.
const NAME: &str = "Doorman";
const PICTURE: &[u8] = include_bytes!("../../../../App/Windows/Doorman.png");

pub enum Tidings {
    /// Whether a profile is in use.
    Switched(bool),
    /// Whether Doorman can do all of its work.
    IsComplete(bool),
    /// Someone has clicked a notification, which leads to this page.
    Clicked(String),
    /// Someone has changed them, maybe with the command.
    Settings,
}

type Tell = Arc<dyn Fn(Tidings) + Send + Sync>;

/// Listens for as long as this program runs. The window gets a message each time.
pub fn listen(sender: Sender<Tidings>, window: HWND) {
    let window = window.0 as isize;
    let tell: Tell = Arc::new(move |tidings| {
        let _ = sender.send(tidings);
        // SAFETY: the window is there for as long as the program runs.
        let _ = unsafe { PostMessageW(Some(HWND(window as *mut _)), TIDINGS, WPARAM(0), LPARAM(0)) };
    });
    let for_firewall = tell.clone();
    thread::spawn(move || listen_to_firewall(&for_firewall));
    thread::spawn(move || watch_settings(&tell));
}

fn listen_to_firewall(tell: &Tell) {
    // SAFETY: this thread is the only one that uses what it gets from this.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let _ = introduce();
    let mut shown = HashMap::new();
    loop {
        tell(Tidings::IsComplete(true)); // the firewall says at first if it isn't
        let _ = News::watch(ACTIVITY_SOCKET, |news| {
            match &news {
                News::Switched(is_on) => tell(Tidings::Switched(*is_on)),
                News::Protection(protection) => tell(Tidings::IsComplete(*protection == Protection::Everything)),
                News::Warning(warning) if !is_wanted(warning) => return,
                _ => {}
            }
            let notice = news.notice(&Profiles::new(rules_path()), Moment::now());
            let _ = notice.map(|notice| show(notice, tell, &mut shown));
        });
        tell(Tidings::Switched(false)); // because the firewall has stopped
        thread::sleep(RETRY_INTERVAL);
    }
}

/// Whether the user wants to hear of it at once, and hasn't dismissed it.
fn is_wanted(warning: &Warning) -> bool {
    let folder = user_folder();
    let is_open = !Dismissed::new(&folder).leave_out(vec![warning.clone()]).is_empty();
    Settings::load(&folder).warnings == Warnings::Notify && is_open
}

/// Shows a notification. Windows says when someone clicks it for as long as `shown` has it. A new one about the same page takes
/// the place of the one before.
fn show(
    Notice { address, title, text }: Notice,
    tell: &Tell,
    shown: &mut HashMap<String, ToastNotification>,
) -> Result<()> {
    let [title, text] = [title, text].map(|text| text.replace('&', "&amp;").replace('<', "&lt;"));
    let document = XmlDocument::new()?;
    document.LoadXml(&HSTRING::from(format!(
        "<toast><visual><binding template=\"ToastGeneric\"><text>{title}</text><text>{text}</text></binding></visual></toast>"
    )))?;
    let notification = ToastNotification::CreateToastNotification(&document)?;
    let number = shown.len() + 1;
    let (tell, page) = (tell.clone(), address.clone());
    notification.Activated(&TypedEventHandler::new(move |_, _| {
        tell(Tidings::Clicked(page.clone()));
        Ok(())
    }))?;
    let tag = match shown.get(&address) {
        Some(last) => last.Tag()?,
        None => HSTRING::from(number.to_string()),
    };
    notification.SetTag(&tag)?;
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(NAME))?.Show(&notification)?;
    shown.insert(address, notification);
    Ok(())
}

/// Tells Windows the name and the picture for the notifications.
fn introduce() -> io::Result<()> {
    let picture = user_folder().join("Doorman.png");
    fs::create_dir_all(user_folder())?;
    fs::write(&picture, PICTURE)?;
    let picture = picture.display().to_string();
    for (what, value) in [(w!("DisplayName"), NAME), (w!("IconUri"), &picture)] {
        let value: Vec<u16> = value.encode_utf16().chain([0]).collect();
        let (place, size) = (w!(r"Software\Classes\AppUserModelId\Doorman"), size_of_val(value.as_slice()) as u32);
        // SAFETY: the texts end with a 0, and the value has the stated size.
        let result =
            unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, place, what, REG_SZ.0, Some(value.as_ptr().cast()), size) };
        result.ok()?;
    }
    Ok(())
}

/// Windows says when something in the folder changes, so nothing happens until then.
fn watch_settings(tell: &Tell) {
    let folder = user_folder();
    let _ = fs::create_dir_all(&folder);
    let what = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE;
    let mut last = Settings::last_change(&folder);
    // SAFETY: the text outlives the call, and only this thread has the handle.
    unsafe {
        let Ok(change) = FindFirstChangeNotificationW(&HSTRING::from(folder.as_path()), false, what) else { return };
        while WaitForSingleObject(change, INFINITE) == WAIT_OBJECT_0 {
            let latest = Settings::last_change(&folder);
            if mem::replace(&mut last, latest) != latest {
                tell(Tidings::Settings);
            }
            if FindNextChangeNotification(change).is_err() {
                return;
            }
        }
    }
}
