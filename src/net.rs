//! HTTP/1.1 client: redirects, TLS from Windows, connections kept for the next request to the same server.
use crate::util::*;
use std::{io::{self, Read, Write}, net::{TcpStream, ToSocketAddrs}, sync::{Mutex, OnceLock}, time::{Duration, Instant}};

fn bad(s: impl Into<String>) -> io::Error { io::Error::other(s.into()) }
pub enum Wire { Plain(TcpStream), Tls(Box<native_tls::TlsStream<TcpStream>>) }
impl Wire {
    pub fn read(&mut self, b: &mut [u8]) -> io::Result<usize> { match self { Wire::Plain(s) => s.read(b), Wire::Tls(s) => s.read(b) } }
    pub fn send(&mut self, b: &[u8]) -> io::Result<()> { match self { Wire::Plain(s) => s.write_all(b), Wire::Tls(s) => { s.write_all(b)?; s.flush() } } }
    pub fn sock(&self) -> &TcpStream { match self { Wire::Plain(s) => s, Wire::Tls(s) => s.get_ref() } }
}
pub struct Url { pub https: bool, pub host: String, pub port: u16, pub path: String }
impl Url {
    pub fn parse(u: &str) -> Option<Url> {
        let (scheme, rest) = u.split_once("://")?;
        let https = match scheme.to_lowercase().as_str() { "https" | "wss" => true, "http" | "ws" => false, _ => return None };
        let rest = rest.split('#').next()?;
        let cut = rest.find(['/', '?']).unwrap_or(rest.len());
        let (host, path) = rest.split_at(cut);
        let host = host.rsplit('@').next()?;
        let (host, port) = match host.rsplit_once(':') { Some((h, p)) => (h, p.parse().ok()?), None => (host, if https { 443 } else { 80 }) };
        if host.is_empty() { return None }
        let path: String = path.bytes().map(|b| if b <= 32 || b >= 127 { format!("%{b:02X}") } else { (b as char).to_string() }).collect();
        Some(Url { https, host: host.to_lowercase(), port, path: if path.starts_with('/') { path } else { format!("/{path}") } })
    }
    fn join(&self, to: &str) -> String {
        if to.contains("://") { return to.into() }
        let s = if self.https { "https" } else { "http" };
        if let Some(r) = to.strip_prefix("//") { return format!("{s}://{r}") }
        let base = self.path.split('?').next().unwrap_or("/");
        let dir = &base[..base.rfind('/').map_or(0, |i| i + 1)];
        format!("{s}://{}:{}{}{to}", self.host, self.port, if to.starts_with('/') { "" } else { dir })
    }
}

enum Body { Len(u64), Chunk(u64, bool), Close, End }
pub struct Resp { pub status: u16, /// the address after redirects
    pub url: String, headers: Vec<(String, String)>, wire: Option<Wire>, home: String, buf: Vec<u8>, pos: usize, body: Body }
