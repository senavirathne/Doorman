//! Has an administrator approve a change at the screen, with a fingerprint or the password. macOS asks only for a program
//! in the session of a user, so a small program of Doorman's own does that there.

use std::ffi::{CStr, c_char};
use std::fs;
use std::io::{self, Read, Write};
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
use doorman::{NotChanged, Question};

use super::launchd;

/// Only root can write there. It's an app, so that macOS shows its name and icon.
const PROGRAM: &str = "/Library/PrivilegedHelperTools/Doorman Approval.app/Contents/MacOS/doorman-approval";
/// Whoever is root can switch the question off, as the tests do because nobody is there to answer:
/// `sudo security authorizationdb write com.local.doorman.change allow`
const RIGHT: &CStr = c"com.local.doorman.change";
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
    let user = user.or_else(at_the_screen).filter(|&user| user != 0 && launchd::has_session(user));
    let Some(user) = user else {
        return problem("Nobody can approve this at the screen now. In Terminal, put sudo in front of the command.");
    };
    let time = TIME_TO_ANSWER + question.list.as_ref().map_or(Duration::ZERO, |_| TIME_TO_READ);
    match ask(user, question, time, is_over) {
        Ok(Some((0, _))) => Ok(()),
        Ok(Some((1, _))) => Err(NotChanged::Cancelled),
        Ok(Some((_, text))) => problem(&format!("macOS can’t ask for the approval: {}", text.trim_end())),
        Ok(None) => problem("Nobody has approved it in time, so nothing has changed."),
        Err(error) => problem(&format!("Doorman can’t ask for the approval: {error}")),
    }
}

/// Returns the program's exit code and what it wrote, or None once the time is over.
fn ask(
    user: u32,
    question: &Question,
    time: Duration,
    is_over: &dyn Fn() -> bool,
) -> io::Result<Option<(i32, String)>> {
    let user = user.to_string();
    let mut program = Command::new("/bin/launchctl")
        .args(["asuser", &user, PROGRAM, &user])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut input = program.stdin.take().expect("it has a pipe");
    writeln!(input, "{}", question.encode())?;
    let start = Instant::now();
    let status = loop {
        if let Some(status) = program.try_wait()? {
            break Some(status);
        }
        if is_over() || start.elapsed() > time {
            break None;
        }
        sleep(TIME_BETWEEN_LOOKS);
    };
    drop(input); // the program ends with its input, and the question with the program
    let Some(status) = status else {
        program.wait()?;
        return Ok(None);
    };
    let mut text = String::new();
    program.stderr.take().expect("it has a pipe").read_to_string(&mut text)?;
    Ok(Some((status.code().unwrap_or(1), text)))
}

fn at_the_screen() -> Option<u32> {
    fs::metadata("/dev/console").map(|console| console.uid()).ok()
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
