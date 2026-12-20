package main

import (
	"path/filepath"
	"strings"
	"sync"
	"time"
)

// Windows notifications: a drop that waits for the game account to be linked, new drops of a tracked game,
// and updates. Each can be switched off in Settings → Notifications; the sound is Loorek's own short chime.

type NotifyCfg struct {
	On       bool `json:"on"`
	Sound    bool `json:"sound"`
	Link     bool `json:"link"`     // a drop is earned but the game account is not linked
	NewDrops bool `json:"newDrops"` // a new campaign for a tracked game
	Update   bool `json:"update"`   // a new version, or Loorek has just updated itself
}

// showToast is set by the tray once it is ready (Windows); nil elsewhere.
var showToast func(title, body string, sound bool, url string)

// notifyFile remembers which campaigns were already seen and which drops were already announced, so a
// restart does not repeat them.
type notifyFile struct {
	Seen []string `json:"seen"`
	Told []string `json:"told"`
}

type notifier struct {
	mu     sync.Mutex
	loaded bool
	seeded bool // the campaigns were read once since the feature exists: only later ones are new
	seen   map[string]bool
	told   map[string]bool
}

var ntf notifier

func (e *Engine) ntfLoad() {
	if ntf.loaded {
		return
	}
	ntf.loaded, ntf.seen, ntf.told = true, map[string]bool{}, map[string]bool{}
	var f notifyFile
	if readJSON(filepath.Join(e.dir, "notify.json"), &f) == nil {
		ntf.seeded = true
		for _, id := range f.Seen {
			ntf.seen[id] = true
		}
		for _, id := range f.Told {
			ntf.told[id] = true
		}
	}
}

func (e *Engine) ntfSave() {
	f := notifyFile{}
	for id := range ntf.seen {
		f.Seen = append(f.Seen, id)
	}
	for id := range ntf.told {
		f.Told = append(f.Told, id)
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
	show(title, body, cfg.Sound, url)
}

// fill puts values into a translated text: fill("{game} …", "game", "Rust").
func fill(s string, kv ...string) string {
	for i := 0; i+1 < len(kv); i += 2 {
		s = strings.ReplaceAll(s, "{"+kv[i]+"}", kv[i+1])
	}
	return s
}

// notifyDrops looks at the campaigns after they were read: drops earned on an unlinked game account, and
// campaigns not seen before for tracked games.
func (e *Engine) notifyDrops(now time.Time) {
	type msg struct{ title, body, url, kind string }
	var out []msg
	e.mu.Lock()
	ntf.mu.Lock()
	e.ntfLoad()
	changed := false
	// earned, but claiming waits for the link
	for _, c := range e.drops.camps {
		if c.Linked || now.After(c.End.Add(24*time.Hour)) {
			continue
		}
		for _, d := range c.Drops {
			if d.Claimed || d.Req <= 0 || d.Cur < d.Req || ntf.told[d.ID] {
				continue
			}
			ntf.told[d.ID], changed = true, true
			out = append(out, msg{tr("ntf.linkT"), fill(tr("ntf.linkB"), "drop", d.Name, "game", c.Game.Name),
				firstNonEmpty(c.LinkURL, "https://www.twitch.tv/drops/inventory"), "link"})
		}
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
	for id := range ntf.told {
		if !live[id] {
			delete(ntf.told, id)
			changed = true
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
