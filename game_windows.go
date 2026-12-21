//go:build windows

package main

import (
	"path/filepath"
	"strings"
	"syscall"
	"time"
	"unsafe"

	"golang.org/x/sys/windows"
	"golang.org/x/sys/windows/registry"
)

// Which game is being played, asked in a way no anti-cheat has a reason to mind: Windows is asked which window
// is in front, how big it is and what the program is called (the same list the Task Manager shows). The game's
// process is never opened, read, hooked or drawn over.

var (
	gmForeground = wlUser32.NewProc("GetForegroundWindow")
	gmRect       = wlUser32.NewProc("GetWindowRect")
	gmMonitor    = wlUser32.NewProc("MonitorFromWindow")
	gmMonInfo    = wlUser32.NewProc("GetMonitorInfoW")
	gmZoomed     = wlUser32.NewProc("IsZoomed")
	gmState      = windows.NewLazySystemDLL("shell32.dll").NewProc("SHQueryUserNotificationState")
)

// notGames are programs that fill the screen, or that Windows lists as games, without being one.
var notGames = map[string]bool{}

func init() {
	for _, n := range strings.Fields(`explorer lockapp searchhost searchapp shellexperiencehost startmenuexperiencehost applicationframehost textinputhost
		chrome msedge firefox zen opera opera_gx brave vivaldi librewolf waterfox thorium iexplore
		vlc mpv mpc-hc mpc-hc64 mpc-be mpc-be64 potplayer potplayermini potplayermini64 wmplayer microsoft.media.player video.ui netflix spotify plex stremio kodi
		powerpnt mstsc msrdc parsecd anydesk teamviewer zoom teams ms-teams discord obs64 obs32 photos code devenv claude loorek
		steam steamwebhelper epicgameslauncher riotclientux riotclientservices leagueclientux leagueclient battle.net eadesktop upc galaxyclient playnite.fullscreenapp
		wallpaper32 wallpaper64 ui32 losslessscaling soundpad`) {
		notGames[n] = true
	}
}

type gameWatch struct {
	running map[uint32]string // games seen in front: they count until they are closed, also when minimized
	listed  map[string]bool   // programs Windows itself has recognised as games
	readAt  time.Time
}

var games gameWatch

// gameName is the program's name without ".exe", or "" when it is not a game: listed says Windows knows it as
// one, full that it fills the screen.
func gameName(exe string, listed, full bool) string {
	n := strings.TrimSuffix(strings.ToLower(exe), ".exe")
	if n == "" || notGames[n] || !(listed || full) {
		return ""
	}
	return n
}

// playingGame is the game being played now, "" = none. Call from one goroutine at a time.
func playingGame() string {
	g := &games
	var names map[uint32]string
	if len(g.running) > 0 {
		names = processNames()
		for pid, n := range g.running {
			if names[pid] != n {
				delete(g.running, pid)
			}
		}
	}
	now := ""
	if h, _, _ := gmForeground.Call(); h != 0 {
		var pid uint32
		wlWindowPID.Call(h, uintptr(unsafe.Pointer(&pid)))
		if _, known := g.running[pid]; !known && pid != 0 {
			if names == nil {
				names = processNames()
			}
			exe := names[pid]
			if time.Since(g.readAt) > time.Minute {
				g.listed, g.readAt = listedGames(), time.Now()
			}
			var state uint32
			gmState.Call(uintptr(unsafe.Pointer(&state)))
			exclusive := state == 3 // QUNS_RUNNING_D3D_FULL_SCREEN
			if n := gameName(exe, g.listed[exe], exclusive || fillsScreen(h)); n != "" {
				now = n
				if g.listed[exe] || exclusive { // certainly a game; anything else counts only while it fills the screen
					if g.running == nil {
						g.running = map[uint32]string{}
					}
					g.running[pid] = exe
				}
			}
		}
	}
	for _, n := range g.running {
		if n = strings.TrimSuffix(n, ".exe"); now == "" || n < now {
			now = n
		}
	}
	return now
}

// fillsScreen: the window covers its whole monitor and is not just maximized.
func fillsScreen(h uintptr) bool {
	if z, _, _ := gmZoomed.Call(h); z != 0 {
		return false
	}
	var r twRect
	if ok, _, _ := gmRect.Call(h, uintptr(unsafe.Pointer(&r))); ok == 0 {
		return false
	}
	mon, _, _ := gmMonitor.Call(h, 2)
	mi := twMonitor{}
	mi.Size = uint32(unsafe.Sizeof(mi))
	if ok, _, _ := gmMonInfo.Call(mon, uintptr(unsafe.Pointer(&mi))); ok == 0 {
		return false
	}
	m := mi.Monitor
	return r.L <= m.L && r.T <= m.T && r.R >= m.R && r.B >= m.B
}

// listedGames reads the names of the programs Windows (its Game Bar) has recognised as games.
func listedGames() map[string]bool {
	out := map[string]bool{}
	const path = `System\GameConfigStore\Children`
	k, err := registry.OpenKey(registry.CURRENT_USER, path, registry.ENUMERATE_SUB_KEYS)
	if err != nil {
		return out
	}
	defer k.Close()
	subs, _ := k.ReadSubKeyNames(-1)
	for _, s := range subs {
		c, err := registry.OpenKey(registry.CURRENT_USER, path+`\`+s, syscall.KEY_QUERY_VALUE)
		if err != nil {
			continue
		}
		if p, _, err := c.GetStringValue("MatchedExeFullPath"); err == nil && p != "" {
			out[strings.ToLower(filepath.Base(p))] = true
		}
		c.Close()
	}
	return out
}
