//! Drops: reads the account and the open campaigns, picks the game and the channel to farm on, follows the progress, claims.
use crate::{campaign::{self, *}, engine::*, i18n::say, json::*, settings::Game, twitch::Fail, util::*};
use std::{collections::{BTreeMap, HashMap, HashSet}, sync::Arc};

/// How long a reward campaign that watching does not move is left alone (hours).
const STUCK: i64 = 6;

#[derive(Default)]
pub struct Farm {
    pub game: Game,
    pub ch: u32, // the channel's number (engine)
    pub drop_id: String,
    pub started: i64,
    pub last_prog: i64,
    last_poll: i64,
    last_cur: i64,
    total: i64,            // minutes seen on the account for this game at the last inventory read
    pub solo: bool,        // points watching is paused so that nothing competes with this drop
    told: HashSet<String>, // drops whose completion was already announced during this farm
    quest: i64,            // a reward campaign is among the farmed ones: when its progress was last read
}
#[derive(Default)]
pub struct Drops {
    pub camps: BTreeMap<String, Campaign>,
    pub fetched_at: i64,
    pub next_fetch: i64,
    pub fetch_err: String,
    pub force: bool,
    pub cur: Option<Farm>,
    pub next_pick: i64,
    bad_ch: HashMap<String, i64>,                // channel id → not before
    pub game_wait: HashMap<String, i64>,         // game id → not before
    pub game_note: HashMap<String, &'static str>, // game id → why nothing is farmed (nostreams, stuck)
    pub claim_fail: HashMap<String, u32>,
    pub claimed_at: HashMap<String, i64>,        // drop id → when it was last claimed here
    stalls: HashMap<String, u32>,                // game id → how many times in a row watching brought nothing
    slugs: HashMap<String, String>,
}
impl Drops {
    /// A game's campaigns that are running now, the one ending first at the front.
    pub fn of<'a>(&'a self, g: &Game, now: i64) -> Vec<&'a Campaign> {
        let mut v: Vec<_> = self.camps.values().filter(|c| c.game.same(g) && c.active(now)).collect();
        v.sort_by_key(|c| c.end);
        v
    }
    /// ready | claim | today | done | nolink | nocamp | upcoming | blocked
    pub fn status(&self, g: &Game, now: i64) -> &'static str {
        let camps = self.of(g, now);
        if camps.is_empty() { return if self.camps.values().any(|c| c.game.same(g) && now < c.start) { "upcoming" } else { "nocamp" } }
        let (mut timed, mut claimed, mut to_claim, mut unlinked, mut today) = (0, 0, false, false, false);
        for c in camps {
            if c.earnable(now).next().is_some() { return "ready" }
            for d in c.drops.iter().filter(|d| d.req > 0) {
                timed += 1;
                today |= d.claimed && now < d.next; // a daily reward: done for today, the next round opens later
                if d.claimed { claimed += 1 } else if !c.linked { unlinked = true } else if d.cur >= d.req { to_claim = true }
            }
        }
        if to_claim { "claim" } else if today { "today" } else if timed > 0 && claimed == timed { "done" } else if unlinked { "nolink" } else { "blocked" }
    }
    /// Every running campaign of the game with something left to earn waits for the game account to be linked.
    fn all_unlinked(&self, g: &Game, now: i64) -> bool {
        let mut any = false;
        for c in self.of(g, now) { if c.earnable(now).next().is_some() { if c.linked { return false } any = true } }
        any
    }
    /// When the next day of a daily reward opens for this game (0: none waits).
    pub fn next_round(&self, g: &Game, now: i64) -> i64 { self.of(g, now).iter().flat_map(|c| &c.drops).filter(|d| d.claimed && now < d.next).map(|d| d.next).min().unwrap_or(0) }
    /// The running campaign that makes a game "not linked". One that says where to link comes first.
    pub fn unlinked(&self, g: &Game, now: i64) -> Option<&Campaign> {
        let v: Vec<_> = self.of(g, now).into_iter().filter(|c| c.unlinked()).collect();
        v.iter().find(|c| !c.link.is_empty()).or(v.first()).copied()
    }
    /// How long without progress before the stream is changed. When Twitch does not report the running drop at all, progress
    /// is only visible in the inventory (read every 10 min), so wait longer.
    fn stall_limit(f: &Farm, min: i64) -> i64 { iv(if f.drop_id.is_empty() { min.max(25) } else { min } * MIN) }
    /// Progress the account itself confirms also counts as "not stalled".
    fn note_total(&mut self, now: i64) {
        let Some(g) = self.cur.as_ref().map(|f| f.game.clone()) else { return };
        let total = self.of(&g, now).iter().flat_map(|c| &c.drops).map(|d| d.cur).sum();
        if let Some(f) = &mut self.cur { if total > f.total { f.last_prog = now; self.stalls.remove(&g.id); } f.total = total }
    }
    fn fetch_by(&mut self, at: i64) { self.next_fetch = self.next_fetch.min(at) }
}
impl State {
    /// The queue first, then the tracked games.
    pub fn candidates(&self) -> Vec<Game> {
        let mut out = self.set.queue.clone();
        for t in &self.set.tracked { if !out.iter().any(|q| q.same(t)) { out.push(t.clone()) } }
        out
    }
    /// The tracked games that take part in the queue by themselves: they have drops to earn now (or a daily reward that opens
    /// again later) and were not put into the queue by hand. They are farmed after the queue, in this order.
    pub fn auto_queue(&self, now: i64) -> Vec<Game> { self.candidates().into_iter().skip(self.set.queue.len()).filter(|g| matches!(self.drops.status(g, now), "ready" | "today")).collect() }
}
/// A time for the journal: "15:00" today, "22.11 15:00" later.
fn log_when(t: i64, now: i64) -> String {
    if t == 0 { return "?".into() }
    let (a, b) = (local_date(t), local_date(now));
    if a[..3] == b[..3] { format!("{:02}:{:02}", a[3], a[4]) } else { format!("{:02}.{:02} {:02}:{:02}", a[2], a[1], a[3], a[4]) }
}

