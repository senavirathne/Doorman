//! The log of connections, and what becomes of it for an AI or a spreadsheet.

use doorman::{
    AveragedOver, Countries, Day, DownloadSpeed, Filter, LoggedConnection, Moment, Signer, Summary, csv, http_path,
    is_browser, question_for_ai, script_of, short_names, summarize,
};

fn logged(line: &str) -> LoggedConnection {
    line.replace(" | ", "\t").parse().unwrap()
}

const CURL: &str = "2026-12-22 09:05:07 | 12 | allow | /usr/bin/curl | /Users/me/router.sh (/bin/bash) < /usr/sbin/cron \
    | - | 192.168.8.1:80 | /api/status | 90 | 1200 | Apple | - | 240,120,40,20 | - | 0";
const CHROME: &str = "2026-12-22 09:06:00 | 20+ | allow | /Applications/Google Chrome.app/Contents/MacOS/Google Chrome | - \
    | www.google.com | 142.250.1.1:443 | - | 5 | 7 | Google LLC (EQHXZ8M8AV) | - | 900000,600000,200000,100000 | 150000,75000,25000,12500 | 1";

/// Everything from 142.0.0.0 to 142.255.255.255 is in the United States.
fn countries() -> Countries {
    Countries::from(&b"\0\0\0\x02\x8e\0\0\0US\x8f\0\0\0\0\0"[..])
}

#[test]
fn a_connection_is_one_line_with_tabs() {
    let blocked = CURL.replace("allow", "block").replace("Apple | -", "Apple | My ads").replace("240,120,40,20", "-");
    for line in [CURL, CHROME, &blocked] {
        assert_eq!(logged(line).to_string(), line.replace(" | ", "\t"));
    }
    assert_eq!((logged(CURL).list, logged(&blocked).list.as_deref()), (None, Some("My ads")));
    let connection = logged(CURL);
    let day = Day { year: 2026, month: 12, day: 22 };
    assert_eq!(connection.start, Moment { day, hour: 9, minute: 5, second: 7 });
    assert_eq!((connection.host, connection.path.as_deref()), (None, Some("/api/status")));
    assert_eq!((connection.seconds, connection.is_open), (12, false));
    assert_eq!((logged(CHROME).seconds, logged(CHROME).is_open), (20, true));
    assert_eq!(logged(CURL).signer, Some(Signer::Apple));
    let from_an_older_version = logged(CURL.strip_suffix(" | Apple | - | 240,120,40,20 | - | 0").unwrap());
    let LoggedConnection { signer, top_speed, download_seconds, .. } = from_an_older_version;
    assert_eq!((signer, top_speed, download_seconds), Default::default());
    assert!("2026-12-22 09:05:07\t12\tallow".parse::<LoggedConnection>().is_err());
}

/// Browsers open several to the same host.
#[test]
fn what_is_open_at_the_same_time_counts_once() {
    let line = |start: &str, seconds: &str| logged(&CURL.replace("09:05:07 | 12", &format!("{start} | {seconds}")));
    let seconds = |log: &[LoggedConnection]| summarize(log)[0].open_times.seconds();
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
    let speed = |log: &[LoggedConnection]| summarize(log)[0].downloaded.speed();
    let first = line("09:00:00", "3000000", "3");
    assert_eq!(speed(std::slice::from_ref(&first)), 1_000_000);
    let at_the_same_time = [first.clone(), line("09:00:00", "1500000", "0")];
    assert_eq!(speed(&at_the_same_time), 1_500_000, "the other connection has counted its seconds");
    assert_eq!(speed(&[line("09:00:00", "20", "0")]), 0, "that was no download");
    let with_an_older_one = [first, line("08:00:00", "9000000", "-")];
    assert_eq!(speed(&with_an_older_one), 1_000_000, "older versions didn't count the seconds");
}

/// How many seconds it is over is a choice, because a picture is fast for a moment, and a large file for long.
#[test]
fn a_download_speed_is_a_moving_average() {
    let seconds: Vec<u64> = AveragedOver::choices().map(AveragedOver::seconds).collect();
    assert_eq!(seconds, [5, 10, 30, 60]);
    let speeds: Vec<u64> = AveragedOver::choices().map(|time| logged(CHROME).top_speed.over(time)).collect();
    assert_eq!(speeds, [900_000, 600_000, 200_000, 100_000]);
    assert_eq!(logged(CHROME).speed.over("10".parse().unwrap()), 75_000);
    assert_eq!((logged(CURL).speed, AveragedOver::default().seconds()), (DownloadSpeed::default(), 5));
    for wrong in ["", "7", "0", "5 s", "-5"] {
        assert!(wrong.parse::<AveragedOver>().is_err(), "{wrong:?}");
    }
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
    let summaries = summarize(&log);
    assert_eq!(summaries.len(), 4);
    let Summary { count, first, last, sent, received, is_open, latest, .. } = &summaries[1];
    assert_eq!((*count, *sent, *received, *is_open), (2, 100, 2400, true));
    assert_eq!((first.to_string().as_str(), last.to_string().as_str()), ("2026-12-22 09:05:07", "2026-12-22 10:00:00"));
    assert_eq!(latest.path.as_deref(), Some("/api/other"));
    assert_eq!(summaries[0].latest.action, doorman::Action::Block, "the latest comes first");
}

