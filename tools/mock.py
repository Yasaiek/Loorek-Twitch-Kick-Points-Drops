#!/usr/bin/env python3
"""A pretend Twitch and Kick, as much of them as Loorek talks to. Development and tests only.

  python tools/mock.py 8799
  set DROPOMAT_ENDPOINTS={"gql":"http://127.0.0.1:8799/gql","id":"http://127.0.0.1:8799","www":"http://127.0.0.1:8799",
      "usher":"http://127.0.0.1:8799","irc":"plain:127.0.0.1:8800","kick":"http://127.0.0.1:8799/kick","kickws":"http://127.0.0.1:8799/kickws"}
  set DROPOMAT_SPADE=http://127.0.0.1:8799/spade
  set DROPOMAT_FAST=20          (every waiting time shorter)
  set DROPOMAT_DATA=<a folder>  (never the real one)

The keys it accepts: "goodtoken" (Twitch) and "1234|kicktokenkicktokenkicktoken" (Kick)."""
import base64, colorsys, hashlib, json, os, socketserver, struct, sys, threading, time, traceback, zlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, urlsplit

PORT = int(sys.argv[1]) if len(sys.argv) > 1 else 8799
BASE = f"http://127.0.0.1:{PORT}"
env = os.environ.get
L = threading.RLock()
KICK_KEY = "1234|kicktokenkicktokenkicktoken"
START = time.time()
# MOCK_QUEST_MODE: "" = the reward must be claimed; "auto" = Twitch grants it by itself and keeps saying IN_PROGRESS with a full
# counter until the day's window ends; "stuck" = watching never moves the group the account has, while the watching session
# reports another, not started group with ever more minutes.
MODE, MULTI, GAP = env("MOCK_QUEST_MODE", ""), env("MOCK_QUEST_CATS") == "multi", float(env("MOCK_QUEST_GAP", "12"))
GOAL, DAYS, STEP, BONUS = 2, 3, float(env("MOCK_STEP", "0.25")), 4  # STEP: minutes of drop progress per playlist reading


def ts(t): return time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(t))
def drop(i, name, req, benefit, pre=()): return dict(id=i, name=name, req=req, pre=list(pre), benefit=benefit, cur=0.0, claimed=False, touched=False)
def chan(login, game, live, viewers, *drops): return dict(id="id-" + login, login=login, name=login.capitalize(), live=live, game=game, viewers=viewers, balance=1000, claim="", touches=0, last=0, spade=0, drops=list(drops))
def kchan(n, slug, name, live, points=0): return dict(id=500 + n, user=600 + n, stream=9000 + n, slug=slug, name=name, live=live, points=points, events=0)


GAMES = {i: dict(id=i, name=n, slug=n.lower().replace(" ", "-")) for i, n in [("g1", "Space Game"), ("g2", "Farm Story"), ("g3", "Unlinked Quest"), ("g4", "Neon Coast")]}
CAMPS = [
    dict(id="c1", name="Space Drops", game="g1", linked=True, acl=[], drops=[drop("d1", "Helmet", 2, "b1"), drop("d2", "Suit", 3, "b2", ["d1"])]),
    dict(id="c2", name="Quest Drops", game="g3", linked=False, acl=[], drops=[drop("d9", "Sword", 60, "b9")]),
    dict(id="c3", name="Farm Drops", game="g2", linked=True, acl=["beta"], drops=[drop("d3", "Tractor", 2, "b3")]),
]
CHANS = {c["login"]: c for c in [chan("alfa", "g1", True, 500), chan("beta", "g2", True, 300, "c3"), chan("gamma", "g2", False, 0), chan("delta", "g1", True, 900, "c1"), chan("epsilon", "g1", True, 200, "c1"),
                                 chan("zeta", "g4", True, 700, "quest")]}  # zeta: drops are on, but its only campaign is the reward campaign