impl Engine {
    pub fn drops_step(self: &Arc<Self>, now: i64) {
        self.remind_step(now);
        let (on, need, auto) = { let st = self.lock(); (st.set.drops_on, st.drops.force || now >= st.drops.next_fetch, st.set.auto_claim) };
        if need {
            let ok = self.fetch_drops(now);
            if ok { self.notify_soon(now) }
            {
                let d = &mut self.lock().drops;
                d.force = false;
                // nothing to show yet (Twitch timed out): do not make the user wait long
                d.next_fetch = now + iv(if !ok { if d.fetched_at == 0 { 20 * SEC } else { 2 * MIN } } else if d.cur.is_some() { 10 * MIN } else { 30 * MIN });
                // a daily reward that reopens before the next reading: read again right when it does
                if ok { if let Some(at) = d.camps.values().flat_map(|c| &c.drops).filter(|x| x.next > 0).map(|x| x.next + 5 * SEC).filter(|t| *t > now).min() { d.fetch_by(at) } }
            }
            if ok && auto { self.claim_drops(now) }
            if ok { self.lock().drops.note_total(now) }
        }
        if !on { self.lock().drops.cur = None; return }
        let mut pick = None;
        {
            let st = &mut *self.lock();
            if st.drops.fetched_at == 0 { return }
            // which game should be farmed now
            let mut top = st.candidates().into_iter().find(|g| st.drops.status(g, now) == "ready" && now >= st.drops.game_wait.get(&g.id).copied().unwrap_or(0));
            let (stall, slots) = (st.set.stall_min, st.slots.len());
            let d = &mut st.drops;
            if let Some(mut f) = d.cur.take() {
                let (online, ch_id, ch_name) = st.chans.get(&f.ch).map_or((false, String::new(), String::new()), |c| (c.online, c.id.clone(), c.name.clone()));
                let stalled = now - f.last_prog > Drops::stall_limit(&f, stall);
                if !top.as_ref().is_some_and(|t| t.same(&f.game)) {
                    match d.status(&f.game, now) { "today" => self.log.ok(say("L.todayDone", &[&f.game.name, &log_when(d.next_round(&f.game, now), now)])), "ready" => {} _ => self.log.ok(say("L.gameDone", &[&f.game.name])) }
                } else if !online {
                    self.log.info(say("L.streamEnded", &[&f.game.name, &ch_name]));
                    d.next_pick = now;
                } else if stalled && !f.solo && slots > 1 {
                    // Twitch advances drops on one channel at a time: the second watched channel may be taking the progress
                    (f.solo, f.last_prog) = (true, now);
                    self.log.warn(say("L.solo", &[&f.game.name]));
                    d.cur = Some(f);
                } else if stalled {
                    let n = d.stalls.entry(f.game.id.clone()).or_default();
                    *n += 1;
                    let n = *n;
                    if n >= 2 && (f.quest > 0 || d.all_unlinked(&f.game, now)) {
                        // It does not move on two streams in a row: Twitch wants something that watching alone does not give.
                        // Leave it for a few hours instead of watching for nothing.
                        self.log.warn(say("L.stuck", &[&f.game.name, &STUCK]));
                        d.game_wait.insert(f.game.id.clone(), now + iv(STUCK * HOUR));
                        d.game_note.insert(f.game.id.clone(), "stuck");
                        d.stalls.remove(&f.game.id);
                        top = None; // it was this step's choice: the next step picks the next game
                    } else {
                        self.log.warn(say("L.stall", &[&f.game.name, &ch_name]));
                        d.bad_ch.insert(ch_id, now + iv(30 * MIN));
                    }
                    d.next_pick = now;
                } else { d.cur = Some(f) }
            }
            if d.cur.is_none() && now >= d.next_pick { pick = top }
        }
        if let Some(g) = pick {
            let hit = self.find_channel(g.clone(), now);
            let st = &mut *self.lock();
            if let Some((ch, quest)) = hit {
                self.log.ok(say("L.farm", &[&g.name, &ch.name]));
                let ch = self.adopt(st, ch);
                st.drops.game_note.remove(&g.id);
                st.drops.fetch_by(now + iv(10 * MIN)); // while farming the account is read more often
                st.drops.cur = Some(Farm { game: g, ch, started: now, last_prog: now, last_poll: now - iv(30 * SEC), quest: if quest { now } else { 0 }, ..Default::default() });
            } else {
                let d = &mut st.drops;
                self.log.info(say("L.noStreams", &[&g.name]));
                d.game_wait.insert(g.id.clone(), now + iv(5 * MIN));
                d.game_note.insert(g.id, "nostreams");
                d.next_pick = now + iv(10 * SEC);
            }
            return;
        }
        let due = |f: fn(&Farm) -> i64, ms: i64| self.lock().drops.cur.as_ref().is_some_and(|c| f(c) > 0 && now - f(c) >= iv(ms));
        if due(|f| f.last_poll, MIN) { self.poll_drop(now) }
        if due(|f| f.quest, 2 * MIN) { self.poll_quests(now) }
    }