impl Resp {
    pub fn header(&self, k: &str) -> &str { self.headers.iter().find(|h| h.0.eq_ignore_ascii_case(k)).map_or("", |h| &h.1) }
    fn fill(&mut self) -> io::Result<bool> {
        if self.pos < self.buf.len() { return Ok(true) }
        self.buf.resize(65536, 0);
        self.pos = 0;
        match self.wire.as_mut().map_or(Ok(0), |w| w.read(&mut self.buf)) { Ok(n) => { self.buf.truncate(n); Ok(n > 0) } Err(e) => { self.buf.clear(); Err(e) } }
    }
    fn line(&mut self) -> io::Result<String> {
        let mut out = vec![];
        loop {
            if !self.fill()? || out.len() > 65536 { return Err(bad("not an HTTP answer")) }
            let b = self.buf[self.pos];
            self.pos += 1;
            if b == b'\n' { break }
            out.push(b);
        }
        Ok(String::from_utf8_lossy(&out).trim_end_matches('\r').into())
    }
    /// The value of a cookie this answer sets.
    pub fn cookie(&self, name: &str) -> Option<String> { self.headers.iter().filter(|h| h.0.eq_ignore_ascii_case("Set-Cookie")).find_map(|h| h.1.split(';').next()?.split_once('=').filter(|c| c.0.trim() == name).map(|c| c.1.trim().to_string())) }
    pub fn bytes(&mut self, max: u64) -> io::Result<Vec<u8>> { let mut b = vec![]; self.take(max).read_to_end(&mut b)?; Ok(b) }
    pub fn json(&mut self, max: u64) -> io::Result<J> { Ok(serde_json::from_slice(&self.bytes(max)?)?) }
}
/// Free connections, by server.
static FREE: Mutex<Vec<(String, Instant, Wire)>> = Mutex::new(vec![]);
const KEEP: Duration = Duration::from_secs(50);
fn free(home: &str) -> Option<Wire> {
    let v = &mut *lock(&FREE);
    v.retain(|c| c.1.elapsed() < KEEP);
    v.iter().rposition(|c| c.0 == home).map(|i| v.remove(i).2)
}
impl Drop for Resp {
    /// Read to its end, the connection can serve another request.
    fn drop(&mut self) {
        if !matches!(self.body, Body::End | Body::Len(0)) || self.pos < self.buf.len() || self.home.is_empty() || self.header("Connection").eq_ignore_ascii_case("close") { return }
        if let Some(w) = self.wire.take() { let v = &mut *lock(&FREE); if v.len() >= 12 { v.remove(0); } v.push((std::mem::take(&mut self.home), Instant::now(), w)) }
    }
}
impl Read for Resp {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        if b.is_empty() { return Ok(0) }
        if let Body::Chunk(0, first) = self.body {
            if !first { self.line()?; }
            let n = u64::from_str_radix(self.line()?.split(';').next().unwrap_or("").trim(), 16).map_err(|_| bad("not an HTTP answer"))?;
            self.body = if n == 0 { Body::End } else { Body::Chunk(n, false) };
        }
        let room = match self.body { Body::End | Body::Len(0) => return Ok(0), Body::Len(n) | Body::Chunk(n, _) => n, Body::Close => u64::MAX };
        if !self.fill()? { return if matches!(self.body, Body::Close) { self.body = Body::End; Ok(0) } else { Err(io::ErrorKind::UnexpectedEof.into()) } }
        let n = (self.buf.len() - self.pos).min(b.len()).min(room.min(1 << 30) as usize);
        b[..n].copy_from_slice(&self.buf[self.pos..self.pos + n]);
        self.pos += n;
        if let Body::Len(x) | Body::Chunk(x, _) = &mut self.body { *x -= n as u64 }
        Ok(n)
    }
}

