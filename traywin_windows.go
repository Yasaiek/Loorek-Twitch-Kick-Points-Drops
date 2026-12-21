//go:build windows

package main

import (
	"fmt"
	"io"
	"math"
	"net/http"
	"runtime"
	"strings"
	"sync"
	"syscall"
	"time"
	"unsafe"

	"golang.org/x/sys/windows"
)

// The window behind the tray icon: what Loorek is doing, its switches and actions, drawn with GDI+ (part of
// Windows) in a small borderless window next to the clock. If it cannot be created the plain menu stays.

var (
	twUser, twGdi  = windows.NewLazySystemDLL("user32.dll"), windows.NewLazySystemDLL("gdi32.dll")
	twPlus, twDwm  = windows.NewLazySystemDLL("gdiplus.dll"), windows.NewLazySystemDLL("dwmapi.dll")
	twShlwapi      = windows.NewLazySystemDLL("shlwapi.dll")
	twKernel       = windows.NewLazySystemDLL("kernel32.dll")
	twDpiThread    = twUser.NewProc("SetThreadDpiAwarenessContext")
	twDpiMonitor   = windows.NewLazySystemDLL("shcore.dll").NewProc("GetDpiForMonitor")
	twPost         = twUser.NewProc("PostMessageW")
	twDefProc      = twUser.NewProc("DefWindowProcW")
	twInvalidate   = twUser.NewProc("InvalidateRect")
	twShow         = twUser.NewProc("ShowWindow")
	twSetTimer     = twUser.NewProc("SetTimer")
	twKillTimer    = twUser.NewProc("KillTimer")
	twSetPos       = twUser.NewProc("SetWindowPos")
	twSetCursor    = twUser.NewProc("SetCursor")
	twLoadCursor   = twUser.NewProc("LoadCursorW")
	twTrackMouse   = twUser.NewProc("TrackMouseEvent")
	twSetFg        = twUser.NewProc("SetForegroundWindow")
	twMemStream    = twShlwapi.NewProc("SHCreateMemStream")
	errTrayWinFail = fmt.Errorf("tray window: not available")
)

type (
	twPoint struct{ X, Y int32 }
	twRect  struct{ L, T, R, B int32 }
	rectF   struct{ X, Y, W, H float32 }
	twClass struct {
		Size, Style                        uint32
		WndProc                            uintptr
		ClsExtra, WndExtra                 int32
		Instance, Icon, Cursor, Background uintptr
		MenuName, ClassName                *uint16
		IconSm                             uintptr
	}
	twMsg struct {
		Hwnd           uintptr
		Message        uint32
		WParam, LParam uintptr
		Time           uint32
		Pt             twPoint
		Private        uint32
	}
	twPaint struct {
		Hdc                uintptr
		Erase              int32
		Rc                 twRect
		Restore, IncUpdate int32
		Reserved           [32]byte
	}
	twTrack struct {
		Size, Flags uint32
		Hwnd        uintptr
		Hover       uint32
	}
	twMonitor struct {
		Size          uint32
		Monitor, Work twRect
		Flags         uint32
	}
	twHit struct {
		r  rectF
		id string
	}
)

const (
	twShowMsg = 0x8000 + 1 // WM_APP+1: show it (or hide it when it is open)
	twHideMsg = 0x8000 + 2
	twWidth   = 392 // in 96-dpi pixels, like every size below
)

type trayWin struct {
	hwnd   uintptr
	scale  float32
	h      int32
	model  func() trayModel
	act    func(id string)
	cur    trayModel
	hits   []twHit
	hover  string
	focus  int // keyboard: the chosen hit, -1 = none
	down   string
	track  bool
	hidden time.Time
	shown  time.Time
	imgs   trayImages
}

func f32(v float32) uintptr { return uintptr(math.Float32bits(v)) }

var gpProcs = map[string]*windows.LazyProc{} // only the window's own thread draws

// gp calls a GDI+ function. The directive keeps what the arguments point to in place during the call.
//
//go:uintptrescapes
func gp(name string, a ...uintptr) uintptr {
	f := gpProcs[name]
	if f == nil {
		f = twPlus.NewProc(name)
		gpProcs[name] = f
	}
	r, _, _ := f.Call(a...)
	return r
}

// newTrayWin starts the window's own thread; model says what to show, act carries out what was clicked.
func newTrayWin(model func() trayModel, act func(string)) (*trayWin, error) {
	w := &trayWin{model: model, act: act, focus: -1, scale: 1}
	w.imgs.changed = func() { twPost.Call(w.hwnd, 0x0113, 1, 0) }
	ready := make(chan error, 1)
	go w.loop(ready)
	return w, <-ready
}

// Toggle opens the window next to the mouse, or closes it.
func (w *trayWin) Toggle() { twPost.Call(w.hwnd, twShowMsg, 0, 0) }

