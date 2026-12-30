//! What Doorman asks about a connection that no rule covers.

use std::net::SocketAddr;

use doorman::{Action, Alert, Answer, Connection, OS, Origin, Scope, Signer};

fn alert(started_by: &str) -> Alert {
    let address: SocketAddr = "93.184.216.34:443".parse().unwrap();
    let app: doorman::AppPath = "/Applications/My Chat.app".parse().unwrap();
    let origin = Origin { app: app.clone(), started_by: started_by.to_string(), processes: Vec::new(), address };
    let connection = Connection { app, host: Some("chat.example.com".parse().unwrap()), address, is_call: false };
    Alert::new(&connection, &origin, &"Example Inc. (ABCDE12345)".parse::<Signer>().unwrap())
}

#[test]
fn it_says_who_wants_what() {
    let Alert { title, text, choices, .. } = alert("/bin/zsh < /opt/claude");
    assert_eq!(title, "“My Chat” wants to connect to chat.example.com");
    let expected = "\
/Applications/My Chat.app
Started by zsh, claude
Signed by Example Inc. (ABCDE12345)

93.184.216.34:443";
    assert_eq!(text, expected);
    let choices: Vec<&str> = choices.iter().map(|(label, _)| label.as_str()).collect();
    let restart = if OS == "Windows" {
        "Until the PC restarts, for every address"
    } else {
        "Until the Mac restarts, for every address"
    };
    let others = ["Always, for chat.example.com", "Always, for every address", "For an hour, for every address"];
    assert_eq!(choices[..3], others);
    assert_eq!(choices[3..], ["Until it quits, for every address", restart, "Only this time"]);
    assert!(!alert("").text.contains("Started by"));
}

/// On Windows, another program shows it, and gets it on one line.
#[test]
fn it_travels_on_one_line() {
    let alert = alert("/opt/claude & Söhne");
    let line = alert.encode();
    assert!(!line.contains('\n'), "{line}");
    let shown = Alert::decode(&line).unwrap();
    assert_eq!((&shown.title, &shown.text, &shown.program), (&alert.title, &alert.text, &alert.program));
    let labels = |alert: &Alert| alert.choices.iter().map(|(label, _)| label.clone()).collect::<Vec<_>>();
    assert_eq!(labels(&shown), labels(&alert));
}

#[test]
fn the_answer_has_a_button_and_a_choice() {
    let alert = alert("");
    let answer = |action, scope| Some(Answer { action, scope });
    assert_eq!(alert.answer(&Alert::reply(Action::Allow, 1)), answer(Action::Allow, Scope::Everything));
    assert_eq!(alert.answer(&Alert::reply(Action::Block, 5)), answer(Action::Block, Scope::Now));
    for reply in ["", "closed", "allow", "allow 6", "allow -1", "maybe 1", "yes 0"] {
        assert_eq!(alert.answer(reply), None, "{reply}");
    }
}
