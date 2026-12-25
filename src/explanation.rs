//! Why Doorman has blocked a connection, and whether that was probably a mistake. This only advises: what happens is up
//! to the rules, and so to the user.

use std::fmt::{self, Display};

use crate::blocklists::title;
use crate::{
    Action, App, Destination, ListSource, LoggedConnection, Ownership, Purpose, Role, Rule, Rules, Signer, Source,
    is_browser,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Explanation {
    pub blocked: LoggedConnection,
    pub ownership: Ownership,
    /// What the host is for, and who says so. None if nobody does.
    pub role: Option<(Role, Source)>,
    pub cause: Cause,
    pub advice: Advice,
}

/// What has blocked it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cause {
    /// The purpose is None for a list that someone has added.
    List {
        title: String,
        purpose: Option<Purpose>,
    },
    Rule(Rule),
    /// The app isn't on the list of those that may connect.
    NotAllowed,
    /// Nothing that the rules say now, such as a data limit or a rule that has ended.
    Past,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Advice {
    /// It protects the user, whatever else is known.
    Keep,
    /// The app works without it.
    Fine,
    /// It is probably a mistake of the list.
    Review,
    /// Someone has decided that.
    OwnChoice,
    Unclear,
}

impl Explanation {
    /// The rules are those that apply now. They can be others than when Doorman blocked it.
    pub fn of(blocked: &LoggedConnection, rules: &Rules) -> Self {
        let ownership = Ownership::of(blocked.signer.as_ref(), blocked.host.as_ref());
        let role = blocked.host.as_ref().and_then(Role::of);
        let cause = Cause::of(blocked, rules);
        let advice = cause.advice(role.map(|(role, _)| role), ownership);
        Self { blocked: blocked.clone(), ownership, role, cause, advice }
    }

    /// What people call the app.
    pub fn app(&self) -> &str {
        self.blocked.program.name()
    }

    pub fn headline(&self) -> &'static str {
        match (self.advice, &self.cause) {
            (Advice::Keep, _) => "Keep this blocked.",
            (Advice::Fine, _) => "This block is fine.",
            (Advice::Review, _) => "This may be a mistake in the list.",
            (Advice::OwnChoice, Cause::Past) => "A limit or an earlier rule has blocked this.",
            (Advice::OwnChoice, _) => "You have decided this.",
            (Advice::Unclear, _) => "Doorman can’t tell whether this is right.",
        }
    }

    pub fn reason(&self) -> String {
        let (app, has_name) = (self.app(), self.blocked.host.is_some());
        match self.advice {
            // A page led there, and not the app itself.
            Advice::Keep if is_browser(&self.blocked.program) => {
                format!("It is on a list against phishing and scams. A page in {app} led there.")
            }
            Advice::Keep => format!(
                "It is on a list against phishing and scams. If you don’t know why {app} connects there, think about \
                 whether you need this app."
            ),
            Advice::Fine => format!("{app} should work without it."),
            Advice::Review => match (self.role, self.ownership) {
                (Some((_, Source::Company(company, _))), Ownership::Same(owner)) if company == owner => {
                    format!("{company} says that its apps use this host.")
                }
                (Some(_), _) => "Apps usually need such a host.".to_string(),
                (None, _) => format!(
                    "The host seems to belong to the maker of {app}. That alone doesn’t make it harmless, because a \
                     company can collect data there too."
                ),
            },
            Advice::OwnChoice => match &self.cause {
                Cause::List { title, .. } => format!("You use the list {title}."),
                Cause::Rule(rule) => format!("Your rule is: {rule}"),
                Cause::NotAllowed => "In this profile, only the apps on its list may connect.".to_string(),
                Cause::Past => "The rules that apply now don’t block it.".to_string(),
            },
            Advice::Unclear => match self.ownership {
                _ if self.role.is_some() => "Some apps need such a host, and others work without it.".to_string(),
                _ if !has_name => {
                    format!("{app} has used an address without a name, and that doesn’t say who is there.")
                }
                Ownership::Rented(company) => {
                    format!("Everyone can rent a place at {company}, and the name doesn’t say who has done that here.")
                }
                _ => "Doorman knows too little about this host. An AI may know more.".to_string(),
            },
        }
    }

    /// Who made the app, as its certificate says.
    pub fn maker(&self) -> String {
        match &self.blocked.signer {
            Some(Signer::Nobody) => "Unknown, because nobody has signed it".to_string(),
            Some(signer) => signer.to_string(),
            None => "Unknown".to_string(),
        }
    }

    /// What someone notices while it is blocked. None if nobody can say.
    pub fn loss(&self) -> Option<&'static str> {
        let is_own = matches!(self.ownership, Ownership::Same(_) | Ownership::Probably);
        self.role.map(|(role, _)| role.loss()).or(is_own.then(|| Role::Service.loss()))
    }
}

impl Cause {
    fn of(blocked: &LoggedConnection, rules: &Rules) -> Self {
        if let Some(list) = &blocked.list {
            let purpose = list.parse().ok().and_then(|source: ListSource| source.purpose());
            return Self::List { title: title(list), purpose };
        }
        let everything = |rule: &Rule| rule.app == App::Any && rule.destination == Destination::EVERYTHING;
        match rules.deciding_rule(&blocked.connection()).filter(|rule| rule.action == Action::Block) {
            Some(rule) if everything(rule) => Self::NotAllowed,
            Some(rule) => Self::Rule(rule.clone()),
            None => Self::Past,
        }
    }

    /// Only the lists against ads, and those that someone has added, can hit what an app needs by mistake. Whoever uses
    /// one of the others wants exactly that.
    fn advice(&self, role: Option<Role>, ownership: Ownership) -> Advice {
        let is_own = matches!(ownership, Ownership::Same(_) | Ownership::Probably);
        match (self, role) {
            (Self::List { purpose: Some(Purpose::Scams), .. }, _) => Advice::Keep,
            (Self::List { purpose: Some(Purpose::Ads) | None, .. }, role) => match role {
                Some(role) if role.is_optional() => Advice::Fine,
                Some(role) if role.is_needed() => Advice::Review,
                None if is_own => Advice::Review,
                _ => Advice::Unclear,
            },
            _ => Advice::OwnChoice,
        }
    }
}

/// What the page says after `Blocked by`.
impl Display for Cause {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::List { title, .. } => write!(formatter, "The list {title}"),
            Self::Rule(rule) => write!(formatter, "Your rule {rule}"),
            Self::NotAllowed => formatter.write_str("The profile, because the app isn’t on its list"),
            Self::Past => formatter.write_str("A data limit, or a rule that has ended"),
        }
    }
}

/// For the command.
impl Display for Explanation {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let Self { blocked, role, cause, ownership, .. } = self;
        let (app, to) = (self.app(), blocked.place());
        writeln!(formatter, "{app} couldn’t connect to {to}.\n\n{} {}\n", self.headline(), self.reason())?;
        writeln!(formatter, "App by      {}", self.maker())?;
        writeln!(formatter, "Host of     {ownership}")?;
        if let Some((role, source)) = role {
            writeln!(formatter, "What for    {}\n            {source}", role.purpose())?;
        }
        writeln!(formatter, "Blocked by  {cause}")?;
        self.loss().map_or(Ok(()), |loss| writeln!(formatter, "Without it  {loss}"))
    }
}
