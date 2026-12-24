//! What the program is doing: the account, the channels being watched and their points. Drops are in drops.rs, Kick in kick.rs.
use crate::{chat, discord, drops::Drops, history::History, i18n::{self, say}, json::*, kick::{self, Kick}, login::Login, notify::Notes, quiet, settings::*, twitch::{Client, Fail, Watched}, update::Upd, usage, util::*, win, APP, VERSION};
use std::{collections::HashMap, path::{Path, PathBuf}, process::Command, sync::{atomic::{AtomicI64, Ordering::SeqCst}, Arc, Condvar, Mutex, MutexGuard}, time::Duration};

pub const SEC: i64 = 1000;
pub const MIN: i64 = 60 * SEC;
pub const HOUR: i64 = 60 * MIN;
/// > 1 shortens every waiting time (tests only: DROPOMAT_FAST).
pub static SPEED: AtomicI64 = AtomicI64::new(1);
pub fn speed() -> i64 { SPEED.load(SeqCst) }
pub fn iv(ms: i64) -> i64 { ms / speed() }
pub fn nap(ms: i64) { nap_ms(iv(ms).max(0) as u64) }

/// The live state of one channel: a points channel from the list, or the one drops are farmed on. Times in ms, 0 = never.
#[derive(Clone, Default)]
pub struct Chan {
    pub login: String,
    pub id: String,
    pub name: String,
    pub img: String,
    pub missing: bool,
    pub online: bool,
    pub stream: String,
    pub game: String,
    pub game_id: String,
    pub viewers: i64,
    pub balance: i64,
    pub known: bool, // the balance has been read
    pub earned: i64,
    pub claims: i64,
    pub watching: bool,
    pub watched_sec: i64,
    pub playlist: String,
    pub playlist_at: i64,
    pub spade: String,
    pub spade_tried: i64,
    pub last_touch: i64,
    pub last_ok: i64,
    pub last_spade: i64,
    pub last_ctx: i64,
    pub gain_at: i64,  // when the balance last grew, or when watching started
    pub no_gain: bool, // already said that watching brings no points
    pub fails: i64,
    pub gone: i64,
}
impl Chan { pub fn new(login: &str) -> Chan { Chan { login: login.into(), name: login.into(), ..Default::default() } } }

#[derive(Default)]
pub struct State {
    pub set: Settings,
    pub auth: Auth,
    pub auth_state: &'static str, // out | checking | ok | login
    pub auth_note: &'static str,
    auth_retry: i64,
    pub login_mode: &'static str, // auto (own sign-in window) | manual (everyday browser + pasted address)
    pub kick_login_on: bool,
    pub kick_login_note: &'static str,
    pub upd: Upd,
    /// Every channel by a number of its own: the listed ones, and those drops are farmed on.
    pub chans: HashMap<u32, Chan>,
    pub listed: HashMap<String, u32>,
    pub slots: Vec<u32>, // the channels watched now (at most two)
    last_id: u32,
    pub rpc_state: &'static str, // off | idle | nodiscord | badid | refused | ok
    pub rpc_err: String,
    pub next_online: i64,
    pub next_balances: i64,
    pub rotate_start: i64,
    pub drops: Drops,
    pub kick: Kick,
    pub notes: Notes,
    pub chat_state: &'static str, // off | connecting | on | denied
    pub chat_joined: usize,
    pub closing: bool, // quitting: open windows close themselves
    pub win_gen: i64,
}
impl State {
    /// The number of a listed channel's record (made if needed).
    pub fn listed(&mut self, login: &str) -> u32 {
        if let Some(i) = self.listed.get(login) { return *i }
        let i = self.put(Chan::new(login));
        self.listed.insert(login.into(), i);
        i
    }
    pub fn put(&mut self, c: Chan) -> u32 { self.last_id += 1; self.chans.insert(self.last_id, c); self.last_id }
    pub fn is_listed(&self, i: u32) -> bool { self.chans.get(&i).is_some_and(|c| self.listed.get(&c.login) == Some(&i)) }
    fn enabled(&mut self) -> Vec<u32> {
        let on: Vec<String> = self.set.channels.iter().filter(|c| c.on).map(|c| c.login.clone()).collect();
        on.iter().map(|l| self.listed(l)).collect()
    }
    pub fn watched(&self) -> impl Iterator<Item = &Chan> { self.slots.iter().filter_map(|i| self.chans.get(i)) }
}

