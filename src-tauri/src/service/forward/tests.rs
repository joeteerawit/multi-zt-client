//! The forward against a fake SOCKS5 proxy that records what it is asked for.

use std::net::Ipv6Addr;
use std::sync::mpsc;

use super::*;
use crate::connection::fake_cloudflared::{Fixture, capture_log, logged};

#[derive(Clone)]
enum Proxy {
    /// Connects and echoes what it gets.
    Echo,
    /// Connects, reads until the client's end of file, then answers and closes.
    AnswerAtEnd,
    /// Answers the request with this SOCKS5 error code.
    Refuse(u8),
    /// Answers the request with these bytes, then echoes what it gets.
    Reply(Vec<u8>),
    /// Wants a user name and password, which the forward does not have.
    Password,
    /// Closes the connection instead of answering the request.
    Drop,
    /// Never answers the request.
    Silent,
}

/// A fake SOCKS5 proxy on a free port. Each CONNECT request is sent on the channel.
fn proxy(behaviour: Proxy) -> (u16, mpsc::Receiver<Vec<u8>>) {
    let listener = TcpListener::bind(local(0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let (sent, requests) = mpsc::channel();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            let sent = sent.clone();
            let behaviour = behaviour.clone();
            // A client that goes early is no failure of the proxy.
            thread::spawn(move || answer(stream, &behaviour, &sent));
        }
    });
    (port, requests)
}

fn answer(
    mut stream: TcpStream,
    behaviour: &Proxy,
    sent: &mpsc::Sender<Vec<u8>>,
) -> io::Result<()> {
    let mut greeting = [0u8; 3];
    stream.read_exact(&mut greeting)?;
    assert_eq!(greeting, [5, 1, 0]);
    if let Proxy::Password = behaviour {
        stream.write_all(&[5, 2])?;
        return stream.read_to_end(&mut Vec::new()).map(drop);
    }
    stream.write_all(&[5, 0])?;
    let mut request = vec![0u8; 4];
    stream.read_exact(&mut request)?;
    let address = match request[3] {
        1 => 4,
        4 => 16,
        3 => {
            let mut length = [0u8; 1];
            stream.read_exact(&mut length)?;
            request.push(length[0]);
            usize::from(length[0])
        }
        other => panic!("address type {other}"),
    };
    let mut rest = vec![0u8; address + 2];
    stream.read_exact(&mut rest)?;
    request.extend(rest);
    let _ = sent.send(request);
    let connected = [5, 0, 0, 1, 10, 0, 0, 9, 0x1f, 0x90];
    match behaviour {
        Proxy::Echo => {
            stream.write_all(&connected)?;
            let mut copy = stream.try_clone()?;
            io::copy(&mut stream, &mut copy)?;
        }
        Proxy::AnswerAtEnd => {
            stream.write_all(&connected)?;
            let mut got = Vec::new();
            stream.read_to_end(&mut got)?;
            stream.write_all(b"got:")?;
            stream.write_all(&got)?;
            stream.shutdown(Shutdown::Write)?;
            thread::sleep(Duration::from_millis(300));
        }
        Proxy::Refuse(code) => stream.write_all(&[5, *code, 0, 1, 0, 0, 0, 0, 0, 0])?,
        Proxy::Reply(reply) => {
            stream.write_all(reply)?;
            let mut copy = stream.try_clone()?;
            io::copy(&mut stream, &mut copy)?;
        }
        Proxy::Password | Proxy::Drop => {}
        Proxy::Silent => thread::sleep(Duration::from_secs(5)),
    }
    Ok(())
}

fn spec(host: &str, socks_port: u16) -> Spec {
    Spec {
        label: "Acme/Nonprod: Orders database".into(),
        host: host.into(),
        port: 5432,
        local_port: Fixture::port(),
        socks_port,
    }
}

fn client(forward: &Forward) -> TcpStream {
    let stream = TcpStream::connect(local(forward.local_port())).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    stream
}

fn echo(stream: &mut TcpStream, text: &[u8]) -> Vec<u8> {
    stream.write_all(text).unwrap();
    let mut back = vec![0u8; text.len()];
    stream.read_exact(&mut back).unwrap();
    back
}

/// Whether the forward closed the client: end of file or a reset, within the read timeout.
fn closed(stream: &mut TcpStream) -> bool {
    let mut byte = [0u8; 1];
    match stream.read(&mut byte) {
        Ok(0) => true,
        Ok(_) => false,
        Err(error) => !matches!(
            error.kind(),
            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
        ),
    }
}

#[test]
fn sends_a_name_as_a_name() {
    let (socks, requests) = proxy(Proxy::Echo);
    let forward = open(
        spec("orders-db.internal.acme.example", socks),
        CONNECT_TIMEOUT,
    )
    .unwrap();
    let mut stream = client(&forward);

    assert_eq!(echo(&mut stream, b"SELECT 1"), b"SELECT 1");

    let mut expected = vec![5, 1, 0, 3, 31];
    expected.extend(b"orders-db.internal.acme.example");
    expected.extend([0x15, 0x38]);
    assert_eq!(requests.recv().unwrap(), expected);
    forward.close();
}

#[test]
fn sends_ip_addresses_as_addresses() {
    let (socks, requests) = proxy(Proxy::Echo);
    for (host, expected) in [
        ("10.0.20.5", vec![5, 1, 0, 1, 10, 0, 20, 5, 0x15, 0x38]),
        (
            "fd00::5",
            vec![
                5, 1, 0, 4, 0xfd, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 5, 0x15, 0x38,
            ],
        ),
    ] {
        let forward = open(spec(host, socks), CONNECT_TIMEOUT).unwrap();
        let mut stream = client(&forward);
        assert_eq!(echo(&mut stream, b"ping"), b"ping");
        assert_eq!(requests.recv().unwrap(), expected, "{host}");
        forward.close();
    }
}