    // ---- reading
    fn drops_err(&self, what: &str, x: &Fail) -> bool { self.gql_err(what, Some(x)); self.lock().drops.fetch_err = x.to_string(); false }
    /// Reads the account's inventory and every open campaign.
    fn fetch_drops(self: &Arc<Self>, now: i64) -> bool {
        let uid = self.c.who().user;
        let inv = match self.c.one("Inventory", json!({"fetchRewardCampaigns": true})) { Ok(v) => v, Err(x) => return self.drops_err("inventory", &x) };
        let dash = match self.c.one("ViewerDropsDashboard", json!({"fetchRewardCampaigns": false})) { Ok(v) => v, Err(x) => return self.drops_err("campaigns", &x) };
        let inventory = &inv["currentUser"]["inventory"];
        self.keep_debug("inventory-debug.json", || inventory.as_object().map(|m| json!({"at": iso(now), "inventory": m.iter().filter(|x| x.0 != "dropCampaignsInProgress").map(|(k, v)| (k.clone(), v.clone())).collect::<serde_json::Map<_, _>>()})));
        let got = list(&inventory["gameEventDrops"]);
        let ok = self.read_campaigns(now, &uid, inventory, &dash);
        self.hist.from_inventory(got, &self.lock().drops.camps);
        let e = self.clone();
        spawn(move || e.fill_arts());
        ok
    }
    fn read_campaigns(&self, now: i64, uid: &str, inventory: &J, dash: &J) -> bool {
        let claimed: HashMap<String, i64> = list(&inventory["gameEventDrops"]).iter().map(|b| (text(&b["id"]), when(&b["lastAwardedAt"]))).collect();
        let by_id = |v: &J| -> BTreeMap<String, J> { list(v).iter().map(|c| (text(&c["id"]), c.clone())).collect() };
        let (progress, listed) = (by_id(&inventory["dropCampaignsInProgress"]), by_id(&dash["currentUser"]["dropCampaigns"]));
        let ids: Vec<&String> = listed.iter().filter(|(_, c)| matches!(text(&c["status"]).as_str(), "ACTIVE" | "UPCOMING")).map(|x| x.0).collect();
        let ops: Vec<_> = ids.iter().map(|id| ("DropCampaignDetails", json!({"channelLogin": uid, "dropID": id}))).collect();
        let details = if ops.is_empty() { vec![] } else { match self.c.batch(&ops) { Ok((v, x)) => { self.gql_err("campaign details", x.as_ref()); v } Err(x) => return self.drops_err("campaign details", &x) } };
        let mut camps = BTreeMap::new();
        let mut missing = 0;
        for (id, d) in ids.iter().zip(&details) {
            let det = &d["user"]["dropCampaign"];
            missing += det.is_null() as usize;
            if let Some(c) = build(progress.get(*id).unwrap_or(&J::Null), det, &listed[*id], &claimed).filter(|c| !c.id.is_empty()) { camps.insert(c.id.clone(), c); }
        }
        for (id, p) in &progress {
            if !camps.contains_key(id) { if let Some(c) = build(p, &J::Null, listed.get(id).unwrap_or(&J::Null), &claimed).filter(|c| !c.id.is_empty()) { camps.insert(c.id.clone(), c); } }
        }
        let quests = self.fetch_quests(now, uid); // Twitch's own reward campaigns (daily chests, badge collections) come from a separate place
        let first = {
            let st = &mut *self.lock();
            match quests {
                None => for (id, c) in &st.drops.camps { if c.quest && !camps.contains_key(id) { camps.insert(id.clone(), c.clone()); } }, // not read this time: keep the ones already known
                Some(v) => for q in v { self.note_quest(st, &q); camps.insert(q.id.clone(), q); },
            }
            if missing > 0 { self.log.debug(format!("campaign details missing for {missing} of {}", ids.len())) }
            let n = camps.len();
            st.drops.camps = camps;
            st.drops.fetch_err.clear();
            (std::mem::replace(&mut st.drops.fetched_at, now) == 0, n)
        };
        if first.0 || missing > 0 { self.log.info(say("L.camps", &[&first.1, &progress.len()])) }
        true
    }
    /// None: Twitch did not answer, keep the old ones.
    fn fetch_quests(&self, now: i64, uid: &str) -> Option<Vec<Campaign>> {
        let avail = self.c.query(Q_QUESTS, json!({})).map_err(|x| self.log.debug(format!("reward campaigns: {x}"))).ok()?;
        let prog = self.c.query(Q_PROGRESS, json!({})).map_err(|x| self.log.debug(format!("reward campaign progress: {x}"))).unwrap_or_default(); // the campaigns are still worth showing
        self.keep_debug("quests-debug.json", || Some(json!({"at": iso(now), "available": avail, "progress": prog})));
        Some(campaign::quests(&avail, &prog, now, uid))
    }
    /// The last answers are kept in the program's folder: they say what a wrong list was made from.
    fn keep_debug(&self, name: &str, v: impl FnOnce() -> Option<J>) {
        if let Some(raw) = v().and_then(|v| serde_json::to_vec_pretty(&v).ok()).filter(|r| r.len() < 4 << 20) { let _ = std::fs::write(self.dir.join(name), raw); }
    }
    fn note_quest(&self, st: &mut State, q: &Campaign) {
        // a day of a daily reward has been collected: say so
        if let Some(old) = st.drops.camps.get(&q.id) {
            for d in q.drops.iter().filter(|d| (d.days > 0 || d.done > 0 || d.next > 0) && d.finished() && old.drop(&d.id).is_some_and(|w| !w.finished())) {
                self.log.ok(say("L.dayGot", &[&q.game.name, &d.name, &d.day.max(1)]));
                if d.days > 0 && d.done >= d.days { self.log.ok(say("L.daysAll", &[&q.game.name, &d.name])) }
            }
        }
        // Queue and tracking entries made for one part of a reward campaign that is now joined with its other parts move to
        // the joined campaign.
        if q.parts.is_empty() { return }
        let old: HashSet<String> = q.parts.iter().map(|p| format!("quest-{p}")).collect();
        let mut changed = false;
        for l in [&mut st.set.queue, &mut st.set.tracked] {
            let mut have = false;
            if !l.iter().any(|g| old.contains(&g.id)) { continue }
            changed = true;
            l.retain_mut(|g| if old.contains(&g.id) || g.same(&q.game) { *g = q.game.clone(); !std::mem::replace(&mut have, true) } else { true }); // the parts were queued one by one: one entry is enough now
        }
        if changed { self.save_settings(st) }
    }
    /// Re-reads only Twitch's reward campaigns while one of them is being farmed. Twitch does not report a running reward the
    /// way it reports a drop, and the full account reading is too heavy to repeat every couple of minutes; this one is two
    /// small requests and keeps the progress on screen moving.
    fn poll_quests(self: &Arc<Self>, now: i64) {
        if let Some(f) = &mut self.lock().drops.cur { f.quest = now }
        let Some(quests) = self.fetch_quests(now, &self.c.who().user) else { return };
        {
            let st = &mut *self.lock();
            for q in quests {
                self.note_quest(st, &q);
                if q.drops.iter().any(|d| !d.claimed && d.has_self && d.req > 0 && d.cur >= d.req) { st.drops.fetch_by(now + iv(5 * SEC)) } // finished: the full reading confirms and claims it
                st.drops.camps.insert(q.id.clone(), q);
            }
            st.drops.note_total(now);
        }
        self.notify_soon(now)
    }
    /// Asks Twitch which drop is progressing on the watched channel and how far it is.
    fn poll_drop(&self, now: i64) {
        let Some((ch, login)) = ({ let st = &mut *self.lock(); if let Some(f) = &mut st.drops.cur { f.last_poll = now } st.drops.cur.as_ref().and_then(|f| st.chans.get(&f.ch)).map(|c| (c.id.clone(), c.login.clone())) }) else { return };
        let data = match self.c.one("DropCurrentSessionContext", json!({"channelID": ch, "channelLogin": ""})) { Ok(v) => v, Err(x) => return self.gql_err("drop progress", Some(&x)) };
        let s = &data["currentUser"]["dropCurrentSession"];
        let d = &mut self.lock().drops;
        let Some(mut f) = d.cur.take() else { return };
        let (id, cur) = (text(&s["dropID"]), num(&s["currentMinutesWatched"]));
        // the running drop is gone or changed: it was probably finished – read the account
        let recheck = |d: &mut Drops| if now - d.fetched_at > iv(MIN) { d.fetch_by(now + iv(10 * SEC)) };
        if s.is_null() {
            if !f.drop_id.is_empty() { self.log.debug(format!("drop session on {login}: none (was {})", f.drop_id)); f.drop_id.clear(); recheck(d) }
            d.cur = Some(f);
            return;
        }
        if id != f.drop_id || cur != f.last_cur { self.log.debug(format!("drop session on {login}: {id} {cur}/{}", num(&s["requiredMinutesWatched"]))) }
        let mut hit = d.camps.values_mut().find_map(|c| { let (q, g) = (c.quest, c.game.name.clone()); c.drops.iter_mut().find(|x| x.id == id).map(|x| (q, g, x)) });
        // Twitch sometimes counts the minutes on a reward that cannot be earned: one already granted, or a later stage of a
        // reward campaign the account has not opened. Such minutes lead nowhere – they are no progress.
        let dead = hit.as_ref().is_some_and(|(q, _, x)| x.claimed || x.later || *q && x.cur >= x.req);
        let quest = hit.as_ref().is_some_and(|h| h.0);
        let same = id == f.drop_id;
        if dead { if !same { self.log.debug(format!("drop session on {login}: {id} cannot be earned - not counted as progress")) } }
        // A reward campaign: Twitch's session adds the minutes of every day together (1454/60), so it only shows that the
        // minutes run. The progress itself comes from the account (poll_quests).
        else if if quest { same && cur > f.last_cur } else { !same || cur > f.last_cur } { f.last_prog = now; d.stalls.remove(&f.game.id); }
        let mut done = false;
        if let Some((_, game, x)) = hit.as_mut().filter(|_| !dead && !quest) {
            (x.cur, x.has_self) = (x.cur.max(cur), true);
            if x.req > 0 && x.cur >= x.req && f.told.insert(id.clone()) { done = true; self.log.ok(say("L.dropDone", &[game, &x.name])) } // said once: the session keeps reporting it
        }
        if !dead && !quest && !same && !f.drop_id.is_empty() { recheck(d) }
        if done { d.next_fetch = now + iv(10 * SEC) } // confirm on the account, then claim
        (f.drop_id, f.last_cur) = (id, cur);
        d.cur = Some(f);
    }