KICK = {c["slug"]: c for c in [kchan(1, "kalfa", "KAlfa", True, 200), kchan(2, "kbeta", "KBeta", True, 50), kchan(3, "kgamma", "KGamma", False), kchan(4, "kdelta", "KDelta", True)]}
QUEST = dict(cur=0.0, grants=0, status="", next=0)  # a daily chest on game g4
AWARDED, JOINS = {}, set()
N = dict(claimsPts=0, claimsDrop=0, questClaims=0, dash=0, gql=0, heads=0, kshakes=0)
CTL = dict(kmode="good")  # good: the session cookie is the key; hdr: only the request header is


def by_id(i): return next((c for c in CHANS.values() if c["id"] == i), None)
def camp(i): return next((c for c in CAMPS if c["id"] == i), None)
def current(c):
    """The first unfinished drop of a campaign whose preconditions are claimed."""
    done = {d["id"] for d in c["drops"] if d["claimed"]}
    return next((d for d in c["drops"] if not d["claimed"] and d["cur"] < d["req"] and all(p in done for p in d["pre"])), None)
def game_json(i, cover=True):
    g = GAMES[i]
    r = dict(id=g["id"], name=g["name"], displayName=g["name"], slug=g["slug"])
    if cover: r["boxArtURL"] = f"{BASE}/art/{i}-{{width}}x{{height}}.jpg"
    return r
def camp_json(c, detail, own):
    r = dict(id=c["id"], name=c["name"], status="ACTIVE", game=game_json(c["game"], not (detail or own)), startAt=ts(START - 86400), endAt=ts(START + 3 * 86400), accountLinkURL="https://example.com/link/" + c["id"], self=dict(isAccountConnected=c["linked"]))
    if detail or own:
        r["timeBasedDrops"] = l = []
        for d in c["drops"]:
            x = dict(id=d["id"], name=d["name"], requiredMinutesWatched=d["req"], preconditionDrops=[dict(id=p) for p in d["pre"]], startAt=ts(START - 86400), endAt=ts(START + 3 * 86400),
                     benefitEdges=[dict(benefit=dict(id=d["benefit"], name=d["name"], imageAssetURL=f"{BASE}/art/{d['benefit']}.png"))])
            if own: x["self"] = dict(currentMinutesWatched=int(d["cur"]), isClaimed=d["claimed"], dropInstanceID=f"1001#{c['id']}#{d['id']}", hasPreconditionsMet=True)
            l.append(x)
    if detail: r["allow"] = dict(isEnabled=True, channels=[dict(id=CHANS[a]["id"], name=a, displayName=CHANS[a]["name"]) for a in c["acl"]] or None)
    return r


