//! Reads who signed a running program, with the Security framework of macOS.

#![allow(non_upper_case_globals)] // Apple's constants

use std::collections::HashMap;
use std::ffi::{c_int, c_uint, c_void};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use std::{io, ptr, thread};

use core_foundation::array::CFArray;
use core_foundation::base::{CFType, TCFType};
use core_foundation::dictionary::CFDictionary;
use core_foundation::number::CFNumber;
use core_foundation::string::CFString;
use core_foundation_sys::base::{CFTypeRef, OSStatus};
use core_foundation_sys::dictionary::CFDictionaryRef;
use core_foundation_sys::string::CFStringRef;
use doorman::{Check, Signer, Unverified};

type CodeHash = [u8; 20];

/// Who has signed code that ran before. Reading a signature takes a while.
static KNOWN: Mutex<Option<HashMap<CodeHash, Known>>> = Mutex::new(None);

struct Known {
    signer: Signer,
    /// The signature of the same code never changes, but an invalid one can be repaired.
    until: Option<Instant>,
}

const TIME_TO_REPAIR: Duration = Duration::from_secs(10 * 60);
/// A check can fail for a moment, such as while an app updates itself.
const TRIES: usize = 3;
const TIME_BETWEEN_TRIES: Duration = Duration::from_millis(300);

/// Tries again if macOS couldn't finish the check. That result isn't kept, so the next connection has another chance.
pub fn signer(process: i32) -> Signer {
    let mut signer = check(process);
    for _ in 1..TRIES {
        if !matches!(signer, Signer::Unverified(Unverified::Unavailable { .. })) {
            break;
        }
        thread::sleep(TIME_BETWEEN_TRIES);
        signer = check(process);
    }
    signer
}

fn check(process: i32) -> Signer {
    known_or_read(process).unwrap_or_else(Signer::from)
}

fn known_or_read(process: i32) -> Result<Signer, Unverified> {
    // From xnu's <kern/cs_blobs.h>. The kernel knows its own programs, so they need no other check.
    const PLATFORM_BINARY: u32 = 0x0400_0001; // CS_PLATFORM_BINARY and CS_VALID
    if status(process)? & PLATFORM_BINARY == PLATFORM_BINARY {
        return Ok(Signer::Apple);
    }
    let hash = code_hash(process)?;
    if let Some(Known { signer, until }) = KNOWN.lock().unwrap().get_or_insert_default().get(&hash)
        && until.is_none_or(|end| Instant::now() < end)
    {
        return Ok(signer.clone());
    }
    let signer = read(process).unwrap_or_else(Signer::from);
    if signer.is_conclusive() {
        let is_certain = signer.is_verified() || signer == Unverified::AdHoc.into();
        let until = (!is_certain).then(|| Instant::now() + TIME_TO_REPAIR);
        KNOWN.lock().unwrap().get_or_insert_default().insert(hash, Known { signer: signer.clone(), until });
    }
    Ok(signer)
}

/// The flags of the signature of a running program.
fn status(process: i32) -> Result<u32, Unverified> {
    const CS_OPS_STATUS: c_uint = 0; // from xnu's <sys/codesign.h>
    let mut status = [0; 4];
    ask_kernel(process, CS_OPS_STATUS, &mut status)?;
    Ok(u32::from_ne_bytes(status))
}

/// Identifies the code that the process runs.
fn code_hash(process: i32) -> Result<CodeHash, Unverified> {
    const CS_OPS_CDHASH: c_uint = 5; // from xnu's <sys/codesign.h>
    let mut hash = CodeHash::default();
    ask_kernel(process, CS_OPS_CDHASH, &mut hash)?;
    Ok(hash)
}

fn ask_kernel(process: i32, operation: c_uint, answer: &mut [u8]) -> Result<(), Unverified> {
    unsafe extern "C" {
        fn csops(process: libc::pid_t, operation: c_uint, buffer: *mut c_void, length: usize) -> c_int;
    }
    // SAFETY: the buffer has the stated length.
    if unsafe { csops(process, operation, answer.as_mut_ptr().cast(), answer.len()) } == 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error().raw_os_error().unwrap_or_default();
    Err(match error {
        libc::ESRCH => Unverified::Quit,
        libc::EBADEXEC => Unverified::Unsigned, // xnu's code for a program without a signature
        // Apple's framework counts these errors from there too.
        error => Unverified::Unavailable { check: Check::Process, code: 100_000 + error },
    })
}

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    static kSecGuestAttributePid: CFStringRef;
    static kSecCodeInfoTeamIdentifier: CFStringRef;
    static kSecCodeInfoFlags: CFStringRef;
    static kSecCodeInfoCertificates: CFStringRef;

    fn SecCodeCopyGuestWithAttributes(
        host: CFTypeRef,
        attributes: CFDictionaryRef,
        flags: u32,
        guest: *mut CFTypeRef,
    ) -> OSStatus;
    fn SecCodeCheckValidity(code: CFTypeRef, flags: u32, requirement: CFTypeRef) -> OSStatus;
    fn SecCodeCopyStaticCode(code: CFTypeRef, flags: u32, file: *mut CFTypeRef) -> OSStatus;
    fn SecStaticCodeCheckValidity(file: CFTypeRef, flags: u32, requirement: CFTypeRef) -> OSStatus;
    fn SecCodeCopySigningInformation(code: CFTypeRef, flags: u32, information: *mut CFDictionaryRef) -> OSStatus;
    fn SecRequirementCreateWithString(text: CFStringRef, flags: u32, requirement: *mut CFTypeRef) -> OSStatus;
    fn SecCertificateCopySubjectSummary(certificate: CFTypeRef) -> CFStringRef;
}

