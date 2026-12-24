//! What the user has chosen (loorek-settings.json) and the accounts (auth.json).
use crate::{i18n, json::*, util::*};
use serde::{Deserialize, Deserializer, Serialize};
use std::path::Path;

/// Go wrote empty lists as null.
fn some<'a, D: Deserializer<'a>, T: Deserialize<'a> + Default>(d: D) -> Result<T, D::Error> { Ok(Option::<T>::deserialize(d)?.unwrap_or_default()) }

#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Game { pub id: String, pub slug: String, pub name: String, pub art: String }
impl Game {
    pub fn same(&self, o: &Game) -> bool { if !self.id.is_empty() && !o.id.is_empty() { self.id == o.id } else { !self.slug.is_empty() && self.slug == o.slug } }
    pub fn read(g: &J) -> Game { Game { id: text(&g["id"]), slug: text(&g["slug"]), name: first([&text(&g["displayName"]), &text(&g["name"])]), art: box_art(&text(&g["boxArtURL"])) } }
}
/// The cover in the size the panel shows: "-{width}x{height}." and "-285x380." become "-144x192.".
pub fn box_art(u: &str) -> String {
    for (i, _) in u.match_indices('-').rev() {
        let rest = &u[i + 1..];
        let Some(dot) = rest.find('.') else { continue };
        let size = &rest[..dot];
        let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
        if size == "{width}x{height}" || size.split_once('x').is_some_and(|(a, b)| digits(a) && digits(b)) { return format!("{}-144x192{}", &u[..i], &rest[dot..]) }
    }
    u.into()
}
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ChanCfg {
    pub login: String,
    pub on: bool,
    // display name and avatar as last seen: shown before the first answer arrives
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub img: String,
}
/// What the user lets Discord show.
#[derive(Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Rpc {
    pub on: bool,
    pub drop: bool,    // the drop being farmed: game, reward, progress
    pub queue: bool,   // the drops queue
    pub tracked: bool, // the tracked games
    pub points: bool,  // the channels points are collected on
    pub button: bool,  // the link buttons
    #[serde(skip_serializing_if = "String::is_empty")]
    pub app_id: String, // not in the panel: only for trying another application
}
impl Default for Rpc { fn default() -> Rpc { Rpc { on: false, drop: true, queue: true, tracked: true, points: true, button: true, app_id: String::new() } } }
#[derive(Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Notify {
    pub on: bool,
    pub sound: bool,
    pub link: bool,      // a drop is earned but Loorek will not claim it by itself
    pub new_drops: bool, // a new campaign for a tracked game
    pub update: bool,    // a new version, or Loorek has just updated itself
    pub remind_min: i64, // remind of waiting drops every so many minutes, 0 = only once
    pub hold_game: bool, // while a game is being played they wait until it is closed
}
impl Default for Notify { fn default() -> Notify { Notify { on: true, sound: true, link: true, new_drops: true, update: true, remind_min: 30, hold_game: true } } }

