//! What Doorman tells people while they do something else.

use std::fmt;
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::str::FromStr;

use crate::{AppPath, Invalid, ProfileName};

/// Apps that can't connect because nobody has put them on the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockedApps(pub Vec<AppPath>);

impl BlockedApps {
    /// Has a running firewall tell about them, once a day about each. Returns when the firewall stops.
    pub fn watch(socket: impl AsRef<Path>, mut tell: impl FnMut(Self)) -> io::Result<()> {
        let mut firewall = UnixStream::connect(socket)?;
        writeln!(firewall, "news")?;
        for line in BufReader::new(firewall).lines() {
            if let Ok(apps) = line?.parse() {
                tell(apps);
            }
        }
        Ok(())
    }

    pub fn title(&self) -> String {
        let names: Vec<&str> = self.0.iter().map(AppPath::name).collect();
        match names[..] {
            [] => String::new(),
            [app] => format!("{app} can’t connect"),
            [first, second] => format!("{first} and {second} can’t connect"),
            [first, second, ref others @ ..] => format!("{first}, {second} and {} more can’t connect", others.len()),
        }
    }

    pub fn text(&self, profile: &ProfileName) -> String {
        match self.0[..] {
            [_] => format!("It isn’t on the list of the profile {profile}. Click to put it there."),
            _ => format!("They aren’t on the list of the profile {profile}. Click to choose from them."),
        }
    }
}

impl FromStr for BlockedApps {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        text.split('\t').map(str::parse).collect::<Result<_, _>>().map(Self)
    }
}

impl fmt::Display for BlockedApps {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let apps: Vec<&str> = self.0.iter().map(AppPath::as_str).collect();
        formatter.write_str(&apps.join("\t"))
    }
}
