//! How programs on the same computer reach the firewall: over a socket on a Mac, and over a named pipe on Windows.

use std::io::{ErrorKind, Read, Write};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use std::{env, process};

use doorman::{LocalClient, LocalListener, LocalStream};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::task::{JoinSet, spawn_blocking};
use tokio::time::timeout;

/// A name of its own for each test.
fn socket(name: &str) -> PathBuf {
    env::temp_dir().join(format!("doorman-{name}-{}.sock", process::id()))
}

/// Reads a question, and gives it back so many times.
async fn answer(client: LocalClient, times: usize) {
    let mut client = BufReader::new(client);
    let mut question = String::new();
    client.read_line(&mut question).await.unwrap();
    client.write_all(question.repeat(times).as_bytes()).await.unwrap();
    client.shutdown().await.unwrap();
}

fn ask(socket: PathBuf, question: String) -> String {
    let mut firewall = LocalStream::connect(socket).unwrap();
    writeln!(firewall, "{question}").unwrap();
    let mut answer = String::new();
    firewall.read_to_string(&mut answer).unwrap();
    answer
}

/// The log of a day has megabytes. The firewall closes its end when it has written them, not when the other has read them.
#[tokio::test]
async fn a_long_answer_arrives_whole() {
    let socket = socket("long");
    let mut listener = LocalListener::bind(&socket).unwrap();
    let program = spawn_blocking(move || ask(socket, "0123456789".repeat(100)));
    answer(listener.accept().await.unwrap(), 5_000).await;
    assert_eq!(program.await.unwrap().len(), 5_000 * 1_001);
}

/// The menu, the window and the command line tool don't wait for each other.
#[tokio::test]
async fn many_can_ask_at_once() {
    let socket = socket("many");
    let mut listener = LocalListener::bind(&socket).unwrap();
    tokio::spawn(async move {
        loop {
            tokio::spawn(answer(listener.accept().await.unwrap(), 1));
        }
    });
    let mut programs = JoinSet::new();
    for number in 0..100 {
        let socket = socket.clone();
        programs.spawn_blocking(move || assert_eq!(ask(socket, number.to_string()), format!("{number}\n")));
    }
    assert_eq!(programs.join_all().await.len(), 100);
}

#[tokio::test]
async fn a_silent_firewall_holds_nobody_up() {
    let socket = socket("silent");
    let mut listener = LocalListener::bind(&socket).unwrap();
    let program = spawn_blocking(move || {
        let mut firewall = LocalStream::connect(socket).unwrap();
        firewall.set_read_timeout(Some(Duration::from_millis(200))).unwrap();
        let start = Instant::now();
        let error = firewall.read(&mut [0]).unwrap_err();
        assert!(matches!(error.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock), "{error}");
        start.elapsed()
    });
    let _client = listener.accept().await.unwrap();
    let time = program.await.unwrap();
    assert!((180..2_000).contains(&time.as_millis()), "{time:?}");
}

/// Then a question that someone has to answer can go away.
#[tokio::test]
async fn the_firewall_notices_when_a_program_leaves() {
    let socket = socket("leaves");
    let mut listener = LocalListener::bind(&socket).unwrap();
    let program = spawn_blocking(move || LocalStream::connect(socket).unwrap());
    let mut client = listener.accept().await.unwrap();
    let program = program.await.unwrap();
    assert!(timeout(Duration::from_millis(200), client.read_u8()).await.is_err(), "it is still there");
    spawn_blocking(move || drop(program)).await.unwrap();
    assert!(timeout(Duration::from_secs(2), client.read_u8()).await.unwrap().is_err());
}

/// Commands tell this case from other problems.
#[test]
fn without_a_firewall_nobody_answers() {
    let error = LocalStream::connect(socket("nobody")).err().unwrap();
    assert_eq!(error.kind(), ErrorKind::NotFound);
}

/// Such as after a crash.
#[tokio::test]
async fn a_new_firewall_takes_the_place_of_an_old_one() {
    let socket = socket("again");
    drop(LocalListener::bind(&socket).unwrap());
    let mut listener = LocalListener::bind(&socket).unwrap();
    let program = spawn_blocking(move || ask(socket, "hello".to_string()));
    answer(listener.accept().await.unwrap(), 1).await;
    assert_eq!(program.await.unwrap(), "hello\n");
}
