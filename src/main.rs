#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![recursion_limit = "256"]
//! Loorek by Yasaiek: Twitch drops and channel points, and Kick's points. The panel is a page (ui/index.html) in a browser app
//! window, served by this program.
mod campaign;
mod chat;
mod discord;
mod drops;
mod engine;
mod history;
mod i18n;
mod json;
mod kick;
mod location;
mod login;
mod net;
mod notify;
mod quiet;
mod search;
mod server;
mod settings;
mod trayview;
mod traywin;
mod twitch;
mod update;
mod usage;
mod util;
mod win;
mod ws;

use std::{net::TcpListener, path::{Path, PathBuf}, sync::atomic::Ordering, time::Duration};
use util::*;

pub const APP: &str = "Loorek";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const SITE: &str = "https://yasaiek.github.io/Loorek-Twitch-Kick-Points-Drops/";
const PORT: u16 = 47616;

fn main() {
    let has = |a: &str| std::env::args().skip(1).any(|x| x == a);
    let (tray_only, updated, moved) = (has("--tray"), has("--updated"), has("--moved")); // moved: restarted after the data folder was changed in the settings
    exe();
    // everything the program keeps lives in %LOCALAPPDATA%\Yasaiek\Loorek, or where the settings say
    let fixed = env("DROPOMAT_DATA");
    let dir = if fixed.is_empty() { location::data_dir_in(&location::data_root()) } else { PathBuf::from(&fixed) };
    if let Some(n) = env("DROPOMAT_FAST").parse().ok().filter(|n| *n > 1) { engine::SPEED.store(n, Ordering::SeqCst) }
    let inst = dir.join("instance.json");
    let took = match if moved { Start::Alone } else { others(&dir, fixed.is_empty()) } { Start::Shown => return, Start::Alone => None, Start::Took(t) => Some(t) };

    // The panel window is tied to the address it was opened on, so a version that replaces another one must come up on the very
    // same port (and with the same key): only then an open panel carries on and reloads itself.
    let given = env("DROPOMAT_PORT").parse::<u16>().ok().filter(|p| *p > 0);
    if let Some(p) = given.filter(|_| updated || moved) { server::drop_inherited(p) }
    let bind = |p: u16| TcpListener::bind(("127.0.0.1", p)).ok();
    let mut l = None;
    for (n, p) in given.into_iter().chain(took.as_ref().map(|t| t.port)).chain([PORT]).enumerate() {
        l = bind(p);
        for _ in 0..40 { if l.is_some() || n > 0 || !(updated || moved || took.is_some()) { break } nap_ms(200); l = bind(p) } // the previous copy is still letting go
        if l.is_some() { break }
    }
    let Some(l) = l.or_else(|| bind(0)) else { eprintln!("cannot open a local port"); std::process::exit(1) };
    // the previous copy has let go of the files now: move them if they are somewhere else
    if fixed.is_empty() { location::settle(&dir) }
    let _ = std::fs::create_dir_all(&dir);
    let port = l.local_addr().map_or(0, |a| a.port());
    let (key, gen) = (env("DROPOMAT_KEY"), env("DROPOMAT_GEN").parse().ok());
    let key = if !key.is_empty() { key } else { took.as_ref().map_or_else(|| rand_hex(32), |t| t.key.clone()) };
    let e = engine::Engine::new(&dir, key, port, gen.or(took.map(|t| t.gen)).unwrap_or(0));
    let _ = write_json(&inst, &json!({"port": port, "key": e.key}));
    update::cleanup();
    if updated {
        { let u = &mut e.lock().upd; (u.done, u.from) = (now_ms(), env("DROPOMAT_FROM")) }
        e.log.ok(i18n::say("L.updDone", &[&VERSION]));
        let e = e.clone();
        spawn(move || { // once the tray is up: say it worked
            for _ in 0..60 { if win::tray_ready() { break } nap_ms(500) }
            nap_ms(2000);
            e.notify("update", i18n::tr("ntf.updDoneT"), notify::with(i18n::tr("ntf.updDoneB"), &[("v", &VERSION)]), "")
        });
    }
    if moved { e.log.ok(i18n::say("L.dataMoved", &[&dir.display()])) }
    { let e = e.clone(); spawn(move || server::serve(e, l)) }
    e.run();
    let open = !tray_only && { let st = e.lock(); st.set.open_on_start || st.auth.token.is_empty() };
    if open && env("DROPOMAT_NO_WINDOW").is_empty() { server::show(&e) }
    win::run_tray(e.clone());
    e.leave()
}

struct Prev { port: u16, key: String, gen: i64 }
enum Start { /// nothing else is running
    Alone, /// this very version is running and has shown its panel
    Shown, /// this start replaces a running copy of another version
    Took(Prev) }
fn others(dir: &Path, look_around: bool) -> Start {
    // a copy of an older version keeps its files in "data" next to the program
    let old = exe().parent().filter(|_| look_around).map(|p| p.join("data"));
    let Some(i) = std::iter::once(dir.to_path_buf()).chain(old).find_map(|d| read_value(&d.join("instance.json"))) else { return Start::Alone };
    let (port, key) = (num(&i["port"]) as u16, text(&i["key"]));
    if port == 0 { return Start::Alone }
    let call = |m: &str, p: &str, b: Option<&[u8]>| net::ask(m, &format!("http://127.0.0.1:{port}{p}"), &[("X-Dropomat-Key", &key)], b, Duration::from_secs(2)).ok().filter(|r| r.status == 200).and_then(|mut r| r.bytes(4 << 20).ok());
    let Some(v) = call("GET", "/api/state", None) else { return Start::Alone };
    let v: J = serde_json::from_slice(&v).unwrap_or_default();
    if v["version"] == VERSION { call("GET", "/api/show", None); return Start::Shown }
    // a different version is running (this file is an update): ask it to close and take over
    call("POST", "/api/op", Some(br#"{"op":"quit","on":true}"#)); // on: handing over, its windows stay open
    for _ in 0..30 { nap_ms(200); if call("GET", "/api/state", None).is_none() { break } }
    Start::Took(Prev { port, key, gen: num(&v["winGen"]) })
}
