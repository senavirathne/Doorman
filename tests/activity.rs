//! Questions to the firewall, from commands and from the menu.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::{env, fs, process, thread};

use doorman::Router;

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
