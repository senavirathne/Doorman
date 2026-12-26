//! Profiles that Doorman uses by itself, at set times and on chosen networks.

use std::fs;
use std::path::PathBuf;

use doorman::{
    Automatic, Choice, Kind, Moment, Network, Profile, ProfileName, Profiles, Reason, Router, Rules, Schedule, Switch,
    Timetable,
};

fn at(time: &str) -> Moment {
    format!("{time}:00").parse().unwrap()
}

/// 2026-12-21 is a Monday.
#[test]
fn a_schedule_has_days_and_hours() {
    let includes = |schedule: &str, time: &str| schedule.parse::<Schedule>().unwrap().includes(at(time));
    assert!(includes("mon tue 09:00-17:00", "2026-12-21 09:00"));
    assert!(includes("mon tue 09:00-17:00", "2026-12-22 16:59"));
    assert!(!includes("mon tue 09:00-17:00", "2026-12-22 17:00"));
    assert!(!includes("mon tue 09:00-17:00", "2026-12-22 08:59"));
    assert!(!includes("mon tue 09:00-17:00", "2026-12-23 12:00"));
}

/// A night belongs to the day on which it begins.
#[test]
fn a_schedule_can_go_past_midnight() {
    let includes = |time: &str| "fri 22:00-06:00".parse::<Schedule>().unwrap().includes(at(time));
    assert!(includes("2026-12-25 23:00") && includes("2026-12-26 05:59"));
    assert!(!includes("2026-12-25 05:00") && !includes("2026-12-26 06:00") && !includes("2026-12-26 23:00"));
    let sunday = "sun 22:00-06:00".parse::<Schedule>().unwrap();
    assert!(sunday.includes(at("2026-12-28 01:00")), "Monday follows Sunday");
    let whole_day = "sat 00:00-00:00".parse::<Schedule>().unwrap();
    assert!(whole_day.includes(at("2026-12-26 13:00")) && !whole_day.includes(at("2026-12-27 00:00")));
}

/// Such as for a journey.
#[test]
fn a_schedule_can_be_for_a_date() {
    let journey: Schedule = "2026-12-24 18:00 to 2026-12-27 08:00".parse().unwrap();
    for (time, is_included) in [
        ("2026-12-24 17:59", false),
        ("2026-12-24 18:00", true),
        ("2026-12-26 03:00", true),
        ("2026-12-27 08:00", false),
        ("2027-12-25 12:00", false),
    ] {
        assert_eq!(journey.includes(at(time)), is_included, "{time}");
    }
    assert!(!journey.has_ended(at("2026-12-27 07:59")) && journey.has_ended(at("2026-12-27 08:00")));
    assert!(!"mon 09:00-17:00".parse::<Schedule>().unwrap().has_ended(at("2036-01-01 00:00")), "it comes back");
}

#[test]
fn a_schedule_is_a_line_in_the_file() {
    for (text, normal) in [
        ("mon tue 09:00-17:00", "mon tue 09:00-17:00"),
        ("sun mon-wed 9:00-17:30", "mon tue wed sun 09:00-17:30"),
        ("daily 22:00-06:00", "mon tue wed thu fri sat sun 22:00-06:00"),
        ("2026-12-24 18:00 to 2026-12-27 8:00", "2026-12-24 18:00 to 2026-12-27 08:00"),
        ("2026-12-24 18:00-23:00", "2026-12-24 18:00 to 2026-12-24 23:00"),
        ("2026-12-31 18:00-02:00", "2026-12-31 18:00 to 2027-01-01 02:00"),
        ("2026-12-24 00:00-24:00", "2026-12-24 00:00 to 2026-12-24 24:00"),
        ("2026-12-24 18:00 to 2027-01-01 00:00", "2026-12-24 18:00 to 2026-12-31 24:00"),
        ("2026-12-24 18:00 to 2026-12-31 24:00", "2026-12-24 18:00 to 2026-12-31 24:00"),
        ("sat 00:00-24:00", "sat 00:00-24:00"),
        ("sat 00:00-00:00", "sat 00:00-24:00"), // from older versions
        ("fri 18:00-0:00", "fri 18:00-24:00"),
    ] {
        assert_eq!(text.parse::<Schedule>().unwrap().to_string(), normal);
    }
    for wrong in [
        "",
        "09:00-17:00",
        "mon",
        "mon 09:00",
        "mon 09:00-24:01",
        "mon 9-17",
        "someday 09:00-17:00",
        "wed-mon 09:00-17:00",
        "2026-12-24",
        "2026-12-24 18:00",
        "2026-12-32 18:00-19:00",
        "2026-12-24 mon 18:00-19:00",
        "2026-12-27 18:00 to 2026-12-24 08:00",
        "2026-12-24 18:00 to 2026-12-24 18:00",
        "2026-12-24 24:00 to 2026-12-25 18:00",
        "2026-12-24 18:00 to 2026-12-24 24:01",
    ] {
        assert!(wrong.parse::<Schedule>().is_err(), "{wrong:?}");
    }
    let file = "# mine\nuse mon tue 09:00-17:00\nblock * *\nuse 2026-12-24 18:00 to 2026-12-27 08:00\n";
    let mut rules: Rules = file.parse().unwrap();
    let schedules: Vec<String> = rules.schedules().map(ToString::to_string).collect();
    assert_eq!(schedules, ["mon tue 09:00-17:00", "2026-12-24 18:00 to 2026-12-27 08:00"]);
    assert_eq!(rules.to_string(), file);
    rules.add_schedule("sat 10:00-11:00".parse().unwrap());
    rules.add_schedule("mon tue 09:00-17:00".parse().unwrap()); // it is there already
    assert_eq!(rules.to_string(), format!("{file}use sat 10:00-11:00\n"));
    assert!(rules.remove_schedules(|schedule| schedule.to_string().starts_with("mon")));
    assert!(!rules.remove_schedules(|schedule| schedule.to_string().starts_with("mon")));
    assert!(rules.remove_schedules(|_| true));
    assert_eq!((rules.schedules().count(), rules.to_string().as_str()), (0, "# mine\nblock * *\n"));
}

