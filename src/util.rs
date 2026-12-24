//! Small things the whole program uses: locks, JSON, files, text, the log.
use serde::{de::DeserializeOwned, Serialize};
pub use serde_json::{json, Value as J};
use std::{collections::VecDeque, io::Write, os::windows::process::CommandExt, path::{Path, PathBuf}, process::Command, sync::{Condvar, Mutex, MutexGuard}, time::{Duration, Instant, SystemTime, UNIX_EPOCH}};

pub fn lock<T: ?Sized>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }
pub fn spawn(f: impl FnOnce() + Send + 'static) { let _ = std::thread::Builder::new().stack_size(512 << 10).spawn(f); }
pub fn nap_ms(ms: u64) { std::thread::sleep(Duration::from_millis(ms)) }
pub fn now_ms() -> i64 { SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64) }

/// Set once, when the program is closing; every loop waits on it instead of sleeping.
#[derive(Default)]
pub struct Quit { on: Mutex<bool>, bell: Condvar }
impl Quit {
    pub fn set(&self) { *lock(&self.on) = true; self.bell.notify_all(); }
    /// Waits up to d; true = the program is closing.
    pub fn wait(&self, d: Duration) -> bool {
        let end = Instant::now() + d;
        let mut on = lock(&self.on);
        while !*on {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() { return false }
            on = self.bell.wait_timeout(on, left).unwrap_or_else(|e| e.into_inner()).0;
        }
        true
    }
}

// ---- JSON
pub fn text(v: &J) -> String {
    match v { J::String(s) => s.clone(), J::Number(n) => format!("{:.0}", n.as_f64().unwrap_or(0.0)), _ => String::new() }
}
pub fn num(v: &J) -> i64 {
    match v {
        J::Number(n) => n.as_i64().unwrap_or_else(|| n.as_f64().unwrap_or(0.0) as i64),
        J::String(s) => { let s = s.trim(); let n = s.char_indices().take_while(|(i, c)| c.is_ascii_digit() || *i == 0 && matches!(c, '-' | '+')).count(); s[..n].parse().unwrap_or(0) }
        _ => 0,
    }
}
/// null means "not given" everywhere, as the plugins and older versions of the program expect.
pub fn no_nulls(v: J) -> J {
    match v {
        J::Object(m) => J::Object(m.into_iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| (k, no_nulls(v))).collect()),
        J::Array(a) => J::Array(a.into_iter().filter(|v| !v.is_null()).map(no_nulls).collect()),
        v => v,
    }
}
pub fn read_value(p: &Path) -> Option<J> {
    let raw = std::fs::read_to_string(p).ok()?;
    serde_json::from_str(raw.trim_start_matches('\u{feff}')).ok()
}
pub fn read_json<T: DeserializeOwned>(p: &Path) -> Option<T> { serde_json::from_value(no_nulls(read_value(p)?)).ok() }
/// Saves atomically: a crash mid-write never leaves a broken file.
pub fn write_json(p: &Path, v: &impl Serialize) -> std::io::Result<()> { write_atomic(p, &serde_json::to_vec_pretty(v)?) }
pub fn write_atomic(p: &Path, data: &[u8]) -> std::io::Result<()> {
    let mut tmp = p.as_os_str().to_owned();
    tmp.push(".tmp");
    std::fs::write(&tmp, data)?;
    std::fs::rename(&tmp, p)
}

// ---- system
pub fn env(k: &str) -> String { std::env::var(k).unwrap_or_default() }
/// The program file, asked once at the start: an update renames the running file.
pub fn exe() -> PathBuf { static P: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new(); P.get_or_init(|| std::env::current_exe().unwrap_or_default()).clone() }
pub fn home() -> PathBuf { env("USERPROFILE").into() }
/// %APPDATA%
pub fn roaming() -> Option<PathBuf> { Some(env("APPDATA")).filter(|s| !s.is_empty()).map(Into::into) }
/// %LOCALAPPDATA%
pub fn local() -> Option<PathBuf> { Some(env("LOCALAPPDATA")).filter(|s| !s.is_empty()).map(Into::into) }
/// A console program without its window.
pub fn hidden(exe: impl AsRef<std::ffi::OsStr>) -> Command { let mut c = Command::new(exe); c.creation_flags(0x0800_0000); c }
pub fn rand_hex(n: usize) -> String {
    use windows::Win32::Security::Cryptography::{BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG};
    let mut b = vec![0u8; n / 2 + 1];
    unsafe { let r = BCryptGenRandom(None, &mut b, BCRYPT_USE_SYSTEM_PREFERRED_RNG); assert!(r.is_ok(), "no random numbers from Windows"); }
    let mut s = hex(&b);
    s.truncate(n);
    s
}
pub fn hex(b: &[u8]) -> String { b.iter().map(|x| format!("{x:02x}")).collect() }

// ---- versions
pub fn ver_nums(v: &str) -> [u64; 3] {
    let mut out = [0; 3];
    for (o, p) in out.iter_mut().zip(v.trim().trim_start_matches('v').splitn(3, '.')) {
        *o = p.bytes().take_while(u8::is_ascii_digit).fold(0u64, |n, d| n.saturating_mul(10).saturating_add((d - b'0') as u64));
    }
    out
}
/// a > b
pub fn newer(a: &str, b: &str) -> bool { ver_nums(a) > ver_nums(b) }

// ---- log: the file and the last lines for the panel
#[derive(Clone, Serialize)]
pub struct LogLine { t: i64, l: &'static str, m: String }
pub struct Logger { lines: Mutex<VecDeque<LogLine>>, file: PathBuf }
impl Logger {
    pub fn new(dir: &Path) -> Logger {
        let file = dir.join("log.txt");
        if std::fs::metadata(&file).is_ok_and(|m| m.len() > 2 << 20) { let _ = std::fs::rename(&file, dir.join("log.old.txt")); } // keep the file small
        Logger { lines: Default::default(), file }
    }
    fn write(&self, level: &str, msg: &str) {
        let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        if let Ok(mut f) = std::fs::OpenOptions::new().append(true).create(true).open(&self.file) {
            let _ = f.write_all(format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02} {level:<4} {msg}\n", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond).as_bytes());
        }
    }
    fn add(&self, l: &'static str, msg: String) {
        let mut v = lock(&self.lines);
        self.write(&l.to_uppercase(), &msg);
        v.push_back(LogLine { t: now_ms(), l, m: msg });
        while v.len() > 300 { v.pop_front(); }
    }
    // the texts come translated (see i18n::say)
    pub fn info(&self, m: String) { self.add("info", m) }
    pub fn ok(&self, m: String) { self.add("ok", m) }
    pub fn warn(&self, m: String) { self.add("warn", m) }
    pub fn err(&self, m: String) { self.add("err", m) }
    /// To the file only: details useful when something has to be diagnosed.
    pub fn debug(&self, m: String) { let _v = lock(&self.lines); self.write("DBG", &m) }
    pub fn tail(&self) -> Vec<LogLine> { lock(&self.lines).iter().cloned().collect() }
    pub fn clear(&self) { lock(&self.lines).clear() }
}