#[derive(Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub home_layout: String, // the overview's tiles: order, width, hidden (JSON, the panel's own)
    pub ambient: String,     // themes and atmosphere (JSON, the panel's own)
    pub perf: String,        // the performance switches (JSON, the panel's own)
    pub title_color: String, // the colour ("r,g,b") the browser builds the window's title bar from
    pub lang: String,
    pub points_on: bool,
    pub chat_on: bool,
    pub drops_on: bool,
    pub auto_claim: bool,
    #[serde(skip_serializing_if = "Vec::is_empty", deserialize_with = "some")]
    pub hidden_drops: Vec<String>, // waiting drops the user put away
    #[serde(deserialize_with = "some")]
    pub channels: Vec<ChanCfg>,
    #[serde(deserialize_with = "some")]
    pub queue: Vec<Game>,
    #[serde(deserialize_with = "some")]
    pub tracked: Vec<Game>,
    pub rotate_min: i64,
    pub stall_min: i64,
    pub kick_on: bool,
    #[serde(deserialize_with = "some")]
    pub kick_channels: Vec<ChanCfg>,
    pub kick_max: i64,
    pub autostart: bool,
    pub open_on_start: bool,
    pub auto_update: bool,
    pub stats: bool, // anonymous statistics for the website (on unless switched off)
    pub stats_init: bool,
    pub discord: Rpc,
    pub notify: Notify,
}
impl Default for Settings {
    fn default() -> Settings {
        Settings { home_layout: String::new(), ambient: String::new(), perf: String::new(), title_color: String::new(), lang: "auto".into(), points_on: true, chat_on: true, drops_on: true, auto_claim: true, hidden_drops: vec![], channels: vec![], queue: vec![], tracked: vec![],
            rotate_min: 0, stall_min: 15, kick_on: true, kick_channels: vec![], kick_max: 2, autostart: false, open_on_start: true, auto_update: true, stats: false, stats_init: false, discord: Default::default(), notify: Default::default() }
    }
}
/// Orbek used the same settings.json when both programs sat in one folder, so Loorek has a file of its own; the old one is
/// taken over once, unless Orbek was the last to write it.
pub const FILE: &str = "loorek-settings.json";
impl Settings {
    pub fn load(dir: &Path) -> Settings {
        let own = read_value(&dir.join(FILE));
        let old = own.is_none();
        let v = own.or_else(|| read_value(&dir.join("settings.json")).filter(|m| m.is_object() && m["vencordDir"].is_null() && m["refreshMin"].is_null()));
        let taken = old && v.is_some();
        // one spoilt value must not cost the user all the others: they are taken one by one
        let mut s = Settings::default();
        let mut have = serde_json::to_value(&s).unwrap_or_default();
        for (k, v) in v.as_ref().and_then(J::as_object).into_iter().flatten().filter(|x| !x.1.is_null()) {
            let before = have.as_object_mut().and_then(|h| h.insert(k.clone(), v.clone()));
            match serde_json::from_value(have.clone()) { Ok(x) => s = x, Err(_) => match before { Some(b) => have[k] = b, None => { have.as_object_mut().map(|h| h.shift_remove(k)); } } }
        }
        if taken { s.save(dir) }
        if !std::mem::replace(&mut s.stats_init, true) { s.stats = true }
        if s.stall_min < 5 { s.stall_min = 15 }
        if s.lang.is_empty() { s.lang = "pl".into() }
        if !(1..=5).contains(&s.kick_max) { s.kick_max = 2 }
        s
    }
    pub fn save(&self, dir: &Path) { let _ = write_json(&dir.join(FILE), self); }
    /// One change from the panel ("autostart" and what follows a change are the server's).
    pub fn change(&mut self, k: &str, v: &J) {
        let on = yes(v);
        let (d, n) = (&mut self.discord, &mut self.notify);
        let short = |to: &mut String, max: usize| if let Some(s) = v.as_str().filter(|s| s.len() < max) { *to = s.into() };
        match k {
            "homeLayout" => short(&mut self.home_layout, 4000),
            "ambient" => short(&mut self.ambient, 2000),
            "perf" => short(&mut self.perf, 1000),
            "titleColor" => if v.as_str().is_some_and(rgb) { self.title_color = text(v) },
            "pointsOn" => self.points_on = on,
            "chatOn" => self.chat_on = on,
            "dropsOn" => self.drops_on = on,
            "autoClaim" => self.auto_claim = on,
            "kickOn" => self.kick_on = on,
            "kickMax" => self.kick_max = num(v).clamp(1, 5),
            "openOnStart" => self.open_on_start = on,
            "rpcOn" => d.on = on,
            "rpcDrop" => d.drop = on,
            "rpcQueue" => d.queue = on,
            "rpcTracked" => d.tracked = on,
            "rpcPoints" => d.points = on,
            "rpcBtn" => d.button = on,
            "ntOn" => n.on = on,
            "ntGame" => n.hold_game = on,
            "ntSound" => n.sound = on,
            "ntLink" => n.link = on,
            "ntRemind" => n.remind_min = num(v).clamp(0, 1440),
            "ntNew" => n.new_drops = on,
            "ntUpdate" => n.update = on,
            "autoUpdate" => self.auto_update = on,
            "stats" => self.stats = on,
            "lang" => { let l = text(v); self.lang = if i18n::CODES.contains(&l.as_str()) { l } else { "auto".into() } }
            "rotateMin" => self.rotate_min = num(v).clamp(0, 720),
            "stallMin" => self.stall_min = num(v).clamp(5, 120),
            _ => {}
        }
    }
}
/// "96,205,255"
pub fn rgb(s: &str) -> bool { let p: Vec<_> = s.split(',').collect(); p.len() == 3 && p.iter().all(|x| (1..=3).contains(&x.len()) && x.bytes().all(|b| b.is_ascii_digit())) }

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Auth {
    pub token: String,
    pub user_id: String,
    pub login: String,
    pub device_id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub kick_token: String,
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn covers() {
        for u in ["https://x/ttv-boxart/12-ab_IGDB-{width}x{height}.jpg", "https://x/ttv-boxart/12-ab_IGDB-285x380.jpg"] { assert_eq!(box_art(u), "https://x/ttv-boxart/12-ab_IGDB-144x192.jpg") }
        assert_eq!(box_art("https://x/a-b.jpg"), "https://x/a-b.jpg");
        assert!(rgb("1,22,255") && !rgb("1,22") && !rgb("1,22,2555") && !rgb("a,1,2"));
    }
    #[test]
    fn old_files() {
        let d = std::env::temp_dir().join(format!("loorek-set-{}", rand_hex(8)));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("settings.json"), r#"{"channels":[{"login":"a","on":true}],"queue":null,"kickMax":"x","notify":{"on":false},"stallMin":2}"#).unwrap();
        let s = Settings::load(&d);
        assert!(s.channels.len() == 1 && s.queue.is_empty() && s.kick_max == 2 && !s.notify.on && s.notify.remind_min == 30 && s.stall_min == 15 && s.stats && d.join(FILE).exists());
        std::fs::remove_file(d.join(FILE)).unwrap();
        std::fs::write(d.join("settings.json"), r#"{"vencordDir":"x","channels":[{"login":"a"}]}"#).unwrap(); // Orbek's
        assert!(Settings::load(&d).channels.is_empty() && !d.join(FILE).exists());
        std::fs::remove_dir_all(d).unwrap();
    }
}
