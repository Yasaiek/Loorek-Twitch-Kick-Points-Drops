//go:build windows

package main

import (
	"strings"
	"syscall"
	"time"
	"unsafe"

	"golang.org/x/sys/windows"
)

// Loorek 0.9.14–0.9.20 could make the panel window see-through (a layered window with an opacity).
// That option is gone; a panel window still open from those versions is made solid again here.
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
	wlPostMessage = wlUser32.NewProc("PostMessageW")
	wlFound       []uintptr
	wlCB          = syscall.NewCallback(wlEnum)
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

// resetWindowLook: for the first two minutes, any panel window ("Loorek", drawn by a browser) that is
// still layered gets its full opacity back and stops being layered.
func resetWindowLook() {
	const gwlExStyle = ^uintptr(19) // -20
	const wsExLayered = 0x00080000
	for i := 0; i < 40; i++ {
		wlFound = wlFound[:0]
		wlEnumWindows.Call(wlCB, 0)
		names := processNames()
		for _, h := range wlFound {
			var pid uint32
			wlWindowPID.Call(h, uintptr(unsafe.Pointer(&pid)))
			if n := names[pid]; !ownProgs[n] || n == "powershell.exe" {
				continue // not a browser window
			}
			if ex, _, _ := wlGetLong.Call(h, gwlExStyle); ex&wsExLayered != 0 {
				wlSetLayered.Call(h, 0, 255, 2) // LWA_ALPHA, fully solid
				wlSetLong.Call(h, gwlExStyle, ex&^wsExLayered)
			}
		}
		time.Sleep(3 * time.Second)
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

// closePanelWindows asks every panel window ("Loorek", drawn by a browser) to close, whichever of the
// browser's processes owns it (Edge hands windows between its processes, so killing the one Loorek
// started is not always enough).
func closePanelWindows() {
	wlFound = wlFound[:0]
	wlEnumWindows.Call(wlCB, 0)
	names := processNames()
	for _, h := range wlFound {
		var pid uint32
		wlWindowPID.Call(h, uintptr(unsafe.Pointer(&pid)))
		if n := names[pid]; ownProgs[n] && n != "powershell.exe" {
			wlPostMessage.Call(h, 0x0010, 0, 0) // WM_CLOSE
		}
	}
}
