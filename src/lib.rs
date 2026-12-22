//! The parts of Doorman that don't call macOS: the rules, the firewall's decisions, and reading what
//! apps and the kernel say. They build and test on Linux too.

mod activity;
mod data_use;
mod firewall;
mod names;
mod options;
mod pages;
mod profiles;
mod quic;
mod requested_host;
mod rule;
mod rules;
mod rules_file;
mod sockets;

pub use activity::{ACTIVITY_SOCKET, Activity};
pub use data_use::{DataUse, Day, size};
pub use firewall::{Answer, Firewall, Mac, Origin, Scope};
pub use names::{AppPath, Hostname, Invalid, ProfileName};
pub use options::{Command, Options, RULES, Usage};
pub use pages::{Desktop, PageAnswer, Pages};
pub use profiles::{Kind, Profile, Profiles, UnknownKind};
pub use quic::refuse_quic;
pub use requested_host::{Incomplete, requested_host};
pub use rule::{Action, App, Connection, Destination, Host, Rule};
pub use rules::{InvalidLine, Rules};
pub use rules_file::RulesFile;
pub use sockets::{Socket, sockets};
