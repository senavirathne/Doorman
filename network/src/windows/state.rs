//! What Doorman can do right now.

/// How apps get to Doorman.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Each app that others let through.
    Open,
    /// Somebody blocks the way, such as a kill switch that came first, or Doorman itself has none. So it steps aside, and
    /// only blocks apps. The internet goes on as without it.
    Aside,
    /// The same in strict mode. Nothing gets out.
    Closed,
    /// Nobody needs Doorman now.
    Off,
}

/// What keeps apps from getting to Doorman.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Obstacle {
    /// A filter of another program, such as a VPN, with its name.
    Filter(String),
    /// Windows passes on the connection of somebody else, as in a mobile hotspot, and then sends everything over any card.
    Forwarding,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    pub access: Access,
    /// None while the access is open, and until Doorman knows it.
    pub obstacle: Option<Obstacle>,
}