    // ---- claiming
    /// Claims every finished, unclaimed drop (only for linked game accounts).
    fn claim_drops(&self, now: i64) {
        let mut jobs = vec![];
        {
            let d = &mut self.lock().drops;
            for c in d.camps.values_mut().filter(|c| c.linked && now <= c.end + 24 * HOUR) {
                for x in &mut c.drops {
                    if x.claimed || !x.has_self || x.req <= 0 || x.cur < x.req || d.claim_fail.get(&x.id).is_some_and(|n| *n >= 3) { continue }
                    if c.quest && x.claim_id.is_empty() { continue } // a reward campaign: Twitch grants it by itself unless it says there is something to claim
                    if d.claimed_at.get(&x.id).is_some_and(|t| now - t < iv(30 * MIN)) { x.claimed = true; continue } // claimed a moment ago; the account has not caught up yet – never ask twice
                    jobs.push((c.id.clone(), x.id.clone()));
                }
            }
        }
        for (c, d) in jobs { self.claim_drop(&c, &d, now); }
    }
    /// Asks Twitch for one earned drop and says whether it was given.
    pub fn claim_drop(&self, camp: &str, drop: &str, now: i64) -> bool {
        let Some((c, d)) = self.lock().drops.camps.get(camp).and_then(|c| Some((Campaign { drops: vec![], ..c.clone() }, c.drop(drop)?.clone()))) else { return false };
        let id = if d.claim_id.is_empty() { format!("{}#{}#{}", self.c.who().user, if d.part.is_empty() { &c.id } else { &d.part }, d.id) } else { d.claim_id.clone() };
        let got = self.c.one("DropsPage_ClaimDropRewards", json!({"input": {"dropInstanceID": id}}));
        let status = got.as_ref().map_or(String::new(), |v| text(&v["claimDropRewards"]["status"]));
        let ok = matches!(status.as_str(), "ELIGIBLE_FOR_ALL" | "DROP_INSTANCE_ALREADY_CLAIMED");
        {
            let s = &mut self.lock().drops;
            if ok {
                if let Some(x) = s.camps.get_mut(camp).and_then(|c| c.drops.iter_mut().find(|x| x.id == drop)) { x.claimed = true }
                s.claimed_at.insert(d.id.clone(), now);
                s.claim_fail.remove(&d.id);
                if c.quest { s.fetch_by(now + iv(10 * SEC)) } // a daily reward: read when its next round opens
            } else { *s.claim_fail.entry(d.id.clone()).or_default() += 1 }
        }
        if ok { self.hist.claimed(&c, &d, now); self.log.ok(say("L.claimed", &[&d.name, &c.game.name])) }
        else { self.gql_err("claim drop", got.as_ref().err()); self.log.warn(say("L.claimFail", &[&d.name, &c.game.name, &status])) }
        ok
    }

