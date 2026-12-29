//! Compares the measurements without and with Doorman, and says which targets a version misses.

use std::fmt::Write;

use serde::{Deserialize, Serialize};

use crate::measure::{Delays, Load, Measurement};

/// What one computer has measured over one line.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Results {
    pub machine: String,
    pub line: String,
    pub rounds: Vec<Round>,
    /// While nobody uses the network, in percent of the whole processor.
    pub idle_processor: f64,
    /// So often each second it wakes up the processor then.
    pub wakes: f64,
    /// During the measurements, in percent of the whole processor.
    pub processor: f64,
    /// In seconds of one core.
    pub for_a_gigabyte: f64,
    /// At most, in MB.
    pub memory: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Round {
    pub without: Measurement,
    pub with: Measurement,
}

pub struct Report {
    /// Markdown.
    pub text: String,
    /// No version with one of these gets released.
    pub missed: Vec<String>,
}

type Speed = fn(&Measurement) -> f64;
type Answers = fn(&Measurement) -> &Delays;

const SPEEDS: [(&str, Speed); 4] = [
    ("Download", |it| it.download.download),
    ("Upload", |it| it.upload.upload),
    ("Download while an upload runs", |it| it.both.download),
    ("Upload while a download runs", |it| it.both.upload),
];
/// In percent.
const LEAST_SPEED: f64 = -5.0;

/// With the most milliseconds that Doorman may add, if there is a target.
const ANSWERS: [(&str, Answers, Option<f64>); 8] = [
    ("A game, idle line", |it| &it.idle, Some(2.0)),
    ("A game during a download", |it| &it.download.packets, Some(10.0)),
    ("A game during an upload", |it| &it.upload.packets, Some(10.0)),
    ("A game during both", |it| &it.both.packets, Some(10.0)),
    ("A video call during both", |it| &it.call.packets, Some(10.0)),
    ("Opening a connection", |it| &it.connecting, None),
    ("First answer of a new connection", |it| &it.new_connections, None),
    ("A page with 50 connections", |it| &it.page, None),
];

const LOADS: [fn(&Measurement) -> &Load; 4] = [|it| &it.download, |it| &it.upload, |it| &it.both, |it| &it.call];
/// So many percent of the packets more may get lost.
const MOST_LOST: f64 = 0.05;
/// If chance alone does the same more often than this, it doesn't count.
const CHANCE: f64 = 0.01;

/// In percent of the whole processor.
const MOST_IDLE_PROCESSOR: f64 = 0.5;

/// The version says which program was measured, and where.
pub fn report(version: &str, all: &[Results]) -> Report {
    let (mut tables, mut missed) = (String::new(), Vec::new());
    for results in all {
        write_table(&mut tables, &mut missed, results).expect("a text takes everything");
    }
    let result = match missed.len() {
        0 => "All targets are met.".into(),
        1 => "1 target is missed:".into(),
        count => format!("{count} targets are missed:"),
    };
    let list: String = missed.iter().map(|what| format!("\n- {what}")).collect();
    let text = format!(
        "Measured with {version}.\n\n**{result}**{list}\n\nAll numbers are medians of the rounds. Answer times are those that 95 % of the answers stay below.\n{tables}"
    );
    Report { text, missed }
}

fn write_table(text: &mut String, missed: &mut Vec<String>, results: &Results) -> std::fmt::Result {
    let Results { machine, line, rounds, .. } = results;
    let mut check = |what: &str, is_met: bool| {
        if !is_met {
            missed.push(format!("{what} ({machine}, {line})"));
        }
        if is_met { "met" } else { "**MISSED**" }
    };
    writeln!(text, "\n### {line}: {machine}\n\n{} rounds.\n", rounds.len())?;
    writeln!(text, "| | Without | With Doorman | Difference | Target | |\n|---|--:|--:|--:|--:|---|")?;
    for (what, speed) in SPEEDS {
        let (without, with) = medians(rounds, speed);
        let change = (with - without) / without * 100.0;
        let result = check(what, change > LEAST_SPEED);
        writeln!(
            text,
            "| {what} | {without:.1} Mbit/s | {with:.1} Mbit/s | {change:+.1} % | above {LEAST_SPEED} % | {result} |"
        )?;
    }
    for (what, answers, most) in ANSWERS {
        let (without, with) = medians(rounds, |it| answers(it).slow);
        let change = with - without;
        let (target, result) = match most {
            Some(most) => (format!("below {most:+} ms"), check(what, change < most)),
            None => Default::default(),
        };
        writeln!(text, "| {what} | {without:.1} ms | {with:.1} ms | {change:+.2} ms | {target} | {result} |")?;
    }

    let count = |way: fn(&Round) -> &Measurement, number: fn(&Delays) -> usize| -> usize {
        let measurements = rounds.iter().map(way);
        measurements.map(|it| LOADS.iter().map(|load| number(&load(it).packets)).sum::<usize>()).sum()
    };
    let sent = count(|round| &round.with, |packets| packets.sent);
    let without = count(|round| &round.without, |packets| packets.lost);
    let with = count(|round| &round.with, |packets| packets.lost);
    let change = (with as f64 - without as f64) / sent as f64 * 100.0;
    let result = check("Lost packets", change < MOST_LOST || chance(without, with) > CHANCE);
    writeln!(
        text,
        "| Lost packets of {sent}, full line | {without} | {with} | {change:+.3} % | below {MOST_LOST:+} %, if it is no chance | {result} |"
    )?;

    let result = check("Processor, idle", results.idle_processor < MOST_IDLE_PROCESSOR);
    writeln!(
        text,
        "| Processor, idle | | {:.2} % | | below {MOST_IDLE_PROCESSOR} % | {result} |",
        results.idle_processor
    )?;
    writeln!(
        text,
        "\nIdle, Doorman wakes up the processor {:.0} times each second. During the measurements, it takes {:.1} % of the whole processor, which is {:.1} s of one core for a gigabyte. It needs at most {:.0} MB of memory.",
        results.wakes, results.processor, results.for_a_gigabyte, results.memory
    )
}

fn medians(rounds: &[Round], value: impl Fn(&Measurement) -> f64) -> (f64, f64) {
    let of = |way: fn(&Round) -> &Measurement| {
        let mut values: Vec<f64> = rounds.iter().map(|round| value(way(round))).collect();
        values.sort_by(f64::total_cmp);
        (values[(values.len() - 1) / 2] + values[values.len() / 2]) / 2.0
    };
    (of(|round| &round.without), of(|round| &round.with))
}

/// How probable at least so many losses with Doorman are, if each loss is as probable with it as without it.
fn chance(without: usize, with: usize) -> f64 {
    let all = without + with;
    let mut ways = 1.0; // to choose which of all losses happen with Doorman, divided by all possibilities
    let mut sum = 0.0;
    for count in (0..=all).rev() {
        if count < with {
            break;
        }
        sum += ways;
        ways *= count as f64 / (all - count + 1) as f64;
    }
    sum / 2f64.powi(all as i32)
}
