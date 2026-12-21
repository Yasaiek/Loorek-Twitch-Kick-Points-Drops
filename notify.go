package main

import (
	"path/filepath"
	"slices"
	"strconv"
	"strings"
	"sync"
	"time"
)

// Windows notifications: a drop that waits to be claimed (and reminders of it), new drops of a tracked game,
// and updates. Each can be switched off in Settings → Notifications; the sound is Loorek's own short chime.

type NotifyCfg struct {
	On       bool `json:"on"`
	Sound    bool `json:"sound"`
	Link     bool `json:"link"`     // a drop is earned but Loorek will not claim it by itself (waiting.go)
	NewDrops bool `json:"newDrops"` // a new campaign for a tracked game
	Update   bool `json:"update"`   // a new version, or Loorek has just updated itself

	RemindMin int  `json:"remindMin"` // remind of waiting drops every so many minutes, 0 = only once
	HoldGame  bool `json:"holdGame"`  // while a game is being played they wait until it is closed (quiet.go)
}

// showToast is set by the tray once it is ready (Windows); nil elsewhere.
var showToast func(title, body string, sound bool, url string)

// notifyFile remembers which campaigns were already seen and which drops were already announced, so a
// restart does not repeat them.
type notifyFile struct {
	Seen []string `json:"seen"`
	Told []string `json:"told"`

	Muted  []string  `json:"muted,omitempty"` // waiting drops the user does not want to be reminded of
	Remind time.Time `json:"remind"`          // when the last reminder (or the first notice) was shown
	Held   []heldMsg `json:"held,omitempty"`  // kept until the game being played is closed
	After  bool      `json:"after,omitempty"` // the same for waiting drops: say what still waits then
}

type notifier struct {
	mu     sync.Mutex
	loaded bool
	seeded bool // the campaigns were read once since the feature exists: only later ones are new
	seen   map[string]bool
	told   map[string]bool
	muted  map[string]bool
	remind time.Time
	held   []heldMsg
	after  bool
	asked  time.Time // when a fresh reading was last asked for because a reminder is due
}

var ntf notifier

func (e *Engine) ntfLoad() {
	if ntf.loaded {
		return
	}
	ntf.loaded, ntf.seen, ntf.told, ntf.muted = true, map[string]bool{}, map[string]bool{}, map[string]bool{}
	var f notifyFile
	if readJSON(filepath.Join(e.dir, "notify.json"), &f) == nil {
		ntf.seeded = true
		for _, id := range f.Seen {
			ntf.seen[id] = true
		}
		for _, id := range f.Told {
			ntf.told[id] = true
		}
		for _, id := range f.Muted {
			ntf.muted[id] = true
		}
		ntf.remind, ntf.held, ntf.after = f.Remind, f.Held, f.After
	}
}

func (e *Engine) ntfSave() {
	f := notifyFile{Remind: ntf.remind, Held: ntf.held, After: ntf.after}
	for id := range ntf.seen {
		f.Seen = append(f.Seen, id)
	}
	for id := range ntf.told {
		f.Told = append(f.Told, id)
	}
	for id := range ntf.muted {
		f.Muted = append(f.Muted, id)
	}
	writeJSON(filepath.Join(e.dir, "notify.json"), &f)
}

// notify shows a notification of a kind ("link", "new", "update", "test") if the settings allow it.
// url: opened when it is clicked; empty = the panel.
func (e *Engine) notify(kind, title, body, url string) {
	e.mu.Lock()
	cfg := e.set.Notify
	e.mu.Unlock()
	show := showToast
	if show == nil || !cfg.On {
		return
	}
	switch kind {
	case "link":
		if !cfg.Link {
			return
		}
	case "new":
		if !cfg.NewDrops {
			return
		}
	case "update":
		if !cfg.Update {
			return
		}
	}
	if kind != "test" && e.checkGame(time.Now()) != "" {
		e.hold(heldMsg{kind, title, body, url})
		return
	}
	show(title, body, cfg.Sound, url)
}

// fill puts values into a translated text: fill("{game} …", "game", "Rust").
func fill(s string, kv ...string) string {
	for i := 0; i+1 < len(kv); i += 2 {
		s = strings.ReplaceAll(s, "{"+kv[i]+"}", kv[i+1])
	}
	return s
}

// remindDue: a reminder of the waiting drops should be shown now. Call with e.mu and ntf.mu held.
func (e *Engine) remindDue(items []waitItem, now time.Time) bool {
	cfg := e.set.Notify
	if !cfg.On || !cfg.Link || cfg.RemindMin <= 0 || currentGame() != "" || now.Sub(ntf.remind) < iv(time.Duration(cfg.RemindMin)*time.Minute) {
		return false
	}
	for _, w := range items {
		if !ntf.muted[w.d.ID] {
			return true
		}
	}
	return false
}

// remindStep asks for a fresh reading of the account when a reminder is due, so that nobody is reminded of a
// drop that has been claimed on Twitch meanwhile. The reminder itself follows the reading (notifyDrops).
func (e *Engine) remindStep(now time.Time) {
	if showToast == nil {
		return
	}
	e.mu.Lock()
	defer e.mu.Unlock()
	if e.drops.fetchedAt.IsZero() || !e.set.Notify.On || e.set.Notify.RemindMin <= 0 {
		return
	}
	ntf.mu.Lock()
	defer ntf.mu.Unlock()
	e.ntfLoad()
	if now.Sub(ntf.asked) < iv(2*time.Minute) || !e.remindDue(e.waitingDrops(now), now) {
		return
	}
	ntf.asked, e.drops.force = now, true
}

