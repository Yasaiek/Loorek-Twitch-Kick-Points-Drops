//! The window behind the tray icon: what Loorek is doing, its switches and actions, drawn with GDI+ (part of Windows) in a
//! small borderless window next to the clock. If it cannot be created the plain menu stays.
use crate::{engine::MIN, i18n::tr, net, notify::with, trayview::{dur, group, Model}, util::*, APP, VERSION};
use std::{cell::{Cell, RefCell}, collections::HashMap, ffi::c_void, io::Read, sync::{Arc, Mutex}, time::{Duration, Instant}};
use windows::{core::{w, HSTRING}, Win32::{Foundation::*, Graphics::{Dwm::*, Gdi::*, GdiPlus::*}, System::LibraryLoader::GetModuleHandleW, UI::{Controls::WM_MOUSELEAVE, HiDpi::*, Input::KeyboardAndMouse::*, Shell::SHCreateMemStream, WindowsAndMessaging::*}}};

const SHOW: u32 = WM_APP + 1; // show it (or hide it when it is open)
const WIDTH: f32 = 392.0; // in 96-dpi pixels, like every size below
static ICON: &[u8] = include_bytes!("../ui/icon.png");

struct Win {
    hwnd: Cell<HWND>,
    scale: Cell<f32>,
    h: Cell<i32>,
    cur: RefCell<Model>,
    hits: RefCell<Vec<(RectF, &'static str)>>,
    hover: Cell<&'static str>,
    down: Cell<&'static str>,
    focus: Cell<Option<usize>>, // keyboard: the chosen hit
    track: Cell<bool>,
    hidden: Cell<Option<Instant>>,
    shown: Cell<Option<Instant>>,
    at: Cell<POINT>, // where the mouse was when it was opened
    img: Images,
    model: Box<dyn Fn() -> Model>,
    act: Arc<dyn Fn(&'static str) + Send + Sync>,
}
thread_local! { static WIN: Cell<Option<&'static Win>> = const { Cell::new(None) }; }

/// Makes the window (hidden) on this thread; model says what to show, act carries out what was clicked. false: no window.
pub fn create(model: impl Fn() -> Model + 'static, act: impl Fn(&'static str) + Send + Sync + 'static) -> bool {
    unsafe {
        let mut token = 0;
        let start = GdiplusStartupInput { GdiplusVersion: 1, ..Default::default() };
        if GdiplusStartup(&mut token, &start, std::ptr::null_mut()) != Ok { return false }
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2); // sharp on every screen
        let inst = HINSTANCE(GetModuleHandleW(None).unwrap_or_default().0);
        let wc = WNDCLASSEXW { cbSize: size_of::<WNDCLASSEXW>() as u32, style: CS_DROPSHADOW, lpfnWndProc: Some(proc), hInstance: inst, hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), lpszClassName: w!("LoorekTrayWindow"), ..Default::default() };
        if RegisterClassExW(&wc) == 0 { return false }
        let Some(h) = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_TOPMOST, w!("LoorekTrayWindow"), &HSTRING::from(APP), WS_POPUP, 0, 0, 10, 10, None, None, Some(inst), None).ok() else { return false };
        // Windows 11: round corners and a border in our colour; older ones ignore it
        let (round, border) = (DWMWCP_ROUND.0 as u32, 0x463229u32);
        let _ = DwmSetWindowAttribute(h, DWMWA_WINDOW_CORNER_PREFERENCE, &round as *const u32 as _, 4);
        let _ = DwmSetWindowAttribute(h, DWMWA_BORDER_COLOR, &border as *const u32 as _, 4);
        let win = Win { hwnd: Cell::new(h), scale: Cell::new(1.0), h: Cell::new(0), cur: Default::default(), hits: Default::default(), hover: Cell::new(""), down: Cell::new(""), focus: Cell::new(None), track: Cell::new(false), hidden: Cell::new(None), shown: Cell::new(None), at: Default::default(), img: Images::new(h), model: Box::new(model), act: Arc::new(act) };
        WIN.set(Some(Box::leak(Box::new(win)))); // lives as long as the program
        true
    }
}
/// Opens the window next to the mouse, or closes it.
pub fn toggle() { if let Some(w) = WIN.get() { unsafe { let _ = PostMessageW(Some(w.hwnd.get()), SHOW, WPARAM(0), LPARAM(0)); } } }

