//! Leads what the apps on a Windows PC send to Doorman, and lets nothing go around it. It decides nothing itself: Doorman
//! gets each connection with the app that has opened it, and passes it on or not.
//!
//! Only `windows` needs Windows. The rest is about packets, routes and rules, and every system can test it.

pub mod icmp;
pub mod log;
pub mod name_servers;
pub mod others;
pub mod packet;
pub mod ping;
pub mod redirect;
pub mod routes;
pub mod translation;
#[cfg(windows)]
pub mod windows;