/// Versions up to 0.7.5 read these files too, but not 24:00 behind a date.
#[test]
fn midnight_on_a_date_is_written_as_before() {
    let file = "use 2026-12-24 18:00 to 2027-01-01 00:00\nuse sat 00:00-24:00\n";
    assert_eq!(file.parse::<Rules>().unwrap().to_string(), file);
    let old: Rules = "use sat 00:00-00:00\nuse sat 10:00-10:00\n".parse().unwrap();
    assert_eq!(old.to_string(), "use sat 00:00-24:00\nuse sat 10:00-10:00\n");
    let whole_day = old.schedules().next().unwrap();
    assert!(whole_day.includes(at("2026-12-26 00:00")) && whole_day.includes(at("2026-12-26 23:59")));
}

/// A folder of its own for each test, removed afterwards.
struct Folder(PathBuf);

impl Folder {
    /// With the profiles Default, in use, Work on weekdays from 9 to 17 and Night from 22 to 6.
    fn new(name: &str) -> Self {
        let folder = Self::with_one_profile(name);
        for (name, schedule) in [("Work", "mon-fri 09:00-17:00"), ("Night", "daily 22:00-06:00")] {
            folder.profiles().add(&profile(name), Kind::AllowList).unwrap();
            folder.add(name, schedule);
        }
        folder
    }

    /// As on the first day.
    fn with_one_profile(name: &str) -> Self {
        let folder = Self(std::env::temp_dir().join(format!("doorman-automatic-{name}-{}", std::process::id())));
        fs::create_dir_all(&folder.0).unwrap();
        fs::write(folder.0.join("doorman.rules"), "allow * *\n").unwrap();
        folder
    }

    fn add(&self, choice: &str, schedule: &str) {
        let times = self.profiles().times_of(&choice.parse().unwrap()).unwrap();
        times.change(|times| times.add_schedule(schedule.parse().unwrap())).unwrap();
    }

    fn schedules(&self, choice: &str) -> Vec<String> {
        let times = self.profiles().times_of(&choice.parse().unwrap()).unwrap().load().unwrap();
        times.schedules().map(ToString::to_string).collect()
    }

    fn profiles(&self) -> Profiles {
        Profiles::new(self.0.join("doorman.rules"))
    }

    fn in_use(&self) -> String {
        let (profiles, is_off) = (self.profiles().list().unwrap(), self.profiles().is_off());
        let in_use: Vec<String> =
            profiles.iter().filter(|profile| profile.is_in_use).map(|profile| profile.name.to_string()).collect();
        assert_eq!(in_use.len(), usize::from(!is_off), "{in_use:?}");
        in_use.into_iter().next().unwrap_or("Off".to_string())
    }

