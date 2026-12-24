//! Drop campaigns and Twitch's own reward campaigns: read from Twitch's answers into one shape.
use crate::{json::*, settings::Game, util::*};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Default, Debug)]
pub struct Drop {
    pub id: String,
    pub name: String,
    pub req: i64, // minutes of watching
    pub cur: i64,
    pub claimed: bool,
    pub has_self: bool,
    pub claim_id: String,
    pub pre: Vec<String>,
    pub benefits: Vec<String>,
    pub img: String,
    pub start: i64,
    pub end: i64,
    // reward campaigns only:
    pub day: i64,    // which round of a repeating (daily) group this is, 0 = does not repeat
    pub later: bool, // a later stage, opens after the stages already started
    pub days: i64,   // how many days in all (0 = Twitch does not say)
    pub done: i64,   // days already collected
    pub until: i64,  // today's round has to be finished by then
    pub next: i64,   // this round is done, the next one opens then
    pub part: String, // joined from several parts: the part (Twitch's campaign id) it belongs to
}
#[derive(Clone, Default, Debug)]
pub struct Named { pub id: String, pub login: String, pub name: String }
#[derive(Clone, Default, Debug)]
pub struct Campaign {
    pub id: String,
    pub name: String,
    pub game: Game,
    pub start: i64,
    pub end: i64,
    pub linked: bool,
    pub link: String,
    pub channels: Vec<Named>,
    pub drops: Vec<Drop>,
    pub quest: bool,      // one of Twitch's own reward campaigns
    pub cats: Vec<Game>,  // reward campaigns that count in several categories: all of them (game is then the campaign itself)
    pub parts: Vec<String>, // reward campaigns joined from several parts: Twitch's ids of the parts
}
impl Drop { pub fn finished(&self) -> bool { self.claimed || (self.req > 0 && self.cur >= self.req) } }
impl Campaign {
    pub fn active(&self, now: i64) -> bool { now >= self.start && now < self.end }
    pub fn drop(&self, id: &str) -> Option<&Drop> { self.drops.iter().find(|d| d.id == id) }
    pub fn timed(&self) -> bool { self.drops.iter().any(|d| d.req > 0) }
    /// The drops that can make progress right now. A campaign whose game account is not linked is watched too: Twitch keeps
    /// the progress, and the reward waits in the inventory until the account is linked. If Twitch does not count it at all,
    /// the stall rule leaves the game alone for a few hours.
    pub fn earnable(&self, now: i64) -> impl Iterator<Item = &Drop> {
        let on = self.active(now);
        self.drops.iter().filter(move |d| on && d.req > 0 && !d.finished() && !d.later && (d.start == 0 || now >= d.start) && (d.end == 0 || now < d.end)
            && d.pre.iter().all(|p| self.drop(p).is_none_or(|x| x.claimed)))
    }
    /// Waits for the game account to be linked: has timed rewards still to be claimed.
    pub fn unlinked(&self) -> bool { !self.linked && !self.quest && self.drops.iter().any(|d| d.req > 0 && !d.claimed) }
}
fn dashed(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() { if c.is_alphanumeric() || c == '_' { o.push(c) } else if !o.ends_with('-') || o.is_empty() { o.push('-') } }
    o
}
pub fn guess_slug(name: &str) -> String { dashed(&name.to_lowercase().replace('\'', "")).trim_matches('-').into() }
/// Keeps an account link only when it leads somewhere: campaigns without one carry Twitch's front page.
pub fn link_page(raw: &str) -> String {
    let Some((scheme, rest)) = raw.trim().split_once("://") else { return String::new() };
    let rest = rest.split(['?', '#']).next().unwrap_or("");
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = host.to_lowercase();
    if host.is_empty() || !matches!(scheme.to_lowercase().as_str(), "https" | "http") || host.trim_start_matches("www.") == "twitch.tv" && path.trim_matches('/').is_empty() { String::new() } else { raw.into() }
}
fn cover(id: &str) -> String { format!("https://static-cdn.jtvnw.net/ttv-boxart/{id}-144x192.jpg") } // Twitch serves covers by game id as well

