//! The log of connections, and what becomes of it for an AI or a spreadsheet.

use doorman::{
    Action, Countries, Day, Filter, LoggedConnection, Moment, Signer, Summary, Unverified, csv, http_path, is_browser,
    question_for_ai, script_of, script_on_windows, short_names, summarize,
};

fn logged(line: &str) -> LoggedConnection {
    line.replace(" | ", "\t").parse().unwrap()
}

const CURL: &str = "2026-12-22 09:05:07 | 12 | allow | /usr/bin/curl | /Users/me/router.sh (/bin/bash) < /usr/sbin/cron \
    | - | 192.168.8.1:80 | /api/status | 90 | 1200 | Apple | - | - | - | 0";
const CHROME: &str = "2026-12-22 09:06:00 | 20+ | allow | /Applications/Google Chrome.app/Contents/MacOS/Google Chrome | - \
    | www.google.com | 142.250.1.1:443 | - | 5 | 7 | Google LLC (EQHXZ8M8AV) | - | - | 150000 | 1";

/// Everything from 142.0.0.0 to 142.255.255.255 is in the United States.
fn countries() -> Countries {
    Countries::from(&b"\0\0\0\x02\x8e\0\0\0US\x8f\0\0\0\0\0"[..])
}

#[test]
fn a_connection_is_one_line_with_tabs() {
    let blocked = CURL.replace("allow", "block").replace("Apple | - |", "Apple | My ads |");
    for line in [CURL, CHROME, &blocked] {
        assert_eq!(logged(line).to_string(), line.replace(" | ", "\t"));
    }
    assert_eq!((logged(CURL).list, logged(&blocked).list.as_deref()), (None, Some("My ads")));
    let connection = logged(CURL);
    let day = Day { year: 2026, month: 12, day: 22 };
    assert_eq!(connection.start, Moment { day, hour: 9, minute: 5, second: 7 });
    assert_eq!((&connection.host, connection.path.as_deref()), (&None, Some("/api/status")));
    assert_eq!((connection.seconds, connection.is_open), (12, false));
    assert_eq!((logged(CHROME).seconds, logged(CHROME).is_open), (20, true));
    assert_eq!(logged(CURL).signer, Some(Signer::Apple));
    let from_an_older_version = logged(CURL.strip_suffix(" | Apple | - | - | - | 0").unwrap());
    let LoggedConnection { signer, speed, download_seconds, .. } = from_an_older_version;
    assert_eq!((signer, speed, download_seconds), Default::default());
    let call = CURL.replace("- | - | - | 0", "- | call | - | 0");
    assert_eq!(logged(&call).to_string(), call.replace(" | ", "\t"));
    assert!(logged(&call).is_call && logged(&call).connection().is_call && !connection.is_call);
    let from_version_0_6 = logged(&CURL.replace("- | - | - | 0", "- | 240,120,40,20 | -"));
    let LoggedConnection { speed, download_seconds, is_call, .. } = from_version_0_6;
    assert_eq!((speed, download_seconds, is_call), (0, None, false));
    assert!("2026-12-22 09:05:07\t12\tallow".parse::<LoggedConnection>().is_err());

    let with_maximum = CURL.to_string() + " | - | 2500000";
    assert_eq!((logged(&with_maximum).max_speed, logged(CURL).max_speed), (2_500_000, 0));
    assert_eq!(logged(&with_maximum).to_string(), with_maximum.replace(" | ", "\t"));
    let through_proxy = CURL.to_string() + " | work | 2500000";
    assert_eq!(logged(&through_proxy).to_string(), through_proxy.replace(" | ", "\t"));
    assert_eq!((logged(&through_proxy).max_speed, logged(&with_maximum).proxy), (2_500_000, None));
}

