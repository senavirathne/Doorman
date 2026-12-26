//! Questions to the firewall, from commands and from the menu.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::{env, fs, process, thread};

use doorman::{Activity, Router};

/// Such as after an update, until the Mac restarts.
#[test]
fn a_firewall_of_another_version_has_an_answer_of_its_own() {
    let socket = env::temp_dir().join(format!("doorman-other-{}.sock", process::id()));
    let firewall = UnixListener::bind(&socket).unwrap();
    thread::spawn(move || {
        let (client, _) = firewall.accept().unwrap();
        let mut client = BufReader::new(client);
        client.read_line(&mut String::new()).unwrap();
        client.get_mut().write_all(b"something new\n").unwrap();
    });
    let expected = "the firewall seems to have another version, so restart this Mac";
    assert_eq!(Activity::read(&socket).unwrap_err().to_string(), expected);
    fs::remove_file(socket).unwrap();
}

/// The firewall can answer and close its end before the question has quite ended.
#[test]
fn an_answer_counts_however_soon_it_comes() {
    let socket = env::temp_dir().join(format!("doorman-{}.sock", process::id()));
    let firewall = UnixListener::bind(&socket).unwrap();
    thread::spawn(move || {
        for client in firewall.incoming() {
            let mut client = BufReader::new(client.unwrap());
            client.read_line(&mut String::new()).unwrap();
            client.get_mut().write_all(b"a4:91:b1:00:11:22\n").unwrap();
        }
    });
    let router: Router = "a4:91:b1:00:11:22".parse().unwrap();
    for _ in 0..10_000 {
        assert_eq!(Router::read(&socket).unwrap(), [router]);
    }
    fs::remove_file(socket).unwrap();
}