// waitText says what is waiting, in one notification: a single drop by its name, more of them by number.
func waitText(items []waitItem) string {
	if len(items) == 1 {
		return fill(tr("ntf.waitB"), "drop", items[0].d.Name, "game", items[0].c.Game.Name)
	}
	var games []string
	seen := map[string]bool{}
	for _, w := range items {
		if !seen[w.c.Game.ID] {
			seen[w.c.Game.ID] = true
			games = append(games, w.c.Game.Name)
		}
	}
	names := strings.Join(games[:min(len(games), 3)], ", ")
	if len(games) > 3 {
		names += "…"
	}
	return fill(tr("ntf.waitMany"), "n", strconv.Itoa(len(items)), "games", names)
}

// notifyDrops looks at the campaigns after they were read: drops that wait to be claimed by hand, and
// campaigns not seen before for tracked games.
func (e *Engine) notifyDrops(now time.Time) {
	type msg struct{ title, body, url, kind string }
	var out []msg
	e.mu.Lock()
	ntf.mu.Lock()
	e.ntfLoad()
	changed := false
	// earned, but Loorek will not claim it: said once when it happens, then every so often until it is claimed
	waiting := e.waitingDrops(now)
	var fresh, due []waitItem
	for _, w := range waiting {
		if !ntf.told[w.d.ID] && showToast != nil { // (right after the start the tray may not be ready to show it)
			ntf.told[w.d.ID], changed = true, true
			fresh = append(fresh, w)
		}
		if !ntf.muted[w.d.ID] {
			due = append(due, w)
		}
	}
	switch {
	case len(fresh) == 1 && fresh[0].why == "link" && fresh[0].c.LinkURL != "":
		w := fresh[0]
		out = append(out, msg{tr("ntf.linkT"), fill(tr("ntf.linkB"), "drop", w.d.Name, "game", w.c.Game.Name), w.c.LinkURL, "link"})
	case len(fresh) > 0:
		out = append(out, msg{tr("ntf.linkT"), waitText(fresh), inventoryURL, "link"})
	case showToast != nil && (e.remindDue(waiting, now) || (ntf.after && len(due) > 0 && currentGame() == "")):
		out = append(out, msg{tr("ntf.waitT"), waitText(due), inventoryURL, "link"})
	}
	if len(out) > 0 {
		ntf.remind, changed = now, true
	}
	if ntf.after && currentGame() == "" { // said just now, or nothing waits any more
		ntf.after, changed = false, true
	}
	// new campaigns of tracked games, one notification per game
	newBy := map[string][]*Campaign{}
	var order []GameRef
	for id, c := range e.drops.camps {
		if ntf.seen[id] {
			continue
		}
		ntf.seen[id], changed = true, true
		if !ntf.seeded || !now.Before(c.End) {
			continue
		}
		timed := false
		for _, d := range c.Drops {
			timed = timed || d.Req > 0
		}
		if !timed {
			continue
		}
		for _, t := range e.set.Tracked {
			hit := sameGame(t, c.Game)
			for _, g := range c.Cats {
				hit = hit || sameGame(t, g)
			}
			if hit {
				if newBy[t.ID] == nil {
					order = append(order, t)
				}
				newBy[t.ID] = append(newBy[t.ID], c)
				break
			}
		}
	}
	for _, g := range order {
		var names []string
		for _, c := range newBy[g.ID] {
			for _, d := range c.Drops {
				if d.Req > 0 && len(names) < 3 {
					names = append(names, d.Name)
				}
			}
		}
		c := newBy[g.ID][0]
		body := c.Name
		if len(names) > 0 {
			body += " · " + strings.Join(names, ", ")
		}
		out = append(out, msg{fill(tr("ntf.newT"), "game", g.Name), body, "", "new"})
	}
	// forget what is gone, so the file does not grow forever
	for id := range ntf.seen {
		if e.drops.camps[id] == nil {
			delete(ntf.seen, id)
			changed = true
		}
	}
	live := map[string]bool{}
	for _, c := range e.drops.camps {
		for _, d := range c.Drops {
			live[d.ID] = true
		}
	}
	for _, m := range []map[string]bool{ntf.told, ntf.muted} {
		for id := range m {
			if !live[id] {
				delete(m, id)
				changed = true
			}
		}
	}
	if n := len(e.set.HiddenDrops); n > 0 && len(live) > 0 {
		if e.set.HiddenDrops = slices.DeleteFunc(e.set.HiddenDrops, func(id string) bool { return !live[id] }); len(e.set.HiddenDrops) != n {
			e.saveSettings()
		}
	}
	ntf.seeded = true
	if changed {
		e.ntfSave()
	}
	ntf.mu.Unlock()
	e.mu.Unlock()
	for i, m := range out {
		if i > 0 {
			time.Sleep(1500 * time.Millisecond) // one after another, not on top of each other
		}
		e.notify(m.kind, m.title, m.body, m.url)
	}
}
