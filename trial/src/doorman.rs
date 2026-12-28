//! Doorman's own code, used here as it is in the app, and the few types around it.

#[path = "../../src/quic.rs"]
pub mod quic;
#[path = "../../src/requested_host.rs"]
#[allow(dead_code)]
pub mod requested_host;
#[path = "../../src/throttle.rs"]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) mod throttle;

use std::fmt;
use std::str::FromStr;

/// In the app, this comes with much more.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Hostname(String);

impl Hostname {
    /// Whether it is the site, or belongs to it, such as `www.example.com` to `example.com`.
    pub fn is_of(&self, site: &str) -> bool {
        self.0.strip_suffix(site).is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
    }
}

impl FromStr for Hostname {
    type Err = ();

    fn from_str(text: &str) -> Result<Self, ()> {
        let is_name = |text: &str| text.bytes().all(|byte| byte.is_ascii_alphanumeric() || b".-_".contains(&byte));
        if text.is_empty() || !is_name(text) { Err(()) } else { Ok(Self(text.to_ascii_lowercase())) }
    }
}

impl fmt::Display for Hostname {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Speed(u64);

impl Speed {
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn bits_per_second(self) -> u64 {
        self.0
    }
}

/// For a site, or for a program with this in its path.
#[derive(Clone, Debug, PartialEq)]
pub struct SpeedLimit {
    pub what: String,
    pub speed: Speed,
}

impl FromStr for SpeedLimit {
    type Err = String;

    /// Such as `video.example=4`, in Mbit/s.
    fn from_str(text: &str) -> Result<Self, String> {
        let parts = text.split_once('=').and_then(|(what, speed)| Some((what, speed.parse::<f64>().ok()?)));
        match parts {
            Some((what, speed)) if speed > 0.0 => Ok(Self { what: what.into(), speed: Speed((speed * 1e6) as u64) }),
            _ => Err(format!("“{text}” is no speed limit, such as video.example=4")),
        }
    }
}
