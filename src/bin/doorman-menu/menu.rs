use std::cell::OnceCell;
use std::io;

use block2::DynBlock;
use doorman::{
    ACTIVITY_SOCKET, Action, Activity, Answer, App, LimitUse, Moment, Period, Profile, Profiles, RULES,
    RecentConnection, Rule, Scope, short_names, size,
};
use objc2::rc::Retained;
use objc2::runtime::{NSObject, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAlert, NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate, NSControlStateValueOn, NSImage,
    NSMenu, NSMenuDelegate, NSMenuItem, NSStatusBar, NSVariableStatusItemLength,
};
use objc2_foundation::{NSObjectNSThreadPerformAdditions, NSObjectProtocol, NSString, ns_string};
use objc2_user_notifications::{
    UNNotification, UNNotificationPresentationOptions, UNNotificationResponse, UNUserNotificationCenter,
    UNUserNotificationCenterDelegate,
};

use super::window::Window;
use super::{administrator, news};

/// Shows the icon. Never returns.
pub fn run() {
    let main_thread = MainThreadMarker::new().expect("main runs on the main thread");
    let controller = Controller::new(main_thread);
    let menu = NSMenu::new(main_thread);
    menu.setDelegate(Some(ProtocolObject::from_ref(&*controller)));

    let app = NSApplication::sharedApplication(main_thread);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory); // no icon in the Dock
    app.setDelegate(Some(ProtocolObject::from_ref(&*controller)));
    app.setMainMenu(Some(&shortcuts(main_thread)));
    let status_item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
    let button = status_item.button(main_thread).expect("a status item has a button");
    button.setImage(symbol("door.left.hand.open", "Doorman").as_deref());
    status_item.setMenu(Some(&menu));
    if news::listen() {
        let center = UNUserNotificationCenter::currentNotificationCenter();
        center.setDelegate(Some(ProtocolObject::from_ref(&*controller)));
    }
    app.run();
}

/// A menu that nobody sees, because the app has no icon in the Dock. The window's shortcuts come from it.
fn shortcuts(main_thread: MainThreadMarker) -> Retained<NSMenu> {
    let edit = NSMenu::new(main_thread);
    for (title, method, key) in [
        ("Undo", sel!(undo:), "z"),
        ("Cut", sel!(cut:), "x"),
        ("Copy", sel!(copy:), "c"),
        ("Paste", sel!(paste:), "v"),
        ("Select All", sel!(selectAll:), "a"),
        ("Close", sel!(performClose:), "w"),
    ] {
        // SAFETY: these methods of AppKit take the item as their argument.
        unsafe {
            edit.addItemWithTitle_action_keyEquivalent(
                &NSString::from_str(title),
                Some(method),
                &NSString::from_str(key),
            );
        }
    }
    let menu = NSMenu::new(main_thread);
    let item = NSMenuItem::new(main_thread);
    item.setSubmenu(Some(&edit));
    menu.addItem(&item);
    menu
}

