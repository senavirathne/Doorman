//! Profiles are rules files in a folder. The file that the firewall reads is a link to one of them.

use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;

use doorman::{Kind, ProfileName, Profiles, RulesFile};

/// A folder of its own for each test, removed afterwards.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("doorman-profiles-{name}-{}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn rules(&self) -> PathBuf {
        self.0.join("doorman.rules")
    }

    fn profiles(&self) -> Profiles {
        Profiles::new(self.rules())
    }

    fn list(&self) -> Vec<String> {
        self.profiles().list().unwrap().iter().map(ToString::to_string).collect()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn name(name: &str) -> ProfileName {
    name.parse().unwrap()
}

#[test]
fn the_rules_are_the_only_profile_at_first() {
    let folder = Folder::new("first");
    assert_eq!(folder.list(), ["* Default (ask)"]);
    fs::write(folder.rules(), "allow * *\nblock /usr/bin/curl *\n").unwrap();
    assert_eq!(folder.list(), ["* Default (block-list)"]);
}

#[test]
fn a_profile_starts_as_an_allow_list_a_block_list_or_asking() {
    let folder = Folder::new("kinds");
    fs::write(folder.rules(), "allow * *\nblock /usr/bin/curl *\n").unwrap();
    folder.profiles().add(&name("Travel"), Kind::AllowList).unwrap();
    folder.profiles().add(&name("At home"), Kind::BlockList).unwrap();
    folder.profiles().add(&name("Strict"), Kind::Ask).unwrap();
    let expected = ["  At home (block-list)", "* Default (block-list)", "  Strict (ask)", "  Travel (allow-list)"];
    assert_eq!(folder.list(), expected);
}

#[test]
fn using_a_profile_puts_its_rules_into_force_and_keeps_the_others() {
    let folder = Folder::new("use");
    fs::write(folder.rules(), "allow * *\n").unwrap();
    let profiles = folder.profiles();
    profiles.add(&name("Travel"), Kind::AllowList).unwrap();
    profiles.switch_to(&name("Travel")).unwrap();
    assert_eq!(folder.list(), ["  Default (block-list)", "* Travel (allow-list)"]);
    assert_eq!(RulesFile::new(folder.rules()).load().unwrap().kind(), Kind::AllowList);
    profiles.switch_to(&name("Default")).unwrap();
    assert_eq!(fs::read_to_string(folder.rules()).unwrap(), "allow * *\n");
}

/// Then Doorman does nothing, until someone chooses a profile.
#[test]
fn no_profile_can_be_in_use() {
    let folder = Folder::new("off");
    fs::write(folder.rules(), "allow * *\n").unwrap();
    let profiles = folder.profiles();
    assert!(!profiles.is_off());
    profiles.switch_off().unwrap();
    profiles.switch_off().unwrap();
    assert!(folder.profiles().is_off(), "it stays off");
    assert_eq!(folder.list(), ["  Default (block-list)"]);
    assert_eq!(profiles.current().unwrap(), name("Default"), "Doorman goes back to it");
    profiles.switch_on().unwrap();
    profiles.switch_on().unwrap();
    assert_eq!((profiles.is_off(), folder.list()), (false, vec!["* Default (block-list)".to_string()]));

    assert!(profiles.add(&name("off"), Kind::AllowList).is_err(), "nobody could tell them apart");
    profiles.add(&name("Travel"), Kind::AllowList).unwrap();
    profiles.switch_off().unwrap();
    assert!(profiles.remove(&name("Default")).is_err(), "it would have nowhere to go back to");
    profiles.switch_to(&name("Travel")).unwrap();
    assert_eq!(folder.list(), ["  Default (block-list)", "* Travel (allow-list)"], "a choice switches it on");
}

#[test]
fn a_restart_of_the_mac_ends_rules_in_every_profile() {
    let folder = Folder::new("restart");
    let (always, until_restart) = ("block /usr/bin/nc * until quit\n", "allow /usr/bin/curl * until restart\n");
    fs::write(folder.rules(), format!("{until_restart}{always}")).unwrap();
    let profiles = folder.profiles();
    profiles.add(&name("Travel"), Kind::Ask).unwrap();
    let travel = profiles.rules(&name("Travel")).unwrap();
    travel.change(|rules| rules.add(until_restart.trim().parse().unwrap())).unwrap();
    profiles.end_rules_until_restart().unwrap();
    assert_eq!(fs::read_to_string(folder.rules()).unwrap(), always);
    assert!(!fs::read_to_string(travel.path()).unwrap().contains("until"));
}

/// The commands and the alerts change the file that the firewall reads. It must stay a link.
#[test]
fn a_new_rule_goes_to_the_profile_in_use() {
    let folder = Folder::new("change");
    fs::write(folder.rules(), "allow * *\n").unwrap();
    let profiles = folder.profiles();
    profiles.add(&name("Travel"), Kind::AllowList).unwrap();
    profiles.switch_to(&name("Travel")).unwrap();
    let rule: doorman::Rule = "allow /usr/bin/curl *".parse().unwrap();
    RulesFile::new(folder.rules()).change(|rules| rules.add(rule.clone())).unwrap();
    assert_eq!(folder.list(), ["  Default (block-list)", "* Travel (allow-list)"]);
    assert!(
        profiles.rules(&name("Travel")).unwrap().load().unwrap().to_string().ends_with("\nallow /usr/bin/curl *\n")
    );
    assert_eq!(profiles.rules(&name("Default")).unwrap().load().unwrap().to_string(), "allow * *\n");
}

#[test]
fn a_profile_cannot_be_added_twice_or_removed_while_in_use() {
    let folder = Folder::new("errors");
    let profiles = folder.profiles();
    profiles.add(&name("Travel"), Kind::AllowList).unwrap();
    assert_eq!(profiles.add(&name("Travel"), Kind::Ask).unwrap_err().kind(), ErrorKind::AlreadyExists);
    profiles.switch_to(&name("Travel")).unwrap();
    assert!(profiles.remove(&name("Travel")).unwrap_err().to_string().contains("in use"));
    profiles.switch_to(&name("Default")).unwrap();
    profiles.remove(&name("Travel")).unwrap();
    assert_eq!(folder.list(), ["* Default (ask)"]);
    for missing in [profiles.remove(&name("Travel")), profiles.switch_to(&name("Travel"))] {
        assert_eq!(missing.unwrap_err().kind(), ErrorKind::NotFound);
    }
}

/// A profile's name is part of a file's name.
#[test]
fn a_name_cannot_lead_out_of_the_folder() {
    for wrong in ["", " ", "a/b", "..", ".hidden", "a\nb", "a:b", &"x".repeat(65)] {
        assert!(wrong.parse::<ProfileName>().is_err(), "{wrong:?}");
    }
    assert_eq!(name(" Zug nach Zürich ").to_string(), "Zug nach Zürich");
}
