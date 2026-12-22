//! The parts of Doorman that don't call macOS: the rules, the firewall's decisions, and reading what
//! apps and the kernel say. They build and test on any platform.

mod firewall;
mod names;
mod options;
mod quic;
mod requested_host;
mod rule;
mod rules;
mod rules_file;
mod sockets;

pub use firewall::{Answer, Firewall, Mac, Origin, Scope};
pub use names::{AppPath, Hostname, Invalid};
pub use options::{Command, Options, Usage};
pub use quic::refuse_quic;
pub use requested_host::{Incomplete, requested_host};
pub use rule::{Action, App, Connection, Destination, Host, Rule};
pub use rules::{InvalidLine, Rules};
pub use rules_file::RulesFile;
pub use sockets::{Socket, sockets};
