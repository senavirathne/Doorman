//! Profiles that Doorman uses by itself, at set times and on chosen networks.

use std::fs;
use std::path::PathBuf;

use doorman::{Automatic, Kind, Moment, Network, ProfileName, Profiles, Router, Rules, Schedule};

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

#[test]
fn a_schedule_is_a_line_in_the_file() {
    for (text, normal) in [
        ("mon tue 09:00-17:00", "mon tue 09:00-17:00"),
        ("sun mon-wed 9:00-17:30", "mon tue wed sun 09:00-17:30"),
        ("daily 22:00-06:00", "mon tue wed thu fri sat sun 22:00-06:00"),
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
    ] {
        assert!(wrong.parse::<Schedule>().is_err(), "{wrong:?}");
    }
    let file = "# mine\nuse mon tue 09:00-17:00\nblock * *\n";
    let mut rules: Rules = file.parse().unwrap();
    assert_eq!(
        (rules.schedule().unwrap().to_string().as_str(), rules.to_string().as_str()),
        ("mon tue 09:00-17:00", file)
    );
    rules.set_schedule(Some("sat 10:00-11:00".parse().unwrap()));
    assert_eq!(rules.to_string(), "# mine\nblock * *\nuse sat 10:00-11:00\n");
    rules.set_schedule(None);
    assert_eq!((rules.schedule(), rules.to_string().as_str()), (None, "# mine\nblock * *\n"));
}

/// A folder of its own for each test, removed afterwards.
struct Folder(PathBuf);

impl Folder {
    /// With the profiles Default, in use, Work on weekdays from 9 to 17 and Night from 22 to 6.
    fn new(name: &str) -> Self {
        let folder = Self(std::env::temp_dir().join(format!("doorman-automatic-{name}-{}", std::process::id())));
        fs::create_dir_all(&folder.0).unwrap();
        fs::write(folder.0.join("doorman.rules"), "allow * *\n").unwrap();
        for (name, schedule) in [("Work", "mon-fri 09:00-17:00"), ("Night", "daily 22:00-06:00")] {
            folder.profiles().add(&profile(name), Kind::AllowList).unwrap();
            let rules = folder.profiles().rules(&profile(name)).unwrap();
            rules.change(|rules| rules.set_schedule(Some(schedule.parse().unwrap()))).unwrap();
        }
        folder
    }

    fn profiles(&self) -> Profiles {
        Profiles::new(self.0.join("doorman.rules"))
    }

    fn in_use(&self) -> String {
        self.profiles().list().unwrap().into_iter().find(|profile| profile.is_in_use).unwrap().name.to_string()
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

#[test]
fn a_profile_is_in_use_at_its_times_and_the_one_before_comes_back() {
    let folder = Folder::new("times");
    let mut automatic = Automatic::new(folder.profiles());
    let times = ["21 08:59", "21 09:00", "21 16:59", "21 17:00", "21 22:00", "22 05:59", "22 06:00", "22 09:30"];
    let expected = ["Default", "Work", "Work", "Default", "Night", "Night", "Default", "Work"];
    assert_eq!(folder.check(&mut automatic, &times), expected);
    assert_eq!(automatic.check(at("2026-12-22 17:00"), &[]).unwrap(), Some(profile("Default")), "for the log");
    assert_eq!(automatic.check(at("2026-12-22 17:01"), &[]).unwrap(), None);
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

#[test]
fn doorman_stays_off_when_a_time_begins() {
    let folder = Folder::new("off");
    let mut automatic = Automatic::new(folder.profiles());
    folder.profiles().switch_off().unwrap();
    automatic.check(at("2026-12-21 09:00"), &[]).unwrap();
    assert!(folder.profiles().is_off());
    folder.profiles().switch_on().unwrap();
    assert_eq!(folder.profiles().current().unwrap(), profile("Work"), "it is time for that now");
}

/// The Mac can be off when a time ends.
#[test]
fn a_restart_changes_nothing() {
    let folder = Folder::new("restart");
    assert_eq!(folder.check(&mut Automatic::new(folder.profiles()), &["21 16:00"]), ["Work"]);
    assert_eq!(folder.check(&mut Automatic::new(folder.profiles()), &["21 16:30"]), ["Work"]);
    assert_eq!(folder.check(&mut Automatic::new(folder.profiles()), &["21 19:00"]), ["Default"]);
}

/// Then the first in the list wins, and the other one follows if it still has time.
#[test]
fn times_can_overlap() {
    let folder = Folder::new("overlap");
    let late = "mon-fri 09:00-23:00".parse().unwrap();
    folder.profiles().rules(&profile("Work")).unwrap().change(|rules| rules.set_schedule(Some(late))).unwrap();
    let times = ["21 21:00", "21 22:30", "21 23:30", "22 06:00"];
    let expected = ["Work", "Night", "Night", "Default"];
    assert_eq!(folder.check(&mut Automatic::new(folder.profiles()), &times), expected);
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
