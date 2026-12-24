//! Updates come from the releases of the program's own GitHub repository: every release carries the program file and a small
//! version.json with its version, size and SHA-256. A newer release is downloaded next to the running file, checked against
//! that SHA-256, swapped in, and the program restarts itself in the tray.
use crate::{engine::*, i18n::{say, tr}, net, notify::with, util::*, VERSION};
use sha2::{Digest, Sha256};
use std::{io::{Read, Write}, path::PathBuf, sync::Arc, time::Duration};

const REPO: &str = "https://github.com/Yasaiek/Loorek-Twitch-Kick-Points-Drops";
/// The updater takes its own copy of the program file from the release: GitHub counts every download of an asset, and
/// updates should not inflate the download count of Loorek.exe shown on the project site.
const ASSET: &str = "Loorek-update.bin";
pub const CHANGELOG: &str = include_str!("../CHANGELOG.md");
/// The recent versions in Polish; the window falls back to the full list for the others.
pub const CHANGELOG_PL: &str = include_str!("../CHANGELOG.pl.md");

#[derive(Clone, Default)]
struct Info { version: String, sha256: String, size: u64 }
#[derive(Default)]
pub struct Upd {
    pub state: &'static str, // "" | checking | current | available | downloading | restarting | failed
    checked: i64,
    pub done: i64,       // when this copy started as a freshly installed update
    pub from: String,    // the version it was updated from
    info: Info,
    busy: bool,
    got: u64,            // download progress, for the update screen
}
impl Upd {
    pub fn latest(&self) -> &str { &self.info.version }
    pub fn view(&self) -> J { json!({"state": self.state, "latest": self.info.version, "checked": self.checked, "doneAt": self.done, "from": self.from, "got": self.got, "size": self.info.size}) }
}
fn base() -> String {
    if cfg!(debug_assertions) { let u = env("DROPOMAT_UPDATE"); if !u.is_empty() { return u.trim_end_matches('/').into() } } // tests only
    REPO.into()
}
fn fetch(path: &str, t: u64) -> Result<net::Resp, String> {
    let url = base() + path;
    let r = net::get(&url, Duration::from_secs(t)).map_err(|e| e.to_string())?;
    let h = net::host_of(&r.url);
    if url.starts_with("https://github.com/") && h != "github.com" && !h.ends_with(".githubusercontent.com") { return Err(format!("unexpected download host {h}")) }
    Ok(r)
}
/// Where the newest release's version.json is. The release's page names its tag at once and without limits; "latest/download"
/// can keep giving the previous release for a few minutes after a new one.
fn latest_path() -> String {
    let tag = net::ask("HEAD", &(base() + "/releases/latest"), &[], None, Duration::from_secs(15)).ok().and_then(|r| r.header("Location").rsplit_once("/tag/").map(|x| x.1.to_string())).unwrap_or_default();
    let n = tag.trim_start_matches('v');
    if n.contains('.') && n.bytes().all(|b| b.is_ascii_digit() || b == b'.') { format!("/releases/download/{tag}/version.json") } else { "/releases/latest/download/version.json".into() }
}
/// The newest release; None: nothing released yet.
fn newest() -> Result<Option<Info>, String> {
    let mut r = fetch(&latest_path(), 30)?;
    match r.status { 404 => return Ok(None), 200 => {} s => return Err(format!("HTTP {s}")) }
    let j = r.json(1 << 20).map_err(|e| e.to_string())?;
    let i = Info { version: text(&j["version"]), sha256: text(&j["sha256"]).to_lowercase(), size: num(&j["size"]).max(0) as u64 };
    if i.version.is_empty() || i.sha256.len() != 64 { return Err("bad version.json".into()) }
    Ok(Some(i))
}

