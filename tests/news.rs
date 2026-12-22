//! What Doorman tells people while they do something else.

use doorman::BlockedApps;

#[test]
fn many_apps_make_one_sentence() {
    let title = |apps: &[&str]| BlockedApps(apps.iter().map(|app| app.parse().unwrap()).collect()).title();
    let [dropbox, mail, curl, zoom] =
        ["/Applications/Dropbox.app", "/System/Applications/Mail.app", "/usr/bin/curl", "/Applications/zoom.us.app"];
    assert_eq!(title(&[dropbox]), "Dropbox can’t connect");
    assert_eq!(title(&[dropbox, mail]), "Dropbox and Mail can’t connect");
    assert_eq!(title(&[dropbox, mail, curl]), "Dropbox, Mail and 1 more can’t connect");
    assert_eq!(title(&[dropbox, mail, curl, zoom]), "Dropbox, Mail and 2 more can’t connect");
    let text = BlockedApps(vec![dropbox.parse().unwrap()]).text(&"Travel".parse().unwrap());
    assert_eq!(text, "It isn’t on the list of the profile Travel. Click to put it there.");
}

#[test]
fn it_is_one_line_with_tabs() {
    let line = "/Applications/Dropbox.app\t/System/Applications/Mail.app";
    let apps: BlockedApps = line.parse().unwrap();
    assert_eq!((apps.0.len(), apps.to_string().as_str()), (2, line));
    assert!("Dropbox".parse::<BlockedApps>().is_err() && "".parse::<BlockedApps>().is_err());
}
