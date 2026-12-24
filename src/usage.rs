//! How much of the PC Loorek takes: this program plus its windows (the browser processes it started and everything they
//! started). CPU is a share of the whole processor (all cores), RAM the working set.
use crate::util::*;
use serde::Serialize;
use std::{collections::{HashMap, HashSet}, sync::Mutex, time::{Duration, Instant}};
use windows::Win32::{Foundation::*, System::{Diagnostics::ToolHelp::*, ProcessStatus::*, SystemInformation::*, Threading::*}};

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    cpu: f64,     // % of the whole processor
    ram: f64,     // MB
    ram_pct: f64, // % of the PC's memory
    procs: usize,
    // the lowest and highest since the program started
    cpu_min: f64,
    cpu_max: f64,
    ram_min: f64,
    ram_max: f64,
    // the last few minutes, oldest first (one point every 2 s), for the little charts
    hist_cpu: Vec<f64>,
    hist_ram: Vec<f64>,
}
const EMPTY: Usage = Usage { cpu: 0.0, ram: 0.0, ram_pct: 0.0, procs: 0, cpu_min: 0.0, cpu_max: 0.0, ram_min: 0.0, ram_max: 0.0, hist_cpu: vec![], hist_ram: vec![] };
struct All { now: Usage, /// sums since average() was last asked (for the anonymous statistics)
    sum: [f64; 3], n: f64 }
static ALL: Mutex<All> = Mutex::new(All { now: EMPTY, sum: [0.0; 3], n: 0.0 });
/// Windows Loorek started.
static LAUNCHED: Mutex<Vec<u32>> = Mutex::new(vec![]);

pub fn current() -> Usage { lock(&ALL).now.clone() }
/// The average use since the last call: CPU %, RAM MB, RAM % of the PC.
pub fn average() -> (f64, f64, f64) {
    let a = &mut *lock(&ALL);
    if a.n == 0.0 { return (a.now.cpu, a.now.ram, a.now.ram_pct) }
    let r = a.sum.map(|x| x / a.n);
    (a.sum, a.n) = ([0.0; 3], 0.0);
    (r[0], r[1], r[2])
}
fn pct(v: f64) -> String { if v > 0.0 && v < 0.1 { "<0.1".into() } else { format!("{v:.1}") } }
/// CPU in %, RAM in MB, for the tray window.
pub fn brief() -> (String, f64) { let a = lock(&ALL); (pct(a.now.cpu), a.now.ram) }
/// The short text for the tray: "CPU 0.4% · RAM 61 MB (0.4%)".
pub fn line() -> String {
    let a = lock(&ALL);
    format!("CPU {}% · RAM {:.0} MB ({}%)", pct(a.now.cpu), a.now.ram, pct(a.now.ram_pct))
}
/// Remembers a window Loorek started, so its use is counted.
pub fn track(pid: u32) { lock(&LAUNCHED).push(pid) }

