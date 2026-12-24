"""Starts a built Loorek.exe with everything it writes in a temporary folder and a pretend Twitch and Kick (tools/mock.py), and
checks that it works: the panel's page, signing in, watching, earning and claiming a drop, a setting, a second start, taking over
from the previous version (as after an update) and quitting.
Usage: python tools/check.py Loorek.exe 0.11.0 [the previous Loorek.exe]"""
import http.client, json, os, shutil, subprocess, sys, tempfile, time
exe, version, old = sys.argv[1], sys.argv[2], (sys.argv + [""])[3]
root = tempfile.mkdtemp(); key = "0123456789abcdef" * 2; port = 47999; web = 47990; mine = os.path.join(root, "Loorek.exe")
data = open(exe, "rb").read().lower()
for dll in (b"vcruntime140", b"msvcp140"):
    assert dll + b".dll" not in data, dll.decode() + " would have to be installed"
for d in ("local", "roaming", "home", "data"): os.makedirs(os.path.join(root, d))
game = {"id": "g1", "slug": "space-game", "name": "Space Game", "art": ""}
json.dump({"autoUpdate": False, "stats": False, "statsInit": True, "stallMin": 20, "channels": [{"login": "alfa", "name": "Alfa", "on": True}], "queue": [game]}, open(os.path.join(root, "data", "loorek-settings.json"), "w"))
at = f"http://127.0.0.1:{web}"
env = dict(os.environ, LOCALAPPDATA=root + r"\local", APPDATA=root + r"\roaming", USERPROFILE=root + r"\home", DROPOMAT_DATA=root + r"\data", DROPOMAT_PORT=str(port), DROPOMAT_KEY=key, DROPOMAT_NO_WINDOW="1", DROPOMAT_FAST="40", DROPOMAT_BROWSER=os.path.join(os.environ["SystemRoot"], "System32", "where.exe"),
           DROPOMAT_SPADE=at + "/spade", DROPOMAT_ENDPOINTS=json.dumps(dict(gql=at + "/gql", id=at, www=at, usher=at, irc=f"plain:127.0.0.1:{web + 1}", kick=at + "/kick", kickws=at + "/kickws")))
def ask(method, path, body=None):
    c = http.client.HTTPConnection("127.0.0.1", port, timeout=10)
    c.request(method, path, body and json.dumps(body), {"X-Dropomat-Key": key}); r = c.getresponse(); b = r.read(); c.close()
    assert r.status == 200, (path, r.status, b[:200]); return b
def op(name, **k): return json.loads(ask("POST", "/api/op", {"op": name, **k}))
def state(want=version, until=lambda s: True, tries=300, what=""):
    s = None
    for _ in range(tries):
        try:
            s = json.loads(ask("GET", "/api/state"))
            if s["version"] == want and until(s): return s
        except OSError: pass
        time.sleep(.1)
    raise SystemExit(f"{what or 'version ' + want + ' did not start'}: {json.dumps(s)[:1500]}")
mock = subprocess.Popen([sys.executable, os.path.join(os.path.dirname(os.path.abspath(__file__)), "mock.py"), str(web)], stdout=subprocess.PIPE); mock.stdout.readline()
try:
    if old:
        shutil.copy(old, mine); p = subprocess.Popen([mine, "--tray"], env=env)
        for _ in range(150):
            try: was = json.loads(ask("GET", "/api/state"))["version"]; break
            except OSError: time.sleep(.1)
        # what the updater does: the running file is renamed, the new one put in its place and started, the old one ends
        os.rename(mine, mine + ".old"); shutil.copy(exe, mine)
        n = subprocess.Popen([mine, "--tray", "--updated"], env=dict(env, DROPOMAT_FROM=was, DROPOMAT_GEN="4")); time.sleep(.5); p.kill(); p = n
        s = state(); assert s["update"]["from"] == was and s["update"]["doneAt"] and s["winGen"] == 4, s["update"]
        print("took over from", was)
    else:
        shutil.copy(exe, mine); p = subprocess.Popen([mine, "--tray"], env=env); s = state()
    assert s["settings"]["stallMin"] == 20 and s["auth"]["state"] != "ok", s["settings"]
    page = ask("GET", "/panel?g=1").decode(); assert key in page and "__KEY__" not in page
    assert op("token", login="goodtoken" * 3) == {"ok": True, "result": "ok"}  # not a key Twitch knows
    state(until=lambda s: s["auth"]["state"] not in ("ok", "checking", "login"), what="a wrong key is taken")
    op("token", login="https://www.twitch.tv/#access_token=goodtoken&scope=")
    s = state(until=lambda s: s["auth"]["state"] == "ok" and s["points"]["watching"] and s["drops"]["current"], what="nothing is watched")
    assert s["auth"]["login"] == "viewer" and s["drops"]["current"]["game"] == "Space Game", s["auth"]
    op("kickToken", login="1234|kicktokenkicktokenkicktoken"); op("kickAdd", login="kalfa")
    state(until=lambda s: s["kick"]["state"] == "ok" and any(c["watching"] for c in s["kick"]["channels"]), what="Kick is not watched")
    state(until=lambda s: any(d["claimed"] for q in s["drops"]["queue"] for d in q["drops"]) and s["points"]["claims"], what="no drop or bonus was claimed")
    assert op("history")["items"][0]["name"] == "Helmet"
    op("settings", patch={"stallMin": 25}); s = state(); assert s["settings"]["stallMin"] == 25
    assert subprocess.run([mine], env=env, timeout=15).returncode == 0, "a second start stays"
    assert state()["winGen"] > s["winGen"], "a second start does not show the panel"
    if old: assert not os.path.exists(mine + ".old"), "the old file stays"
    op("quit"); assert p.wait(15) == 0, "quitting fails"
    assert not os.path.exists(os.path.join(root, "data", "instance.json"))
finally:
    mock.kill()
    if p.poll() is None: p.kill()
time.sleep(.5); shutil.rmtree(root, ignore_errors=True)
print("Loorek", version, "works,", len(data), "bytes")
