//! The texts are written for a Mac. On Windows, some of their words differ.

use std::borrow::Cow;

/// What people call the computer.
pub const PC: &str = if cfg!(windows) { "PC" } else { "Mac" };
/// And its system.
pub const OS: &str = if cfg!(windows) { "Windows" } else { "macOS" };
/// An error of the system, the way that people find it on the web.
pub fn error_of_system(code: i32) -> String {
    if cfg!(windows) { format!("{OS} error {:#x}", code.cast_unsigned()) } else { format!("{OS} error {code}") }
}

/// How a command can work that has nobody to ask.
pub const BE_ADMINISTRATOR: &str =
    if cfg!(windows) { "open the terminal as an administrator" } else { "put sudo in front of the command" };

/// What stands in the longer texts, and what it is on Windows. The longer ones come first, because they have others in them.
pub const WORDS_ON_WINDOWS: [(&str, &str); 27] = [
    (
        "stop the firewall and close the door in the menu bar.\n                                            \
         Both are back when this Mac restarts.",
        "stop the firewall. It is back when this PC restarts.",
    ),
    ("needs no approval, so leave out sudo.", "needs no approval."),
    (
        "\"/Applications/Adobe*\" or \"ads*.example.com\". Put it in\n                 \
         quotes, because the shell would replace it.",
        r#""C:\Program Files\Adobe*" or "ads*.example.com"."#,
    ),
    (
        "Only an administrator. macOS shows each change and asks for the fingerprint or the password, so leave out\n  \
         sudo. The command waits for the answer, up to two minutes. An AI can run it, but only a person can approve\n  \
         it, except for the apps that \"doorman ai-apps\" shows. After a no, wait 20 seconds and ask the user.",
        "Only an administrator, in a terminal that runs as one. An AI can do it for the apps that \"doorman ai-apps\"\n  \
         shows.",
    ),
    ("'^(ads|track)'", r#""^(ads|track)""#),
    ("'!google|apple'", r#""!google|apple""#),
    // The short help has columns.
    ("\"/Applications/Google Chrome.app\"         an", r#""C:\Program Files\Slack\slack.exe"        an"#),
    ("\"/Applications/Google Chrome.app\"         allow", r#""C:\Program Files\Slack\slack.exe"        allow"#),
    ("/Applications/Dropbox.app to 2 Mbit/s ", r"C:\Games\Steam\steam.exe to 2 Mbit/s  "),
    ("/Applications/Google Chrome.app", r"C:\Program Files\Google\Chrome\Application\chrome.exe"),
    ("/Applications/Dropbox.app", r#""C:\Program Files\Dropbox\Client\Dropbox.exe""#),
    ("/Applications/WhatsApp.app", r#""C:\Program Files\Zoom\bin\Zoom.exe""#),
    ("/Applications/Mail.app", r"C:\Mail\Mail.exe"),
    ("/Applications/Example.app", r"C:\ExampleApp\Example.exe"),
    ("/usr/local/bin/updater", r"C:\Example\updater.exe"),
    ("your fingerprint or password", "your PIN, fingerprint or password"),
    ("removes the door from the menu bar", "removes the door beside the clock"),
    ("like the Mac", "like Windows"),
    ("Like the Mac", "Like Windows"),
    ("this Mac", "this PC"),
    ("This Mac", "This PC"),
    ("the Mac", "the PC"),
    ("my Mac", "my PC"),
    ("another Mac", "another PC"),
    ("macOS", "Windows"),
    ("can't use Terminal", "can't use a terminal"),
    ("pbcopy", "clip"),
];

/// A text for a Mac, as Windows shows it.
pub fn for_windows(text: &str) -> String {
    WORDS_ON_WINDOWS.iter().fold(text.to_string(), |text, (mac, windows)| text.replace(mac, windows))
}

pub fn for_this_system(text: &str) -> Cow<'_, str> {
    if cfg!(windows) { for_windows(text).into() } else { text.into() }
}