/// The log of version 0.7 had “nobody” for both.
#[test]
fn a_failed_check_takes_no_answer_away() {
    let line = |start: &str, signer: &str| logged(&CURL.replace("09:05:07", start).replace("Apple", signer));
    let known = |log: &[LoggedConnection]| summarize(log.to_vec()).remove(0).signatures;
    let at = |time: &str| format!("2026-12-22 {time}").parse::<Moment>().unwrap();

    let log = [line("09:00:00", "nobody"), line("09:10:00", "Apple"), line("09:20:00", "unverified (quit)")];
    for log in [log.to_vec(), log.iter().rev().cloned().collect()] {
        let signatures = known(&log);
        assert_eq!((signatures.signer(), signatures.answered()), (Some(&Signer::Apple), Some(at("09:10:00"))));
        assert_eq!(signatures.newer_failure(), Some(&(at("09:20:00"), Unverified::Quit.into())), "people can see it");
        assert!(csv(&Filter::default(), &summarize(log), &Countries::default()).contains(",Apple,allow,"));
    }
    let later = known(&[line("09:20:00", "unverified (quit)"), line("09:30:00", "Apple")]);
    assert_eq!((later.answered(), later.newer_failure()), (Some(at("09:30:00")), None));
    let old = known(&[line("09:00:00", "nobody")]);
    assert_eq!((old.signer().unwrap().label().as_str(), old.answered()), ("Legacy result · reason unavailable", None));
    let changed = known(&[line("09:00:00", "Apple"), line("09:10:00", "unverified (ad hoc)")]);
    assert_eq!(changed.signer(), Some(&Unverified::AdHoc.into()), "that is an answer");
}

/// Browsers open several to the same host.
#[test]
fn what_is_open_at_the_same_time_counts_once() {
    let line = |start: &str, seconds: &str| logged(&CURL.replace("09:05:07 | 12", &format!("{start} | {seconds}")));
    let seconds = |log: &[LoggedConnection]| summarize(log.to_vec())[0].open_times.seconds();
    assert_eq!(seconds(&[line("09:05:00", "30")]), Some(30));
    assert_eq!(seconds(&[line("09:05:20", "30+"), line("09:05:00", "30"), line("09:05:05", "5")]), Some(50));
    assert_eq!(seconds(&[line("09:05:00", "30"), line("23:59:50", "20")]), Some(50));
    assert_eq!(seconds(&[line("09:05:00", "0")]), Some(0), "that was too short to count");
    let blocked = line("09:05:00", "0").to_string().replace("allow", "block").parse().unwrap();
    assert_eq!(seconds(&[blocked]), None);
}

/// A page can stay open for hours and download for seconds.
#[test]
fn the_speed_is_about_the_seconds_of_a_download() {
    let line = |start: &str, received: &str, seconds: &str| {
        let line = CURL.replace("09:05:07", start).replace("| 1200 |", &format!("| {received} |"));
        logged(&(line.strip_suffix('0').unwrap().to_string() + seconds))
    };
    let speed = |log: &[LoggedConnection]| summarize(log.to_vec())[0].downloaded.speed();
    let first = line("09:00:00", "3000000", "3");
    assert_eq!(speed(std::slice::from_ref(&first)), 1_000_000);
    let at_the_same_time = [first.clone(), line("09:00:00", "1500000", "0")];
    assert_eq!(speed(&at_the_same_time), 1_500_000, "the other connection has counted its seconds");
    assert_eq!(speed(&[line("09:00:00", "20", "0")]), 0, "that was no download");
    let with_an_older_one = [first, line("08:00:00", "9000000", "-")];
    assert_eq!(speed(&with_an_older_one), 1_000_000, "older versions didn't count the seconds");
}

