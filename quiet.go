package main

import (
	"sync"
	"time"
)

// While a game is being played notifications wait, and they are shown once it is closed (Settings →
// Notifications → "Wait while I play").

type heldMsg struct {
	Kind  string `json:"kind"`
	Title string `json:"title"`
	Body  string `json:"body"`
	URL   string `json:"url,omitempty"`
}

type gameState struct {
	mu   sync.Mutex
	name string    // the game being played, "" = none
	last time.Time // when it was last seen
}

var (
	gameNow  gameState
	findGame = playingGame // tests put their own here
)

// checkGame looks for a game now. A game counts for ten more seconds after it is gone, so that nothing jumps
// out while it is still closing or changing its window.
func (e *Engine) checkGame(now time.Time) string {
	e.mu.Lock()
	on := e.set.Notify.On && e.set.Notify.HoldGame
	e.mu.Unlock()
	g := &gameNow
	g.mu.Lock()
	defer g.mu.Unlock()
	if !on {
		g.name = ""
		return ""
	}
	if n := findGame(); n != "" {
		g.name, g.last = n, now
	} else if now.Sub(g.last) >= iv(10*time.Second) {
		g.name = ""
	}
	return g.name
}

func currentGame() string {
	gameNow.mu.Lock()
	defer gameNow.mu.Unlock()
	return gameNow.name
}

// hold keeps a notification for after the game. Waiting drops are not kept word for word: by then some may be
// claimed, so what still waits is looked up again.
func (e *Engine) hold(m heldMsg) {
	ntf.mu.Lock()
	defer ntf.mu.Unlock()
	e.ntfLoad()
	if m.Kind == "link" {
		ntf.after = true
	} else {
		kept := ntf.held[:0]
		for _, h := range ntf.held {
			if h.Title != m.Title && !(m.Kind == "update" && h.Kind == "update") {
				kept = append(kept, h)
			}
		}
		if ntf.held = append(kept, m); len(ntf.held) > 5 {
			ntf.held = ntf.held[len(ntf.held)-5:]
		}
	}
	e.ntfSave()
}

// releaseHeld shows what was kept, once no game is running.
func (e *Engine) releaseHeld(now time.Time) {
	if showToast == nil {
		return
	}
	e.mu.Lock()
	ntf.mu.Lock()
	e.ntfLoad()
	list := ntf.held
	ntf.held = nil
	if ntf.after && !e.drops.fetchedAt.IsZero() && now.Sub(ntf.asked) >= iv(2*time.Minute) {
		ntf.asked, e.drops.force = now, true // notifyDrops says it after this reading
	}
	if len(list) > 0 {
		e.ntfSave()
	}
	ntf.mu.Unlock()
	e.mu.Unlock()
	for i, m := range list {
		if i > 0 {
			time.Sleep(iv(6 * time.Second))
		}
		e.notify(m.Kind, m.Title, m.Body, m.URL)
	}
}

func (e *Engine) gameLoop() {
	t := time.NewTicker(iv(5 * time.Second))
	defer t.Stop()
	for {
		select {
		case <-e.quit:
			return
		case now := <-t.C:
			if e.checkGame(now) == "" {
				e.releaseHeld(now)
			}
		}
	}
}
