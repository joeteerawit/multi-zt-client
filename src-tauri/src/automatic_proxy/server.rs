//! Serves the PAC file on `http://127.0.0.1:<port>/proxy.pac`, inside the app.
//!
//! Only loopback, only `GET` on that one path, only with a `Host` header that names the
//! server itself (so a web page cannot read it through DNS rebinding), with a limit on the
//! size of a request, the time it may take and the requests served at once. The answer is
//! never cached. The URL the Mac gets carries a version (`?v=…`, see `versioned_url`) that
//! changes with the file, because macOS and browsers keep a PAC file by its URL; the query is
//! not checked, so an older URL still gets the current file.

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

pub const PATH: &str = "/proxy.pac";
/// Request line and headers together.
pub const MAX_REQUEST: usize = 8 * 1024;
/// For the whole request. Loopback clients send it at once.
pub const REQUEST_TIME: Duration = Duration::from_secs(3);
const MAX_CLIENTS: usize = 8;

pub struct Server {
    port: u16,
    text: Arc<RwLock<String>>,
    stop: Arc<AtomicBool>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

fn local(port: u16) -> SocketAddr {
    SocketAddr::from((Ipv4Addr::LOCALHOST, port))
}

impl Server {
    /// Listens on `preferred` if it is free, so the URL stays the same between starts, and on
    /// a port the system picks otherwise.
    pub fn start(preferred: Option<u16>, text: String) -> io::Result<Server> {
        let listener = match preferred.and_then(|port| crate::connection::probe::listen(port).ok())
        {
            Some(listener) => listener,
            None => TcpListener::bind(local(0))?,
        };
        let port = listener.local_addr()?.port();
        let text = Arc::new(RwLock::new(text));
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let text = text.clone();
            let stop = stop.clone();
            thread::Builder::new()
                .name("pac-server".into())
                .spawn(move || accept(listener, port, text, stop))?
        };
        Ok(Server {
            port,
            text,
            stop,
            thread: Mutex::new(Some(thread)),
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// The URL without its version.
    pub fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}{PATH}", self.port)
    }

    /// The URL for the Mac: changes whenever the file does.
    pub fn versioned_url(&self, text: &str) -> String {
        let digest = Sha256::digest(text.as_bytes());
        let version: String = digest[..6].iter().map(|b| format!("{b:02x}")).collect();
        format!("{}?v={version}", self.base_url())
    }

    pub fn set(&self, text: String) {
        *self.text.write().unwrap_or_else(PoisonError::into_inner) = text;
    }
}

impl Server {
    /// Stops listening and frees the port, so the next start of the app can have it.
    pub fn stop(&self) {
        let Some(thread) = self
            .thread
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
        else {
            return;
        };
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect_timeout(&local(self.port), Duration::from_millis(500));
        let _ = thread.join();
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop();
    }
}

fn accept(listener: TcpListener, port: u16, text: Arc<RwLock<String>>, stop: Arc<AtomicBool>) {
    let busy = Arc::new(AtomicUsize::new(0));
    for stream in listener.incoming() {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        let Ok(stream) = stream else {
            thread::sleep(Duration::from_millis(50));
            continue;
        };
        if busy.fetch_add(1, Ordering::SeqCst) >= MAX_CLIENTS {
            busy.fetch_sub(1, Ordering::SeqCst);
            drop(stream);
            continue;
        }
        let text = text.clone();
        let busy = busy.clone();
        let spawned = thread::Builder::new()
            .name("pac-request".into())
            .spawn(move || {
                serve(stream, port, &text);
                busy.fetch_sub(1, Ordering::SeqCst);
            });
        if spawned.is_err() {
            thread::sleep(Duration::from_millis(50));
        }
    }
}

fn serve(mut stream: TcpStream, port: u16, text: &RwLock<String>) {
    let _ = stream.set_write_timeout(Some(REQUEST_TIME));
    let head = match read_head(&mut stream) {
        Ok(head) => head,
        Err(Head::TooBig) => {
            return respond(&mut stream, "431 Request Header Fields Too Large", "");
        }
        Err(Head::Slow) => return respond(&mut stream, "408 Request Timeout", ""),
        Err(Head::Closed) => return,
    };
    let Ok(head) = std::str::from_utf8(&head) else {
        return respond(&mut stream, "400 Bad Request", "");
    };
    let mut lines = head.split("\r\n");
    let request: Vec<&str> = lines.next().unwrap_or_default().split(' ').collect();
    let [method, target, version] = request[..] else {
        return respond(&mut stream, "400 Bad Request", "");
    };
    if !version.starts_with("HTTP/1.") {
        return respond(&mut stream, "400 Bad Request", "");
    }
    let host = lines.find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.eq_ignore_ascii_case("host").then(|| value.trim())
    });
    let ours = [format!("127.0.0.1:{port}"), format!("localhost:{port}")];
    if !host.is_some_and(|host| ours.iter().any(|ours| host.eq_ignore_ascii_case(ours))) {
        return respond(&mut stream, "403 Forbidden", "");
    }
    if method != "GET" {
        return respond(&mut stream, "405 Method Not Allowed", "");
    }
    if target.split('?').next() != Some(PATH) {
        return respond(&mut stream, "404 Not Found", "");
    }
    let body = text.read().unwrap_or_else(PoisonError::into_inner).clone();
    respond(&mut stream, "200 OK", &body);
}

