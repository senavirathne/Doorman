//! Doorman's window on a real desktop of Windows, with real clicks, real approvals and real connections. This needs an
//! administrator, the internet, and `wintun.dll` next to `doorman.exe`. It uses the folder of an installed Doorman and signs in
//! with the password of the user, so it only runs when asked for, on a PC that nobody needs:
//!
//!   DOORMAN_TEST_PASSWORD=… cargo test --test windows_window -- --ignored

#![cfg(windows)]

mod screen;

use std::env;
use std::fs;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use doorman::rules_path;

use screen::{Screen, is_asked_to_sign_in, press};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;

const CURL: &str = r"C:\Windows\System32\curl.exe";

/// The firewall and the menu, as they run after an installation.
struct Doorman(Vec<Child>);

impl Doorman {
    fn start() -> Self {
        let rules = rules_path();
        assert!(!rules.exists(), "somebody uses Doorman on this PC");
        fs::create_dir_all(rules.parent().unwrap()).unwrap();
        fs::write(&rules, "allow * *\n").unwrap();
        let mut firewall =
            Command::new(env!("CARGO_BIN_EXE_doorman")).arg("run").stdout(Stdio::piped()).spawn().unwrap();
        let mut lines = BufReader::new(firewall.stdout.take().unwrap()).lines().map_while(Result::ok);
        assert!(lines.by_ref().any(|line| line == "started"), "it doesn't start");
        thread::spawn(move || lines.for_each(|line| eprintln!("doorman: {line}")));
        let menu = Command::new(env!("CARGO_BIN_EXE_doorman-menu")).spawn().unwrap();
        thread::sleep(Duration::from_secs(5));
        take_picture(); // of what else is on the screen
        Self(vec![menu, firewall])
    }
}

impl Drop for Doorman {
    fn drop(&mut self) {
        if thread::panicking() {
            take_picture();
        }
        for program in &mut self.0 {
            let _ = program.kill();
            let _ = program.wait();
        }
        let _ = fs::remove_dir_all(rules_path().parent().unwrap());
    }
}

fn loads(address: &str) -> bool {
    let words = ["--silent", "--max-time", "15", "--output", "NUL", address];
    Command::new(CURL).args(words).status().unwrap().success()
}

fn rules() -> String {
    fs::read_to_string(rules_path()).unwrap()
}

fn wait_until(what: &str, condition: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !condition() {
        assert!(Instant::now() < end, "still waiting: {what}");
        thread::sleep(Duration::from_millis(200));
    }
}

/// Puts it into the log, for whoever has to find out what went wrong.
fn take_picture() {
    const SCRIPT: &str = "
        Add-Type -AssemblyName System.Drawing, System.Windows.Forms
        $size = [Windows.Forms.SystemInformation]::VirtualScreen
        $picture = New-Object Drawing.Bitmap $size.Width, $size.Height
        [Drawing.Graphics]::FromImage($picture).CopyFromScreen($size.Location, [Drawing.Point]::Empty, $size.Size)
        $stream = New-Object IO.MemoryStream
        $picture.Save($stream, [Drawing.Imaging.ImageFormat]::Jpeg)
        [Convert]::ToBase64String($stream.ToArray(), 'InsertLineBreaks')";
    let output = Command::new("powershell.exe").args(["-NoProfile", "-Command", SCRIPT]).output().unwrap();
    eprintln!("--- begin screen.jpg\n{}--- end screen.jpg", String::from_utf8_lossy(&output.stdout));
}

/// Someone turns an app off and on. Each time, Windows asks for an administrator, and the service checks the answer.
#[test]
#[ignore = "takes over the desktop and the network"]
fn a_switch_in_the_window_blocks_an_app() {
    let password = env::var("DOORMAN_TEST_PASSWORD").expect("DOORMAN_TEST_PASSWORD");
    let _doorman = Doorman::start();
    let screen = Screen::new();
    assert!(loads("https://example.com"));
    let switch = screen.switch("curl", true); // it appears by itself

    screen.click(&switch);
    wait_until("the dialog comes", is_asked_to_sign_in);
    thread::sleep(Duration::from_secs(2));
    take_picture();
    press(VK_ESCAPE);
    wait_until("the dialog goes", || !is_asked_to_sign_in());
    assert_eq!(rules(), "allow * *\n", "someone has cancelled it");
    screen.switch("curl", true);
    assert!(loads("https://example.com"));

    screen.click(&screen.switch("curl", true));
    screen.sign_in("not this one");
    screen.sign_in(&password);
    screen.switch("curl", false);
    assert_eq!(rules().to_lowercase(), format!("allow * *\nblock {CURL} *\n").to_lowercase());
    assert!(!loads("https://example.com"));
    take_picture();

    screen.click(&screen.switch("curl", false));
    screen.sign_in(&password);
    screen.switch("curl", true);
    assert!(loads("https://example.com"));
}

/// All pages come from this PC, also those of the advanced mode.
#[test]
#[ignore = "takes over the desktop and the network"]
fn each_page_of_the_window_opens() {
    let _doorman = Doorman::start();
    let screen = Screen::new();
    assert!(loads("https://example.com"));
    screen.click(&screen.text("Advanced"));
    for (page, text) in [
        ("Connections", "example.com"),
        ("Data use", "curl"),
        ("Privacy", "curl"),
        ("Blocklists", "Ads"),
        ("Settings", "Strict mode"),
    ] {
        screen.click(&screen.wait_for(page, |thing| thing.name == page));
        screen.text(text);
        take_picture();
    }
}
