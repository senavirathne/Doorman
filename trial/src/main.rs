use std::error::Error;
use std::time::Duration;

use doorman_trial::{measure, server};

const HELP: &str = "\
trial serve <address>              the servers of the test network, for a real line
trial measure <address> <seconds>  how fast the network to those servers is

Only on Windows, and only for administrators:
trial world <Mbit/s> <delay in ms> <seconds>
    a network with these servers, for 198.18.0.0/15 and 2001:db8::/32
trial run [--only <prefix>] [--block-app <path>] [--block-site <name>] [--limit <name or path>=<Mbit/s>]
          [--around <path>] [--strict] [--refuse-quic] [--mtu <bytes>] [--seconds <number>]
    Doorman with Wintun
trial stop
trial filter [--block-app <path>] [--block-to <prefix>] [--watch] --seconds <number>
    Windows' own filter alone
trial forget
    removes the restrictions that stayed after a strict Doorman has crashed";

fn main() -> Result<(), Box<dyn Error>> {
    let words: Vec<String> = std::env::args().skip(1).collect();
    match words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["serve", address] => Ok(tokio::runtime::Runtime::new()?.block_on(server::run(address.parse()?))?),
        ["measure", address, time] => {
            println!("{}", measure::measure(address.parse()?, seconds(time)?)?);
            Ok(())
        }
        #[cfg(windows)]
        [command, ..] => on_windows::run(command, &words[1..]),
        _ => Err(HELP.into()),
    }
}

fn seconds(text: &str) -> Result<Duration, Box<dyn Error>> {
    Ok(Duration::from_secs_f64(text.parse()?))
}

#[cfg(windows)]
mod on_windows {
    use std::error::Error;
    use std::thread;

    use doorman_trial::routes::Prefix;
    use doorman_trial::windows::filter::{Condition, Direction, Filters, Verdict, Watch};
    use doorman_trial::windows::{run, world};

    use super::{HELP, seconds};

    const FILTERS: u128 = 0x6f1c0a52_7e0d_4d0b_9b63_2f4a0d5e8c04;

    pub fn run(command: &str, words: &[String]) -> Result<(), Box<dyn Error>> {
        match command {
            "run" => Ok(run::run(&settings(words)?)?),
            "stop" => Ok(run::stop()?),
            "filter" => filter(words),
            "forget" => Ok(Filters::remove_lasting()?),
            "world" => {
                let [speed, delay, time] = words else { return Err(HELP.into()) };
                Ok(world::run(&world::Settings {
                    bits_per_second: (speed.parse::<f64>()? * 1e6) as u64,
                    delay: seconds(delay)? / 1000,
                    time: seconds(time)?,
                })?)
            }
            _ => Err(HELP.into()),
        }
    }

    fn settings(words: &[String]) -> Result<run::Settings, Box<dyn Error>> {
        let mut settings = run::Settings { mtu: 65_535, ..Default::default() };
        let mut words = words.iter();
        while let Some(option) = words.next() {
            let mut value = || words.next().ok_or(HELP);
            match option.as_str() {
                "--only" => settings.only.push(value()?.parse()?),
                "--block-app" => settings.rules.blocked_apps.push(value()?.clone()),
                "--block-site" => settings.rules.blocked_sites.push(value()?.clone()),
                "--limit" => settings.rules.limits.push(value()?.parse()?),
                "--around" => settings.around.push(value()?.clone()),
                "--mtu" => settings.mtu = value()?.parse()?,
                "--seconds" => settings.time = Some(seconds(value()?)?),
                "--strict" => settings.is_strict = true,
                "--refuse-quic" => settings.refuses_quic = true,
                _ => return Err(HELP.into()),
            }
        }
        Ok(settings)
    }

    fn filter(words: &[String]) -> Result<(), Box<dyn Error>> {
        let mut filters = Filters::while_running(FILTERS)?;
        let (mut words, mut time, mut watch) = (words.iter(), None, None);
        while let Some(option) = words.next() {
            let mut value = || words.next().ok_or(HELP);
            match option.as_str() {
                "--block-app" => filters.add(Verdict::Block, 1, Direction::Out, &[Condition::App(value()?.clone())])?,
                "--block-to" => {
                    let prefix = value()?.parse::<Prefix>()?;
                    filters.add(Verdict::Block, 1, Direction::Out, &[Condition::To(prefix)])?;
                }
                "--seconds" => time = Some(seconds(value()?)?),
                "--watch" => {
                    watch = Some(Watch::new(|it| {
                        let result = if it.is_allowed { "allowed" } else { "blocked" };
                        println!("{result}\t{}\t{}\t{}\t{}", it.app, it.protocol, it.ends.source, it.ends.destination);
                    })?);
                }
                _ => return Err(HELP.into()),
            }
        }
        println!("ready");
        thread::sleep(time.ok_or(HELP)?);
        drop(watch);
        Ok(())
    }
}
