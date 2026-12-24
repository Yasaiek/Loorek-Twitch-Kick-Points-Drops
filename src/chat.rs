//! Sitting in the chat of the chosen channels (silently): Twitch's own chat protocol.
use crate::{engine::*, i18n::tr, net::{self, Wire}, twitch::endpoints};
use std::{collections::HashSet, io::ErrorKind, sync::Arc, time::{Duration, Instant}};

/// The session and the channels to sit in; none when chat presence should be off.
fn want(e: &Engine) -> Option<(String, String, Vec<String>)> {
    let st = e.lock();
    if st.auth_state != "ok" || !st.set.chat_on || st.auth.token.is_empty() { return None }
    Some((st.auth.token.clone(), st.auth.login.clone(), st.set.channels.iter().filter(|c| c.on).map(|c| c.login.clone()).collect::<Vec<_>>())).filter(|w| !w.2.is_empty())
}
fn set(e: &Engine, s: &'static str, joined: usize) { let st = &mut *e.lock(); (st.chat_state, st.chat_joined) = (s, joined) }
pub fn run(e: &Arc<Engine>) {
    let (mut wait, mut denied) = (5, String::new());
    while !e.over() {
        let Some((token, login, _)) = want(e).filter(|w| w.0 != denied) else {
            if want(e).is_none() { set(e, "off", 0) }
            e.chat.wait(15 * SEC);
            continue;
        };
        set(e, "connecting", 0);
        match session(e, &token, &login) { Ok(true) => wait = 5, Ok(false) => wait = (wait * 2).min(160), Err(()) => denied = token }
        if e.quit.wait(Duration::from_secs(wait)) { return }
    }
}
/// One connection. Ok(true): it was established (so the next try can be quick); Err: Twitch does not accept the session.
fn session(e: &Engine, token: &str, login: &str) -> Result<bool, ()> {
    let a = &endpoints().irc;
    let (tls, a) = a.strip_prefix("plain:").map_or((true, a.as_str()), |a| (false, a));
    let (host, port) = a.rsplit_once(':').unwrap_or((a, "6697"));
    let mut w = match net::connect(host, port.parse().unwrap_or(6697), tls, Duration::from_secs(15)) { Ok(w) => w, Err(x) => { e.log.debug(format!("chat: {x}")); set(e, "off", 0); return Ok(false) } };
    let _ = w.sock().set_read_timeout(Some(Duration::from_secs(1)));
    let r = talk(e, &mut w, token, login);
    set(e, if r.is_err() { "denied" } else { "off" }, 0);
    r
}
fn talk(e: &Engine, w: &mut Wire, token: &str, login: &str) -> Result<bool, ()> {
    let send = |w: &mut Wire, l: &str| w.send(format!("{l}\r\n").as_bytes()).is_ok();
    send(w, &format!("PASS oauth:{token}"));
    send(w, &format!("NICK {login}"));
    let (mut ready, mut joined, mut buf) = (false, HashSet::<String>::new(), vec![]);
    let (mut heard, mut ping, mut sync) = (Instant::now(), Instant::now(), Instant::now());
    // joins and leaves channels as the list changes; false: signed out, switched off or nothing to join
    let mut follow = |w: &mut Wire| {
        let Some((_, _, want)) = want(e).filter(|x| x.0 == token) else { return false };
        for p in joined.iter().filter(|j| !want.contains(j)).cloned().collect::<Vec<_>>() { send(w, &format!("PART #{p}")); joined.remove(&p); }
        for j in want.iter().filter(|j| !joined.contains(*j)).take(15).cloned().collect::<Vec<_>>() { if !send(w, &format!("JOIN #{j}")) { return false } joined.insert(j); } // Twitch limits joins per 10 s; the rest goes with the next round
        set(e, "on", joined.len());
        true
    };
    loop {
        if e.over() { return Ok(ready) }
        let mut b = [0u8; 16384];
        match w.read(&mut b) {
            Ok(0) => return Ok(ready),
            Ok(n) => { heard = Instant::now(); buf.extend_from_slice(&b[..n]) }
            Err(x) if matches!(x.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) => if heard.elapsed() > Duration::from_secs(360) { return Ok(ready) },
            Err(_) => return Ok(ready),
        }
        while let Some(i) = buf.iter().position(|c| *c == b'\n') {
            let l: Vec<u8> = buf.drain(..=i).collect();
            let l = String::from_utf8_lossy(&l);
            let l = l.trim_end();
            // chat messages themselves are of no interest – only what the server itself says
            if let Some(rest) = l.strip_prefix("PING") { send(w, &format!("PONG{rest}")); }
            else if !l.starts_with(":tmi.twitch.tv") { continue }
            else if l.contains(" 001 ") { ready = true; e.log.info(tr("L.chatOn")); if !follow(w) { return Ok(true) } }
            else if l.contains("NOTICE") && (l.contains("Login authentication failed") || l.contains("Improperly formatted auth")) { e.log.warn(tr("L.chatDenied")); return Err(()) }
            else if l.contains(" RECONNECT") { return Ok(true) }
        }
        if buf.len() > 1 << 20 { buf.clear() }
        if ping.elapsed() > Duration::from_secs(240) { ping = Instant::now(); if !send(w, "PING :tmi.twitch.tv") { return Ok(ready) } }
        if ready && (e.chat.rung() || sync.elapsed() > Duration::from_secs(30)) { sync = Instant::now(); if !follow(w) { return Ok(true) } }
    }
}