/// A new connection. t: the longest wait for the next piece of the answer.
pub fn connect(host: &str, port: u16, tls: bool, t: Duration) -> io::Result<Wire> {
    static TLS: OnceLock<native_tls::TlsConnector> = OnceLock::new();
    let mut sock = Err(bad("unknown address"));
    for a in (host, port).to_socket_addrs()? { sock = TcpStream::connect_timeout(&a, t.min(Duration::from_secs(20))); if sock.is_ok() { break } }
    let sock = sock?;
    sock.set_read_timeout(Some(t))?;
    sock.set_write_timeout(Some(t))?;
    let _ = sock.set_nodelay(true);
    Ok(if tls { Wire::Tls(Box::new(TLS.get_or_init(|| native_tls::TlsConnector::new().expect("TLS")).connect(host, sock).map_err(|e| bad(format!("TLS: {e}")))?)) } else { Wire::Plain(sock) })
}
/// One request, without following redirects.
pub fn ask(method: &str, url: &str, headers: &[(&str, &str)], body: Option<&[u8]>, t: Duration) -> io::Result<Resp> {
    let u = Url::parse(url).ok_or_else(|| bad("bad address"))?;
    let host = if matches!(u.port, 80 | 443) { u.host.clone() } else { format!("{}:{}", u.host, u.port) };
    let mut q = format!("{method} {} HTTP/1.1\r\nHost: {host}\r\n", u.path);
    let own = format!("{}/{}", crate::APP, crate::VERSION);
    for (k, v) in [("User-Agent", own.as_str()), ("Accept", "*/*"), ("Accept-Encoding", "identity")] { if !headers.iter().any(|h| h.0.eq_ignore_ascii_case(k)) { q += &format!("{k}: {v}\r\n") } }
    for (k, v) in headers { q += &format!("{k}: {}\r\n", v.replace(['\r', '\n'], "")) }
    if let Some(b) = body { q += &format!("Content-Length: {}\r\n", b.len()) }
    q += "\r\n";
    let mut out = q.into_bytes();
    out.extend_from_slice(body.unwrap_or(&[]));
    let home = format!("{}:{}:{}", u.https, u.host, u.port);
    if let Some(w) = free(&home) { // a kept connection may have been closed by the server meanwhile: then a new one
        let _ = (w.sock().set_read_timeout(Some(t)), w.sock().set_write_timeout(Some(t)));
        let mut begun = false;
        match talk(w, method, url, &out, home.clone(), &mut begun) { Err(e) if !begun && !matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) => {} r => return r }
    }
    talk(connect(&u.host, u.port, u.https, t)?, method, url, &out, home, &mut false)
}
fn talk(mut wire: Wire, method: &str, url: &str, out: &[u8], home: String, begun: &mut bool) -> io::Result<Resp> {
    wire.send(out)?;
    let mut r = Resp { status: 0, url: url.into(), headers: vec![], wire: Some(wire), home: String::new(), buf: vec![], pos: 0, body: Body::Close };
    if !r.fill()? { return Err(io::ErrorKind::UnexpectedEof.into()) }
    *begun = true;
    while r.status < 200 { // 1xx: the real answer follows
        let l = r.line()?;
        r.status = l.split(' ').nth(1).and_then(|s| s.parse().ok()).ok_or_else(|| bad("not an HTTP answer"))?;
        if r.status >= 200 && l.starts_with("HTTP/1.1") { r.home = home.clone() }
        r.headers.clear();
        loop {
            let l = r.line()?;
            if l.is_empty() { break }
            if let Some((k, v)) = l.split_once(':') { r.headers.push((k.trim().into(), v.trim().into())) }
            if r.headers.len() > 300 { return Err(bad("not an HTTP answer")) }
        }
    }
    r.body = if method == "HEAD" || matches!(r.status, 204 | 304) { Body::End } else if r.header("Transfer-Encoding").eq_ignore_ascii_case("chunked") { Body::Chunk(0, true) }
        else if let Ok(n) = r.header("Content-Length").parse() { Body::Len(n) } else { Body::Close };
    Ok(r)
}
/// GET with redirects, whatever the final status. t: the longest wait for the next piece of the answer.
pub fn get(url: &str, t: Duration) -> io::Result<Resp> { get_with(url, &[], t) }
pub fn get_with(url: &str, headers: &[(&str, &str)], t: Duration) -> io::Result<Resp> {
    let mut url = url.to_string();
    for _ in 0..10 {
        let r = ask("GET", &url, headers, None, t)?;
        let to = r.header("Location").to_string();
        if !matches!(r.status, 301 | 302 | 303 | 307 | 308) || to.is_empty() { return Ok(r) }
        let next = Url::parse(&url).ok_or_else(|| bad("bad address"))?.join(&to);
        if url.starts_with("https:") && !next.starts_with("https:") { return Err(bad("redirected to an unencrypted address")) }
        url = next;
    }
    Err(bad("too many redirects"))
}
pub fn host_of(url: &str) -> String { Url::parse(url).map_or(String::new(), |u| u.host) }
