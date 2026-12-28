use std::error::Error;
use std::io::Write;
use std::net::{IpAddr, TcpStream};
use std::process::Command;
use std::thread;
use std::time::Duration;

use doorman_trial::{measure, server};

const HELP: &str = "\
trial serve <address>              the servers of the test network, for a real line
trial measure <address> <seconds>  how fast the network to those servers is
trial quick <address> <count>      so many programs that send something and quit at once

Only on Windows, and only for administrators:
trial world <Mbit/s> <delay in ms> <seconds>
    a network with these servers, for 198.18.0.0/15 and 2001:db8::/32
trial run [--only <prefix>] [--block-app <path>] [--block-site <name>] [--limit <name or path>=<Mbit/s>]
          [--vpn <path>] [--block-unknown] [--strict] [--refuse-quic] [--mtu <bytes>] [--log <file>]
          [--seconds <number>]
    Doorman with Wintun
trial service [the same options]
    the same as a service, which only Windows can start
trial stop
trial filter [--block-app <path>] [--block-to <prefix>] [--watch] --seconds <number>
    Windows' own filter alone
trial forget
    removes what Doorman leaves in Windows' filter, such as the restrictions after a strict one has crashed
trial remove-driver";

fn main() -> Result<(), Box<dyn Error>> {
    let words: Vec<String> = std::env::args().skip(1).collect();
    match words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["serve", address] => Ok(tokio::runtime::Runtime::new()?.block_on(server::run(address.parse()?))?),
        ["measure", address, time] => {
            println!("{}", measure::measure(address.parse()?, seconds(time)?)?);
            Ok(())
        }
        ["quick", address, count] => {
            let mut programs = Vec::new();
            for _ in 0..count.parse()? {
                programs.push(Command::new(std::env::current_exe()?).args(["send-and-quit", address]).spawn()?);
                thread::sleep(Duration::from_millis(5));
            }
            for mut program in programs {
                program.wait()?;
            }
            Ok(())
        }
        ["send-and-quit", address] => {
            let mut stream = TcpStream::connect((address.parse::<IpAddr>()?, server::WEB))?;
            Ok(stream.write_all(b"GET / HTTP/1.1\r\nHost: quick.test\r\n\r\n")?)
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

    use doorman_trial::log;
    use doorman_trial::routes::Prefix;
    use doorman_trial::windows::filter::{Condition, Direction, Filters, Verdict, Watch, name_of};
    use doorman_trial::windows::{run, service, world};

    use super::{HELP, seconds};

    const FILTERS: u128 = 0x6f1c0a52_7e0d_4d0b_9b63_2f4a0d5e8c04;

    pub fn run(command: &str, words: &[String]) -> Result<(), Box<dyn Error>> {
        match command {
            "run" => Ok(run::run(&settings(words)?)?),
            "service" => Ok(service::run(settings(words)?)?),
            "stop" => Ok(run::stop()?),
            "filter" => filter(words),
            "forget" => Ok(Filters::forget()?),
            "groups" => {
                for group in doorman_trial::windows::filter::groups()? {
                    println!("{group}");
                }
                Ok(())
            }
            "place" => {
                Filters::of_doorman()?;
                Ok(())
            }
            "permit" => permit(&words[0], &words[1], &words[2]),
            "remove-driver" => Ok(run::remove_driver()?),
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
        let mut settings = run::Settings { mtu: 1500, ..Default::default() };
        let mut words = words.iter();
        while let Some(option) = words.next() {
            let mut value = || words.next().ok_or(HELP);
            match option.as_str() {
                "--only" => settings.only.push(value()?.parse()?),
                "--block-app" => settings.rules.blocked_apps.push(value()?.clone()),
                "--block-site" => settings.rules.blocked_sites.push(value()?.clone()),
                "--limit" => settings.rules.limits.push(value()?.parse()?),
                "--vpn" => settings.vpns.push(value()?.clone()),
                "--mtu" => settings.mtu = value()?.parse()?,
                "--seconds" => settings.time = Some(seconds(value()?)?),
                "--log" => log::to_file(value()?.as_ref())?,
                "--strict" => settings.is_strict = true,
                "--refuse-quic" => settings.refuses_quic = true,
                "--block-unknown" => settings.rules.blocks_unknown = true,
                _ => return Err(HELP.into()),
            }
        }
        Ok(settings)
    }

    /// An experiment: gives way to an address for good, in Doorman's group or in one of its own.
    fn permit(kind: &str, address: &str, time: &str) -> Result<(), Box<dyn Error>> {
        let mut filters = if kind == "doorman" { Filters::of_doorman()? } else { Filters::while_running(7)? };
        filters.add(Verdict::PermitForGood, 12, Direction::Out, &[Condition::To(address.parse()?)])?;
        println!("ready");
        thread::sleep(seconds(time)?);
        Ok(())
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
                        let by = it.filter.map(|filter| name_of(filter).unwrap_or_else(|error| error.to_string()));
                        let (from, to, by) = (it.ends.source, it.ends.destination, by.unwrap_or_default());
                        println!("{result}\t{}\t{}\t{from}\t{to}\t{by}", it.app, it.protocol);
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
