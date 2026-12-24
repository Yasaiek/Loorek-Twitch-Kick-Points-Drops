//! Kick: which of the chosen channels are live, and the viewer connection that brings channel points on them. Loorek asks
//! Kick openly, under its own name; when Kick refuses, it waits and says so.
use crate::{engine::*, i18n::{say, tr}, json::*, net, twitch::endpoints, util::*, ws::Ws};
use std::{collections::HashMap, sync::{atomic::{AtomicBool, Ordering::SeqCst}, Arc}, time::Duration};

/// The key Kick's own website sends with its requests (the same for everybody).
const CLIENT_TOKEN: &str = "e1393935a959b4020a4491574f6490129f678acdaa92760471263db43487f823";

pub enum Bad { /// the session is not accepted
    Auth, /// refused (403)
    Blocked, Other(String) }
#[derive(Clone, Default)]
pub struct KChan {
    pub login: String,
    pub name: String,
    pub img: String,
    id: i64,
    user_id: i64,
    stream: i64,
    pub online: bool,
    pub missing: bool,
    pub watching: bool,
    pub points: i64,
    pub known: bool,
    pub earned: i64,
    pub watched_sec: i64,
    pub category: String,
    conn: Option<Arc<Ws>>,
    dead: Arc<AtomicBool>,
    retry_at: i64,
    backoff: i64,
    last_shake: i64,
    last_event: i64,
    last_points: i64,
}
impl KChan {
    fn drop_conn(&mut self) { if let Some(c) = self.conn.take() { spawn(move || c.close()) } self.watching = false }
    fn later(&mut self, now: i64) { self.retry_at = now + iv(self.backoff); if self.backoff < 10 * MIN { self.backoff *= 2 } }
}
#[derive(Default)]
pub struct Kick {
    pub state: &'static str, // out | off | ok | bad | blocked
    pub user: String,
    pub checked: String, // the key that was last verified
    pub chans: HashMap<String, KChan>,
    pub next_info: i64,
    pub next_all: i64,
    pub wait: i64, // after a refusal: nothing before
    pub block_log: i64,
    pub auto: bool, // a sign-in window is trying keys: failures are expected and stay quiet
}
impl Kick {
    pub fn chan(&mut self, login: &str) -> &mut KChan { self.chans.entry(login.into()).or_insert_with(|| KChan { login: login.into(), name: login.into(), backoff: 30 * SEC, ..Default::default() }) }
    pub fn close_all(&mut self) { for c in self.chans.values_mut() { c.drop_conn() } }
    /// The channels points are being collected on right now.
    pub fn watched(&self) -> Vec<String> { let mut v: Vec<_> = self.chans.values().filter(|c| c.watching).map(|c| c.name.clone()).collect(); v.sort(); v }
}
pub fn get(url: &str, extra: &[(&str, &str)], token: &str) -> Result<(u16, J), Bad> {
    let bearer = format!("Bearer {token}");
    let mut h = vec![("Accept", "application/json"), ("X-Client-Token", CLIENT_TOKEN)];
    if !token.is_empty() { h.push(("Authorization", &bearer)) }
    h.extend(extra);
    let other = |x: std::io::Error| Bad::Other(x.to_string());
    let mut r = net::ask("GET", url, &h, None, Duration::from_secs(20)).map_err(other)?;
    match r.status { 401 => Err(Bad::Auth), 403 => Err(Bad::Blocked), s => { let b = r.bytes(8 << 20).map_err(other)?; Ok((s, serde_json::from_slice(&b).unwrap_or_default())) } }
}
pub fn clean_token(raw: &str) -> Option<String> {
    let mut s = raw.trim().trim_matches(['"', '\'']);
    for p in ["authorization:", "Authorization:", "session_token=", "Bearer ", "bearer "] { s = s.strip_prefix(p).unwrap_or(s).trim() }
    let s = s.replace("%7C", "|").replace("%7c", "|");
    ((20..=400).contains(&s.len()) && !s.contains(char::is_whitespace)).then_some(s)
}

