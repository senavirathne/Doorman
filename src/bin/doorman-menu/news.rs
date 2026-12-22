//! Shows a notification about apps that Doorman blocks although nobody has decided about them.

use std::thread;
use std::time::Duration;

use block2::RcBlock;
use doorman::{ACTIVITY_SOCKET, AppPath, BlockedApps, Profiles, RULES};
use objc2::runtime::Bool;
use objc2_foundation::{NSBundle, NSError, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNMutableNotificationContent, UNNotificationRequest, UNUserNotificationCenter,
};

/// While the firewall is off.
const RETRY_INTERVAL: Duration = Duration::from_secs(10);

/// Listens to the firewall for as long as this app runs. Does nothing if someone runs just the program, because
/// macOS has notifications only for apps. Says whether it listens.
pub fn listen() -> bool {
    let is_app = NSBundle::mainBundle().bundleIdentifier().is_some();
    if is_app {
        thread::spawn(|| {
            loop {
                let _ = BlockedApps::watch(ACTIVITY_SOCKET, show);
                thread::sleep(RETRY_INTERVAL);
            }
        });
    }
    is_app
}

/// The first time, macOS asks for the permission. It remembers the answer.
fn show(apps: BlockedApps) {
    let show = RcBlock::new(move |is_allowed: Bool, _: *mut NSError| {
        if is_allowed.as_bool()
            && let [first, ..] = &apps.0[..]
        {
            post(&apps, first);
        }
    });
    let center = UNUserNotificationCenter::currentNotificationCenter();
    center.requestAuthorizationWithOptions_completionHandler(UNAuthorizationOptions::Alert, &show);
}

/// A click on the notification leads to its identifier, which is the first app.
fn post(apps: &BlockedApps, first: &AppPath) {
    let Ok(profile) = Profiles::new(RULES).current() else { return };
    let content = UNMutableNotificationContent::new();
    content.setTitle(&NSString::from_str(&apps.title()));
    content.setBody(&NSString::from_str(&apps.text(&profile)));
    let identifier = NSString::from_str(first.as_str());
    let request = UNNotificationRequest::requestWithIdentifier_content_trigger(&identifier, &content, None);
    UNUserNotificationCenter::currentNotificationCenter().addNotificationRequest_withCompletionHandler(&request, None);
}