#[test]
fn a_refusal_or_a_dropped_connection_closes_the_client() {
    capture_log();
    for behaviour in [Proxy::Refuse(5), Proxy::Drop] {
        let (socks, _requests) = proxy(behaviour);
        let forward = open(
            spec("orders-db.internal.acme.example", socks),
            CONNECT_TIMEOUT,
        )
        .unwrap();
        let mut stream = client(&forward);
        assert!(closed(&mut stream));
        forward.close();
    }
    let lines = logged("Orders database");
    assert!(
        lines.iter().any(|line| line.contains("connection refused")),
        "{lines:?}"
    );
    assert!(
        lines.iter().all(|line| !line.contains("orders-db")),
        "the log names the Service, not the host: {lines:?}"
    );
}

#[test]
fn a_proxy_that_never_answers_times_out() {
    let (socks, _requests) = proxy(Proxy::Silent);
    let forward = open(
        spec("orders-db.internal.acme.example", socks),
        Duration::from_millis(300),
    )
    .unwrap();
    let mut stream = client(&forward);
    let started = Instant::now();

    assert!(closed(&mut stream));
    assert!(started.elapsed() < Duration::from_secs(3));
    forward.close();
}

#[test]
fn the_client_can_close_its_half_and_still_read() {
    let (socks, _requests) = proxy(Proxy::AnswerAtEnd);
    let forward = open(
        spec("orders-db.internal.acme.example", socks),
        CONNECT_TIMEOUT,
    )
    .unwrap();
    let mut stream = client(&forward);

    stream.write_all(b"ping").unwrap();
    stream.shutdown(Shutdown::Write).unwrap();
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).unwrap();

    assert_eq!(answer, b"got:ping");
    forward.close();
}

#[test]
fn a_port_in_use_is_refused() {
    let taken = TcpListener::bind(local(0)).unwrap();
    let mut spec = spec("orders-db.internal.acme.example", 1);
    spec.local_port = taken.local_addr().unwrap().port();

    let error = open(spec.clone(), CONNECT_TIMEOUT).err().expect("in use");

    assert_eq!(
        error,
        format!("Port {} is in use by another app.", spec.local_port)
    );
}

#[test]
fn closing_ends_the_port_and_its_connections() {
    let (socks, _requests) = proxy(Proxy::Echo);
    let forward = open(
        spec("orders-db.internal.acme.example", socks),
        CONNECT_TIMEOUT,
    )
    .unwrap();
    let port = forward.local_port();
    let mut stream = client(&forward);
    assert_eq!(echo(&mut stream, b"ping"), b"ping");

    forward.close();

    assert!(closed(&mut stream));
    assert!(!probe::port_in_use(port));
}

#[test]
fn a_reply_bound_to_a_name_or_an_ipv6_address_is_read_to_its_end() {
    let mut name = vec![5, 0, 0, 3, 9];
    name.extend(b"localhost");
    name.extend([0x1f, 0x90]);
    let mut ipv6 = vec![5, 0, 0, 4];
    ipv6.extend(Ipv6Addr::LOCALHOST.octets());
    ipv6.extend([0x1f, 0x90]);
    for reply in [name, ipv6] {
        let (socks, _requests) = proxy(Proxy::Reply(reply.clone()));
        let forward = open(
            spec("orders-db.internal.acme.example", socks),
            CONNECT_TIMEOUT,
        )
        .unwrap();
        let mut stream = client(&forward);

        // The database's bytes start right after the reply: none lost, none left over.
        assert_eq!(echo(&mut stream, b"SELECT 1"), b"SELECT 1", "{reply:?}");
        forward.close();
    }
}

/// Why the proxy did not connect to `host`, as the log line gives it.
fn refusal(behaviour: Proxy, host: &str) -> io::Error {
    let (socks, _requests) = proxy(behaviour);
    connect(&spec(host, socks), Instant::now() + CONNECT_TIMEOUT).expect_err("not connected")
}

#[test]
fn each_answer_that_is_not_a_connection_says_why() {
    for (behaviour, kind, why) in [
        (
            Proxy::Password,
            io::ErrorKind::InvalidData,
            "the proxy did not accept a connection without a password",
        ),
        (
            Proxy::Reply(vec![4, 90, 0, 0, 0, 0, 0, 0]),
            io::ErrorKind::InvalidData,
            "the proxy gave no SOCKS5 reply",
        ),
        (
            Proxy::Reply(vec![5, 0, 0, 9, 0, 0]),
            io::ErrorKind::InvalidData,
            "the proxy gave an unknown address type",
        ),
        (
            Proxy::Refuse(4),
            io::ErrorKind::ConnectionRefused,
            "the proxy refused: host unreachable",
        ),
        (
            Proxy::Refuse(2),
            io::ErrorKind::ConnectionRefused,
            "the proxy refused: not allowed",
        ),
        (
            Proxy::Refuse(0x42),
            io::ErrorKind::ConnectionRefused,
            "the proxy refused: unknown reply",
        ),
    ] {
        let error = refusal(behaviour, "orders-db.internal.acme.example");
        assert_eq!((error.kind(), error.to_string().as_str()), (kind, why));
    }
}

#[test]
fn a_host_name_longer_than_socks5_allows_is_refused() {
    let error = refusal(Proxy::Echo, &"a".repeat(256));

    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    assert_eq!(error.to_string(), "the host is too long");
}
