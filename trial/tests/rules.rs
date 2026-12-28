use doorman_trial::Hostname;
use doorman_trial::rules::{Rules, known};

fn site(name: &str) -> Option<Hostname> {
    Some(name.parse().unwrap())
}

#[test]
fn a_rule_is_for_a_site_and_all_that_belongs_to_it() {
    let rules = Rules { blocked_sites: vec!["example.com".into()], ..Rules::default() };
    for (name, is_blocked) in
        [("example.com", true), ("www.example.com", true), ("WWW.Example.com", true), ("myexample.com", false)]
    {
        assert_eq!(rules.blocks(site(name).as_ref()), is_blocked, "{name}");
    }
}

/// A browser can encrypt the name of a site (ECH). What Doorman sees then is the name of whoever hosts it.
#[test]
fn a_name_that_stands_for_many_sites_is_no_name() {
    assert_eq!(known(site("cloudflare-ech.com")), None);
    assert_eq!(known(site("www.example.com")), site("www.example.com"));
    assert_eq!(known(None), None);
}

#[test]
fn someone_can_choose_what_happens_to_unknown_sites() {
    assert!(!Rules::default().blocks(None));
    assert!(Rules { blocks_unknown: true, ..Rules::default() }.blocks(None));
    assert!(!Rules { blocks_unknown: true, ..Rules::default() }.blocks(site("example.com").as_ref()));
}

#[test]
fn a_limit_is_for_a_site_or_a_program() {
    let limits = ["video.example=4", r"C:\Apps\Player.exe=2"].map(|text| text.parse().unwrap()).to_vec();
    let rules = Rules { limits, ..Rules::default() };
    let count = |app, name| rules.limits_for(app, site(name).as_ref()).len();
    assert_eq!(count(None, "www.video.example"), 1);
    assert_eq!(count(Some(r"c:\apps\player.exe"), "www.video.example"), 2);
    assert_eq!(count(Some(r"C:\Apps\Other.exe"), "example.com"), 0);
}