/// Wakes a loop before its time.
#[derive(Default)]
pub struct Bell { on: Mutex<bool>, c: Condvar }
impl Bell {
    pub fn ring(&self) { *lock(&self.on) = true; self.c.notify_all() }
    /// Has it been rung? (without waiting)
    pub fn rung(&self) -> bool { std::mem::take(&mut *lock(&self.on)) }
    pub fn wait(&self, ms: i64) {
        let mut on = lock(&self.on);
        if !*on { on = self.c.wait_timeout_while(on, Duration::from_millis(ms.max(1) as u64), |r| !*r).unwrap_or_else(|e| e.into_inner()).0 }
        *on = false
    }
}
pub struct Engine { pub dir: PathBuf, st: Mutex<State>, pub log: Logger, pub c: Client, pub hist: History, pub login: Login, pub wake: Bell, pub chat: Bell, pub quit: Quit, pub key: String, pub port: u16, pub started: i64 }

impl Engine {
    pub fn new(dir: &Path, key: String, port: u16, win_gen: i64) -> Arc<Engine> {
        let set = Settings::load(dir);
        i18n::apply(&set.lang);
        let auth: Auth = read_json(&dir.join("auth.json")).unwrap_or_default();
        let st = State { set, auth, auth_state: "checking", chat_state: "off", win_gen, kick: Kick { state: "out", ..Default::default() }, notes: Notes::load(dir), ..Default::default() };
        Arc::new(Engine { dir: dir.into(), st: Mutex::new(st), log: Logger::new(dir), c: Client::new(read_json(&dir.join("hashes.json")).unwrap_or_default()), hist: History::new(dir), login: Default::default(), wake: Default::default(), chat: Default::default(), quit: Default::default(), key, port, started: now_ms() })
    }
    pub fn lock(&self) -> MutexGuard<'_, State> { lock(&self.st) }
    pub fn save_settings(&self, st: &State) { st.set.save(&self.dir) }
    pub fn save_auth(&self, st: &State) { let _ = write_json(&self.dir.join("auth.json"), &st.auth); }
    pub fn over(&self) -> bool { self.quit.wait(Duration::ZERO) }