/// The highest of all connections in the chosen time.
#[test]
fn the_fastest_second_is_the_maximum() {
    let line = |start: &str, received: &str, seconds: &str, most: &str| {
        let line = CURL.replace("09:05:07", start).replace("| 1200 |", &format!("| {received} |"));
        logged(&format!("{}{seconds} | - | {most}", line.strip_suffix('0').unwrap()))
    };
    let downloaded = |log: &[LoggedConnection]| summarize(log.to_vec())[0].downloaded;
    let log = [line("09:00:00", "4000000", "4", "2500000"), line("10:00:00", "9000000", "3", "3500000")];
    for log in [log.to_vec(), log.iter().rev().cloned().collect()] {
        let downloaded = downloaded(&log);
        assert_eq!((downloaded.max_speed(), downloaded.has_max_speed()), (3_500_000, true));
        assert_eq!(downloaded.speed(), 13_000_000 / 7, "the average is still there");
    }
    let old = downloaded(&[line("08:00:00", "9000000", "3", "-")]);
    assert_eq!((old.max_speed(), old.has_max_speed()), (3_000_000, false), "older versions only had the average");
    let with_an_old_one = downloaded(&[log[0].clone(), line("08:00:00", "90000000", "3", "-")]);
    assert_eq!(
        (with_an_old_one.max_speed(), with_an_old_one.has_max_speed()),
        (2_500_000, true),
        "nobody noted another"
    );
    // Much of it has come in over hours, a few bytes at a time. These seconds don't count.
    let open_for_hours = downloaded(&[line("09:00:00", "8000000", "2", "50000")]);
    assert_eq!((open_for_hours.max_speed(), open_for_hours.speed()), (50_000, 50_000), "no average is above it");
    assert!(downloaded(&[line("09:00:00", "20", "0", "-")]).has_max_speed(), "nothing is missing without a download");
}

#[test]
fn an_hour_can_end_in_another_year() {
    let in_an_hour = |moment: &str| moment.parse::<Moment>().unwrap().in_an_hour().to_string();
    assert_eq!(in_an_hour("2026-12-22 09:05:07"), "2026-12-22 10:05:07");
    assert_eq!(in_an_hour("2026-12-31 23:30:00"), "2027-01-01 00:30:00");
    assert_eq!(in_an_hour("2028-02-28 23:30:00"), "2028-02-29 00:30:00");
}

#[test]
fn a_moment_can_leave_out_its_seconds() {
    assert_eq!("2026-12-22 09:05".parse::<Moment>().unwrap().to_string(), "2026-12-22 09:05:00");
    for wrong in ["2026-12-22", "2026-12-22 09", "2026-12-22 24:00", "2026-12-22 09:60", "2026-12-22 09:05:61"] {
        assert!(wrong.parse::<Moment>().is_err(), "{wrong:?}");
    }
}

#[test]
fn what_started_a_program_has_a_short_form() {
    let started_by =
        "/Users/me/My Scripts/run it.sh (/bin/bash) < /bin/zsh < /Applications/iTerm.app/Contents/MacOS/iTerm2";
    assert_eq!(short_names(started_by), "run it.sh, zsh, iTerm2");
    let as_someone_typed_it = "Scripts/test.sh (/bin/bash) < run.sh (/bin/zsh)";
    assert_eq!(short_names(as_someone_typed_it), "test.sh, run.sh");
    assert_eq!(short_names(""), "");
}

/// HTTPS encrypts everything but the host.
#[test]
fn the_address_of_a_page_is_as_complete_as_it_can_be() {
    let url = |line: &str| logged(line).url();
    assert_eq!(url(CURL).as_deref(), Some("http://192.168.8.1/api/status"));
    assert_eq!(
        url(&CURL.replace(":80", ":8080").replacen("| -", "| nas.local", 1)).as_deref(),
        Some("http://nas.local:8080/api/status")
    );
    assert_eq!(url(CHROME).as_deref(), Some("https://www.google.com/"));
    assert_eq!(url(&CHROME.replace(":443", ":993")), None);
}

/// What follows the question mark can hold passwords, and the log may end up in someone else's hands.
#[test]
fn a_request_shows_its_path_without_the_query() {
    let path = |request: &str| http_path(format!("{request}\r\nHost: example.com\r\n\r\n").as_bytes());
    assert_eq!(path("GET /api/status?token=secret HTTP/1.1").as_deref(), Some("/api/status"));
    assert_eq!(path("POST http://example.com/form HTTP/1.1").as_deref(), Some("/form"));
    assert_eq!(path("GET / HTTP/1.1").as_deref(), Some("/"));
    assert_eq!(path("CONNECT example.com:443 HTTP/1.1"), None);
    assert_eq!(path("GET /a\tb HTTP/1.1"), None);
    assert_eq!(path(&format!("GET /{} HTTP/1.1", "x".repeat(500))).unwrap().len(), 200);
    assert_eq!(http_path(b"\x16\x03\x01"), None);
}

