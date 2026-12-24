//! The drops history: everything the account has received from Twitch drops, as Twitch's inventory lists it (also what was
//! claimed without Loorek), plus Loorek's own record of what it claimed and for which game. Twitch's inventory names no game,
//! so Loorek remembers, for every reward it has seen in an open campaign, which game and campaign it belongs to
//! (rewards.json); older rewards fall back to the site of the account link.
use crate::{campaign::{Campaign, Drop}, json::*, settings::Game, util::*};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::{collections::{BTreeMap, HashMap, HashSet}, path::{Path, PathBuf}, sync::Mutex};

const MIN30: i64 = 30 * 60_000;
struct Got { id: String, name: String, img: String, at: i64, count: i64, link: String }
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Info { game: Game, campaign: String, drop: String, req: i64 }
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Claim { #[serde(with = "stamp")] at: i64, drop: String, img: String, game: Game, campaign: String, benefits: Vec<String>, req: i64 }
/// How long Loorek watched for a game's drops, per day ("2026-11-29" → seconds).
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Watch { game: Game, days: BTreeMap<String, i64> }
/// A game's box art as Twitch's category search gave it ("" = not found; tried again after a few days).
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Art { art: String, #[serde(with = "stamp")] at: i64 }
#[derive(Default)]
struct Book { inv: Vec<Got>, rewards: BTreeMap<String, Info>, claims: Vec<Claim>, watch: BTreeMap<String, Watch>, arts: BTreeMap<String, Art>, saved: i64 }
pub struct History { dir: PathBuf, b: Mutex<Book> }

impl History {
    pub fn new(dir: &Path) -> History {
        fn get<T: DeserializeOwned + Default>(d: &Path, n: &str) -> T { read_json(&d.join(n)).unwrap_or_default() }
        History { dir: dir.into(), b: Mutex::new(Book { rewards: get(dir, "rewards.json"), claims: get(dir, "claims.json"), watch: get(dir, "watched.json"), arts: get(dir, "arts.json"), ..Default::default() }) }
    }
    fn write(&self, name: &str, v: &impl Serialize) { let _ = write_json(&self.dir.join(name), v); }
    /// The guessed games whose box art is not known yet.
    pub fn need_arts(&self) -> Vec<String> {
        let b = &*lock(&self.b);
        let known: HashSet<&str> = b.rewards.values().map(|r| &r.game).chain(b.claims.iter().map(|c| &c.game)).filter(|g| !g.art.is_empty()).map(|g| g.name.as_str()).collect();
        let (guess, mut out) = (Guess::new(b, &HashMap::new()), vec![]);
        for r in b.inv.iter().filter(|r| !b.rewards.contains_key(&r.id)) {
            let Some(g) = guess.game(b, r) else { continue };
            if g.name.is_empty() || known.contains(g.name.as_str()) || out.contains(&g.name) || b.arts.get(&g.name).is_some_and(|a| !a.art.is_empty() || now_ms() - a.at < 72 * 3_600_000) { continue }
            out.push(g.name);
        }
        out
    }
    pub fn set_art(&self, name: &str, art: String) {
        let b = &mut *lock(&self.b);
        b.arts.insert(name.into(), Art { art, at: now_ms() });
        self.write("arts.json", &b.arts)
    }
    /// Loorek watched for this game's drops for a while (saved at most once a minute).
    pub fn watched(&self, g: &Game, at: i64, sec: i64) {
        if g.name.is_empty() || sec <= 0 { return }
        let b = &mut *lock(&self.b);
        let w = b.watch.entry(g.name.clone()).or_default();
        if !g.art.is_empty() || w.game.name.is_empty() { w.game = g.clone() }
        let d = local_date(at);
        *w.days.entry(format!("{:04}-{:02}-{:02}", d[0], d[1], d[2])).or_default() += sec;
        if now_ms() - b.saved > 60_000 { b.saved = now_ms(); self.write("watched.json", &b.watch) }
    }
    pub fn save(&self) { let b = lock(&self.b); if !b.watch.is_empty() { self.write("watched.json", &b.watch) } }
    /// The time spent per game and day.
    pub fn watch_view(&self) -> J { J::Object(lock(&self.b).watch.iter().map(|(n, w)| (n.clone(), json!({"art": w.game.art, "days": w.days}))).collect()) }
    /// Twitch's list of rewards received, and the open campaigns to learn their games from.
    pub fn from_inventory(&self, items: &[J], camps: &BTreeMap<String, Campaign>) {
        let b = &mut *lock(&self.b);
        b.inv = items.iter().map(|r| Got { id: text(&r["id"]), name: text(&r["name"]), img: text(&r["imageURL"]), at: when(&r["lastAwardedAt"]), count: num(&r["totalCount"]), link: text(&r["requiredAccountLink"]) }).filter(|r| !r.id.is_empty() && r.at > 0).collect();
        let mut changed = false;
        for c in camps.values() { for d in &c.drops { for id in &d.benefits {
            if b.rewards.get(id).is_some_and(|o| o.game.name == c.game.name && o.campaign == c.name && o.req == d.req) { continue }
            b.rewards.insert(id.clone(), Info { game: c.game.clone(), campaign: c.name.clone(), drop: d.name.clone(), req: d.req });
            changed = true;
        } } }
        if changed { self.write("rewards.json", &b.rewards) }
    }
    /// Loorek has just claimed a drop.
    pub fn claimed(&self, c: &Campaign, d: &Drop, at: i64) {
        let b = &mut *lock(&self.b);
        b.claims.push(Claim { at, drop: d.name.clone(), img: d.img.clone(), game: c.game.clone(), campaign: c.name.clone(), benefits: d.benefits.clone(), req: d.req });
        let n = b.claims.len();
        if n > 2000 { b.claims.drain(..n - 2000); }
        self.write("claims.json", &b.claims)
    }
    /// The whole history, newest first.
    pub fn view(&self) -> Vec<J> {
        let b = &*lock(&self.b);
        let by: HashMap<&str, usize> = b.claims.iter().enumerate().flat_map(|(i, c)| c.benefits.iter().map(move |x| (x.as_str(), i))).collect();
        let (guess, mut used, mut out) = (Guess::new(b, &by), HashSet::new(), vec![]);
        for r in &b.inv {
            let (info, claim) = (b.rewards.get(&r.id), by.get(r.id.as_str()).copied());
            let mut x = json!({"name": r.name, "img": r.img, "at": r.at, "count": r.count, "site": site_of(&r.link)});
            if let Some(i) = info {
                (x["game"], x["art"], x["campaign"]) = (json!(i.game.name), json!(i.game.art), json!(i.campaign));
                if i.req > 0 { x["req"] = json!(i.req) }
            } else if claim.is_none() {
                match guess.game(b, r) { None => x["twitch"] = json!(true), // Twitch's own rewards (Prime, Audible, badges…)
                    Some(g) if !g.name.is_empty() => (x["game"], x["art"]) = (json!(g.name), json!(g.art)), _ => {} }
            }
            if let Some(i) = claim.filter(|i| (b.claims[*i].at - r.at).abs() < MIN30) {
                let c = &b.claims[i];
                x["loorek"] = json!(true);
                if c.req > 0 { x["req"] = json!(c.req) }
                used.insert(i);
                if info.is_none() { (x["game"], x["art"], x["campaign"]) = (json!(c.game.name), json!(c.game.art), json!(c.campaign)) }
            }
            out.push(x);
        }
        for (i, c) in b.claims.iter().enumerate() { // claimed by Loorek, but not (yet) in Twitch's list
            if used.contains(&i) || b.inv.iter().any(|r| r.at >= c.at - MIN30 && c.benefits.contains(&r.id)) { continue }
            out.push(json!({"name": c.drop, "img": c.img, "at": c.at, "count": 1, "game": c.game.name, "art": c.game.art, "campaign": c.campaign, "loorek": true, "req": c.req}));
        }
        out.sort_by_key(|x| -num(&x["at"]));
        out
    }
}
/// The site of the account link, shown when the game is not known ("ubi.com").
fn site_of(link: &str) -> String {
    let Some((_, rest)) = link.split_once("://") else { return String::new() };
    let h = rest.split(['/', '?', '#']).next().unwrap_or("").to_lowercase();
    let p: Vec<&str> = h.trim_start_matches("www.").split('.').collect();
    p[p.len().saturating_sub(2)..].join(".")
}

// Twitch's inventory names no game. For a reward never seen in an open campaign, the game is worked out in this order: the game
// written in the reward's own id ("…_CUSTOM_ID_cyberpunk_2077.209"); the game of the other rewards from the same publisher (the
// id starts with the publisher's number) or with the same account site, when they nearly all belong to one; or the usual game of
// the account site.
const SITES: [(&str, &str); 17] = [("gaijin.net", "War Thunder"), ("ubi.com", "Rainbow Six Siege"), ("marvelrivals.com", "Marvel Rivals"), ("seaofthieves.com", "Sea of Thieves"), ("facepunch.com", "Rust"), ("aniimo.com", "Aniimo"), ("cdprojektred.com", "Cyberpunk 2077"), ("embark-studios.com", "ARC Raiders"), ("ea.com", "Battlefield 6"),
    ("wardogs.com", "WARDOGS"), ("rockstargames.com", "GTA Online"), ("bungie.net", "Destiny 2"), ("riotgames.com", "VALORANT"), ("warframe.com", "Warframe"), ("pubg.com", "PUBG: BATTLEGROUNDS"), ("deltaforce.com", "Delta Force"), ("hoyoverse.com", "Genshin Impact")];
/// Words of an id naming an item rather than a game ("esportspack_2026_stage2").
const ITEMS: [&str; 13] = ["pack", "stage", "bundle", "esport", "skin", "charm", "drop", "reward", "week", "day", "season", "livery", "emote"];
const MARK: &str = "_CUSTOM_ID";
fn in_id(id: &str) -> Option<String> {
    let (_, s) = id.rsplit_once("_CUSTOM_ID_")?;
    let (s, n) = s.rsplit_once('.')?;
    let small = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit();
    let ok = !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()) && s.starts_with(|c: char| c.is_ascii_lowercase()) && s.split('_').all(|p| !p.is_empty() && p.bytes().all(small));
    let item = ITEMS.iter().any(|w| s.contains(w)) || s.match_indices("_s").any(|(i, _)| s[i + 2..].starts_with(|c: char| c.is_ascii_digit()));
    (ok && !item).then(|| match s {
        "the_witcher_3_wild_hunt" | "the_witcher_3_wild_hunt_remastered" => "The Witcher 3: Wild Hunt".into(),
        "cyberpunk_2077" | "cyberpunk_2077_phantom_liberty" => "Cyberpunk 2077".into(),
        _ => s.split('_').map(|w| w[..1].to_uppercase() + &w[1..]).collect::<Vec<_>>().join(" "),
    })
}
fn publisher(id: &str) -> &str { id.find(MARK).map_or("", |i| &id[..i]) }

/// What the rewards whose game is known teach about the rest.
type Tally = HashMap<String, BTreeMap<String, usize>>;
struct Guess { by_id: Tally, by_site: Tally, arts: HashMap<String, String> }
impl Guess {
    fn new(b: &Book, claimed: &HashMap<&str, usize>) -> Guess {
        let mut arts: HashMap<String, String> = HashMap::new(); // every game's box art known from the campaigns and claims seen so far
        for g in b.rewards.values().map(|r| &r.game).chain(b.claims.iter().map(|c| &c.game)) { if !g.art.is_empty() && !g.name.is_empty() { arts.entry(g.name.clone()).or_insert_with(|| g.art.clone()); } }
        let mut out = Guess { by_id: HashMap::new(), by_site: HashMap::new(), arts };
        for r in &b.inv {
            let name = b.rewards.get(&r.id).map(|i| i.game.name.clone()).or_else(|| claimed.get(r.id.as_str()).map(|i| b.claims[*i].game.name.clone())).or_else(|| in_id(&r.id)).unwrap_or_default();
            if name.is_empty() { continue }
            for (m, k) in [(&mut out.by_id, publisher(&r.id).to_string()), (&mut out.by_site, site_of(&r.link))] { if !k.is_empty() { *m.entry(k).or_default().entry(name.clone()).or_default() += 1 } }
        }
        out
    }
    /// None: one of Twitch's own rewards; an empty name: no idea.
    fn game(&self, b: &Book, r: &Got) -> Option<Game> {
        let site = site_of(&r.link);
        if matches!(site.as_str(), "twitch.tv" | "amazon.com" | "audible.com") { return None }
        let pick = |t: &Tally, k: &str| t.get(k).and_then(|t| { let all: usize = t.values().sum(); t.iter().max_by_key(|x| *x.1).filter(|x| x.1 * 3 >= all * 2) }).map(|x| x.0.clone()); // the game when (nearly) all of them are one
        let name = in_id(&r.id).or_else(|| pick(&self.by_id, publisher(&r.id))).or_else(|| pick(&self.by_site, &site)).or_else(|| SITES.iter().find(|s| s.0 == site).map(|s| s.1.into())).unwrap_or_default();
        if name.is_empty() { return Some(Game::default()) }
        let art = self.arts.get(&name).cloned().unwrap_or_else(|| match b.arts.get(&name) { Some(a) => a.art.clone(), None => format!("https://static-cdn.jtvnw.net/ttv-boxart/{}-144x192.jpg", escape(&name)) }); // until the search answers (a name Twitch does not know gets its "no art" picture)
        Some(Game { name, art, ..Default::default() })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn games_from_ids() {
        for (id, g) in [("12_CUSTOM_ID_cyberpunk_2077.209", Some("Cyberpunk 2077")), ("12_CUSTOM_ID_sea_of_thieves.1", Some("Sea Of Thieves")), ("12_CUSTOM_ID_esportspack_2026_stage2.1", None), ("12_CUSTOM_ID_game_s2.1", None), ("12_CUSTOM_ID_Game.1", None), ("abc", None)] { assert_eq!(in_id(id).as_deref(), g, "{id}") }
        assert_eq!(site_of("https://www.accounts.ubi.com/x?y"), "ubi.com");
        assert_eq!(site_of("x"), "");
    }
}
