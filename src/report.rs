//! What becomes of the log of connections, for a person, an AI or a spreadsheet.

use std::collections::HashMap;

use crate::{AppPath, Countries, Country, LoggedConnection, Moment, format_for_ai};

/// All connections of a program to one destination, unless something else started the program, or Doorman
/// decided otherwise.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Summary {
    /// The latest connection. What it says about itself holds for all, except the address and path.
    pub latest: LoggedConnection,
    pub count: u64,
    pub first: Moment,
    pub last: Moment,
    pub sent: u64,
    pub received: u64,
    pub is_open: bool,
}

/// The latest comes first.
pub fn summarize(log: &[LoggedConnection]) -> Vec<Summary> {
    let mut places = HashMap::new();
    let mut summaries: Vec<Summary> = Vec::new();
    for connection in log {
        let LoggedConnection { start, action, program, started_by, host, address, sent, received, .. } = connection;
        // A host can have many addresses.
        let destination = host.as_ref().map_or(address.ip().to_string(), ToString::to_string);
        let place = places.entry((action, program, started_by, destination, address.port())).or_insert_with(|| {
            let (first, last) = (*start, *start);
            summaries.push(Summary {
                latest: connection.clone(),
                count: 0,
                first,
                last,
                sent: 0,
                received: 0,
                is_open: false,
            });
            summaries.len() - 1
        });
        let summary = &mut summaries[*place];
        if *start >= summary.last {
            (summary.latest, summary.last) = (connection.clone(), *start);
        }
        summary.first = summary.first.min(*start);
        summary.count += 1;
        summary.sent += sent;
        summary.received += received;
        summary.is_open |= connection.seconds.is_none();
    }
    summaries.sort_by_key(|summary| std::cmp::Reverse(summary.last));
    summaries
}

/// A table for a spreadsheet, with commas between its columns.
pub fn csv(summaries: &[Summary], countries: &Countries) -> String {
    let mut table =
        "program,started by,signed by,decision,domain,address,country,port,URL,connections,first,last,sent bytes,\
        received bytes,still open\n"
            .to_string();
    for Summary { latest, count, first, last, sent, received, is_open } in summaries {
        let row = [
            latest.program.to_string(),
            latest.started_by.clone(),
            latest.signer.as_ref().map(ToString::to_string).unwrap_or_default(),
            latest.action.to_string(),
            latest.host.as_ref().map(ToString::to_string).unwrap_or_default(),
            latest.address.ip().to_string(),
            countries.find(latest.address.ip()).map_or("", Country::name).to_string(),
            latest.address.port().to_string(),
            latest.url().unwrap_or_default(),
            count.to_string(),
            first.to_string(),
            last.to_string(),
            sent.to_string(),
            received.to_string(),
            if *is_open { "yes" } else { "no" }.to_string(),
        ];
        table += &row.map(cell).join(",");
        table.push('\n');
    }
    table
}

fn cell(text: String) -> String {
    if text.contains([',', '"']) { format!("\"{}\"", text.replace('"', "\"\"")) } else { text }
}

/// Text to paste into a chat with an AI.
pub fn question_for_ai(summaries: &[Summary], countries: &Countries) -> String {
    format!(
        "These are the connections that programs on my Mac made or tried to make, as recorded by the firewall \
        Doorman. Each line is one program and one destination. \"started by\" names the programs and scripts \
        that led to it, the nearest first, and is empty if macOS started it. \"signed by\" is the developer whose \
        certificate the program has. \"country\" comes from public records about the address, and can be the \
        company's rather than the server's. HTTPS hides everything of a URL but the host.\n\n\
        1. Which connections are unusual or risky, and why? Look at what started a program, at who signed it, at \
        uploads, at addresses without a domain, and at uncommon ports.\n\
        2. What is each program that most people wouldn't know, and why does it connect there?\n\
        3. What could I block without breaking anything, such as ads, trackers and telemetry? Answer that with a \
        block list.\n\n{}\n\nThe connections:\n\n{}",
        format_for_ai(),
        csv(summaries, countries)
    )
}

/// Its connections say which sites someone visits, rather than something about the program.
pub fn is_browser(program: &AppPath) -> bool {
    const BROWSERS: [&str; 14] = [
        "Arc",
        "Brave Browser",
        "Chromium",
        "Dia",
        "DuckDuckGo",
        "Firefox",
        "Google Chrome",
        "Microsoft Edge",
        "Opera",
        "Orion",
        "Safari",
        "Tor Browser",
        "Vivaldi",
        "Zen",
    ];
    BROWSERS.contains(&program.name())
}