impl Engine {
    pub fn update_loop(self: &Arc<Self>) {
        let mut wait = 20 * SEC;
        while !self.quit.wait(Duration::from_millis(iv(wait) as u64)) { self.update_check(false); wait = 6 * HOUR }
    }
    /// Looks for a newer release; with automatic updates on (or install) it installs it right away.
    pub fn update_check(self: &Arc<Self>, install: bool) {
        let (auto, known) = {
            let st = &mut *self.lock();
            if std::mem::replace(&mut st.upd.busy, true) { return }
            (st.set.auto_update, matches!(std::mem::replace(&mut st.upd.state, "checking"), "available" | "downloading"))
        };
        let got = newest();
        let info = {
            let u = &mut self.lock().upd;
            (u.busy, u.checked) = (false, now_ms());
            match got {
                Ok(Some(i)) if newer(&i.version, VERSION) => { u.state = "available"; u.info = i.clone(); Some(i) }
                Ok(_) => { u.state = "current"; None }
                Err(x) => { u.state = "failed"; self.log.debug(format!("update check: {x}")); None }
            }
        };
        match info { Some(i) if auto || install => self.update_apply(i), Some(i) if !known => self.notify("update", tr("ntf.updT"), with(tr("ntf.updB"), &[("v", &i.version)]), ""), _ => {} }
    }
    fn update_apply(self: &Arc<Self>, i: Info) {
        {
            let u = &mut self.lock().upd;
            if std::mem::replace(&mut u.busy, true) { return }
            (u.state, u.got) = ("downloading", 0);
        }
        self.log.info(say("L.updFound", &[&i.version]));
        let r = self.update_install(&i);
        let u = &mut self.lock().upd;
        u.busy = false;
        match r { Ok(()) => { u.state = "restarting"; self.log.ok(say("L.updRestart", &[&i.version])) } Err(x) => { u.state = "failed"; self.log.warn(say("L.updFail", &[&x])) } }
    }
    fn update_install(self: &Arc<Self>, i: &Info) -> Result<(), String> {
        let io = |e: std::io::Error| e.to_string();
        let mut r = fetch(&format!("/releases/download/v{}/{ASSET}", i.version), 60)?;
        if r.status != 200 { return Err(format!("HTTP {}", r.status)) }
        let (exe, tmp, old) = (exe(), beside(".new"), beside(".old"));
        let loaded = (|| {
            let mut f = std::fs::File::create(&tmp).map_err(io)?;
            let (mut h, mut b, mut n) = (Sha256::new(), vec![0u8; 65536], 0u64);
            loop {
                let k = r.read(&mut b).map_err(io)?;
                if k == 0 { break }
                n += k as u64;
                if n > 300 << 20 { return Err("too big".into()) }
                h.update(&b[..k]);
                f.write_all(&b[..k]).map_err(io)?;
                self.lock().upd.got = n;
            }
            f.sync_all().map_err(io)?;
            if i.size > 0 && n != i.size { return Err(format!("size {n}, expected {}", i.size)) }
            if hex(&h.finalize()) != i.sha256 { return Err("checksum mismatch".to_string()) }
            Ok(())
        })();
        if let Err(x) = loaded { let _ = std::fs::remove_file(&tmp); return Err(x) }
        // a running program file cannot be overwritten, but it can be renamed
        let _ = std::fs::remove_file(&old);
        if let Err(x) = std::fs::rename(&exe, &old) { let _ = std::fs::remove_file(&tmp); return Err(io(x)) }
        let back = |x: std::io::Error| { let _ = std::fs::remove_file(&exe); let _ = std::fs::rename(&old, &exe); let _ = std::fs::remove_file(&tmp); io(x) };
        std::fs::rename(&tmp, &exe).map_err(back)?;
        self.lock().upd.state = "restarting";
        nap_ms(700); // an open panel shows "installing and restarting" before the switch
        self.restart("--updated").map_err(back)
    }
}
fn beside(s: &str) -> PathBuf { let mut p = exe().into_os_string(); p.push(s); p.into() }
/// Removes what the previous version left behind after an update.
pub fn cleanup() {
    let _ = std::fs::remove_file(beside(".new"));
    let old = beside(".old");
    spawn(move || for _ in 0..10 { if !old.exists() || std::fs::remove_file(&old).is_ok() { return } nap_ms(2000) });
}
