use doorman::{Incomplete, requested_host};

const HANDSHAKE: u8 = 22;

fn with_length(prefix: usize, body: &[u8]) -> Vec<u8> {
    let length = (body.len() as u32).to_be_bytes();
    [&length[4 - prefix..], body].concat()
}

/// A TLS ClientHello with the given extensions, without the record around it.
fn client_hello(extensions: &[u8]) -> Vec<u8> {
    let body = [
        &[3, 3][..],
        &[0; 32],                             // random
        &with_length(1, &[7; 32]),            // session id
        &with_length(2, &[0x13, 1, 0x13, 2]), // cipher suites
        &with_length(1, &[0]),                // compression
        &with_length(2, extensions),
    ]
    .concat();
    [&[1][..], &with_length(3, &body)].concat()
}

fn extension(kind: u16, body: &[u8]) -> Vec<u8> {
    [&kind.to_be_bytes()[..], &with_length(2, body)].concat()
}

fn server_name(name: &str) -> Vec<u8> {
    let entry = [&[0][..], &with_length(2, name.as_bytes())].concat();
    extension(0, &with_length(2, &entry))
}

fn record(kind: u8, body: &[u8]) -> Vec<u8> {
    [&[kind, 3, 1][..], &with_length(2, body)].concat()
}

fn host(bytes: &[u8]) -> Option<String> {
    requested_host(bytes).unwrap().map(|host| host.to_string())
}

#[test]
fn reads_the_server_name_from_tls() {
    let extensions = [extension(10, &[0, 2, 0, 29]), server_name("Example.com"), extension(43, &[2, 3, 4])].concat();
    assert_eq!(host(&record(HANDSHAKE, &client_hello(&extensions))).as_deref(), Some("example.com"));
}

#[test]
fn reads_a_hello_split_over_two_records() {
    let hello = client_hello(&server_name("example.com"));
    let (start, end) = hello.split_at(20);
    let bytes = [record(HANDSHAKE, start), record(HANDSHAKE, end)].concat();
    assert_eq!(host(&bytes).as_deref(), Some("example.com"));
}

#[test]
fn waits_for_the_rest_of_the_hello() {
    let bytes = record(HANDSHAKE, &client_hello(&server_name("example.com")));
    for length in 0..bytes.len() {
        assert_eq!(requested_host(&bytes[..length]), Err(Incomplete), "{length} bytes");
    }
}

#[test]
fn tls_without_a_server_name_has_no_host() {
    assert_eq!(host(&record(HANDSHAKE, &client_hello(&extension(43, &[2, 3, 4])))), None);
    assert_eq!(host(&record(HANDSHAKE, &client_hello(&[]))), None);
}

#[test]
fn damaged_tls_has_no_host() {
    let mut hello = client_hello(&server_name("example.com"));
    hello[38] = 255; // the session id runs past the end
    assert_eq!(host(&record(HANDSHAKE, &hello)), None);
    assert_eq!(host(&record(HANDSHAKE, &[2, 0, 0, 0])), None);
    assert_eq!(host(&[record(HANDSHAKE, &[1, 0, 0, 9]), record(23, &[0; 9])].concat()), None);
}

#[test]
fn reads_the_host_header_from_http() {
    assert_eq!(host(b"GET / HTTP/1.1\r\nAccept: */*\r\nhost: Example.com\r\n\r\n").as_deref(), Some("example.com"));
    assert_eq!(host(b"POST /x HTTP/1.1\r\nHost: example.com:8080\r\n\r\nbody").as_deref(), Some("example.com"));
}

#[test]
fn stops_at_the_host_header_without_waiting_for_the_rest() {
    assert_eq!(host(b"GET / HTTP/1.1\r\nHost: example.com\r\nCookie: abc").as_deref(), Some("example.com"));
}

#[test]
fn waits_for_the_rest_of_the_request() {
    let request = b"GET / HTTP/1.1\r\nHost: example.com\r\n";
    for length in 0..request.len() - 2 {
        assert_eq!(requested_host(&request[..length]), Err(Incomplete), "{length} bytes");
    }
}

#[test]
fn http_without_a_host_has_none() {
    assert_eq!(host(b"GET / HTTP/1.0\r\n\r\nHost: example.com\r\n"), None);
    assert_eq!(host(b"GET / HTTP/1.1\r\nHost: 93.184.216.34\r\n\r\n"), None);
}

#[test]
fn other_protocols_have_no_host() {
    assert_eq!(host(b"SSH-2.0-OpenSSH_9.0\r\n"), None);
    assert_eq!(host(b"EHLO example.com\r\n"), None);
    assert_eq!(host(&[0, 1, 2, 3]), None);
}

/// The name ends up in an alert and in the rules file, so it may hold nothing but a host name.
#[test]
fn a_name_that_is_not_a_host_name_is_ignored() {
    for name in ["x\nallow * *", "exa mple.com", "", ".", "a..b", "*.example.com", "ex\u{e4}mple.com"] {
        assert_eq!(host(&record(HANDSHAKE, &client_hello(&server_name(name)))), None, "{name:?}");
    }
}
