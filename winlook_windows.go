//go:build windows

package main

import (
	"strings"
	"syscall"
	"time"
	"unsafe"

	"golang.org/x/sys/windows"
)

// The panel window's look: how see-through it is. The window belongs to the browser, so Loorek finds it
// (its own browser process, the page title "Loorek") and makes it a layered window with that opacity.
var (
	wlUser32      = windows.NewLazySystemDLL("user32.dll")
	wlEnumWindows = wlUser32.NewProc("EnumWindows")
	wlIsVisible   = wlUser32.NewProc("IsWindowVisible")
	wlClassName   = wlUser32.NewProc("GetClassNameW")
	wlWindowText  = wlUser32.NewProc("GetWindowTextW")
	wlWindowPID   = wlUser32.NewProc("GetWindowThreadProcessId")
	wlGetLong     = wlUser32.NewProc("GetWindowLongPtrW")
	wlSetLong     = wlUser32.NewProc("SetWindowLongPtrW")
	wlSetLayered  = wlUser32.NewProc("SetLayeredWindowAttributes")
	wlFound       []uintptr
	wlCB          = syscall.NewCallback(wlEnum)
	wlApplied     = map[uintptr]int{}
)

func wlEnum(h, _ uintptr) uintptr {
	if v, _, _ := wlIsVisible.Call(h); v == 0 {
		return 1
	}
	buf := make([]uint16, 64)
	wlClassName.Call(h, uintptr(unsafe.Pointer(&buf[0])), 64)
	if syscall.UTF16ToString(buf) != "Chrome_WidgetWin_1" {
		return 1
	}
	wlWindowText.Call(h, uintptr(unsafe.Pointer(&buf[0])), 64)
	if syscall.UTF16ToString(buf) == appName {
		wlFound = append(wlFound, h)
	}
	return 1
}

// windowLook keeps the opacity chosen in the settings on the panel windows (new ones too).
func (e *Engine) windowLook() {
	const gwlExStyle = ^uintptr(19) // -20
	const wsExLayered = 0x00080000
	for {
		e.mu.Lock()
		alpha := e.set.WinAlpha
		e.mu.Unlock()
		if alpha < 40 || alpha > 100 {
			alpha = 100
		}
		wlFound = wlFound[:0]
		wlEnumWindows.Call(wlCB, 0)
		// the panel's window: titled "Loorek" and drawn by a browser program (Edge hands its windows between
		// its own processes, so the process Loorek started is not always the one that owns the window)
		own := map[uint32]bool{}
		for _, p := range ourProcesses() {
			own[p] = true
		}
		for p, n := range processNames() {
			if ownProgs[n] && n != "powershell.exe" {
				own[p] = true
			}
		}
		for _, h := range wlFound {
			var pid uint32
			wlWindowPID.Call(h, uintptr(unsafe.Pointer(&pid)))
			if !own[pid] || wlApplied[h] == alpha {
				continue // another program's window, or already like that
			}
			ex, _, _ := wlGetLong.Call(h, gwlExStyle)
			if alpha >= 100 {
				if ex&wsExLayered != 0 && wlApplied[h] != 0 {
					wlSetLayered.Call(h, 0, 255, 2)
				}
			} else {
				if ex&wsExLayered == 0 {
					wlSetLong.Call(h, gwlExStyle, ex|wsExLayered)
				}
				wlSetLayered.Call(h, 0, uintptr(alpha*255/100), 2) // LWA_ALPHA
			}
			wlApplied[h] = alpha
		}
		time.Sleep(1500 * time.Millisecond)
	}
}

// processNames: every running process's program name (lower case).
func processNames() map[uint32]string {
	out := map[uint32]string{}
	snap, err := windows.CreateToolhelp32Snapshot(windows.TH32CS_SNAPPROCESS, 0)
	if err != nil {
		return out
	}
	defer windows.CloseHandle(snap)
	var pe windows.ProcessEntry32
	pe.Size = uint32(unsafe.Sizeof(pe))
	for err = windows.Process32First(snap, &pe); err == nil; err = windows.Process32Next(snap, &pe) {
		out[pe.ProcessID] = strings.ToLower(windows.UTF16ToString(pe.ExeFile[:]))
	}
	return out
}