define_class!(
    // SAFETY: NSObject has no requirements for a subclass, and Controller doesn't implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = OnceCell<Window>]
    struct Controller;

    unsafe impl NSObjectProtocol for Controller {}

    unsafe impl NSMenuDelegate for Controller {
        /// Runs each time the menu opens. The list then stays as it is, so that nothing moves under the pointer.
        #[unsafe(method(menuNeedsUpdate:))]
        fn menu_needs_update(&self, menu: &NSMenu) {
            menu.removeAllItems();
            menu.addItem(&self.profiles());
            let activity = match Activity::read(ACTIVITY_SOCKET) {
                Ok(activity) => activity,
                Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                    return menu.addItem(&self.note("Only administrators can see the connections"));
                }
                Err(_) => return menu.addItem(&self.note("Doorman is off")),
            };
            menu.addItem(&self.item(&data_use(&activity), sel!(showDataUse:)));
            menu.addItem(&NSMenuItem::separatorItem(self.mtm()));
            if activity.recent.is_empty() {
                menu.addItem(&self.note("No connections yet"));
            }
            activity.recent.iter().for_each(|connection| menu.addItem(&self.connection(connection)));
        }
    }

    unsafe impl NSApplicationDelegate for Controller {
        /// Someone has opened the app although it runs already.
        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn reopen(&self, _: &NSApplication, _: bool) -> bool {
            self.show_window("");
            false
        }
    }

    unsafe impl UNUserNotificationCenterDelegate for Controller {
        /// Shows notifications also while Doorman is the app in front. Otherwise macOS keeps them back.
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn present_notification(
            &self,
            _: &UNUserNotificationCenter,
            _: &UNNotification,
            present: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            present.call((UNNotificationPresentationOptions::Banner | UNNotificationPresentationOptions::List,));
        }

        /// Someone has clicked a notification.
        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn open_notification(&self, _: &UNUserNotificationCenter, response: &UNNotificationResponse, done: &DynBlock<dyn Fn()>) {
            let app = response.notification().request().identifier();
            // SAFETY: the method takes a string. macOS doesn't promise that this is the main thread.
            unsafe { self.performSelectorOnMainThread_withObject_waitUntilDone(sel!(showApp:), Some(&app), false) };
            done.call(());
        }
    }

    impl Controller {
        #[unsafe(method(showApp:))]
        fn show_app(&self, app: &NSString) {
            let app = form_urlencoded::Serializer::new(String::new()).append_pair("app", &app.to_string()).finish();
            self.show_window(&format!("?{app}#clicked"));
        }

        #[unsafe(method(addRule:))]
        fn add_rule(&self, item: &NSMenuItem) {
            let rule = item.representedObject().and_then(|rule| rule.downcast::<NSString>().ok());
            if let Some(Ok(rule)) = rule.map(|rule| rule.to_string().parse::<Rule>()) {
                let words = rule.words();
                let words: Vec<&str> = words.iter().map(String::as_str).collect();
                self.change(&format!("Doorman will add this rule:\n{rule}"), &words);
            }
        }

        /// The item's title is the profile's name.
        #[unsafe(method(useProfile:))]
        fn use_profile(&self, item: &NSMenuItem) {
            let name = item.title().to_string();
            self.change(&format!("Doorman will use the profile {name}."), &["profile", &name]);
        }

        #[unsafe(method(editProfiles:))]
        fn edit_profiles(&self, _: &NSMenuItem) {
            self.show_window("");
        }

        #[unsafe(method(showDataUse:))]
        fn show_data_use(&self, _: &NSMenuItem) {
            self.show_window("?data");
        }
    }
);

impl Controller {
    fn new(main_thread: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(main_thread).set_ivars(OnceCell::new());
        // SAFETY: this is how an NSObject is created.
        unsafe { msg_send![super(this), init] }
    }

    fn show_window(&self, address: &str) {
        self.ivars().get_or_init(|| Window::new(self.mtm())).show(address);
    }

    fn change(&self, purpose: &str, arguments: &[&str]) {
        if let Err(problem) = administrator::run(purpose, arguments, self.mtm()) {
            let alert = NSAlert::new(self.mtm());
            alert.setMessageText(ns_string!("Doorman couldn’t make this change."));
            alert.setInformativeText(&NSString::from_str(&problem));
            alert.runModal();
        }
    }

    /// The profile in use, with the others in its submenu.
    fn profiles(&self) -> Retained<NSMenuItem> {
        let profiles = match Profiles::new(RULES).list() {
            Ok(profiles) => profiles,
            Err(problem) => return self.note(&problem.to_string()),
        };
        let submenu = NSMenu::new(self.mtm());
        let entry = self.note("Profile");
        for Profile { name, is_in_use, .. } in profiles {
            let item = self.item(&name.to_string(), sel!(useProfile:));
            if is_in_use {
                item.setState(NSControlStateValueOn);
                entry.setTitle(&NSString::from_str(&format!("Profile: {name}")));
            }
            submenu.addItem(&item);
        }
        submenu.addItem(&NSMenuItem::separatorItem(self.mtm()));
        submenu.addItem(&self.item("Edit Profiles…", sel!(editProfiles:)));
        entry.setSubmenu(Some(&submenu));
        entry
    }

