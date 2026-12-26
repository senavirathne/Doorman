//! How the menu and the window look for the current user. Every program of the user can change this, so nothing here
//! is about what may connect.

use std::fmt::{self, Display};
use std::path::Path;
use std::str::FromStr;
use std::time::SystemTime;
use std::{fs, io};

use crate::{DataUse, Invalid, Speed};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub speed_unit: SpeedUnit,
    pub menu_data: MenuData,
    pub mode: Mode,
    /// Whether the menu stays open, in a window of its own.
    pub is_pinned: bool,
    pub theme: Theme,
    pub warnings: Warnings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    Speeds(SpeedUnit),
    MenuData(MenuData),
    Mode(Mode),
    Pin(bool),
    Theme(Theme),
    Warnings(Warnings),
}

/// Where the user sees what is worth a look.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Warnings {
    Off,
    /// In the window, under Privacy.
    #[default]
    List,
    /// There, and as a notification if it is almost certain. That isn't the default until few enough of them are wrong.
    Notify,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SpeedUnit {
    /// Megabits a second, as internet providers count.
    #[default]
    Bits,
    /// Megabytes a second.
    Bytes,
}

/// Each has a design of its own, for the menu and for the window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// What people need every day.
    #[default]
    Simple,
    /// Everything there is.
    Advanced,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Theme {
    /// Like everything else on this Mac.
    #[default]
    System,
    Light,
    Dark,
}

/// The time that the menu shows the apps' data of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MenuData {
    Session,
    #[default]
    Today,
    Month,
}

const FILE: &str = "settings";
const ON_OR_OFF: [&str; 2] = ["on", "off"];

impl Settings {
    /// Those in the user's folder. What is missing there, or a mistake, is as it was at first.
    pub fn load(folder: &Path) -> Self {
        fs::read_to_string(folder.join(FILE)).unwrap_or_default().as_str().into()
    }

    /// Each of them.
    pub(crate) fn all(&self) -> [Setting; 6] {
        let Self { speed_unit, menu_data, mode, is_pinned, theme, warnings } = *self;
        [
            Setting::Speeds(speed_unit),
            Setting::MenuData(menu_data),
            Setting::Mode(mode),
            Setting::Pin(is_pinned),
            Setting::Theme(theme),
            Setting::Warnings(warnings),
        ]
    }

    /// When something has changed the last time. None if nothing has.
    pub fn last_change(folder: &Path) -> Option<SystemTime> {
        fs::metadata(folder.join(FILE)).ok()?.modified().ok()
    }

    pub fn save(&self, folder: &Path) -> io::Result<()> {
        fs::create_dir_all(folder)?;
        fs::write(folder.join(FILE), self.to_string())
    }

    pub fn set(&mut self, setting: Setting) {
        match setting {
            Setting::Speeds(unit) => self.speed_unit = unit,
            Setting::MenuData(data) => self.menu_data = data,
            Setting::Mode(mode) => self.mode = mode,
            Setting::Pin(is_pinned) => self.is_pinned = is_pinned,
            Setting::Theme(theme) => self.theme = theme,
            Setting::Warnings(warnings) => self.warnings = warnings,
        }
    }
}

/// The text of the file.
impl From<&str> for Settings {
    fn from(text: &str) -> Self {
        let mut settings = Self::default();
        let lines = text.lines().filter_map(|line| line.split_once(' '));
        lines.filter_map(|(name, value)| Setting::parse(name, value).ok()).for_each(|setting| settings.set(setting));
        settings
    }
}

impl Setting {
    /// Says what is possible if the name or the value is wrong.
    pub fn parse(name: &str, value: &str) -> Result<Self, String> {
        match name {
            "speeds" => read(value, &SpeedUnit::ALL).map(Self::Speeds),
            "menu-data" => read(value, &MenuData::ALL).map(Self::MenuData),
            "mode" => read(value, &Mode::ALL).map(Self::Mode),
            "pin" => read(value, &ON_OR_OFF).map(|value| Self::Pin(value == ON_OR_OFF[0])),
            "theme" => read(value, &Theme::ALL).map(Self::Theme),
            "warnings" => read(value, &Warnings::ALL).map(Self::Warnings),
            _ => Err(format!("“{name}” isn’t a setting. These are: speeds, menu-data, mode, pin, theme, warnings.")),
        }
    }
}

