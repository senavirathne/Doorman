//! How macOS is asked to run the `doorman` command as root.

use std::path::Path;

use doorman::{administrator_answer, administrator_script};

/// Names can hold anything that a shell or AppleScript would take for a command.
#[test]
fn the_script_quotes_every_word() {
    let words = ["add-profile", "It's \"odd\" \\ && $(id)", "&&"];
    let script = administrator_script("Doorman will add a \"profile\".", Path::new("/Users/me/My Lists"), &words);
    let command = r#"("cd " & quoted form of "/Users/me/My Lists" & " && " & quoted form of "/Library/PrivilegedHelperTools/doorman" & " " & quoted form of "add-profile" & " " & quoted form of "It's \"odd\" \\ && $(id)" & " " & quoted form of "&&")"#;
    assert!(script.contains(command), "{script}");
    assert!(
        script.contains(r#"with prompt "Doorman will add a \"profile\"." with administrator privileges"#),
        "{script}"
    );
}

#[test]
fn the_answer_says_what_happened() {
    assert_eq!(administrator_answer("done\nMine: 2 entries\n"), Ok(Some("Mine: 2 entries\n".to_string())));
    assert_eq!(administrator_answer("done\n"), Ok(Some(String::new())));
    assert_eq!(administrator_answer("done"), Ok(Some(String::new())));
    assert_eq!(administrator_answer("cancelled"), Ok(None));
    assert_eq!(administrator_answer("failed\ndoorman: one\rtwo\n"), Err("doorman: one\ntwo".to_string()));
    assert!(administrator_answer("").is_err(), "without a screen, such as over SSH");
}
