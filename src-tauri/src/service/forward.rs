//! A database's local port: a listener on `127.0.0.1:<local port>` that sends each connection
//! to the database's host and port through the Connection's SOCKS5 proxy. Any TCP protocol
//! works, because the bytes are only copied. A host name is sent to the proxy as a name, so it
//! is looked up on the far side; an IP address is sent as an address.
//!
//! The log names the Service, never the host or port people connect to.

use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::connection::probe;

/// What a forward needs. Two forwards with the same spec are the same forward.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spec {
    /// `Organization/Connection: Service`, for the log.
    pub label: String,
    pub host: String,
    pub port: u16,
    pub local_port: u16,
    /// The Connection's local port, where cloudflared serves SOCKS5.
    pub socks_port: u16,
}

/// How long a new connection may take to get through the proxy to the database. The first one
/// after a start can wait for cloudflared to fetch a token.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);

/// A listening local port. Closing it, or dropping it, closes the port and every connection
/// through it.
pub struct Forward {
    local_port: u16,
    stop: Arc<AtomicBool>,
    open: Arc<Mutex<Vec<(u64, TcpStream)>>>,
    thread: Option<JoinHandle<()>>,
}

fn local(port: u16) -> SocketAddr {
    SocketAddr::from((Ipv4Addr::LOCALHOST, port))
}

/// Starts listening. A port another program holds is refused with the reason shown on the
/// Service.
pub fn open(spec: Spec, connect_timeout: Duration) -> Result<Forward, String> {
    let in_use = || format!("Port {} is in use by another app.", spec.local_port);
    if probe::port_in_use(spec.local_port) {
        return Err(in_use());
    }
    let listener = TcpListener::bind(local(spec.local_port)).map_err(|_| in_use())?;
    let stop = Arc::new(AtomicBool::new(false));
    let open: Arc<Mutex<Vec<(u64, TcpStream)>>> = Arc::default();
    log::info!(
        "[{}] listening on 127.0.0.1:{}",
        spec.label,
        spec.local_port
    );
    let local_port = spec.local_port;
    let thread = {
        let stop = stop.clone();
        let open = open.clone();
        thread::Builder::new()
            .name(format!("forward-{}", spec.local_port))
            .spawn(move || accept(listener, spec, connect_timeout, stop, open))
            .map_err(|error| format!("The local port did not open: {error}."))?
    };
    Ok(Forward {
        local_port,
        stop,
        open,
        thread: Some(thread),
    })
}

impl Forward {
    pub fn local_port(&self) -> u16 {
        self.local_port
    }

    /// Closes the port and every connection through it, and waits until the port is free.
    pub fn close(mut self) {
        self.shut();
    }

    fn shut(&mut self) {
        let Some(thread) = self.thread.take() else {
            return;
        };
        self.stop.store(true, Ordering::SeqCst);
        // Wakes the accept loop, which then sees the flag.
        let _ = TcpStream::connect_timeout(&local(self.local_port), Duration::from_millis(500));
        for (_, stream) in self
            .open
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .drain(..)
        {
            let _ = stream.shutdown(Shutdown::Both);
        }
        let _ = thread.join();
    }
}

impl Drop for Forward {
    fn drop(&mut self) {
        self.shut();
    }
}

static IDS: AtomicU64 = AtomicU64::new(1);

fn accept(
    listener: TcpListener,
    spec: Spec,
    connect_timeout: Duration,
    stop: Arc<AtomicBool>,
    open: Arc<Mutex<Vec<(u64, TcpStream)>>>,
) {
    for client in listener.incoming() {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        let client = match client {
            Ok(client) => client,
            Err(error) => {
                // For example too many open files: wait instead of spinning.
                log::warn!("[{}] cannot accept a connection: {error}", spec.label);
                thread::sleep(Duration::from_millis(100));
                continue;
            }
        };
        let id = IDS.fetch_add(1, Ordering::SeqCst);
        let Ok(kept) = client.try_clone() else {
            continue;
        };
        open.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((id, kept));
        let spec = spec.clone();
        let open = open.clone();
        let stop = stop.clone();
        let _ = thread::Builder::new()
            .name(format!("forward-{}-{id}", spec.local_port))
            .spawn(move || {
                serve(client, &spec, connect_timeout, &stop, &open, id);
                open.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .retain(|(other, _)| *other != id);
            });
    }
    log::info!("[{}] closed 127.0.0.1:{}", spec.label, spec.local_port);
}