/// Says what is possible if the text is something else.
pub(crate) fn read<T: Copy + Display>(text: &str, choices: &[T]) -> Result<T, String> {
    let names: Vec<String> = choices.iter().map(ToString::to_string).collect();
    let index = names.iter().position(|name| name == text);
    index.map(|index| choices[index]).ok_or_else(|| format!("“{text}” isn’t one of these: {}.", names.join(", ")))
}

impl Warnings {
    pub(crate) const ALL: [Self; 3] = [Self::Off, Self::List, Self::Notify];
}

impl Display for Warnings {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(match self {
            Self::Off => "off",
            Self::List => "list",
            Self::Notify => "notify",
        })
    }
}

impl SpeedUnit {
    pub(crate) const ALL: [Self; 2] = [Self::Bits, Self::Bytes];

    /// Such as `4.8 Mbit/s`. None if it is nothing to speak of.
    pub(crate) fn text(self, bytes_per_second: u64) -> Option<String> {
        let speed = bytes_per_second as f64 / self.bytes();
        let digits = if speed < 1.0 { 2 } else { usize::from(speed < 100.0) };
        (speed >= 0.01).then(|| format!("{speed:.digits$} {self}"))
    }

    pub(crate) fn text_or_zero(self, bytes_per_second: u64) -> String {
        self.text(bytes_per_second).unwrap_or_else(|| format!("0 {self}"))
    }

    /// Such as `3.3 Mbit/s`, or about `0.41 MB/s`.
    pub(crate) fn limit(self, speed: Speed) -> String {
        format!("{} {self}", self.rounded(speed, 100.0))
    }

    /// A number as someone would type it.
    pub(crate) fn number(self, speed: Speed) -> String {
        self.rounded(speed, 1e4).to_string()
    }

    fn rounded(self, speed: Speed, steps: f64) -> f64 {
        (speed.bits_per_second() as f64 / 8.0 / self.bytes() * steps).round() / steps
    }

    /// What someone has typed.
    pub(crate) fn speed(self, number: &str) -> Result<Speed, Invalid> {
        format!("{} {self}", number.trim()).parse()
    }

    fn bytes(self) -> f64 {
        match self {
            Self::Bits => 1e6 / 8.0,
            Self::Bytes => 1e6,
        }
    }
}

impl Mode {
    pub(crate) const ALL: [Self; 2] = [Self::Simple, Self::Advanced];
}

impl Theme {
    pub(crate) const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];
}

impl MenuData {
    pub(crate) const ALL: [Self; 3] = [Self::Session, Self::Today, Self::Month];

    pub(crate) fn of(self, data: &DataUse) -> u64 {
        match self {
            Self::Session => data.this_session,
            Self::Today => data.today,
            Self::Month => data.this_month,
        }
    }

    /// Such as in `5 MB today`.
    pub(crate) fn when(self) -> &'static str {
        match self {
            Self::Session => "this session",
            Self::Today => "today",
            Self::Month => "this month",
        }
    }

    pub(crate) fn next(self) -> Self {
        match self {
            Self::Session => Self::Today,
            Self::Today => Self::Month,
            Self::Month => Self::Session,
        }
    }
}

impl Display for Settings {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let Self { speed_unit, menu_data, mode, is_pinned, theme, warnings } = self;
        let pin = if *is_pinned { ON_OR_OFF[0] } else { ON_OR_OFF[1] };
        writeln!(
            formatter,
            "speeds {speed_unit}\nmenu-data {menu_data}\nmode {mode}\npin {pin}\ntheme {theme}\nwarnings {warnings}"
        )
    }
}

impl Display for SpeedUnit {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(if *self == Self::Bits { "Mbit/s" } else { "MB/s" })
    }
}

impl Display for Mode {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(if *self == Self::Simple { "simple" } else { "advanced" })
    }
}

impl Display for Theme {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        })
    }
}

impl Display for MenuData {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(match self {
            Self::Session => "session",
            Self::Today => "today",
            Self::Month => "month",
        })
    }
}

impl FromStr for SpeedUnit {
    type Err = Invalid;

    fn from_str(text: &str) -> Result<Self, Invalid> {
        read(text, &Self::ALL).map_err(|_| Invalid)
    }
}