/// "bash" alone would say little about a connection.
#[test]
fn finds_the_script_that_a_shell_runs() {
    // As the kernel hands it out: the number of arguments, the program, zeros, the arguments and the environment.
    let script = |program: &str, arguments: &[&str]| {
        let mut bytes = (arguments.len() as i32).to_ne_bytes().to_vec();
        bytes.extend([program.as_bytes(), &[0; 5]].concat());
        arguments.iter().chain(&["SECRET=1"]).for_each(|argument| bytes.extend([argument.as_bytes(), &[0]].concat()));
        script_of(&bytes)
    };
    assert_eq!(script("/bin/bash", &["bash", "/Users/me/router.sh", "now"]).as_deref(), Some("/Users/me/router.sh"));
    assert_eq!(script("/bin/bash", &["/bin/bash", "-e", "-x", "run.sh"]).as_deref(), Some("run.sh"));
    assert_eq!(script("/usr/local/bin/python3.13", &["python3", "-u", "sync.py"]).as_deref(), Some("sync.py"));
    assert_eq!(script("/usr/local/bin/node", &["node", "server.js"]).as_deref(), Some("server.js"));
    assert_eq!(script("/bin/zsh", &["-zsh"]), None, "a shell for typing");
    assert_eq!(script("/bin/sh", &["sh", "-c", "curl -u me:secret example.com"]), None);
    assert_eq!(script("/usr/bin/ssh", &["ssh", "example.com"]), None, "that isn't a script");
    assert_eq!(script_of(b"\x01"), None);
}

#[test]
fn sums_up_what_a_program_does_at_a_destination() {
    let second =
        CURL.replace("09:05:07 | 12", "10:00:00 | 5+").replace("/api/status", "/api/other").replace("| 90 |", "| 10 |");
    let blocked = CURL.replace("allow", "block").replace("09:05:07", "11:00:00");
    let by_hand = CURL.replace("/Users/me/router.sh (/bin/bash) < /usr/sbin/cron", "/bin/zsh");
    let log = [CURL, &second, &blocked, &by_hand, CHROME].map(logged);
    let summaries = summarize(log);
    assert_eq!(summaries.len(), 4);
    let Summary { count, first, last, sent, received, is_open, latest, .. } = &summaries[1];
    assert_eq!((*count, *sent, *received, *is_open), (2, 100, 2400, true));
    assert_eq!((first.to_string().as_str(), last.to_string().as_str()), ("2026-12-22 09:05:07", "2026-12-22 10:00:00"));
    assert_eq!(latest.path.as_deref(), Some("/api/other"));
    assert_eq!(summaries[0].latest.action, doorman::Action::Block, "the latest comes first");
}

/// Each connection has the speed of all that the program has to the same host.
#[test]
fn a_line_has_the_speed_of_its_hosts() {
    let line = |host: &str, speed: &str| {
        logged(&CHROME.replace("www.google.com", host).replace("| 150000 |", &format!("| {speed} |")))
    };
    let log = [line("a.example.com", "50"), line("a.example.com", "50"), line("b.example.com", "200")];
    assert_eq!(summarize(log.clone()).iter().map(|line| line.speed).collect::<Vec<_>>(), [50, 200]);
    let by_domain = Filter { by_domain: true, ..Filter::default() };
    let nowhere = std::env::temp_dir().join("doorman-no-exports");
    let domain = &by_domain.summarize(log, &countries(), &doorman::Exported::new(nowhere), |_| Vec::new())[0];
    assert_eq!(domain.speed, 250);
}