    // ---- choosing the channel
    /// Looks for a live channel on which the game's open campaigns really run; also: is a reward campaign among them.
    fn find_channel(&self, mut g: Game, now: i64) -> Option<(Chan, bool)> {
        const NAMED: usize = 80;
        let (mut ids, mut acl, mut dirs) = (HashSet::new(), BTreeMap::new(), vec![]); // dirs: a reward campaign's categories
        let (mut all_acl, mut quest, mut quest_only) = (true, false, true);
        let (bad, slug) = {
            let d = &self.lock().drops;
            for c in d.of(&g, now) {
                if c.earnable(now).next().is_none() { continue }
                ids.insert(c.id.clone());
                dirs.extend(c.cats.iter().cloned());
                if c.quest { quest = true } else { quest_only = false }
                all_acl &= !c.channels.is_empty();
                for a in c.channels.iter().filter(|a| !a.login.is_empty()) { acl.insert(a.login.clone(), a.clone()); }
                if g.slug.is_empty() { g.slug = c.game.slug.clone() }
            }
            let bad: HashSet<String> = d.bad_ch.iter().filter(|x| now < *x.1).map(|x| x.0.clone()).collect();
            (bad, d.slugs.get(&g.id).filter(|s| !s.is_empty()).unwrap_or(&g.slug).clone())
        };
        if ids.is_empty() { return None }
        let mut cands: Vec<Chan> = vec![];
        if !acl.is_empty() { // channels named by the campaigns
            let mut chs: Vec<Chan> = acl.into_values().take(NAMED).map(|a| Chan { id: a.id, name: first([&a.name, &a.login]), ..Chan::new(&a.login) }).collect();
            let logins: Vec<String> = chs.iter().map(|c| c.login.clone()).collect();
            for (c, a) in chs.iter_mut().zip(self.users(&logins).unwrap_or_default()) { if !a.is_null() { note_stream(c, &a["user"]) } }
            cands.extend(chs.into_iter().filter(|c| c.online && (c.game_id.is_empty() || g.id.is_empty() || c.game_id == g.id)));
        }
        if !dirs.is_empty() { // a reward campaign counting in several categories: the first one with drops-enabled streams
            for cat in dirs.iter().take(12) {
                cands.extend(self.drop_streams(&first([&cat.slug, &guess_slug(&cat.name)]), cat));
                if !cands.is_empty() { break }
            }
        } else if !all_acl { // any channel of the game with drops switched on
            let mut slug = slug;
            if slug.is_empty() {
                slug = self.c.one("DirectoryGameRedirect", json!({"name": g.name})).map_or(String::new(), |d| text(&d["game"]["slug"]));
                if slug.is_empty() { slug = guess_slug(&g.name) }
                self.lock().drops.slugs.insert(g.id.clone(), slug.clone());
            }
            cands.extend(self.drop_streams(&slug, &g));
        }
        cands.sort_by_key(|c| -c.viewers);
        cands.retain(|c| !bad.contains(&c.id));
        // A reward campaign counts on the category's streams with drops on and is not listed per channel, so there is nothing
        // to verify: take the biggest one. A stream that brings no progress is dropped later by the usual "stalled" rule.
        if quest_only { return cands.into_iter().next().map(|c| (c, quest)) }
        let mut same = None;
        for (i, c) in cands.iter().enumerate().take(6) {
            let data = match self.c.one("DropsHighlightService_AvailableDrops", json!({"channelID": c.id})) { Ok(v) => v, Err(x) => { self.gql_err("available drops", Some(&x)); continue } };
            for v in list(&data["channel"]["viewerDropCampaigns"]) {
                if ids.contains(&text(&v["id"])) { return Some((cands.swap_remove(i), quest)) }
                if same.is_none() && !g.id.is_empty() && text(&v["game"]["id"]) == g.id { same = Some(i) }
            }
        }
        // Twitch's highlight lists one campaign per channel, usually a subscription one ("Rustmas 2026" comes as a sub campaign
        // and a watch campaign, and every channel shows only the sub one), so a campaign missing from it is no proof. A
        // campaign not limited to named channels runs on every drops-enabled stream of the game: take one that shows a
        // campaign of the same game, else the biggest. One that brings nothing is dropped later by the "stalled" rule.
        if all_acl || cands.is_empty() { return None }
        Some((cands.swap_remove(same.unwrap_or(0)), quest))
    }
    /// The live channels of a category that have drops switched on.
    fn drop_streams(&self, slug: &str, g: &Game) -> Vec<Chan> {
        let vars = json!({"limit": 30, "slug": slug, "imageWidth": 50, "includeCostreaming": false, "sortTypeIsRecency": false, "options": {"broadcasterLanguages": [], "freeformTags": null, "includeRestricted": ["SUB_ONLY_LIVE"], "recommendationsContext": {"platform": "web"}, "sort": "RELEVANCE", "systemFilters": ["DROPS_ENABLED"], "tags": [], "requestID": "JIRA-VXP-2397"}});
        let data = match self.c.one("DirectoryPage_Game", vars) { Ok(v) => v, Err(x) => { self.gql_err(&format!("directory {slug}"), Some(&x)); return vec![] } };
        list(&data["game"]["streams"]["edges"]).iter().map(|e| {
            let (n, b) = (&e["node"], &e["node"]["broadcaster"]);
            let login = text(&b["login"]);
            Chan { login: login.to_lowercase(), id: text(&b["id"]), name: first([&text(&b["displayName"]), &login]), online: true, stream: text(&n["id"]), viewers: num(&n["viewersCount"]), game: g.name.clone(), game_id: g.id.clone(), ..Default::default() }
        }).filter(|c| !c.login.is_empty() && !c.id.is_empty()).collect()
    }
    /// The record of the channel drops are farmed on: the listed one when it is also on the points list.
    fn adopt(&self, st: &mut State, ch: Chan) -> u32 {
        let Some(i) = st.listed.get(&ch.login).copied() else { return st.put(ch) };
        if let Some(c) = st.chans.get_mut(&i) {
            (c.id, c.online, c.stream) = (ch.id, true, ch.stream);
            if c.game_id.is_empty() { (c.game, c.game_id) = (ch.game, ch.game_id) }
        }
        i
    }

