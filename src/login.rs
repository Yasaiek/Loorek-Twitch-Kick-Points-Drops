//! Signing in happens in a browser window of its own: the browser already installed on the computer, started with a separate
//! profile kept in the program's data folder. The user signs in there like on any website and the program only reads the result
//! (the address the service redirects to, or its session cookie) over the browser's local debugging port. The user's everyday
//! browser profile is never touched.
use crate::{engine::*, i18n::{say, tr}, json::*, kick, net, twitch::{endpoints, CLIENT_ID}, usage, util::*, win, ws::Ws};
use std::{collections::{HashMap, HashSet, VecDeque}, net::TcpListener, process::{Child, Command}, sync::{atomic::{AtomicI64, Ordering::SeqCst}, mpsc::{channel, Sender}, Arc, Mutex, OnceLock}, time::{Duration, Instant}};

const WAIT: Duration = Duration::from_secs(15 * 60);

/// The browser's debugging connection.
struct Cdp { ws: Arc<Ws>, next: AtomicI64, wait: Mutex<HashMap<i64, Sender<J>>>, dead: Quit }
impl Cdp {
    fn connect(url: &str, event: impl Fn(&str, &J) + Send + 'static) -> Result<Arc<Cdp>, String> {
        let c = Arc::new(Cdp { ws: Ws::connect(url, &[]).map_err(|x| x.to_string())?, next: AtomicI64::new(1), wait: Default::default(), dead: Default::default() });
        let me = c.clone();
        spawn(move || {
            while let Ok(raw) = me.ws.read() {
                let m: J = serde_json::from_str(&raw).unwrap_or_default();
                let id = num(&m["id"]);
                if id > 0 { if let Some(t) = lock(&me.wait).remove(&id) { let _ = t.send(m); } } else if let Some(k) = m["method"].as_str() { event(k, &m["params"]) }
            }
            lock(&me.wait).clear();
            me.dead.set()
        });
        Ok(c)
    }
    fn call(&self, method: &str, params: J, session: &str) -> Result<J, String> {
        let id = self.next.fetch_add(1, SeqCst);
        let (tx, rx) = channel();
        lock(&self.wait).insert(id, tx);
        let mut m = json!({"id": id, "method": method, "params": params});
        if !session.is_empty() { m["sessionId"] = session.into() }
        self.ws.write(&m.to_string()).map_err(|x| x.to_string())?;
        if self.dead.wait(Duration::ZERO) { return Err("cdp: closed".into()) }
        let r = rx.recv_timeout(Duration::from_secs(10));
        lock(&self.wait).remove(&id);
        let mut m = r.map_err(|x| format!("cdp: {x}"))?;
        if m["error"].is_null() { Ok(m["result"].take()) } else { Err(format!("cdp: {}", text(&m["error"]["message"]))) }
    }
}
/// The sign-in window.
#[derive(Default)]
struct Seen { pages: HashMap<String, String>, /// addresses the tabs went through
    urls: VecDeque<String>, /// Authorization values seen while sniffing (Kick)
    keys: VecDeque<String>, /// whose requests are of interest
    keys_for: String }