/// Measures every two seconds.
pub fn watch(quit: &Quit) {
    let mut last: HashMap<u32, u64> = HashMap::new();
    let mut at = Instant::now();
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get()) as f64;
    let mut first = true;
    loop {
        let mut cur = HashMap::new();
        let (mut busy, mut ram) = (0u64, 0u64);
        for pid in ours() {
            let Some((t, m)) = measure(pid) else { continue };
            busy += last.get(&pid).map_or(0, |old| t.saturating_sub(*old));
            ram += m;
            cur.insert(pid, t);
        }
        let wall = at.elapsed().as_nanos() as f64 / 100.0; // in 100 ns, like the CPU times
        at = Instant::now();
        if !first { note(busy as f64 / (wall * cores) * 100.0, ram, cur.len()) }
        (last, first) = (cur, false);
        if quit.wait(Duration::from_secs(2)) { return }
    }
}
fn note(cpu: f64, ram: u64, procs: usize) {
    let mut ms = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    let total = if unsafe { GlobalMemoryStatusEx(&mut ms) }.is_ok() { ms.ullTotalPhys as f64 } else { 0.0 };
    let (mb, pct) = (ram as f64 / 1048576.0, if total > 0.0 { ram as f64 / total * 100.0 } else { 0.0 });
    let a = &mut *lock(&ALL);
    let u = &mut a.now;
    let fresh = u.ram == 0.0;
    (u.cpu_min, u.cpu_max) = if fresh { (cpu, cpu) } else { (u.cpu_min.min(cpu), u.cpu_max.max(cpu)) };
    (u.ram_min, u.ram_max) = if fresh { (mb, mb) } else { (u.ram_min.min(mb), u.ram_max.max(mb)) };
    (u.cpu, u.ram, u.ram_pct, u.procs) = (cpu, mb, pct, procs);
    for (h, v) in [(&mut u.hist_cpu, (cpu * 100.0).round() / 100.0), (&mut u.hist_ram, (mb * 10.0).round() / 10.0)] { if h.len() >= 150 { h.remove(0); } h.push(v) } // 5 minutes
    for (s, v) in a.sum.iter_mut().zip([cpu, mb, pct]) { *s += v }
    a.n += 1.0;
}
/// CPU time (in 100 ns) and memory (in bytes) of a process.
fn measure(pid: u32) -> Option<(u64, u64)> {
    unsafe {
        let h = Handle(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?);
        let mut t = [FILETIME::default(); 4];
        let [c, x, k, u] = &mut t;
        GetProcessTimes(h.0, c, x, k, u).ok()?;
        let mut m = PROCESS_MEMORY_COUNTERS { cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
        let _ = K32GetProcessMemoryInfo(h.0, &mut m, m.cb);
        let ft = |f: &FILETIME| (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64;
        Some((ft(&t[2]) + ft(&t[3]), m.WorkingSetSize as u64))
    }
}
pub struct Handle(pub HANDLE);
impl Drop for Handle { fn drop(&mut self) { unsafe { let _ = CloseHandle(self.0); } } }

/// Every running process: its number, its parent's, its program's name in small letters.
pub fn processes() -> Vec<(u32, u32, String)> {
    let mut out = vec![];
    unsafe {
        let Ok(s) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let s = Handle(s);
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(s.0, &mut e).is_ok();
        while more {
            let n = e.szExeFile.iter().position(|c| *c == 0).unwrap_or(e.szExeFile.len());
            out.push((e.th32ProcessID, e.th32ParentProcessID, String::from_utf16_lossy(&e.szExeFile[..n]).to_lowercase()));
            more = Process32NextW(s.0, &mut e).is_ok();
        }
    }
    out
}
/// The browsers whose windows Loorek opens.
pub const BROWSERS: [&str; 3] = ["msedge.exe", "chrome.exe", "brave.exe"];
/// The only programs Loorek ever looks at or ends: itself and what it starts.
const OWN: [&str; 4] = ["msedge.exe", "chrome.exe", "brave.exe", "powershell.exe"];
/// This program, the windows it started and all their children – never a game or any other program.
pub fn ours() -> HashSet<u32> {
    let me = std::process::id();
    let name = exe().file_name().map_or(String::new(), |n| n.to_string_lossy().to_lowercase());
    let all: HashMap<u32, u32> = processes().into_iter().filter(|(_, _, n)| *n == name || OWN.contains(&n.as_str())).map(|(p, up, _)| (p, up)).collect();
    let mut l = lock(&LAUNCHED);
    l.retain(|p| all.contains_key(p)); // a number Windows gave to another program since is not ours
    let root = |p: &u32| *p == me || l.contains(p);
    let mut out: HashSet<u32> = all.keys().filter(|p| { let mut p = **p; for _ in 0..12 { if root(&p) { return true } match all.get(&p) { Some(up) if *up != p && *up != 0 => p = *up, _ => return false } } false }).copied().collect();
    out.insert(me);
    out
}
/// Ends whatever is still running of what Loorek started (its windows), when it quits.
pub fn close_windows() { for p in ours() { if p != std::process::id() { kill(p) } } }
pub fn kill(pid: u32) { unsafe { if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid) { let h = Handle(h); let _ = TerminateProcess(h.0, 0); } } }