/// It shows what a limit would have stopped.
#[test]
fn slow_downloads_can_be_left_out() {
    let chrome = |host: &str, received: u64| {
        logged(&CHROME.replace("www.google.com", host).replace("| 7 |", &format!("| {received} |")))
    };
    let log = [
        chrome("video.example.com", 900_000),    // 7.2 Mbit/s
        chrome("pictures.example.com", 800_000), // 6.4
        chrome("chat.example.com", 7),
    ];
    let nowhere = std::env::temp_dir().join("doorman-no-exports");
    let hosts = |filter: Filter| -> Vec<String> {
        let lines = filter.summarize(log.clone(), &countries(), &doorman::Exported::new(&nowhere), |_| Vec::new());
        lines.iter().map(|line| line.place.to_string()).collect()
    };
    let faster = |speed: &str| Filter { faster_than: Some(speed.parse().unwrap()), ..Filter::default() };
    assert_eq!(hosts(Filter::default()).len(), 3);
    assert_eq!(hosts(faster("5 Mbit/s")), ["video.example.com", "pictures.example.com"]);
    assert_eq!(hosts(faster("6.4 Mbit/s")), ["video.example.com"], "it has to be faster");
    assert_eq!(hosts(Filter { by_domain: true, ..faster("4 Mbit/s") }), ["*.example.com"], "4.5 Mbit/s on average");
    let burst = logged(&(chrome("burst.example.com", 7).to_string() + "\t-\t2000000")); // 16 Mbit/s for a second
    let nowhere = doorman::Exported::new(&nowhere);
    let fast =
        faster("15 Mbit/s").summarize(log.iter().cloned().chain([burst]), &countries(), &nowhere, |_| Vec::new());
    assert_eq!(fast.iter().map(|line| line.place.to_string()).collect::<Vec<_>>(), ["burst.example.com"]);
}

/// Otherwise the file would grow with each export.
#[test]
fn the_memory_of_exports_has_a_limit() {
    let folder = std::env::temp_dir().join(format!("doorman-exports-{}", std::process::id()));
    let (exported, file) = (doorman::Exported::new(&folder), folder.join("exported"));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(&file, "0123456789abcdef\n".repeat(50_000)).unwrap();
    let summaries = summarize([logged(CURL)]);
    exported.add(&summaries).unwrap();
    let without_exported = Filter { without_exported: true, ..Filter::default() };
    assert!(without_exported.summarize([logged(CURL)], &countries(), &exported, |_| Vec::new()).is_empty());
    assert_eq!(std::fs::read_to_string(&file).unwrap().lines().count(), 50_000);
    std::fs::remove_dir_all(folder).unwrap();
}

/// The maximum is empty where only the average is known.
#[test]
fn a_spreadsheet_can_read_it() {
    let odd = CHROME.replace("Google Chrome.app", "It's \"Odd\", really.app").replace(" | 20+ | allow", " | 3 | allow");
    let through_proxy = LoggedConnection { proxy: Some("work".parse().unwrap()), ..logged(CURL) };
    assert_eq!(through_proxy.to_string().parse::<LoggedConnection>().unwrap(), through_proxy);
    assert_eq!(summarize([logged(CURL), through_proxy.clone()]).len(), 2, "each way has a line of its own");
    let summaries = summarize([through_proxy, logged(&odd)]);
    let text = csv(&Filter::default(), &summaries, &countries());
    let expected = "\
program,started by,signed by,decision,blocklist,domain,address,country,port,URL,connections,first,last,seconds open,sent bytes,received bytes,Mbit/s while downloading,max Mbit/s,still open,proxy
\"/Applications/It's \"\"Odd\"\", really.app/Contents/MacOS/Google Chrome\",,Google LLC (EQHXZ8M8AV),allow,,www.google.com,142.250.1.1,United States,443,https://www.google.com/,1,2026-12-22 09:06:00,2026-12-22 09:06:00,3,5,7,0.00,,no,
/usr/bin/curl,/Users/me/router.sh (/bin/bash) < /usr/sbin/cron,Apple,allow,,,192.168.8.1,,80,http://192.168.8.1/api/status,1,2026-12-22 09:05:07,2026-12-22 09:05:07,12,90,1200,0.00,0.00,no,work
";
    assert_eq!(text, expected);
}