pub struct Win { c: OnceLock<Arc<Cdp>>, child: Mutex<Option<Child>>, seen: Mutex<Seen>, closed: Quit }
impl Win {
    fn close(self: &Arc<Self>) {
        if self.closed.wait(Duration::ZERO) { return }
        self.closed.set();
        let w = self.clone();
        spawn(move || {
            if let Some(c) = w.c.get() { let _ = c.call("Browser.close", json!({}), ""); }
            nap_ms(1500);
            if let Some(c) = w.c.get() { c.ws.close() }
            if let Some(mut c) = lock(&w.child).take() { let _ = c.kill(); let _ = c.wait(); }
        });
    }
    fn call(&self, m: &str, p: J, s: &str) -> Result<J, String> { self.c.get().ok_or("cdp: not connected")?.call(m, p, s) }
    fn event(self: &Arc<Self>, m: &str, p: &J) {
        let s = &mut *lock(&self.seen);
        match m {
            "Target.targetCreated" | "Target.targetInfoChanged" => {
                let i = &p["targetInfo"];
                if i["type"] != "page" { return }
                s.pages.insert(text(&i["targetId"]), text(&i["url"]));
                s.urls.push_back(text(&i["url"]));
                if s.urls.len() > 64 { s.urls.pop_front(); }
            }
            "Target.targetDestroyed" => if s.pages.remove(&text(&p["targetId"])).is_some() && s.pages.is_empty() { self.close() }, // the user closed the window
            "Network.requestWillBeSent" | "Network.requestWillBeSentExtraInfo" if !s.keys_for.is_empty() => {
                let url = text(&p["request"]["url"]);
                if !url.is_empty() && !same_site(&net::host_of(&url), &s.keys_for) { return }
                let h = if p["request"]["headers"].is_object() { &p["request"]["headers"] } else { &p["headers"] };
                let to = text(&h[":authority"]);
                if !to.is_empty() && !same_site(&to, &s.keys_for) { return }
                for (k, v) in h.as_object().into_iter().flatten() {
                    let v = text(v);
                    if k.eq_ignore_ascii_case("authorization") && v.len() > 12 && v.get(..7).is_some_and(|b| b.eq_ignore_ascii_case("bearer ")) { s.keys.push_back(v[7..].trim().into()); if s.keys.len() > 8 { s.keys.pop_front(); } }
                }
            }
            _ => {}
        }
    }
    fn page_of(&self, host: &str) -> Option<String> { lock(&self.seen).pages.iter().find(|p| same_site(&net::host_of(p.1), host)).map(|p| p.0.clone()) }
    fn attach(&self, id: &str) -> Option<String> { self.call("Target.attachToTarget", json!({"targetId": id, "flatten": true}), "").ok().map(|r| text(&r["sessionId"])) }
    /// Presses the site's own "log in" button once the page has loaded, so the sign-in form is what the user sees first (Kick
    /// has no address that opens it). Nothing else on the page is touched.
    fn open_form(&self, host: &str) {
        const JS: &str = r#"(()=>{const b=[...document.querySelectorAll('[data-testid="login"]')].find(x=>x.offsetParent!==null);if(!b)return false;b.click();return true})()"#;
        for _ in 0..25 {
            if self.closed.wait(Duration::from_secs(1)) { return }
            let Some(s) = self.page_of(host).and_then(|p| self.attach(&p)) else { continue };
            let r = self.call("Runtime.evaluate", json!({"expression": JS, "returnByValue": true}), &s);
            let _ = self.call("Target.detachFromTarget", json!({"sessionId": s}), "");
            if r.is_ok_and(|r| yes(&r["result"]["value"])) { return }
        }
    }
    /// Reloads the site's tab once and returns the key its own requests carry.
    fn key_in_use(&self, host: &str) -> Option<String> {
        let s = self.attach(&self.page_of(host)?)?;
        { let x = &mut *lock(&self.seen); x.keys.clear(); x.keys_for = host.into() }
        let _ = self.call("Network.enable", json!({}), &s);
        let _ = self.call("Page.reload", json!({}), &s);
        let end = Instant::now() + Duration::from_secs(15);
        let mut got = None;
        while got.is_none() && Instant::now() < end && !self.closed.wait(Duration::from_millis(100)) { got = lock(&self.seen).keys.pop_front() }
        lock(&self.seen).keys_for.clear();
        let _ = self.call("Target.detachFromTarget", json!({"sessionId": s}), "");
        got
    }
}
/// a is host, or one is a subdomain of the other (kick.com / web.kick.com).
fn same_site(a: &str, host: &str) -> bool {
    let a = a.trim_start_matches('.').to_lowercase();
    let a = a.split(':').next().unwrap_or("");
    let sub = |x: &str, y: &str| x.strip_suffix(y).is_some_and(|r| r.is_empty() || r.ends_with('.'));
    !a.is_empty() && (sub(a, host) || sub(host, a))
}
fn debug_ws(port: u16) -> Option<String> { let mut r = net::ask("GET", &format!("http://127.0.0.1:{port}/json/version"), &[], None, Duration::from_secs(2)).ok()?; Some(text(&r.json(1 << 20).ok()?["webSocketDebuggerUrl"])).filter(|u| !u.is_empty()) }

#[derive(Default)]
pub struct Login { win: Mutex<Option<Arc<Win>>> }
impl Login {
    fn close(&self) { if let Some(w) = lock(&self.win).take() { w.close() } }
    /// The program ends: do not leave the sign-in window behind.
    pub fn close_now(&self) { if let Ok(g) = self.win.try_lock() { if let Some(w) = &*g { let _ = w.call("Browser.close", json!({}), ""); } } }
}
/// Takes "…access_token=xyz…" or the bare key itself.
fn token_in(s: &str) -> Option<String> { let t = s.split_once("access_token=")?.1; let n = t.bytes().take_while(u8::is_ascii_alphanumeric).count(); (n > 0).then(|| t[..n].into()) }

