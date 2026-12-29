//! Shows whether and how Doorman can work on Windows. `doorman-network` leads the connections here, and this decides about them
//! with a few rules of its own. The rest is a test network with its servers, and what measures how fast they are.

pub mod doorman;
pub mod line;
pub mod measure;
pub mod report;
pub mod rules;
pub mod server;
#[cfg(windows)]
pub mod windows;

// Doorman's code looks for them here.
pub use doorman::{Hostname, Speed, SpeedLimit};