    /// An entry for a connection. Its submenu offers the answers that an alert would.
    fn connection(&self, connection: &RecentConnection) -> Retained<NSMenuItem> {
        let RecentConnection { rule: Rule { action, app: App::At(app), destination, .. }, started_by } = connection
        else {
            return self.note(&connection.to_string());
        };
        let (icon, happened) = match action {
            Action::Allow => ("checkmark.circle", "Allowed"),
            Action::Block => ("xmark.octagon.fill", "Blocked"),
        };
        let host = &destination.host;
        let submenu = NSMenu::new(self.mtm());
        submenu.addItem(&self.note(&format!("{happened}: {app} to {destination}")));
        if !started_by.is_empty() {
            submenu.addItem(&self.note(&format!("Started by {}", short_names(started_by))));
        }
        for action in [Action::Allow, Action::Block] {
            submenu.addItem(&NSMenuItem::separatorItem(self.mtm()));
            let answer = |title: &str, scope| {
                let item = self.item(title, sel!(addRule:));
                let rule = Answer { action, scope }.rule(app, host, Moment::now()).map(|rule| rule.to_string());
                // SAFETY: `addRule:` expects a string.
                unsafe {
                    item.setRepresentedObject(rule.map(|rule| NSString::from_str(&rule)).as_deref().map(AsRef::as_ref))
                };
                item
            };
            submenu.addItem(&answer(&format!("Always {action}, for {host}"), Scope::Host));
            submenu.addItem(&answer(&format!("Always {action}, for every address"), Scope::Everything));
            let for_a_while = NSMenu::new(self.mtm());
            for_a_while.addItem(&answer("An Hour", Scope::Hour));
            for_a_while.addItem(&answer("Until It Quits", Scope::Quit));
            for_a_while.addItem(&answer("Until the Mac Restarts", Scope::Restart));
            let verb = if action == Action::Allow { "Allow" } else { "Block" };
            let entry = self.note(&format!("{verb} for a While"));
            entry.setSubmenu(Some(&for_a_while));
            submenu.addItem(&entry);
        }
        let entry = self.note(&format!("{} – {host}", app.name()));
        entry.setImage(symbol(icon, happened).as_deref());
        entry.setSubmenu(Some(&submenu));
        entry
    }

    /// An item that does nothing. macOS greys it out, unless it has a submenu.
    fn note(&self, text: &str) -> Retained<NSMenuItem> {
        let item = NSMenuItem::new(self.mtm());
        item.setTitle(&NSString::from_str(text));
        item
    }

    /// An item that calls one of this object's methods.
    fn item(&self, title: &str, method: Sel) -> Retained<NSMenuItem> {
        let item = self.note(title);
        // SAFETY: this object outlives the menu, and each of its methods takes the item that calls it.
        unsafe {
            item.setTarget(Some(self));
            item.setAction(Some(method));
        }
        item
    }
}

fn data_use(activity: &Activity) -> String {
    let Some(LimitUse { used, limit }) = &activity.limit else {
        return format!("{} Used Today", size(activity.data.iter().map(|data| data.today).sum()));
    };
    let period = if limit.period == Period::Day { "Today" } else { "This Month" };
    format!("{} of {} Used {period}", size(*used), size(limit.bytes))
}

/// One of the symbols that come with macOS.
fn symbol(name: &str, description: &str) -> Option<Retained<NSImage>> {
    let (name, description) = (NSString::from_str(name), NSString::from_str(description));
    NSImage::imageWithSystemSymbolName_accessibilityDescription(&name, Some(&description))
}