fn serve(
    client: TcpStream,
    spec: &Spec,
    connect_timeout: Duration,
    stop: &AtomicBool,
    open: &Mutex<Vec<(u64, TcpStream)>>,
    id: u64,
) {
    let upstream = match connect(spec, Instant::now() + connect_timeout) {
        Ok(upstream) => upstream,
        Err(error) => {
            log::warn!("[{}] a connection did not get through: {error}", spec.label);
            let _ = client.shutdown(Shutdown::Both);
            return;
        }
    };
    let Ok(kept) = upstream.try_clone() else {
        return;
    };
    {
        let mut open = open.lock().unwrap_or_else(PoisonError::into_inner);
        open.push((id, kept));
        // Closed meanwhile: `shut` has already shut down the list it found.
        if stop.load(Ordering::SeqCst) {
            for (_, stream) in open.iter().filter(|(other, _)| *other == id) {
                let _ = stream.shutdown(Shutdown::Both);
            }
        }
    }
    let _ = client.set_nodelay(true);
    let _ = upstream.set_nodelay(true);
    let (Ok(client_reader), Ok(upstream_reader)) = (client.try_clone(), upstream.try_clone())
    else {
        return;
    };
    let up = thread::spawn(move || pump(client_reader, upstream));
    pump(upstream_reader, client);
    let _ = up.join();
}

/// Copies until end of file, then closes the writing half of `to`, so the other side sees
/// the end too while the opposite direction keeps flowing.
fn pump(mut from: TcpStream, mut to: TcpStream) {
    match io::copy(&mut from, &mut to) {
        Ok(_) => {
            let _ = to.shutdown(Shutdown::Write);
        }
        Err(_) => {
            let _ = to.shutdown(Shutdown::Both);
            let _ = from.shutdown(Shutdown::Both);
        }
    }
}

/// Connects to the proxy and asks it for the database (RFC 1928, no authentication).
fn connect(spec: &Spec, deadline: Instant) -> io::Result<TcpStream> {
    let left = || deadline.saturating_duration_since(Instant::now());
    let mut stream = TcpStream::connect_timeout(
        &local(spec.socks_port),
        left()
            .min(Duration::from_secs(3))
            .max(Duration::from_millis(1)),
    )?;
    write_by(&mut stream, &[0x05, 0x01, 0x00], deadline)?;
    let mut choice = [0u8; 2];
    read_by(&mut stream, &mut choice, deadline)?;
    if choice != [0x05, 0x00] {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the proxy did not accept a connection without a password",
        ));
    }
    let mut request = vec![0x05, 0x01, 0x00];
    match spec.host.parse::<IpAddr>() {
        Ok(IpAddr::V4(address)) => {
            request.push(0x01);
            request.extend(address.octets());
        }
        Ok(IpAddr::V6(address)) => {
            request.push(0x04);
            request.extend(address.octets());
        }
        Err(_) => {
            let name = spec.host.as_bytes();
            let length = u8::try_from(name.len())
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "the host is too long"))?;
            request.push(0x03);
            request.push(length);
            request.extend(name);
        }
    }
    request.extend(spec.port.to_be_bytes());
    write_by(&mut stream, &request, deadline)?;

    let mut reply = [0u8; 4];
    read_by(&mut stream, &mut reply, deadline)?;
    if reply[0] != 0x05 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the proxy gave no SOCKS5 reply",
        ));
    }
    if reply[1] != 0x00 {
        return Err(io::Error::new(
            io::ErrorKind::ConnectionRefused,
            format!("the proxy refused: {}", reply_text(reply[1])),
        ));
    }
    let bound = match reply[3] {
        0x01 => 4 + 2,
        0x04 => 16 + 2,
        0x03 => {
            let mut length = [0u8; 1];
            read_by(&mut stream, &mut length, deadline)?;
            usize::from(length[0]) + 2
        }
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "the proxy gave an unknown address type",
            ));
        }
    };
    let mut rest = vec![0u8; bound];
    read_by(&mut stream, &mut rest, deadline)?;
    stream.set_read_timeout(None)?;
    stream.set_write_timeout(None)?;
    Ok(stream)
}

fn reply_text(code: u8) -> &'static str {
    match code {
        0x01 => "general failure",
        0x02 => "not allowed",
        0x03 => "network unreachable",
        0x04 => "host unreachable",
        0x05 => "connection refused",
        0x06 => "timed out",
        0x07 => "command not supported",
        0x08 => "address type not supported",
        _ => "unknown reply",
    }
}

fn timed_out() -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, "the proxy did not answer in time")
}

fn left(deadline: Instant) -> io::Result<Duration> {
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        Err(timed_out())
    } else {
        Ok(left)
    }
}

fn read_by(stream: &mut TcpStream, buffer: &mut [u8], deadline: Instant) -> io::Result<()> {
    let mut read = 0;
    while read < buffer.len() {
        stream.set_read_timeout(Some(left(deadline)?))?;
        match stream.read(&mut buffer[read..]) {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "the proxy closed the connection",
                ));
            }
            Ok(n) => read += n,
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                return Err(timed_out());
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

fn write_by(stream: &mut TcpStream, bytes: &[u8], deadline: Instant) -> io::Result<()> {
    stream.set_write_timeout(Some(left(deadline)?))?;
    stream.write_all(bytes).map_err(|error| {
        if matches!(
            error.kind(),
            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
        ) {
            timed_out()
        } else {
            error
        }
    })
}

#[cfg(test)]
mod tests;
