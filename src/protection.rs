use std::fmt;
use std::str::FromStr;

use crate::{Invalid, system};

/// How much Doorman can do while it is on. On a Mac, that is always everything.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Protection {
    #[default]
    Everything,
    /// The connections of apps don't get to Doorman, so it can only block them as a whole.
    OnlyApps(Obstacle),
    /// The same in strict mode, so nothing gets to the internet.
    Nothing(Obstacle),
}

/// What keeps the connections from Doorman.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Obstacle {
    /// Such as a VPN that was there before Doorman.
    Program(String),
    /// The PC shares its internet connection, such as with a mobile hotspot.
    Sharing,
    Unknown,
}

impl Protection {
    pub fn title(&self) -> &'static str {
        match self {
            Self::Everything => "Doorman works fully again",
            Self::OnlyApps(_) => "Doorman can only block apps now",
            Self::Nothing(_) => "No app can connect now",
        }
    }

    /// Why that is, and what someone can do.
    pub fn text(&self) -> String {
        let (obstacle, effect) = match self {
            Self::Everything => return "All your rules apply.".to_string(),
            Self::OnlyApps(obstacle) => (obstacle, "So your rules for sites, speeds and data don’t work until"),
            Self::Nothing(Obstacle::Program(name)) => {
                return format!(
                    "{name} keeps apps from Doorman, and strict mode lets nothing past it. Restart the PC, and both work \
                     together."
                );
            }
            Self::Nothing(obstacle) => (obstacle, "Strict mode lets nothing past Doorman until"),
        };
        match obstacle {
            Obstacle::Program(name) => {
                format!("{name} keeps apps from Doorman. {effect} you restart the PC. Then both work together.")
            }
            Obstacle::Sharing => format!("This PC shares its internet connection. {effect} you turn that off."),
            Obstacle::Unknown => format!("Something keeps apps from Doorman. {effect} that ends."),
        }
    }
}

/// What it means for all apps that the firewall doesn't run.
pub(crate) fn without_firewall() -> &'static str {
    if system::is_shut_out() {
        "Doorman isn’t running, and strict mode is on. So nothing can connect until it runs again."
    } else {
        "Doorman isn’t running, so every app can connect."
    }
}

impl FromStr for Protection {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        let (what, obstacle) = text.split_once(' ').unwrap_or((text, ""));
        let obstacle = match obstacle.split_once(' ').unwrap_or((obstacle, "")) {
            ("program", name) if !name.is_empty() => Ok(Obstacle::Program(name.to_string())),
            ("sharing", "") => Ok(Obstacle::Sharing),
            ("unknown", "") => Ok(Obstacle::Unknown),
            _ => Err(Invalid),
        };
        match what {
            "everything" => Ok(Self::Everything),
            "only-apps" => obstacle.map(Self::OnlyApps),
            "nothing" => obstacle.map(Self::Nothing),
            _ => Err(Invalid),
        }
    }
}

/// On one line.
impl fmt::Display for Protection {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let (what, obstacle) = match self {
            Self::Everything => return formatter.write_str("everything"),
            Self::OnlyApps(obstacle) => ("only-apps", obstacle),
            Self::Nothing(obstacle) => ("nothing", obstacle),
        };
        match obstacle {
            Obstacle::Program(name) => {
                let name: Vec<&str> = name.split_whitespace().collect();
                write!(formatter, "{what} program {}", name.join(" "))
            }
            Obstacle::Sharing => write!(formatter, "{what} sharing"),
            Obstacle::Unknown => write!(formatter, "{what} unknown"),
        }
    }
}