func gdiplusStart() bool {
	if twPlus.Load() != nil {
		return false
	}
	var token uintptr
	in := struct {
		Version       uint32
		Debug         uintptr
		NoBg, NoCodec int32
	}{Version: 1}
	return gp("GdiplusStartup", uintptr(unsafe.Pointer(&token)), uintptr(unsafe.Pointer(&in)), 0) == 0
}

func (w *trayWin) loop(ready chan<- error) {
	runtime.LockOSThread()
	defer func() {
		if r := recover(); r != nil { // an old Windows without one of the calls
			select {
			case ready <- errTrayWinFail:
			default:
			}
		}
	}()
	if !gdiplusStart() {
		ready <- errTrayWinFail
		return
	}
	if twDpiThread.Find() == nil {
		twDpiThread.Call(^uintptr(3)) // PER_MONITOR_AWARE_V2: sharp on every screen
	}
	inst, _, _ := twKernel.NewProc("GetModuleHandleW").Call(0)
	arrow, _, _ := twLoadCursor.Call(0, 32512)
	name, _ := windows.UTF16PtrFromString("LoorekTrayWindow")
	title, _ := windows.UTF16PtrFromString(appName)
	wc := twClass{Style: 0x00020000 /* CS_DROPSHADOW */, WndProc: syscall.NewCallback(w.proc), Instance: inst, Cursor: arrow, ClassName: name}
	wc.Size = uint32(unsafe.Sizeof(wc))
	if r, _, _ := twUser.NewProc("RegisterClassExW").Call(uintptr(unsafe.Pointer(&wc))); r == 0 {
		ready <- errTrayWinFail
		return
	}
	const toolTopmost, popup = 0x80 | 0x8, 0x80000000
	h, _, _ := twUser.NewProc("CreateWindowExW").Call(toolTopmost, uintptr(unsafe.Pointer(name)), uintptr(unsafe.Pointer(title)), popup, 0, 0, 10, 10, 0, 0, inst, 0)
	if h == 0 {
		ready <- errTrayWinFail
		return
	}
	w.hwnd = h
	if twDwm.Load() == nil { // Windows 11: round corners and a border in our colour; older ones ignore it
		set := twDwm.NewProc("DwmSetWindowAttribute")
		round, border := uint32(2), uint32(0x463229)
		set.Call(h, 33, uintptr(unsafe.Pointer(&round)), 4)
		set.Call(h, 34, uintptr(unsafe.Pointer(&border)), 4)
	}
	ready <- nil
	var m twMsg
	get, trans, disp := twUser.NewProc("GetMessageW"), twUser.NewProc("TranslateMessage"), twUser.NewProc("DispatchMessageW")
	for {
		if r, _, _ := get.Call(uintptr(unsafe.Pointer(&m)), 0, 0, 0); int32(r) <= 0 {
			return
		}
		trans.Call(uintptr(unsafe.Pointer(&m)))
		disp.Call(uintptr(unsafe.Pointer(&m)))
	}
}

