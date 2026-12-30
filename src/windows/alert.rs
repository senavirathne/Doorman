//! Questions and notices for whoever is at the PC.

use std::env;
use std::thread;
use std::time::{Duration, Instant};

use doorman::{Alert, Answer};

use super::dialog::{Dialog, at_the_screen};

const TIME_TO_ANSWER: Duration = Duration::from_secs(60);

/// Shows a question and waits. None if nobody answers in time, or once the question is settled.
pub fn ask(alert: &Alert, is_settled: &dyn Fn() -> bool) -> Option<Answer> {
    let dialog = show("alert", alert)?;
    alert.answer(&dialog.answer(Some(Instant::now() + TIME_TO_ANSWER), is_settled)?)
}

/// Shows a notice that stays until someone closes it, or until it is over. Doesn't wait for that.
pub fn tell(title: &str, text: &str, is_over: Box<dyn Fn() -> bool + Send>) {
    let Ok(program) = env::current_exe().unwrap_or_default().display().to_string().parse() else { return };
    let title = title.trim_start_matches("Doorman: ").to_string(); // the dialog has that name already
    let notice = Alert { title, text: text.to_string(), program, choices: Vec::new() };
    thread::spawn(move || show("notice", &notice).map(|dialog| dialog.answer(None, &*is_over)));
}

/// None if nobody is there, or if Windows can't show it.
fn show(kind: &str, alert: &Alert) -> Option<Dialog> {
    let open = |session| {
        let mut dialog = Dialog::open(session, kind)?;
        dialog.send(&alert.encode()).map(|()| dialog)
    };
    open(at_the_screen()?).inspect_err(|error| super::log_problem(&format!("can't show an alert: {error}"), "")).ok()
}