    /// What is in use after a check at each of these times.
    fn check(&self, automatic: &mut Automatic, times: &[&str]) -> Vec<String> {
        let check = |time: &&str| {
            automatic.check(at(&format!("2026-12-{time}")), &[]).unwrap();
            self.in_use()
        };
        times.iter().map(check).collect()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn profile(name: &str) -> ProfileName {
    name.parse().unwrap()
}

fn choice(name: &str) -> Choice {
    name.parse().unwrap()
}

#[test]
fn a_profile_is_in_use_at_its_times_and_the_one_before_comes_back() {
    let folder = Folder::new("times");
    let mut automatic = Automatic::new(folder.profiles());
    let times = ["21 08:59", "21 09:00", "21 16:59", "21 17:00", "21 22:00", "22 05:59", "22 06:00", "22 09:30"];
    let expected = ["Default", "Work", "Work", "Default", "Night", "Night", "Default", "Work"];
    assert_eq!(folder.check(&mut automatic, &times), expected);
    let mut check = |time: &str| automatic.check(at(&format!("2026-12-{time}")), &[]).unwrap();
    assert_eq!(check("22 17:00"), Some(Switch { to: choice("Default"), reason: Reason::TimeIsOver }));
    assert_eq!(check("22 17:01"), None);
    let until = Some(at("2026-12-23 06:00"));
    assert_eq!(check("22 22:00"), Some(Switch { to: choice("Night"), reason: Reason::Time { until } }));
}

#[test]
fn a_choice_by_hand_stays_until_the_next_change() {
    let folder = Folder::new("by-hand");
    let mut automatic = Automatic::new(folder.profiles());
    assert_eq!(folder.check(&mut automatic, &["21 09:00"]), ["Work"]);
    folder.profiles().switch_to(&profile("Default")).unwrap();
    assert_eq!(folder.check(&mut automatic, &["21 12:00", "21 17:00", "21 22:00"]), ["Default", "Default", "Night"]);
    folder.profiles().switch_to(&profile("Work")).unwrap();
    assert_eq!(folder.check(&mut automatic, &["22 06:00", "22 12:00"]), ["Work", "Work"]);
}

/// So one profile is enough for a schedule.
#[test]
fn doorman_can_be_off_at_set_times() {
    let folder = Folder::with_one_profile("off-times");
    folder.add("off", "mon-fri 12:00-13:00");
    let mut automatic = Automatic::new(folder.profiles());
    let times = ["21 11:59", "21 12:00", "21 12:59", "21 13:00", "22 12:30"];
    assert_eq!(folder.check(&mut automatic, &times), ["Default", "Off", "Off", "Default", "Off"]);
    assert_eq!(folder.profiles().current().unwrap(), profile("Default"), "that is the one to go back to");
    let mut check = |time: &str| automatic.check(at(&format!("2026-12-{time}")), &[]).unwrap();
    assert_eq!(check("22 13:00"), Some(Switch { to: choice("Default"), reason: Reason::TimeIsOver }));
    let until = Some(at("2026-12-23 13:00"));
    assert_eq!(check("23 12:00"), Some(Switch { to: Choice::Off, reason: Reason::Time { until } }));
    folder.profiles().switch_on().unwrap();
    assert_eq!((check("23 12:30"), folder.in_use()), (None, "Default".to_string()), "someone has chosen that");
    assert_eq!((check("23 13:00"), folder.in_use()), (None, "Default".to_string()));
}

/// Someone who has only one profile can also have it just for work.
#[test]
fn off_by_hand_stays_until_the_next_change_too() {
    let folder = Folder::with_one_profile("off-by-hand");
    folder.add("Default", "mon-fri 09:00-17:00");
    folder.profiles().switch_off().unwrap();
    let mut automatic = Automatic::new(folder.profiles());
    assert_eq!(folder.check(&mut automatic, &["21 08:59", "21 09:00", "21 17:00"]), ["Off", "Default", "Off"]);
    let mut check = |time: &str| automatic.check(at(&format!("2026-12-{time}")), &[]).unwrap();
    let until = Some(at("2026-12-22 17:00"));
    assert_eq!(check("22 09:00"), Some(Switch { to: choice("Default"), reason: Reason::Time { until } }));
    assert_eq!(check("22 17:00"), Some(Switch { to: Choice::Off, reason: Reason::TimeIsOver }));

    check("23 09:00");
    folder.profiles().switch_off().unwrap();
    assert_eq!((check("23 12:00"), folder.in_use()), (None, "Off".to_string()));
    assert_eq!((check("23 17:00"), folder.in_use()), (None, "Off".to_string()));
    assert_eq!(check("24 09:00").map(|switch| switch.to), Some(choice("Default")));
}

/// Off is no profile, so another one waits behind it.
#[test]
fn doorman_goes_on_with_the_right_profile_after_off() {
    let folder = Folder::new("after-off");
    let mut automatic = Automatic::new(folder.profiles());
    assert_eq!(folder.check(&mut automatic, &["21 09:00"]), ["Work"]);
    folder.profiles().switch_off().unwrap();
    folder.profiles().switch_on().unwrap();
    assert_eq!(folder.in_use(), "Work", "it is still time for that");
    folder.profiles().switch_off().unwrap();
    assert_eq!(folder.check(&mut automatic, &["21 17:00"]), ["Off"]);
    folder.profiles().switch_on().unwrap();
    assert_eq!(folder.in_use(), "Default", "the time for the other one is over");

    folder.add("off", "tue 12:00-13:00");
    folder.add("off", "tue 17:00-18:00");
    let times = ["22 09:00", "22 12:00", "22 13:00", "22 17:00"];
    assert_eq!(folder.check(&mut automatic, &times), ["Work", "Off", "Work", "Off"]);
    assert_eq!(folder.profiles().current().unwrap(), profile("Default"));
    assert_eq!(folder.check(&mut automatic, &["22 18:00", "22 22:00"]), ["Default", "Night"]);
    folder.profiles().switch_off().unwrap();
    assert_eq!(folder.check(&mut automatic, &["23 06:00", "23 09:00", "23 17:00"]), ["Off", "Work", "Off"]);
    folder.profiles().switch_to(&profile("Night")).unwrap();
    assert_eq!(folder.check(&mut automatic, &["23 18:00", "24 09:00", "24 17:00"]), ["Night", "Work", "Night"]);
}

/// The Mac can be off when a time ends.
#[test]
fn a_restart_changes_nothing() {
    let folder = Folder::new("restart");
    assert_eq!(folder.check(&mut Automatic::new(folder.profiles()), &["21 16:00"]), ["Work"]);
    assert_eq!(folder.check(&mut Automatic::new(folder.profiles()), &["21 16:30"]), ["Work"]);
    assert_eq!(folder.check(&mut Automatic::new(folder.profiles()), &["21 19:00"]), ["Default"]);

    folder.add("off", "tue 12:00-13:00");
    for (time, expected) in [("22 12:00", "Off"), ("22 12:30", "Off"), ("22 14:00", "Work")] {
        assert_eq!(folder.check(&mut Automatic::new(folder.profiles()), &[time]), [expected]);
    }
    folder.profiles().switch_off().unwrap();
    for (time, expected) in [("22 15:00", "Off"), ("22 18:00", "Off"), ("22 23:00", "Night"), ("23 07:00", "Off")] {
        assert_eq!(folder.check(&mut Automatic::new(folder.profiles()), &[time]), [expected], "{time}");
    }
}

/// So the Mac can restart, or Doorman can update itself, in the middle of a time.
#[test]
fn a_choice_by_hand_stays_after_a_restart_too() {
    let folder = Folder::new("choice-and-restart");
    folder.add("Default", "sat 09:00-17:00");
    folder.add("off", "sun 09:00-17:00");
    let check = |time: &str| folder.check(&mut Automatic::new(folder.profiles()), &[time]).remove(0);
    assert_eq!(check("22 09:00"), "Work");
    folder.profiles().switch_to(&profile("Default")).unwrap();
    assert_eq!([check("22 10:00"), check("22 17:00"), check("23 09:00")], ["Default", "Default", "Work"]);
    assert_eq!([check("23 17:00"), check("26 09:00")], ["Default", "Default"], "that is in use already");
    folder.profiles().switch_off().unwrap();
    assert_eq!([check("26 10:00"), check("26 17:00")], ["Off", "Off"]);
    folder.profiles().switch_on().unwrap();
    assert_eq!(check("27 09:00"), "Off");
    folder.profiles().switch_on().unwrap();
    assert_eq!([check("27 10:00"), check("27 17:00")], ["Default", "Default"]);
}

/// Then the one that began later wins, as a break does at work, and the other one follows if it still has time.
#[test]
fn times_can_overlap() {
    let folder = Folder::new("overlap");
    folder.add("Work", "mon-fri 16:00-23:00");
    folder.profiles().add(&profile("Zumba"), Kind::BlockList).unwrap();
    folder.add("Zumba", "mon 12:00-13:00");
    let times = ["21 11:59", "21 12:00", "21 13:00", "21 21:00", "21 22:30", "21 23:30", "22 06:00"];
    let expected = ["Work", "Zumba", "Work", "Work", "Night", "Night", "Default"];
    assert_eq!(folder.check(&mut Automatic::new(folder.profiles()), &times), expected);
}

/// Otherwise the usual week would go on during a journey.
#[test]
fn a_date_comes_before_the_days_of_the_week() {
    let folder = Folder::new("date");
    folder.profiles().add(&profile("Travel"), Kind::AllowList).unwrap();
    folder.add("Travel", "2026-12-21 18:00 to 2026-12-23 12:00");
    folder.add("Travel", "2026-12-24 10:00-11:00");
    let times = ["21 12:00", "21 18:00", "21 22:30", "22 09:30", "23 11:59", "23 12:00"];
    let expected = ["Work", "Travel", "Travel", "Travel", "Travel", "Work"];
    let mut automatic = Automatic::new(folder.profiles());
    assert_eq!(folder.check(&mut automatic, &times), expected);
    assert_eq!(folder.schedules("Travel"), ["2026-12-24 10:00 to 2026-12-24 11:00"], "the first one is over");
    assert_eq!(folder.check(&mut automatic, &["24 10:30", "25 23:00"]), ["Travel", "Night"]);
    assert!(folder.schedules("Travel").is_empty() && folder.schedules("Work").len() == 1);

    folder.add("off", "2026-12-26 10:00-11:00");
    assert_eq!(folder.check(&mut automatic, &["26 10:30", "26 11:00"]), ["Off", "Default"]);
    assert!(folder.schedules("off").is_empty());
}

/// It names the time at which something changes, rather than the end of a day.
#[test]
fn says_until_when_a_profile_is_in_use_and_what_comes_next() {
    let folder = Folder::new("plan");
    folder.add("Work", "sat-sun 00:00-24:00");
    let profiles = folder.profiles().list().unwrap();
    let plan = Timetable::new(&profiles, &[]);
    let at_time = |time: &str| {
        let time = at(&format!("2026-12-{time}"));
        let change = plan.next_change(time).map(|time| time.to_string()[8..16].to_string());
        (plan.at(time).map(ToString::to_string), change)
    };
    let some = |text: &str| Some(text.to_string());
    assert_eq!(at_time("21 08:00"), (None, some("21 09:00")));
    assert_eq!(at_time("21 12:00"), (some("Work"), some("21 17:00")));
    assert_eq!(at_time("25 23:00"), (some("Night"), some("26 00:00")), "Work begins later");
    assert_eq!(at_time("26 10:00"), (some("Work"), some("26 22:00")));
    assert_eq!(at_time("27 01:00"), (some("Work"), some("27 22:00")), "a new day of the same profile changes nothing");
    let nothing = Timetable::new(&profiles[..1], &[]);
    assert_eq!((nothing.at(at("2026-12-21 12:00")), nothing.next_change(at("2026-12-21 12:00"))), (None, None));
    let always = ["mon-sun 00:00-24:00"].map(|text| text.parse().unwrap()).to_vec();
    let always = [Profile { schedules: always, ..profiles[0].clone() }];
    assert_eq!(Timetable::new(&always, &[]).next_change(at("2026-12-21 12:00")), None, "nothing ever changes");
    let off = ["mon-sun 00:00-24:00", "mon 12:00-13:00"].map(|text| text.parse().unwrap());
    let with_off = Timetable::new(&always, &off);
    let monday = |time: &str| with_off.at(at(&format!("2026-12-21 {time}"))).map(ToString::to_string);
    assert_eq!([monday("11:00"), monday("12:00")], [some("Default"), some("Off")], "a profile comes before Off");
}

#[test]
fn a_switch_is_one_line() {
    for line in ["until 2026-12-21 17:00:00 Travel light", "always Work", "again Default", "network Hotel", "again Off"]
    {
        assert_eq!(line.parse::<Switch>().unwrap().to_string(), line);
    }
    for wrong in ["", "Work", "until 17:00 Work", "until 2026-12-21 17:00:00", "later Work"] {
        assert!(wrong.parse::<Switch>().is_err(), "{wrong:?}");
    }
}

#[test]
fn people_read_the_days_and_not_their_short_names() {
    let now = at("2026-12-21 12:00");
    for (schedule, text) in [
        ("mon-fri 09:00-17:00", "Monday to Friday, 09:00 to 17:00"),
        ("daily 22:00-06:00", "Every day, 22:00 to 06:00"),
        ("sat sun 00:00-24:00", "Saturday and Sunday, all day"),
        ("mon wed sat-sun 08:00-12:00", "Monday, Wednesday, Saturday and Sunday, 08:00 to 12:00"),
        ("2026-12-21 18:00-23:00", "today 18:00 to 23:00"),
        ("fri 18:00-24:00", "Friday, 18:00 to 24:00"),
        ("2026-12-21 18:00-24:00", "today 18:00 to 24:00"),
        ("2026-12-24 18:00 to 2026-12-28 00:00", "24 December 18:00 to 27 December 24:00"),
        ("2026-12-21 18:00 to 2027-01-03 00:00", "today 18:00 to 2 January 2027 24:00"),
        ("2026-12-24 18:00 to 2026-12-27 08:00", "24 December 18:00 to 27 December 08:00"),
        ("2027-01-02 18:00-02:00", "2 January 2027 18:00 to 3 January 2027 02:00"),
    ] {
        assert_eq!(schedule.parse::<Schedule>().unwrap().label(now), text);
    }
}

#[test]
fn a_profile_that_is_gone_is_no_problem() {
    let folder = Folder::new("gone");
    let mut automatic = Automatic::new(folder.profiles());
    folder.profiles().add(&profile("Before"), Kind::BlockList).unwrap();
    folder.profiles().switch_to(&profile("Before")).unwrap();
    assert_eq!(folder.check(&mut automatic, &["21 09:00"]), ["Work"]);
    folder.profiles().remove(&profile("Before")).unwrap();
    assert_eq!(folder.check(&mut automatic, &["21 17:00", "21 22:00"]), ["Work", "Night"]);
}

const HOME: &str = "a4:91:b1:00:11:22 Home";
const HOTEL: &str = "02:00:00:aa:bb:cc Hotel Zur Post";

fn network(text: &str) -> Network {
    text.parse().unwrap()
}

#[test]
fn a_network_is_a_line_in_the_file() {
    let file = format!("block * *\nuse network {HOME}\nuse network {HOTEL}\n");
    let rules: Rules = file.parse().unwrap();
    assert_eq!(rules.networks().cloned().collect::<Vec<_>>(), [network(HOME), network(HOTEL)]);
    assert_eq!(rules.to_string(), file);
    assert!("use network Home\n".parse::<Rules>().is_err());
}

#[test]
fn a_profile_is_in_use_on_its_networks() {
    let folder = Folder::new("networks");
    let profiles = folder.profiles();
    profiles.add(&profile("Travel"), Kind::AllowList).unwrap();
    profiles.add_network(&profile("Travel"), network(HOTEL)).unwrap();
    let mut automatic = Automatic::new(folder.profiles());
    let mut check = |routers: &[Router]| {
        automatic.check(at("2026-12-20 12:00"), routers).unwrap();
        folder.in_use()
    };
    let (home, hotel) = (network(HOME).router, network(HOTEL).router);
    assert_eq!(check(&[home]), "Default");
    assert_eq!(check(&[hotel]), "Travel");
    assert_eq!(check(&[]), "Travel", "nothing can connect between two networks, so nothing changes");
    assert_eq!(check(&[hotel, home]), "Travel", "a Mac can be on two networks");
    assert_eq!(check(&[home]), "Default");
    folder.profiles().switch_off().unwrap();
    assert_eq!([check(&[]), check(&[home]), check(&[hotel]), check(&[home])], ["Off", "Off", "Travel", "Off"]);
}

#[test]
fn a_network_has_one_profile() {
    let folder = Folder::new("one-profile");
    let profiles = folder.profiles();
    profiles.add_network(&profile("Work"), network(HOME)).unwrap();
    profiles.add_network(&profile("Work"), network(HOTEL)).unwrap();
    profiles.add_network(&profile("Night"), network("a4:91:b1:00:11:22 At home")).unwrap();
    let networks = |name: &str| {
        let profile = profiles.list().unwrap().into_iter().find(|other| other.name == profile(name)).unwrap();
        profile.networks.iter().map(ToString::to_string).collect::<Vec<_>>()
    };
    assert_eq!(
        (networks("Work"), networks("Night")),
        (vec![HOTEL.to_string()], vec!["a4:91:b1:00:11:22 At home".into()])
    );
    assert!(profiles.remove_network(&profile("Work"), "Hotel Zur Post").unwrap());
    assert!(!profiles.remove_network(&profile("Work"), "Hotel Zur Post").unwrap());
    assert!(networks("Work").is_empty());
}