    // ---- from the panel
    pub fn game_toggle(&self, g: Game, track: bool) {
        {
            let st = &mut *self.lock();
            let l = if track { &mut st.set.tracked } else { &mut st.set.queue };
            let n = l.len();
            l.retain(|q| !q.same(&g));
            if !track { st.drops.game_wait.remove(&g.id); }
            if l.len() == n && !(g.id.is_empty() && g.slug.is_empty()) { l.push(g) }
            st.drops.next_pick = 0;
            self.save_settings(st);
        }
        self.wake.ring()
    }
    /// Takes the order of the whole queue as shown: the games put there by hand and, after them, the tracked games that joined
    /// by themselves. A tracked game dropped in front of a hand-picked one becomes hand-picked too; the ones left behind the
    /// last of those keep to the tracked list, in the order given.
    pub fn queue_reorder(&self, ids: &[String]) {
        {
            let st = &mut *self.lock();
            let s = &mut st.set;
            let find = |l: &[Game], id: &str| l.iter().find(|g| g.id == id).cloned();
            let last = ids.iter().rposition(|id| find(&s.queue, id).is_some());
            let (mut queue, mut tail, mut placed) = (vec![], vec![], HashSet::new());
            for (i, id) in ids.iter().enumerate() {
                if placed.contains(id) { continue }
                if let Some(g) = find(&s.queue, id) { queue.push(g) } else if let Some(g) = find(&s.tracked, id) { if last.is_some_and(|l| i < l) { queue.push(g) } else { tail.push(g) } } else { continue }
                placed.insert(id.clone());
            }
            queue.extend(s.queue.iter().filter(|g| !placed.contains(&g.id)).cloned()); // added meanwhile
            s.queue = queue;
            let shown: HashSet<String> = tail.iter().map(|g| g.id.clone()).collect();
            let mut tail = tail.into_iter();
            for g in &mut s.tracked { if shown.contains(&g.id) { if let Some(n) = tail.next() { *g = n } } } // only the shown ones trade places
            st.drops.next_pick = 0;
            self.save_settings(st);
        }
        self.wake.ring()
    }
}

