use std::cell::Cell;
use std::path::Path;

use doorman::{administrator_answer, administrator_script};
use objc2::{AnyThread, MainThreadMarker};
use objc2_foundation::{NSAppleScript, NSString};

thread_local! {
    static IS_ASKING: Cell<bool> = const { Cell::new(false) };
}

/// Runs the `doorman` command as root, once an administrator has agreed. If they cancel, nothing changes, and that is no
/// error. Someone can click something else while macOS asks, but there is only one question at a time.
pub fn run(purpose: &str, arguments: &[&str], main_thread: MainThreadMarker) -> Result<(), String> {
    if IS_ASKING.replace(true) {
        return Err("macOS still asks for the password for another change. Answer that first.".to_string());
    }
    let result = ask(purpose, arguments, main_thread);
    IS_ASKING.set(false);
    result
}

fn ask(purpose: &str, arguments: &[&str], _main_thread: MainThreadMarker) -> Result<(), String> {
    let source = NSString::from_str(&administrator_script(purpose, Path::new("/"), arguments));
    let script = NSAppleScript::initWithSource(NSAppleScript::alloc(), &source);
    // SAFETY: this is the main thread, and the script handles its errors itself.
    let result = unsafe { script.expect("the source is text").executeAndReturnError(None) };
    let result = result.stringValue().map(|result| result.to_string()).unwrap_or_default();
    administrator_answer(&result).map(drop)
}
