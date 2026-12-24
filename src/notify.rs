//! Windows notifications: a drop that waits to be claimed (and reminders of it), new drops of a tracked game, and updates. Each
//! can be switched off in Settings → Notifications; the sound is Loorek's own short chime. While a game is being played they
//! wait, and are shown once it is closed (quiet.rs).
use crate::{drops::{Wait, INVENTORY}, engine::*, i18n::tr, json::stamp, quiet, util::*, win};
use serde::{Deserialize, Serialize};
use std::{collections::{BTreeSet, HashSet}, sync::Arc};

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Msg { kind: String, title: String, body: String, #[serde(skip_serializing_if = "String::is_empty")] url: String }
/// notify.json remembers which campaigns were already seen and which drops were already announced, so a restart does not
/// repeat them.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Notes {
    seen: BTreeSet<String>,
    told: BTreeSet<String>,
    pub muted: BTreeSet<String>, // waiting drops the user does not want to be reminded of
    #[serde(with = "stamp")]
    remind: i64, // when the last reminder (or the first notice) was shown
    held: Vec<Msg>, // kept until the game being played is closed
    after: bool,    // the same for waiting drops: say what still waits then
    #[serde(skip)]
    seeded: bool, // the campaigns were read once since the feature exists: only later ones are new
    #[serde(skip)]
    asked: i64, // when a fresh reading was last asked for because a reminder is due
}
impl Notes {
    pub fn load(dir: &std::path::Path) -> Notes { read_json::<Notes>(&dir.join("notify.json")).map_or_else(Notes::default, |n| Notes { seeded: true, ..n }) }
    fn hold(&mut self, m: Msg) {
        if m.kind == "link" { self.after = true; return } // not word for word: by then some may be claimed, so what still waits is looked up again
        self.held.retain(|h| h.title != m.title && !(m.kind == "update" && h.kind == "update"));
        self.held.push(m);
        if self.held.len() > 5 { self.held.remove(0); }
    }
}
/// Puts values into a translated text: with("{game} …", &[("game", "Rust")]).
pub fn with(s: String, kv: &[(&str, &dyn std::fmt::Display)]) -> String { kv.iter().fold(s, |s, (k, v)| s.replace(&format!("{{{k}}}"), &v.to_string())) }
/// Says what is waiting, in one notification: a single drop by its name, more of them by number.
fn wait_text(items: &[&Wait]) -> String {
    if let [w] = items { return with(tr("ntf.waitB"), &[("drop", &w.d.name), ("game", &w.c.game.name)]) }
    let (mut ids, mut games) = (HashSet::new(), vec![]);
    for w in items { if ids.insert(&w.c.game.id) { games.push(w.c.game.name.as_str()) } }
    with(tr("ntf.waitMany"), &[("n", &items.len()), ("games", &format!("{}{}", games[..games.len().min(3)].join(", "), if games.len() > 3 { "…" } else { "" }))])
}
impl State {
    /// A reminder of the waiting drops should be shown now.
    fn remind_due(&self, items: &[Wait], now: i64) -> bool {
        let n = &self.set.notify;
        n.on && n.link && n.remind_min > 0 && quiet::current().is_empty() && now - self.notes.remind >= iv(n.remind_min * MIN) && items.iter().any(|w| !self.notes.muted.contains(&w.d.id))
    }
}
impl Engine {
    pub fn save_notes(&self, n: &Notes) { let _ = write_json(&self.dir.join("notify.json"), n); }
    /// Shows a notification of a kind (link, new, update, test) if the settings allow it. url: opened when it is clicked;
    /// empty = the panel.
    pub fn notify(&self, kind: &str, title: String, body: String, url: &str) {
        let n = self.lock().set.notify.clone();
        if !win::tray_ready() || !n.on || match kind { "link" => !n.link, "new" => !n.new_drops, "update" => !n.update, _ => false } { return }
        if kind != "test" && !self.check_game(now_ms()).is_empty() {
            let st = &mut *self.lock();
            st.notes.hold(Msg { kind: kind.into(), title, body, url: url.into() });
            return self.save_notes(&st.notes);
        }
        win::toast(&title, &body, n.sound, url)
    }
    fn show_all(&self, l: Vec<Msg>, pause: i64) { for (i, m) in l.into_iter().enumerate() { if i > 0 { nap_ms(pause as u64) } self.notify(&m.kind, m.title, m.body, &m.url) } } // one after another, not on top of each other
    /// Asks for a fresh reading of the account when a reminder is due, so that nobody is reminded of a drop that has been
    /// claimed on Twitch meanwhile. The reminder itself follows the reading (notify_drops).
    pub fn remind_step(&self, now: i64) {
        if !win::tray_ready() { return }
        let st = &mut *self.lock();
        if st.drops.fetched_at > 0 && now - st.notes.asked >= iv(2 * MIN) && st.remind_due(&st.waiting(now).0, now) { (st.notes.asked, st.drops.force) = (now, true) }
    }
    pub fn notify_soon(self: &Arc<Self>, now: i64) { let e = self.clone(); spawn(move || e.notify_drops(now)) }
    /// Looks at the campaigns after they were read: drops that wait to be claimed by hand, and campaigns not seen before for
    /// tracked games.
    fn notify_drops(&self, now: i64) {
        let mut out: Vec<Msg> = vec![];
        let msg = |kind: &str, title: String, body: String, url: &str| Msg { kind: kind.into(), title, body, url: url.into() };
        {
            let mut guard = self.lock();
            let mut notes = std::mem::take(&mut guard.notes);
            let mut changed = false;
            // earned, but Loorek will not claim it: said once when it happens, then every so often until it is claimed
            if win::tray_ready() { // (right after the start the tray may not be ready to show it)
                guard.notes.remind = notes.remind;
                guard.notes.muted.clone_from(&notes.muted);
                let waiting = guard.waiting(now).0;
                let fresh: Vec<&Wait> = waiting.iter().filter(|w| !notes.told.contains(&w.d.id)).collect();
                let due: Vec<&Wait> = waiting.iter().filter(|w| !notes.muted.contains(&w.d.id)).collect();
                match fresh[..] {
                    [w] if w.why == "link" && !w.c.link.is_empty() => out.push(msg("link", tr("ntf.linkT"), with(tr("ntf.linkB"), &[("drop", &w.d.name), ("game", &w.c.game.name)]), &w.c.link)),
                    [_, ..] => out.push(msg("link", tr("ntf.linkT"), wait_text(&fresh), INVENTORY)),
                    _ if guard.remind_due(&waiting, now) || notes.after && !due.is_empty() && quiet::current().is_empty() => out.push(msg("link", tr("ntf.waitT"), wait_text(&due), INVENTORY)),
                    _ => {}
                }
                notes.told.extend(fresh.iter().map(|w| w.d.id.clone()));
            }
            if !out.is_empty() { (notes.remind, changed) = (now, true) }
            if notes.after && quiet::current().is_empty() { (notes.after, changed) = (false, true) } // said just now, or nothing waits any more
            // new campaigns of tracked games, one notification per game
            let st = &mut *guard;
            let mut fresh: Vec<(&str, &str, Vec<_>)> = vec![];
            for (id, c) in &st.drops.camps {
                if !notes.seen.insert(id.clone()) { continue }
                changed = true;
                if !notes.seeded || now >= c.end || !c.timed() { continue }
                let Some(t) = st.set.tracked.iter().find(|t| t.same(&c.game) || c.cats.iter().any(|g| t.same(g))) else { continue };
                match fresh.iter_mut().find(|f| f.0 == t.id) { Some(f) => f.2.push(c), None => fresh.push((&t.id, &t.name, vec![c])) }
            }
            for (_, game, camps) in fresh {
                let names: Vec<&str> = camps.iter().flat_map(|c| &c.drops).filter(|d| d.req > 0).take(3).map(|d| d.name.as_str()).collect();
                out.push(msg("new", with(tr("ntf.newT"), &[("game", &game)]), format!("{} · {}", camps[0].name, names.join(", ")), ""));
            }
            // forget what is gone, so the file does not grow forever
            let n = (notes.seen.len(), notes.told.len(), notes.muted.len());
            let live: HashSet<&str> = st.drops.camps.values().flat_map(|c| &c.drops).map(|d| d.id.as_str()).collect();
            notes.seen.retain(|id| st.drops.camps.contains_key(id));
            for s in [&mut notes.told, &mut notes.muted] { s.retain(|id| live.contains(id.as_str())) }
            changed |= n != (notes.seen.len(), notes.told.len(), notes.muted.len());
            let h = st.set.hidden_drops.len();
            if h > 0 && !live.is_empty() { st.set.hidden_drops.retain(|id| live.contains(id.as_str())); if st.set.hidden_drops.len() != h { self.save_settings(st) } }
            notes.seeded = true;
            if changed { self.save_notes(&notes) }
            st.notes = notes;
        }
        self.show_all(out, 1500)
    }
    /// Shows what was kept, once no game is running.
    pub fn release_held(&self, now: i64) {
        if !win::tray_ready() { return }
        let l = {
            let st = &mut *self.lock();
            if st.notes.after && st.drops.fetched_at > 0 && now - st.notes.asked >= iv(2 * MIN) { (st.notes.asked, st.drops.force) = (now, true) } // notify_drops says it after this reading
            let l = std::mem::take(&mut st.notes.held);
            if !l.is_empty() { self.save_notes(&st.notes) }
            l
        };
        self.show_all(l, iv(6 * SEC))
    }
}
