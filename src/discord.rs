//! Discord Rich Presence. Loorek tells the Discord client on this computer what it is doing (the drop being farmed, the queue,
//! the tracked games, the channels points are collected on), and Discord shows it on the profile. Nothing is shown while Loorek
//! only waits, and nothing at all unless the user switches it on. It talks to the client over its local pipe.
use crate::{campaign::Drop, drops::Farm, engine::{Engine, State}, i18n::{say, tr}, util::*, APP, SITE, VERSION};
use std::{fs::File, io::{Error, ErrorKind, Read, Write}, os::windows::io::AsRawHandle, sync::Arc, time::{Duration, Instant}};
use windows::Win32::{Foundation::HANDLE, System::Pipes::PeekNamedPipe};

/// Loorek's application in the Discord Developer Portal (names the activity, holds its pictures).
const APP_ID: &str = "1572656033141096670";
const REPO: &str = "https://github.com/Yasaiek/Loorek-Twitch-Kick-Points-Drops";

/// Fits a text into what Discord accepts for one field: 2 to 128 characters.
fn fit(s: &str) -> String {
    let s = s.trim();
    match s.chars().count() { 0 | 1 => String::new(), 2..=128 => s.into(), _ => format!("{}…", s.chars().take(127).collect::<String>().trim()) }
}
fn or(a: String, b: impl FnOnce() -> String) -> String { if a.is_empty() { b() } else { a } }
/// Joins names into a list that fits in about max characters: "A, B, C +2".
fn names(l: &[String], max: usize) -> String {
    let (mut out, mut n) = (String::new(), 0);
    for x in l {
        let add = if n > 0 { format!(", {x}") } else { x.clone() };
        if n > 0 && out.chars().count() + add.chars().count() > max { break }
        out += &add;
        n += 1;
    }
    if l.len() > n { out += &format!(" +{}", l.len() - n) }
    out
}
/// The reward the current farm is working on: the one Twitch reports, otherwise (reward campaigns are not reported) the open
/// one that is furthest along.
fn farmed<'a>(st: &'a State, f: &Farm, now: i64) -> Option<&'a Drop> {
    let mut camps = st.drops.of(&f.game, now);
    camps.sort_by(|a, b| a.id.cmp(&b.id));
    if !f.drop_id.is_empty() { if let Some(d) = camps.iter().find_map(|c| c.drop(&f.drop_id)) { return Some(d) } }
    camps.iter().flat_map(|c| c.earnable(now)).fold(None, |b: Option<&Drop>, d| if b.is_none_or(|b| d.cur > b.cur) { Some(d) } else { b })
}
/// Twitch's box art address as a picture Discord can load.
fn art(u: &str) -> Option<String> { Some(u.replace("{width}", "288").replace("{height}", "384")).filter(|u| u.starts_with("https://") && u.len() <= 256) }

