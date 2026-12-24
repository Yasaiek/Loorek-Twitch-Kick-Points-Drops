//! Which game is being played, asked in a way no anti-cheat has a reason to mind: Windows is asked which window is in front, how
//! big it is and what the program is called (the same list the Task Manager shows). The game's process is never opened, read,
//! hooked or drawn over.
use crate::{engine::*, usage, util::*};
use std::{collections::{HashMap, HashSet}, sync::{Arc, Mutex}, time::Duration};
use windows::Win32::{Foundation::*, Graphics::Gdi::*, UI::{Shell::*, WindowsAndMessaging::*}};
use winreg::{enums::HKEY_CURRENT_USER, RegKey};

/// Programs that fill the screen, or that Windows lists as games, without being one.
const NOT_GAMES: &str = " explorer lockapp searchhost searchapp shellexperiencehost startmenuexperiencehost applicationframehost textinputhost
 chrome msedge firefox zen opera opera_gx brave vivaldi librewolf waterfox thorium iexplore
 vlc mpv mpc-hc mpc-hc64 mpc-be mpc-be64 potplayer potplayermini potplayermini64 wmplayer microsoft.media.player video.ui netflix spotify plex stremio kodi
 powerpnt mstsc msrdc parsecd anydesk teamviewer zoom teams ms-teams discord obs64 obs32 photos code devenv claude loorek
 steam steamwebhelper epicgameslauncher riotclientux riotclientservices leagueclientux leagueclient battle.net eadesktop upc galaxyclient playnite.fullscreenapp
 wallpaper32 wallpaper64 ui32 losslessscaling soundpad ";
#[derive(Default)]
struct Watch { name: String, last: i64, running: HashMap<u32, String>, /// programs Windows itself has recognised as games
    listed: HashSet<String>, read_at: i64 }
static NOW: Mutex<Option<Watch>> = Mutex::new(None);

/// The game being played, "" = none.
pub fn current() -> String { lock(&NOW).as_ref().map_or(String::new(), |w| w.name.clone()) }
/// The program's name without ".exe", or nothing when it is not a game: listed says Windows knows it as one, full that it fills
/// the screen.
fn game_name(exe: &str, listed: bool, full: bool) -> Option<String> {
    let n = exe.strip_suffix(".exe").unwrap_or(exe);
    (!n.is_empty() && (listed || full) && !NOT_GAMES.split_whitespace().any(|x| x == n)).then(|| n.into())
}
impl Watch {
    fn look(&mut self) -> String {
        let names = || -> HashMap<u32, String> { usage::processes().into_iter().map(|p| (p.0, p.2)).collect() };
        let mut all = None;
        if !self.running.is_empty() { let n = names(); self.running.retain(|p, e| n.get(p) == Some(e)); all = Some(n) } // they count until they are closed, also when minimized
        let mut now = None;
        unsafe {
            let h = GetForegroundWindow();
            let mut pid = 0;
            if !h.is_invalid() { GetWindowThreadProcessId(h, Some(&mut pid)); }
            if pid != 0 && !self.running.contains_key(&pid) {
                let exe = all.unwrap_or_else(names).remove(&pid).unwrap_or_default();
                if now_ms() - self.read_at > MIN { (self.listed, self.read_at) = (listed_games(), now_ms()) }
                let sure = self.listed.contains(&exe) || SHQueryUserNotificationState().is_ok_and(|s| s == QUNS_RUNNING_D3D_FULL_SCREEN);
                now = game_name(&exe, sure, fills_screen(h));
                if sure && now.is_some() { self.running.insert(pid, exe); } // certainly a game; anything else counts only while it fills the screen
            }
        }
        self.running.values().map(|n| n.trim_end_matches(".exe").to_string()).chain(now).min().unwrap_or_default()
    }
}
/// The window covers its whole monitor and is not just maximized.
unsafe fn fills_screen(h: HWND) -> bool {
    let (mut r, mut m) = (RECT::default(), MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() });
    if IsZoomed(h).as_bool() || GetWindowRect(h, &mut r).is_err() || !GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut m).as_bool() { return false }
    let m = m.rcMonitor;
    r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom
}
/// The names of the programs Windows (its Game Bar) has recognised as games.
fn listed_games() -> HashSet<String> {
    let Ok(k) = RegKey::predef(HKEY_CURRENT_USER).open_subkey(r"System\GameConfigStore\Children") else { return HashSet::new() };
    k.enum_keys().flatten().filter_map(|s| k.open_subkey(s).ok()?.get_value::<String, _>("MatchedExeFullPath").ok()).filter_map(|p| p.rsplit(['\\', '/']).next().map(str::to_lowercase)).filter(|n| !n.is_empty()).collect()
}
impl Engine {
    /// Looks for a game now. A game counts for ten more seconds after it is gone, so that nothing jumps out while it is still
    /// closing or changing its window.
    pub fn check_game(&self, now: i64) -> String {
        let on = { let n = &self.lock().set.notify; n.on && n.hold_game };
        let w = &mut *lock(&NOW);
        let w = w.get_or_insert_default();
        if !on { w.name.clear(); return String::new() }
        let n = w.look();
        if !n.is_empty() { (w.name, w.last) = (n, now) } else if now - w.last >= iv(10 * SEC) { w.name.clear() }
        w.name.clone()
    }
}
pub fn watch(e: &Arc<Engine>) {
    while !e.quit.wait(Duration::from_millis(iv(5 * SEC) as u64)) { let now = now_ms(); if e.check_game(now).is_empty() { e.release_held(now) } }
}
#[cfg(test)]
mod tests {
    #[test]
    fn names() {
        assert_eq!(super::game_name("rust.exe", true, false).as_deref(), Some("rust"));
        assert!(super::game_name("rust.exe", false, false).is_none() && super::game_name("chrome.exe", false, true).is_none() && super::game_name("", true, true).is_none());
    }
}