// ---- Drops that are earned but that Loorek will not claim by itself: the game account is not linked, claiming is switched off,
// or Twitch refused the claim. The panel lists them on top of the Drops tab with a "!", and a Windows notification keeps
// reminding of them (notify.rs).
pub const INVENTORY: &str = "https://www.twitch.tv/drops/inventory";
pub struct Wait<'a> { pub c: &'a Campaign, pub d: &'a Drop, /// link | manual | failed
    pub why: &'static str }
impl State {
    /// The ones that end first at the top, also those the user has hidden.
    fn waiting_all(&self, now: i64) -> Vec<Wait<'_>> {
        let mut out = vec![];
        for c in self.drops.camps.values().filter(|c| now <= c.end + 24 * HOUR) { // Twitch keeps an earned drop claimable for a day after the end
            for d in &c.drops {
                if d.claimed || d.req <= 0 || d.cur < d.req || c.quest && d.claim_id.is_empty() || self.drops.claimed_at.get(&d.id).is_some_and(|t| now - t < iv(30 * MIN)) { continue }
                let why = if !c.linked { "link" } else if self.drops.claim_fail.get(&d.id).is_some_and(|n| *n >= 3) { "failed" } else if !self.set.auto_claim { "manual" } else { continue }; // Loorek claims it at the next reading
                out.push(Wait { c, d, why });
            }
        }
        out.sort_by(|a, b| (a.c.end, &a.c.id, a.d.req, &a.d.id).cmp(&(b.c.end, &b.c.id, b.d.req, &b.d.id)));
        out
    }
    /// (shown, hidden)
    pub fn waiting(&self, now: i64) -> (Vec<Wait<'_>>, Vec<Wait<'_>>) { self.waiting_all(now).into_iter().partition(|w| !self.set.hidden_drops.contains(&w.d.id)) }
    /// The list for the panel, grouped by game.
    pub fn waiting_view(&self, items: &[Wait]) -> Vec<J> {
        let mut out: Vec<J> = vec![];
        for w in items {
            let g = &w.c.game;
            let i = out.iter().position(|r| r["id"] == g.id.as_str()).unwrap_or_else(|| { out.push(json!({"id": g.id, "slug": g.slug, "name": g.name, "art": g.art, "end": w.c.end, "link": "", "unlinked": false, "muted": true, "drops": []})); out.len() - 1 });
            let row = &mut out[i];
            if w.why == "link" { row["unlinked"] = true.into(); if row["link"] == "" { row["link"] = w.c.link.as_str().into() } }
            if !self.notes.muted.contains(&w.d.id) { row["muted"] = false.into() }
            if let Some(l) = row["drops"].as_array_mut() { l.push(json!({"id": w.d.id, "name": w.d.name, "img": w.d.img, "req": w.d.req, "camp": w.c.name, "why": w.why, "end": w.c.end})) }
        }
        out
    }
}
impl Engine {
    /// Puts away (or brings back) one waiting drop, or all that wait now in a game. Hidden drops have no "!" and no reminders;
    /// Loorek still claims them if it can. A drop earned later shows up as usual.
    pub fn waiting_hide(&self, id: &str, on: bool) {
        let st = &mut *self.lock();
        let ids: Vec<String> = st.waiting_all(now_ms()).iter().filter(|w| w.d.id == id || w.c.game.id == id).map(|w| w.d.id.clone()).collect();
        st.set.hidden_drops.retain(|h| !ids.contains(h));
        if on { st.set.hidden_drops.extend(ids) }
        self.save_settings(st)
    }
    /// Switches the reminders off (or back on) for the drops of a game that are waiting now. A drop earned later reminds again.
    pub fn waiting_mute(&self, game: &str, on: bool) {
        let st = &mut *self.lock();
        let ids: Vec<String> = st.waiting(now_ms()).0.iter().filter(|w| w.c.game.id == game).map(|w| w.d.id.clone()).collect();
        for id in ids { if on { st.notes.muted.insert(id); } else { st.notes.muted.remove(&id); } }
        self.save_notes(&st.notes)
    }
    /// Claims one waiting drop because the user asked for it: ok | link (account not linked) | fail.
    pub fn claim_now(&self, id: &str) -> &'static str {
        let now = now_ms();
        let hit = self.lock().waiting_all(now).iter().find(|w| w.d.id == id).map(|w| (w.c.linked, w.c.id.clone()));
        match hit { None => "fail", Some((false, _)) => "link", Some((_, c)) => if self.claim_drop(&c, id, now) { "ok" } else { "fail" } }
    }
}
