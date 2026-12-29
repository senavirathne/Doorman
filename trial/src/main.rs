use std::error::Error;
use std::io::{self, Write};
use std::net::{IpAddr, TcpStream, UdpSocket};
use std::process::Command;
use std::time::Duration;
use std::{fs, thread};

use doorman_network::log;
use doorman_trial::report::{self, Results};
use doorman_trial::{measure, server};

const HELP: &str = "\
trial serve <address>              the servers of the test network, for a real line
trial measure <address> <seconds> [--one-way]
    how fast the network to those servers is, also in both directions at once
trial call <address> <count>       sends a packet from so many sockets, and says their ports
trial answers <address> <seconds>  how fast small packets come back
trial pause <address> <count> <MB> <seconds>
    apps that download so much, and then stop reading for so long
trial stall <address> <count> <seconds>
    apps that upload to a server which has stopped reading
trial report <version> <file>...   compares what measure.ps1 has saved, and fails if a target is missed
trial quick <address> <count>      so many programs that send something and quit at once

Only on Windows, and only for administrators:
trial world <Mbit/s> <delay in ms> <seconds>
    a network with these servers, for 198.18.0.0/15 and 2001:db8::/32
trial run [--only <prefix>] [--block-app <path>] [--block-site <name>] [--limit <name or path>=<Mbit/s>]
          [--vpn <path>] [--block-unknown] [--strict] [--refuse-quic] [--mtu <bytes>] [--log <file>]
          [--turns <seconds>] [--seconds <number>]
    Doorman with Wintun, which is on and off in turns if somebody wants that
trial service [the same options]
    the same as a service, which only Windows can start
trial stop
trial filter [--block-app <path>] [--block-to <prefix>] [--permit-app <path>] [--permit-through <adapter>]
             [--watch] --seconds <number>
    Windows' own filter alone, also as the kill switch of a VPN
trial groups
    who has filters for new connections, in the order in which Windows asks them
trial contained <internet or nothing> <program> [its options]
    runs a program like an app from Microsoft's store, which may use the internet or not
trial forget
    removes what Doorman leaves in Windows' filter, such as the restrictions after a strict one has crashed
trial remove-driver";

fn main() -> Result<(), Box<dyn Error>> {
    let result = run(&std::env::args().skip(1).collect::<Vec<_>>());
    log::finish();
    result
}

