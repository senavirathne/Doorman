//! Shows a notification about what Doorman blocks although nobody has just decided that.

use std::thread;
use std::time::Duration;

use block2::RcBlock;
use doorman::{
    ACTIVITY_SOCKET, App, BlockedApps, Dismissed, Moment, News, Paused, Profiles, RULES, Rule, Settings, Warning,
    Warnings, user_folder,
};
use objc2::runtime::Bool;
use objc2_foundation::{NSBundle, NSError, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNMutableNotificationContent, UNNotificationRequest, UNUserNotificationCenter,
};

/// The part of the window with what an AI has changed.
const AI_CHANGES: &str = "?terminal#changes";
const PRIVACY: &str = "?privacy";
/// While the firewall is off.
const RETRY_INTERVAL: Duration = Duration::from_secs(3);

/// Listens to the firewall for as long as this app runs, and shows whether a profile is in use. Does nothing if someone
/// runs just the program, because macOS has notifications only for apps. Says whether it listens.
pub fn listen(show_state: impl Fn(bool) + Send + 'static) -> bool {
    let is_app = NSBundle::mainBundle().bundleIdentifier().is_some();
    if is_app {
        thread::spawn(move || {
            loop {
                let _ = News::watch(ACTIVITY_SOCKET, |news| match news {
                    News::Switched(is_on) => show_state(is_on),
                    News::Warning(warning) if !is_wanted(&warning) => {}
                    news => show(news),
                });
                show_state(false); // because the firewall has stopped
                thread::sleep(RETRY_INTERVAL);
            }
        });
    }
    is_app
}

/// Whether the user wants to hear of it at once, and hasn't dismissed it.
fn is_wanted(warning: &Warning) -> bool {
    let folder = user_folder();
    let is_open = !Dismissed::new(&folder).leave_out(vec![warning.clone()]).is_empty();
    Settings::load(&folder).warnings == Warnings::Notify && is_open
}

/// The first time, macOS asks for the permission. It remembers the answer.
fn show(news: News) {
    let show = RcBlock::new(move |is_allowed: Bool, _: *mut NSError| {
        if is_allowed.as_bool() {
            post(&news);
        }
    });
    let center = UNUserNotificationCenter::currentNotificationCenter();
    center.requestAuthorizationWithOptions_completionHandler(UNAuthorizationOptions::Alert, &show);
}

/// A click on the notification leads to its identifier, which is an app or the address of a page.
fn post(news: &News) {
    let (app, title, text) = match news {
        News::Switched(_) => return,
        News::Blocked(apps @ BlockedApps(list)) => {
            let (Some(first), Ok(profile)) = (list.first(), Profiles::new(RULES).current()) else { return };
            (first.to_string(), apps.title(), apps.text(&profile))
        }
        News::Paused(paused @ Paused(Rule { app: App::At(app), .. })) => {
            (app.to_string(), paused.title(), paused.text())
        }
        News::Paused(paused) => (String::new(), paused.title(), paused.text()),
        News::LimitEnded(ended) => (String::new(), ended.title(), ended.text()),
        News::ByAi(changes) => (AI_CHANGES.to_string(), changes.title(), changes.text()),
        News::Warning(warning) => (PRIVACY.to_string(), warning.title(), warning.text.clone()),
        News::Scheduled(switch) => ("?schedule".to_string(), switch.title(), switch.text(Moment::now())),
        News::Log(notice) => ("?settings#log".to_string(), notice.title(), notice.text(Moment::now())),
    };
    let content = UNMutableNotificationContent::new();
    content.setTitle(&NSString::from_str(&title));
    content.setBody(&NSString::from_str(&text));
    let identifier = NSString::from_str(&app);
    let request = UNNotificationRequest::requestWithIdentifier_content_trigger(&identifier, &content, None);
    UNUserNotificationCenter::currentNotificationCenter().addNotificationRequest_withCompletionHandler(&request, None);
}
