//! Windows: the icon next to the clock with its menu, notifications and their sound, the panel's browser window, starting with
//! Windows, the folder picker.
use crate::{drops::INVENTORY, engine::Engine, i18n::tr, server, trayview, traywin, usage, util::*, APP, SITE, VERSION};
use include_dir::{include_dir, Dir};
use std::{cell::RefCell, collections::HashMap, path::Path, process::Command, sync::{atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering::SeqCst}, Arc, Mutex, OnceLock}, time::{Duration, Instant}};
use windows::{core::{w, BOOL, PCSTR, PCWSTR, PWSTR}, Win32::{Foundation::*, Graphics::Gdi::*, Media::Audio::*, System::LibraryLoader::*, UI::{Shell::*, WindowsAndMessaging::*}}};

static ASSETS: Dir = include_dir!("$CARGO_MANIFEST_DIR/assets");
static CHIME: &[u8] = include_bytes!("../assets/chime.wav");
/// What the last notification opens when clicked; empty = the panel.
static CLICK: Mutex<String> = Mutex::new(String::new());
const TRAY: u32 = WM_USER + 1;
static WND: AtomicIsize = AtomicIsize::new(0);
static ICON: AtomicIsize = AtomicIsize::new(0);
static OWN_WINDOW: AtomicBool = AtomicBool::new(false);
static TASKBAR: AtomicU32 = AtomicU32::new(0);
static ENGINE: OnceLock<Arc<Engine>> = OnceLock::new();

// ------------------------------------------------------------------ tray
fn icon(name: &str) -> HICON {
    let b = ASSETS.get_file(format!("{name}.ico")).map_or(&[][..], |f| f.contents());
    unsafe {
        // the picture in the file nearest to 32 pixels, a bigger one rather than a smaller
        let count = b.get(4..6).map_or(0, |c| u16::from_le_bytes([c[0], c[1]]) as usize);
        let at = |i: usize, o: usize| b.get(6 + i * 16 + o..6 + i * 16 + o + 4).map_or(0, |x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]) as usize);
        let wide = |i: usize| match b.get(6 + i * 16) { Some(0) | None => 256, Some(w) => *w as i32 };
        let Some(i) = (0..count).min_by_key(|i| { let d = wide(*i) - 32; if d < 0 { 1000 - d } else { d } }) else { return HICON::default() };
        b.get(at(i, 12)..at(i, 12) + at(i, 8)).and_then(|d| CreateIconFromResourceEx(d, true, 0x30000, 32, 32, LR_DEFAULTCOLOR).ok()).unwrap_or_default()
    }
}
/// An icon as the small picture of a menu item.
fn picture(i: HICON) -> HBITMAP {
    unsafe {
        let (cx, cy) = (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON));
        let dc = GetDC(None);
        let mem = CreateCompatibleDC(Some(dc));
        let head = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: cx, biHeight: cy, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        let bmp = CreateDIBSection(Some(mem), &head, DIB_RGB_COLORS, &mut std::ptr::null_mut(), None, 0).unwrap_or_default();
        let old = SelectObject(mem, bmp.into());
        let _ = DrawIconEx(mem, 0, 0, i, cx, cy, 0, None, DI_NORMAL);
        SelectObject(mem, old);
        let _ = DeleteDC(mem);
        ReleaseDC(None, dc);
        bmp
    }
}
fn hwnd() -> HWND { HWND(WND.load(SeqCst) as _) }
fn put<const N: usize>(to: &mut [u16; N], s: &str) {
    let mut v: Vec<u16> = s.encode_utf16().take(N - 1).collect();
    if v.last().is_some_and(|c| (0xD800..0xDC00).contains(c)) { v.pop(); } // never half of a character
    to[..v.len()].copy_from_slice(&v);
}
fn shell(how: NOTIFY_ICON_MESSAGE, change: impl FnOnce(&mut NOTIFYICONDATAW)) {
    if WND.load(SeqCst) == 0 { return }
    let mut n = NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: hwnd(), uID: 100, uFlags: NIF_MESSAGE | NIF_ICON, uCallbackMessage: TRAY, hIcon: HICON(ICON.load(SeqCst) as _), ..Default::default() };
    change(&mut n);
    unsafe { let _ = Shell_NotifyIconW(how, &n); }
}
fn tip(n: &mut NOTIFYICONDATAW) { n.uFlags |= NIF_TIP; put(&mut n.szTip, &ENGINE.get().map_or(APP.into(), |e| format!("{APP} – {}\n{}", trayview::state(&e.lock()).0, usage::line()))) }
/// The icon is there, so notifications can be shown.
pub fn tray_ready() -> bool { WND.load(SeqCst) != 0 }
/// Shows a Windows notification from the tray icon; the sound is Loorek's own, not the system's.
pub fn toast(title: &str, text: &str, sound: bool, url: &str) {
    *lock(&CLICK) = url.into();
    shell(NIM_MODIFY, |n| { n.uFlags |= NIF_INFO; put(&mut n.szInfoTitle, title); put(&mut n.szInfo, text); n.dwInfoFlags = NIIF_USER | NIIF_RESPECT_QUIET_TIME | NIIF_NOSOUND });
    if sound { unsafe { let _ = PlaySoundW(PCWSTR(CHIME.as_ptr() as _), None, SND_ASYNC | SND_NODEFAULT | SND_MEMORY); } }
}
pub fn remove_tray() { shell(NIM_DELETE, |_| {}) }