unsafe extern "system" fn proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let Some(w) = WIN.get() else { return DefWindowProcW(h, m, wp, lp) };
    let redraw = || { let _ = InvalidateRect(Some(h), None, false); };
    let pos = || { // what is under the mouse
        let (x, y) = (lp.0 as i16 as f32, (lp.0 >> 16) as i16 as f32);
        w.hits.borrow().iter().find(|(r, _)| x >= r.X && x < r.X + r.Width && y >= r.Y && y < r.Y + r.Height).map_or("", |t| t.1)
    };
    match m {
        // the click on the icon that closed it does not open it again
        SHOW => if w.visible() { w.hide() } else if !w.hidden.get().is_some_and(|t| t.elapsed() < Duration::from_millis(250)) { w.show() },
        WM_ACTIVATE => if wp.0 & 0xffff == 0 { w.hide() }, // a click anywhere else closes it
        WM_TIMER => if w.visible() { // also: a picture has arrived
            // Windows may refuse to make it the active window; it then never hears that it lost the focus
            if GetForegroundWindow() != h && !w.track.get() && w.shown.get().is_none_or(|t| t.elapsed() > Duration::from_secs(3)) { w.hide(); return LRESULT(0) }
            w.cur.replace((w.model)());
            w.place();
            redraw()
        },
        WM_MOUSEMOVE => {
            if !w.track.replace(true) { let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 }); }
            let id = pos();
            if id != w.hover.get() || w.focus.get().is_some() { w.hover.set(id); w.focus.set(None); redraw() }
        }
        WM_MOUSELEAVE => { w.track.set(false); w.hover.set(""); w.down.set(""); redraw() }
        WM_SETCURSOR => {
            SetCursor(LoadCursorW(None, if w.hover.get().is_empty() { IDC_ARROW } else { IDC_HAND }).ok());
            return LRESULT(1);
        }
        WM_LBUTTONDOWN => { w.down.set(pos()); redraw() }
        WM_LBUTTONUP => { let id = pos(); let ok = !id.is_empty() && id == w.down.replace(""); redraw(); if ok { w.click(id) } }
        WM_KEYDOWN => {
            let n = w.hits.borrow().len();
            match VIRTUAL_KEY(wp.0 as u16) {
                VK_ESCAPE => w.hide(),
                VK_TAB | VK_DOWN | VK_RIGHT if n > 0 => w.focus.set(Some(w.focus.get().map_or(0, |f| (f + 1) % n))),
                VK_UP | VK_LEFT if n > 0 => w.focus.set(Some((w.focus.get().unwrap_or(0) + n - 1) % n)),
                VK_RETURN | VK_SPACE => { let id = w.chosen(); if !id.is_empty() { w.click(id) } }
                _ => {}
            }
            redraw()
        }
        WM_ERASEBKGND => return LRESULT(1), // everything is painted below
        WM_PAINT => w.paint(),
        WM_CLOSE => w.hide(), // Alt+F4 only hides it
        _ => return DefWindowProcW(h, m, wp, lp),
    }
    LRESULT(0)
}
impl Win {
    fn visible(&self) -> bool { unsafe { IsWindowVisible(self.hwnd.get()).as_bool() } }
    /// The hit chosen with the keyboard.
    fn chosen(&self) -> &'static str { self.focus.get().and_then(|f| self.hits.borrow().get(f).map(|x| x.1)).unwrap_or("") }
    fn click(&self, id: &'static str) {
        if !id.starts_with("set:") { self.hide() } // the switches leave the window open
        let (act, h) = (self.act.clone(), self.hwnd.get().0 as isize);
        spawn(move || { act(id); unsafe { let _ = PostMessageW(Some(HWND(h as _)), WM_TIMER, WPARAM(1), LPARAM(0)); } })
    }
    fn hide(&self) {
        if !self.visible() { return }
        self.hidden.set(Some(Instant::now()));
        unsafe { let _ = KillTimer(Some(self.hwnd.get()), 1); let _ = ShowWindow(self.hwnd.get(), SW_HIDE); }
    }
    fn show(&self) {
        self.hover.set(""); self.down.set(""); self.focus.set(None); self.shown.set(Some(Instant::now()));
        self.cur.replace((self.model)());
        let h = self.hwnd.get();
        unsafe {
            let mut p = POINT::default();
            let _ = GetCursorPos(&mut p);
            self.at.set(p);
            self.place();
            let _ = ShowWindow(h, SW_SHOW);
            let _ = SetForegroundWindow(h);
            SetTimer(Some(h), 1, 1000, None);
            let _ = InvalidateRect(Some(h), None, false);
        }
    }
    /// Sizes the window to what it shows and keeps it inside the screen, next to the icon.
    fn place(&self) {
        unsafe {
            let at = self.at.get();
            let mon = MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(mon, &mut mi);
            let (mut dx, mut dy) = (0, 0);
            let s = if GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy).is_ok() && dx > 0 { dx as f32 / 96.0 } else { 1.0 };
            self.scale.set(s);
            let (work, gap) = (mi.rcWork, (10.0 * s) as i32);
            for tight in 0..4 { // a small screen: leave out the less important parts
                self.h.set((self.draw(&mut Painter::new(None, s, tight)) * s) as i32);
                if self.h.get() <= work.bottom - work.top - 2 * gap { break }
            }
            let (width, h) = ((WIDTH * s) as i32, self.h.get());
            let x = (at.x - width / 2).max(work.left + gap).min(work.right - gap - width);
            let y = (at.y - h - gap).max(work.top + gap).min(work.bottom - gap - h);
            let _ = SetWindowPos(self.hwnd.get(), Some(HWND_TOPMOST), x, y, width, h, SWP_NOACTIVATE);
        }
    }
    fn paint(&self) {
        unsafe {
            let h = self.hwnd.get();
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            let mut rc = RECT::default();
            let _ = GetClientRect(h, &mut rc);
            let mem = CreateCompatibleDC(Some(dc));
            let bmp = CreateCompatibleBitmap(dc, rc.right, rc.bottom);
            let old = SelectObject(mem, bmp.into());
            let mut g = std::ptr::null_mut();
            if GdipCreateFromHDC(mem, &mut g) == Ok { self.draw_all(g); GdipDeleteGraphics(g); }
            let _ = BitBlt(dc, 0, 0, rc.right, rc.bottom, Some(mem), 0, 0, SRCCOPY);
            SelectObject(mem, old);
            let _ = DeleteObject(bmp.into());
            let _ = DeleteDC(mem);
            let _ = EndPaint(h, &ps);
        }
    }
    /// Paints on a GDI+ surface, leaving out as much as place() decided.
    fn draw_all(&self, g: *mut GpGraphics) {
        unsafe { GdipSetSmoothingMode(g, SmoothingModeAntiAlias); GdipSetTextRenderingHint(g, TextRenderingHintClearTypeGridFit); GdipSetInterpolationMode(g, InterpolationModeHighQualityBicubic); GdipSetPixelOffsetMode(g, PixelOffsetModeHalf); }
        let s = self.scale.get();
        let tight = (0..3).find(|t| (self.draw(&mut Painter::new(None, s, *t)) * s) as i32 <= self.h.get()).unwrap_or(3);
        let mut p = Painter::new(Some(g), s, tight);
        self.draw(&mut p);
        self.hits.replace(std::mem::take(&mut p.hits));
    }
}

