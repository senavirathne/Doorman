use objc2::{AnyThread, MainThreadMarker};
use objc2_foundation::{NSAppleScript, NSString};

/// Only root can replace this file. The folder with the link to it, /usr/local/bin, may belong to the user.
const DOORMAN: &str = "/Library/PrivilegedHelperTools/doorman";

/// Runs the `doorman` command as root, once macOS has shown the purpose and got an administrator's password.
/// So an app can't allow itself. If the user cancels, nothing changes, and that is no error.
pub fn run(purpose: &str, arguments: &[&str], _main_thread: MainThreadMarker) -> Result<(), String> {
    let words = [DOORMAN].iter().chain(arguments).map(|word| format!("quoted form of {}", literal(word)));
    let command = words.collect::<Vec<_>>().join(r#" & " " & "#);
    let source = format!(
        r#"try
            do shell script ({command}) with prompt {} with administrator privileges
            return ""
        on error problem number code
            if code is -128 then return "" -- cancelled
            return problem
        end try"#,
        literal(purpose)
    );
    let script = NSAppleScript::initWithSource(NSAppleScript::alloc(), &NSString::from_str(&source));
    // SAFETY: this is the main thread, and the script handles its errors itself.
    let result = unsafe { script.expect("the source is text").executeAndReturnError(None) };
    let problem = result.stringValue().map(|problem| problem.to_string()).unwrap_or_default();
    if problem.is_empty() { Ok(()) } else { Err(problem) }
}

/// A text in AppleScript.
fn literal(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', r"\\").replace('"', "\\\""))
}
