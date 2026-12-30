//! What macOS and Windows do in different ways. Both files offer the same, so nothing else has to know the system.
//!
//! Other programs on the same computer reach the firewall over a local socket, as on any Unix. Windows has named pipes for
//! that. They ask with a `LocalStream`, and the firewall has a `LocalListener`, which gives it a `LocalClient` for each.

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(unix)]
use unix as system;
#[cfg(windows)]
use windows as system;

pub use system::{
    ACTIVITY_SOCKET, LocalClient, LocalListener, LocalStream, countries_path, create_private, is_other_user, is_root,
    problems_path, read_hidden, records_path, rules_path, user_folder,
};
pub(crate) use system::{
    check_client, is_shut_out, link, local_time, make_way_for_dialog, program_behind, random, this_system, user_of,
};
