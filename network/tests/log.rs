use std::{env, fs, process, thread};

use doorman_network::log;

#[test]
fn all_lines_are_there_when_a_program_ends() {
    let file = env::temp_dir().join(format!("doorman-trial-log-{}", process::id()));
    log::to_file(&file).unwrap();
    thread::scope(|scope| {
        for app in 0..4 {
            scope.spawn(move || (0..500).for_each(|number| log!("app {app}, line {number}")));
        }
    });
    log::finish();

    let text = fs::read_to_string(&file).unwrap();
    fs::remove_file(&file).unwrap();
    assert_eq!(text.lines().count(), 2000);
    for app in 0..4 {
        let of_app: Vec<&str> = text.lines().filter(|line| line.starts_with(&format!("app {app}"))).collect();
        let expected: Vec<String> = (0..500).map(|number| format!("app {app}, line {number}")).collect();
        assert_eq!(of_app, expected, "in the order in which it wrote them");
    }
}
