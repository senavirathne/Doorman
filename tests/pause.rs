//! What blocks a site for a while once it downloads too fast.

use doorman::{Moment, Pause, PauseTime, Rules};

#[test]
fn it_is_a_line_in_the_file() {
    let file = "allow * *\npause /Applications/My Chat.app media*.example.net above 5 Mbit/s over 10 s for 30 min\n\
        pause * * above 1.5 Mbit/s over 47 s for 2 h\n";
    let mut rules: Rules = file.parse().unwrap();
    assert_eq!(rules.to_string(), file);
    assert_eq!(rules.pauses().count(), 2);
    for wrong in [
        "pause *",
        "pause * *.a.com",
        "pause * *.a.com above 5 Mbit/s",
        "pause * *.a.com above 5 Mbit/s over 10 s",
        "pause * *.a.com above 5 Mbit/s for 30 min",
        "pause * *.a.com above 5 over 10 s for 30 min",
        "pause * *.a.com above 5 Mbit/s over 0 s for 30 min",
        "pause * *.a.com above 5 Mbit/s over 2.5 s for 30 min",
        "pause * *.a.com above 5 Mbit/s over 601 s for 30 min",
        "pause * *.a.com above 5 Mbit/s over 10 s for ever",
        "pause *.a.com above 5 Mbit/s over 10 s for 30 min",
        "pause /Applications/WhatsApp.app calls above 5 Mbit/s over 10 s for 30 min",
    ] {
        assert!(wrong.parse::<Rules>().is_err(), "{wrong:?}");
    }

    let lower: Pause = "/Applications/My Chat.app media*.example.net above 3 Mbit/s over 5 s for 1 h".parse().unwrap();
    rules.add_pause(lower.clone());
    assert_eq!(rules.pauses().count(), 2, "it replaces the other one");
    assert!(rules.remove_pause(&lower.app, &lower.destination));
    assert!(!rules.remove_pause(&lower.app, &lower.destination));
    assert_eq!(rules.to_string(), "allow * *\npause * * above 1.5 Mbit/s over 47 s for 2 h\n");
    assert_eq!(rules.iter().count(), 1, "it isn't a rule yet");
}

#[test]
fn its_time_is_in_minutes_or_hours() {
    for (text, minutes) in
        [("1 min", 1), ("30 min", 30), ("90 min", 90), ("1 h", 60), ("24 h", 1440), ("168 h", 10_080)]
    {
        let time: PauseTime = text.parse().unwrap();
        assert_eq!((time.minutes(), time.to_string().as_str()), (minutes, text));
    }
    assert_eq!("120 min".parse::<PauseTime>().unwrap().to_string(), "2 h");
    assert_eq!("2 days".parse::<PauseTime>().unwrap().to_string(), "48 h");
    for wrong in ["", "30", "0 min", "-1 h", "1.5 h", "30min", "30 minutes", "169 h", "8 days"] {
        assert!(wrong.parse::<PauseTime>().is_err(), "{wrong:?}");
    }
}

#[test]
fn a_time_can_go_past_midnight() {
    let later = |minutes| "2026-12-31 23:30:10".parse::<Moment>().unwrap().in_minutes(minutes).to_string();
    assert_eq!(later(1), "2026-12-31 23:31:10");
    assert_eq!(later(30), "2027-01-01 00:00:10");
    assert_eq!(later(60), "2027-01-01 00:30:10");
    assert_eq!(later(2 * 24 * 60 + 31), "2027-01-03 00:01:10");
}
