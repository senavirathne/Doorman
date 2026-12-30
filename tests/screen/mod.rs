//! What a person does at the screen of a PC: looks for something by its name, clicks and types. Windows tells screen readers what
//! is there, and this asks the same way.

use std::mem;
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationTogglePattern, ToggleState_On, TreeScope_Children,
    TreeScope_Descendants, UIA_TogglePatternId,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE,
    MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEINPUT, SendInput, VIRTUAL_KEY, VK_RETURN,
};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetForegroundWindow, SetCursorPos};
use windows::core::{HSTRING, Interface, PCWSTR};

const PATIENCE: Duration = Duration::from_secs(30);
/// The class of Windows' own dialog to sign in.
const SIGN_IN: &str = "Credential Dialog Xaml Host";

pub struct Screen {
    automation: IUIAutomation,
}

/// Something in one of Doorman's windows.
#[derive(Clone, Debug)]
pub struct Thing {
    pub name: String,
    /// Whether it is on. None if it is no switch.
    pub is_on: Option<bool>,
    middle: POINT,
}

impl Screen {
    pub fn new() -> Self {
        // SAFETY: the thread of the test keeps this to itself.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            Self { automation: CoCreateInstance(&CUIAutomation, None, CLSCTX_ALL).unwrap() }
        }
    }

    /// All that is visible in Doorman's windows.
    pub fn things(&self) -> Vec<Thing> {
        // SAFETY: Windows answers for windows that have just gone too.
        unsafe {
            let all = self.automation.CreateTrueCondition().unwrap();
            let Ok(windows) =
                self.automation.GetRootElement().and_then(|screen| screen.FindAll(TreeScope_Children, &all))
            else {
                return Vec::new();
            };
            let windows = (0..windows.Length().unwrap_or_default()).filter_map(|at| windows.GetElement(at).ok());
            let own = windows.filter(|window| window.CurrentClassName().is_ok_and(|class| class == "Doorman"));
            let parts = own.filter_map(|window| window.FindAll(TreeScope_Descendants, &all).ok());
            let parts = parts.flat_map(|parts| {
                (0..parts.Length().unwrap_or_default()).filter_map(move |at| parts.GetElement(at).ok())
            });
            parts.filter_map(|part| thing(&part)).collect()
        }
    }

    /// Waits until there is one that fits.
    pub fn wait_for(&self, what: &str, is_it: impl Fn(&Thing) -> bool) -> Thing {
        let end = Instant::now() + PATIENCE;
        loop {
            let things = self.things();
            if let Some(thing) = things.iter().find(|thing| is_it(thing)) {
                return thing.clone();
            }
            let names: Vec<&str> = things.iter().map(|thing| thing.name.as_str()).collect();
            assert!(Instant::now() < end, "there is no {what}, but {names:?}");
            thread::sleep(Duration::from_millis(200));
        }
    }

    pub fn text(&self, text: &str) -> Thing {
        self.wait_for(text, |thing| thing.name.contains(text))
    }

    /// Waits until the switch with this name is on or off.
    pub fn switch(&self, name: &str, is_on: bool) -> Thing {
        self.wait_for(&format!("{name} that is on: {is_on}"), |it| it.name == name && it.is_on == Some(is_on))
    }

    pub fn click(&self, thing: &Thing) {
        // SAFETY: the pointer goes to a place on the screen.
        unsafe { SetCursorPos(thing.middle.x, thing.middle.y).unwrap() };
        thread::sleep(Duration::from_millis(200));
        let button = |flags| INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags: flags, ..Default::default() } },
        };
        send(&[button(MOUSEEVENTF_LEFTDOWN), button(MOUSEEVENTF_LEFTUP)]);
    }

    /// Waits for Windows' own dialog, and enters this there.
    pub fn sign_in(&self, password: &str) {
        let dialog = wait_until("the dialog to sign in", || {
            // SAFETY: the text ends with a 0.
            let dialog = unsafe { FindWindowW(&HSTRING::from(SIGN_IN), PCWSTR::null()) }.ok()?;
            // SAFETY: this only returns a window.
            (unsafe { GetForegroundWindow() } == dialog).then_some(dialog)
        });
        thread::sleep(Duration::from_secs(1)); // until its field has the keyboard
        type_text(password);
        press(VK_RETURN);
        // SAFETY: the text ends with a 0.
        let present = || unsafe { FindWindowW(&HSTRING::from(SIGN_IN), PCWSTR::null()) }.unwrap_or_default();
        wait_until("the dialog to go", || (present() != dialog).then_some(()));
    }
}

/// Such as while someone has to approve something.
pub fn is_asked_to_sign_in() -> bool {
    // SAFETY: the text ends with a 0.
    unsafe { FindWindowW(&HSTRING::from(SIGN_IN), PCWSTR::null()) }.is_ok_and(|dialog| dialog != HWND::default())
}

/// None for what has no name, or isn't visible.
fn thing(part: &IUIAutomationElement) -> Option<Thing> {
    // SAFETY: if it is gone by now, Windows says so.
    unsafe {
        let name = part.CurrentName().ok()?.to_string();
        let RECT { left, top, right, bottom } = part.CurrentBoundingRectangle().ok()?;
        let is_visible = !part.CurrentIsOffscreen().ok()?.as_bool() && right > left && bottom > top;
        let switch = part.GetCurrentPattern(UIA_TogglePatternId).ok();
        let switch = switch.and_then(|it| it.cast::<IUIAutomationTogglePattern>().ok());
        let is_on = switch.and_then(|it| it.CurrentToggleState().ok()).map(|state| state == ToggleState_On);
        let middle = POINT { x: i32::midpoint(left, right), y: i32::midpoint(top, bottom) };
        (is_visible && !name.is_empty()).then_some(Thing { name, is_on, middle })
    }
}

fn wait_until<T>(what: &str, look: impl Fn() -> Option<T>) -> T {
    let end = Instant::now() + PATIENCE;
    loop {
        if let Some(found) = look() {
            return found;
        }
        assert!(Instant::now() < end, "still waiting for {what}");
        thread::sleep(Duration::from_millis(100));
    }
}

pub fn type_text(text: &str) {
    for letter in text.encode_utf16() {
        let key = |flags| key(VIRTUAL_KEY::default(), letter, KEYEVENTF_UNICODE | flags);
        send(&[key(KEYBD_EVENT_FLAGS::default()), key(KEYEVENTF_KEYUP)]);
    }
}

pub fn press(code: VIRTUAL_KEY) {
    send(&[key(code, 0, KEYBD_EVENT_FLAGS::default()), key(code, 0, KEYEVENTF_KEYUP)]);
}

fn key(code: VIRTUAL_KEY, letter: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    let ki = KEYBDINPUT { wVk: code, wScan: letter, dwFlags: flags, ..Default::default() };
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki } }
}

fn send(inputs: &[INPUT]) {
    // SAFETY: each has the stated size.
    let sent = unsafe { SendInput(inputs, mem::size_of::<INPUT>() as i32) };
    assert_eq!(sent as usize, inputs.len(), "Windows hasn't taken the click or the key");
    thread::sleep(Duration::from_millis(30));
}