enum Head {
    TooBig,
    Slow,
    Closed,
}

/// Reads the request line and headers, up to the blank line.
fn read_head(stream: &mut TcpStream) -> Result<Vec<u8>, Head> {
    let deadline = Instant::now() + REQUEST_TIME;
    let mut head = Vec::new();
    let mut buffer = [0u8; 1024];
    loop {
        if let Some(end) = head.windows(4).position(|w| w == b"\r\n\r\n") {
            head.truncate(end);
            return Ok(head);
        }
        if head.len() >= MAX_REQUEST {
            return Err(Head::TooBig);
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(Head::Slow);
        }
        let _ = stream.set_read_timeout(Some(left));
        match stream.read(&mut buffer) {
            Ok(0) => return Err(Head::Closed),
            Ok(read) => head.extend_from_slice(&buffer[..read]),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                return Err(Head::Slow);
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return Err(Head::Closed),
        }
    }
}

fn respond(stream: &mut TcpStream, status: &str, body: &str) {
    let content_type = if body.is_empty() {
        "text/plain; charset=utf-8"
    } else {
        "application/x-ns-proxy-autoconfig"
    };
    let allow = if status.starts_with("405") {
        "Allow: GET\r\n"
    } else {
        ""
    };
    let response = format!(
        "HTTP/1.1 {status}\r\n\
         Content-Type: {content_type}\r\n\
         Content-Length: {}\r\n\
         Cache-Control: no-store, max-age=0\r\n\
         Pragma: no-cache\r\n\
         X-Content-Type-Options: nosniff\r\n\
         {allow}\
         Connection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAC: &str = "function FindProxyForURL(url, host) { return \"DIRECT\"; }\n";

    fn ask(server: &Server, request: &[u8]) -> String {
        let mut stream = TcpStream::connect(local(server.port())).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        stream.write_all(request).unwrap();
        let mut answer = String::new();
        let _ = stream.read_to_string(&mut answer);
        answer
    }

    fn get(server: &Server, path: &str, host: &str) -> String {
        ask(
            server,
            format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: test\r\n\r\n").as_bytes(),
        )
    }

    fn status(answer: &str) -> &str {
        answer.lines().next().unwrap_or_default()
    }

    #[test]
    fn serves_the_file_with_its_type_and_no_caching() {
        let server = Server::start(None, PAC.into()).unwrap();
        let host = format!("127.0.0.1:{}", server.port());

        let answer = get(&server, "/proxy.pac?v=0123", &host);

        assert_eq!(status(&answer), "HTTP/1.1 200 OK");
        assert!(answer.contains("Content-Type: application/x-ns-proxy-autoconfig\r\n"));
        assert!(answer.contains("Cache-Control: no-store, max-age=0\r\n"));
        assert!(answer.ends_with(&format!("\r\n\r\n{PAC}")));

        server.set("changed".into());
        assert!(get(&server, "/proxy.pac", &host).ends_with("\r\n\r\nchanged"));
    }

    #[test]
    fn refuses_other_paths_methods_and_hosts() {
        let server = Server::start(None, PAC.into()).unwrap();
        let host = format!("127.0.0.1:{}", server.port());

        assert_eq!(status(&get(&server, "/", &host)), "HTTP/1.1 404 Not Found");
        assert_eq!(
            status(&get(&server, "/proxy.pac/../x", &host)),
            "HTTP/1.1 404 Not Found"
        );
        let post = format!("POST /proxy.pac HTTP/1.1\r\nHost: {host}\r\nContent-Length: 0\r\n\r\n");
        let answer = ask(&server, post.as_bytes());
        assert_eq!(status(&answer), "HTTP/1.1 405 Method Not Allowed");
        assert!(answer.contains("Allow: GET\r\n"));
        for wrong in ["attacker.example", "attacker.example:80", "127.0.0.1:1", ""] {
            let answer = get(&server, "/proxy.pac", wrong);
            assert_eq!(status(&answer), "HTTP/1.1 403 Forbidden", "{wrong:?}");
            assert!(!answer.contains("FindProxyForURL"));
        }
        let no_host = ask(&server, b"GET /proxy.pac HTTP/1.0\r\n\r\n");
        assert_eq!(status(&no_host), "HTTP/1.1 403 Forbidden");
    }

    #[test]
    fn refuses_what_is_not_an_http_request() {
        let server = Server::start(None, PAC.into()).unwrap();
        let host = format!("Host: 127.0.0.1:{}", server.port());

        for request in [
            format!("GET /proxy.pac\r\n{host}\r\n\r\n").into_bytes(),
            format!("GET /proxy.pac SPDY/3\r\n{host}\r\n\r\n").into_bytes(),
            format!("GET /proxy.pac  HTTP/1.1\r\n{host}\r\n\r\n").into_bytes(),
            [
                b"GET /proxy.pac\xff HTTP/1.1\r\n".as_slice(),
                host.as_bytes(),
                b"\r\n\r\n",
            ]
            .concat(),
        ] {
            let answer = ask(&server, &request);
            assert_eq!(
                status(&answer),
                "HTTP/1.1 400 Bad Request",
                "{}",
                String::from_utf8_lossy(&request)
            );
            assert!(!answer.contains("FindProxyForURL"));
        }
        // A client that goes before the end of its request gets nothing, and the next is served.
        drop(TcpStream::connect(local(server.port())).unwrap());
        assert_eq!(
            status(&get(&server, "/proxy.pac", &host["Host: ".len()..])),
            "HTTP/1.1 200 OK"
        );
    }

    #[test]
    fn refuses_an_oversized_request() {
        let server = Server::start(None, PAC.into()).unwrap();
        let huge = format!(
            "GET /proxy.pac HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nX: {}\r\n\r\n",
            server.port(),
            "a".repeat(MAX_REQUEST)
        );

        let answer = ask(&server, huge.as_bytes());

        assert_eq!(
            status(&answer),
            "HTTP/1.1 431 Request Header Fields Too Large"
        );
    }

    #[test]
    fn a_slow_request_is_cut_off() {
        let server = Server::start(None, PAC.into()).unwrap();
        let mut stream = TcpStream::connect(local(server.port())).unwrap();
        stream.write_all(b"GET /proxy.pac HTTP/1.1\r\n").unwrap();
        let started = Instant::now();

        // Others are served meanwhile.
        let host = format!("127.0.0.1:{}", server.port());
        assert_eq!(
            status(&get(&server, "/proxy.pac", &host)),
            "HTTP/1.1 200 OK"
        );
        assert!(started.elapsed() < Duration::from_secs(1));

        let mut answer = String::new();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let _ = stream.read_to_string(&mut answer);

        assert_eq!(status(&answer), "HTTP/1.1 408 Request Timeout");
        assert!(started.elapsed() >= REQUEST_TIME - Duration::from_millis(100));
        assert!(started.elapsed() < REQUEST_TIME + Duration::from_secs(2));
    }

    #[test]
    fn keeps_its_port_when_it_is_free() {
        let first = Server::start(None, PAC.into()).unwrap();
        let port = first.port();
        drop(first);

        let again = Server::start(Some(port), PAC.into()).unwrap();
        assert_eq!(again.port(), port);

        let elsewhere = Server::start(Some(port), PAC.into()).unwrap();
        assert_ne!(elsewhere.port(), port, "taken, so another one");
    }

    #[test]
    fn the_url_changes_with_the_file() {
        let server = Server::start(None, PAC.into()).unwrap();
        let base = server.base_url();

        let one = server.versioned_url("one");
        let two = server.versioned_url("two");

        assert!(one.starts_with(&format!("{base}?v=")), "{one}");
        assert_ne!(one, two);
        assert_eq!(one, server.versioned_url("one"));
    }
}
