package main

import (
	"strconv"
	"time"
)

// What the tray window (traywin_windows.go) shows, collected in one go so that drawing never waits for a lock.

type trayChan struct {
	Name, Game string
	Kick       bool
	Points     int64
	Known      bool
	Earned     int64
}

type trayModel struct {
	trayInfo
	SignedIn     bool
	User         string
	Notify       bool
	Waiting      int
	WaitingGames string
	// the drop being earned
	Game, Channel, Drop, Art, Img string
	Cur, Req, Left                int64
	End                           time.Time
	Next                          string
	Chans                         []trayChan
	TwEarned, KickEarned          int64
	Up                            time.Duration
	Use                           Usage
	UpdState, UpdLatest           string
}

// joinShort lists up to n names and says how many more there are.
func joinShort(names []string, n int) string {
	out := ""
	for i, s := range names {
		if i == n {
			return out + " +" + strconv.Itoa(len(names)-n)
		}
		if i > 0 {
			out += ", "
		}
		out += s
	}
	return out
}

func (e *Engine) trayModel() trayModel {
	now := time.Now()
	m := trayModel{trayInfo: e.trayState(), Use: currentUsage()}
	kv := e.kick.view()
	m.KickEarned, _ = kv["earned"].(int64)
	e.mu.Lock()
	defer e.mu.Unlock()
	m.SignedIn, m.User, m.Notify, m.Up = e.authState == "ok", e.auth.Login, e.set.Notify.On, now.Sub(e.started)
	m.UpdState, m.UpdLatest = e.upd.State, e.upd.Latest
	for _, c := range e.set.Channels {
		m.TwEarned += e.rt(c.Login).Earned
	}
	if !m.SignedIn {
		return m
	}
	var games []string
	for _, w := range e.waitingDrops(now) {
		m.Waiting++
		if len(games) == 0 || games[len(games)-1] != w.c.Game.Name {
			games = append(games, w.c.Game.Name)
		}
	}
	m.WaitingGames = joinShort(games, 2)
	f := e.drops.cur
	if f != nil {
		m.Game, m.Channel, m.Art = f.game.Name, f.ch.Name, f.game.Art
		for _, c := range e.drops.camps {
			if m.Art == "" && sameGame(c.Game, f.game) {
				m.Art = c.Game.Art
			}
			if d := c.drop(f.dropID); d != nil && f.dropID != "" {
				m.Drop, m.Img, m.Cur, m.Req, m.End = d.Name, d.Img, min(d.Cur, d.Req), d.Req, c.End
			}
		}
	}
	if e.set.DropsOn {
		var next []string
		for _, g := range append(append([]GameRef(nil), e.set.Queue...), e.autoQueue(now)...) {
			if e.gameStatus(g, now) == "ready" && (f == nil || !sameGame(g, f.game)) {
				next = append(next, g.Name)
			}
		}
		m.Next = joinShort(next, 3)
	}
	for _, ch := range e.slots {
		if f != nil && ch == f.ch {
			continue // shown with the drop
		}
		m.Chans = append(m.Chans, trayChan{Name: firstNonEmpty(ch.Name, ch.Login), Game: ch.Game, Points: ch.Balance, Known: ch.BalKnown, Earned: ch.Earned})
	}
	kc, _ := kv["channels"].([]map[string]any)
	for _, c := range kc {
		if c["watching"] == true {
			t := trayChan{Kick: true}
			t.Name, _ = c["name"].(string)
			t.Game, _ = c["game"].(string)
			t.Points, _ = c["balance"].(int64)
			t.Known, _ = c["balKnown"].(bool)
			t.Earned, _ = c["earned"].(int64)
			m.Chans = append(m.Chans, t)
		}
	}
	return m
}

// durText is a length of time the way the panel writes it.
func durText(d time.Duration) string {
	min := int(d / time.Minute)
	if h := min / 60; h > 0 {
		return fill(tr("dur.hm"), "h", strconv.Itoa(h), "m", strconv.Itoa(min%60))
	}
	return fill(tr("dur.m"), "m", strconv.Itoa(min))
}

// groupNum writes 48210 as "48 210".
func groupNum(n int64) string {
	s := strconv.FormatInt(n, 10)
	for i := len(s) - 3; i > 0 && s[i-1] != '-'; i -= 3 {
		s = s[:i] + "\u00a0" + s[i:]
	}
	return s
}