func (w *trayWin) proc(h, msg, wp, lp uintptr) uintptr {
	pos := func() string { // what is under the mouse
		x, y := float32(int16(lp)), float32(int16(lp>>16))
		for _, t := range w.hits {
			if x >= t.r.X && x < t.r.X+t.r.W && y >= t.r.Y && y < t.r.Y+t.r.H {
				return t.id
			}
		}
		return ""
	}
	redraw := func() { twInvalidate.Call(h, 0, 0) }
	switch uint32(msg) {
	case twShowMsg:
		if vis, _, _ := wlIsVisible.Call(h); vis != 0 {
			w.hide()
		} else if time.Since(w.hidden) > 250*time.Millisecond { // the click on the icon that closed it does not open it again
			w.show()
		}
		return 0
	case twHideMsg:
		w.hide()
		return 0
	case 0x0006: // WM_ACTIVATE: a click anywhere else closes it
		if wp&0xffff == 0 {
			w.hide()
		}
		return 0
	case 0x0113: // WM_TIMER, and "a picture has arrived"
		if vis, _, _ := wlIsVisible.Call(h); vis != 0 {
			// Windows may refuse to make it the active window; it then never hears that it lost the focus
			if fg, _, _ := twUser.NewProc("GetForegroundWindow").Call(); fg != h && !w.track && time.Since(w.shown) > 3*time.Second {
				w.hide()
				return 0
			}
			w.cur = w.model()
			w.place(false)
			redraw()
		}
		return 0
	case 0x0200: // WM_MOUSEMOVE
		if !w.track {
			t := twTrack{Flags: 2, Hwnd: h}
			t.Size = uint32(unsafe.Sizeof(t))
			twTrackMouse.Call(uintptr(unsafe.Pointer(&t)))
			w.track = true
		}
		if id := pos(); id != w.hover || w.focus >= 0 {
			w.hover, w.focus = id, -1
			redraw()
		}
		return 0
	case 0x02A3: // WM_MOUSELEAVE
		w.track, w.hover, w.down = false, "", ""
		redraw()
		return 0
	case 0x0020: // WM_SETCURSOR
		shape := uintptr(32512)
		if w.hover != "" {
			shape = 32649 // a hand
		}
		c, _, _ := twLoadCursor.Call(0, shape)
		twSetCursor.Call(c)
		return 1
	case 0x0201: // WM_LBUTTONDOWN
		w.down = pos()
		redraw()
		return 0
	case 0x0202: // WM_LBUTTONUP
		id := pos()
		ok := id != "" && id == w.down
		w.down = ""
		redraw()
		if ok {
			w.click(id)
		}
		return 0
	case 0x0100: // WM_KEYDOWN
		n := len(w.hits)
		switch wp {
		case 0x1B: // Esc
			w.hide()
		case 0x09, 0x28, 0x27: // Tab, down, right
			if n > 0 {
				w.focus = (w.focus + 1) % n
			}
		case 0x26, 0x25: // up, left
			if n > 0 {
				w.focus = (max(w.focus, 0) + n - 1) % n
			}
		case 0x0D, 0x20: // Enter, space
			if w.focus >= 0 && w.focus < n {
				w.click(w.hits[w.focus].id)
			}
		}
		redraw()
		return 0
	case 0x0014: // WM_ERASEBKGND: everything is painted below
		return 1
	case 0x000F: // WM_PAINT
		w.paint()
		return 0
	case 0x0010: // WM_CLOSE: Alt+F4 only hides it
		w.hide()
		return 0
	}
	r, _, _ := twDefProc.Call(h, msg, wp, lp)
	return r
}

func (w *trayWin) click(id string) {
	if !strings.HasPrefix(id, "set:") { // the switches leave the window open
		w.hide()
	}
	go func() {
		w.act(id)
		twPost.Call(w.hwnd, 0x0113, 1, 0)
	}()
}

func (w *trayWin) hide() {
	if vis, _, _ := wlIsVisible.Call(w.hwnd); vis != 0 {
		w.hidden = time.Now()
		twKillTimer.Call(w.hwnd, 1)
		twShow.Call(w.hwnd, 0)
	}
}

func (w *trayWin) show() {
	w.hover, w.down, w.focus, w.shown = "", "", -1, time.Now()
	w.cur = w.model()
	w.place(true)
	twShow.Call(w.hwnd, 5)
	twSetFg.Call(w.hwnd)
	twSetTimer.Call(w.hwnd, 1, 1000, 0)
	twInvalidate.Call(w.hwnd, 0, 0)
}

var twAnchor twPoint // where the mouse was when it was opened

// place sizes the window to what it shows and keeps it inside the screen, next to the icon.
func (w *trayWin) place(fresh bool) {
	if fresh {
		twUser.NewProc("GetCursorPos").Call(uintptr(unsafe.Pointer(&twAnchor)))
	}
	at := uintptr(uint32(twAnchor.X)) | uintptr(uint32(twAnchor.Y))<<32
	mon, _, _ := twUser.NewProc("MonitorFromPoint").Call(at, 2)
	mi := twMonitor{}
	mi.Size = uint32(unsafe.Sizeof(mi))
	twUser.NewProc("GetMonitorInfoW").Call(mon, uintptr(unsafe.Pointer(&mi)))
	w.scale = 1
	if twDpiMonitor.Find() == nil {
		var dx, dy uint32
		if r, _, _ := twDpiMonitor.Call(mon, 0, uintptr(unsafe.Pointer(&dx)), uintptr(unsafe.Pointer(&dy))); r == 0 && dx > 0 {
			w.scale = float32(dx) / 96
		}
	}
	gap := int32(10 * w.scale)
	room := mi.Work.B - mi.Work.T - 2*gap
	p := &painter{s: w.scale}
	for p.tight = 0; p.tight < 3; p.tight++ { // a small screen: leave out the less important parts
		if w.h = int32(w.draw(p) * w.scale); w.h <= room {
			break
		}
	}
	width := int32(twWidth * w.scale)
	x := min(max(twAnchor.X-width/2, mi.Work.L+gap), mi.Work.R-gap-width)
	y := min(max(twAnchor.Y-w.h-gap, mi.Work.T+gap), mi.Work.B-gap-w.h)
	twSetPos.Call(w.hwnd, ^uintptr(0), uintptr(x), uintptr(y), uintptr(width), uintptr(w.h), 0x0010) // topmost, no activation
}