const HEAD: usize = 1;
const STATE: usize = 2;
const USE: usize = 3;
const OPEN: usize = 4;
const POINTS: usize = 5;
const DROPS: usize = 6;
const KICK: usize = 7;
const UPD: usize = 8;
const SITE_: usize = 9;
const DIR: usize = 10;
const QUIT: usize = 11;
thread_local! { static MENU: RefCell<Option<(HMENU, HashMap<&'static str, HBITMAP>, String)>> = const { RefCell::new(None) }; }
/// The menu's texts, pictures and ticks, as they are now. An open menu is brought up to date too.
fn refresh(e: &Engine) {
    let ((line, on), points, drops, kick) = { let st = e.lock(); (trayview::state(&st), st.set.points_on, st.set.drops_on, st.set.kick_on) };
    let items: [(usize, &'static str, String, bool); 11] = [(HEAD, "icon", format!("{APP} {VERSION}"), false), (STATE, if on { "menu/on" } else { "menu/off" }, line, false), (USE, "menu/usage", usage::line(), false), (OPEN, "menu/open", tr("tray.open"), false),
        (POINTS, "", tr("tray.points"), points), (DROPS, "", tr("tray.drops"), drops), (KICK, "", tr("tray.kick"), kick), (UPD, "menu/update", tr("tray.update"), false), (SITE_, "menu/site", tr("tray.site"), false), (DIR, "menu/folder", tr("tray.folder"), false), (QUIT, "menu/quit", tr("quit"), false)];
    MENU.with(|m| {
        let Some((menu, pics, seen)) = &mut *m.borrow_mut() else { return };
        let now = items.iter().map(|i| format!("{}\0{}\0{}\0", i.1, i.2, i.3)).collect::<String>();
        if *seen == now { return }
        *seen = now;
        for (id, pic, title, tick) in &items {
            let mut t: Vec<u16> = title.encode_utf16().chain([0]).collect();
            let bmp = if pic.is_empty() { HBITMAP::default() } else { *pics.entry(pic).or_insert_with(|| picture(icon(pic))) };
            let i = MENUITEMINFOW { cbSize: size_of::<MENUITEMINFOW>() as u32, fMask: MIIM_STRING | MIIM_STATE | MIIM_BITMAP, fState: if *tick { MFS_CHECKED } else { MFS_ENABLED }, dwTypeData: PWSTR(t.as_mut_ptr()), cch: t.len() as u32 - 1, hbmpItem: bmp, ..Default::default() };
            unsafe { let _ = SetMenuItemInfoW(*menu, *id as u32, false, &i); }
        }
    });
}
/// Turns one of the settings' switches to the opposite of what it is now.
fn flip(e: &Arc<Engine>, key: &str) {
    let on = { let s = &e.lock().set; match key { "pointsOn" => s.points_on, "dropsOn" => s.drops_on, "kickOn" => s.kick_on, _ => s.notify.on } };
    server::command(e, &json!({"op": "settings", "patch": {key: !on}}));
}
fn chosen(e: &Arc<Engine>, id: usize) {
    let e = e.clone();
    match id {
        HEAD | STATE | USE | OPEN => spawn(move || server::show(&e)),
        POINTS => flip(&e, "pointsOn"),
        DROPS => flip(&e, "dropsOn"),
        KICK => flip(&e, "kickOn"),
        UPD => spawn(move || e.update_check(true)),
        SITE_ => open_url(SITE),
        DIR => if let Some(d) = exe().parent() { open_folder(d) },
        QUIT => spawn(move || e.quit_app()), // closes the windows too, then the program
        _ => {}
    }
}
/// A click in the tray window.
fn clicked(e: &Arc<Engine>, id: &'static str) {
    match id {
        "inventory" => open_url(INVENTORY),
        "refresh" => { server::command(e, &json!({"op": "refresh"})); }
        "update" => chosen(e, UPD),
        "site" => chosen(e, SITE_),
        "folder" => chosen(e, DIR),
        "quit" => chosen(e, QUIT),
        _ => match id.strip_prefix("set:") { Some(k) => flip(e, k), None => chosen(e, OPEN) },
    }
}
unsafe extern "system" fn proc(h: HWND, m: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    let Some(e) = ENGINE.get() else { return DefWindowProcW(h, m, a, b) };
    match m {
        TRAY => match b.0 as u32 {
            WM_LBUTTONUP => { let e = e.clone(); spawn(move || server::show(&e)) }
            WM_RBUTTONUP if OWN_WINDOW.load(SeqCst) => traywin::toggle(),
            WM_RBUTTONUP => { // Windows refused the window: the plain menu
                refresh(e);
                let mut p = POINT::default();
                let _ = GetCursorPos(&mut p);
                let _ = SetForegroundWindow(h);
                let menu = MENU.with(|m| m.borrow().as_ref().map(|m| m.0)); // not held while the menu is open: refresh() comes in then
                if let Some(menu) = menu { let _ = TrackPopupMenu(menu, TPM_BOTTOMALIGN | TPM_LEFTALIGN, p.x, p.y, None, h, None); }
                let _ = PostMessageW(Some(h), WM_NULL, WPARAM(0), LPARAM(0));
            }
            NIN_BALLOONUSERCLICK => { let u = lock(&CLICK).clone(); if u.is_empty() { let e = e.clone(); spawn(move || server::show(&e)) } else { open_url(&u) } }
            _ => {}
        },
        WM_COMMAND => chosen(e, a.0 & 0xffff),
        WM_TIMER => { refresh(e); shell(NIM_MODIFY, tip) }
        WM_CLOSE => { let e = e.clone(); spawn(move || e.leave()) } // another program (an installer, taskkill) asks to close
        WM_ENDSESSION => if a.0 != 0 { remove_tray() },
        m if m != 0 && m == TASKBAR.load(SeqCst) => shell(NIM_ADD, tip), // Explorer started again
        _ => return DefWindowProcW(h, m, a, b),
    }
    LRESULT(0)
}
/// Puts the icon next to the clock and stays until the program ends.
pub fn run_tray(e: Arc<Engine>) {
    let _ = ENGINE.set(e.clone());
    unsafe {
        // Makes the program's menus dark, whatever the Windows theme, with the same switch Windows' own apps use (uxtheme
        // ordinals 135 SetPreferredAppMode and 136 FlushMenuThemes, Windows 10 1903 and newer).
        if let Ok(ux) = LoadLibraryW(w!("uxtheme.dll")) {
            if let Some(f) = GetProcAddress(ux, PCSTR(135 as _)) { std::mem::transmute::<_, unsafe extern "system" fn(i32) -> i32>(f)(2); } // ForceDark
            if let Some(f) = GetProcAddress(ux, PCSTR(136 as _)) { std::mem::transmute::<_, unsafe extern "system" fn()>(f)(); }
        }
        let inst = HINSTANCE(GetModuleHandleW(None).unwrap_or_default().0);
        TASKBAR.store(RegisterWindowMessageW(w!("TaskbarCreated")), SeqCst);
        RegisterClassExW(&WNDCLASSEXW { cbSize: size_of::<WNDCLASSEXW>() as u32, lpfnWndProc: Some(proc), hInstance: inst, lpszClassName: w!("LoorekTray"), ..Default::default() });
        let menu = CreatePopupMenu().unwrap_or_default();
        for id in [HEAD, STATE, USE, 0, OPEN, POINTS, DROPS, KICK, 0, UPD, SITE_, DIR, 0, QUIT] { let _ = AppendMenuW(menu, if id == 0 { MF_SEPARATOR } else { MF_STRING }, id, w!("")); }
        MENU.with(|m| *m.borrow_mut() = Some((menu, HashMap::new(), String::new())));
        ICON.store(icon("icon").0 as isize, SeqCst);
        if let Ok(h) = CreateWindowExW(WINDOW_EX_STYLE(0), w!("LoorekTray"), w!(""), WS_OVERLAPPEDWINDOW, 0, 0, 0, 0, None, None, Some(inst), None) {
            WND.store(h.0 as isize, SeqCst);
            shell(NIM_ADD, tip);
            SetTimer(Some(h), 1, 2000, None);
        }
        refresh(&e);
        let (a, b) = (e.clone(), e.clone());
        OWN_WINDOW.store(traywin::create(move || trayview::model(&a), move |id| clicked(&b, id)), SeqCst);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).0 > 0 { let _ = TranslateMessage(&m); DispatchMessageW(&m); }
    }
}

// ------------------------------------------------------------------ the panel's window
/// A Chromium-based browser already installed on the computer (Edge first: every Windows has it).
pub fn browser() -> Option<std::path::PathBuf> {
    let own = env("DROPOMAT_BROWSER");
    if !own.is_empty() { return Some(own.into()) }
    [r"Microsoft\Edge\Application\msedge.exe", r"Google\Chrome\Application\chrome.exe", r"BraveSoftware\Brave-Browser\Application\brave.exe"].iter()
        .flat_map(|rel| ["ProgramFiles(x86)", "ProgramFiles", "LocalAppData"].iter().map(|r| env(r)).filter(|r| !r.is_empty()).map(move |r| Path::new(&r).join(rel))).find(|p| p.is_file())
}
/// Shows the panel as a chromeless app window: a browser profile of its own, running only while the window is open.
/// theme: the title bar's colour, "r,g,b".
pub fn open_window(url: &str, data: &Path, theme: &str) -> std::io::Result<()> {
    let Some(exe) = browser() else { open_url(url); return Ok(()) };
    let mut c = Command::new(exe);
    c.arg(format!("--app={url}")).arg(format!("--user-data-dir={}", data.join("panel-profile").display())).arg("--window-size=1100,760")
        .args(["--no-first-run", "--no-default-browser-check", "--disable-sync", "--disable-background-networking", "--disable-extensions"])
        // The title bar of an app window is drawn by the browser and takes the colours of the browser's theme (a page's theme-color
        // is ignored there), so the window's profile gets a dark theme in the app's own blue instead of the default grey.
        .arg(format!("--install-autogenerated-theme={}", if crate::settings::rgb(theme) { theme } else { "96,205,255" })).args(env("DROPOMAT_BROWSER_FLAGS").split_whitespace());
    usage::track(c.spawn()?.id());
    Ok(())
}
/// Waits until the browser has really let go of the panel's profile: while it runs it keeps the profile's lockfile open, and a
/// browser still running would take the next window itself and ignore the new flags (the title bar's colour).
pub fn profile_free(data: &Path, max: Duration) -> bool {
    let (lock, end) = (data.join("panel-profile").join("lockfile"), Instant::now() + max);
    loop {
        if !lock.exists() || std::fs::remove_file(&lock).is_ok() { return true }
        if Instant::now() >= end { return false }
        nap_ms(200)
    }
}
/// Forgets the theme the panel's profile keeps, so that the colour given at the next start is the one used (only while the
/// browser is not running: it rewrites the file itself otherwise).
pub fn reset_theme(data: &Path) {
    let p = data.join("panel-profile").join("Default").join("Preferences");
    let Some(mut v) = read_value(&p) else { return };
    if let Some(m) = v.as_object_mut() { m.shift_remove("autogenerated"); }
    for k in ["extensions", "browser"] { if let Some(m) = v[k].as_object_mut() { m.shift_remove("theme"); } }
    let _ = std::fs::write(p, v.to_string());
}
/// Opens an address in the user's default browser.
pub fn open_url(u: &str) { let _ = Command::new("rundll32").arg("url.dll,FileProtocolHandler").arg(u).spawn(); }
pub fn open_folder(d: &Path) { let _ = Command::new("explorer").arg(d).spawn(); }

unsafe extern "system" fn found(h: HWND, to: LPARAM) -> BOOL {
    let read = |f: &dyn Fn(&mut [u16]) -> i32| { let mut b = [0u16; 64]; let n = f(&mut b).max(0) as usize; String::from_utf16_lossy(&b[..n]) };
    // an app window shows just the page's title; a normal tab adds " - Microsoft Edge"
    if IsWindowVisible(h).as_bool() && read(&|b| GetClassNameW(h, b)) == "Chrome_WidgetWin_1" && read(&|b| GetWindowTextW(h, b)) == APP { (*(to.0 as *mut Vec<HWND>)).push(h) }
    true.into()
}
/// The panel's windows, whichever of the browser's processes owns them (Edge hands windows between its processes).
fn panels() -> Vec<HWND> {
    let mut all: Vec<HWND> = vec![];
    unsafe { let _ = EnumWindows(Some(found), LPARAM(&mut all as *mut _ as isize)); }
    if all.is_empty() { return all }
    let names: HashMap<u32, String> = usage::processes().into_iter().map(|p| (p.0, p.2)).collect();
    all.retain(|h| { let mut pid = 0; unsafe { GetWindowThreadProcessId(*h, Some(&mut pid)); } names.get(&pid).is_some_and(|n| usage::BROWSERS.contains(&n.as_str())) });
    all
}
/// Asks every panel window to close.
pub fn close_panels() { for h in panels() { unsafe { let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)); } } }
/// Loorek 0.9.14–0.9.20 could make the panel window see-through (a layered window with an opacity). That option is gone; for the
/// first two minutes a panel window still open from those versions is made solid again.
pub fn reset_window_look() {
    for _ in 0..40 {
        for h in panels() {
            unsafe {
                let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
                if ex & WS_EX_LAYERED.0 as isize != 0 { let _ = SetLayeredWindowAttributes(h, COLORREF(0), 255, LWA_ALPHA); SetWindowLongPtrW(h, GWL_EXSTYLE, ex & !(WS_EX_LAYERED.0 as isize)); }
            }
        }
        nap_ms(3000)
    }
}