/// Someone who asks an AI may not want to say what this Mac is called, or where it is.
#[test]
fn a_table_can_leave_out_paths_and_addresses() {
    let summaries = summarize([logged(CURL), logged(CHROME)]);
    let filter = Filter { without_addresses: true, ..Filter::default() };
    let table = csv(&filter, &summaries, &countries());
    let columns = "program,started by,signed by,decision,blocklist,domain,country,port,connections,first,last,\
        seconds open,sent bytes,received bytes,Mbit/s while downloading,max Mbit/s,still open,proxy\n";
    assert!(table.starts_with(columns), "{table}");
    assert!(table.contains("\ncurl,\"router.sh, cron\",Apple,allow,,,,80,1,"), "{table}");
    assert!(
        table.contains("\nGoogle Chrome,,Google LLC (EQHXZ8M8AV),allow,,www.google.com,United States,443,1,"),
        "{table}"
    );
    let question = question_for_ai(&filter);
    assert!(question.contains("Paths and IP addresses are left out"), "{question}");
    for part in ["192.168", "142.250", "/usr", "/Users", "/bin", "/Applications", "http"] {
        assert!(!table.contains(part), "{part}: {table}");
    }
}

#[test]
fn the_question_depends_on_what_the_table_has() {
    let question = question_for_ai(&Filter::default());
    assert!(question.contains("unusual") && question.ends_with("\nThe connections:\n\n"), "{question}");
    assert!(!question.contains("are left out"), "{question}");
    let question = question_for_ai(&Filter { only: Some(Action::Block), ..Filter::default() });
    assert!(question.contains("Whether the block is probably a mistake"), "{question}");
    assert!(question.ends_with("\nThe connections:\n\n"), "{question}");
}

#[test]
fn knows_web_browsers() {
    let is_browser = |path: &str| is_browser(&path.parse().unwrap());
    assert!(is_browser("/System/Volumes/Preboot/Cryptexes/App/System/Applications/Safari.app/Contents/MacOS/Safari"));
    assert!(is_browser(
        "/Applications/Google Chrome.app/Contents/Helpers/Google Chrome Helper.app/Contents/MacOS/Helper"
    ));
    assert!(!is_browser("/usr/bin/curl"));
}

/// Commands stay out, because they can hold passwords.
#[test]
fn finds_the_script_in_a_command_line_of_windows() {
    let script = |line: &[&str]| script_on_windows(&line.iter().map(|word| word.to_string()).collect::<Vec<_>>());
    for (line, expected) in [
        (
            &[
                "powershell.exe",
                "-NoProfile",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
                r"C:\Tools\backup.ps1",
                "-Key",
                "a",
            ][..],
            r"C:\Tools\backup.ps1",
        ),
        (&[r"C:\Program Files\PowerShell\7\pwsh.exe", r".\update.PS1"], r".\update.PS1"),
        (&[r"C:\Windows\system32\cmd.exe", "/c", "\"C:\\My tools\\start.bat\"", "secret"], r"C:\My tools\start.bat"),
        (&["python", "-u", "get.py", "--token", "abc"], "get.py"),
        (&["node", "server.mjs"], "server.mjs"),
        (&["wscript.exe", "//B", r"C:\login.vbs"], r"C:\login.vbs"),
    ] {
        assert_eq!(script(line).as_deref(), Some(expected), "{line:?}");
    }
    for line in [
        &["powershell", "-Command", "Invoke-WebRequest https://a.example/x.ps1?key=1"][..],
        &["powershell", "-enc", "SQBFAFgA.ps1"],
        &["cmd.exe", "/c", "curl https://me:secret@a.example/"],
        &["python", "-m", "http.server"],
        &["python", "-c", "import x.py"],
        &["notepad.exe", "backup.ps1"],
        &["cmd.exe"],
        &[],
    ] {
        assert_eq!(script(line), None, "{line:?}");
    }
}
