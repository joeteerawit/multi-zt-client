//! Checks on a Connection's local port.

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::thread;
use std::time::{Duration, Instant};

fn local(port: u16) -> SocketAddr {
    SocketAddr::from((Ipv4Addr::LOCALHOST, port))
}

/// How long a port must stay taken before it counts. macOS cannot start a program and close our
/// sockets for it in one step, so a cloudflared starting right now can hold a port we just
/// closed for a moment: about 1 ms, longer on a busy Mac.
const TAKEN: Duration = Duration::from_millis(500);

/// Listens on the port, unless it stays taken.
pub fn listen(port: u16) -> io::Result<TcpListener> {
    let deadline = Instant::now() + TAKEN;
    loop {
        match TcpListener::bind(local(port)) {
            Err(error) if error.kind() == io::ErrorKind::AddrInUse && Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(5));
            }
            result => return result,
        }
    }
}

/// Whether another program listens on the port, checked before cloudflared starts. Binding
/// alone misses a program listening on all addresses, because the bind reuses the address,
/// so a connection attempt checks for that too.
pub fn port_in_use(port: u16) -> bool {
    let answers = || TcpStream::connect_timeout(&local(port), Duration::from_millis(200)).is_ok();
    let deadline = Instant::now() + TAKEN;
    while answers() || TcpListener::bind(local(port)).is_err() {
        if Instant::now() >= deadline {
            return true;
        }
        thread::sleep(Duration::from_millis(5));
    }
    false
}

/// Proves the whole path works: connects to the local port and asks the SOCKS5 proxy at the
/// far end of the tunnel for a handshake without authentication (`05 01 00`). Only a reply
/// of `05 00` passes, and it can only come back through Access and the tunnel. The first
/// connection also makes cloudflared fetch a token, so `timeout` covers a sign-in.
pub fn socks_handshake(port: u16, timeout: Duration) -> io::Result<()> {
    let deadline = Instant::now() + timeout;
    let mut stream = TcpStream::connect_timeout(&local(port), timeout.min(Duration::from_secs(3)))?;
    stream.set_write_timeout(Some(Duration::from_secs(3)))?;
    stream.write_all(&[0x05, 0x01, 0x00])?;
    let mut reply = [0u8; 2];
    let mut read = 0;
    while read < reply.len() {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        stream.set_read_timeout(Some(left))?;
        match stream.read(&mut reply[read..]) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => read += n,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                return Err(io::ErrorKind::TimedOut.into());
            }
            Err(error) => return Err(error),
        }
    }
    if reply == [0x05, 0x00] {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "not a SOCKS5 reply",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connection::fake_cloudflared::Fixture;
    use std::thread;

    fn serve_once(reply: &'static [u8]) -> u16 {
        let listener = TcpListener::bind(local(0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0u8; 3];
            stream.read_exact(&mut request).unwrap();
            assert_eq!(request, [5, 1, 0]);
            stream.write_all(reply).unwrap();
            thread::sleep(Duration::from_millis(200));
        });
        port
    }

    #[test]
    fn passes_only_on_a_socks5_reply() {
        assert!(socks_handshake(serve_once(&[5, 0]), Duration::from_secs(2)).is_ok());
        assert!(socks_handshake(serve_once(&[5, 0xff]), Duration::from_secs(2)).is_err());
        assert!(socks_handshake(serve_once(&[]), Duration::from_secs(2)).is_err());
    }

    #[test]
    fn a_silent_proxy_times_out() {
        let listener = TcpListener::bind(local(0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let started = Instant::now();

        let result = socks_handshake(port, Duration::from_millis(300));

        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::TimedOut);
        assert!(started.elapsed() < Duration::from_secs(2));
        drop(listener);
    }

    #[test]
    fn finds_a_port_in_use() {
        let listener = TcpListener::bind(local(0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        assert!(port_in_use(port));
        drop(listener);
        assert!(!port_in_use(port));
    }

    #[test]
    fn a_port_held_for_a_moment_is_free() {
        for check in [(|port| !port_in_use(port)) as fn(u16) -> bool, |port| {
            listen(port).is_ok()
        }] {
            let port = Fixture::port();
            let held = TcpListener::bind(local(port)).unwrap();
            let release = thread::spawn(move || {
                thread::sleep(Duration::from_millis(20));
                drop(held);
            });
            assert!(check(port));
            release.join().unwrap();
        }
    }
}