// ---- drawing
const BG: u32 = 0xff10131d;
const CARD: u32 = 0xff181c2a;
const CARD2: u32 = 0xff212638;
const LINE: u32 = 0x1cffffff;
const TEXT: u32 = 0xffeef1fb;
const SUB: u32 = 0xffa3a9c2;
const DIM: u32 = 0xff737995;
const ACC: u32 = 0xff38a6ff;
const ACC2: u32 = 0xff8a5cff;
const WARN: u32 = 0xffffc24d;
const KICK: u32 = 0xff53fc18;
const TWITCH: u32 = 0xffa970ff;
const OK_: u32 = 0xff6ccb5f;
const BAD: u32 = 0xffff8f9a;
const L: StringAlignment = StringAlignmentNear;
const C: StringAlignment = StringAlignmentCenter;
const R: StringAlignment = StringAlignmentFar;
const SEGOE: &str = "Segoe UI";
const SIGNS: &str = "Segoe MDL2 Assets";
fn rect(x: f32, y: f32, w: f32, h: f32) -> RectF { RectF { X: x, Y: y, Width: w, Height: h } }
fn solid(c: u32) -> *mut GpBrush { let mut b = std::ptr::null_mut(); unsafe { GdipCreateSolidFill(c, &mut b); } b as _ }