func (w *trayWin) paint() {
	var ps twPaint
	dc, _, _ := twUser.NewProc("BeginPaint").Call(w.hwnd, uintptr(unsafe.Pointer(&ps)))
	defer twUser.NewProc("EndPaint").Call(w.hwnd, uintptr(unsafe.Pointer(&ps)))
	var rc twRect
	twUser.NewProc("GetClientRect").Call(w.hwnd, uintptr(unsafe.Pointer(&rc)))
	mem, _, _ := twGdi.NewProc("CreateCompatibleDC").Call(dc)
	bmp, _, _ := twGdi.NewProc("CreateCompatibleBitmap").Call(dc, uintptr(rc.R), uintptr(rc.B))
	old, _, _ := twGdi.NewProc("SelectObject").Call(mem, bmp)
	var g uintptr
	if gp("GdipCreateFromHDC", mem, uintptr(unsafe.Pointer(&g))) == 0 {
		w.drawAll(g)
		gp("GdipDeleteGraphics", g)
	}
	twGdi.NewProc("BitBlt").Call(dc, 0, 0, uintptr(rc.R), uintptr(rc.B), mem, 0, 0, 0x00CC0020)
	twGdi.NewProc("SelectObject").Call(mem, old)
	twGdi.NewProc("DeleteObject").Call(bmp)
	twGdi.NewProc("DeleteDC").Call(mem)
}

// drawAll paints on a GDI+ surface, leaving out as much as place() decided.
func (w *trayWin) drawAll(g uintptr) {
	gp("GdipSetSmoothingMode", g, 4)
	gp("GdipSetTextRenderingHint", g, 5)
	gp("GdipSetInterpolationMode", g, 7)
	gp("GdipSetPixelOffsetMode", g, 4)
	p := &painter{s: w.scale}
	for p.tight = 0; p.tight < 3 && int32(w.draw(p)*w.scale) > w.h; p.tight++ {
	}
	p.g = g
	defer p.free()
	w.draw(p)
	w.hits = p.hits
}

// ---- drawing ----

const (
	cBg, cCard, cCard2 = 0xff10131d, 0xff181c2a, 0xff212638
	cLine              = 0x1cffffff
	cText, cSub, cDim  = 0xffeef1fb, 0xffa3a9c2, 0xff737995
	cAcc, cAcc2        = 0xff38a6ff, 0xff8a5cff
	cWarn, cOK, cBad   = 0xffffc24d, 0xff6ccb5f, 0xffff8f9a
	cKick              = 0xff53fc18
	cTwitch            = 0xffa970ff
	icoOpen, icoRedo   = "\ue8a7", "\ue72c"
	icoUpd, icoWeb     = "\ue896", "\ue774"
	icoDir, icoQuit    = "\ue8b7", "\ue7e8"
	alignL             = 0
	alignC             = 1
	alignR             = 2
)

// painter draws in 96-dpi units; with g == 0 it only measures (sizes do not depend on the texts).
type painter struct {
	g     uintptr
	s     float32
	tight int
	fonts map[string]uintptr
	hits  []twHit
}

func (p *painter) free() {
	for _, f := range p.fonts {
		gp("GdipDeleteFont", f)
	}
}

func (p *painter) font(size float32, bold bool, family string) uintptr {
	key := fmt.Sprint(size, bold, family)
	if f := p.fonts[key]; f != 0 {
		return f
	}
	var fam, f uintptr
	for _, n := range []string{family, "Segoe UI", "Tahoma"} {
		u, _ := windows.UTF16PtrFromString(n)
		if gp("GdipCreateFontFamilyFromName", uintptr(unsafe.Pointer(u)), 0, uintptr(unsafe.Pointer(&fam))) == 0 {
			break
		}
	}
	style := uintptr(0)
	if bold {
		style = 1
	}
	gp("GdipCreateFont", fam, f32(size*p.s), style, 2, uintptr(unsafe.Pointer(&f)))
	gp("GdipDeleteFontFamily", fam)
	if p.fonts == nil {
		p.fonts = map[string]uintptr{}
	}
	p.fonts[key] = f
	return f
}

func (p *painter) brush(c uint32) (b uintptr) {
	gp("GdipCreateSolidFill", uintptr(c), uintptr(unsafe.Pointer(&b)))
	return
}

func (p *painter) px(r rectF) rectF { return rectF{r.X * p.s, r.Y * p.s, r.W * p.s, r.H * p.s} }

func (p *painter) str(s string, r rectF, size float32, bold bool, c uint32, align uintptr) {
	p.strIn("Segoe UI", s, r, size, bold, c, align)
}

