//! Questions to the firewall, from commands and from the menu.

use std::path::PathBuf;
use std::{env, process};

use doorman::{Activity, LocalListener, PC, Router};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::task::spawn_blocking;

/// A stand-in for the firewall that gives everybody the same answer.
fn firewall(name: &str, answer: &'static str) -> PathBuf {
    let socket = env::temp_dir().join(format!("doorman-{name}-{}.sock", process::id()));
    let mut listener = LocalListener::bind(&socket).unwrap();
    tokio::spawn(async move {
        loop {
            let mut client = BufReader::new(listener.accept().await.unwrap());
            client.read_line(&mut String::new()).await.unwrap();
            client.write_all(answer.as_bytes()).await.unwrap();
        }
    });
    socket
}

/// Such as after an update, until the Mac restarts.
#[tokio::test]
async fn a_firewall_of_another_version_has_an_answer_of_its_own() {
    let socket = firewall("other", "something new\n");
    let error = spawn_blocking(|| Activity::read(socket)).await.unwrap().unwrap_err();
    assert_eq!(error.to_string(), format!("the firewall seems to have another version, so restart this {PC}"));
}

/// The firewall can answer and close its end before the question has quite ended.
#[tokio::test]
async fn an_answer_counts_however_soon_it_comes() {
    let socket = firewall("soon", "a4:91:b1:00:11:22\n");
    let router: Router = "a4:91:b1:00:11:22".parse().unwrap();
    let ask_often = move || (0..10_000).for_each(|_| assert_eq!(Router::read(&socket).unwrap(), [router]));
    spawn_blocking(ask_often).await.unwrap();
}