fn run(words: &[String]) -> Result<(), Box<dyn Error>> {
    match words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["serve", address] => Ok(tokio::runtime::Runtime::new()?.block_on(server::run(address.parse()?))?),
        ["report", version, ref files @ ..] => {
            let mut all: Vec<Results> = Vec::new();
            for file in files {
                let text = fs::read_to_string(file)?; // it can hold the results of several computers
                for results in serde_json::Deserializer::from_str(&text).into_iter() {
                    all.push(results?);
                }
            }
            let report = report::report(version, &all);
            println!("{}", report.text);
            if report.missed.is_empty() { Ok(()) } else { Err("a target is missed".into()) }
        }
        ["measure", address, time, ref options @ ..] => {
            let has_both = !options.contains(&"--one-way");
            println!("{}", serde_json::to_string(&measure::measure(address.parse()?, seconds(time)?, has_both)?)?);
            Ok(())
        }
        ["answers", address, time] => {
            println!("{}", serde_json::to_string(&measure::answers(address.parse()?, seconds(time)?)?)?);
            Ok(())
        }
        ["pause", address, count, megabytes, time] => {
            let bytes = megabytes.parse::<usize>()? << 20;
            Ok(measure::pause(address.parse()?, count.parse()?, bytes, seconds(time)?)?)
        }
        ["stall", address, count, time] => Ok(measure::stall(address.parse()?, count.parse()?, seconds(time)?)?),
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
        ["call", address, count] => {
            let server = (address.parse::<IpAddr>()?, server::ECHO);
            let sockets = (0..count.parse()?).map(|_| {
                let socket = UdpSocket::bind(if server.0.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" })?;
                socket.send_to(b"hello", server)?;
                println!("{}", socket.local_addr()?.port());
                Ok(socket)
            });
            let sockets = sockets.collect::<io::Result<Vec<_>>>()?;
            thread::sleep(Duration::from_millis(500));
            drop(sockets);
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
    use std::{env, process, thread};

    use doorman_network::log;
    use doorman_network::routes::Prefix;
    use doorman_network::windows::filter::{Condition, Direction, Filters, Verdict, Watch, groups, name_of};
    use doorman_network::windows::{interfaces, remove_driver};
    use doorman_trial::windows::{contained, firewall, service, world};

    use super::{HELP, seconds};

    const FILTERS: u128 = 0x6f1c0a52_7e0d_4d0b_9b63_2f4a0d5e8c04;
    /// The place of their group, as a VPN would have it.
    const AFTER_DOORMAN: u16 = u16::MAX - 64;

    pub fn run(command: &str, words: &[String]) -> Result<(), Box<dyn Error>> {
        match command {
            "run" => Ok(firewall::run(settings(words)?, || ())?),
            "service" => Ok(service::run(settings(words)?)?),
            "stop" => Ok(firewall::stop()?),
            "filter" => filter(words),
            "forget" => Ok(Filters::forget()?),
            "contained" => {
                let [permission, program @ ..] = words else { return Err(HELP.into()) };
                let quoted = program.iter().map(|word| format!("\"{word}\""));
                process::exit(contained::run(permission == "internet", &quoted.collect::<Vec<_>>().join(" "))? as i32);
            }
            "groups" => {
                print!("{}", groups()?);
                Ok(())
            }
            "remove-driver" => Ok(remove_driver()?),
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

    fn settings(words: &[String]) -> Result<firewall::Settings, Box<dyn Error>> {
        let mut settings = firewall::Settings::default();
        settings.network.mtu = 1500;
        settings.network.folder = env::current_exe()?.with_file_name("");
        let mut words = words.iter();
        while let Some(option) = words.next() {
            let mut value = || words.next().ok_or(HELP);
            match option.as_str() {
                "--only" => settings.network.only.push(value()?.parse()?),
                "--block-app" => drop(settings.blocked_apps.insert(value()?.clone())),
                "--block-site" => settings.rules.blocked_sites.push(value()?.clone()),
                "--limit" => settings.rules.limits.push(value()?.parse()?),
                "--vpn" => settings.network.vpns.push(value()?.clone()),
                "--mtu" => settings.network.mtu = value()?.parse()?,
                "--seconds" => settings.time = Some(seconds(value()?)?),
                "--turns" => settings.turns = Some(seconds(value()?)?),
                "--log" => log::to_file(value()?.as_ref())?,
                "--strict" => settings.network.is_strict = true,
                "--refuse-quic" => settings.refuses_quic = true,
                "--block-unknown" => settings.rules.blocks_unknown = true,
                _ => return Err(HELP.into()),
            }
        }
        Ok(settings)
    }

    fn filter(words: &[String]) -> Result<(), Box<dyn Error>> {
        let filters = Filters::while_running(FILTERS, AFTER_DOORMAN)?;
        let (mut words, mut time, mut watch) = (words.iter(), None, None);
        while let Some(option) = words.next() {
            let mut value = || words.next().ok_or(HELP);
            match option.as_str() {
                "--block-app" => filters.add(Verdict::Block, 1, Direction::Out, &[Condition::App(value()?.clone())])?,
                // Both come before what is blocked.
                "--permit-app" => {
                    filters.add(Verdict::Permit, 2, Direction::Out, &[Condition::App(value()?.clone())])?
                }
                "--permit-through" => {
                    let adapter = Condition::Through(interfaces::named(value()?)?);
                    filters.add(Verdict::Permit, 2, Direction::Out, &[adapter])?;
                }
                "--block-to" => {
                    let prefix = value()?.parse::<Prefix>()?;
                    filters.add(Verdict::Block, 1, Direction::Out, &[Condition::To(prefix)])?;
                }
                "--seconds" => time = Some(seconds(value()?)?),
                "--watch" => {
                    watch = Some(Watch::new(true, |it| {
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