/// What Discord should show right now; None when there is nothing to show.
fn presence(e: &Engine) -> Option<J> {
    let now = now_ms();
    let st = e.lock();
    let c = &st.set.discord;
    if !c.on { return None }
    let kick = st.kick.watched();
    let twitch: Vec<String> = st.watched().filter(|c| st.set.points_on && c.watching).map(|c| c.name.clone()).collect();
    let mut points = vec![];
    if c.points { for (site, l) in [("Twitch", &twitch), ("Kick", &kick)] { if !l.is_empty() { points.push(format!("{site}: {}", names(l, 44))) } } }
    let points = points.join(" · ");
    let mut lists = vec![]; // the queue and the tracked games
    for (on, key, l) in [(c.queue, "rpc.queue", &st.set.queue), (c.tracked, "rpc.tracked", &st.set.tracked)] { if on && !l.is_empty() { lists.push(say(key, &[&names(&l.iter().map(|g| g.name.clone()).collect::<Vec<_>>(), 50)])) } }
    let (mut large, mut more) = ("logo".to_string(), String::new()); // more goes under the small picture
    let (details, state, since, small) = match st.drops.cur.as_ref().filter(|_| c.drop) {
        Some(f) => {
            if let Some(a) = art(&f.game.art) { large = a }
            if !points.is_empty() { more = format!("{} – {points}", tr("set.rpcPoints")) }
            let state = match farmed(&st, f, now).filter(|d| d.req > 0) { Some(d) => say("rpc.prog", &[&or(d.name.clone(), || f.game.name.clone()), &d.cur.min(d.req), &d.req]), None => say("rpc.on", &[&st.chans.get(&f.ch).map_or("", |c| &c.name)]) };
            (say("rpc.drop", &[&f.game.name]), state, f.started, "drops")
        }
        None if !points.is_empty() => (tr("rpc.pointsHead"), points, e.started, "points"),
        None => return None, // nothing being farmed or collected: Discord shows nothing
    };
    let own = || format!("{APP} {VERSION}");
    let mut act = json!({"type": 3, "details": fit(&details), "state": fit(&state), "timestamps": {"start": since / 1000}, "instance": false,
        "assets": {"large_image": large, "large_text": fit(&or(lists.join(" • "), own)), "small_image": small, "small_text": fit(&or(more, own))}});
    for k in ["details", "state"] { if act[k] == "" { act.as_object_mut()?.shift_remove(k); } }
    if c.button { act["buttons"] = json!([{"label": fit(&tr("rpc.btn")), "url": SITE}, {"label": "GitHub", "url": REPO}]) }
    Some(act)
}

// ---- the connection
enum Fail { /// Discord does not know this application
    Id, /// the activity itself was refused
    Refused(String), Lost(String) }
impl From<Error> for Fail { fn from(e: Error) -> Fail { Fail::Lost(e.to_string()) } }
struct Pipe { f: File, nonce: u32 }
impl Pipe {
    fn write(&mut self, op: u32, v: &J) -> std::io::Result<()> {
        let raw = v.to_string();
        let mut b = op.to_le_bytes().to_vec();
        b.extend((raw.len() as u32).to_le_bytes());
        b.extend(raw.as_bytes());
        self.f.write_all(&b)
    }
    /// Waits for n bytes at most until end: a plain read of a pipe would wait for ever.
    fn take(&mut self, n: usize, end: Instant) -> std::io::Result<Vec<u8>> {
        let mut out = vec![0; n];
        let mut have = 0;
        while have < n {
            let mut ready = 0;
            unsafe { PeekNamedPipe(HANDLE(self.f.as_raw_handle()), None, 0, None, Some(&mut ready), None) }.map_err(|_| Error::from(ErrorKind::BrokenPipe))?;
            if ready > 0 { let till = n.min(have + ready as usize); have += self.f.read(&mut out[have..till])?; } else if Instant::now() > end { return Err(ErrorKind::TimedOut.into()) } else { nap_ms(10) }
        }
        Ok(out)
    }
    fn read(&mut self, end: Instant) -> std::io::Result<(u32, J)> {
        let h = self.take(8, end)?;
        let n = |i: usize| u32::from_le_bytes([h[i], h[i + 1], h[i + 2], h[i + 3]]);
        if n(4) > 1 << 20 { return Err(Error::other("discord: frame too long")) }
        Ok((n(0), serde_json::from_slice(&self.take(n(4) as usize, end)?).unwrap_or_default()))
    }
    /// Finds the running Discord client (it listens on one of ten pipes) and introduces the application.
    fn connect(id: &str) -> Result<Pipe, Fail> {
        let mut why = Fail::Lost("discord is not running".into());
        let name = Some(env("DROPOMAT_PIPE")).filter(|n| cfg!(debug_assertions) && !n.is_empty()).unwrap_or("discord-ipc-".into()); // another name: tests only
        for i in 0..10 {
            let Ok(f) = File::options().read(true).write(true).open(format!(r"\\.\pipe\{name}{i}")) else { continue };
            let mut p = Pipe { f, nonce: 0 };
            match p.write(0, &json!({"v": 1, "client_id": id})).and_then(|_| p.read(Instant::now() + Duration::from_secs(5))) {
                Ok((1, m)) if m["evt"] == "READY" => return Ok(p),
                Ok((_, m)) if num(&m["code"]) == 4000 => return Err(Fail::Id),
                Ok((_, m)) => why = Fail::Lost(format!("discord: handshake refused ({} {})", num(&m["code"]), text(&m["message"]))),
                Err(e) => why = e.into(),
            }
        }
        Err(why)
    }
    /// Shows the activity (None clears it).
    fn set(&mut self, act: Option<&J>) -> Result<(), Fail> {
        self.nonce += 1;
        let nonce = self.nonce.to_string();
        let mut args = json!({"pid": std::process::id()});
        if let Some(a) = act { args["activity"] = a.clone() }
        self.write(1, &json!({"cmd": "SET_ACTIVITY", "args": args, "nonce": nonce}))?;
        let end = Instant::now() + Duration::from_secs(5);
        loop {
            match self.read(end)? {
                (3, m) => self.write(4, &m)?, // ping
                (2, m) => return Err(Fail::Lost(format!("discord closed the connection ({} {})", num(&m["code"]), text(&m["message"])))),
                (1, m) if m["nonce"] == nonce.as_str() => return if m["evt"] == "ERROR" { Err(Fail::Refused(text(&m["data"]["message"]))) } else { Ok(()) },
                _ => {}
            }
        }
    }
}