def op(name, v):
    q, now = QUEST, time.time()
    if name == "VideoPlayerStreamInfoOverlayChannel":
        c = CHANS.get(v.get("channel"))
        return dict(user=c and dict(id=c["id"], displayName=c["name"], stream=dict(id="st-" + c["login"], viewersCount=c["viewers"]) if c["live"] else None, profileImageURL=f"{BASE}/art/user-{c['login']}.png", broadcastSettings=dict(title="t", game=game_json(c["game"]))))
    if name == "ChannelPointsContext":
        c = CHANS.get(v.get("channelLogin"))
        return dict(community=c and dict(id=c["id"], channel=dict(self=dict(communityPoints=dict(balance=c["balance"], availableClaim=dict(id=c["claim"]) if c["claim"] else None)))))
    if name == "ClaimCommunityPoints":
        i = v.get("input", {}); c = by_id(i.get("channelID"))
        if not c or not c["claim"] or c["claim"] != i.get("claimID"): raise LookupError("claim not found")
        c["claim"] = ""; c["balance"] += 50; N["claimsPts"] += 1
        return dict(claimCommunityPoints=dict(claim=dict(id=i["claimID"])))
    if name == "PlaybackAccessToken": return dict(streamPlaybackAccessToken=dict(value=json.dumps(dict(channel=v.get("login"))), signature="sig"))
    if name == "Inventory":  # a fully claimed campaign leaves the in-progress list
        l = [camp_json(c, False, True) for c in CAMPS if any(d["touched"] for d in c["drops"]) and not all(d["claimed"] for d in c["drops"])]
        return dict(currentUser=dict(inventory=dict(dropCampaignsInProgress=l or None, gameEventDrops=[dict(id=b, lastAwardedAt=ts(t)) for b, t in AWARDED.items()] or None)))
    if name == "ViewerDropsDashboard":
        N["dash"] += 1
        return dict(currentUser=dict(dropCampaigns=[camp_json(c, False, False) for c in CAMPS]))
    if name == "DropCampaignDetails":
        c = camp(v.get("dropID"))
        return dict(user=dict(dropCampaign=c and camp_json(c, True, False)))
    if name == "DropCurrentSessionContext":
        c, s = by_id(v.get("channelID")), None
        if c and now - c["last"] <= 5:
            if c["game"] == "g4" and MODE == "stuck": s = dict(dropID="QG0", currentMinutesWatched=250 + c["touches"] // 4, requiredMinutesWatched=GOAL)  # minutes pile up on a group the account has not started
            else:
                d = next((d for x in map(camp, c["drops"]) if x and x["linked"] for d in [current(x)] if d), None)
                s = d and dict(dropID=d["id"], currentMinutesWatched=int(d["cur"]), requiredMinutesWatched=d["req"])
        return dict(currentUser=dict(dropCurrentSession=s))
    if name == "DropsHighlightService_AvailableDrops":
        c = by_id(v.get("channelID"))
        return dict(channel=dict(viewerDropCampaigns=[dict(id=i) for i in c["drops"]] if c else None))
    if name == "DirectoryPage_Game":
        return dict(game=dict(streams=dict(edges=[dict(node=dict(id="st-" + c["login"], viewersCount=c["viewers"], title="t", broadcaster=dict(id=c["id"], login=c["login"], displayName=c["name"]), game=game_json(c["game"])))
                                                  for c in CHANS.values() if c["live"] and c["drops"] and GAMES[c["game"]]["slug"] == v.get("slug")])))
    if name == "DirectoryGameRedirect":
        g = next((g for g in GAMES.values() if g["name"] == v.get("name")), None)
        return dict(game=g and dict(slug=g["slug"]))
    if name == "DropsPage_ClaimDropRewards":
        p = str(v.get("input", {}).get("dropInstanceID")).split("#")
        ok = lambda s="ELIGIBLE_FOR_ALL": dict(claimDropRewards=dict(status=s))
        if len(p) == 3 and p[1] == "Q1":
            N["questClaims"] += 1
            if MODE: return ok()  # nothing to claim there, yet Twitch answers as if all were well
            if p[2] == "QG1" and q["status"] == "CLAIMABLE":
                q["status"], q["next"] = "CLAIMED", now + GAP
                q["grants"] += 1; N["claimsDrop"] += 1
                return ok()
        c = camp(p[1]) if len(p) == 3 else None
        for d in c["drops"] if c else []:
            if d["id"] == p[2] and d["cur"] >= d["req"]:
                was, d["claimed"] = d["claimed"], True
                AWARDED[d["benefit"]] = now; N["claimsDrop"] += 1
                return ok("DROP_INSTANCE_ALREADY_CLAIMED" if was else "ELIGIBLE_FOR_ALL")
        return dict(claimDropRewards=None)
    raise LookupError("PersistedQueryNotFound")


def query(q, v):
    """Plain queries: Twitch's own reward campaigns and the searches behind the suggestions."""
    s, now = QUEST, time.time()
    if "rewardCampaignsAvailableToUser" in q:
        cat = lambda i, n: dict(id=i, displayName=n, slug=n.lower().replace(" ", "-"), boxArtURL=f"{BASE}/art/{i}-{{width}}x{{height}}.jpg")
        coast = cat("g4", "Neon Coast")
        cats = [cat("g9", "Empty Bay"), coast] if MULTI else [coast]  # several categories; nobody streams the first one
        need = lambda m, subs=0: dict(minuteWatchedGoal=m, subsGoal=subs, turboSubsGoal=0, eventTriggerGoal=0)
        reward = lambda i, n: dict(id=i, name=n, thumbnailImage=dict(image1xURL=f"{BASE}/art/{i}.png"))
        return dict(rewardCampaignsAvailableToUser=[dict(id="Q1", name="Neon Launch Celebration", brand="Twitch", isSitewide=True, game=None, startsAt=ts(START - 3600), endsAt=ts(START + 2 * 86400), aboutURL=BASE + "/about-quest",
            summary="Unlock three Neon badges by watching Neon Coast streamers for two minutes each day on three different days.",
            rewardGroups=[dict(id="QG0", unlockRequirements=need(GOAL), categories=cats, rewards=[reward("qg0", "Ghost Stage")]),
                          dict(id="QG1", unlockRequirements=need(GOAL), categories=cats, rewards=[reward("qb1", "Purple Chain"), reward("qb2", "Bronze Chain"), reward("qb3", "Silver Chain")]),
                          dict(id="QG2", unlockRequirements=need(0, 3), categories=[coast], rewards=[reward("qe1", "Sub Emote")])])])
    if "viewerRewardDropCampaignsInProgress" in q:
        l = []
        if s["status"] or s["grants"] or MODE == "stuck":
            me = dict(status="IN_PROGRESS" if MODE else s["status"] or "CLAIMED", currentMinutesWatched=int(s["cur"]), currentSubs=0, grantCount=s["grants"], nextEligibleAt=None, currentWindow=None)
            if not MODE: me["currentWindow"] = dict(expiresAt=ts(now + 3600))
            if s["next"] and MODE: me["currentWindow"] = dict(expiresAt=ts(s["next"]))
            if s["next"] and not MODE and s["grants"] < DAYS: me["nextEligibleAt"] = ts(s["next"])
            l.append(dict(id="Q1", rewardGroups=[dict(id="QG1", name="Neon Chest", self=me, rewards=[])]))
        return dict(currentUser=dict(inventory=dict(viewerRewardDropCampaignsInProgress=l, completedRewardCampaigns=[dict(id="Q1")] if s["grants"] >= DAYS else [])))
    word = str(v.get("q")).lower()
    if "searchUsers" in q:
        return dict(searchUsers=dict(edges=[dict(node=dict(id=c["id"], login=c["login"], displayName=c["name"], profileImageURL=f"{BASE}/art/user-{c['login']}.png", stream=dict(id="s" + c["id"]) if c["live"] else None, followers=dict(totalCount=1000 * len(c["login"]))))
                                            for c in CHANS.values() if word in c["login"]]))
    more = [dict(id="g77", name="Nowhere Kings", slug="nowhere-kings"), dict(id="g78", name="Nowhere Kings II", slug="nowhere-kings-ii")]
    return dict(searchCategories=dict(edges=[dict(node=dict(g, displayName=g["name"], boxArtURL=f"{BASE}/art/{g['id']}-144x192.jpg")) for g in sorted([*GAMES.values(), *more], key=lambda g: g["name"]) if word in g["name"].lower()]))


def touched(c):
    """The player read the stream's playlist: a quarter of a minute watched."""
    q, now = QUEST, time.time()
    c["touches"] += 1; c["last"] = now
    if c["game"] == "g4" and MODE != "stuck" and q["grants"] < DAYS:
        if MODE == "auto":
            if q["next"] and now >= q["next"]: q["cur"], q["next"] = 0, 0  # the day's window ended: the counter starts again
            if not q["next"]:
                q["status"] = "IN_PROGRESS"; q["cur"] += STEP
                if q["cur"] >= GOAL: q["cur"], q["next"] = GOAL, now + GAP; q["grants"] += 1  # granted without a claim
        else:
            if q["status"] == "CLAIMED" and now >= q["next"]: q["status"], q["cur"] = "", 0  # the next day has opened
            if q["status"] in ("", "IN_PROGRESS"):
                q["status"] = "IN_PROGRESS"; q["cur"] += STEP
                if q["cur"] >= GOAL: q["cur"], q["status"] = GOAL, "CLAIMABLE"
    for x in map(camp, c["drops"]):
        if x and x["linked"]:
            d = current(x)
            if d: d["cur"], d["touched"] = min(d["cur"] + STEP, d["req"]), True
            break


def picture(path):
    """A plain coloured PNG, the same for the same address."""
    r, g, b = (int(x * 255) for x in colorsys.hls_to_rgb(zlib.crc32(path.encode()) % 360 / 360, .45, .6))
    w, h = (48, 64) if path.endswith(".jpg") else (48, 48)
    light = [min(c + 60, 255) for c in (r, g, b)]
    raw = b"".join(b"\0" + b"".join(bytes([r, g, b] if (x // 12 + y // 12) % 2 else light) for x in range(w)) for y in range(h))
    part = lambda t, d: struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d))
    return b"\x89PNG\r\n\x1a\n" + part(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + part(b"IDAT", zlib.compress(raw)) + part(b"IEND", b"")


STYLE = '<body style="font:16px system-ui;background:#18181b;color:#fff;padding:40px">'
class Web(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def log_message(self, *a): pass
    def out(self, b="", code=200, kind="text/html; charset=utf-8", **head):
        if not isinstance(b, (bytes, str)): b, kind = json.dumps(b), "application/json"
        b = b if isinstance(b, bytes) else b.encode()
        self.send_response(code)
        for k, v in dict(head, **{"Content-Type": kind, "Content-Length": str(len(b))}).items(): self.send_header(k.replace("_", "-"), v)
        self.end_headers()
        if self.command != "HEAD": self.wfile.write(b)
    def do_HEAD(self): self.do_GET()
    def do_POST(self): self.do_GET()
    def do_GET(self):
        n = int(self.headers.get("Content-Length") or 0)
        body = self.rfile.read(n) if n else b""
        if self.path.startswith("/kickws/viewer/v1/connect"): return self.socket()
        with L: self.route(urlsplit(self.path), body)
    def route(self, u, body):
        p, arg, auth = u.path, {k: v[0] for k, v in parse_qs(u.query).items()}, self.headers.get("Authorization")
        twitch, kick = auth == "OAuth goodtoken", auth == "Bearer " + KICK_KEY
        if p == "/oauth2/validate": return self.out(dict(client_id="kd1unb4b3q4t58fwlpcbzcbnm76a8fp", login="viewer", user_id="1001", expires_in=5000000)) if twitch else self.out(dict(status=401, message="invalid access token"), 401)
        if p == "/gql":
            if not twitch: return self.out(dict(error="Unauthorized", status=401, message='The "Authorization" token is invalid.'), 401)
            ops = json.loads(body); N["gql"] += 1
            one = ops if isinstance(ops, dict) else ops[0] if len(ops) == 1 else {}
            if one.get("query"): return self.out(dict(data=query(one["query"], one.get("variables") or {})))
            res = []
            for o in ops if isinstance(ops, list) else [ops]:
                x = dict(extensions=dict(operationName=o.get("operationName")))
                try: x["data"] = op(o.get("operationName"), o.get("variables") or {})
                except LookupError as e: x["data"], x["errors"] = None, [dict(message=e.args[0])]
                res.append(x)
            return self.out(res)
        if p.startswith("/api/channel/hls/"):
            c = CHANS.get(p[17:].removesuffix(".m3u8"))
            if not c or not c["live"]: return self.out([dict(error="Can not find channel", error_code="transcode_does_not_exist")], 404)
            return self.out(f"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=6000000\n{BASE}/hls/{c['login']}/best.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=230000\n{BASE}/hls/{c['login']}/low.m3u8\n")
        if p.startswith("/hls/"):
            c = CHANS.get(p.split("/")[2])
            if not c or not c["live"]: return self.out(code=404)
            if self.command == "HEAD": N["heads"] += 1; return self.out()
            touched(c)
            return self.out("#EXTM3U\n" + "".join(f"#EXTINF:2.0,\n{BASE}/hls/{c['login']}/chunk{i}.ts\n" for i in range(5)))
        if p == "/spade":
            ev = json.loads(base64.b64decode(parse_qs(body.decode()).get("data", ["W10="])[0]))
            v = ev[0]["properties"] if ev else {}
            c = CHANS.get(v.get("channel"))
            # like Twitch: a report that does not say it comes from the web player on a channel page is accepted but does not count
            if c and v.get("player") == "site" and v.get("location") == "channel":
                c["spade"] += 1; c["balance"] += 10
                if not c["claim"] and c["spade"] % BONUS == 0: c["claim"] = f"claim-{c['login']}-{c['spade']}"
            return self.out(code=204)
        if p == "/login":
            return self.out(f"<!doctype html><title>Log In - Twitch (mock)</title>{STYLE}<h2>Twitch (mock)</h2><button id=b>Log In</button><script>const go=()=>{{location.href='/#access_token=goodtoken&scope=&token_type=bearer'}};b.onclick=go;if({json.dumps(env('MOCK_AUTOLOGIN') == '1')})setTimeout(go,1500)</script>")
        if p.startswith("/upd/releases/"):  # for the updater: files from the folder named by MOCK_UPD_DIR
            f = os.path.join(env("MOCK_UPD_DIR", "-"), p.rsplit("/", 1)[1])
            return self.out(open(f, "rb").read(), kind="application/octet-stream") if os.path.isfile(f) else self.out(code=404)
        if p.startswith("/kick"): return self.kick(p, arg, kick)
        if p.startswith("/ctl/"): return self.ctl(p[5:], arg)
        if p.startswith("/art/"): return self.out(picture(p), kind="image/png")
        if p == "/": return self.out("<html>twitch mock</html>", Set_Cookie="unique_id=mockdevice0123456789abcdef012345")
        self.out('<html><script>window.__twilightSettings={"spade_url":"https://video-edge.mock/track/abc"}</script></html>')  # a channel page with the address the player reports to
    def kick(self, p, arg, ok):
        pic = lambda c: f"{BASE}/art/kuser-{c['slug']}.png"
        if p == "/kick/": return self.out(f"<!doctype html><title>Kick (mock)</title>{STYLE}<h2>Kick (mock)</h2><button data-testid=login style='display:none'>hidden twin</button><button id=b data-testid=login>Log In</button><script>b.onclick=()=>{{location.href='/kick/dologin'}}</script>")
        if p == "/kick/dologin": return self.out(code=302, Location="/kick/home", Set_Cookie=f"session_token={'9999%7Cnotthekeynotthekeynotthekey' if CTL['kmode'] == 'hdr' else KICK_KEY.replace('|', '%7C')}; Path=/; HttpOnly")
        if p == "/kick/home": return self.out(f"<!doctype html><title>Kick (mock)</title>{STYLE}<h2>Signed in</h2><script>fetch('/kick/api/v1/user',{{headers:{{Authorization:'Bearer {KICK_KEY}'}}}})</script>")
        if p == "/kick/api/search":
            return self.out(dict(categories=[], channels=[dict(id=c["id"], slug=c["slug"], isLive=c["live"], followersCount=4200, user=dict(id=c["user"], username=c["name"], profilePic=pic(c))) for c in KICK.values() if arg.get("searched_word", "").lower() in c["slug"]]))
        if p == "/kick/api/v1/user": return self.out(dict(id=77, username="viewer_k")) if ok else self.out(dict(message="Unauthenticated."), 401)
        if p.startswith("/kick/api/v2/channels/"):
            x = p[22:].split("/"); c = KICK.get(x[0])
            if not c or not ok: return self.out(code=401 if c else 404)
            if x[1:] == ["points"]: return self.out(dict(data=dict(points=c["points"])))
            return self.out(dict(id=c["id"], user_id=c["user"], slug=c["slug"], user=dict(id=c["user"], username=c["name"], profile_pic=pic(c)), livestream=dict(id=c["stream"], is_live=True, categories=[dict(name="Just Chatting")]) if c["live"] else None))
        if p == "/kickws/viewer/v1/token":
            room = self.headers.get("X-Chatroom")
            return self.out(dict(data=dict(token="wst-" + room))) if ok and room else self.out(code=401)
        self.out(code=404)
    def ctl(self, what, a):
        on = a.get("on") == "1"
        if what == "live" and a.get("ch") in CHANS: CHANS[a["ch"]]["live"] = on
        if what == "klive" and a.get("ch") in KICK: KICK[a["ch"]]["live"] = on
        if what == "kmode": CTL["kmode"] = a.get("m")
        if what == "link" and camp(a.get("camp")): camp(a["camp"])["linked"] = on  # the game account gets linked
        if what == "cur":  # ?drop=d9&min=60: minutes watched of a drop
            for d in (d for c in CAMPS for d in c["drops"] if d["id"] == a.get("drop")): d["cur"], d["touched"] = float(a["min"]), True
        if what == "award": AWARDED[a["id"]] = time.time() - float(a.get("ago", 0))
        self.out(dict(N, kick=KICK, channels=CHANS, drops={d["id"]: dict(cur=d["cur"], claimed=d["claimed"]) for c in CAMPS for d in c["drops"]}, joins=sorted(JOINS), quest=QUEST) if what == "state" else {})
    def socket(self):
        """Kick's viewer connection (a web socket)."""
        self.close_connection = True
        if not parse_qs(urlsplit(self.path).query).get("token", [""])[0].startswith("wst-"): return self.out(code=401)
        self.send_response(101)
        for k, v in dict(Upgrade="websocket", Connection="Upgrade", **{"Sec-WebSocket-Accept": base64.b64encode(hashlib.sha1((self.headers["Sec-WebSocket-Key"] + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode()).digest()).decode()}).items(): self.send_header(k, v)
        self.end_headers()
        while True:
            h = self.rfile.read(2)
            if len(h) < 2 or h[0] & 15 == 8: return
            n = h[1] & 127
            if n > 125: n = int.from_bytes(self.rfile.read(2 if n == 126 else 8), "big")
            mask = self.rfile.read(4)
            m = json.loads(bytes(b ^ mask[i % 4] for i, b in enumerate(self.rfile.read(n))) or b"{}")
            with L:
                if m.get("type") == "ping": self.wfile.write(b"\x81\x0f" + b'{"type":"pong"}'); self.wfile.flush()
                if m.get("type") == "channel_handshake": N["kshakes"] += 1
                if m.get("type") == "user_event":
                    x = m["data"]["message"]
                    for c in KICK.values():
                        if c["id"] == x.get("channel_id") and c["live"] and c["stream"] == x.get("livestream_id") and x.get("name") == "tracking.user.watch.livestream":
                            c["events"] += 1
                            if c["events"] % 3 == 0: c["points"] += 10


class Chat(socketserver.StreamRequestHandler):
    def handle(self):
        say = lambda s: self.wfile.write(s.encode() + b"\r\n")
        for line in self.rfile:
            w = line.decode().strip().split(" ")
            if w[0] == "PASS" and w[1] != "oauth:goodtoken": return say(":tmi.twitch.tv NOTICE * :Login authentication failed")
            if w[0] == "NICK": say(f":tmi.twitch.tv 001 {w[1]} :Welcome, GLHF!")
            if w[0] == "JOIN": JOINS.add(w[1][1:])
            if w[0] == "PART": JOINS.discard(w[1][1:])
            if w[0] == "PING": say("PONG :tmi.twitch.tv")


def quiet(self, *a):
    """A closed connection is nothing to report; anything else is a mistake in this file."""
    if not isinstance(sys.exc_info()[1], ConnectionError): traceback.print_exc()


if __name__ == "__main__":
    socketserver.BaseServer.handle_error = quiet
    socketserver.ThreadingTCPServer.allow_reuse_address = False
    chat = socketserver.ThreadingTCPServer(("127.0.0.1", PORT + 1), Chat); chat.daemon_threads = True
    threading.Thread(target=chat.serve_forever, daemon=True).start()
    print("mock twitch on", BASE, flush=True)
    ThreadingHTTPServer(("127.0.0.1", PORT), Web).serve_forever()
