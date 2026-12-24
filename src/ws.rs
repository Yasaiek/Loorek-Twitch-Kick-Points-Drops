//! A small WebSocket client (text frames only): the sign-in window's local port and Kick's viewer connection.
use crate::{json::base64, net::{self, Url, Wire}, util::*};
use std::{io::{Error, ErrorKind, Result}, net::TcpStream, sync::{Arc, Mutex}, time::Duration};

/// Reading and writing go on one wire: the reader waits on the socket itself and takes the wire only once something is there.
pub struct Ws { w: Mutex<Wire>, sock: TcpStream, seen: Mutex<(Vec<u8>, Vec<u8>)> }
impl Ws {
    pub fn connect(url: &str, headers: &[(&str, &str)]) -> Result<Arc<Ws>> {
        let u = Url::parse(url).ok_or(ErrorKind::InvalidInput)?;
        let mut w = net::connect(&u.host, u.port, u.https, Duration::from_secs(15))?;
        let host = if matches!(u.port, 80 | 443) { u.host.clone() } else { format!("{}:{}", u.host, u.port) };
        let key = base64(&(0..16).map(|i| rand_hex(32).as_bytes()[i]).collect::<Vec<_>>());
        let mut q = format!("GET {} HTTP/1.1\r\nHost: {host}\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: {key}\r\nUser-Agent: {}/{}\r\n", u.path, crate::APP, crate::VERSION);
        for (k, v) in headers { q += &format!("{k}: {v}\r\n") }
        q += "\r\n";
        w.send(q.as_bytes())?;
        let mut b = vec![];
        let mut part = [0u8; 4096];
        let end = loop {
            if let Some(i) = b.windows(4).position(|x| x == b"\r\n\r\n") { break i + 4 }
            let n = w.read(&mut part)?;
            if n == 0 || b.len() > 65536 { return Err(ErrorKind::UnexpectedEof.into()) }
            b.extend_from_slice(&part[..n]);
        };
        let head = String::from_utf8_lossy(&b[..end]).into_owned();
        let code = head.split(' ').nth(1).unwrap_or("");
        if code != "101" { return Err(Error::other(format!("websocket: HTTP {code}"))) }
        w.sock().set_read_timeout(Some(Duration::from_secs(180)))?;
        let sock = w.sock().try_clone()?;
        Ok(Arc::new(Ws { w: Mutex::new(w), sock, seen: Mutex::new((b.split_off(end), vec![])) }))
    }
    fn frame(&self, op: u8, p: &[u8]) -> Result<()> {
        let mut b = vec![0x80 | op];
        match p.len() { n @ 0..=125 => b.push(0x80 | n as u8), n @ 126..=65535 => { b.push(0xfe); b.extend((n as u16).to_be_bytes()) } n => { b.push(0xff); b.extend((n as u64).to_be_bytes()) } }
        let mask: Vec<u8> = rand_hex(8).as_bytes().chunks(2).map(|c| (c[0] << 4) ^ c[1]).collect();
        b.extend(&mask);
        b.extend(p.iter().enumerate().map(|(i, x)| x ^ mask[i % 4]));
        lock(&self.w).send(&b)
    }
    pub fn write(&self, s: &str) -> Result<()> { self.frame(1, s.as_bytes()) }
    /// The next text message; the server's pings are answered on the way. Three minutes of silence end it.
    pub fn read(&self) -> Result<String> {
        loop {
            {
                let s = &mut *lock(&self.seen);
                while let Some((fin, op, len, at)) = header(&s.0)? {
                    if s.0.len() < at + len { break }
                    let p: Vec<u8> = s.0.drain(..at + len).skip(at).collect();
                    match op { 8 => return Err(ErrorKind::UnexpectedEof.into()), 9 => self.frame(10, &p)?, 10 => {} _ => { s.1.extend(p); if fin { return Ok(String::from_utf8_lossy(&std::mem::take(&mut s.1)).into()) } } }
                    if s.1.len() > 8 << 20 { return Err(Error::other("websocket: message too large")) }
                }
            }
            // what TLS has already unpacked does not show on the socket, so the wire is asked first
            if !self.take()? { if self.sock.peek(&mut [0])? == 0 { return Err(ErrorKind::UnexpectedEof.into()) } }
        }
    }
    /// Takes what has arrived, without waiting; false: nothing new.
    fn take(&self) -> Result<bool> {
        let mut b = [0u8; 16384];
        let got = { let w = &mut *lock(&self.w); w.sock().set_nonblocking(true)?; let g = w.read(&mut b); w.sock().set_nonblocking(false)?; g };
        match got {
            Ok(0) => Err(ErrorKind::UnexpectedEof.into()),
            Ok(n) => { lock(&self.seen).0.extend_from_slice(&b[..n]); Ok(true) }
            Err(e) if e.kind() == ErrorKind::WouldBlock => Ok(false),
            Err(e) => Err(e),
        }
    }
    pub fn close(&self) { let _ = self.frame(8, &[]); let _ = self.sock.shutdown(std::net::Shutdown::Both); }
}
/// (last piece, kind, length, where the content starts) of the frame at the front, once its head is here.
fn header(b: &[u8]) -> Result<Option<(bool, u8, usize, usize)>> {
    if b.len() < 2 { return Ok(None) }
    let (len, at) = match b[1] & 0x7f {
        126 => { if b.len() < 4 { return Ok(None) } (u16::from_be_bytes([b[2], b[3]]) as u64, 4) }
        127 => { if b.len() < 10 { return Ok(None) } (b[2..10].iter().fold(0u64, |n, x| n << 8 | *x as u64), 10) }
        n => (n as u64, 2),
    };
    if len > 4 << 20 || b[1] & 0x80 != 0 { return Err(Error::other("websocket: bad frame")) } // a server never masks
    Ok(Some((b[0] & 0x80 != 0, b[0] & 0x0f, len as usize, at)))
}