// ------------------------------------------------------------------ the rest
/// Adds or removes this program from the user's "start with Windows" list.
pub fn set_autostart(on: bool) -> std::io::Result<()> {
    let (k, _) = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER).create_subkey_with_flags(r"Software\Microsoft\Windows\CurrentVersion\Run", winreg::enums::KEY_SET_VALUE)?;
    let _ = k.delete_value("Dropomat"); // the name this program had before 0.4
    if on { return k.set_value(APP, &format!("\"{}\" --tray", exe().display())) }
    match k.delete_value(APP) { Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e), _ => Ok(()) }
}
/// Shows the system folder picker (through PowerShell, in front of other windows); "" when cancelled.
pub fn pick_folder(title: &str, start: &str) -> String {
    let q = |s: &str| format!("'{}'", s.replace('\'', "''").replace('\u{2019}', "\u{2019}\u{2019}"));
    let script = format!("[Console]::OutputEncoding = [Text.Encoding]::UTF8
Add-Type -AssemblyName System.Windows.Forms
$f = New-Object System.Windows.Forms.Form -Property @{{TopMost = $true; ShowInTaskbar = $false; Opacity = 0}}
$f.Show(); $f.Activate()
$d = New-Object System.Windows.Forms.FolderBrowserDialog
$d.Description = {}
$d.ShowNewFolderButton = $true
$d.SelectedPath = {}
if ($d.ShowDialog($f) -eq 'OK') {{ $d.SelectedPath }}
$f.Close()", q(title), q(start));
    hidden("powershell").args(["-NoProfile", "-STA", "-ExecutionPolicy", "Bypass", "-Command", &script]).output().ok().filter(|o| o.status.success()).map_or(String::new(), |o| String::from_utf8_lossy(&o.stdout).trim_start_matches('\u{feff}').trim().into())
}