/// Joins what the inventory (progress), the campaign details (channels, rewards) and the campaign list (the only one that
/// always carries the game cover) say. claimed: rewards the account has received, and when.
pub fn build(inv: &J, det: &J, listed: &J, claimed: &HashMap<String, i64>) -> Option<Campaign> {
    let pick = |k: &str| if inv[k].is_null() { &det[k] } else { &inv[k] };
    if pick("game").is_null() { return None }
    let mut c = Campaign { id: text(pick("id")), name: text(pick("name")), start: when(pick("startAt")), end: when(pick("endAt")), link: link_page(&text(pick("accountLinkURL"))), game: Game::read(pick("game")), ..Default::default() };
    let full = Game::read(&det["game"]); // the details carry the fuller game record
    let g = &mut c.game;
    if g.slug.is_empty() { g.slug = full.slug }
    g.art = first([&g.art, &full.art, &Game::read(&listed["game"]).art, &if g.id.is_empty() { String::new() } else { cover(&g.id) }]);
    c.linked = yes(&pick("self")["isAccountConnected"]);
    let allow = pick("allow");
    if allow["isEnabled"].is_null() || yes(&allow["isEnabled"]) {
        c.channels = list(&allow["channels"]).iter().map(|x| Named { id: text(&x["id"]), login: text(&x["name"]).to_lowercase(), name: text(&x["displayName"]) }).collect();
    }
    let det_drops = list(&det["timeBasedDrops"]);
    let raw = Some(list(&inv["timeBasedDrops"])).filter(|l| !l.is_empty()).unwrap_or(det_drops);
    for r in raw {
        let id = text(&r["id"]);
        let other = det_drops.iter().find(|d| text(&d["id"]) == id).unwrap_or(&J::Null);
        let get = |k: &str| if r[k].is_null() { &other[k] } else { &r[k] };
        let mut d = Drop { name: text(get("name")), req: num(get("requiredMinutesWatched")), start: when(get("startAt")), end: when(get("endAt")), id, ..Default::default() };
        d.pre = list(get("preconditionDrops")).iter().map(|p| text(&p["id"])).collect();
        for e in Some(list(&r["benefitEdges"])).filter(|l| !l.is_empty()).unwrap_or(list(&other["benefitEdges"])) {
            let b = &e["benefit"];
            let id = text(&b["id"]);
            if !id.is_empty() { d.benefits.push(id) }
            if d.img.is_empty() { d.img = text(&b["imageAssetURL"]) }
            if d.name.is_empty() { d.name = text(&b["name"]) }
        }
        let own = &r["self"];
        if !own.is_null() {
            (d.has_self, d.cur, d.claimed, d.claim_id) = (true, num(&own["currentMinutesWatched"]), yes(&own["isClaimed"]), text(&own["dropInstanceID"]));
        } else { // no progress record: a reward awarded while this drop was open means it has been claimed
            let at: Vec<i64> = d.benefits.iter().filter_map(|b| claimed.get(b).copied()).collect();
            d.claimed = !at.is_empty() && at.iter().all(|t| *t >= d.start && *t < d.end);
        }
        if d.claimed && d.cur < d.req { d.cur = d.req }
        c.drops.push(d);
    }
    Some(c)
}

// ---- Twitch's own reward campaigns: daily chests, badge and emote collections. They are not in the list of drop campaigns:
// Twitch keeps them apart, with groups of rewards instead of drops. A group asks for a number of watched minutes in given
// categories, and a daily one opens again the next day. Here each becomes an ordinary campaign, with one drop per group that
// can be earned by watching, so the queue, tracking and farming treat it like any other.
pub const Q_QUESTS: &str = "query LoorekQuests { rewardCampaignsAvailableToUser { id name brand startsAt endsAt summary externalURL aboutURL isSitewide game { id displayName slug boxArtURL } image { image1xURL } rewardGroups { id unlockRequirements { minuteWatchedGoal subsGoal turboSubsGoal eventTriggerGoal } categories { id displayName slug boxArtURL } rewards { id name thumbnailImage { image1xURL } } } rewards { id name thumbnailImage { image1xURL } bannerImage { image1xURL } } } }";
pub const Q_PROGRESS: &str = "query LoorekQuestProgress { currentUser { inventory { viewerRewardDropCampaignsInProgress { id description status rewardGroups { id name self { status currentMinutesWatched currentSubs grantCount nextEligibleAt currentWindow { expiresAt } } rewards { id name dropDetail { badge { setID version title imageURL } } } } } completedRewardCampaigns { id } } } }";

