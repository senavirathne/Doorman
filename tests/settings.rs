//! How the menu and the window look.

use std::fs;

use doorman::{MenuData, Mode, Setting, Settings, Speed, SpeedUnit, Theme, Warnings};

#[test]
fn settings_are_lines_in_a_file_of_the_user() {
    let folder = std::env::temp_dir().join(format!("doorman-settings-{}", std::process::id()));
    assert_eq!(Settings::load(&folder), Settings::default(), "there is no file yet");
    assert_eq!(Settings::last_change(&folder), None);
    assert_eq!(
        Settings::default().to_string(),
        "speeds Mbit/s\nmenu-data today\nmode simple\npin off\ntheme system\nwarnings list\n"
    );

    let mut settings = Settings::default();
    settings.set(Setting::Speeds(SpeedUnit::Bytes));
    settings.set(Setting::MenuData(MenuData::Session));
    settings.set(Setting::Mode(Mode::Advanced));
    settings.set(Setting::Pin(true));
    settings.set(Setting::Theme(Theme::Dark));
    settings.set(Setting::Warnings(Warnings::Notify));
    settings.save(&folder).unwrap();
    assert_eq!(Settings::load(&folder), settings);
    let first = Settings::last_change(&folder);
    std::thread::sleep(std::time::Duration::from_millis(20));
    settings.save(&folder).unwrap();
    assert!(first.is_some() && first < Settings::last_change(&folder), "even if it is as before");
    let expected = "speeds MB/s\nmenu-data session\nmode advanced\npin on\ntheme dark\nwarnings notify\n";
    assert_eq!(fs::read_to_string(folder.join("settings")).unwrap(), expected);
    fs::write(folder.join("settings"), "speeds knots\nfrom-the-future 1\nmenu-data month\n").unwrap();
    let expected = Settings { menu_data: MenuData::Month, ..Settings::default() };
    assert_eq!(Settings::load(&folder), expected, "it leaves out what it doesn't know");
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_setting_is_a_name_and_a_value() {
    assert_eq!(Setting::parse("speeds", "MB/s"), Ok(Setting::Speeds(SpeedUnit::Bytes)));
    assert_eq!(Setting::parse("menu-data", "month"), Ok(Setting::MenuData(MenuData::Month)));
    assert_eq!(Setting::parse("mode", "advanced"), Ok(Setting::Mode(Mode::Advanced)));
    assert_eq!(Setting::parse("pin", "on"), Ok(Setting::Pin(true)));
    assert_eq!(Setting::parse("theme", "light"), Ok(Setting::Theme(Theme::Light)));
    assert_eq!(Setting::parse("warnings", "off"), Ok(Setting::Warnings(Warnings::Off)));
    for (name, value, mistake) in [
        ("speeds", "kB", "“kB” isn’t one of these: Mbit/s, MB/s."),
        ("menu-data", "year", "“year” isn’t one of these: session, today, month."),
        ("mode", "expert", "“expert” isn’t one of these: simple, advanced."),
        ("pin", "left", "“left” isn’t one of these: on, off."),
        ("theme", "blue", "“blue” isn’t one of these: system, light, dark."),
        ("warnings", "loud", "“loud” isn’t one of these: off, list, notify."),
        ("color", "red", "“color” isn’t a setting. These are: speeds, menu-data, mode, pin, theme, warnings."),
    ] {
        assert_eq!(Setting::parse(name, value), Err(mistake.to_string()));
    }
}

/// The rules always have bits, so that they stay the same.
#[test]
fn a_speed_can_be_in_bytes() {
    let speed: Speed = "0.5 MB/s".parse().unwrap();
    assert_eq!((speed.bits_per_second(), speed.to_string().as_str()), (4_000_000, "4 Mbit/s"));
    assert_eq!("0.4125 MB/s".parse::<Speed>().unwrap().to_string(), "3.3 Mbit/s");
    for wrong in ["0.5 KB/s", "0.001 MB/s", "0.5 MB", "0.5MB/s"] {
        assert!(wrong.parse::<Speed>().is_err(), "{wrong}");
    }
}