func (p *painter) strIn(family, s string, r rectF, size float32, bold bool, c uint32, align uintptr) {
	if p.g == 0 || s == "" {
		return
	}
	u, err := windows.UTF16FromString(s)
	if err != nil {
		return
	}
	var f uintptr
	gp("GdipCreateStringFormat", 0x1000, 0, uintptr(unsafe.Pointer(&f))) // one line
	gp("GdipSetStringFormatAlign", f, align)
	gp("GdipSetStringFormatLineAlign", f, 1)
	gp("GdipSetStringFormatTrimming", f, 3)
	b, q := p.brush(c), p.px(r)
	gp("GdipDrawString", p.g, uintptr(unsafe.Pointer(&u[0])), uintptr(len(u)-1), p.font(size, bold, family), uintptr(unsafe.Pointer(&q)), f, b)
	gp("GdipDeleteBrush", b)
	gp("GdipDeleteStringFormat", f)
}

// width of a text on one line, in 96-dpi units.
func (p *painter) width(s string, size float32, bold bool) float32 {
	if p.g == 0 || s == "" {
		return 0
	}
	u, err := windows.UTF16FromString(s)
	if err != nil {
		return 0
	}
	in, out := rectF{0, 0, 4000, 200}, rectF{}
	gp("GdipMeasureString", p.g, uintptr(unsafe.Pointer(&u[0])), uintptr(len(u)-1), p.font(size, bold, "Segoe UI"), uintptr(unsafe.Pointer(&in)), 0, uintptr(unsafe.Pointer(&out)), 0, 0)
	return out.W / p.s
}

func (p *painter) path(r rectF, rad float32) (h uintptr) {
	q := p.px(r)
	d := min(2*rad*p.s, min(q.W, q.H))
	gp("GdipCreatePath", 0, uintptr(unsafe.Pointer(&h)))
	for _, c := range []struct{ x, y, a float32 }{{q.X, q.Y, 180}, {q.X + q.W - d, q.Y, 270}, {q.X + q.W - d, q.Y + q.H - d, 0}, {q.X, q.Y + q.H - d, 90}} {
		gp("GdipAddPathArc", h, f32(c.x), f32(c.y), f32(d), f32(d), f32(c.a), f32(90))
	}
	gp("GdipClosePathFigure", h)
	return
}

// box fills a rounded rectangle, with a gradient when c2 is given and a thin border when line is.
func (p *painter) box(r rectF, rad float32, c, c2, line uint32) {
	if p.g == 0 || r.W <= 0 || r.H <= 0 {
		return
	}
	h := p.path(r, rad)
	var b uintptr
	if c2 != 0 {
		q := p.px(rectF{r.X - 1, r.Y - 1, r.W + 2, r.H + 2})
		gp("GdipCreateLineBrushFromRect", uintptr(unsafe.Pointer(&q)), uintptr(c), uintptr(c2), 0, 0, uintptr(unsafe.Pointer(&b)))
	} else {
		b = p.brush(c)
	}
	gp("GdipFillPath", p.g, b, h)
	gp("GdipDeleteBrush", b)
	if line != 0 {
		var pen uintptr
		gp("GdipCreatePen1", uintptr(line), f32(max(1, p.s)), 2, uintptr(unsafe.Pointer(&pen)))
		gp("GdipDrawPath", p.g, pen, h)
		gp("GdipDeletePen", pen)
	}
	gp("GdipDeletePath", h)
}

func (p *painter) image(img uintptr, r rectF, rad float32) {
	if p.g == 0 || img == 0 {
		return
	}
	h, q := p.path(r, rad), p.px(r)
	gp("GdipSetClipPath", p.g, h, 0)
	gp("GdipDrawImageRect", p.g, img, f32(q.X), f32(q.Y), f32(q.W), f32(q.H))
	gp("GdipResetClip", p.g)
	gp("GdipDeletePath", h)
}

func (p *painter) hit(r rectF, id string) { p.hits = append(p.hits, twHit{p.px(r), id}) }