pub fn run(e: &Arc<Engine>) {
    while !e.quit.wait(Duration::from_millis(iv(SEC).max(1) as u64)) {
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| step(e, now_ms())));
        if let Err(x) = r { e.log.err(say("L.kickInternal", &[&why(&*x)])) }
    }
    e.lock().kick.close_all()
}
/// Says what went wrong; true: the whole round should stop.
fn trouble(e: &Engine, x: Bad, now: i64, what: &str) -> bool {
    let st = &mut *e.lock();
    let k = &mut st.kick;
    match x {
        Bad::Auth => {
            (k.state, k.user, k.checked) = ("bad", String::new(), String::new());
            k.close_all();
            if !k.auto { e.log.warn(tr("L.kickBadKey")) }
            st.auth.kick_token.clear();
            e.save_auth(st);
            true
        }
        Bad::Blocked => {
            (k.state, k.wait, k.next_info) = ("blocked", now + iv(3 * MIN), 0);
            if now - k.block_log > iv(30 * MIN) { k.block_log = now; e.log.warn(say("L.kickBlocked", &[&what])) }
            true
        }
        Bad::Other(x) => { e.log.debug(format!("kick {what}: {x}")); false }
    }
}
fn step(e: &Arc<Engine>, now: i64) {
    let base = &endpoints().kick;
    let (token, logins, max, checked) = {
        let st = &mut *e.lock();
        let k = &mut st.kick;
        let off = if st.auth.kick_token.is_empty() { if k.state == "bad" { "bad" } else { "out" } } else if !st.set.kick_on { "off" } else { "" };
        if !off.is_empty() { k.state = off; k.close_all(); return }
        if now < k.wait { return }
        let logins: Vec<String> = st.set.kick_channels.iter().filter(|c| c.on).map(|c| c.login.clone()).collect();
        (st.auth.kick_token.clone(), logins, st.set.kick_max.max(1) as usize, k.checked == st.auth.kick_token)
    };
    if !checked { // who is this session
        let (s, v) = match get(&format!("{base}/api/v1/user"), &[], &token) { Ok(x) => x, Err(x) => { if !trouble(e, x, now, "account") { e.lock().kick.wait = now + iv(5 * SEC) } return } };
        let name = first([&text(&v["username"]), &text(&v["data"]["username"])]);
        let st = &mut *e.lock();
        if st.auth.kick_token != token { return }
        let k = &mut st.kick;
        (k.checked, k.user, k.state) = (token.clone(), name.clone(), "ok");
        (k.next_info, k.next_all) = (0, now + iv(30 * SEC));
        if s == 200 && !name.is_empty() { e.log.ok(say("L.kickSignedIn", &[&name])) } else { e.log.info(say("L.kickKeyOk", &[&s])) }
    }
    // who is live
    let due = {
        let k = &mut e.lock().kick;
        let due = now >= k.next_info;
        if due { k.next_info = now + iv(2 * MIN) }
        for l in &logins { k.chan(l); }
        k.chans.retain(|l, c| { let keep = logins.contains(l); if !keep { c.drop_conn() } keep });
        due
    };
    if due {
        for (i, l) in logins.iter().enumerate() {
            if i > 0 { nap(700) } // be gentle: one channel at a time
            if info(e, l, &token, now) { return }
        }
    }
    // watch the first live ones, up to the limit
    let (mut open, mut live) = (vec![], vec![]);
    {
        let k = &mut e.lock().kick;
        let mut n = 0;
        for l in &logins {
            let c = k.chan(l);
            if !(c.online && !c.missing && n < max) { if c.conn.is_some() || c.watching { c.drop_conn() } continue }
            n += 1;
            if c.conn.is_some() && c.dead.load(SeqCst) { c.drop_conn(); c.later(now); e.log.debug(format!("kick {l}: connection lost")) }
            if c.conn.is_some() { live.push((l, now - c.last_points >= iv(5 * MIN))) } else { c.watching = false; if now >= c.retry_at { open.push(l) } }
        }
    }
    for l in open { if connect(e, l, &token, now) { return } nap(500) }
    for (l, ask) in live { keep(e, l, now); if ask && points(e, l, &token, now) { return } }
    // balances of the channels that are not being watched, now and then
    let rest: Vec<String> = {
        let k = &mut e.lock().kick;
        if now < k.next_all { return }
        k.next_all = now + iv(20 * MIN);
        logins.into_iter().filter(|l| { let c = k.chan(l); c.conn.is_none() && !c.missing && c.id != 0 }).collect()
    };
    for l in rest { nap(700); if points(e, &l, &token, now) { return } }
}
/// Reads a channel: its ids and whether it is live. True: the whole round should stop (as everywhere below).
fn info(e: &Engine, login: &str, token: &str, now: i64) -> bool {
    let (s, mut v) = match get(&format!("{}/api/v2/channels/{}", endpoints().kick, escape(login)), &[], token) { Ok(x) => x, Err(x) => return trouble(e, x, now, "channel info") };
    let st = &mut *e.lock();
    if st.kick.state == "blocked" { st.kick.state = "ok" }
    let Some(c) = st.kick.chans.get_mut(login) else { return false };
    if s == 404 { (c.missing, c.online) = (true, false); return false }
    if s != 200 { e.log.debug(format!("kick info {login}: HTTP {s}")); return false }
    if v["id"].is_null() && v["data"].is_object() { v = v["data"].take() }
    let id = num(&v["id"]);
    if id == 0 { return false }
    (c.missing, c.id, c.user_id) = (false, id, num(&v["user_id"]));
    let u = &v["user"];
    if c.user_id == 0 { c.user_id = num(&u["id"]) }
    for (to, x) in [(&mut c.name, text(&u["username"])), (&mut c.img, first([&text(&u["profile_pic"]), &text(&u["profilePic"])]))] { if !x.is_empty() { *to = x } }
    let ls = if v["livestream"]["id"].is_null() && v["livestream"]["data"].is_object() { &v["livestream"]["data"] } else { &v["livestream"] };
    let (was, sid) = (c.online, num(&ls["id"]));
    c.online = sid != 0 && (ls["is_live"].is_null() || yes(&ls["is_live"]));
    if c.online {
        if c.stream != sid { if let Some(x) = c.conn.take() { spawn(move || x.close()) } } // a new broadcast: report under the new id
        (c.stream, c.category) = (sid, text(&ls["categories"][0]["name"]));
    } else { c.stream = 0 }
    if was != c.online { e.log.info(say(if c.online { "L.kickLive" } else { "L.kickEnded" }, &[&c.name])) }
    let (name, img) = (c.name.clone(), c.img.clone());
    if remember_face(&mut st.set.kick_channels, login, &name, &img) { e.save_settings(st) }
    false
}
/// Opens the viewer connection for a channel – the same one the Kick player keeps open.
fn connect(e: &Arc<Engine>, login: &str, token: &str, now: i64) -> bool {
    let (id, uid) = { let k = &mut e.lock().kick; let c = k.chan(login); (c.id, if c.user_id == 0 { c.id } else { c.user_id }) };
    let base = &endpoints().kick_ws;
    let fail = |x: String| { e.lock().kick.chan(login).later(now); e.log.debug(format!("kick connect {login}: {x}")); false };
    let (s, v) = match get(&format!("{base}/viewer/v1/token"), &[("X-Chatroom", &id.to_string()), ("X-User-Id", &uid.to_string())], token) { Ok(x) => x, Err(x) => { if trouble(e, x, now, "viewer connection") { e.lock().kick.chan(login).later(now); return true } return fail("no answer".into()) } };
    let key = first([&text(&v["data"]["token"]), &text(&v["data"]["websocket_token"]), &text(&v["token"]), &text(&v["websocket_token"])]);
    if s != 200 || key.is_empty() { return fail(format!("viewer token: HTTP {s}")) }
    let ws = match Ws::connect(&format!("{}/viewer/v1/connect?token={}", base.replacen("http", "ws", 1), escape(&key)), &[]) { Ok(w) => w, Err(x) => return fail(x.to_string()) };
    let dead = Arc::new(AtomicBool::new(false));
    let (w, d) = (ws.clone(), dead.clone());
    spawn(move || { // answers the server's pings; notices when the connection drops
        while let Ok(m) = w.read() { if m.trim() == "ping" || serde_json::from_str::<J>(&m).is_ok_and(|v| v["type"] == "ping") { let _ = w.write(r#"{"type":"pong"}"#); } }
        d.store(true, SeqCst)
    });
    {
        let k = &mut e.lock().kick;
        let Some(c) = k.chans.get_mut(login) else { spawn(move || ws.close()); return false };
        (c.conn, c.dead, c.watching, c.backoff, c.last_shake, c.last_event) = (Some(ws), dead, true, 30 * SEC, 0, now);
        e.log.ok(say("L.kickWatch", &[&c.name]));
    }
    keep(e, login, now);
    false
}
/// Sends what the player sends while a stream is open: a handshake every ~30 s and a "watching" event every ~11 s.
fn keep(e: &Engine, login: &str, now: i64) {
    let mut out = vec![];
    let (ws, dead) = {
        let k = &mut e.lock().kick;
        let Some(c) = k.chans.get_mut(login) else { return };
        if now - c.last_shake >= iv(30 * SEC) {
            c.last_shake = now;
            out.push(json!({"type": "channel_handshake", "data": {"message": {"channelId": c.id}}}));
            out.push(json!({"type": "ping"}));
        }
        let d = now - c.last_event;
        if d >= iv(11 * SEC) {
            if d < iv(40 * SEC) { c.watched_sec += d * speed() / SEC }
            c.last_event = now;
            out.push(json!({"type": "user_event", "data": {"message": {"name": "tracking.user.watch.livestream", "channel_id": c.id, "livestream_id": c.stream}}}));
        }
        let Some(ws) = c.conn.clone() else { return };
        (ws, c.dead.clone())
    };
    if out.iter().any(|m| ws.write(&m.to_string()).is_err()) { dead.store(true, SeqCst) }
}
/// Reads the balance on a channel.
fn points(e: &Engine, login: &str, token: &str, now: i64) -> bool {
    e.lock().kick.chan(login).last_points = now;
    let (s, v) = match get(&format!("{}/api/v2/channels/{}/points", endpoints().kick, escape(login)), &[], token) { Ok(x) => x, Err(x) => return trouble(e, x, now, "points") };
    if s != 200 { e.log.debug(format!("kick points {login}: HTTP {s}")); return false }
    let p = if v["data"]["points"].is_null() { &v["points"] } else { &v["data"]["points"] };
    if p.is_null() { return false }
    let k = &mut e.lock().kick;
    let (c, p) = (k.chan(login), num(p));
    if c.known && p > c.points { c.earned += p - c.points }
    (c.points, c.known) = (p, true);
    false
}

// ---- the panel
impl State {
    pub fn kick_view(&mut self) -> J {
        let (mut chans, mut earned, mut watching) = (vec![], 0, 0);
        for c in &self.set.kick_channels {
            let k = self.kick.chan(&c.login);
            earned += k.earned;
            watching += k.watching as i64;
            chans.push(json!({"login": k.login, "name": if k.name == k.login && !c.name.is_empty() { &c.name } else { &k.name }, "img": if k.img.is_empty() { &c.img } else { &k.img }, "on": c.on, "online": k.online, "watching": k.watching, "game": k.category, "balance": k.points, "balKnown": k.known, "earned": k.earned, "missing": k.missing, "watchedMin": k.watched_sec / 60}));
        }
        let k = &self.kick;
        json!({"state": if self.auth.kick_token.is_empty() && k.state != "bad" { "out" } else { k.state }, "user": k.user, "on": self.set.kick_on, "max": self.set.kick_max.max(1), "channels": chans, "earned": earned, "watching": watching})
    }
}
impl Engine {
    pub fn kick_set_token(&self, raw: &str) -> &'static str {
        let Some(t) = clean_token(raw) else { return "bad" };
        let st = &mut *self.lock();
        st.auth.kick_token = t;
        self.save_auth(st);
        (st.kick.state, st.kick.checked, st.kick.next_info, st.kick.wait) = ("ok", String::new(), 0, 0);
        "ok"
    }
    pub fn kick_logout(self: &Arc<Self>) {
        {
            let st = &mut *self.lock();
            st.auth.kick_token.clear();
            self.save_auth(st);
            st.kick.close_all();
            (st.kick.state, st.kick.user, st.kick.checked) = ("out", String::new(), String::new());
        }
        self.forget_browser_sessions();
        self.log.info(tr("L.kickOut"))
    }
    pub fn kick_add(&self, raw: &str, name: &str, img: &str) -> &'static str {
        let Some(l) = site_name(raw, "kick.com/", true, 40) else { return "bad" };
        let st = &mut *self.lock();
        if st.set.kick_channels.iter().any(|c| c.login == l) { return "dup" }
        st.set.kick_channels.push(face(l, name, img));
        self.save_settings(st);
        st.kick.next_info = 0;
        "ok"
    }
    /// Removes a channel (on: None), or switches it on or off.
    pub fn kick_change(&self, login: &str, on: Option<bool>) {
        let st = &mut *self.lock();
        match on { None => st.set.kick_channels.retain(|c| c.login != login), Some(on) => for c in &mut st.set.kick_channels { if c.login == login { c.on = on } } }
        if on.is_some() { st.kick.next_info = 0 }
        self.save_settings(st)
    }
    pub fn kick_reorder(&self, order: &[String]) { let st = &mut *self.lock(); reorder(&mut st.set.kick_channels, order); self.save_settings(st) }
}
#[cfg(test)]
mod tests {
    #[test]
    fn keys() {
        let k = "123%7Cabcdefghijklmnopqrstuv";
        for (a, b) in [(k, true), ("\"Bearer 123|abcdefghijklmnopqrstuv\"", true), ("Authorization: Bearer 123|abcdefghijklmnopqrstuv", true), ("short", false), ("two words that are long enough", false)] { assert_eq!(super::clean_token(a), b.then(|| "123|abcdefghijklmnopqrstuv".to_string()), "{a}") }
    }
}
