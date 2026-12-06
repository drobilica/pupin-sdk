use crate::view::View;
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::os::fd::AsRawFd;
use std::time::{Duration, Instant};
use subtle::ConstantTimeEq;

const STARTUP_LEASE: Duration = Duration::from_secs(120);
const IDLE_LEASE: Duration = Duration::from_secs(20);
const REQUEST_TIMEOUT: Duration = Duration::from_millis(400);
const MAX_REQUEST: usize = 8192;
const PAGE: &[u8] = include_bytes!("index.html");
const STYLE: &[u8] = include_bytes!("viewer.css");
const SCRIPT: &[u8] = include_bytes!("viewer.js");

pub fn serve(mut view: View) -> io::Result<()> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let host = listener.local_addr()?.to_string();
    let origin = format!("http://{host}");
    let mut secret = [0; 16];
    getrandom::fill(&mut secret).map_err(|e| io::Error::other(e.to_string()))?;
    let token = secret
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    let authorization = format!("Bearer {token}");
    let mut deadline = Instant::now() + STARTUP_LEASE;

    println!("{origin}/#{token}");
    io::stdout().flush()?;
    while ready(&listener, deadline)? {
        let (mut stream, _) = listener.accept()?;
        stream.set_write_timeout(Some(REQUEST_TIMEOUT))?;
        let mut buffer = [0; MAX_REQUEST];
        let route = read_route(&mut stream, &mut buffer, &host, &origin, &authorization);
        let response = match route {
            Ok(Route::Page) => respond(&mut stream, "200 OK", "text/html; charset=utf-8", PAGE),
            Ok(Route::Style) => respond(&mut stream, "200 OK", "text/css; charset=utf-8", STYLE),
            Ok(Route::Script) => respond(
                &mut stream,
                "200 OK",
                "text/javascript; charset=utf-8",
                SCRIPT,
            ),
            Ok(Route::Frame) => {
                deadline = Instant::now() + IDLE_LEASE;
                match view.frame() {
                    Ok(Some(frame)) => {
                        respond(&mut stream, "200 OK", "application/octet-stream", frame)
                    }
                    Ok(None) => empty(&mut stream, "204 No Content"),
                    Err(error) => {
                        eprintln!("megalink-web: device connection ended: {error}");
                        let _ = empty(&mut stream, "410 Gone");
                        return Ok(());
                    }
                }
            }
            Err(status) => empty(&mut stream, status),
        };
        let _ = response;
    }
    Ok(())
}

fn ready(listener: &TcpListener, deadline: Instant) -> io::Result<bool> {
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        let millis = left.as_millis().clamp(1, i32::MAX as u128) as i32;
        let mut fd = libc::pollfd {
            fd: listener.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: poll receives one live pollfd for the duration of the call.
        let count = unsafe { libc::poll(&mut fd, 1, millis) };
        match count {
            n if n > 0 => return Ok(fd.revents & libc::POLLIN != 0),
            0 => continue,
            _ => {
                let error = io::Error::last_os_error();
                if error.kind() != io::ErrorKind::Interrupted {
                    return Err(error);
                }
            }
        }
    }
    Ok(false)
}

#[derive(Debug, PartialEq, Eq)]
enum Route {
    Page,
    Style,
    Script,
    Frame,
}

type RequestResult = Result<Route, &'static str>;
const BAD_REQUEST: &str = "400 Bad Request";
const FORBIDDEN: &str = "403 Forbidden";

fn read_route(
    stream: &mut TcpStream,
    buffer: &mut [u8; MAX_REQUEST],
    host: &str,
    origin: &str,
    authorization: &str,
) -> RequestResult {
    let deadline = Instant::now() + REQUEST_TIMEOUT;
    let mut used = 0;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() || used == buffer.len() {
            return Err(BAD_REQUEST);
        }
        stream
            .set_read_timeout(Some(left))
            .map_err(|_| BAD_REQUEST)?;
        let count = stream.read(&mut buffer[used..]).map_err(|_| BAD_REQUEST)?;
        if count == 0 {
            return Err(BAD_REQUEST);
        }
        used += count;
        let mut headers = [httparse::EMPTY_HEADER; 32];
        let mut request = httparse::Request::new(&mut headers);
        match request.parse(&buffer[..used]).map_err(|_| BAD_REQUEST)? {
            httparse::Status::Partial => continue,
            httparse::Status::Complete(end) if end == used => {
                return route(&request, host, origin, authorization);
            }
            httparse::Status::Complete(_) => return Err(BAD_REQUEST),
        }
    }
}