// draw lays the window out from top to bottom and returns its height.
func (w *trayWin) draw(p *painter) float32 {
	const pad, in = 14, twWidth - 28
	m := &w.cur
	p.hits = nil
	on := func(id string) bool { // under the mouse, or chosen with the keyboard
		return w.hover == id || (w.focus >= 0 && w.focus < len(w.hits) && w.hits[w.focus].id == id)
	}
	if p.g != 0 {
		gp("GdipGraphicsClear", p.g, cBg)
		p.box(rectF{-40, -60, twWidth + 80, 130}, 60, 0x2438a6ff, 0x1c8a5cff, 0)
	}
	y := float32(14)

	// name, version, what it is doing
	p.image(w.imgs.icon(), rectF{pad, y, 40, 40}, 9)
	p.str(appName, rectF{pad + 48, y - 2, 120, 24}, 17, true, cText, alignL)
	p.str("v"+version, rectF{pad + 50 + p.width(appName, 17, true), y, 80, 22}, 11.5, false, cDim, alignL)
	who := m.User
	if !m.SignedIn {
		who = tr("notSigned")
	}
	p.str(who, rectF{pad + 48, y + 20, 200, 20}, 12, false, cSub, alignL)
	st, sc := tr("pill.wait"), uint32(cWarn)
	if !m.SignedIn {
		st, sc = tr("pill.out"), cBad
	} else if m.Active || len(m.Chans) > 0 || m.Game != "" {
		st, sc = tr("pill.run"), cOK
	}
	pw := p.width(st, 12, true) + 28
	p.box(rectF{twWidth - pad - pw, y + 7, pw, 25}, 12.5, sc&0x00ffffff|0x22000000, 0, sc&0x00ffffff|0x66000000)
	p.box(rectF{twWidth - pad - pw + 10, y + 16.5, 6, 6}, 3, sc, 0, 0)
	p.str(st, rectF{twWidth - pad - pw + 18, y + 7, pw - 18, 25}, 12, true, sc, alignL)
	y += 52

	if m.Waiting > 0 { // drops Loorek cannot claim
		r := rectF{pad, y, in, 48}
		bg := uint32(0x26ffb63c)
		if on("inventory") {
			bg = 0x40ffb63c
		}
		p.box(r, 11, bg, 0, 0x88ffb63c)
		p.box(rectF{pad + 11, y + 12, 24, 24}, 12, 0xffffd45c, 0xffff9f2e, 0)
		p.str("!", rectF{pad + 11, y + 11.5, 24, 24}, 15, true, 0xff2b1a00, alignC)
		btn := tr("claim.open")
		bw := min(p.width(btn, 12, true)+8, 150)
		p.str(fmt.Sprintf("%s · %d", tr("claim.ready"), m.Waiting), rectF{pad + 44, y + 6, in - 60 - bw, 19}, 13, true, 0xffffd77a, alignL)
		p.str(m.WaitingGames, rectF{pad + 44, y + 24, in - 60 - bw, 18}, 12, false, cSub, alignL)
		p.str(btn, rectF{pad + in - bw - 10, y, bw, 48}, 12, true, cText, alignR)
		p.hit(r, "inventory")
		y += 58
	}

	// the drop being earned and what comes next
	next := m.Next != "" && p.tight < 2
	h := float32(48)
	if m.Game != "" {
		h = 88
	}
	if next {
		h += 27
	}
	line := uint32(cLine)
	if on("open:drop") {
		line = 0x9938a6ff
	}
	p.box(rectF{pad, y, in, h}, 12, cCard, 0, line)
	p.hit(rectF{pad, y, in, h}, "open:drop")
	if m.Game != "" {
		p.box(rectF{pad + 11, y + 11, 50, 66}, 7, cCard2, 0, 0)
		p.image(w.imgs.get(m.Art, p.g != 0), rectF{pad + 11, y + 11, 50, 66}, 7)
		x, tw := float32(pad+70), float32(in-70-10)
		if m.Img != "" {
			tw -= 46
			p.box(rectF{pad + in - 48, y + 11, 37, 37}, 8, cCard2, 0, cLine)
			p.image(w.imgs.get(m.Img, p.g != 0), rectF{pad + in - 48, y + 11, 37, 37}, 8)
		}
		p.str(m.Game, rectF{x, y + 7, tw, 20}, 14, true, cText, alignL)
		if m.Drop != "" {
			p.str(m.Drop, rectF{x, y + 26, tw, 18}, 12, false, cText, alignL)
		} else {
			p.str(tr("slot.waitRead"), rectF{x, y + 26, tw, 18}, 12, false, cSub, alignL)
		}
		pct := float32(0)
		if m.Req > 0 {
			pct = float32(m.Cur) / float32(m.Req)
		}
		bw := float32(in - 70 - 11)
		p.box(rectF{x + 3, y + 50, bw - 3, 6}, 3, 0x1affffff, 0, 0)
		p.box(rectF{x + 3, y + 50, max(6, (bw-3)*pct), 6}, 3, cAcc, cAcc2, 0)
		prog := ""
		if m.Req > 0 {
			prog = fill(tr("drop.of"), "a", durText(time.Duration(m.Cur)*time.Minute), "b", durText(time.Duration(m.Req)*time.Minute)) + fmt.Sprintf(" · %d%%", int(pct*100))
		}
		pw := p.width(prog, 11.5, true) + 2
		p.str(prog, rectF{x + bw - pw, y + 60, pw, 18}, 11.5, true, cText, alignR)
		p.str(fill(tr("q.watching"), "ch", m.Channel), rectF{x, y + 60, bw - pw - 4, 18}, 11.5, false, cSub, alignL)
	} else {
		t := tr("tray.idle")
		if !m.trayInfo.Drops {
			t = tr("tray.dropsOff")
		}
		p.str(t, rectF{pad + 11, y, in - 22, 48}, 13, false, cSub, alignL)
	}
	if next {
		p.box(rectF{pad + 12, y + h - 28, in - 24, 1}, 0.5, cLine, 0, 0)
		lw := p.width(tr("tray.next"), 11.5, true) + 2
		p.str(tr("tray.next"), rectF{pad + 9, y + h - 26, lw, 22}, 11.5, true, cDim, alignL)
		p.str(m.Next, rectF{pad + 11 + lw, y + h - 26, in - 22 - lw, 22}, 11.5, false, cSub, alignL)
	}
	y += h + 9

	// the channels watched for points
	if n := len(m.Chans); n > 0 && p.tight < 1 {
		show := min(n, 4)
		h := float32(12 + 24*show)
		if n > show {
			h += 18
		}
		p.box(rectF{pad, y, in, h}, 12, cCard, 0, cLine)
		for i, c := range m.Chans[:show] {
			ly, col := y+6+float32(i)*24, uint32(cTwitch)
			if c.Kick {
				col = cKick
			}
			p.box(rectF{pad + 13, ly + 8.5, 7, 7}, 3.5, col, 0, 0)
			nw := min(p.width(c.Name, 12.5, true)+3, 150)
			p.str(c.Name, rectF{pad + 25, ly, nw, 24}, 12.5, true, cText, alignL)
			bal, plus := "", ""
			if c.Known {
				bal = groupNum(c.Points)
			}
			if c.Earned > 0 {
				plus = "+" + groupNum(c.Earned)
			}
			bw := p.width(bal, 12, true) + 2
			p.str(bal, rectF{pad + in - 9 - bw, ly, bw, 24}, 12, true, cText, alignR)
			ew := p.width(plus, 11.5, false) + 2
			p.str(plus, rectF{pad + in - 11 - bw - ew, ly, ew, 24}, 11.5, false, cOK, alignR)
			p.str(c.Game, rectF{pad + 27 + nw, ly, in - 44 - nw - bw - ew, 24}, 11.5, false, cDim, alignL)
		}
		if n > show {
			p.str(fmt.Sprintf("+%d", n-show), rectF{pad + 23, y + 6 + float32(show)*24, 80, 16}, 11.5, false, cDim, alignL)
		}
		y += h + 9
	}

	// numbers of this session, and what the program uses
	if p.tight < 2 {
		tw := float32(in-3*7) / 4
		for i, t := range [][2]string{{"+" + groupNum(m.TwEarned), "Twitch"}, {"+" + groupNum(m.KickEarned), "Kick"}, {fmt.Sprintf("%d:%02d h", int(m.Up.Hours()), int(m.Up.Minutes())%60), tr("st.up")}, {fmt.Sprintf("%s%%", pct1(m.Use.CPU)), fmt.Sprintf("CPU · %.0f MB", m.Use.RAM)}} {
			x := pad + float32(i)*(tw+7)
			p.box(rectF{x, y, tw, 46}, 10, cCard, 0, cLine)
			col := []uint32{cTwitch, cKick, cText, cText}[i]
			p.str(t[0], rectF{x + 2, y + 5, tw - 4, 21}, 13, true, col, alignC)
			p.str(t[1], rectF{x + 1, y + 24, tw - 2, 17}, 10.5, false, cSub, alignC)
		}
		y += 55
	}

	// switches
	half := float32(in-7) / 2
	for i, t := range []struct {
		id, text string
		on       bool
	}{{"set:pointsOn", tr("tray.points"), m.Points}, {"set:dropsOn", tr("tray.drops"), m.trayInfo.Drops}, {"set:kickOn", tr("tray.kick"), m.trayInfo.Kick}, {"set:ntOn", tr("nt.title"), m.Notify}} {
		r := rectF{pad + float32(i%2)*(half+7), y + float32(i/2)*43, half, 36}
		bg := uint32(cCard)
		if on(t.id) {
			bg = cCard2
		}
		p.box(r, 10, bg, 0, cLine)
		p.str(t.text, rectF{r.X + 9, r.Y, half - 58, 36}, 12.5, false, cText, alignL)
		sw := rectF{r.X + half - 43, r.Y + 9, 33, 18}
		if t.on {
			p.box(sw, 9, cAcc, cAcc2, 0)
			p.box(rectF{sw.X + 18, sw.Y + 3, 12, 12}, 6, 0xffffffff, 0, 0)
		} else {
			p.box(sw, 9, 0xff2b3046, 0, 0)
			p.box(rectF{sw.X + 3, sw.Y + 3, 12, 12}, 6, 0xff9aa0ba, 0, 0)
		}
		p.hit(r, t.id)
	}
	y += 88

	// actions
	r := rectF{pad, y, in, 38}
	c1, c2 := uint32(0xff2f8fe6), uint32(0xff774fe0)
	if on("open") {
		c1, c2 = cAcc, cAcc2
	}
	p.box(r, 11, c1, c2, 0)
	label := tr("tray.open")
	lw := p.width(label, 13.5, true)
	p.strIn("Segoe MDL2 Assets", icoOpen, rectF{pad + (in-lw)/2 - 16, y + 0.5, 20, 38}, 13, false, 0xffffffff, alignC)
	p.str(label, rectF{pad + (in-lw)/2 + 6, y, lw + 6, 37}, 13.5, true, 0xffffffff, alignL)
	p.hit(r, "open")
	y += 45

	upd := tr("tray.update")
	switch m.UpdState {
	case "checking":
		upd = tr("upd.checking")
	case "downloading", "restarting":
		upd = tr("upd.stepDl0")
	case "available":
		upd = tr("upd.install") + " " + m.UpdLatest
	}
	for i, t := range []struct{ id, icon, text string }{{"refresh", icoRedo, tr("tray.refresh")}, {"update", icoUpd, upd}, {"site", icoWeb, tr("tray.site")}, {"folder", icoDir, tr("tray.folder")}} {
		r := rectF{pad + float32(i%2)*(half+7), y + float32(i/2)*34, half, 32}
		if on(t.id) {
			p.box(r, 9, cCard2, 0, 0)
		}
		p.strIn("Segoe MDL2 Assets", t.icon, rectF{r.X + 6, r.Y + 0.5, 24, 32}, 14, false, cSub, alignC)
		p.str(t.text, rectF{r.X + 32, r.Y, half - 34, 31}, 12.5, false, cText, alignL)
		p.hit(r, t.id)
	}
	y += 72
	p.box(rectF{pad, y, in, 1}, 0.5, cLine, 0, 0)
	y += 5
	r = rectF{pad, y, in, 32}
	qc := uint32(cSub)
	if on("quit") {
		p.box(r, 9, 0x2eff8f9a, 0, 0)
		qc = cBad
	}
	p.strIn("Segoe MDL2 Assets", icoQuit, rectF{r.X + 6, r.Y + 0.5, 24, 32}, 14, false, qc, alignC)
	p.str(tr("quit"), rectF{r.X + 32, r.Y, in - 40, 31}, 12.5, false, qc, alignL)
	p.hit(r, "quit")
	return y + 32 + 8
}