    pub fn run(self: &Arc<Self>) {
        self.log.info(say("L.started", &[&APP, &VERSION]));
        if self.lock().set.autostart { let _ = win::set_autostart(true); } // keep the entry pointing at this file
        let go = |f: fn(&Arc<Engine>)| { let e = self.clone(); spawn(move || f(&e)) };
        go(|e| chat::run(e));
        go(|e| kick::run(e));
        go(|e| e.update_loop());
        go(|e| usage::watch(&e.quit));
        go(|_| win::reset_window_look());
        go(|e| e.stats_loop());
        go(|e| discord::watch(e));
        go(|e| quiet::watch(e));
        go(|e| loop {
            e.wake.wait(iv(SEC));
            if e.over() { return }
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| e.step(now_ms())));
            if let Err(x) = r { e.log.err(say("L.internal", &[&why(&*x)])) }
        });
    }
    fn step(self: &Arc<Self>, now: i64) {
        if !self.ensure_auth(now) { return }
        let online = { let st = &mut *self.lock(); let due = now >= st.next_online; if due { st.next_online = now + iv(2 * MIN) } due };
        if online { let c = self.lock().enabled(); self.stream_info(&c); }
        self.drops_step(now);
        self.decide_slots(now);
        let (slots, points) = { let st = self.lock(); (st.slots.clone(), st.set.points_on) };
        let due = |i: &u32, f: fn(&Chan) -> i64, ms: i64| self.lock().chans.get(i).is_some_and(|c| now - f(c) >= iv(ms));
        for i in &slots { if due(i, |c| c.last_touch, 20 * SEC) { self.watch_once(*i, now) } }
        if !points { return }
        for i in &slots {
            let on = { let st = self.lock(); st.is_listed(*i) && st.chans.get(i).is_some_and(|c| st.set.channels.iter().any(|x| x.on && x.login == c.login)) };
            if on && due(i, |c| c.last_ctx, MIN) { self.points_context(*i, now) }
        }
        let balances = { let st = &mut *self.lock(); let due = now >= st.next_balances; if due { st.next_balances = now + iv(10 * MIN) } due };
        if balances { self.refresh_balances(now) }
    }

    // ---- sign-in state
    fn ensure_auth(&self, now: i64) -> bool {
        let token = {
            let st = &mut *self.lock();
            if st.auth_state == "ok" { return true }
            if st.auth_state != "checking" || now < st.auth_retry { return false }
            if st.auth.token.is_empty() { st.auth_state = "out"; return false }
            st.auth.token.clone()
        };
        let got = self.c.validate(&token);
        let (user, login, device) = {
            let st = &mut *self.lock();
            if st.auth.token != token || st.auth_state != "checking" { return false } // signed out, or another session, meanwhile
            let (note, line) = match got {
                Ok(Some((u, l))) => { (st.auth.user_id, st.auth.login) = (u, l); ("", "") }
                Err(Fail::WrongClient) => ("wrongclient", "L.wrongClient"),
                Ok(None) => ("expired", "L.expired"),
                Err(x) => { (st.auth_note, st.auth_retry) = ("net", now + iv(30 * SEC)); self.log.debug(format!("validate: {x}")); return false }
            };
            if !note.is_empty() {
                self.log.warn(i18n::tr(line));
                st.auth.token.clear();
                self.save_auth(st);
                (st.auth_state, st.auth_note) = ("out", note);
                return false;
            }
            (st.auth.user_id.clone(), st.auth.login.clone(), st.auth.device_id.clone())
        };
        self.c.set_auth(&token, &user, &device);
        let device = self.c.ensure_device();
        {
            let st = &mut *self.lock();
            if st.auth.token != token { return false }
            st.auth.device_id = device;
            self.save_auth(st);
            (st.auth_state, st.auth_note) = ("ok", "");
            (st.next_online, st.next_balances) = (0, now + iv(20 * SEC));
            st.drops.force = true;
        }
        self.log.ok(say("L.signedIn", &[&login]));
        self.chat.ring();
        true
    }
    /// Twitch answered 401 in the middle of work.
    pub fn auth_lost(&self) {
        let st = &mut *self.lock();
        if st.auth_state != "ok" { return }
        (st.auth_state, st.auth_retry) = ("checking", 0);
        st.slots.clear();
        for c in st.chans.values_mut() { c.watching = false }
        st.drops.cur = None;
    }
    pub fn gql_err(&self, what: &str, x: Option<&Fail>) {
        match x { None => {} Some(Fail::Auth) => self.auth_lost(), Some(x) => self.log.debug(format!("{what}: {x}")) }
    }
    pub fn set_token(&self, token: &str) {
        let st = &mut *self.lock();
        st.auth.token = token.into();
        (st.auth_state, st.auth_retry, st.auth_note) = ("checking", 0, "");
        self.save_auth(st);
        self.wake.ring()
    }
    pub fn logout(self: &Arc<Self>) {
        {
            let st = &mut *self.lock();
            st.auth = Auth { device_id: std::mem::take(&mut st.auth.device_id), kick_token: std::mem::take(&mut st.auth.kick_token), ..Default::default() };
            self.save_auth(st);
            self.c.set_auth("", "", "");
            (st.auth_state, st.auth_note) = ("out", "");
            st.slots.clear();
            for c in st.chans.values_mut() { (c.watching, c.online, c.known) = (false, false, false) }
            st.drops.cur = None;
            st.drops.camps.clear();
        }
        self.log.info(i18n::tr("L.signedOut"));
        self.chat.ring();
        self.forget_browser_sessions()
    }

    // ---- live or not
    fn apply_stream(&self, st: &mut State, i: u32, user: &J) {
        let listed = st.is_listed(i);
        let Some(c) = st.chans.get_mut(&i) else { return };
        let was = c.online;
        note_stream(c, user);
        if c.missing || !listed { return }
        let (login, name, img, online) = (c.login.clone(), c.name.clone(), c.img.clone(), c.online);
        if remember_face(&mut st.set.channels, &login, &name, &img) { self.save_settings(st) }
        if was != online { self.log.info(say(if online { "L.live" } else { "L.ended" }, &[&name])) }
    }
    /// Reads the live status of channels, in batches: what Twitch says about each user (null = no answer).
    pub fn users(&self, logins: &[String]) -> Option<Vec<J>> {
        if logins.is_empty() { return Some(vec![]) }
        let ops: Vec<_> = logins.iter().map(|l| ("VideoPlayerStreamInfoOverlayChannel", json!({"channel": l}))).collect();
        match self.c.batch(&ops) { Ok((v, x)) => { self.gql_err("stream info", x.as_ref()); Some(v) } Err(x) => { self.gql_err("stream info", Some(&x)); None } }
    }
    fn stream_info(&self, ids: &[u32]) {
        let logins: Vec<String> = { let st = self.lock(); ids.iter().map(|i| st.chans.get(i).map_or(String::new(), |c| c.login.clone())).collect() };
        let Some(v) = self.users(&logins) else { return };
        let st = &mut *self.lock();
        for (i, a) in ids.iter().zip(&v) { if !a.is_null() { self.apply_stream(st, *i, &a["user"]) } }
    }

    // ---- which (at most two) channels are being watched
    fn decide_slots(&self, now: i64) {
        let st = &mut *self.lock();
        let farm = st.drops.cur.as_ref().filter(|_| st.set.drops_on);
        let mut want: Vec<u32> = farm.iter().map(|f| f.ch).collect();
        if st.set.points_on && !farm.is_some_and(|f| f.solo) {
            let mut online: Vec<u32> = st.set.channels.iter().filter(|c| c.on).filter_map(|c| st.listed.get(&c.login).copied()).filter(|i| st.chans.get(i).is_some_and(|c| c.online && !c.missing)).collect();
            let free = 2 - want.len();
            if st.set.rotate_min > 0 && online.len() > free && free > 0 {
                if st.rotate_start == 0 { st.rotate_start = now }
                let n = online.len();
                online.rotate_left(((now - st.rotate_start).max(0) / iv(st.set.rotate_min * MIN).max(1)) as usize % n);
            }
            for i in online {
                if want.len() >= 2 { break }
                let c = &st.chans[&i];
                if !want.iter().any(|w| *w == i || st.chans.get(w).is_some_and(|w| w.login == c.login || !w.id.is_empty() && w.id == c.id)) { want.push(i) }
            }
        }
        for i in std::mem::take(&mut st.slots) { if !want.contains(&i) { if let Some(c) = st.chans.get_mut(&i) { c.watching = false } } }
        for i in &want { if let Some(c) = st.chans.get_mut(i).filter(|c| !c.watching) { (c.watching, c.gain_at, c.no_gain, c.last_touch, c.last_ok, c.fails) = (true, now, false, 0, 0, 0) } }
        st.slots = want;
        // records of channels drops were farmed on once
        let (slots, listed, farm) = (&st.slots, &st.listed, st.drops.cur.as_ref().map(|f| f.ch));
        st.chans.retain(|i, c| slots.contains(i) || farm == Some(*i) || listed.get(&c.login) == Some(i));
    }
    fn change(&self, i: u32, f: impl FnOnce(&mut Chan)) { if let Some(c) = self.lock().chans.get_mut(&i) { f(c) } }
    /// One "I am watching" round for a channel.
    fn watch_once(&self, i: u32, now: i64) {
        let mut c = { let st = &mut *self.lock(); let Some(c) = st.chans.get_mut(&i) else { return }; c.last_touch = now; c.clone() };
        if c.playlist.is_empty() || now - c.playlist_at > iv(25 * MIN) {
            match self.c.playlist(&c.login) {
                Ok(u) => { c.playlist = u.clone(); self.change(i, |c| (c.playlist, c.playlist_at) = (u, now)) }
                Err(Fail::Auth) => return self.auth_lost(),
                Err(Fail::Gone) => return self.stream_gone(i),
                Err(x) => return self.watch_fail(i, &x),
            }
        }
        match self.c.touch(&c.playlist) {
            Ok(()) => {}
            Err(Fail::Gone) => { self.change(i, |c| c.playlist.clear()); return self.stream_gone(i) }
            Err(x) => return self.watch_fail(i, &x),
        }
        let watched = {
            let st = &mut *self.lock();
            let Some(c) = st.chans.get_mut(&i) else { return };
            let d = now - c.last_ok;
            let sec = if c.last_ok > 0 && d < iv(90 * SEC) { d * speed() / SEC } else { 0 };
            c.watched_sec += sec;
            (c.last_ok, c.fails, c.gone) = (now, 0, 0);
            st.drops.cur.as_ref().filter(|f| f.ch == i).map(|f| (f.game.clone(), sec)) // watching for a game's drops: counts in Drops → History
        };
        if let Some((g, sec)) = watched { self.hist.watched(&g, now, sec) }
        if now - c.last_spade < iv(MIN) { return }
        if c.spade.is_empty() && now - c.spade_tried > iv(10 * MIN) {
            match self.c.spade(&c.login) { Ok(u) => c.spade = u, Err(x) => self.log.debug(format!("spade {}: {x}", c.login)) }
            self.change(i, |to| (to.spade_tried, to.spade) = (now, c.spade.clone()))
        }
        if c.spade.is_empty() || c.id.is_empty() { return }
        self.change(i, |c| c.last_spade = now);
        if let Err(x) = self.c.minute_watched(&c.spade, &Watched { channel: &c.id, login: &c.login, broadcast: &c.stream, game: &c.game, game_id: &c.game_id }) {
            self.log.debug(format!("minute-watched {}: {x}", c.login));
            self.change(i, |c| c.spade.clear()) // look it up again later
        }
    }
    /// The stream's playlist is not there. Twice in a row means the stream has ended.
    fn stream_gone(&self, i: u32) {
        let st = &mut *self.lock();
        let listed = st.is_listed(i);
        let Some(c) = st.chans.get_mut(&i) else { return };
        c.gone += 1;
        if c.gone >= 2 && c.online { c.online = false; if listed { self.log.info(say("L.ended", &[&c.name])) } }
    }
    fn watch_fail(&self, i: u32, x: &Fail) {
        let fails = {
            let st = &mut *self.lock();
            let Some(c) = st.chans.get_mut(&i) else { return };
            c.fails += 1;
            if c.fails <= 3 { self.log.debug(format!("watch {}: {x}", c.login)) }
            if c.fails == 3 { self.log.warn(say("L.keepFail", &[&c.name, x])) }
            if c.fails >= 3 { c.playlist.clear() }
            c.fails
        };
        if fails % 3 == 0 { self.stream_info(&[i]) } // is it still live at all?
    }

    // ---- channel points
    fn points_context(&self, i: u32, now: i64) {
        /// Watching for this long without a single point is reported in the journal.
        const NO_GAIN: i64 = 25;
        let login = { let st = &mut *self.lock(); let Some(c) = st.chans.get_mut(&i) else { return }; c.last_ctx = now; c.login.clone() };
        let data = match self.c.one("ChannelPointsContext", json!({"channelLogin": login})) { Ok(d) => d, Err(x) => return self.gql_err(&format!("points {login}"), Some(&x)) };
        let (claim, id, name) = {
            let st = &mut *self.lock();
            let Some(c) = st.chans.get_mut(&i) else { return };
            let claim = note_points(c, &data);
            // Watching should bring +10 every five minutes. When it brings nothing for a long time although every request
            // succeeds, say so: that is how a change on Twitch's side shows up, and it is silent otherwise.
            if c.watching && c.known && !c.no_gain && c.gain_at > 0 && now - c.gain_at > iv(NO_GAIN * MIN) { c.no_gain = true; self.log.warn(say("L.noPoints", &[&c.name, &NO_GAIN])) }
            (claim, c.id.clone(), c.name.clone())
        };
        if claim.is_empty() || id.is_empty() { return }
        if let Err(x) = self.c.one("ClaimCommunityPoints", json!({"input": {"claimID": claim, "channelID": id}})) {
            self.gql_err(&format!("claim bonus {login}"), Some(&x));
            return self.log.warn(say("L.bonusFail", &[&name]));
        }
        self.change(i, |c| { c.claims += 1; c.last_ctx = now - iv(45 * SEC) }); // read the new balance soon
        self.log.ok(say("L.bonus", &[&name]))
    }
    /// Reads the point balances of the channels that are not being watched right now.
    fn refresh_balances(&self, now: i64) {
        let ids: Vec<(u32, String)> = { let st = &mut *self.lock(); st.enabled().into_iter().filter_map(|i| st.chans.get(&i).filter(|c| !c.watching && !c.missing).map(|c| (i, c.login.clone()))).collect() };
        if ids.is_empty() { return }
        let ops: Vec<_> = ids.iter().map(|x| ("ChannelPointsContext", json!({"channelLogin": x.1}))).collect();
        let v = match self.c.batch(&ops) { Ok((v, x)) => { self.gql_err("balances", x.as_ref()); v } Err(x) => return self.gql_err("balances", Some(&x)) };
        for ((i, _), d) in ids.iter().zip(&v) { if !d.is_null() { self.change(*i, |c| { note_points(c, d); c.last_ctx = now }) } }
    }

    // ---- the channel list, from the panel
    pub fn add_channel(&self, raw: &str, name: &str, img: &str) -> &'static str {
        let Some(login) = site_name(raw, "twitch.tv/", false, 30) else { return "bad" };
        {
            let st = &mut *self.lock();
            if st.set.channels.iter().any(|c| c.login == login) { return "dup" }
            st.listed(&login);
            st.set.channels.push(face(login, name, img));
            self.save_settings(st);
            (st.next_online, st.next_balances) = (0, now_ms() + iv(3 * SEC));
        }
        self.changed();
        "ok"
    }
    fn changed(&self) { self.chat.ring(); self.wake.ring() }
    pub fn remove_channel(&self, login: &str) {
        {
            let st = &mut *self.lock();
            st.set.channels.retain(|c| c.login != login);
            if let Some(i) = st.listed.remove(login) { if let Some(c) = st.chans.get_mut(&i) { c.watching = false } }
            self.save_settings(st);
        }
        self.changed()
    }
    pub fn toggle_channel(&self, login: &str, on: bool) {
        {
            let st = &mut *self.lock();
            for c in &mut st.set.channels { if c.login == login { c.on = on } }
            self.save_settings(st);
            st.next_online = 0;
        }
        self.changed()
    }
    pub fn reorder_channels(&self, order: &[String]) {
        let st = &mut *self.lock();
        reorder(&mut st.set.channels, order);
        st.rotate_start = 0;
        self.save_settings(st);
        self.wake.ring()
    }

    // ---- leaving
    /// The user closes the program. Its windows go too: an open panel sees "closing" within a second and closes itself, and
    /// whatever is still running of what Loorek started is ended.
    pub fn quit_app(&self) {
        if std::mem::replace(&mut self.lock().closing, true) { return }
        nap_ms(1500);
        usage::close_windows();
        self.leave()
    }
    pub fn leave(&self) -> ! {
        self.hist.save(); // the last minute of watching time
        self.quit.set();
        self.login.close_now();
        win::remove_tray();
        let _ = std::fs::remove_file(self.dir.join("instance.json"));
        nap_ms(300); // Discord hears that there is nothing to show any more
        std::process::exit(0)
    }
    /// Starts the program's file again; the new copy takes over the port and key, so an open panel carries on.
    pub fn restart(self: &Arc<Self>, arg: &str) -> std::io::Result<()> {
        let gen = self.lock().win_gen;
        Command::new(exe()).args(["--tray", arg]).env("DROPOMAT_FROM", VERSION).env("DROPOMAT_KEY", &self.key).env("DROPOMAT_GEN", gen.to_string()).env("DROPOMAT_PORT", self.port.to_string()).spawn()?;
        let e = self.clone();
        spawn(move || { nap_ms(300); e.leave() });
        Ok(())
    }
    /// Anonymous statistics for the website: how many people have the program running and how much of the PC it takes on
    /// average. Every 15 minutes: a random installation number (made here, tied to nothing), the version and the average CPU
    /// and RAM since the last time. Switched off in the settings, nothing is sent.
    fn stats_loop(&self) {
        let p = self.dir.join("stats-id");
        let id = std::fs::read_to_string(&p).ok().map(|s| s.trim().to_string()).filter(|s| s.len() == 32).unwrap_or_else(|| { let id = rand_hex(32); let _ = std::fs::write(&p, &id); id });
        let mut wait = 2 * 60;
        while !self.quit.wait(Duration::from_secs(wait)) {
            wait = 15 * 60;
            let (cpu, ram, pct) = usage::average();
            if !self.lock().set.stats { continue }
            let body = json!({"app": "loorek", "id": id, "v": VERSION, "cpu": cpu, "ram": ram, "ramPct": pct}).to_string();
            let _ = crate::net::ask("POST", "https://orbek-stats.yasaiiek.workers.dev/ping", &[("Content-Type", "application/json")], Some(body.as_bytes()), Duration::from_secs(15));
        }
    }
}
pub fn why(x: &(dyn std::any::Any + Send)) -> String { x.downcast_ref::<String>().cloned().or_else(|| x.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default() }

/// What Twitch says about a channel's user; null = there is no such channel.
pub fn note_stream(c: &mut Chan, user: &J) {
    if user.is_null() { (c.missing, c.online) = (true, false); return }
    c.missing = false;
    for (to, k) in [(&mut c.id, "id"), (&mut c.name, "displayName"), (&mut c.img, "profileImageURL")] { let v = text(&user[k]); if !v.is_empty() { *to = v } }
    let s = &user["stream"];
    if s.is_null() { c.online = false; c.stream.clear(); c.viewers = 0; c.playlist.clear(); return }
    let g = &user["broadcastSettings"]["game"];
    (c.online, c.gone, c.stream, c.viewers) = (true, 0, text(&s["id"]), num(&s["viewersCount"]));
    (c.game_id, c.game) = (text(&g["id"]), first([&text(&g["displayName"]), &text(&g["name"])]));
}
/// The balance; returns the bonus waiting to be claimed.
fn note_points(c: &mut Chan, data: &J) -> String {
    let who = &data["community"];
    if c.id.is_empty() { c.id = text(&who["id"]) }
    let p = &who["channel"]["self"]["communityPoints"];
    if p.is_null() { return String::new() }
    let bal = num(&p["balance"]);
    if c.known && bal > c.balance { c.earned += bal - c.balance; (c.gain_at, c.no_gain) = (now_ms(), false) }
    (c.balance, c.known) = (bal, true);
    text(&p["availableClaim"]["id"])
}
/// A channel's name out of what was typed: the name itself, "@name" or an address on the site.
pub fn site_name(raw: &str, site: &str, dash: bool, max: usize) -> Option<String> {
    let s = raw.trim().to_lowercase();
    let s = s.find(site).map_or(s.as_str(), |i| &s[i + site.len()..]);
    let s = if dash { s } else { s.trim_start_matches('@') };
    let s = s.split(['/', '?', '#', ' ']).next().unwrap_or("");
    ((2..=max).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || dash && b == b'-')).then(|| s.to_string())
}
/// A new entry of a channel list, with the face the panel knows from the suggestions.
pub fn face(login: String, name: &str, img: &str) -> ChanCfg {
    let name = name.trim();
    ChanCfg { login, on: true, name: if name.len() > 60 { String::new() } else { name.into() }, img: if img.starts_with("https://") && img.len() <= 400 { img.into() } else { String::new() } }
}
/// Keeps a channel's display name and avatar in the settings, so that the list shows them right after a start and for
/// channels that are switched off. true: something changed.
pub fn remember_face(l: &mut [ChanCfg], login: &str, name: &str, img: &str) -> bool {
    let Some(c) = l.iter_mut().find(|c| c.login == login) else { return false };
    let mut new = false;
    if !name.is_empty() && name != login && c.name != name { c.name = name.into(); new = true }
    if !img.is_empty() && c.img != img { c.img = img.into(); new = true }
    new
}
pub fn reorder(l: &mut [ChanCfg], order: &[String]) { l.sort_by_key(|c| order.iter().rposition(|o| *o == c.login).unwrap_or(usize::MAX)) }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names() {
        for (a, b) in [("https://www.Twitch.tv/Xqc?x=1", Some("xqc")), ("@Ab_1", Some("ab_1")), ("a", None), ("za-rowno", None), ("ż", None)] { assert_eq!(site_name(a, "twitch.tv/", false, 30).as_deref(), b, "{a}") }
        assert_eq!(site_name("kick.com/a-b/x", "kick.com/", true, 40).as_deref(), Some("a-b"));
        let mut l: Vec<ChanCfg> = ["a", "b", "c", "d"].iter().map(|x| face(x.to_string(), "", "http://x")).collect();
        reorder(&mut l, &["c".into(), "a".into()]);
        assert!(l.iter().map(|c| c.login.as_str()).collect::<String>() == "cabd" && l[0].img.is_empty());
    }
}
