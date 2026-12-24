//! Talking to Twitch: who the account is, the stored queries, and what a watching player sends.
use crate::{i18n::tr, json::*, net, util::*};
use std::{collections::HashMap, io, sync::Mutex, time::Duration};

/// The Twitch client the sign-in page issues the session for; a session only works together with its client's id.
pub const CLIENT_ID: &str = "kd1unb4b3q4t58fwlpcbzcbnm76a8fp";
const USER_AGENT: &str = "Dalvik/2.1.0 (Linux; U; Android 16; SM-S911B Build/TP1A.220624.014) tv.twitch.android.app/31.8.0/3108006";

/// Can be redirected to a local mock in tests (DROPOMAT_ENDPOINTS).
pub struct Endpoints { pub gql: String, pub id: String, pub www: String, pub usher: String, /// host:port, TLS unless it starts with "plain:"
    pub irc: String, pub kick: String, pub kick_ws: String }
pub fn endpoints() -> &'static Endpoints {
    static E: std::sync::OnceLock<Endpoints> = std::sync::OnceLock::new();
    E.get_or_init(|| {
        let j: J = serde_json::from_str(&env("DROPOMAT_ENDPOINTS")).unwrap_or_default();
        let g = |k: &str, d: &str| j[k].as_str().unwrap_or(d).trim_end_matches('/').to_string();
        Endpoints { gql: g("gql", "https://gql.twitch.tv/gql"), id: g("id", "https://id.twitch.tv"), www: g("www", "https://www.twitch.tv"), usher: g("usher", "https://usher.ttvnw.net"), irc: g("irc", "irc.chat.twitch.tv:6697"), kick: g("kick", "https://kick.com"), kick_ws: g("kickws", "https://websockets.kick.com") }
    })
}

/// Persisted GraphQL operations: name → sha256 of the query Twitch has stored under that name. Twitch changes these from
/// time to time; hashes.json in the data folder (same shape) overrides them without a new build.
const HASHES: [(&str, &str); 12] = [
    ("VideoPlayerStreamInfoOverlayChannel", "198492e0857f6aedead9665c81c5a06d67b25b58034649687124083ff288597d"),
    ("ClaimCommunityPoints", "46aaeebe02c99afdf4fc97c7c0cba964124bf6b0af229395f1f6d1feed05b3d0"),
    ("DropsPage_ClaimDropRewards", "a455deea71bdc9015b78eb49f4acfbce8baa7ccbedd28e549bb025bd0f751930"),
    ("ChannelPointsContext", "374314de591e69925fce3ddc2bcf085796f56ebb8cad67a0daa3165c03adc345"),
    ("Inventory", "8337eb8541b314040b0edde0c09c5c7a2783ba1960aa9edfbf3bac16d0fec404"),
    ("DropCurrentSessionContext", "4d06b702d25d652afb9ef835d2a550031f1cf762b193523a92166f40ea3d142b"),
    ("ViewerDropsDashboard", "c16bb890cc8ce7647a96ee69cd313d423a378a3dedadf630a1017cde18975feb"),
    ("DropCampaignDetails", "039277bf98f3130929262cc7c6efd9c141ca3749cb6dca442fc8ead9a53f77c1"),
    ("DropsHighlightService_AvailableDrops", "782dad0f032942260171d2d80a654f88bdd0c5a9dddc392e9bc92218a0f42d20"),
    ("PlaybackAccessToken", "ed230aa1e33e07eebb8928504583da78a5173989fadfb1ac94be06a04f3cdbe9"),
    ("DirectoryPage_Game", "86bcceb4e8b1a51256ff8eed8bd8aae4acacf80d737efe904f84f3aeadf8cafd"),
    ("DirectoryGameRedirect", "1f0300090caceec51f33c5e20647aceff9017f740f223c3c532ba6fa59f6b6cc"),
];
pub type Op = (&'static str, J);

#[derive(Clone, Debug, PartialEq)]
pub enum Fail { /// Twitch no longer accepts the session
    Auth, /// the stream is not live
    Gone, /// the session belongs to another Twitch client
    WrongClient, Other(String) }
impl std::fmt::Display for Fail {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(match self { Fail::Auth => "twitch: not authorized", Fail::Gone => "stream is not live", Fail::WrongClient => "token belongs to another client", Fail::Other(s) => s })
    }
}
impl From<io::Error> for Fail { fn from(e: io::Error) -> Fail { Fail::Other(e.to_string()) } }
fn other<T>(s: impl Into<String>) -> Result<T, Fail> { Err(Fail::Other(s.into())) }

