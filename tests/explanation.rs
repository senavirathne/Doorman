//! Why a connection was blocked, and whether that was probably a mistake.

use doorman::{Advice, Cause, Explanation, LoggedConnection, Purpose, Role, Rules, Source};

/// A blocked connection of an app by this developer to a host, because of this list.
fn blocked(app: &str, signer: &str, host: &str, list: &str) -> LoggedConnection {
    let line = format!("2026-12-22 09:06:00|0|block|{app}|-|{host}|1.2.3.4:443|-|0|0|{signer}|{list}");
    line.replace('|', "\t").parse().unwrap()
}

fn list_for(purpose: Purpose) -> &'static str {
    purpose.lists()[0].address
}

const CLAUDE: [&str; 2] = ["/Applications/Claude.app/Contents/MacOS/Claude", "Anthropic PBC (Q6L2SF6YDW)"];

fn explain([app, signer]: [&str; 2], host: &str, list: &str, rules: &str) -> Explanation {
    Explanation::of(&blocked(app, signer, host, list), &rules.parse::<Rules>().unwrap())
}

/// The app needs its own host, but not the reports to another company.
#[test]
fn tells_a_mistake_from_a_block_that_is_fine() {
    let ads = list_for(Purpose::Ads);
    let own = explain(CLAUDE, "s-cdn.anthropic.com", ads, "allow * *\n");
    assert_eq!(own.advice, Advice::Review, "{own:?}");
    assert!(own.to_string().contains("Anthropic says that its apps use this host."), "{own}");
    assert!(matches!(&own.cause, Cause::List { purpose: Some(Purpose::Ads), .. }), "{own:?}");

    let reports = explain(CLAUDE, "http-intake.logs.us5.datadoghq.com", ads, "allow * *\n");
    assert_eq!((reports.advice, reports.role.map(|(role, _)| role)), (Advice::Fine, Some(Role::Errors)));
    assert!(reports.to_string().contains("Datadog"), "{reports}");

    // A server that anyone can rent says nothing, and neither does a name that nobody knows.
    assert_eq!(explain(CLAUDE, "d1a2b3.cloudfront.net", ads, "allow * *\n").advice, Advice::Unclear);
    assert_eq!(explain(CLAUDE, "cdn.example.net", ads, "allow * *\n").advice, Advice::Unclear);
}

/// Companies collect data at their own hosts too, and lists have these on purpose.
#[test]
fn a_host_of_the_maker_is_not_harmless_for_that_alone() {
    let ads = list_for(Purpose::Ads);
    let bitwarden = ["/Applications/Bitwarden.app/Contents/MacOS/Bitwarden", "Bitwarden Inc. (LTZ2PFU5D6)"];
    let unknown = explain(bitwarden, "icons.bitwarden.net", ads, "allow * *\n");
    assert_eq!((unknown.advice, unknown.role), (Advice::Review, None));
    assert!(unknown.reason().contains("a company can collect data there too"), "{unknown}");
    let telemetry = explain(bitwarden, "telemetry.bitwarden.net", ads, "allow * *\n");
    assert_eq!((telemetry.advice, telemetry.role), (Advice::Fine, Some((Role::Statistics, Source::Name))));
    let edge = ["/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge", "Microsoft Corporation (UBF8T346G9)"];
    let telemetry = explain(edge, "telem-edge.smartscreen.microsoft.com", ads, "allow * *\n");
    assert_eq!((telemetry.advice, telemetry.role), (Advice::Fine, Some((Role::Statistics, Source::Name))));
}

/// Which server it was says nothing.
#[test]
fn a_blocked_call_stands_for_all_calls_of_the_app() {
    let app = "/Applications/WhatsApp.app/Contents/MacOS/WhatsApp";
    let line = format!("2026-12-22 09:06:00|0|block|{app}|-|-|203.0.113.7:3478|-|0|0|-|-|call|-|0").replace('|', "\t");
    let rules = "allow * *\nblock /Applications/WhatsApp.app calls\n".parse().unwrap();
    let explanation = Explanation::of(&line.parse().unwrap(), &rules);
    assert_eq!(explanation.advice, Advice::OwnChoice);
    let text = explanation.to_string();
    assert!(text.contains("Your rule is: block /Applications/WhatsApp.app calls"), "{text}");
    assert!(text.contains("Calls, games etc.") && !text.contains("203.0.113.7"), "{text}");
}

/// Even if the name looks as if it belonged to the app.
#[test]
fn never_advises_to_allow_what_a_list_against_scams_has_blocked() {
    for host in ["s-cdn.anthropic.com", "a.example"] {
        for list in Purpose::Scams.lists() {
            assert_eq!(explain(CLAUDE, host, list.address, "allow * *\n").advice, Advice::Keep, "{host}");
        }
    }
}

/// Doorman doesn't question what someone has decided.
#[test]
fn a_choice_of_the_user_is_no_mistake() {
    let own_choice = |list: &str, rules: &str| {
        let explanation = explain(CLAUDE, "s-cdn.anthropic.com", list, rules);
        assert_eq!(explanation.advice, Advice::OwnChoice, "{explanation:?}");
        explanation.cause
    };
    assert!(matches!(own_choice(list_for(Purpose::SocialNetworks), "allow * *\n"), Cause::List { .. }));
    let rules = "allow * *\nblock /Applications/Claude.app *\n";
    let Cause::Rule(rule) = own_choice("-", rules) else { panic!("it is a rule") };
    assert_eq!(rule.to_string(), "block /Applications/Claude.app *");
    assert_eq!(own_choice("-", "block * *\nallow /Applications/Mail.app *\n"), Cause::NotAllowed);
    assert_eq!(own_choice("-", "allow * *\n"), Cause::Past, "such as a data limit, or a rule that has ended");
}
