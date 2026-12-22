//! Questions and notices for whoever is at the Mac. CFUserNotification is the one dialog that a
//! daemon can show: macOS draws it for whoever is logged in.

#![allow(non_upper_case_globals)] // Apple's constants

use std::ptr;

use core_foundation::array::CFArray;
use core_foundation::base::{CFType, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::CFDictionary;
use core_foundation::string::CFString;
use core_foundation_sys::base::CFRelease;
use core_foundation_sys::string::CFStringRef;
use core_foundation_sys::user_notification::*;
use doorman::{Action, Answer, AppPath, Connection, Destination, Origin, Scope, Signer, short_names};

const SECONDS_TO_ANSWER: f64 = 60.0;
/// How often it looks whether the question is settled.
const SECONDS_BETWEEN_LOOKS: f64 = 0.5;

/// Asks about a connection that no rule covers. None if nobody answers in time, or once the question is settled.
pub fn ask(connection: &Connection, origin: &Origin, is_settled: &dyn Fn() -> bool) -> Option<Answer> {
    let host = Destination::of(connection).host;
    let choices = [
        (format!("Always, for {host}"), Scope::Host),
        ("Always, for every address".to_string(), Scope::Everything),
        ("For an hour, for every address".to_string(), Scope::Hour),
        ("Until it quits, for every address".to_string(), Scope::Quit),
        ("Until the Mac restarts, for every address".to_string(), Scope::Restart),
        ("Only this time".to_string(), Scope::Now),
    ];
    let title = format!("Doorman: “{}” wants to connect to {host}", connection.app.name());
    let mut text = connection.app.to_string();
    if !origin.started_by.is_empty() {
        text += &format!("\nStarted by {}", short_names(&origin.started_by));
    }
    text += &format!("\nSigned by {}\n\n{}", origin.signer, connection.address);
    let titles = choices.each_ref().map(|(title, _)| title.as_str());
    let (action, choice) = ask_person(&title, &text, &titles, is_settled)?;
    Some(Answer { action, scope: choices.get(choice)?.1 })
}

/// Asks whether an app may use its rules although somebody else has signed it now.
pub fn ask_about_signer(app: &AppPath, expected: &Signer, found: &Signer) -> Option<Action> {
    let title = format!("Doorman: “{}” is from somebody else now", app.name());
    let text = format!(
        "{app}\nIt was signed by {expected}, and now by {found}.\n\nAnother program may have taken its place. If you \
         allow it, it can use the rules for the old one."
    );
    ask_person(&title, &text, &[], &|| false).map(|(action, _)| action)
}

/// Shows a question and waits. Returns the answer and the position of the choice, or None if nobody answers.
fn ask_person(title: &str, text: &str, choices: &[&str], is_settled: &dyn Fn() -> bool) -> Option<(Action, usize)> {
    let choices: Vec<CFString> = choices.iter().map(|title| CFString::new(title)).collect();
    let string = |text: &str| CFString::new(text).as_CFType();
    // SAFETY: these are constants of the CoreFoundation framework.
    let key = |key: CFStringRef| unsafe { CFString::wrap_under_get_rule(key) };
    let mut contents = vec![
        (key(unsafe { kCFUserNotificationAlertHeaderKey }), string(title)),
        (key(unsafe { kCFUserNotificationAlertMessageKey }), string(text)),
        // The default button answers to the Return key, so a stray key press must not let an app through.
        (key(unsafe { kCFUserNotificationDefaultButtonTitleKey }), string("Block")),
        (key(unsafe { kCFUserNotificationAlternateButtonTitleKey }), string("Allow")),
        (key(unsafe { kCFUserNotificationAlertTopMostKey }), CFBoolean::true_value().as_CFType()),
    ];
    if !choices.is_empty() {
        let titles = CFArray::from_CFTypes(&choices).as_CFType();
        contents.push((key(unsafe { kCFUserNotificationPopUpTitlesKey }), titles));
    }
    let response = show(&CFDictionary::from_CFType_pairs(&contents), is_settled)?;
    let action = match response & 0b11 {
        kCFUserNotificationDefaultResponse => Action::Block,
        kCFUserNotificationAlternateResponse => Action::Allow,
        _ => return None,
    };
    Some((action, response >> 24))
}

/// Shows a notice that stays until someone closes it. Doesn't wait for that.
pub fn tell(title: &str, text: &str) {
    let (title, text, button) = (CFString::new(title), CFString::new(text), CFString::new("OK"));
    // SAFETY: the strings outlive the call, and it accepts null for what is left out.
    let error = unsafe {
        CFUserNotificationDisplayNotice(
            0.0,
            kCFUserNotificationCautionAlertLevel,
            ptr::null(),
            ptr::null(),
            ptr::null(),
            title.as_concrete_TypeRef(),
            text.as_concrete_TypeRef(),
            button.as_concrete_TypeRef(),
        )
    };
    if error != 0 {
        super::log(&format!("can't show a notice: error {error}"));
    }
}

fn show(contents: &CFDictionary<CFString, CFType>, is_settled: &dyn Fn() -> bool) -> Option<usize> {
    let mut error = 0;
    let mut response = 0;
    // SAFETY: the dictionary outlives the notification, which is released once.
    unsafe {
        let notification = CFUserNotificationCreate(
            ptr::null(),
            SECONDS_TO_ANSWER,
            kCFUserNotificationPlainAlertLevel,
            &mut error,
            contents.as_concrete_TypeRef(),
        );
        if notification.is_null() {
            super::log(&format!("can't show an alert: error {error}"));
            return None;
        }
        // It isn't 0 while nobody has answered. When the time is up, that counts as an answer too.
        while CFUserNotificationReceiveResponse(notification, SECONDS_BETWEEN_LOOKS, &mut response) != 0 {
            if is_settled() {
                CFUserNotificationCancel(notification);
                response = kCFUserNotificationCancelResponse;
                break;
            }
        }
        CFRelease(notification.cast());
        Some(response)
    }
}
