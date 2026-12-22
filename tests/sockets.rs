use doorman::{Socket, sockets};

const SOCKET: u32 = 0x01;
const INTERNET: u32 = 0x10;

/// Builds the table as xnu's get_pcblist_n does: a header, then records that start with their own
/// length and kind and are padded to 8 bytes.
struct Table(Vec<u8>);

impl Table {
    fn new() -> Self {
        Self(header())
    }

    fn internet(self, version: u8, remote: ([u8; 16], u16), local: ([u8; 16], u16)) -> Self {
        let mut body = [0; 96];
        body[8..10].copy_from_slice(&remote.1.to_be_bytes());
        body[10..12].copy_from_slice(&local.1.to_be_bytes());
        body[36] = version;
        body[40..56].copy_from_slice(&remote.0);
        body[56..72].copy_from_slice(&local.0);
        self.record(INTERNET, &body)
    }

    fn socket(self, last_pid: i32, effective_pid: i32) -> Self {
        let mut body = [0; 92];
        body[60..64].copy_from_slice(&last_pid.to_ne_bytes());
        body[64..68].copy_from_slice(&effective_pid.to_ne_bytes());
        self.record(SOCKET, &body)
    }

    fn record(mut self, kind: u32, body: &[u8]) -> Self {
        let length = 8 + body.len();
        self.0.extend((length as u32).to_ne_bytes());
        self.0.extend(kind.to_ne_bytes());
        self.0.extend(body);
        self.0.resize(self.0.len() + length.next_multiple_of(8) - length, 0);
        self
    }

    fn end(mut self) -> Vec<u8> {
        self.0.extend(header());
        self.0
    }
}

fn header() -> Vec<u8> {
    let mut header = vec![0; 24];
    header[..4].copy_from_slice(&24u32.to_ne_bytes());
    header
}

fn v4(address: [u8; 4]) -> [u8; 16] {
    let mut padded = [0; 16];
    padded[12..].copy_from_slice(&address);
    padded
}

fn v6(address: &str) -> [u8; 16] {
    address.parse::<std::net::Ipv6Addr>().unwrap().octets()
}

fn socket(local: &str, remote: &str, process: i32, acting_for: Option<i32>) -> Socket {
    Socket { local: local.parse().unwrap(), remote: remote.parse().unwrap(), process, acting_for }
}

#[test]
fn reads_both_ends_and_the_process() {
    let table = Table::new()
        .internet(1, (v4([93, 184, 216, 34]), 443), (v4([10, 0, 0, 5]), 50123))
        .socket(712, 0)
        .record(0x02, &[0; 24])
        .record(0x20, &[0; 200])
        .internet(2, (v6("2606:4700::1111"), 443), (v6("2001:db8::5"), 50124))
        .socket(713, 0)
        .end();
    assert_eq!(
        sockets(&table),
        [
            socket("10.0.0.5:50123", "93.184.216.34:443", 712, None),
            socket("[2001:db8::5]:50124", "[2606:4700::1111]:443", 713, None),
        ]
    );
}

/// macOS fetches some connections for an app in a helper such as nsurlsessiond.
#[test]
fn says_which_process_a_helper_acts_for() {
    let ends = ((v4([93, 184, 216, 34]), 443), (v4([10, 0, 0, 5]), 50123));
    let table = |effective| Table::new().internet(1, ends.0, ends.1).socket(300, effective).end();
    assert_eq!(sockets(&table(712))[0].acting_for, Some(712));
    assert_eq!(sockets(&table(300))[0].acting_for, None);
}

/// Later macOS versions append fields, so records are walked by the length they state.
#[test]
fn accepts_longer_records() {
    let mut table = Table::new().internet(1, (v4([1, 1, 1, 1]), 53), (v4([10, 0, 0, 5]), 50123));
    let mut body = [9; 140];
    body[60..64].copy_from_slice(&712i32.to_ne_bytes());
    body[64..68].copy_from_slice(&0i32.to_ne_bytes());
    table = table.record(SOCKET, &body);
    assert_eq!(sockets(&table.end()), [socket("10.0.0.5:50123", "1.1.1.1:53", 712, None)]);
}

#[test]
fn stops_at_a_damaged_record() {
    assert_eq!(sockets(&[]), []);
    let whole = Table::new().internet(1, (v4([1, 1, 1, 1]), 53), (v4([10, 0, 0, 5]), 50123)).socket(712, 0).end();
    for length in 0..whole.len() {
        assert!(sockets(&whole[..length]).len() <= 1);
    }
    let zero_length = [header(), vec![0; 64]].concat();
    assert_eq!(sockets(&zero_length), []);
}
