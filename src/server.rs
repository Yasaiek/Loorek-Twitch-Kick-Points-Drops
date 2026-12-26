//! The local server: the panel's page, its commands, and its suggestions.
use crate::{campaign::Campaign, engine::*, i18n::{self, say, tr}, json::first, location, quiet, settings::Game, update, usage, util::*, win, APP, VERSION};
use include_dir::{include_dir, Dir};
use std::{io::{BufRead, BufReader, Read, Write}, net::{TcpListener, TcpStream}, os::windows::io::AsRawSocket, sync::Arc, time::Duration};
use windows::Win32::{Foundation::*, Networking::WinSock::*, Storage::FileSystem::{GetFileType, FILE_TYPE_PIPE}};

pub static UI: Dir = include_dir!("$CARGO_MANIFEST_DIR/ui");
/// The author's donation pages, opened from the "Support" banner. The panel only names one by its key, so it can open nothing else.
const SUPPORT: [(&str, &str); 3] = [("bc", "https://buycoffee.to/yasai"), ("kofi", "https://ko-fi.com/E1E411UW1V"), ("bmc", "https://buymeacoffee.com/qvhowcvxc3")];

struct Req { method: String, path: String, query: String, host: String, key: String, len: Option<u64>, chunked: bool, close: bool, expect: bool }
struct Answer { code: u16, kind: &'static str, body: Vec<u8> }
fn say_text(code: u16, s: &str) -> Answer { Answer { code, kind: "text/plain; charset=utf-8", body: format!("{s}\n").into_bytes() } }
fn say_json(j: &J) -> Answer { let mut body = j.to_string().into_bytes(); body.push(b'\n'); Answer { code: 200, kind: "application/json", body } }

pub fn serve(e: Arc<Engine>, l: TcpListener) {
    for c in l.incoming().flatten() { private(&c); let e = e.clone(); spawn(move || { let _ = talk(&e, c); }) }
}
/// Keeps a connection out of the programs started from here. Windows hands every accepted socket on to them, the next version
/// after an update too; then the connection outlives this program and the panel waits forever for an answer on it.
fn private(c: &TcpStream) { unsafe { let _ = SetHandleInformation(HANDLE(c.as_raw_socket() as _), HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0)); } }
/// Closes the connections to `port` that the previous version handed on in that way. Only before this program opens its own.
pub fn drop_inherited(port: u16) {
    drop(TcpListener::bind(("127.0.0.1", 0))); // starts Winsock
    for h in (4..0x8000usize).step_by(4) {
        let (mut a, mut n) = (SOCKADDR_IN::default(), size_of::<SOCKADDR_IN>() as i32);
        unsafe {
            if GetFileType(HANDLE(h as _)) != FILE_TYPE_PIPE { continue } // sockets are among these
            if getsockname(SOCKET(h), &mut a as *mut _ as *mut SOCKADDR, &mut n) == 0 && a.sin_family == AF_INET && u16::from_be(a.sin_port) == port { closesocket(SOCKET(h)); }
        }
    }
}
/// One connection, as many requests as the other side sends.
fn talk(e: &Arc<Engine>, mut c: TcpStream) -> std::io::Result<()> {
    c.set_read_timeout(Some(Duration::from_secs(90)))?;
    c.set_write_timeout(Some(Duration::from_secs(30)))?;
    c.set_nodelay(true)?;
    let other = c.try_clone()?;
    private(&other); // Windows makes the copy one to hand on again
    let mut r = BufReader::new(other);
    loop {
        let Some(q) = head(&mut r)? else { return Ok(()) };
        if q.expect { c.write_all(b"HTTP/1.1 100 Continue\r\n\r\n")? }
        let body = body(&q, &mut r)?; // always read whole, so the next request starts where it should
        let a = match body { Some(b) => answer(e, &q, &b), None => say_text(413, "too long") };
        let reason = match a.code { 200 => "OK", 400 => "Bad Request", 403 => "Forbidden", 404 => "Not Found", 405 => "Method Not Allowed", _ => "Error" };
        let close = q.close || a.code == 413;
        let mut out = format!("HTTP/1.1 {} {reason}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: {}\r\n\r\n", a.code, a.kind, a.body.len(), if close { "close" } else { "keep-alive" }).into_bytes();
        if q.method != "HEAD" { out.extend(a.body) }
        c.write_all(&out)?;
        if close { return Ok(()) }
    }
}
fn line(r: &mut impl BufRead) -> std::io::Result<Option<String>> {
    let mut b = vec![];
    r.take(65536).read_until(b'\n', &mut b)?;
    if b.last() != Some(&b'\n') { return if b.is_empty() { Ok(None) } else { Err(std::io::ErrorKind::InvalidData.into()) } }
    Ok(Some(String::from_utf8_lossy(&b).trim_end().into()))
}
fn head(r: &mut impl BufRead) -> std::io::Result<Option<Req>> {
    let Some(first) = line(r)? else { return Ok(None) };
    let mut p = first.split(' ');
    let mut q = Req { method: p.next().unwrap_or("").into(), path: String::new(), query: String::new(), host: String::new(), key: String::new(), len: None, chunked: false, close: false, expect: false };
    let at = p.next().unwrap_or("").split('#').next().unwrap_or("");
    let (path, query) = at.split_once('?').unwrap_or((at, ""));
    (q.path, q.query, q.close) = (path.into(), query.into(), p.next() != Some("HTTP/1.1"));
    for _ in 0..200 {
        let Some(l) = line(r)? else { return Ok(None) };
        if l.is_empty() { return Ok(Some(q)) }
        let (k, v) = l.split_once(':').unwrap_or((&l, ""));
        let v = v.trim();
        match k.trim().to_lowercase().as_str() {
            "host" => q.host = v.into(),
            "x-dropomat-key" => q.key = v.into(),
            "content-length" => q.len = Some(v.parse().map_err(|_| std::io::Error::from(std::io::ErrorKind::InvalidData))?),
            "transfer-encoding" => q.chunked = v.to_lowercase().contains("chunked"),
            "connection" => q.close |= v.eq_ignore_ascii_case("close"),
            "expect" => q.expect = v.eq_ignore_ascii_case("100-continue"),
            _ => {}
        }
    }
    Err(std::io::ErrorKind::InvalidData.into())
}
const MAX: u64 = 16 << 20;
fn body(q: &Req, r: &mut impl BufRead) -> std::io::Result<Option<Vec<u8>>> {
    let mut out = vec![];
    if q.chunked {
        loop {
            let n = line(r)?.and_then(|l| u64::from_str_radix(l.split(';').next()?.trim(), 16).ok()).ok_or(std::io::ErrorKind::InvalidData)?;
            if n + out.len() as u64 > MAX { return Ok(None) }
            if n == 0 { while line(r)?.is_some_and(|l| !l.is_empty()) {} return Ok(Some(out)) }
            let start = out.len();
            out.resize(start + n as usize, 0);
            r.read_exact(&mut out[start..])?;
            line(r)?;
        }
    }
    let n = q.len.unwrap_or(0);
    if n > MAX { return Ok(None) }
    out.resize(n as usize, 0);
    r.read_exact(&mut out)?;
    Ok(Some(out))
}