#[test]
fn the_highest_speed_counts() {
    let chrome = |host: &str, top: &str, now: &str| {
        let line = CHROME.replace("www.google.com", host).replace("900000,600000,200000,100000", top);
        logged(&line.replace("150000,75000,25000,12500", now))
    };
    let log = [
        chrome("a.example.com", "900,600,200,100", "50,25,8,4"),
        chrome("a.example.com", "700,650,300,150", "50,25,8,4"),
        chrome("b.example.com", "800,400,133,66", "200,100,33,16"),
    ];
    let speeds: Vec<(String, String)> =
        summarize(&log).iter().map(|line| (line.top_speed.to_string(), line.speed.to_string())).collect();
    let line = |top: &str, now: &str| (top.to_string(), now.to_string());
    assert_eq!(speeds, [line("900,650,300,150", "50,25,8,4"), line("800,400,133,66", "200,100,33,16")]);

    let by_domain = Filter { by_domain: true, ..Filter::default() };
    let nowhere = std::env::temp_dir().join("doorman-no-exports");
    let domain = &by_domain.summarize(&log, &countries(), &doorman::Exported::new(nowhere), |_| Vec::new())[0];
    assert_eq!(
        line(&domain.top_speed.to_string(), &domain.speed.to_string()),
        line("900,650,300,150", "250,125,41,20")
    );
}

/// It shows what a limit would have stopped.
#[test]
fn slow_downloads_can_be_left_out() {
    let chrome = |host: &str, received: u64, top: &str| {
        let line = CHROME.replace("www.google.com", host).replace("| 7 |", &format!("| {received} |"));
        logged(&line.replace("900000,600000,200000,100000", top))
    };
    let log = [
        chrome("video.example.com", 900_000, "900000,600000,200000,100000"), // 7.2 Mbit/s, and 4.8 over 10 seconds
        chrome("pictures.example.com", 800_000, "800000,400000,133333,66666"), // 6.4 and 3.2
        chrome("chat.example.com", 7, "-"),
    ];
    let nowhere = std::env::temp_dir().join("doorman-no-exports");
    let hosts = |filter: Filter| -> Vec<String> {
        let lines = filter.summarize(&log, &countries(), &doorman::Exported::new(&nowhere), |_| Vec::new());
        lines.iter().map(|line| line.place.to_string()).collect()
    };
    let faster = |speed: &str| Filter { faster_than: Some(speed.parse().unwrap()), ..Filter::default() };
    assert_eq!(hosts(Filter::default()).len(), 3);
    assert_eq!(hosts(faster("5 Mbit/s")), ["video.example.com", "pictures.example.com"]);
    assert_eq!(hosts(faster("6.4 Mbit/s")), ["video.example.com"], "it has to be faster");
    let over_ten_seconds = Filter { speed_over: Some("10".parse().unwrap()), ..faster("4 Mbit/s") };
    assert_eq!(hosts(over_ten_seconds.clone()), ["video.example.com"]);
    assert_eq!(hosts(Filter { by_domain: true, ..over_ten_seconds }), ["*.example.com"], "a domain has the highest");
}

/// Otherwise the file would grow with each export.
#[test]
fn the_memory_of_exports_has_a_limit() {
    let folder = std::env::temp_dir().join(format!("doorman-exports-{}", std::process::id()));
    let (exported, file) = (doorman::Exported::new(&folder), folder.join("exported"));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(&file, "0123456789abcdef\n".repeat(50_000)).unwrap();
    let summaries = summarize(&[logged(CURL)]);
    exported.add(&summaries).unwrap();
    let without_exported = Filter { without_exported: true, ..Filter::default() };
    assert!(without_exported.summarize(&[logged(CURL)], &countries(), &exported, |_| Vec::new()).is_empty());
    assert_eq!(std::fs::read_to_string(&file).unwrap().lines().count(), 50_000);
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_spreadsheet_can_read_it() {
    let odd = CHROME.replace("Google Chrome.app", "It's \"Odd\", really.app").replace(" | 20+ | allow", " | 3 | allow");
    let summaries = summarize(&[logged(CURL), logged(&odd)]);
    let text = csv(&summaries, &countries(), None);
    let expected = "\
program,started by,signed by,decision,blocklist,domain,address,country,port,URL,connections,first,last,seconds open,sent bytes,received bytes,Mbit/s while downloading,still open
\"/Applications/It's \"\"Odd\"\", really.app/Contents/MacOS/Google Chrome\",,Google LLC (EQHXZ8M8AV),allow,,www.google.com,142.250.1.1,United States,443,https://www.google.com/,1,2026-12-22 09:06:00,2026-12-22 09:06:00,3,5,7,0.00,no
/usr/bin/curl,/Users/me/router.sh (/bin/bash) < /usr/sbin/cron,Apple,allow,,,192.168.8.1,,80,http://192.168.8.1/api/status,1,2026-12-22 09:05:07,2026-12-22 09:05:07,12,90,1200,0.00,no
";
    assert_eq!(text, expected);
    let over_a_minute = csv(&summaries, &countries(), Some("60".parse().unwrap()));
    assert!(over_a_minute.contains("highest Mbit/s over 60 s") && over_a_minute.contains(",7,0.80,"));
}

#[test]
fn the_question_comes_with_the_connections() {
    let summaries = summarize(&[logged(CURL)]);
    let question = question_for_ai(&summaries, &countries(), None);
    assert!(question.contains("unusual") && question.ends_with(&csv(&summaries, &countries(), None)), "{question}");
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