#[derive(Clone, Default)]
pub struct Who { pub token: String, pub user: String, pub device: String }
pub struct Client { who: Mutex<Who>, session: String, hashes: HashMap<String, String> }
pub struct Watched<'a> { pub channel: &'a str, pub login: &'a str, pub broadcast: &'a str, pub game: &'a str, pub game_id: &'a str }
const T: Duration = Duration::from_secs(20);

impl Client {
    pub fn new(over: HashMap<String, String>) -> Client {
        let mut hashes: HashMap<String, String> = HASHES.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        hashes.extend(over);
        Client { who: Default::default(), session: rand_hex(16), hashes }
    }
    pub fn set_auth(&self, token: &str, user: &str, device: &str) {
        let w = &mut *lock(&self.who);
        (w.token, w.user) = (token.into(), user.into());
        if !device.is_empty() { w.device = device.into() }
    }
    pub fn who(&self) -> Who { lock(&self.who).clone() }
    fn send(&self, method: &str, url: &str, extra: &[(&str, &str)], body: Option<&[u8]>, t: Duration) -> io::Result<net::Resp> {
        let device = self.who().device;
        let mut h = vec![("Accept-Language", "en-US"), ("Cache-Control", "no-cache"), ("Pragma", "no-cache"), ("Client-Id", CLIENT_ID), ("User-Agent", USER_AGENT), ("Client-Session-Id", self.session.as_str())];
        if !device.is_empty() { h.push(("X-Device-Id", &device)) }
        h.extend_from_slice(extra);
        if body.is_some() { net::ask(method, url, &h, body, t) } else { net::get_with(url, &h, t) }
    }
    /// The device id Twitch hands out in the "unique_id" cookie (a random one as a fallback).
    pub fn ensure_device(&self) -> String {
        let have = self.who().device;
        if !have.is_empty() { return have }
        let got = self.send("GET", &endpoints().www, &[], None, T).ok().and_then(|r| r.cookie("unique_id")).filter(|s| !s.is_empty()).unwrap_or_else(|| rand_hex(32));
        lock(&self.who).device = got.clone();
        got
    }
    /// Asks Twitch who the session belongs to: (user id, login). None: it is no longer valid.
    pub fn validate(&self, token: &str) -> Result<Option<(String, String)>, Fail> {
        let mut r = net::ask("GET", &format!("{}/oauth2/validate", endpoints().id), &[("Authorization", &format!("OAuth {token}"))], None, T)?;
        match r.status { 401 => return Ok(None), 200 => {} s => return other(format!("validate: HTTP {s}")) }
        let v = r.json(1 << 20)?;
        let (user, client) = (text(&v["user_id"]), text(&v["client_id"]));
        if user.is_empty() { return Ok(None) }
        if !client.is_empty() && client != CLIENT_ID { return Err(Fail::WrongClient) } // a session of a different client cannot be used here
        Ok(Some((user, text(&v["login"]))))
    }
    fn post(&self, body: &J, token: &str, t: Duration) -> io::Result<net::Resp> {
        let a = format!("OAuth {token}");
        let mut h = vec![("Content-Type", "application/json"), ("Origin", "https://www.twitch.tv"), ("Referer", "https://www.twitch.tv")];
        if !token.is_empty() { h.push(("Authorization", &a)) }
        self.send("POST", &endpoints().gql, &h, Some(body.to_string().as_bytes()), t)
    }
    /// Sends stored operations in a single request and returns each one's "data" (null when it failed), and the first
    /// operation error. Err: the request as a whole failed.
    fn gql(&self, ops: &[Op]) -> Result<(Vec<J>, Option<Fail>), Fail> {
        let token = self.who().token;
        if token.is_empty() { return Err(Fail::Auth) }
        let mut body = vec![];
        for (name, vars) in ops {
            let Some(hash) = self.hashes.get(*name) else { return other(format!("gql: unknown operation {name}")) };
            body.push(json!({"operationName": name, "variables": vars, "extensions": {"persistedQuery": {"version": 1, "sha256Hash": hash}}}));
        }
        let body = J::Array(body);
        let mut last = Fail::Other(String::new());
        for attempt in 0..3u64 {
            nap_ms(attempt * 3000);
            let mut r = match self.post(&body, &token, T) { Ok(r) => r, Err(e) => { last = e.into(); continue } };
            if r.status == 401 { return Err(Fail::Auth) }
            if r.status >= 500 { last = Fail::Other(format!("gql: HTTP {}", r.status)); continue }
            let v = r.json(32 << 20).unwrap_or_default();
            let Some(arr) = v.as_array() else { // a single object is a request-level error: {"error":"Unauthorized","status":401,"message":"..."}
                if num(&v["status"]) == 401 { return Err(Fail::Auth) }
                last = Fail::Other(if v.is_object() { format!("gql: {} {}", text(&v["error"]), text(&v["message"])) } else { format!("gql: HTTP {}, unreadable answer", r.status) });
                continue;
            };
            let (mut out, mut wrong, mut again) = (vec![J::Null; ops.len()], None, false);
            for (i, r) in arr.iter().enumerate().take(ops.len()) {
                if r["data"].is_object() { out[i] = r["data"].clone() }
                for e in list(&r["errors"]) {
                    let m = text(&e["message"]);
                    let f = Fail::Other(format!("gql {}: {m}", ops[i].0));
                    match m.as_str() {
                        "service error" | "PersistedQueryNotFound" | "service timeout" | "request cancelled" | "service unavailable" | "context deadline exceeded" => { again = true; if wrong.is_none() { last = f } }
                        "server error" => {} // partial data; keep what came back
                        _ => if wrong.is_none() { wrong = Some(f) },
                    }
                }
            }
            if again && attempt < 2 { continue }
            if wrong.is_none() && again { wrong = Some(last) }
            return Ok((out, wrong));
        }
        Err(last)
    }
    /// One stored operation: its data, even when Twitch also reported something wrong with it.
    pub fn one(&self, name: &'static str, vars: J) -> Result<J, Fail> {
        let (mut out, wrong) = self.gql(&[(name, vars)])?;
        match (out.remove(0), wrong) { (J::Null, Some(f)) => Err(f), (J::Null, None) => other(format!("gql {name}: empty answer")), (_, Some(f)) => Err(f), (v, None) => Ok(v) }
    }
    /// Many operations, 20 per request; it never fails as a whole except for a refused session: failed entries are null.
    pub fn batch(&self, ops: &[Op]) -> Result<(Vec<J>, Option<Fail>), Fail> {
        let (mut out, mut wrong) = (vec![], None);
        for part in ops.chunks(20) {
            let (v, w) = match self.gql(part) { Ok(x) => x, Err(Fail::Auth) => return Err(Fail::Auth), Err(f) => (vec![J::Null; part.len()], Some(f)) };
            out.extend(v);
            wrong = wrong.or(w);
        }
        Ok((out, wrong))
    }
    /// One plain (not stored) query: the searches behind the suggestions and the reward campaigns.
    pub fn query(&self, q: &str, vars: J) -> Result<J, Fail> {
        let token = self.who().token;
        if token.is_empty() { return Err(Fail::Auth) }
        match self.query_as(q, &vars, &token) { Err(Fail::Other(_)) => self.query_as(q, &vars, ""), r => r } // these searches are public: once more without the session
    }
    fn query_as(&self, q: &str, vars: &J, token: &str) -> Result<J, Fail> {
        let mut r = self.post(&json!({"query": q, "variables": vars}), token, Duration::from_secs(8))?;
        if r.status == 401 { return Err(Fail::Auth) }
        let mut v = r.json(4 << 20).unwrap_or_default();
        if let J::Array(a) = &mut v { v = if a.is_empty() { J::Null } else { a.remove(0) } } // some gateways answer with a one-element list
        if !v.is_object() { return other(format!("gql query: HTTP {}, unreadable answer", r.status)) }
        if v["data"].is_object() { return Ok(v["data"].take()) }
        let m = text(&v["errors"][0]["message"]);
        other(format!("gql query: HTTP {} {}", r.status, if m.is_empty() { text(&v["message"]) } else { m }))
    }

