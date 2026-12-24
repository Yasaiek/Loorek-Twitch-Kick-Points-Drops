//! Suggestions shown while the user types a channel or a game: the panel asks, this file answers from Twitch's and Kick's own
//! searches. Answers are kept for a minute, so typing does not flood them.
use crate::{engine::*, json::*, kick, settings::Game, twitch::{endpoints, Fail}, util::*};
use std::{collections::HashMap, sync::{atomic::{AtomicBool, Ordering::SeqCst}, Mutex}};

const USERS: &str = "query($q:String!){searchUsers(userQuery:$q,first:8){edges{node{id login displayName profileImageURL(width:70) stream{id} followers{totalCount}}}}}";
const GAMES: &str = "query($q:String!){searchCategories(query:$q,first:8){edges{node{id name displayName slug boxArtURL(width:144,height:192)}}}}";
static SEEN: Mutex<Option<HashMap<String, (i64, Vec<J>)>>> = Mutex::new(None);

impl Engine {
    pub fn search(&self, kind: &str, q: &str) -> Result<Vec<J>, String> {
        let q: String = q.trim().chars().take(50).collect();
        if q.chars().count() < 2 { return Ok(vec![]) }
        let key = format!("{kind}\0{}", q.to_lowercase());
        if let Some((_, v)) = lock(&SEEN).as_ref().and_then(|m| m.get(&key)).filter(|h| now_ms() - h.0 < MIN) { return Ok(v.clone()) }
        let twitch = |x: Fail| { if matches!(x, Fail::Auth) { self.auth_lost() } x.to_string() };
        let got = match kind {
            "twitch" => self.c.query(USERS, json!({"q": q})).map_err(twitch).map(|d| list(&d["searchUsers"]["edges"]).iter().map(|e| &e["node"]).filter(|n| !text(&n["login"]).is_empty())
                .map(|n| json!({"login": n["login"], "name": first([&text(&n["displayName"]), &text(&n["login"])]), "img": text(&n["profileImageURL"]), "live": !n["stream"].is_null(), "followers": num(&n["followers"]["totalCount"])})).collect()),
            "game" => self.c.query(GAMES, json!({"q": q})).map_err(twitch).map(|d| list(&d["searchCategories"]["edges"]).iter().map(|e| Game::read(&e["node"])).filter(|g| !g.id.is_empty()).map(|g| json!(g)).collect()),
            "kick" => self.search_kick(&q),
            _ => Err("search: unknown kind".into()),
        };
        match got {
            Err(x) => { self.log.debug(format!("search {kind}: {x}")); Err(x) }
            Ok(v) => { let m = &mut *lock(&SEEN); let m = m.get_or_insert_default(); if m.len() > 300 { m.clear() } m.insert(key, (now_ms(), v.clone())); Ok(v) }
        }
    }
    fn search_kick(&self, q: &str) -> Result<Vec<J>, String> {
        let token = self.lock().auth.kick_token.clone();
        // never let a stuck Kick connection hold the panel's request for longer than a few seconds
        let (tx, rx) = std::sync::mpsc::channel();
        let url = format!("{}/api/search?searched_word={}", endpoints().kick, escape(q));
        spawn(move || { let _ = tx.send(kick::get(&url, &[], &token)); });
        let v = match rx.recv_timeout(std::time::Duration::from_secs(10)) {
            Err(_) => return Err("kick search: no answer".into()),
            Ok(Err(x)) => return Err(match x { kick::Bad::Auth => "kick: session not accepted".into(), kick::Bad::Blocked => "kick: request refused (403)".into(), kick::Bad::Other(x) => x }),
            Ok(Ok((s, _))) if s != 200 => return Err("kick search: unexpected answer".into()),
            Ok(Ok((_, v))) => v,
        };
        Ok(list(&v["channels"]).iter().filter(|c| !text(&c["slug"]).is_empty() && !yes(&c["is_banned"])).take(8).map(|c| {
            let u = &c["user"];
            json!({"login": c["slug"], "name": first([&text(&u["username"]), &text(&c["slug"])]), "img": first([&text(&u["profilePic"]), &text(&u["profile_pic"])]), "live": yes(&c["isLive"]) || yes(&c["is_live"]), "followers": num(&c["followers_count"]).max(num(&c["followersCount"]))})
        }).collect())
    }
    /// Looks up the box art of the games History guessed from the reward sites and ids, with Twitch's category search ("Rainbow
    /// Six Siege" is "Tom Clancy's Rainbow Six Siege" there). Runs after an inventory read, a few names at a time; what is found
    /// is kept in arts.json.
    pub fn fill_arts(&self) {
        static BUSY: AtomicBool = AtomicBool::new(false);
        if BUSY.swap(true, SeqCst) { return }
        for n in self.hist.need_arts().into_iter().take(12) {
            let data = match self.c.query(GAMES, json!({"q": n})) { Ok(v) => v, Err(x) => { self.log.debug(format!("box art {n:?}: {x}")); break } };
            let found: Vec<(Vec<String>, String)> = list(&data["searchCategories"]["edges"]).iter().filter_map(|e| { let g = Game::read(&e["node"]); (!g.art.is_empty()).then(|| (vec![plain(&g.name), plain(&text(&e["node"]["name"]))], g.art)) }).collect();
            let want = plain(&n);
            let hit = found.iter().find(|(names, _)| names[0] == want || names[0].starts_with(&format!("{want} ")) || names[1].starts_with(&want));
            let hit = hit.or(found.first().filter(|_| n.split_whitespace().count() > 1)); // a several-word name: the first answer is nearly always it
            self.hist.set_art(&n, hit.map_or(String::new(), |h| h.1.clone()));
            nap_ms(400);
        }
        BUSY.store(false, SeqCst)
    }
}
fn plain(s: &str) -> String {
    let s = s.to_lowercase();
    let s = s.trim_start_matches("tom clancy's ").trim_start_matches("tom clancy’s ");
    s.split(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit())).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}
