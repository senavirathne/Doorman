use std::error::Error;
use std::io::{self, stdin};
use std::process::exit;
use std::sync::mpsc;
use std::{env, thread};

use block2::RcBlock;
use doorman::Question;
use objc2::MainThreadMarker;
use objc2::runtime::Bool;
use objc2_foundation::{NSError, NSString};
use objc2_local_authentication::{LAContext, LAError, LAPolicy};

use super::{list, password, user};

/// The exit code for it.
pub const NO: u8 = 1;

/// Says whether someone has approved it.
pub fn ask() -> Result<bool, Box<dyn Error>> {
    let main_thread = MainThreadMarker::new().expect("main runs on the main thread");
    let user = env::args().nth(1).and_then(|user| user.parse().ok()).ok_or("Which user?")?;
    user::become_user(user)?;
    let mut line = String::new();
    stdin().read_line(&mut line)?;
    let question = Question::decode(line.trim_end());
    // The firewall ends the input when the time is over, or when nobody waits for the answer any more.
    thread::spawn(|| {
        let _ = io::copy(&mut stdin().lock(), &mut io::sink());
        exit(NO.into());
    });
    if question.list.is_some_and(|list| !list::has_read(&list, main_thread)) {
        return Ok(false);
    }
    if user::is_administrator(user)? {
        Ok(ask_for_fingerprint_or_password(&question.text)?)
    } else {
        Ok(password::ask_for_administrator(&question.text)?)
    }
}

/// macOS decides what it offers: Touch ID, an Apple Watch or the password of this user.
fn ask_for_fingerprint_or_password(text: &str) -> Result<bool, String> {
    let (sender, answer) = mpsc::channel();
    let reply = RcBlock::new(move |is_approved: Bool, error: *mut NSError| {
        // SAFETY: it's either null or an error that lives for as long as this call.
        let error = unsafe { error.as_ref() };
        let is_no = |error: &NSError| {
            [LAError::UserCancel, LAError::AuthenticationFailed].iter().any(|no| no.0 == error.code())
        };
        let _ = sender.send(match error {
            _ if is_approved.as_bool() => Ok(true),
            Some(error) if !is_no(error) => Err(error.localizedDescription().to_string()),
            _ => Ok(false),
        });
    });
    let text = NSString::from_str(text);
    // SAFETY: the context lives until the answer is there, which can come from another thread.
    unsafe {
        let context = LAContext::new();
        context.evaluatePolicy_localizedReason_reply(LAPolicy::DeviceOwnerAuthentication, &text, &reply);
        answer.recv().map_err(|error| error.to_string())?
    }
}