#[derive(Default)]
struct Link { pipe: Option<Pipe>, id: String, /// the activity Discord has
    last: Option<J>, sent: Option<Instant>, retry: Option<Instant>, state: &'static str, /// the last error, shown in the settings
    err: String }
/// Keeps Discord in step with what Loorek is doing.
pub fn watch(e: &Arc<Engine>) {
    let mut d = Link::default();
    loop {
        d.state = d.step(e);
        {
            let st = &mut *e.lock();
            (st.rpc_state, st.rpc_err) = (d.state, d.err.clone());
        }
        if e.quit.wait(Duration::from_secs(3)) { break }
    }
    d.close();
}
impl Link {
    fn close(&mut self) { if let Some(mut p) = self.pipe.take() { let _ = p.set(None); } self.last = None; }
    /// The state shown in the settings: off | idle | nodiscord | badid | refused | ok.
    fn step(&mut self, e: &Engine) -> &'static str {
        let Some(act) = presence(e) else {
            self.close();
            self.retry = None;
            return if e.lock().set.discord.on { "idle" } else { "off" };
        };
        let now = Instant::now();
        let id = or(e.lock().set.discord.app_id.trim().to_string(), || APP_ID.into());
        if id != self.id { self.close(); (self.id, self.retry) = (id, None) }
        if self.pipe.is_none() {
            if self.retry.is_some_and(|t| now < t) { return self.state }
            match Pipe::connect(&self.id) {
                Ok(p) => { self.pipe = Some(p); (self.last, self.sent) = (None, None); e.log.debug("discord: connected".into()) }
                Err(x) => {
                    self.retry = Some(now + Duration::from_secs(20));
                    let id = matches!(x, Fail::Id);
                    self.err = match x { Fail::Id => "discord does not know this application id".into(), Fail::Refused(s) | Fail::Lost(s) => s };
                    if id { e.log.debug(format!("discord: {}", self.err)) }
                    return if id { "badid" } else { "nodiscord" };
                }
            }
        }
        if self.last.as_ref() == Some(&act) || self.sent.is_some_and(|t| t.elapsed() < Duration::from_secs(4)) { return if self.last.is_none() || self.state == "refused" { self.state } else { "ok" } } // Discord takes five changes in twenty seconds
        self.sent = Some(now);
        match self.pipe.as_mut().map_or(Ok(()), |p| p.set(Some(&act))) {
            Ok(()) => { self.err.clear(); self.last = Some(act); "ok" }
            Err(Fail::Refused(s)) => { // sending the same thing again would be refused again
                self.err = format!("discord refused the activity: {s}");
                e.log.debug(format!("discord: {}", self.err));
                self.last = Some(act);
                "refused"
            }
            Err(Fail::Lost(s)) => { self.err = s; e.log.debug(format!("discord: {}", self.err)); self.pipe = None; self.last = None; self.retry = Some(now + Duration::from_secs(10)); "nodiscord" }
            Err(Fail::Id) => "badid",
        }
    }
}
