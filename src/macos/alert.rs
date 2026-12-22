//! The alert about a connection that no rule covers. CFUserNotification is the one dialog that a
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
use doorman::{Action, Answer, Connection, Destination, Scope, short_names};

const SECONDS_TO_ANSWER: f64 = 60.0;

/// Shows the alert and waits. None if nobody answers in time.
pub fn ask(connection: &Connection, started_by: &str) -> Option<Answer> {
    let name = connection.app.name();
    let host = Destination::of(connection).host;
    let choices = [
        (format!("Always, for {host}"), Scope::Host),
        ("Always, for every address".to_string(), Scope::Everything),
        ("For an hour, for every address".to_string(), Scope::Hour),
        ("Until it quits, for every address".to_string(), Scope::Quit),
        ("Until the Mac restarts, for every address".to_string(), Scope::Restart),
        ("Only this time".to_string(), Scope::Now),
    ];
    let started_by = match short_names(started_by) {
        names if names.is_empty() => String::new(),
        names => format!("\nStarted by {names}"),
    };
    let titles: Vec<CFString> = choices.iter().map(|(title, _)| CFString::new(title)).collect();

    // SAFETY: these are constants of the CoreFoundation framework.
    let key = |key: CFStringRef| unsafe { CFString::wrap_under_get_rule(key) };
    let text = |text: &str| CFString::new(text).as_CFType();
    let contents: CFDictionary<CFString, CFType> = unsafe {
        CFDictionary::from_CFType_pairs(&[
            (key(kCFUserNotificationAlertHeaderKey), text(&format!("Doorman: “{name}” wants to connect to {host}"))),
            (
                key(kCFUserNotificationAlertMessageKey),
                text(&format!("{}{started_by}\n\n{}", connection.app, connection.address)),
            ),
            // The default button answers to the Return key, so a stray key press must not let an app through.
            (key(kCFUserNotificationDefaultButtonTitleKey), text("Block")),
            (key(kCFUserNotificationAlternateButtonTitleKey), text("Allow")),
            (key(kCFUserNotificationPopUpTitlesKey), CFArray::from_CFTypes(&titles).as_CFType()),
            (key(kCFUserNotificationAlertTopMostKey), CFBoolean::true_value().as_CFType()),
        ])
    };

    let response = show(&contents)?;
    let action = match response & 0b11 {
        kCFUserNotificationDefaultResponse => Action::Block,
        kCFUserNotificationAlternateResponse => Action::Allow,
        _ => return None,
    };
    let (_, scope) = choices.get(response >> 24)?;
    Some(Answer { action, scope: *scope })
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

fn show(contents: &CFDictionary<CFString, CFType>) -> Option<usize> {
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
        let result = CFUserNotificationReceiveResponse(notification, 0.0, &mut response);
        CFRelease(notification.cast());
        (result == 0).then_some(response)
    }
}
