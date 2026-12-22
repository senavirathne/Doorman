//! The parts of Doorman that don't call macOS: the rules, the firewall's decisions, and reading what
//! apps and the kernel say. They build and test on Linux too.

mod firewall;
mod names;
mod options;
mod pages;
mod profiles;
mod quic;
mod recent;
mod requested_host;
mod rule;
mod rules;
mod rules_file;
mod sockets;

pub use firewall::{Answer, Firewall, Mac, Origin, Scope};
pub use names::{AppPath, Hostname, Invalid, ProfileName};
pub use options::{Command, Options, RULES, Usage};
pub use pages::{Desktop, PageAnswer, Pages};
pub use profiles::{Kind, Profile, Profiles, UnknownKind};
pub use quic::refuse_quic;
pub use recent::{RECENT_SOCKET, recent_connections};
pub use requested_host::{Incomplete, requested_host};
pub use rule::{Action, App, Connection, Destination, Host, Rule};
pub use rules::{InvalidLine, Rules};
pub use rules_file::RulesFile;
pub use sockets::{Socket, sockets};
