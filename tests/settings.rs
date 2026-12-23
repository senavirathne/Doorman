//! How the menu and the window look.

use std::fs;

use doorman::{MenuData, Mode, Setting, Settings, Speed, SpeedUnit};

#[test]
fn settings_are_lines_in_a_file_of_the_user() {
    let folder = std::env::temp_dir().join(format!("doorman-settings-{}", std::process::id()));
    assert_eq!(Settings::load(&folder), Settings::default(), "there is no file yet");
    assert_eq!(Settings::default().to_string(), "speeds Mbit/s\nmenu-data today\nmode simple\n");

    let mut settings = Settings::default();
    settings.set(Setting::Speeds(SpeedUnit::Bytes));
    settings.set(Setting::MenuData(MenuData::Session));
    settings.set(Setting::Mode(Mode::Advanced));
    settings.save(&folder).unwrap();
    assert_eq!(Settings::load(&folder), settings);
    assert_eq!(fs::read_to_string(folder.join("settings")).unwrap(), "speeds MB/s\nmenu-data session\nmode advanced\n");
    fs::write(folder.join("settings"), "speeds knots\nfrom-the-future 1\nmenu-data month\n").unwrap();
    let expected = Settings { speed_unit: SpeedUnit::Bits, menu_data: MenuData::Month, mode: Mode::Simple };
    assert_eq!(Settings::load(&folder), expected, "it leaves out what it doesn't know");
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_setting_is_a_name_and_a_value() {
    assert_eq!(Setting::parse("speeds", "MB/s"), Ok(Setting::Speeds(SpeedUnit::Bytes)));
    assert_eq!(Setting::parse("menu-data", "month"), Ok(Setting::MenuData(MenuData::Month)));
    assert_eq!(Setting::parse("mode", "advanced"), Ok(Setting::Mode(Mode::Advanced)));
    for (name, value, mistake) in [
        ("speeds", "kB", "“kB” isn’t one of these: Mbit/s, MB/s."),
        ("menu-data", "year", "“year” isn’t one of these: session, today, month."),
        ("mode", "expert", "“expert” isn’t one of these: simple, advanced."),
        ("color", "red", "“color” isn’t a setting. These are: speeds, menu-data, mode."),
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
