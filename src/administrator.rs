//! Runs the `doorman` command as root, once macOS has shown what it is for and got an administrator's password. So an
//! app can't allow itself.

use std::path::Path;

/// Only root can replace this file. The folder with the link to it, /usr/local/bin, may belong to the user.
const DOORMAN: &str = "/Library/PrivilegedHelperTools/doorman";

/// The AppleScript for this, which runs the command in the folder. `administrator_answer` reads its result.
pub fn administrator_script(purpose: &str, folder: &Path, arguments: &[&str]) -> String {
    let quoted = |word: &str| format!("quoted form of {}", literal(word));
    let words: Vec<String> = [DOORMAN].iter().chain(arguments).map(|word| quoted(word)).collect();
    let command = format!(r#""cd " & {} & " && " & {}"#, quoted(&folder.to_string_lossy()), words.join(r#" & " " & "#));
    let purpose = literal(purpose);
    format!(
        r#"try
            return "done" & linefeed & (do shell script ({command}) with prompt {purpose} with administrator privileges without altering line endings)
        on error problem number code
            if code is -128 then return "cancelled"
            return "failed" & linefeed & problem
        end try"#
    )
}

/// What the command wrote, or what went wrong. None if someone cancelled it, so that nothing has changed.
pub fn administrator_answer(result: &str) -> Result<Option<String>, String> {
    match result.split_once('\n').unwrap_or((result, "")) {
        ("done", text) => Ok(Some(text.to_string())),
        ("cancelled", _) => Ok(None),
        ("failed", problem) => Err(problem.replace('\r', "\n").trim_end().to_string()),
        _ => Err("macOS can’t ask for the password here.".to_string()),
    }
}

/// A text in AppleScript.
fn literal(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', r"\\").replace('"', "\\\""))
}
