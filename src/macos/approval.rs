//! Has an administrator approve a change at the screen, with a fingerprint or the password. macOS asks only for a program
//! in the session of a user, so a small program of Doorman's own does that there.

use std::ffi::{CStr, c_char};
use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::MetadataExt;
use std::process::{Command, Stdio};
use std::ptr;
use std::thread::sleep;
use std::time::{Duration, Instant};

use core_foundation::array::CFArray;
use core_foundation::base::{CFType, TCFType};
use core_foundation::dictionary::CFDictionary;
use core_foundation::string::CFString;
use core_foundation_sys::dictionary::CFDictionaryRef;
use doorman::{Ask, NotChanged, Question};

use super::launchd;

/// Only root can write there. It's an app, so that macOS shows its name and icon.
const PROGRAM: &str = "/Library/PrivilegedHelperTools/Doorman Approval.app/Contents/MacOS/doorman-approval";
/// Whoever is root can switch the question off, as the tests do because nobody is there to answer:
/// `sudo security authorizationdb write com.local.doorman.change allow`
pub const RIGHT: &CStr = c"com.local.doorman.change";
/// A bit less than the two minutes that AIs often wait for a command, so that they hear what has happened.
const TIME_TO_ANSWER: Duration = Duration::from_secs(110);
/// For many changes, on top of that.
const TIME_TO_READ: Duration = Duration::from_secs(300);
const TIME_BETWEEN_LOOKS: Duration = Duration::from_millis(100);

pub fn approve(user: Option<u32>, question: &Question, is_over: &dyn Fn() -> bool) -> Result<(), NotChanged> {
    let problem = |text: &str| Err(NotChanged::Problem(text.to_string()));
    if user == Some(0) || is_always_allowed() {
        return Ok(());
    }
    let Some(user) = user.map_or_else(at_the_screen, with_session) else {
        return problem("Nobody can approve this at the screen now. In Terminal, put sudo in front of the command.");
    };
    let time = TIME_TO_ANSWER + question.list.as_ref().map_or(Duration::ZERO, |_| TIME_TO_READ);
    let ask = Ask::new(question.clone()).map_err(|error| NotChanged::Problem(error.to_string()))?;
    match reply(user, &ask, time, is_over) {
        Ok(Some(reply)) => ask.outcome(reply.trim_end()),
        Ok(None) => problem("Nobody has approved it in time, so nothing has changed."),
        Err(error) => problem(&format!("Doorman can’t ask for the approval: {error}")),
    }
}

/// What the program has written when it ends, or None once the time is over.
fn reply(user: u32, ask: &Ask, time: Duration, is_over: &dyn Fn() -> bool) -> io::Result<Option<String>> {
    let user = user.to_string();
    let mut program = Command::new("/bin/launchctl")
        .args(["asuser", &user, PROGRAM, &user])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut input = program.stdin.take().expect("it has a pipe");
    writeln!(input, "{}", ask.encode())?;
    let start = Instant::now();
    let has_ended = loop {
        if program.try_wait()?.is_some() {
            break true;
        }
        if is_over() || start.elapsed() > time {
            break false;
        }
        sleep(TIME_BETWEEN_LOOKS);
    };
    drop(input); // the program ends with its input, and the question with the program
    let output = program.wait_with_output()?;
    Ok(has_ended.then(|| String::from_utf8_lossy(&output.stdout).into_owned()))
}

/// Whoever is logged in there.
pub fn at_the_screen() -> Option<u32> {
    fs::metadata("/dev/console").ok().and_then(|console| with_session(console.uid()))
}

/// Before someone logs in, the screen belongs to root.
fn with_session(user: u32) -> Option<u32> {
    (user != 0 && launchd::has_session(user)).then_some(user)
}

/// Whether the right for it has macOS's rule that always allows.
fn is_always_allowed() -> bool {
    #[link(name = "Security", kind = "framework")]
    unsafe extern "C" {
        fn AuthorizationRightGet(name: *const c_char, definition: *mut CFDictionaryRef) -> i32;
    }
    let mut definition = ptr::null();
    // SAFETY: the name ends with a zero byte. The dictionary belongs to this function, and its keys are strings.
    let definition = unsafe {
        if AuthorizationRightGet(RIGHT.as_ptr(), &mut definition) != 0 || definition.is_null() {
            return false; // normally, there is no such right
        }
        CFDictionary::<CFString, CFType>::wrap_under_create_rule(definition)
    };
    let rules = definition.find(CFString::from_static_string("rule"));
    let Some(rules) = rules.and_then(|rules| rules.downcast::<CFArray>()) else { return false };
    // SAFETY: macOS keeps the names of the rules in this list.
    let names = rules.iter().map(|name| unsafe { CFType::wrap_under_get_rule(*name) });
    let names: Vec<_> = names.map(|name| name.downcast::<CFString>().map(|name| name.to_string())).collect();
    names == [Some("allow".to_string())]
}
