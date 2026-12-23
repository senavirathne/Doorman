//! The curl that comes with macOS, for Doorman's own downloads.

use std::os::unix::process::CommandExt;
use std::process::Command;

use super::check;
use super::packet_filter::EXEMPT_GROUP;

const NOBODY: libc::uid_t = -2i32 as libc::uid_t;

/// Runs as a user without any rights, and its connections pass by Doorman. Only takes what is on the web with HTTPS.
pub fn curl() -> Command {
    // `CommandExt::uid` would clear the groups. macOS then uses group 0, because the first group is the one in effect.
    let become_nobody = || {
        let group = EXEMPT_GROUP;
        // SAFETY: there is one group behind the pointer, and the calls have no other effects on the memory.
        unsafe {
            check(libc::setgroups(1, &group))?;
            check(libc::setgid(group))?;
            check(libc::setuid(NOBODY))
        }
    };
    let mut curl = Command::new("/usr/bin/curl");
    curl.env_clear().args(["--disable", "--silent", "--show-error", "--location", "--compressed", "--proto", "=https"]);
    // SAFETY: the new process only makes system calls before it becomes curl.
    unsafe { curl.pre_exec(become_nobody) };
    curl
}