fn header<'a>(
    request: &'a httparse::Request<'_, '_>,
    name: &str,
) -> Result<Option<&'a [u8]>, &'static str> {
    let mut matches = request
        .headers
        .iter()
        .filter(|field| field.name.eq_ignore_ascii_case(name));
    let first = matches.next();
    if matches.next().is_some() {
        return Err(BAD_REQUEST);
    }
    Ok(first.map(|field| field.value))
}

fn route(
    request: &httparse::Request<'_, '_>,
    host: &str,
    origin: &str,
    authorization: &str,
) -> RequestResult {
    if request.version != Some(1)
        || header(request, "transfer-encoding")?.is_some()
        || header(request, "content-length")?.is_some_and(|length| length != b"0")
    {
        return Err(BAD_REQUEST);
    }
    if header(request, "host")? != Some(host.as_bytes())
        || header(request, "origin")?.is_some_and(|value| value != origin.as_bytes())
    {
        return Err(FORBIDDEN);
    }
    if request.method != Some("GET") {
        return Err("405 Method Not Allowed");
    }
    match request.path {
        Some("/") => Ok(Route::Page),
        Some("/viewer.css") => Ok(Route::Style),
        Some("/viewer.js") => Ok(Route::Script),
        Some("/frame") => {
            if header(request, "sec-fetch-site")? != Some(b"same-origin")
                || !header(request, "authorization")?
                    .is_some_and(|value| bool::from(value.ct_eq(authorization.as_bytes())))
            {
                return Err(FORBIDDEN);
            }
            Ok(Route::Frame)
        }
        _ => Err("404 Not Found"),
    }
}

fn empty(stream: &mut TcpStream, status: &str) -> io::Result<()> {
    respond(stream, status, "text/plain", &[])
}

fn respond(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &[u8],
) -> io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {status}\r\nConnection: close\r\nCache-Control: no-store\r\n\
         Content-Type: {content_type}\r\nX-Content-Type-Options: nosniff\r\n\
         Referrer-Policy: no-referrer\r\nCross-Origin-Resource-Policy: same-origin\r\n\
         X-Frame-Options: DENY\r\nContent-Security-Policy: default-src 'none'; \
         script-src 'self'; style-src 'self'; connect-src 'self'; frame-ancestors 'none'; \
         base-uri 'none'; form-action 'none'\r\n"
    )?;
    if status != "204 No Content" {
        write!(stream, "Content-Length: {}\r\n", body.len())?;
    }
    stream.write_all(b"\r\n")?;
    stream.write_all(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(bytes: &[u8]) -> RequestResult {
        let mut fields = [httparse::EMPTY_HEADER; 16];
        let mut request = httparse::Request::new(&mut fields);
        assert!(request.parse(bytes).unwrap().is_complete());
        route(
            &request,
            "127.0.0.1:2000",
            "http://127.0.0.1:2000",
            "Bearer fixture",
        )
    }

    #[test]
    fn frames_require_the_viewer_token_and_same_origin() {
        assert_eq!(request(b"GET /frame HTTP/1.1\r\nHost: 127.0.0.1:2000\r\nSec-Fetch-Site: same-origin\r\nAuthorization: Bearer fixture\r\n\r\n"), Ok(Route::Frame));
        assert_eq!(request(b"GET /frame HTTP/1.1\r\nHost: 127.0.0.1:2000\r\nSec-Fetch-Site: same-origin\r\n\r\n"), Err(FORBIDDEN));
        assert_eq!(request(b"GET /frame HTTP/1.1\r\nHost: 127.0.0.1:2000\r\nSec-Fetch-Site: cross-site\r\nAuthorization: Bearer fixture\r\n\r\n"), Err(FORBIDDEN));
    }

    #[test]
    fn serves_only_the_local_read_only_surface() {
        assert_eq!(
            request(b"GET / HTTP/1.1\r\nHost: 127.0.0.1:2000\r\n\r\n"),
            Ok(Route::Page)
        );
        assert_eq!(
            request(
                b"GET / HTTP/1.1\r\nHost: 127.0.0.1:2000\r\nOrigin: http://localhost:2000\r\n\r\n"
            ),
            Err(FORBIDDEN)
        );
        assert_eq!(
            request(b"GET / HTTP/1.1\r\nHost: localhost:2000\r\n\r\n"),
            Err(FORBIDDEN)
        );
        assert_eq!(
            request(b"POST /frame HTTP/1.1\r\nHost: 127.0.0.1:2000\r\n\r\n"),
            Err("405 Method Not Allowed")
        );
        assert_eq!(
            request(b"GET /keys HTTP/1.1\r\nHost: 127.0.0.1:2000\r\n\r\n"),
            Err("404 Not Found")
        );
    }
}
