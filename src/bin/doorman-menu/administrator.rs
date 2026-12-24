use std::path::Path;

use doorman::{administrator_answer, administrator_script};
use objc2::{AnyThread, MainThreadMarker};
use objc2_foundation::{NSAppleScript, NSString};

/// Runs the `doorman` command as root, once an administrator has agreed. Returns false if they cancel, so that nothing
/// changes.
pub fn run(purpose: &str, arguments: &[&str], _main_thread: MainThreadMarker) -> Result<bool, String> {
    let source = NSString::from_str(&administrator_script(purpose, Path::new("/"), arguments));
    let script = NSAppleScript::initWithSource(NSAppleScript::alloc(), &source);
    // SAFETY: this is the main thread, and the script handles its errors itself.
    let result = unsafe { script.expect("the source is text").executeAndReturnError(None) };
    let result = result.stringValue().map(|result| result.to_string()).unwrap_or_default();
    administrator_answer(&result).map(|text| text.is_some())
}