// ---- pictures ----

// trayImages loads game covers and drop pictures in the background and keeps them for the next opening.
type trayImages struct {
	mu      sync.Mutex
	raw     map[string][]byte  // downloaded, not decoded yet; nil = on its way or failed
	img     map[string]uintptr // decoded (only touched by the window's thread)
	logo    uintptr
	changed func()
}

func decodeImage(raw []byte) (img uintptr) {
	if len(raw) == 0 {
		return 0
	}
	// GDI+ reads from the stream for as long as the picture lives, so the stream is never released
	if s, _, _ := twMemStream.Call(uintptr(unsafe.Pointer(&raw[0])), uintptr(len(raw))); s != 0 {
		gp("GdipCreateBitmapFromStream", s, uintptr(unsafe.Pointer(&img)))
	}
	return
}

func (t *trayImages) icon() uintptr {
	if t.logo == 0 {
		raw, _ := uiFS.ReadFile("ui/icon.png")
		t.logo = decodeImage(raw)
	}
	return t.logo
}

func (t *trayImages) get(url string, load bool) uintptr {
	if url == "" || !load {
		return 0
	}
	if h := t.img[url]; h != 0 {
		return h
	}
	t.mu.Lock()
	defer t.mu.Unlock()
	raw, asked := t.raw[url]
	if len(raw) > 0 {
		if t.img == nil {
			t.img = map[string]uintptr{}
		}
		h := decodeImage(raw)
		t.raw[url] = nil
		t.img[url] = h
		return h
	}
	if asked {
		return 0
	}
	if t.raw == nil {
		t.raw = map[string][]byte{}
	}
	t.raw[url] = nil
	go func() {
		c := http.Client{Timeout: 15 * time.Second}
		res, err := c.Get(url)
		var b []byte
		if err == nil {
			defer res.Body.Close()
			if res.StatusCode == 200 {
				b, err = io.ReadAll(io.LimitReader(res.Body, 3<<20))
			}
		}
		t.mu.Lock()
		if err != nil {
			delete(t.raw, url) // no network just now: ask again the next time
		} else {
			t.raw[url] = b
		}
		t.mu.Unlock()
		if len(b) > 0 && t.changed != nil {
			t.changed()
		}
	}()
	return 0
}