// From <Security/CSCommon.h> and <Security/SecCode.h>
const errSecCSStaticCodeChanged: OSStatus = -67034;
const errSecCSReqFailed: OSStatus = -67050;
const errSecCSInternalError: OSStatus = -67048;
const errSecCSSignatureUnsupported: OSStatus = -67059;
const kSecCSBasicValidateOnly: u32 = 1 << 1 | 1 << 2;
const kSecCSSigningInformation: u32 = 1 << 1;
const kSecCodeSignatureAdhoc: i32 = 1 << 1;

fn read(process: i32) -> Result<Signer, Unverified> {
    // SAFETY: this is a constant of the framework.
    let by_process = unsafe { CFString::wrap_under_get_rule(kSecGuestAttributePid) };
    let attributes = CFDictionary::from_CFType_pairs(&[(by_process, CFNumber::from(process))]);
    // SAFETY: the attributes outlive the call, and null stands for this Mac.
    let code = created(Check::Process, |code| unsafe {
        SecCodeCopyGuestWithAttributes(ptr::null(), attributes.as_concrete_TypeRef(), 0, code)
    })?;
    // SAFETY: the code outlives the call, and null stands for no requirement.
    let status = unsafe { SecCodeCheckValidity(code.as_CFTypeRef(), 0, ptr::null()) };
    // An app can update itself while it runs. Then the framework has found the new file intact, and that says who
    // it is from.
    if status != 0 && status != errSecCSStaticCodeChanged {
        return Err(Unverified::because(Check::Program, status));
    }
    // SAFETY: the code outlives the call.
    let file = created(Check::File, |file| unsafe { SecCodeCopyStaticCode(code.as_CFTypeRef(), 0, file) })?;
    if meets(&file, "anchor apple")? {
        return Ok(Signer::Apple);
    }
    // Anybody can make a certificate, but only Apple can confirm who somebody is. The framework itself compares
    // the certificate's team with the one in the signature.
    let is_confirmed = meets(&file, "anchor apple generic")?;

    let mut details: CFDictionaryRef = ptr::null();
    // SAFETY: the file outlives the call.
    let status = unsafe { SecCodeCopySigningInformation(file.as_CFTypeRef(), kSecCSSigningInformation, &mut details) };
    if status != 0 || details.is_null() {
        let status = if status == 0 { errSecCSInternalError } else { status };
        return Err(Unverified::because(Check::Certificate, status));
    }
    // SAFETY: the framework gives this dictionary away, and its keys are strings.
    let details: CFDictionary<CFString, CFType> = unsafe { CFDictionary::wrap_under_create_rule(details) };
    let detail = |key: CFStringRef| {
        // SAFETY: the keys are constants of the framework.
        details.find(unsafe { CFString::wrap_under_get_rule(key) }).map(|detail| detail.clone())
    };
    if !is_confirmed {
        let flags = detail(unsafe { kSecCodeInfoFlags }).and_then(|flags| flags.downcast::<CFNumber>()?.to_i32());
        let is_ad_hoc = flags.is_some_and(|flags| flags & kSecCodeSignatureAdhoc != 0);
        return Err(if is_ad_hoc { Unverified::AdHoc } else { Unverified::Certificate });
    }
    let developer = || {
        let certificates = detail(unsafe { kSecCodeInfoCertificates })?.downcast::<CFArray>()?;
        let certificate = certificates.get(0)?;
        // SAFETY: the array holds certificates, the developer's first, and it outlives the call.
        let title = unsafe { SecCertificateCopySubjectSummary(*certificate) };
        // SAFETY: the framework gives this string away.
        let title = (!title.is_null()).then(|| unsafe { CFString::wrap_under_create_rule(title) })?.to_string();
        // Old signatures don't have the team, but the certificate names it.
        let team = detail(unsafe { kSecCodeInfoTeamIdentifier }).and_then(|team| team.downcast::<CFString>());
        let team = team.map(|team| team.to_string());
        let team = team.or_else(|| Some(title.strip_suffix(')')?.rsplit_once(" (")?.1.to_string()))?;
        Some(Signer::developer(&title, &team))
    };
    developer().ok_or(Unverified::Unavailable { check: Check::Certificate, code: errSecCSSignatureUnsupported })
}

/// Whether the file's signature meets a requirement in Apple's language.
fn meets(file: &CFType, requirement: &str) -> Result<bool, Unverified> {
    let text = CFString::new(requirement);
    // SAFETY: the text outlives the call.
    let requirement = created(Check::Certificate, |requirement| unsafe {
        SecRequirementCreateWithString(text.as_concrete_TypeRef(), 0, requirement)
    })?;
    // SAFETY: both outlive the call.
    let status =
        unsafe { SecStaticCodeCheckValidity(file.as_CFTypeRef(), kSecCSBasicValidateOnly, requirement.as_CFTypeRef()) };
    match status {
        0 => Ok(true),
        errSecCSReqFailed => Ok(false),
        error => Err(Unverified::because(Check::Certificate, error)),
    }
}

/// The object that one of the framework's functions gives away.
fn created(check: Check, create: impl FnOnce(*mut CFTypeRef) -> OSStatus) -> Result<CFType, Unverified> {
    let mut object: CFTypeRef = ptr::null();
    match create(&mut object) {
        // SAFETY: the function has just created the object for its caller.
        0 if !object.is_null() => Ok(unsafe { CFType::wrap_under_create_rule(object) }),
        0 => Err(Unverified::because(check, errSecCSInternalError)),
        error => Err(Unverified::because(check, error)),
    }
}
