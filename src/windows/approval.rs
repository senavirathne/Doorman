//! Has an administrator approve a change at the screen, with Windows' own sign-in dialog: their PIN, fingerprint, face or
//! password. The firewall itself has Windows check what they have entered.

use std::io;
use std::mem;
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::ptr;
use std::time::Instant;

use doorman::{Ask, BE_ADMINISTRATOR, NotChanged, Question, SignIn};
use doorman_network::windows::Token;
use windows_sys::Win32::Foundation::ERROR_ACCESS_DENIED;
use windows_sys::Win32::Security::Authentication::Identity::{
    LSA_STRING, LsaConnectUntrusted, LsaDeregisterLogonProcess, LsaFreeReturnBuffer, LsaLogonUser,
    LsaNtStatusToWinError, SECURITY_LOGON_TYPE,
};
use windows_sys::Win32::Security::{AllocateLocallyUniqueId, QUOTA_LIMITS, TOKEN_SOURCE};

use super::dialog::{Dialog, at_the_screen, with_user};

/// A number of an error of Windows.
type Code = u32;

/// The session is the one of the program that asks for the change. Without one, the firewall itself does.
pub fn approve(session: Option<u32>, question: &Question, is_over: &dyn Fn() -> bool) -> Result<(), NotChanged> {
    let problem = |text: String| Err(NotChanged::Problem(text));
    let Some(session) = session.map_or_else(at_the_screen, with_user) else {
        return problem(format!("Nobody can approve this at the screen now. For this, {BE_ADMINISTRATOR}."));
    };
    match ask(session, &Ask::new(question.clone()), is_over) {
        Ok(Some(outcome)) => outcome,
        Ok(None) => problem("Nobody has approved it in time, so nothing has changed.".to_string()),
        Err(error) => problem(format!("Doorman can’t ask for the approval: {error}")),
    }
}

/// Goes on until an administrator has signed in, or somebody doesn't want to. None if the time is over before.
fn ask(session: u32, ask: &Ask, is_over: &dyn Fn() -> bool) -> io::Result<Option<Result<(), NotChanged>>> {
    let end = Instant::now() + ask.question.time_to_answer();
    let mut dialog = Dialog::open(session, "approve")?;
    dialog.send(&ask.question.encode())?;
    while let Some(answer) = dialog.answer(Some(end), is_over) {
        let Some(sign_in) = SignIn::decode(&answer) else { return Ok(Some(ask.outcome(&answer))) };
        match check(&sign_in) {
            Ok(()) => return Ok(Some(Ok(()))),
            Err(code) => dialog.send(&code.to_string())?, // so it says what was wrong, and asks again
        }
    }
    Ok(None)
}

/// Whether this is an administrator of this PC.
fn check(sign_in: &SignIn) -> Result<(), Code> {
    let is_administrator = sign_in_here(sign_in)?.is_of_administrator().unwrap_or(false);
    if is_administrator { Ok(()) } else { Err(ERROR_ACCESS_DENIED) }
}

/// Has Windows check it, as when someone signs in at this PC.
fn sign_in_here(SignIn { package, credentials }: &SignIn) -> Result<Token, Code> {
    const INTERACTIVE: SECURITY_LOGON_TYPE = SECURITY_LOGON_TYPE(2);
    let mut name = *b"Doorman";
    let origin =
        LSA_STRING { Length: name.len() as u16, MaximumLength: name.len() as u16, Buffer: name.as_mut_ptr().cast() };
    let (mut windows, mut token, mut status) = (ptr::null_mut(), ptr::null_mut(), 0);
    // SAFETY: Windows fills all of this, and only reads what someone has entered. It gets back the profile and the
    // connection, and the token has one owner.
    unsafe {
        let mut source: TOKEN_SOURCE = mem::zeroed();
        source.SourceName = b"Doorman\0".map(|letter| letter as i8);
        AllocateLocallyUniqueId(&mut source.SourceIdentifier);
        let result = LsaConnectUntrusted(&mut windows);
        if result != 0 {
            return Err(LsaNtStatusToWinError(result));
        }
        let (mut profile, mut length, mut id, mut limits) =
            (ptr::null_mut(), 0, mem::zeroed(), QUOTA_LIMITS::default());
        let result = LsaLogonUser(
            windows,
            &origin,
            INTERACTIVE,
            *package,
            credentials.as_ptr().cast(),
            credentials.len() as u32,
            ptr::null(),
            &source,
            &mut profile,
            &mut length,
            &mut id,
            &mut token,
            &mut limits,
            &mut status,
        );
        LsaDeregisterLogonProcess(windows);
        if result != 0 {
            return Err(LsaNtStatusToWinError(result));
        }
        LsaFreeReturnBuffer(profile);
        Ok(Token::from(OwnedHandle::from_raw_handle(token)))
    }
}
