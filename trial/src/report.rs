//! Compares the measurements without and with Doorman, and says which targets a version misses.

use std::collections::BTreeMap;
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

type Speed = fn(&Measurement) -> Option<f64>;
type Answers = fn(&Measurement) -> Option<&Delays>;

const SPEEDS: [(&str, Speed); 4] = [
    ("Download", |it| Some(it.download.download)),
    ("Upload", |it| Some(it.upload.upload)),
    ("Download while an upload runs", |it| Some(it.both.as_ref()?.download)),
    ("Upload while a download runs", |it| Some(it.both.as_ref()?.upload)),
];
/// In percent.
const LEAST_SPEED: f64 = -5.0;

/// With the most milliseconds that Doorman may add, if there is a target, and the transfer that fills the line in the meantime.
const ANSWERS: [(&str, Answers, Option<f64>, Speed); 9] = [
    ("A game, idle line", |it| Some(&it.idle), Some(2.0), |_| None),
    ("A game, busy processor", |it| Some(&it.busy), Some(10.0), |_| None),
    ("A game during a download", |it| Some(&it.download.packets), Some(10.0), |it| Some(it.download.download)),
    ("A game during an upload", |it| Some(&it.upload.packets), Some(10.0), |it| Some(it.upload.upload)),
    ("A game during both", |it| Some(&it.both.as_ref()?.packets), Some(10.0), |it| Some(in_both(it.both.as_ref()?))),
    (
        "A video call during both",
        |it| Some(&it.call.as_ref()?.packets),
        Some(10.0),
        |it| Some(in_both(it.call.as_ref()?)),
    ),
    ("Opening a connection", |it| Some(&it.connecting), None, |_| None),
    ("First answer of a new connection", |it| Some(&it.new_connections), None, |_| None),
    ("A page with 50 connections", |it| Some(&it.page), None, |_| None),
];
/// If the transfer is so many percent faster with Doorman, the line is fuller, and everybody waits longer because of that. Such
/// answers can't be compared.
const MUCH_FASTER: f64 = 10.0;
/// So many percent of the packets more may get lost.
const MOST_LOST: f64 = 0.05;
/// If chance alone does the same more often than this, it doesn't count. For that, there have to be at least seven rounds.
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
        "Measured with {version}.\n\n**{result}**{list}\n\nAll numbers are medians of the rounds. Answer times are those that 95 % of the answers stay below. A miss doesn't count if chance alone does the same in more than 1 % of all cases.\n{tables}"
    );
    Report { text, missed }
}