#[derive(Default)]
struct Progress { camp: String, name: String, status: String, cur: i64, grants: i64, next: i64, window: i64, has: bool, img: String }

pub fn quests(avail: &J, prog: &J, now: i64, uid: &str) -> Vec<Campaign> {
    let inv = &prog["currentUser"]["inventory"];
    let done: HashSet<String> = list(&inv["completedRewardCampaigns"]).iter().map(|c| text(&c["id"])).collect();
    let mut progress: HashMap<String, Progress> = HashMap::new();
    for c in list(&inv["viewerRewardDropCampaignsInProgress"]) {
        for g in list(&c["rewardGroups"]) {
            let s = &g["self"];
            let img = list(&g["rewards"]).iter().map(|r| text(&r["dropDetail"]["badge"]["imageURL"])).find(|s| !s.is_empty()).unwrap_or_default();
            progress.insert(text(&g["id"]), Progress { camp: text(&c["id"]), name: text(&g["name"]), has: !s.is_null(), status: text(&s["status"]), cur: num(&s["currentMinutesWatched"]), grants: num(&s["grantCount"]), next: when(&s["nextEligibleAt"]), window: when(&s["currentWindow"]["expiresAt"]), img });
        }
    }
    let none = Progress::default();
    let mut out = vec![];
    for q in list(&avail["rewardCampaignsAvailableToUser"]) {
        let id = text(&q["id"]);
        let mut c = Campaign { name: text(&q["name"]), quest: true, linked: true, start: when(&q["startsAt"]), end: when(&q["endsAt"]), link: first([&text(&q["aboutURL"]), &text(&q["externalURL"])]), id: id.clone(), ..Default::default() };
        if id.is_empty() || done.contains(&id) || c.end == 0 { continue }
        let groups = list(&q["rewardGroups"]);
        let goal = |g: &J| num(&g["unlockRequirements"]["minuteWatchedGoal"]);
        let days = summary_days(&text(&q["summary"])); // "... one hour each day on six different days ..."
        let daily = if days > 0 { // the group the description's days are about: the one being watched, else the first one
            let can: Vec<String> = groups.iter().filter(|g| goal(g) > 0).map(|g| text(&g["id"])).filter(|g| !g.is_empty()).collect();
            can.iter().find(|g| progress.get(*g).is_some_and(|p| p.has)).or(can.first()).cloned().unwrap_or_default()
        } else { String::new() };
        let (mut finished, mut started, mut cats) = (false, false, Vec::<Game>::new());
        for g in groups {
            let gid = text(&g["id"]);
            let p = progress.get(&gid).unwrap_or(&none);
            finished |= !p.camp.is_empty() && done.contains(&p.camp);
            let req = goal(g);
            if gid.is_empty() || req <= 0 { continue } // a group earned with subscriptions cannot be farmed by watching
            for x in list(&g["categories"]) { let x = Game::read(x); if !x.id.is_empty() && !cats.iter().any(|h| h.id == x.id) { cats.push(x) } }
            started |= p.has;
            let mut d = Drop { id: gid.clone(), name: p.name.clone(), req, cur: p.cur, has_self: p.has, img: p.img.clone(), later: !p.has, ..Default::default() };
            let rewards = list(&g["rewards"]);
            if d.name.is_empty() { d.name = rewards.iter().map(|r| text(&r["name"])).filter(|n| !n.is_empty()).take(3).collect::<Vec<_>>().join(", ") }
            if d.img.is_empty() { d.img = rewards.iter().map(|r| text(&r["thumbnailImage"]["image1xURL"])).find(|s| !s.is_empty()).unwrap_or_default() }
            let reopens = if p.next > 0 { p.next } else { p.window }; // when the next round of a repeating (daily) group opens
            if p.grants > 0 || reopens > 0 || gid == daily {
                (d.day, d.done, d.days) = (p.grants + 1, p.grants, days);
                if days > 0 && d.done >= days { (d.claimed, d.cur, d.day) = (true, req, days); c.drops.push(d); continue } // every day collected
                if p.cur < req && now < p.window { d.until = p.window }
            }
            if p.status == "CLAIMABLE" { d.cur = req; d.claim_id = format!("{uid}#{}#{gid}", first([&p.camp, &id])) }
            else if matches!(p.status.as_str(), "CLAIMED" | "FULFILLED") || p.grants > 0 && p.cur >= req {
                // Twitch usually grants these rewards by itself and keeps saying IN_PROGRESS with a full counter until the
                // day's window ends: a grant on record plus a full counter is a finished round.
                if reopens == 0 { (d.claimed, d.cur) = (true, req) } // earned for good
                else if now < reopens { (d.claimed, d.cur, d.next) = (true, req, reopens); if d.day > 1 { d.day -= 1 } } // today's round is done
                else { (d.cur, d.has_self) = (0, false) } // a new round has opened
            }
            d.cur = d.cur.min(req);
            c.drops.push(d);
        }
        c.game = match cats.len() { 1 => cats.remove(0), 0 => Game::read(&q["game"]),
            // It counts in many categories, so it belongs to none of them: it is listed under its own name, and any of the
            // categories will do for watching.
            _ => { let g = Game { id: format!("quest-{id}"), slug: String::new(), name: c.name.clone(), art: cats[0].art.clone() }; c.cats = cats; g } };
        if !started { for d in &mut c.drops { d.later = false } } // nothing begun yet: every stage is open. Once some are, Twitch counts only those
        if finished || c.game.id.is_empty() || c.drops.is_empty() { continue } // nothing to earn by watching, or no category to watch it in
        if c.game.art.is_empty() { c.game.art = cover(&c.game.id) }
        out.push(c);
    }
    merge(out)
}
/// Joins reward campaigns that Twitch sends as several parts under one name, each with its own rewards and end date, while
/// Twitch's page shows one. They count in the same categories, so watching any of them moves all of them. The id comes from
/// the name, so it does not change when a part ends.
fn merge(all: Vec<Campaign>) -> Vec<Campaign> {
    let mut out: Vec<(String, Campaign)> = vec![];
    for mut c in all {
        for d in &mut c.drops {
            if d.start == 0 { d.start = c.start }
            if d.end == 0 { d.end = c.end }
            if d.claim_id.is_empty() { d.part = c.id.clone() }
        }
        let mut cats: Vec<&str> = if c.cats.is_empty() { vec![&c.game.id] } else { c.cats.iter().map(|g| g.id.as_str()).collect() };
        cats.sort_unstable();
        let key = format!("{}|{}", c.name.trim().to_lowercase(), cats.join(","));
        let Some(m) = out.iter_mut().find(|x| x.0 == key).map(|x| &mut x.1) else { out.push((key, c)); continue };
        if m.parts.is_empty() { m.parts.push(m.id.clone()) }
        m.parts.push(c.id);
        m.drops.append(&mut c.drops);
        (m.start, m.end) = (m.start.min(c.start), m.end.max(c.end));
        if m.link.is_empty() { m.link = c.link }
    }
    out.into_iter().map(|(_, mut m)| {
        if !m.parts.is_empty() {
            m.drops.sort_by_key(|d| d.end);
            m.id = format!("grp-{}", dashed(&m.name.to_lowercase()));
            if m.game.id.starts_with("quest-") { m.game.id = format!("quest-{}", m.id) }
        }
        m
    }).collect()
}
/// How many days a daily reward runs, from the campaign's description – the only place Twitch says it. 0 = not said.
fn summary_days(s: &str) -> i64 {
    const N: [&str; 14] = ["one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve", "thirteen", "fourteen"];
    let s = s.to_lowercase();
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let t: Vec<&str> = s.split_whitespace().collect();
    let tail = |x: &str| x[x.rfind(|c| !word(c)).map_or(0, |i| i + x[i..].chars().next().map_or(1, char::len_utf8))..].to_string();
    let head = |x: &str, w: &str| x.strip_prefix(w).is_some_and(|r| !r.starts_with(word));
    let count = |x: &str| { let w = tail(x); if (1..=2).contains(&w.len()) && w.bytes().all(|b| b.is_ascii_digit()) { w.parse().ok() } else { N.iter().position(|n| *n == w).map(|i| i as i64 + 1) } };
    // "opened within 30 days" is not a daily reward: it must be "on six different days", or said to be daily
    let daily = t.iter().any(|x| x.split(|c| !word(c)).any(|p| p == "daily")) || t.windows(2).any(|w| ["each", "every", "per"].contains(&tail(w[0]).as_str()) && head(w[1], "day"));
    for i in 0..t.len() {
        let Some(n) = count(t[i]) else { continue };
        let kind = t.get(i + 1).is_some_and(|x| ["different", "separate", "unique"].contains(x));
        if t.get(i + 1 + kind as usize).is_some_and(|x| head(x, "days")) { return if kind || daily { n } else { 0 } }
    }
    0
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn words() {
        for (s, n) in [("Watch for one hour each day on six different days, then", 6), ("opened within 30 days", 0), ("daily for 7 days.", 7), ("every day (12 days)", 12), ("on three separate days", 3), ("for 100 days daily", 0), ("everyday 5 daysy", 0), ("", 0)] { assert_eq!(summary_days(s), n, "{s}") }
        assert_eq!(guess_slug("Tom Clancy's Rainbow Six: Siege!"), "tom-clancys-rainbow-six-siege");
        assert_eq!(guess_slug("Pokémon  GO"), "pokémon-go");
        assert!(link_page("https://www.twitch.tv/").is_empty() && link_page("ftp://a.b").is_empty() && link_page("https://ubi.com/x") == "https://ubi.com/x" && link_page("https://www.twitch.tv/drops") != "");
    }
    #[test]
    fn a_drop_campaign() {
        let det = json!({"id": "c", "name": "C", "startAt": "2026-01-01T00:00:00Z", "endAt": "2030-01-01T00:00:00Z", "game": {"id": "1", "displayName": "G", "boxArtURL": "https://x/1-{width}x{height}.jpg"}, "self": {"isAccountConnected": true}, "allow": {"isEnabled": false, "channels": [{"id": "9", "name": "A"}]},
            "timeBasedDrops": [{"id": "a", "name": "A", "requiredMinutesWatched": 30, "startAt": "2026-01-01T00:00:00Z", "endAt": "2030-01-01T00:00:00Z", "benefitEdges": [{"benefit": {"id": "b1", "imageAssetURL": "i"}}]}, {"id": "b", "requiredMinutesWatched": 60, "preconditionDrops": [{"id": "a"}], "benefitEdges": [{"benefit": {"id": "b2", "name": "B"}}]}]});
        let now = rfc3339("2026-06-01T00:00:00Z").unwrap();
        let c = build(&J::Null, &det, &J::Null, &HashMap::new()).unwrap();
        assert!(c.linked && c.channels.is_empty() && c.game.art == "https://x/1-144x192.jpg" && c.earnable(now).map(|d| d.id.as_str()).collect::<Vec<_>>() == ["a"] && c.drops[1].name == "B");
        let c = build(&J::Null, &det, &J::Null, &HashMap::from([("b1".into(), now)])).unwrap();
        assert!(c.drops[0].claimed && c.drops[0].cur == 30 && c.earnable(now).map(|d| d.id.as_str()).collect::<Vec<_>>() == ["b"]);
    }
    #[test]
    fn daily_quests() {
        let day = |id: &str, g: &str| json!({"id": id, "name": "Q", "startsAt": "2026-01-01T00:00:00Z", "endsAt": "2030-01-01T00:00:00Z", "summary": "one hour each day on six different days", "rewardGroups": [{"id": g, "unlockRequirements": {"minuteWatchedGoal": 60}, "categories": [{"id": "1", "displayName": "X"}, {"id": "2", "displayName": "Y"}], "rewards": [{"name": "R"}]}]});
        let prog = json!({"currentUser": {"inventory": {"viewerRewardDropCampaignsInProgress": [{"id": "p1", "rewardGroups": [{"id": "g1", "name": "N", "self": {"status": "IN_PROGRESS", "currentMinutesWatched": 60, "grantCount": 2, "nextEligibleAt": null, "currentWindow": {"expiresAt": "2026-06-02T00:00:00Z"}}}]}]}}});
        let now = rfc3339("2026-06-01T00:00:00Z").unwrap();
        let q = quests(&json!({"rewardCampaignsAvailableToUser": [day("q1", "g1"), day("q2", "g2")]}), &prog, now, "7");
        assert_eq!(q.len(), 1);
        let (c, d) = (&q[0], &q[0].drops[0]);
        assert!(c.id == "grp-q" && c.game.id == "quest-grp-q" && c.parts == ["q1", "q2"] && c.cats.len() == 2);
        assert!(d.claimed && d.day == 2 && d.done == 2 && d.days == 6 && d.next > now && d.part == "q1" && q[0].drops[1].day == 1);
    }
}