    // ---- watching
    /// The address of the lowest-quality variant playlist of a live channel.
    pub fn playlist(&self, login: &str) -> Result<String, Fail> {
        let d = self.one("PlaybackAccessToken", json!({"isLive": true, "isVod": false, "login": login, "platform": "web", "playerType": "site", "vodID": ""}))?;
        let t = &d["streamPlaybackAccessToken"];
        let (value, sig) = (text(&t["value"]), text(&t["signature"]));
        if value.is_empty() || sig.is_empty() { return other("no playback token") }
        let mut r = self.send("GET", &format!("{}/api/channel/hls/{}.m3u8?sig={}&token={}", endpoints().usher, escape(login), escape(&sig), escape(&value)), &[], None, T)?;
        match r.status { 400..=499 => return Err(Fail::Gone), 500.. => return other(format!("playlist: HTTP {}", r.status)), _ => {} } // 4xx: the channel is not live
        let raw = r.bytes(1 << 20)?;
        String::from_utf8_lossy(&raw).lines().map(str::trim).rfind(|l| l.starts_with("http")).map(Into::into).ok_or(Fail::Other("playlist: no stream variants".into())) // qualities go from best to worst
    }
    /// What counts as watching: reads the current list of video chunks and asks for the headers of each one – nothing is
    /// downloaded or decoded.
    pub fn touch(&self, playlist: &str) -> Result<(), Fail> {
        let h = [("User-Agent", USER_AGENT)];
        let mut r = net::get_with(playlist, &h, T).map_err(|e| short("playlist", e))?;
        if r.status >= 400 { return Err(Fail::Gone) }
        let raw = r.bytes(1 << 20).unwrap_or_default();
        let raw = String::from_utf8_lossy(&raw);
        let (mut any, mut ok, mut last) = (false, false, None);
        for l in raw.lines().map(str::trim).filter(|l| l.starts_with("http")) {
            any = true;
            match net::ask("HEAD", l, &h, None, T) { // one slow chunk (Twitch's servers) is not a failure if others answered
                Ok(r) if r.status == 200 => ok = true,
                Ok(r) => last = Some(Fail::Other(format!("chunk: HTTP {}", r.status))),
                Err(e) => last = Some(short("chunk", e)),
            }
        }
        if !any { return Err(Fail::Gone) }
        match last { Some(f) if !ok => Err(f), _ => Ok(()) }
    }
    fn page(&self, u: &str) -> Result<String, Fail> { Ok(String::from_utf8_lossy(&self.send("GET", u, &[], None, T)?.bytes(8 << 20)?).into()) }
    /// The address Twitch's player reports watched minutes to (channel page → settings script).
    pub fn spade(&self, login: &str) -> Result<String, Fail> {
        let html = self.page(&format!("{}/{}", endpoints().www, escape(login)))?;
        if let Some(u) = spade_in(&html) { let t = env("DROPOMAT_SPADE"); return Ok(if t.is_empty() { u } else { t }) } // tests: the mock cannot serve https
        let js = settings_in(&html).ok_or(Fail::Other("spade: settings script not found".into()))?;
        spade_in(&self.page(&js)?).ok_or(Fail::Other("spade: address not found".into()))
    }
    /// Reports one watched minute. "location" and "player" say that the report comes from the player on a channel page:
    /// without them Twitch credits no channel points for the watching.
    pub fn minute_watched(&self, spade: &str, w: &Watched) -> Result<(), Fail> {
        let e = json!([{"event": "minute-watched", "properties": {"broadcast_id": w.broadcast, "channel_id": w.channel, "channel": w.login, "client_time": iso(now_ms()), "game": w.game, "game_id": w.game_id, "hidden": false, "is_live": true, "live": true,
            "location": "channel", "player": "site", "logged_in": true, "minutes_logged": 1, "muted": false, "user_id": num(&J::String(self.who().user))}}]);
        let r = net::ask("POST", spade, &[("Content-Type", "application/x-www-form-urlencoded"), ("User-Agent", USER_AGENT)], Some(format!("data={}", escape(&base64(e.to_string().as_bytes()))).as_bytes()), T)?;
        if matches!(r.status, 200 | 204) { Ok(()) } else { other(format!("minute-watched: HTTP {}", r.status)) }
    }
}
/// A network error in short ("chunk: no answer in time").
fn short(what: &str, e: io::Error) -> Fail {
    let e = if matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) { tr("err.timeout") } else { e.to_string() };
    Fail::Other(format!("{what}: {e}"))
}
/// "spade_url": "https://…" (also spadeUrl)
fn spade_in(s: &str) -> Option<String> {
    let low = s.to_ascii_lowercase();
    ["\"spade_url\":", "\"spadeurl\":"].iter().find_map(|k| {
        let rest = s[low.find(k)? + k.len()..].trim_start_matches(' ').strip_prefix('"')?;
        let u = &rest[..rest.find('"')?];
        (u.starts_with("https://") && u[8..].bytes().all(|b| b.is_ascii_alphanumeric() || b"._-/".contains(&b))).then(|| u.to_string())
    })
}
/// src="https://…/config/settings.<32 hex digits>.js"
fn settings_in(s: &str) -> Option<String> {
    s.match_indices("src=\"https://").find_map(|(i, _)| {
        let u = s[i + 5..].split('"').next()?;
        let h = u.split_once("/config/settings.")?.1.strip_suffix(".js")?;
        (h.len() == 32 && h.bytes().all(|b| b.is_ascii_hexdigit())).then(|| u.to_string())
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn addresses() {
        assert_eq!(spade_in(r#"x "spade_url": "https://video-edge.example/v1/s" y"#).unwrap(), "https://video-edge.example/v1/s");
        assert_eq!(spade_in(r#"{"spadeUrl":"https://a.b/c"}"#).unwrap(), "https://a.b/c");
        assert!(spade_in(r#""spade_url":"http://a""#).is_none());
        assert_eq!(settings_in(r#"<script src="https://a/x.js"></script><script src="https://assets.twitch.tv/config/settings.0123456789abcdef0123456789abcdef.js">"#).unwrap(), "https://assets.twitch.tv/config/settings.0123456789abcdef0123456789abcdef.js");
    }
}