fn write_table(text: &mut String, missed: &mut Vec<String>, results: &Results) -> std::fmt::Result {
    let Results { machine, line, rounds, .. } = results;
    let mut check = |what: &str, is_met: bool, chance: Option<f64>, details: &str| match chance {
        _ if is_met => "met".to_string(),
        Some(chance) if chance > CHANCE => format!("can be chance ({:.0} %)", chance * 100.0),
        _ => {
            missed.push(format!("{what} ({machine}, {line}){details}"));
            "**MISSED**".to_string()
        }
    };
    writeln!(text, "\n### {line}: {machine}\n\n{} rounds.\n", rounds.len())?;
    writeln!(text, "| | Without | With Doorman | Difference | Target | |\n|---|--:|--:|--:|--:|---|")?;
    for (what, speed) in SPEEDS {
        let Some(values) = values(rounds, speed) else { continue };
        let [without, with] = medians(&values);
        let change = faster(&values);
        let chance = chance_of_rounds(&values[0], &values[1]);
        let result = check(what, change > LEAST_SPEED, chance, &each_round(&values));
        writeln!(
            text,
            "| {what} | {without:.1} Mbit/s | {with:.1} Mbit/s | {change:+.1} % | above {LEAST_SPEED} % | {result} |"
        )?;
    }
    for (what, answers, most, transfer) in ANSWERS {
        let transfer = values(rounds, transfer).map_or(0.0, |speeds| faster(&speeds));
        let Some(values) = values(rounds, |it| Some(answers(it)?.slow)) else { continue };
        let [without, with] = medians(&values);
        let change = with - without;
        let result = match most {
            Some(most) if change >= most && transfer > MUCH_FASTER => {
                format!("the transfer was {transfer:.0} % faster")
            }
            Some(most) => {
                let chance = chance_of_rounds(&values[1], &values[0]);
                check(what, change < most, chance, &each_round(&values))
            }
            None => String::new(),
        };
        let target = most.map(|most| format!("below {most:+} ms")).unwrap_or_default();
        writeln!(text, "| {what} | {without:.1} ms | {with:.1} ms | {change:+.2} ms | {target} | {result} |")?;
    }

    let loads = |way: fn(&Round) -> &Measurement| -> Vec<&Load> {
        let measurements = rounds.iter().map(way);
        let loads =
            measurements.flat_map(|it| [Some(&it.download), Some(&it.upload), it.both.as_ref(), it.call.as_ref()]);
        loads.flatten().collect()
    };
    let (without, with) = (loads(|round| &round.without), loads(|round| &round.with));
    let longest = |loads: &[&Load]| loads.iter().map(|load| load.standstill).fold(0.0, f64::max);
    let standstills = (longest(&without), longest(&with));
    writeln!(text, "| Longest standstill of a transfer | {:.0} ms | {:.0} ms | | | |", standstills.0, standstills.1)?;

    let more: Vec<i64> = with
        .iter()
        .zip(&without)
        .map(|(with, without)| with.packets.lost as i64 - without.packets.lost as i64)
        .collect();
    let sum = |loads: &[&Load], number: fn(&Delays) -> usize| -> usize {
        loads.iter().map(|load| number(&load.packets)).sum()
    };
    let sent = sum(&with, |packets| packets.sent);
    let change = more.iter().sum::<i64>() as f64 / sent as f64 * 100.0;
    let result = check("Lost packets", change < MOST_LOST, Some(chance(&more)), "");
    writeln!(
        text,
        "| Lost packets of {sent}, full line | {} | {} | {change:+.3} % | below {MOST_LOST:+} %, if it is no chance | {result} |",
        sum(&without, |packets| packets.lost),
        sum(&with, |packets| packets.lost)
    )?;

    let result = check("Processor, idle", results.idle_processor < MOST_IDLE_PROCESSOR, None, "");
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

fn in_both(load: &Load) -> f64 {
    load.download + load.upload
}

/// So many percent faster it is with Doorman.
fn faster(speeds: &[Vec<f64>; 2]) -> f64 {
    let [without, with] = medians(speeds);
    (with - without) / without * 100.0
}

/// Those of each round, without and with Doorman. None if this wasn't measured.
fn values(rounds: &[Round], value: impl Fn(&Measurement) -> Option<f64>) -> Option<[Vec<f64>; 2]> {
    let of = |way: fn(&Round) -> &Measurement| rounds.iter().map(|round| value(way(round))).collect::<Option<_>>();
    Some([of(|round| &round.without)?, of(|round| &round.with)?])
}

fn medians(values: &[Vec<f64>; 2]) -> [f64; 2] {
    values.clone().map(|mut values| {
        values.sort_by(f64::total_cmp);
        (values[(values.len() - 1) / 2] + values[values.len() / 2]) / 2.0
    })
}

/// So anyone can see whether it was one bad round.
fn each_round(values: &[Vec<f64>; 2]) -> String {
    let list = |values: &Vec<f64>| {
        let values: Vec<String> = values.iter().map(|value| ((value * 10.0).round() / 10.0).to_string()).collect();
        values.join(", ")
    };
    let [without, with] = values.each_ref().map(list);
    format!(": {without} without Doorman, {with} with it")
}

/// How probable it is that the first ones are at least so much larger by chance. None if there are too few rounds to tell.
fn chance_of_rounds(larger: &[f64], smaller: &[f64]) -> Option<f64> {
    let clearest = 0.5_f64.powi(larger.len() as i32);
    let more = larger.iter().zip(smaller).map(|(larger, smaller)| ((larger - smaller) * 1000.0) as i64);
    (clearest <= CHANCE).then(|| chance(&more.collect::<Vec<_>>()))
}

/// How probable at least so much more in all pairs together is, if in each pair of measurements either one could have been the one
/// with Doorman. What disturbs one measurement says little: packets get lost together, for example.
fn chance(more: &[i64]) -> f64 {
    let mut sums = BTreeMap::from([(0, 1.0)]);
    for difference in more {
        let mut next = BTreeMap::new();
        for (sum, probability) in sums {
            for sum in [sum + difference, sum - difference] {
                *next.entry(sum).or_insert(0.0) += probability / 2.0;
            }
        }
        sums = next;
    }
    sums.range(more.iter().sum::<i64>()..).map(|(_, probability)| probability).sum()
}