impl Engine {
    /// Starts the sign-in window at the given address. Only one such window exists at a time.
    fn open_login(&self, start: &str) -> Result<Arc<Win>, String> {
        let slot = &mut *lock(&self.login.win);
        if let Some(w) = slot.take() { w.close(); nap_ms(1800) }
        let exe = win::browser().ok_or("no browser found")?;
        let file = self.dir.join("login-port");
        // a window left over from a previous run would swallow the new one: close it first
        if let Some(u) = std::fs::read_to_string(&file).ok().and_then(|p| p.trim().parse().ok()).and_then(debug_ws) { if let Ok(c) = Cdp::connect(&u, |_, _| {}) { let _ = c.call("Browser.close", json!({}), ""); c.ws.close(); nap_ms(1500) } }
        let port = TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr()).map_err(|x| x.to_string())?.port();
        let _ = std::fs::write(&file, port.to_string());
        let child = Command::new(exe).arg(format!("--remote-debugging-port={port}")).arg(format!("--user-data-dir={}", self.dir.join("login-profile").display()))
            .args(["--no-first-run", "--no-default-browser-check", "--disable-sync", "--disable-background-mode", "--window-size=1000,780", "--new-window"]).args(env("DROPOMAT_BROWSER_FLAGS").split_whitespace()).arg(start).spawn().map_err(|x| x.to_string())?;
        usage::track(child.id());
        let w = Arc::new(Win { c: OnceLock::new(), child: Mutex::new(Some(child)), seen: Default::default(), closed: Default::default() });
        let gone = |w: &Win| lock(&w.child).as_mut().is_none_or(|c| !matches!(c.try_wait(), Ok(None)));
        let mut url = None;
        let end = Instant::now() + Duration::from_secs(20);
        while url.is_none() && Instant::now() < end { nap_ms(250); if gone(&w) { return Err("browser exited".into()) } url = debug_ws(port) }
        let end = |x: String| { w.close(); x };
        let url = url.ok_or_else(|| end("browser did not answer".into()))?;
        let me = w.clone();
        let c = Cdp::connect(&url, move |m, p| me.event(m, p)).map_err(end)?;
        let _ = w.c.set(c.clone());
        let me = w.clone();
        spawn(move || { while !c.dead.wait(Duration::from_secs(3600)) {} me.close() });
        w.call("Target.setDiscoverTargets", json!({"discover": true}), "").map_err(end)?;
        *slot = Some(w.clone());
        Ok(w)
    }
    /// Removes the sign-in window's profile, so the next sign-in starts from a clean slate.
    pub fn forget_browser_sessions(self: &Arc<Self>) {
        let e = self.clone();
        spawn(move || { e.login.close(); nap_ms(2500); let g = lock(&e.login.win); if g.is_none() { let _ = std::fs::remove_dir_all(e.dir.join("login-profile")); } });
    }

    // ---- Twitch
    /// Opens the sign-in window on Twitch's own login page, asked to hand a session for the Twitch app back to twitch.tv. The
    /// address Twitch redirects to carries that session; the window is closed as soon as it shows up.
    pub fn start_login(self: &Arc<Self>, manual: bool) {
        {
            let st = &mut *self.lock();
            if st.auth_state == "ok" { return }
            (st.auth_state, st.auth_note, st.login_mode) = ("login", "", if manual { "manual" } else { "auto" });
        }
        let url = format!("{}/login?client_id={CLIENT_ID}&redirect_params=client_id%3D{CLIENT_ID}%26redirect_uri%3Dhttps%253A%252F%252Fwww.twitch.tv%252F%26response_type%3Dtoken", endpoints().www);
        if manual { self.close_login(); self.log.info(tr("L.loginManual")); return win::open_url(&url) }
        let e = self.clone();
        spawn(move || {
            e.log.info(tr("L.loginWin"));
            let w = match e.open_login(&url) {
                Ok(w) => w,
                Err(x) => {
                    e.log.warn(say("L.loginWinFail", &[&x]));
                    let still = { let st = &mut *e.lock(); st.login_mode = "manual"; st.auth_state == "login" };
                    if still { win::open_url(&url) }
                    return;
                }
            };
            let host = net::host_of(&endpoints().www);
            let (start, mut beat) = (Instant::now(), Instant::now());
            while !w.closed.wait(Duration::from_millis(100)) {
                while let Some(u) = { let u = lock(&w.seen).urls.pop_front(); u } {
                    if let Some(t) = token_in(&u).filter(|_| same_site(&net::host_of(&u), &host)) { e.log.info(tr("L.loginGot")); e.set_token(&t); return w.close() }
                }
                if beat.elapsed() > Duration::from_secs(20) { beat = Instant::now(); let _ = w.call("Browser.getVersion", json!({}), ""); }
                if start.elapsed() > WAIT { w.close() }
            }
            let st = &mut *e.lock();
            if st.auth_state == "login" && st.login_mode == "auto" { (st.auth_state, st.auth_note) = ("out", "closed") }
        });
    }
    /// Not waited for: a window that is just opening is closed once it is there.
    fn close_login(self: &Arc<Self>) { let e = self.clone(); spawn(move || e.login.close()) }
    pub fn cancel_login(self: &Arc<Self>) {
        { let st = &mut *self.lock(); if st.auth_state == "login" { (st.auth_state, st.auth_note) = ("out", "") } }
        self.close_login()
    }
    /// Takes what the user pasted: the whole address from the browser, or just the token.
    pub fn submit_token(&self, raw: &str) -> &'static str {
        let raw = raw.trim();
        let bare = (20..=64).contains(&raw.len()) && raw.bytes().all(|b| b.is_ascii_alphanumeric());
        match token_in(raw).or(bare.then(|| raw.into())) { Some(t) => { self.set_token(&t); "ok" } None => "bad" }
    }

    // ---- Kick
    /// Stores a key and waits for Kick to check it: ok | bad | blocked | unknown.
    fn kick_try(&self, key: &str, how: &str) -> &'static str {
        let Some(t) = kick::clean_token(key).filter(|_| self.kick_set_token(key) == "ok") else { return "bad" };
        let mut v = "unknown";
        for _ in 0..40 {
            nap(SEC);
            let st = self.lock();
            if st.auth.kick_token != t { v = "bad"; break }
            if st.kick.checked == t { v = "ok"; break }
            if st.kick.state == "blocked" { v = "blocked"; break }
        }
        self.log.debug(format!("kick login: {how} -> {v}"));
        v
    }
    /// Opens the sign-in window on kick.com and waits for the session to appear there.
    pub fn kick_login(self: &Arc<Self>) {
        {
            let st = &mut *self.lock();
            if std::mem::replace(&mut st.kick_login_on, true) { return }
            st.kick_login_note = "";
            if !st.set.kick_on { st.set.kick_on = true; self.save_settings(st) }
        }
        let e = self.clone();
        spawn(move || {
            let note = e.kick_login_run();
            let st = &mut *e.lock();
            (st.kick_login_on, st.kick_login_note, st.kick.auto) = (false, note, false)
        });
    }
    fn kick_login_run(&self) -> &'static str {
        let host = net::host_of(&endpoints().kick);
        self.log.info(tr("L.kickWin"));
        let w = match self.open_login(&format!("{}/", endpoints().kick)) { Ok(w) => w, Err(x) => { self.log.warn(say("L.kickWinFail", &[&x])); return "nowindow" } };
        self.lock().kick.auto = true;
        { let (w, host) = (w.clone(), host.clone()); spawn(move || w.open_form(&host)) }
        let (start, mut tried) = (Instant::now(), HashSet::new());
        loop {
            if w.closed.wait(Duration::from_millis(1500)) { return "closed" }
            if start.elapsed() > WAIT { w.close(); return "closed" }
            let Ok(r) = w.call("Storage.getCookies", json!({}), "") else { continue };
            let Some(c) = list(&r["cookies"]).iter().rfind(|c| c["name"] == "session_token" && same_site(&text(&c["domain"]), &host)).map(|c| text(&c["value"])).filter(|c| !c.is_empty()) else { continue };
            if !tried.insert(c.clone()) { continue }
            let mut v = self.kick_try(&c, "cookie");
            // the cookie is not the key the site's own requests use: read that key from one of them
            if v == "bad" { if let Some(k) = w.key_in_use(&host).filter(|k| tried.insert(k.clone())) { v = self.kick_try(&k, "header") } }
            if v == "bad" { continue } // not signed in yet, or a stale session: keep waiting
            if v == "ok" { self.log.info(tr("L.kickGot")) }
            w.close();
            return "";
        }
    }
    pub fn kick_login_cancel(self: &Arc<Self>) { self.close_login() }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sites_and_keys() {
        assert!(same_site("web.kick.com:443", "kick.com") && same_site(".kick.com", "web.kick.com") && !same_site("notkick.com", "kick.com") && !same_site("", "kick.com"));
        assert_eq!(token_in("https://www.twitch.tv/#access_token=abc123&scope=").as_deref(), Some("abc123"));
        assert_eq!(token_in("https://www.twitch.tv/"), None);
    }
}
