//! For a user who isn't an administrator. Their own fingerprint or password doesn't count, so macOS asks for the name and
//! the password of someone who is.

use std::ffi::{CStr, c_char, c_void};
use std::ptr;

// From <Security/Authorization.h>
const INTERACTION_ALLOWED: u32 = 1 << 0;
const EXTEND_RIGHTS: u32 = 1 << 1;
const DESTROY_RIGHTS: u32 = 1 << 3;
const DENIED: i32 = -60005;
const CANCELLED: i32 = -60006;

/// What only administrators get.
const RIGHT: &CStr = c"system.privilege.admin";

#[repr(C)]
struct Item {
    name: *const c_char,
    length: usize,
    value: *const c_void,
    flags: u32,
}

#[repr(C)]
struct Items {
    count: u32,
    items: *const Item,
}

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    fn AuthorizationCreate(
        rights: *const Items,
        environment: *const Items,
        flags: u32,
        authorization: *mut *mut c_void,
    ) -> i32;
    fn AuthorizationCopyRights(
        authorization: *mut c_void,
        rights: *const Items,
        environment: *const Items,
        flags: u32,
        granted: *mut *mut Items,
    ) -> i32;
    fn AuthorizationFree(authorization: *mut c_void, flags: u32) -> i32;
}

pub fn ask_for_administrator(text: &str) -> Result<bool, String> {
    let text = format!("Doorman is trying to {text}.");
    let right = Item { name: RIGHT.as_ptr(), length: 0, value: ptr::null(), flags: 0 };
    let prompt = Item { name: c"prompt".as_ptr(), length: text.len(), value: text.as_ptr().cast(), flags: 0 };
    let (rights, environment) = (Items { count: 1, items: &right }, Items { count: 1, items: &prompt });
    let mut authorization = ptr::null_mut();
    // SAFETY: the items outlive the calls, and the authorization is freed once.
    let result = unsafe {
        let result = AuthorizationCreate(ptr::null(), ptr::null(), 0, &mut authorization);
        if result != 0 {
            return Err(format!("macOS can't ask: error {result}"));
        }
        let flags = INTERACTION_ALLOWED | EXTEND_RIGHTS;
        let result = AuthorizationCopyRights(authorization, &rights, &environment, flags, ptr::null_mut());
        AuthorizationFree(authorization, DESTROY_RIGHTS);
        result
    };
    match result {
        0 => Ok(true),
        DENIED | CANCELLED => Ok(false),
        error => Err(format!("macOS can't ask: error {error}")),
    }
}
