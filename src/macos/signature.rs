//! Reads who signed a running program, with the Security framework of macOS.

#![allow(non_upper_case_globals)] // Apple's constants

use std::collections::HashMap;
use std::ffi::{c_int, c_uint, c_void};
use std::ptr;
use std::sync::Mutex;

use core_foundation::array::CFArray;
use core_foundation::base::{CFType, TCFType};
use core_foundation::dictionary::CFDictionary;
use core_foundation::number::CFNumber;
use core_foundation::string::CFString;
use core_foundation_sys::base::{CFTypeRef, OSStatus};
use core_foundation_sys::dictionary::CFDictionaryRef;
use core_foundation_sys::string::CFStringRef;
use doorman::Signer;

type CodeHash = [u8; 20];

/// The signature of the same code never changes, and reading one takes a while.
static KNOWN: Mutex<Option<HashMap<CodeHash, Signer>>> = Mutex::new(None);

pub fn signer(process: i32) -> Signer {
    let Some(hash) = code_hash(process) else { return Signer::Nobody };
    if let Some(signer) = KNOWN.lock().unwrap().get_or_insert_default().get(&hash) {
        return signer.clone();
    }
    let signer = read(process).unwrap_or(Signer::Nobody);
    KNOWN.lock().unwrap().get_or_insert_default().insert(hash, signer.clone());
    signer
}

/// Identifies the code that the process runs. None if it has no signature.
fn code_hash(process: i32) -> Option<CodeHash> {
    const CS_OPS_CDHASH: c_uint = 5; // from xnu's <sys/codesign.h>
    unsafe extern "C" {
        fn csops(process: libc::pid_t, operation: c_uint, buffer: *mut c_void, length: usize) -> c_int;
    }
    let mut hash = CodeHash::default();
    // SAFETY: the buffer has the stated length.
    let result = unsafe { csops(process, CS_OPS_CDHASH, hash.as_mut_ptr().cast(), hash.len()) };
    (result == 0).then_some(hash)
}

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    static kSecGuestAttributePid: CFStringRef;
    static kSecCodeInfoTeamIdentifier: CFStringRef;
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
const kSecCSBasicValidateOnly: u32 = 1 << 1 | 1 << 2;
const kSecCSSigningInformation: u32 = 1 << 1;

fn read(process: i32) -> Option<Signer> {
    // SAFETY: this is a constant of the framework.
    let by_process = unsafe { CFString::wrap_under_get_rule(kSecGuestAttributePid) };
    let attributes = CFDictionary::from_CFType_pairs(&[(by_process, CFNumber::from(process))]);
    // SAFETY: the attributes outlive the call, and null stands for this Mac.
    let code = created(|code| unsafe {
        SecCodeCopyGuestWithAttributes(ptr::null(), attributes.as_concrete_TypeRef(), 0, code)
    })?;
    // SAFETY: the code outlives the call, and null stands for no requirement.
    let status = unsafe { SecCodeCheckValidity(code.as_CFTypeRef(), 0, ptr::null()) };
    // An app can update itself while it runs. Then the framework has found the new file intact, and that says who
    // it is from.
    if status != 0 && status != errSecCSStaticCodeChanged {
        return None;
    }
    // SAFETY: the code outlives the call.
    let file = created(|file| unsafe { SecCodeCopyStaticCode(code.as_CFTypeRef(), 0, file) })?;
    if meets(&file, "anchor apple") {
        return Some(Signer::Apple);
    }
    // Anybody can make a certificate, but only Apple can confirm who somebody is. The framework itself compares
    // the certificate's team with the one in the signature.
    if !meets(&file, "anchor apple generic") {
        return None;
    }

    let mut details: CFDictionaryRef = ptr::null();
    // SAFETY: the file outlives the call.
    let status = unsafe { SecCodeCopySigningInformation(file.as_CFTypeRef(), kSecCSSigningInformation, &mut details) };
    if status != 0 || details.is_null() {
        return None;
    }
    // SAFETY: the framework gives this dictionary away, and its keys are strings.
    let details: CFDictionary<CFString, CFType> = unsafe { CFDictionary::wrap_under_create_rule(details) };
    let detail = |key: CFStringRef| {
        // SAFETY: the keys are constants of the framework.
        details.find(unsafe { CFString::wrap_under_get_rule(key) }).map(|detail| detail.clone())
    };
    let team = detail(unsafe { kSecCodeInfoTeamIdentifier })?.downcast::<CFString>()?.to_string();
    let certificates = detail(unsafe { kSecCodeInfoCertificates })?.downcast::<CFArray>()?;
    let certificate = certificates.get(0)?;
    // SAFETY: the array holds certificates, the developer's first, and it outlives the call.
    let title = unsafe { SecCertificateCopySubjectSummary(*certificate) };
    // SAFETY: the framework gives this string away.
    let title = (!title.is_null()).then(|| unsafe { CFString::wrap_under_create_rule(title) })?;
    Some(Signer::developer(&title.to_string(), &team))
}

/// Whether the file's signature meets a requirement in Apple's language.
fn meets(file: &CFType, requirement: &str) -> bool {
    let text = CFString::new(requirement);
    // SAFETY: the text outlives the call.
    let requirement =
        created(|requirement| unsafe { SecRequirementCreateWithString(text.as_concrete_TypeRef(), 0, requirement) });
    // SAFETY: both outlive the call.
    requirement.is_some_and(|requirement| unsafe {
        SecStaticCodeCheckValidity(file.as_CFTypeRef(), kSecCSBasicValidateOnly, requirement.as_CFTypeRef()) == 0
    })
}

/// The object that one of the framework's functions gives away.
fn created(create: impl FnOnce(*mut CFTypeRef) -> OSStatus) -> Option<CFType> {
    let mut object: CFTypeRef = ptr::null();
    let status = create(&mut object);
    // SAFETY: the function has just created the object for its caller.
    (status == 0 && !object.is_null()).then(|| unsafe { CFType::wrap_under_create_rule(object) })
}
