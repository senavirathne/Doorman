//! Only for now: which messages about a refused packet does an app on Windows hear?

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() {
    look::look();
}

#[cfg(windows)]
mod look {
    use std::env;
    use std::net::{IpAddr, SocketAddr, UdpSocket};
    use std::path::PathBuf;
    use std::process::Command;
    use std::thread::sleep;
    use std::time::Duration;

    use doorman_network::windows::filter::{Watch, name_of};
    use doorman_network::windows::wintun::Adapter;
    use doorman_network::windows::{interfaces, set_up};

    fn checksum(bytes: &[u8]) -> [u8; 2] {
        let pairs = bytes.chunks(2).map(|pair| u32::from(pair[0]) << 8 | u32::from(*pair.get(1).unwrap_or(&0)));
        let sum: u32 = pairs.sum();
        let sum = (sum >> 16) + (sum & 0xffff);
        (!((sum >> 16) + (sum & 0xffff)) as u16).to_be_bytes()
    }

    /// From the server of the packet, or from somebody else.
    fn message(packet: &[u8], [kind, code]: [u8; 2], quoted: usize, from: Option<[u8; 4]>, lives: u8, id: u16) -> Vec<u8> {
        let quote = &packet[..packet.len().min(quoted)];
        let mut icmp = [&[kind, code, 0, 0, 0, 0, 0, 0], quote].concat();
        let sum = checksum(&icmp);
        icmp[2..4].copy_from_slice(&sum);
        let mut header = vec![0x45, 0, 0, 0, 0, 0, 0, 0, lives, 1, 0, 0];
        header[2..4].copy_from_slice(&(20 + icmp.len() as u16).to_be_bytes());
        header[4..6].copy_from_slice(&id.to_be_bytes());
        header.extend(from.as_ref().map_or(&packet[16..20], |from| &from[..]));
        header.extend(&packet[12..16]);
        let sum = checksum(&header);
        header[10..12].copy_from_slice(&sum);
        header.extend(icmp);
        header
    }

    fn run(program: &str, words: &[&str]) {
        let output = Command::new(program).args(words).output().unwrap();
        println!("{program} {}: {}", words.join(" "), String::from_utf8_lossy(&output.stdout).trim());
    }

    pub fn look() {
        let library = PathBuf::from(env::var("WINTUN").unwrap());
        let adapter = Adapter::create(&library, "Look", 0x2c9e1b74_31d5_4c0e_8f0a_5b1f6d9a7eff, 1 << 20).unwrap();
        let addresses = ["10.99.77.1", "fd77:1c0a:527e::1"].map(|text| text.parse::<IpAddr>().unwrap());
        set_up(&adapter, addresses, 1500).unwrap();
        let index = interfaces::index(adapter.luid()).unwrap();
        interfaces::add_route("203.0.113.0/24".parse().unwrap(), index, None, 0).unwrap();
        let _watch = Watch::new(false, |decided| {
            println!("    blocked: {decided:?} by {:?}", decided.filter.map(name_of));
        })
        .unwrap();
        sleep(Duration::from_secs(3));
        run("netsh.exe", &["advfirewall", "show", "allprofiles", "state"]);
        for step in 0..3 {
            match step {
                0 => println!("== as it is"),
                1 => {
                    println!("== ICMP is allowed");
                    let rule = ["advfirewall", "firewall", "add", "rule", "name=look", "protocol=icmpv4:any,any"];
                    run("netsh.exe", &[&rule[..], &["dir=in", "action=allow"]].concat());
                }
                _ => {
                    println!("== without Windows' own firewall");
                    run("netsh.exe", &["advfirewall", "set", "allprofiles", "state", "off"]);
                }
            }
            for (what, kind, quoted, from, lives, id) in [
                ("port, 1200 bytes", [3, 3], 1200, None, 64, 0),
                ("port, 548 bytes", [3, 3], 548, None, 64, 0),
                ("port, 28 bytes", [3, 3], 28, None, 64, 0),
                ("port, 28 bytes, 128 lives, a number", [3, 3], 28, None, 128, 4711),
                ("port, from a router", [3, 3], 28, Some([10, 99, 77, 2]), 128, 4711),
                ("host", [3, 1], 28, None, 128, 4711),
                ("host, from a router", [3, 1], 28, Some([10, 99, 77, 2]), 128, 4711),
                ("protocol", [3, 2], 28, None, 128, 4711),
                ("forbidden", [3, 13], 28, None, 128, 4711),
                ("too far", [11, 0], 28, Some([10, 99, 77, 2]), 128, 4711),
            ] {
                let server: SocketAddr = "203.0.113.7:3478".parse().unwrap();
                let socket = UdpSocket::bind("0.0.0.0:0").unwrap();
                socket.connect(server).unwrap();
                socket.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
                socket.send(&[7; 1000]).unwrap();
                let packet = loop {
                    let Some(packet) = adapter.receive().unwrap() else { return };
                    if packet[9] == 17 && packet[16..20] == [203, 0, 113, 7] {
                        break packet.to_vec();
                    }
                };
                let message = message(&packet, kind, quoted, from, lives, id);
                adapter.send(message.len(), |room| room.copy_from_slice(&message));
                let first = socket.recv(&mut [0; 100]);
                let second = socket.send(&[7; 10]);
                println!("{what}: {first:?}, then {second:?}");
            }
        }
        println!("the packet of an app: {:?}", ());
    }
}
