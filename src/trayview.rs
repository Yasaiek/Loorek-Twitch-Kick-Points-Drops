//! What the tray window (traywin.rs) shows, collected in one go so that drawing never waits for a lock.
use crate::{engine::*, i18n::tr, notify::with, usage, util::*};

#[derive(Default)]
pub struct Row { pub name: String, pub game: String, pub kick: bool, pub points: i64, pub known: bool, pub earned: i64 }
#[derive(Default)]
pub struct Model {
    pub active: bool, // signed in and watching something
    pub points: bool,
    pub drops: bool,
    pub kick: bool,
    pub signed: bool,
    pub user: String,
    pub notify: bool,
    pub waiting: usize,
    pub waiting_games: String,
    // the drop being earned
    pub game: String,
    pub channel: String,
    pub drop: String,
    pub art: String,
    pub img: String,
    pub cur: i64,
    pub req: i64,
    pub end: i64,
    pub next: String,
    pub chans: Vec<Row>,
    pub tw_earned: i64,
    pub kick_earned: i64,
    pub up: i64, // ms
    pub cpu: String,
    pub ram: f64,
    pub upd_state: &'static str,
    pub upd_latest: String,
}
/// Lists up to n names and says how many more there are.
fn join_short(names: &[String], n: usize) -> String { if names.len() > n { format!("{} +{}", names[..n].join(", "), names.len() - n) } else { names.join(", ") } }
/// The line under the program's name in the tray menu, and whether something is being watched.
pub fn state(st: &State) -> (String, bool) {
    if st.auth_state != "ok" { return (tr("notSigned"), false) }
    let names: Vec<&str> = st.watched().map(|c| c.name.as_str()).collect();
    if names.is_empty() { return (tr("status.wait"), false) }
    let l = format!("{} {}", tr("status.watching"), names.join(", "));
    (if l.chars().count() > 70 { l.chars().take(69).chain(['…']).collect() } else { l }, true)
}
pub fn model(e: &Engine) -> Model {
    let now = now_ms();
    let (cpu, ram) = usage::brief();
    let st = &mut *e.lock();
    let kick = st.kick_view();
    let st = &*st;
    let (s, d) = (&st.set, &st.drops);
    let active = state(st).1;
    let mut m = Model { active, points: s.points_on, drops: s.drops_on, kick: s.kick_on, signed: st.auth_state == "ok", user: st.auth.login.clone(), notify: s.notify.on, up: now - e.started, cpu, ram, upd_state: st.upd.state, upd_latest: st.upd.latest().into(), kick_earned: num(&kick["earned"]), ..Default::default() };
    m.tw_earned = s.channels.iter().filter_map(|c| st.chans.get(st.listed.get(&c.login)?)).map(|c| c.earned).sum();
    if !m.signed { return m }
    let waiting = st.waiting(now).0;
    let mut games: Vec<String> = waiting.iter().map(|w| w.c.game.name.clone()).collect();
    games.dedup();
    (m.waiting, m.waiting_games) = (waiting.len(), join_short(&games, 2));
    if let Some(f) = &d.cur {
        m.game = f.game.name.clone();
        m.channel = st.chans.get(&f.ch).map_or(String::new(), |c| c.name.clone());
        m.art = if f.game.art.is_empty() { d.camps.values().find(|c| c.game.same(&f.game)).map_or(String::new(), |c| c.game.art.clone()) } else { f.game.art.clone() };
        if let Some((c, x)) = d.camps.values().filter(|_| !f.drop_id.is_empty()).find_map(|c| Some((c, c.drop(&f.drop_id)?))) { (m.drop, m.img, m.cur, m.req, m.end) = (x.name.clone(), x.img.clone(), x.cur.min(x.req), x.req, c.end) }
    }
    if s.drops_on {
        let next: Vec<String> = s.queue.iter().cloned().chain(st.auto_queue(now)).filter(|g| d.status(g, now) == "ready" && !d.cur.as_ref().is_some_and(|f| f.game.same(g))).map(|g| g.name).collect();
        m.next = join_short(&next, 3);
    }
    let farm = d.cur.as_ref().map(|f| f.ch); // shown with the drop
    m.chans = st.slots.iter().filter(|i| Some(**i) != farm).filter_map(|i| st.chans.get(i)).map(|c| Row { name: c.name.clone(), game: c.game.clone(), kick: false, points: c.balance, known: c.known, earned: c.earned }).collect();
    m.chans.extend(kick["channels"].as_array().into_iter().flatten().filter(|c| c["watching"] == true).map(|c| Row { name: text(&c["name"]), game: text(&c["game"]), kick: true, points: num(&c["balance"]), known: c["balKnown"] == true, earned: num(&c["earned"]) }));
    m
}
/// A length of time the way the panel writes it.
pub fn dur(ms: i64) -> String { let m = ms / MIN; if m >= 60 { with(tr("dur.hm"), &[("h", &(m / 60)), ("m", &(m % 60))]) } else { with(tr("dur.m"), &[("m", &m)]) } }
/// 48210 as "48 210".
pub fn group(n: i64) -> String {
    let d = n.unsigned_abs().to_string();
    let mut s = String::from(if n < 0 { "-" } else { "" });
    for (i, c) in d.chars().enumerate() { if i > 0 && (d.len() - i) % 3 == 0 { s.push('\u{a0}') } s.push(c) }
    s
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn texts() {
        assert!(group(48210) == "48\u{a0}210" && group(-1234567) == "-1\u{a0}234\u{a0}567" && group(12) == "12");
        let l: Vec<String> = ["a", "b", "c"].map(String::from).into();
        assert!(join_short(&l, 2) == "a, b +1" && join_short(&l[..1], 2) == "a");
    }
}