/// One value of an address's query, decoded.
fn param(q: &str, k: &str) -> String {
    let v = q.split('&').find_map(|p| p.split_once('=').filter(|p| p.0 == k)).map_or("", |p| p.1);
    let (b, mut out, mut i) = (v.as_bytes(), vec![], 0);
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| v.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())).flatten();
        out.push(match hex { Some(h) => { i += 2; h } None if b[i] == b'+' => b' ', None => b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into()
}
fn answer(e: &Arc<Engine>, q: &Req, body: &[u8]) -> Answer {
    let host = q.host.rsplit_once(':').filter(|p| p.1.bytes().all(|b| b.is_ascii_digit())).map_or(q.host.as_str(), |p| p.0);
    let here = matches!(host, "127.0.0.1" | "localhost");
    let known = here && q.key == e.key;
    let no = || say_text(403, "forbidden");
    let post = q.method == "POST";
    match q.path.as_str() {
        "/api/state" => if known { say_json(&view(e)) } else { no() },
        "/api/op" => match serde_json::from_slice::<J>(body) {
            _ if !post => say_text(405, "method"),
            _ if !known => no(),
            Ok(r) if r.is_object() || r.is_null() => say_json(&command(e, &r)),
            _ => say_text(400, "bad request"),
        },
        // a second start of the program asks the running one to show its panel
        "/api/show" => if known { show(e); Answer { code: 200, kind: "text/plain; charset=utf-8", body: b"ok".to_vec() } } else { no() },
        "/api/game" => if known { say_json(&game_view(e, &param(&q.query, "id"))) } else { no() },
        // suggestions while typing: Twitch channels, Kick channels, games
        "/api/search" => if known { let r = e.search(&param(&q.query, "kind"), &param(&q.query, "q")); say_json(&json!({"failed": r.is_err(), "items": r.unwrap_or_default()})) } else { no() },
        "/changelog.md" => Answer { code: 200, kind: "text/markdown; charset=utf-8", body: if q.query.split('&').any(|a| a == "lang=pl") { update::CHANGELOG_PL } else { update::CHANGELOG }.into() },
        _ if !here => no(), // the page carries the key: local addresses only
        p => {
            let name = match p.trim_start_matches('/') { "" | "panel" => "index.html", n => n };
            let Some(f) = UI.get_file(name) else { return say_text(404, "404 page not found") };
            let kind = match name.rsplit('.').next().unwrap_or("") {
                "html" => "text/html; charset=utf-8", "json" => "application/json; charset=utf-8", "svg" => "image/svg+xml", "ico" => "image/x-icon", "webp" => "image/webp", "png" => "image/png", "js" => "text/javascript; charset=utf-8", "css" => "text/css; charset=utf-8",
                _ => "application/octet-stream",
            };
            let body = match f.contents_utf8().filter(|_| kind.starts_with("text/html")) { Some(t) => t.replace("__KEY__", &e.key).into(), None => f.contents().to_vec() };
            Answer { code: 200, kind, body }
        }
    }
}

/// Opens the panel window; a panel that is already open closes itself when it sees the new generation.
pub fn show(e: &Engine) {
    let (gen, theme) = { let st = &mut *e.lock(); st.win_gen += 1; (st.win_gen, st.set.title_color.clone()) };
    if win::profile_free(&e.dir, Duration::ZERO) { win::reset_theme(&e.dir) } // no panel open: the colour from the settings wins over the one the profile kept
    if let Err(x) = win::open_window(&format!("http://127.0.0.1:{}/panel?g={gen}", e.port), &e.dir, &theme) { e.log.err(say("L.panelFail", &[&x])) }
}
/// Closes the panel and opens it afresh: the title bar's colour is read when the window opens.
fn reopen(e: &Arc<Engine>) {
    usage::close_windows();
    win::close_panels();
    win::profile_free(&e.dir, Duration::from_secs(8));
    show(e)
}

impl State {
    fn place(&self, g: &Game) -> usize { self.set.queue.iter().position(|q| q.same(g)).map_or(0, |i| i + 1) }
    fn is_tracked(&self, g: &Game) -> bool { self.set.tracked.iter().any(|t| t.same(g)) }
    /// A game's campaigns in full, running first, then upcoming.
    fn camp_views(&self, g: &Game, now: i64) -> Vec<J> {
        let mut camps: Vec<&Campaign> = self.drops.camps.values().filter(|c| c.game.same(g) && now < c.end).collect();
        camps.sort_by_key(|c| (!c.active(now), c.end));
        camps.iter().map(|c| {
            let mut left = 0;
            let drops: Vec<J> = c.drops.iter().filter(|d| d.req > 0).map(|d| {
                let pre: Vec<_> = d.pre.iter().filter_map(|p| c.drop(p)).collect();
                if !d.claimed { left += (d.req - d.cur).max(0) }
                json!({"id": d.id, "name": d.name, "img": d.img, "cur": d.cur, "req": d.req, "claimed": d.claimed, "pre": pre.iter().map(|p| &p.name).collect::<Vec<_>>(), "blocked": (d.later || pre.iter().any(|p| !p.claimed)) && !d.finished(),
                    "end": d.end, "day": d.day, "next": d.next, "days": d.days, "done": d.done, "until": d.until})
            }).collect();
            let names: Vec<String> = c.channels.iter().take(14).map(|a| first([&a.name, &a.login])).collect();
            json!({"id": c.id, "name": c.name, "start": c.start, "end": c.end, "active": c.active(now), "linked": c.linked, "link": c.link, "channels": names, "channelCount": c.channels.len(), "drops": drops, "left": left, "quest": c.quest})
        }).collect()
    }
}
/// The detail page of one game.
fn game_view(e: &Engine, id: &str) -> J {
    let st = e.lock();
    let Some(g) = st.drops.camps.values().map(|c| &c.game).find(|g| !id.is_empty() && g.id == id) else { return json!({"id": id, "camps": []}) };
    let now = now_ms();
    json!({"id": g.id, "slug": g.slug, "name": g.name, "art": g.art, "status": st.drops.status(g, now), "queued": st.place(g), "tracked": st.is_tracked(g), "camps": st.camp_views(g, now)})
}
/// The list of games with drops.
fn games(st: &State, now: i64, auto: &[Game], waits: &dyn Fn(&Game) -> usize) -> Vec<J> {
    let several = |c: &Campaign| if c.cats.is_empty() { c.game.name.clone() } else { format!("{} +{}", c.cats[0].name, c.cats.len() - 1) }; // where it counts
    let mut by: Vec<(&Game, Vec<&Campaign>)> = vec![];
    for c in st.drops.camps.values().filter(|c| now < c.end && !c.game.id.is_empty() && c.timed()) { match by.iter_mut().find(|x| x.0.id == c.game.id) { Some(x) => x.1.push(c), None => by.push((&c.game, vec![c])) } }
    let mut out: Vec<J> = by.into_iter().map(|(g, camps)| {
        let g = &Game { slug: camps.iter().map(|c| &c.game.slug).find(|s| !s.is_empty()).cloned().unwrap_or_default(), ..g.clone() };
        let (link, start) = (st.drops.unlinked(g, now), camps.iter().map(|c| c.start).min().unwrap_or(0));
        let (camp, one) = (&camps[0].name, camps.iter().find(|c| !c.cats.is_empty()));
        let names: Vec<&str> = camps.iter().map(|c| c.name.as_str()).collect();
        let mut row = json!({"id": g.id, "slug": g.slug, "name": g.name, "art": g.art, "camps": camps.len(), "camp": one.filter(|c| *camp == c.game.name).map_or(camp.clone(), |c| several(c)), "names": names.join(" | "), "end": camps.iter().map(|c| c.end).min(), "upcoming": now < start, "start": start,
            "status": st.drops.status(g, now), "queued": st.place(g), "tracked": st.is_tracked(g), "waiting": waits(g), "auto": auto.iter().position(|a| a.same(g)).map_or(0, |i| st.set.queue.len() + i + 1), "unlinked": link.is_some(), "next": st.drops.next_round(g, now)});
        if let Some(c) = link { row["link"] = json!(c.link) }
        let mut quests: Vec<&Campaign> = camps.into_iter().filter(|c| c.quest).collect(); // Twitch's own reward campaigns get a banner of their own
        quests.sort_by(|a, b| (a.end, &a.id).cmp(&(b.end, &b.id)));
        if let Some(q) = quests.first() {
            let rewards: Vec<J> = quests.iter().flat_map(|c| &c.drops).filter(|d| d.req > 0).map(|d| json!({"id": d.id, "name": d.name, "img": d.img, "cur": d.cur, "req": d.req, "claimed": d.claimed, "locked": d.later && !d.finished(), "day": d.day, "next": d.next, "days": d.days, "done": d.done, "until": d.until})).collect();
            (row["quest"], row["title"], row["where"], row["rewards"]) = (json!(true), json!(q.name), json!(several(q)), json!(rewards));
        }
        row
    }).collect();
    out.sort_by_cached_key(|r| (text(&r["name"]).to_lowercase(), text(&r["id"]))); // the same order on every reading: rows never swap places
    out
}
/// Everything the panel shows.
fn view(e: &Engine) -> J {
    let now = now_ms();
    let (usage, log, loc) = (usage::current(), e.log.tail(), location::read());
    let guard = &mut *e.lock();
    let mut kick = guard.kick_view();
    (kick["login"], kick["loginNote"]) = (json!(guard.kick_login_on), json!(guard.kick_login_note));
    for l in guard.set.channels.iter().map(|c| c.login.clone()).collect::<Vec<_>>() { guard.listed(&l); }
    let st = &*guard;
    let (s, d) = (&st.set, &st.drops);
    let (mut chans, mut earned, mut claims, mut watching) = (vec![], 0, 0, 0);
    for c in &s.channels {
        let Some(h) = st.listed.get(&c.login).and_then(|i| st.chans.get(i)) else { continue };
        earned += h.earned;
        claims += h.claims;
        watching += h.watching as i64;
        chans.push(json!({"login": h.login, "name": if h.name == h.login && !c.name.is_empty() { &c.name } else { &h.name }, "img": if h.img.is_empty() { &c.img } else { &h.img }, "on": c.on, "online": h.online, "watching": h.watching, "game": h.game, "balance": h.balance, "balKnown": h.known, "earned": h.earned, "claims": h.claims, "missing": h.missing, "viewers": h.viewers, "watchedMin": h.watched_sec / 60}));
    }
    let (waiting, hidden) = st.waiting(now);
    let waits = |g: &Game| waiting.iter().filter(|w| w.c.game.same(g)).count(); // drops of the game that wait for the user to claim them
    let art_of = |g: &Game| if g.art.is_empty() { d.camps.values().find(|c| c.game.same(g) && !c.game.art.is_empty()).map_or(String::new(), |c| c.game.art.clone()) } else { g.art.clone() }; // older entries may lack the cover
    let entry = |g: &Game| {
        let (camps, link, status) = (d.of(g, now), d.unlinked(g, now), d.status(g, now));
        let farm = d.cur.as_ref().filter(|f| f.game.same(g));
        let drops: Vec<J> = camps.iter().flat_map(|c| &c.drops).filter(|d| d.req > 0).map(|d| json!({"id": d.id, "name": d.name, "img": d.img, "cur": d.cur, "req": d.req, "claimed": d.claimed})).collect();
        json!({"id": g.id, "slug": g.slug, "name": g.name, "art": art_of(g), "status": status, "note": if farm.is_none() && status == "ready" { d.game_note.get(&g.id).copied().unwrap_or("") } else { "" }, "next": d.next_round(g, now), "farming": farm.is_some(), "channel": farm.and_then(|f| st.chans.get(&f.ch)).map_or("", |c| &c.name),
            "drops": drops, "camps": st.camp_views(g, now), "link": link.map_or("", |c| &c.link), "unlinked": link.is_some(), "waiting": waits(g), "end": camps.first().map_or(0, |c| c.end), "tracked": st.is_tracked(g), "queued": st.place(g)})
    };
    let auto = st.auto_queue(now);
    let queue: Vec<J> = s.queue.iter().map(entry).chain(auto.iter().map(|g| { let mut r = entry(g); r["auto"] = json!(true); r })).collect();
    let tracked: Vec<J> = s.tracked.iter().map(entry).collect();
    let current = d.cur.as_ref().map(|f| {
        let none = Chan::default();
        let c = st.chans.get(&f.ch).unwrap_or(&none);
        // the whole campaign of the game being watched: every drop with its picture and state, so the overview shows it too
        let camps: Vec<J> = st.camp_views(&f.game, now).into_iter().filter(|c| c["active"] == true).collect();
        let mut r = json!({"game": f.game.name, "art": art_of(&f.game), "channel": c.name, "login": c.login, "chImg": c.img, "since": f.started, "drop": "", "cur": 0, "req": 0, "gameId": f.game.id, "dropId": f.drop_id, "camps": camps});
        if let Some(x) = d.camps.values().filter(|_| !f.drop_id.is_empty()).find_map(|c| c.drop(&f.drop_id)) { (r["drop"], r["cur"], r["req"], r["img"]) = (json!(x.name), json!(x.cur), json!(x.req), json!(x.img)) }
        r
    });
    let (r, n) = (&s.discord, &s.notify);
    json!({
        "version": VERSION, "usage": usage, "statsOn": true, "app": APP, "closing": st.closing, "dataDir": e.dir.to_string_lossy(), "dataDefault": location::data_dir_in(&location::default_root()).to_string_lossy(), "dataCustom": !loc.root.is_empty(),
        "lang": i18n::current(), "update": st.upd.view(), "auth": {"state": st.auth_state, "login": st.auth.login, "note": st.auth_note, "mode": st.login_mode},
        "settings": {"homeLayout": s.home_layout, "ambient": s.ambient, "perf": s.perf, "titleColor": s.title_color, "pointsOn": s.points_on, "chatOn": s.chat_on, "dropsOn": s.drops_on, "autoClaim": s.auto_claim, "rotateMin": s.rotate_min, "stallMin": s.stall_min, "autostart": s.autostart, "openOnStart": s.open_on_start,
            "kickOn": s.kick_on, "kickMax": s.kick_max, "autoUpdate": s.auto_update, "stats": s.stats, "lang": s.lang, "rpcOn": r.on, "rpcDrop": r.drop, "rpcQueue": r.queue, "rpcTracked": r.tracked, "rpcPoints": r.points, "rpcBtn": r.button,
            "ntOn": n.on, "ntGame": n.hold_game, "ntSound": n.sound, "ntLink": n.link, "ntRemind": n.remind_min, "ntNew": n.new_drops, "ntUpdate": n.update},
        "notify": win::tray_ready(), "playing": quiet::current(), "rpc": {"state": st.rpc_state, "ready": true, "err": st.rpc_err},
        "points": {"channels": chans, "earned": earned, "claims": claims, "watching": watching}, "chat": {"state": st.chat_state, "joined": st.chat_joined}, "kick": kick,
        "drops": {"fetchedAt": d.fetched_at, "err": d.fetch_err, "games": games(st, now, &auto, &waits), "queue": queue, "tracked": tracked, "current": current, "waiting": st.waiting_view(&waiting), "hidden": st.waiting_view(&hidden), "refreshing": d.force},
        "log": log, "winGen": st.win_gen, "upSec": (now - e.started) / 1000,
    })
}

/// A click in the panel.
pub fn command(e: &Arc<Engine>, r: &J) -> J {
    let (login, name, img, on) = (text(&r["login"]), text(&r["name"]), text(&r["img"]), r["on"] == true);
    let order = || r["order"].as_array().into_iter().flatten().map(text).collect::<Vec<_>>();
    let game = || serde_json::from_value::<Game>(no_nulls(r["game"].clone())).unwrap_or_default();
    let later = |f: fn(&Arc<Engine>)| { let e = e.clone(); spawn(move || f(&e)) };
    let result = |s: &str| json!({"ok": true, "result": s});
    match r["op"].as_str().unwrap_or("") {
        "login" => e.start_login(false),
        "loginManual" => e.start_login(true),
        "cancelLogin" => e.cancel_login(),
        "token" => return result(e.submit_token(&login)),
        "logout" => e.logout(),
        "addChannel" => return result(e.add_channel(&login, &name, &img)),
        "removeChannel" => e.remove_channel(&login),
        "toggleChannel" => e.toggle_channel(&login, on),
        "reorderChannels" => e.reorder_channels(&order()),
        "kickLogin" => e.kick_login(),
        "kickLoginCancel" => e.kick_login_cancel(),
        "kickToken" => return result(e.kick_set_token(&login)),
        "kickLogout" => e.kick_logout(),
        "kickAdd" => return result(e.kick_add(&login, &name, &img)),
        "kickRemove" => e.kick_change(&login, None),
        "kickToggle" => e.kick_change(&login, Some(on)),
        "kickReorder" => e.kick_reorder(&order()),
        "queueToggle" => e.game_toggle(game(), false),
        "trackToggle" => e.game_toggle(game(), true),
        "queueReorder" => e.queue_reorder(&order()),
        "refresh" => {
            { let st = &mut *e.lock(); st.drops.force = true; st.drops.claim_fail.clear(); (st.next_online, st.next_balances) = (0, 0) } // asked for by hand: try the refused claims again too
            e.wake.ring()
        }
        "claimDrop" => return result(e.claim_now(&name)), // Drops → waiting: claim this one now
        "waitHide" => e.waiting_hide(&name, on), // a game (what waits in it now) or a single drop
        "waitMute" => e.waiting_mute(&name, on), // no more reminders of the drops of this game that wait now
        "settings" => {
            {
                let st = &mut *e.lock();
                for (k, v) in r["patch"].as_object().into_iter().flatten() {
                    if k == "autostart" { let on = v == true; match win::set_autostart(on) { Ok(()) => st.set.autostart = on, Err(x) => e.log.warn(say("L.autostart", &[&x])) } continue }
                    st.set.change(k, v);
                    match k.as_str() {
                        "dropsOn" => st.drops.next_pick = 0,
                        "autoClaim" => { st.drops.claim_fail.clear(); st.drops.force |= st.set.auto_claim }
                        "rotateMin" => st.rotate_start = 0,
                        "lang" => i18n::apply(&st.set.lang),
                        _ => {}
                    }
                }
                e.save_settings(st);
            }
            e.chat.ring();
            e.wake.ring()
        }
        "updateCheck" => later(|e| e.update_check(false)),
        "updateInstall" => later(|e| e.update_check(true)),
        "clearLog" => e.log.clear(),
        "quit" => if on { later(|e| { nap_ms(200); e.leave() }) } else { later(|e| e.quit_app()) }, // on: a newer version takes over, the windows stay and carry on with it
        "history" => return json!({"ok": true, "items": e.hist.view(), "watch": e.hist.watch_view()}),
        "reopenPanel" => later(reopen),
        "ntTest" => later(|e| e.notify("test", tr("ntf.testT"), tr("ntf.testB"), "")), // Settings → Notifications: show one now
        "openLink" => match SUPPORT.iter().find(|s| s.0 == name) { Some(s) => { win::open_url(s.1); return json!({"ok": true, "opened": true}) } None => return json!({"ok": false}) },
        "dataOpen" => win::open_folder(&e.dir),
        "dataPick" => { // the program's own folder is made inside the one picked
            let p = win::pick_folder(&tr("set.dataDir"), &e.dir.parent().map_or(String::new(), |p| p.to_string_lossy().into()));
            return if p.is_empty() { json!({"ok": false}) } else { json!({"ok": true, "path": p, "target": location::data_dir_in(p.as_ref()).to_string_lossy()}) };
        }
        "dataMove" => {
            if !env("DROPOMAT_DATA").is_empty() { return json!({"ok": false, "err": "bad"}) }
            let dir = match location::choose(&name, &e.dir) { Ok(d) => d, Err(x) => return json!({"ok": false, "err": x}) };
            e.log.info(say("L.dataMoving", &[&dir.display()]));
            later(|e| { nap_ms(400); if let Err(x) = e.restart("--moved") { e.log.err(say("L.dataMoveFail", &[&x])) } });
            return json!({"ok": true, "target": dir.to_string_lossy()});
        }
        _ => return json!({"ok": false}),
    }
    json!({"ok": true})
}
