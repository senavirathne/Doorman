use std::time::Duration;

use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW, PostQuitMessage,
    QS_ALLINPUT, TranslateMessage, WM_QUIT,
};

/// How the app goes on while it waits for something slow: it waits for an event for so long, and says whether there was one.
pub fn handle_event(patience: Duration) -> bool {
    let mut message = MSG::default();
    // SAFETY: this is the thread of the windows.
    unsafe {
        let mut next = || PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool();
        if !next() {
            MsgWaitForMultipleObjectsEx(None, patience.as_millis() as u32, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            if !next() {
                return false;
            }
        }
        if message.message == WM_QUIT {
            PostQuitMessage(0); // for whoever waits for the end
            return false;
        }
        let _ = TranslateMessage(&message);
        DispatchMessageW(&message);
    }
    true
}
