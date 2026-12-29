//! Shows whether and how Doorman can work on Windows. What proves itself here moves into the app.

pub mod doorman;
pub mod line;
pub mod log;
pub mod measure;
pub mod name_servers;
pub mod others;
pub mod packet;
pub mod ping;
pub mod redirect;
pub mod report;
pub mod routes;
pub mod rules;
pub mod server;
pub mod translation;
#[cfg(windows)]
pub mod windows;

// Doorman's code looks for them here.
pub use doorman::{Hostname, Speed, SpeedLimit};
