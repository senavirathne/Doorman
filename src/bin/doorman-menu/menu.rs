use std::io;

use doorman::{Action, Answer, App, RECENT_SOCKET, Rule, Scope, recent_connections};
use objc2::rc::Retained;
use objc2::runtime::{NSObject, ProtocolObject, Sel};
use objc2::{AnyThread, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSImage, NSMenu, NSMenuDelegate, NSMenuItem, NSStatusBar,
    NSVariableStatusItemLength,
};
use objc2_foundation::{NSAppleScript, NSObjectProtocol, NSString};

/// Only root can replace this file. The folder with the link to it, /usr/local/bin, may belong to the user.
const DOORMAN: &str = "/Library/PrivilegedHelperTools/doorman";

/// Shows the icon. Never returns.
pub fn run() {
    let main_thread = MainThreadMarker::new().expect("main runs on the main thread");
    let controller = Controller::new(main_thread);
    let menu = NSMenu::new(main_thread);
    menu.setDelegate(Some(ProtocolObject::from_ref(&*controller)));

    let app = NSApplication::sharedApplication(main_thread);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory); // no icon in the Dock
    let status_item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
    let button = status_item.button(main_thread).expect("a status item has a button");
    button.setImage(symbol("door.left.hand.open", "Doorman").as_deref());
    status_item.setMenu(Some(&menu));
    app.run();
}

define_class!(
    // SAFETY: NSObject has no requirements for a subclass, and Controller doesn't implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    struct Controller;

    unsafe impl NSObjectProtocol for Controller {}

    unsafe impl NSMenuDelegate for Controller {
        /// Runs each time the menu opens. The list then stays as it is, so that nothing moves under the pointer.
        #[unsafe(method(menuNeedsUpdate:))]
        fn menu_needs_update(&self, menu: &NSMenu) {
            menu.removeAllItems();
            match recent_connections(RECENT_SOCKET) {
                Ok(recent) if recent.is_empty() => menu.addItem(&self.note("No connections yet")),
                Ok(recent) => recent.iter().for_each(|connection| menu.addItem(&self.connection(connection))),
                Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                    menu.addItem(&self.note("Only administrators can see the connections"));
                }
                Err(_) => menu.addItem(&self.note("Doorman is off")),
            }
        }
    }

    impl Controller {
        #[unsafe(method(addRule:))]
        fn add_rule(&self, item: &NSMenuItem) {
            let rule = item.representedObject().and_then(|rule| rule.downcast::<NSString>().ok());
            if let Some(Ok(rule)) = rule.map(|rule| rule.to_string().parse()) {
                add(&rule);
            }
        }
    }
);

impl Controller {
    fn new(main_thread: MainThreadMarker) -> Retained<Self> {
        // SAFETY: this is how an NSObject is created.
        unsafe { msg_send![Self::alloc(main_thread), init] }
    }

    /// An entry for a connection. Its submenu offers the answers that an alert would.
    fn connection(&self, connection: &Rule) -> Retained<NSMenuItem> {
        let Rule { action, app: App::At(app), destination } = connection else {
            return self.note(&connection.to_string());
        };
        let (icon, happened) = match action {
            Action::Allow => ("checkmark.circle", "Allowed"),
            Action::Block => ("xmark.octagon.fill", "Blocked"),
        };
        let host = &destination.host;
        let submenu = NSMenu::new(self.mtm());
        submenu.addItem(&self.note(&format!("{happened}: {app} to {destination}")));
        for action in [Action::Allow, Action::Block] {
            submenu.addItem(&NSMenuItem::separatorItem(self.mtm()));
            for (scope, whereto) in [(Scope::Host, host.to_string()), (Scope::Everything, "every address".into())] {
                if let Some(rule) = (Answer { action, scope }).rule(app, host) {
                    submenu.addItem(&self.choice(&format!("Always {action}, for {whereto}"), &rule));
                }
            }
        }
        let entry = self.note(&format!("{} – {host}", app.name()));
        entry.setImage(symbol(icon, happened).as_deref());
        entry.setSubmenu(Some(&submenu));
        entry
    }

    /// An item that adds a rule.
    fn choice(&self, title: &str, rule: &Rule) -> Retained<NSMenuItem> {
        let item = self.item(title, Some(sel!(addRule:)));
        // SAFETY: this object outlives the menu and implements `addRule:`, which expects a string.
        unsafe {
            item.setTarget(Some(self));
            item.setRepresentedObject(Some(&NSString::from_str(&rule.to_string())));
        }
        item
    }

    /// An item that does nothing. macOS greys it out, unless it has a submenu.
    fn note(&self, text: &str) -> Retained<NSMenuItem> {
        self.item(text, None)
    }

    fn item(&self, title: &str, action: Option<Sel>) -> Retained<NSMenuItem> {
        let (title, no_key) = (NSString::from_str(title), NSString::new());
        // SAFETY: `addRule:`, the only action here, takes the item as its argument.
        unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(self.mtm().alloc(), &title, action, &no_key) }
    }
}

/// One of the symbols that come with macOS.
fn symbol(name: &str, description: &str) -> Option<Retained<NSImage>> {
    let (name, description) = (NSString::from_str(name), NSString::from_str(description));
    NSImage::imageWithSystemSymbolName_accessibilityDescription(&name, Some(&description))
}

/// Has macOS ask for an administrator's password, so that an app can't allow itself. The dialog shows the
/// rule. Waits until it is closed. Error -128 means that the user cancelled.
fn add(rule: &Rule) {
    let Rule { action, app, destination } = rule;
    let [doorman, app, destination] = [DOORMAN, &app.to_string(), &destination.to_string()].map(applescript_text);
    let prompt = applescript_text(&format!("Doorman will add this rule:\n{rule}"));
    let source = format!(
        r#"try
            set command to quoted form of {doorman} & " {action} " & quoted form of {app} & " " & quoted form of {destination}
            do shell script command with prompt {prompt} with administrator privileges
        on error reason number code
            if code is not -128 then display alert "Doorman couldn't add the rule." message reason
        end try"#
    );
    let script = NSAppleScript::initWithSource(NSAppleScript::alloc(), &NSString::from_str(&source));
    // SAFETY: this runs on the main thread, and the script handles its errors itself.
    unsafe { script.expect("the source is text").executeAndReturnError(None) };
}

fn applescript_text(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', r"\\").replace('"', "\\\""))
}
