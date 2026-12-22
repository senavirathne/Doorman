use std::path::Path;

use doorman::{administrator_answer, administrator_script};
use objc2::{AnyThread, MainThreadMarker};
use objc2_foundation::{NSAppleScript, NSString};

/// Runs the `doorman` command as root, once an administrator has agreed. If they cancel, nothing changes, and that is no
/// error.
pub fn run(purpose: &str, arguments: &[&str], _main_thread: MainThreadMarker) -> Result<(), String> {
    let source = NSString::from_str(&administrator_script(purpose, Path::new("/"), arguments));
    let script = NSAppleScript::initWithSource(NSAppleScript::alloc(), &source);
    // SAFETY: this is the main thread, and the script handles its errors itself.
    let result = unsafe { script.expect("the source is text").executeAndReturnError(None) };
    let result = result.stringValue().map(|result| result.to_string()).unwrap_or_default();
    administrator_answer(&result).map(drop)
}