/// Draws in 96-dpi units; without a surface it only measures (sizes do not depend on the texts).
struct Painter { g: Option<*mut GpGraphics>, s: f32, tight: usize, fonts: HashMap<(u32, bool, &'static str), *mut GpFont>, hits: Vec<(RectF, &'static str)> }
impl Drop for Painter { fn drop(&mut self) { for f in self.fonts.values() { unsafe { GdipDeleteFont(*f); } } } }
impl Painter {
    fn new(g: Option<*mut GpGraphics>, s: f32, tight: usize) -> Painter { Painter { g, s, tight, fonts: HashMap::new(), hits: vec![] } }
    fn px(&self, r: RectF) -> RectF { rect(r.X * self.s, r.Y * self.s, r.Width * self.s, r.Height * self.s) }
    fn font(&mut self, size: f32, bold: bool, family: &'static str) -> *mut GpFont {
        let s = self.s;
        *self.fonts.entry((size.to_bits(), bold, family)).or_insert_with(|| unsafe {
            let (mut fam, mut f) = (std::ptr::null_mut(), std::ptr::null_mut());
            for n in [family, SEGOE, "Tahoma"] { if GdipCreateFontFamilyFromName(&HSTRING::from(n), std::ptr::null_mut(), &mut fam) == Ok { break } }
            GdipCreateFont(fam, size * s, if bold { FontStyleBold.0 } else { FontStyleRegular.0 }, UnitPixel, &mut f);
            GdipDeleteFontFamily(fam);
            f
        })
    }
    fn str(&mut self, s: &str, r: RectF, size: f32, bold: bool, c: u32, align: StringAlignment) { self.str_in(SEGOE, s, r, size, bold, c, align) }
    #[allow(clippy::too_many_arguments)]
    fn str_in(&mut self, family: &'static str, s: &str, r: RectF, size: f32, bold: bool, c: u32, align: StringAlignment) {
        let Some(g) = self.g.filter(|_| !s.is_empty()) else { return };
        let (u, font, q) = (HSTRING::from(s), self.font(size, bold, family), self.px(r));
        unsafe {
            let mut f = std::ptr::null_mut();
            GdipCreateStringFormat(StringFormatFlagsNoWrap.0, 0, &mut f); // one line
            GdipSetStringFormatAlign(f, align);
            GdipSetStringFormatLineAlign(f, StringAlignmentCenter);
            GdipSetStringFormatTrimming(f, StringTrimmingEllipsisCharacter);
            let b = solid(c);
            GdipDrawString(g, &u, u.len() as i32, font, &q, f, b);
            GdipDeleteBrush(b);
            GdipDeleteStringFormat(f);
        }
    }
    /// The width of a text on one line, in 96-dpi units.
    fn width(&mut self, s: &str, size: f32, bold: bool) -> f32 {
        let Some(g) = self.g.filter(|_| !s.is_empty()) else { return 0.0 };
        let (u, font, mut out) = (HSTRING::from(s), self.font(size, bold, SEGOE), RectF::default());
        unsafe { GdipMeasureString(g, &u, u.len() as i32, font, &rect(0.0, 0.0, 4000.0, 200.0), std::ptr::null(), &mut out, std::ptr::null_mut(), std::ptr::null_mut()); }
        out.Width / self.s
    }
    fn path(&self, r: RectF, rad: f32) -> *mut GpPath {
        let q = self.px(r);
        let d = (2.0 * rad * self.s).min(q.Width.min(q.Height));
        let mut h = std::ptr::null_mut();
        unsafe {
            GdipCreatePath(FillModeAlternate, &mut h);
            for (x, y, a) in [(q.X, q.Y, 180.0), (q.X + q.Width - d, q.Y, 270.0), (q.X + q.Width - d, q.Y + q.Height - d, 0.0), (q.X, q.Y + q.Height - d, 90.0)] { GdipAddPathArc(h, x, y, d, d, a, 90.0); }
            GdipClosePathFigure(h);
        }
        h
    }
    /// Fills a rounded rectangle, with a gradient when c2 is given and a thin border when line is.
    fn fill(&self, r: RectF, rad: f32, c: u32, c2: u32, line: u32) {
        let Some(g) = self.g.filter(|_| r.Width > 0.0 && r.Height > 0.0) else { return };
        let h = self.path(r, rad);
        unsafe {
            let b = if c2 != 0 {
                let mut b = std::ptr::null_mut();
                GdipCreateLineBrushFromRect(&self.px(rect(r.X - 1.0, r.Y - 1.0, r.Width + 2.0, r.Height + 2.0)), c, c2, LinearGradientModeHorizontal, WrapModeTile, &mut b);
                b as *mut GpBrush
            } else { solid(c) };
            GdipFillPath(g, b, h);
            GdipDeleteBrush(b);
            if line != 0 {
                let mut pen = std::ptr::null_mut();
                GdipCreatePen1(line, self.s.max(1.0), UnitPixel, &mut pen);
                GdipDrawPath(g, pen, h);
                GdipDeletePen(pen);
            }
            GdipDeletePath(h);
        }
    }
    fn image(&self, img: *mut GpImage, r: RectF, rad: f32) {
        let Some(g) = self.g.filter(|_| !img.is_null()) else { return };
        let (h, q) = (self.path(r, rad), self.px(r));
        unsafe { GdipSetClipPath(g, h, CombineModeReplace); GdipDrawImageRect(g, img, q.X, q.Y, q.Width, q.Height); GdipResetClip(g); GdipDeletePath(h); }
    }
    fn hit(&mut self, r: RectF, id: &'static str) { let q = self.px(r); self.hits.push((q, id)) }
}

impl Win {
    /// Lays the window out from top to bottom and returns its height.
    fn draw(&self, p: &mut Painter) -> f32 {
        const PAD: f32 = 14.0;
        const IN: f32 = WIDTH - 28.0;
        let m = &*self.cur.borrow();
        let chosen = self.chosen();
        let on = |id: &str| self.hover.get() == id || chosen == id; // under the mouse, or chosen with the keyboard
        let drawing = p.g.is_some();
        let get = |u: &str| if drawing { self.img.get(u) } else { std::ptr::null_mut() };
        if let Some(g) = p.g {
            unsafe { GdipGraphicsClear(g, BG); }
            p.fill(rect(-40.0, -60.0, WIDTH + 80.0, 130.0), 60.0, 0x2438a6ff, 0x1c8a5cff, 0);
        }
        let mut y = 14.0;

        // name, version, what it is doing
        p.image(self.img.icon(), rect(PAD, y, 40.0, 40.0), 9.0);
        p.str(APP, rect(PAD + 48.0, y - 2.0, 120.0, 24.0), 17.0, true, TEXT, L);
        let w = p.width(APP, 17.0, true);
        p.str(&format!("v{VERSION}"), rect(PAD + 50.0 + w, y, 80.0, 22.0), 11.5, false, DIM, L);
        p.str(&if m.signed { m.user.clone() } else { tr("notSigned") }, rect(PAD + 48.0, y + 20.0, 200.0, 20.0), 12.0, false, SUB, L);
        let (st, sc) = if !m.signed { ("pill.out", BAD) } else if m.active || !m.chans.is_empty() || !m.game.is_empty() { ("pill.run", OK_) } else { ("pill.wait", WARN) };
        let st = tr(st);
        let pw = p.width(&st, 12.0, true) + 28.0;
        p.fill(rect(WIDTH - PAD - pw, y + 7.0, pw, 25.0), 12.5, sc & 0xffffff | 0x22000000, 0, sc & 0xffffff | 0x66000000);
        p.fill(rect(WIDTH - PAD - pw + 10.0, y + 16.5, 6.0, 6.0), 3.0, sc, 0, 0);
        p.str(&st, rect(WIDTH - PAD - pw + 18.0, y + 7.0, pw - 18.0, 25.0), 12.0, true, sc, L);
        y += 52.0;

        if m.waiting > 0 { // drops Loorek cannot claim
            let r = rect(PAD, y, IN, 48.0);
            p.fill(r, 11.0, if on("inventory") { 0x40ffb63c } else { 0x26ffb63c }, 0, 0x88ffb63c);
            p.fill(rect(PAD + 11.0, y + 12.0, 24.0, 24.0), 12.0, 0xffffd45c, 0xffff9f2e, 0);
            p.str("!", rect(PAD + 11.0, y + 11.5, 24.0, 24.0), 15.0, true, 0xff2b1a00, C);
            let btn = tr("claim.open");
            let bw = (p.width(&btn, 12.0, true) + 8.0).min(150.0);
            p.str(&format!("{} · {}", tr("claim.ready"), m.waiting), rect(PAD + 44.0, y + 6.0, IN - 60.0 - bw, 19.0), 13.0, true, 0xffffd77a, L);
            p.str(&m.waiting_games, rect(PAD + 44.0, y + 24.0, IN - 60.0 - bw, 18.0), 12.0, false, SUB, L);
            p.str(&btn, rect(PAD + IN - bw - 10.0, y, bw, 48.0), 12.0, true, TEXT, R);
            p.hit(r, "inventory");
            y += 58.0;
        }

        // the drop being earned and what comes next
        let next = !m.next.is_empty() && p.tight < 2;
        let h = if m.game.is_empty() { 48.0 } else { 88.0 } + if next { 27.0 } else { 0.0 };
        p.fill(rect(PAD, y, IN, h), 12.0, CARD, 0, if on("open:drop") { 0x9938a6ff } else { LINE });
        p.hit(rect(PAD, y, IN, h), "open:drop");
        if m.game.is_empty() {
            p.str(&tr(if m.drops { "tray.idle" } else { "tray.dropsOff" }), rect(PAD + 11.0, y, IN - 22.0, 48.0), 13.0, false, SUB, L);
        } else {
            p.fill(rect(PAD + 11.0, y + 11.0, 50.0, 66.0), 7.0, CARD2, 0, 0);
            p.image(get(&m.art), rect(PAD + 11.0, y + 11.0, 50.0, 66.0), 7.0);
            let (x, mut tw) = (PAD + 70.0, IN - 70.0 - 10.0);
            if !m.img.is_empty() {
                tw -= 46.0;
                p.fill(rect(PAD + IN - 48.0, y + 11.0, 37.0, 37.0), 8.0, CARD2, 0, LINE);
                p.image(get(&m.img), rect(PAD + IN - 48.0, y + 11.0, 37.0, 37.0), 8.0);
            }
            p.str(&m.game, rect(x, y + 7.0, tw, 20.0), 14.0, true, TEXT, L);
            if m.drop.is_empty() { p.str(&tr("slot.waitRead"), rect(x, y + 26.0, tw, 18.0), 12.0, false, SUB, L) } else { p.str(&m.drop, rect(x, y + 26.0, tw, 18.0), 12.0, false, TEXT, L) }
            let pct = if m.req > 0 { m.cur as f32 / m.req as f32 } else { 0.0 };
            let bw = IN - 70.0 - 11.0;
            p.fill(rect(x + 3.0, y + 50.0, bw - 3.0, 6.0), 3.0, 0x1affffff, 0, 0);
            p.fill(rect(x + 3.0, y + 50.0, ((bw - 3.0) * pct).max(6.0), 6.0), 3.0, ACC, ACC2, 0);
            let prog = if m.req > 0 { format!("{} · {}%", with(tr("drop.of"), &[("a", &dur(m.cur * MIN)), ("b", &dur(m.req * MIN))]), (pct * 100.0) as i32) } else { String::new() };
            let pw = p.width(&prog, 11.5, true) + 2.0;
            p.str(&prog, rect(x + bw - pw, y + 60.0, pw, 18.0), 11.5, true, TEXT, R);
            p.str(&with(tr("q.watching"), &[("ch", &m.channel)]), rect(x, y + 60.0, bw - pw - 4.0, 18.0), 11.5, false, SUB, L);
        }
        if next {
            p.fill(rect(PAD + 12.0, y + h - 28.0, IN - 24.0, 1.0), 0.5, LINE, 0, 0);
            let t = tr("tray.next");
            let lw = p.width(&t, 11.5, true) + 2.0;
            p.str(&t, rect(PAD + 9.0, y + h - 26.0, lw, 22.0), 11.5, true, DIM, L);
            p.str(&m.next, rect(PAD + 11.0 + lw, y + h - 26.0, IN - 22.0 - lw, 22.0), 11.5, false, SUB, L);
        }
        y += h + 9.0;

        // the channels watched for points
        if !m.chans.is_empty() && p.tight < 1 {
            let (n, show) = (m.chans.len(), m.chans.len().min(4));
            let h = (12 + 24 * show + if n > show { 18 } else { 0 }) as f32;
            p.fill(rect(PAD, y, IN, h), 12.0, CARD, 0, LINE);
            for (i, c) in m.chans[..show].iter().enumerate() {
                let ly = y + 6.0 + i as f32 * 24.0;
                p.fill(rect(PAD + 13.0, ly + 8.5, 7.0, 7.0), 3.5, if c.kick { KICK } else { TWITCH }, 0, 0);
                let nw = (p.width(&c.name, 12.5, true) + 3.0).min(150.0);
                p.str(&c.name, rect(PAD + 25.0, ly, nw, 24.0), 12.5, true, TEXT, L);
                let bal = if c.known { group(c.points) } else { String::new() };
                let plus = if c.earned > 0 { format!("+{}", group(c.earned)) } else { String::new() };
                let bw = p.width(&bal, 12.0, true) + 2.0;
                p.str(&bal, rect(PAD + IN - 9.0 - bw, ly, bw, 24.0), 12.0, true, TEXT, R);
                let ew = p.width(&plus, 11.5, false) + 2.0;
                p.str(&plus, rect(PAD + IN - 11.0 - bw - ew, ly, ew, 24.0), 11.5, false, OK_, R);
                p.str(&c.game, rect(PAD + 27.0 + nw, ly, IN - 44.0 - nw - bw - ew, 24.0), 11.5, false, DIM, L);
            }
            if n > show { p.str(&format!("+{}", n - show), rect(PAD + 23.0, y + 6.0 + show as f32 * 24.0, 80.0, 16.0), 11.5, false, DIM, L) }
            y += h + 9.0;
        }

        // numbers of this session, and what the program uses
        if p.tight < 2 {
            let tw = (IN - 3.0 * 7.0) / 4.0;
            let up = m.up / MIN;
            for (i, (v, t, col)) in [(format!("+{}", group(m.tw_earned)), "Twitch".to_string(), TWITCH), (format!("+{}", group(m.kick_earned)), "Kick".into(), KICK), (format!("{}:{:02} h", up / 60, up % 60), tr("st.up"), TEXT), (format!("{}%", m.cpu), format!("CPU · {:.0} MB", m.ram), TEXT)].iter().enumerate() {
                let x = PAD + i as f32 * (tw + 7.0);
                p.fill(rect(x, y, tw, 46.0), 10.0, CARD, 0, LINE);
                p.str(v, rect(x + 2.0, y + 5.0, tw - 4.0, 21.0), 13.0, true, *col, C);
                p.str(t, rect(x + 1.0, y + 24.0, tw - 2.0, 17.0), 10.5, false, SUB, C);
            }
            y += 55.0;
        }

        // switches
        let half = (IN - 7.0) / 2.0;
        for (i, (id, text, yes)) in [("set:pointsOn", "tray.points", m.points), ("set:dropsOn", "tray.drops", m.drops), ("set:kickOn", "tray.kick", m.kick), ("set:ntOn", "nt.title", m.notify)].into_iter().enumerate() {
            let r = rect(PAD + (i % 2) as f32 * (half + 7.0), y + (i / 2) as f32 * 43.0, half, 36.0);
            p.fill(r, 10.0, if on(id) { CARD2 } else { CARD }, 0, LINE);
            p.str(&tr(text), rect(r.X + 9.0, r.Y, half - 58.0, 36.0), 12.5, false, TEXT, L);
            let s = rect(r.X + half - 43.0, r.Y + 9.0, 33.0, 18.0);
            p.fill(s, 9.0, if yes { ACC } else { 0xff2b3046 }, if yes { ACC2 } else { 0 }, 0);
            p.fill(rect(s.X + if yes { 18.0 } else { 3.0 }, s.Y + 3.0, 12.0, 12.0), 6.0, if yes { 0xffffffff } else { 0xff9aa0ba }, 0, 0);
            p.hit(r, id);
        }
        y += 88.0;

        // actions
        let r = rect(PAD, y, IN, 38.0);
        let (c1, c2) = if on("open") { (ACC, ACC2) } else { (0xff2f8fe6, 0xff774fe0) };
        p.fill(r, 11.0, c1, c2, 0);
        let label = tr("tray.open");
        let lw = p.width(&label, 13.5, true);
        p.str_in(SIGNS, "\u{e8a7}", rect(PAD + (IN - lw) / 2.0 - 16.0, y + 0.5, 20.0, 38.0), 13.0, false, 0xffffffff, C);
        p.str(&label, rect(PAD + (IN - lw) / 2.0 + 6.0, y, lw + 6.0, 37.0), 13.5, true, 0xffffffff, L);
        p.hit(r, "open");
        y += 45.0;

        let upd = match m.upd_state { "checking" => tr("upd.checking"), "downloading" | "restarting" => tr("upd.stepDl0"), "available" => format!("{} {}", tr("upd.install"), m.upd_latest), _ => tr("tray.update") };
        for (i, (id, sign, text)) in [("refresh", "\u{e72c}", tr("tray.refresh")), ("update", "\u{e896}", upd), ("site", "\u{e774}", tr("tray.site")), ("folder", "\u{e8b7}", tr("tray.folder"))].into_iter().enumerate() {
            let r = rect(PAD + (i % 2) as f32 * (half + 7.0), y + (i / 2) as f32 * 34.0, half, 32.0);
            if on(id) { p.fill(r, 9.0, CARD2, 0, 0) }
            p.str_in(SIGNS, sign, rect(r.X + 6.0, r.Y + 0.5, 24.0, 32.0), 14.0, false, SUB, C);
            p.str(&text, rect(r.X + 32.0, r.Y, half - 34.0, 31.0), 12.5, false, TEXT, L);
            p.hit(r, id);
        }
        y += 72.0;
        p.fill(rect(PAD, y, IN, 1.0), 0.5, LINE, 0, 0);
        y += 5.0;
        let r = rect(PAD, y, IN, 32.0);
        let qc = if on("quit") { p.fill(r, 9.0, 0x2eff8f9a, 0, 0); BAD } else { SUB };
        p.str_in(SIGNS, "\u{e7e8}", rect(r.X + 6.0, r.Y + 0.5, 24.0, 32.0), 14.0, false, qc, C);
        p.str(&tr("quit"), rect(r.X + 32.0, r.Y, IN - 40.0, 31.0), 12.5, false, qc, L);
        p.hit(r, "quit");
        y + 32.0 + 8.0
    }
}

// ---- pictures
type Raw = Arc<Mutex<HashMap<String, Vec<u8>>>>; // downloaded, not decoded yet; empty = on its way or failed
/// Loads game covers and drop pictures in the background and keeps them for the next opening.
struct Images { raw: Raw, done: RefCell<HashMap<String, usize>>, logo: usize, hwnd: isize }
fn decode(raw: &[u8]) -> usize {
    let mut img = std::ptr::null_mut();
    if raw.is_empty() { return 0 }
    // GDI+ reads from the stream for as long as the picture lives, so the stream is never released
    unsafe { if let Some(s) = SHCreateMemStream(Some(raw)) { GdipCreateBitmapFromStream(&s, &mut img); std::mem::forget(s); } }
    img as *mut c_void as usize
}
impl Images {
    fn new(h: HWND) -> Images { Images { raw: Default::default(), done: Default::default(), logo: decode(ICON), hwnd: h.0 as isize } }
    fn icon(&self) -> *mut GpImage { self.logo as _ }
    fn get(&self, url: &str) -> *mut GpImage {
        if url.is_empty() { return std::ptr::null_mut() }
        if let Some(h) = self.done.borrow().get(url) { return *h as _ }
        {
            let mut raw = lock(&self.raw);
            match raw.get_mut(url) {
                Some(b) if !b.is_empty() => { let h = decode(&std::mem::take(b)); self.done.borrow_mut().insert(url.into(), h); return h as _ }
                Some(_) => return std::ptr::null_mut(),
                None => { raw.insert(url.into(), vec![]); }
            }
        }
        let (raw, url, h) = (self.raw.clone(), url.to_string(), self.hwnd);
        spawn(move || {
            let got = net::get(&url, Duration::from_secs(15)).and_then(|mut r| { let mut b = vec![]; if r.status == 200 { r.by_ref().take(3 << 20).read_to_end(&mut b)?; } std::io::Result::Ok(b) });
            let mut raw = lock(&raw);
            match got {
                std::result::Result::Ok(b) if !b.is_empty() => { raw.insert(url, b); drop(raw); unsafe { let _ = PostMessageW(Some(HWND(h as _)), WM_TIMER, WPARAM(1), LPARAM(0)); } }
                std::result::Result::Ok(_) => {}
                Err(_) => { raw.remove(&url); } // no network just now: ask again the next time
            }
        });
        std::ptr::null_mut()
    }
}
