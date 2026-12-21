package main

import (
	"net/url"
	"slices"
	"sort"
	"strings"
	"time"
)

// Drops that are earned but that Loorek will not claim by itself: the game account is not linked, claiming is
// switched off, or Twitch refused the claim. The panel lists them on top of the Drops tab with a "!", and a
// Windows notification keeps reminding of them (notify.go).

const inventoryURL = "https://www.twitch.tv/drops/inventory"

type waitItem struct {
	c   *Campaign
	d   *Drop
	why string // link | manual | failed
}

// waitingDrops lists them, the ones that end first at the top, without those the user has hidden. Call with e.mu held.
func (e *Engine) waitingDrops(now time.Time) []waitItem {
	shown, _ := e.waitingSplit(now)
	return shown
}

// waitingSplit gives the hidden ones separately. Call with e.mu held.
func (e *Engine) waitingSplit(now time.Time) (shown, hidden []waitItem) {
	for _, w := range e.waitingAll(now) {
		if slices.Contains(e.set.HiddenDrops, w.d.ID) {
			hidden = append(hidden, w)
		} else {
			shown = append(shown, w)
		}
	}
	return
}

// waitingHide puts away (or brings back) one waiting drop, or all that wait now in a game. Hidden drops have no
// "!" and no reminders; Loorek still claims them if it can. A drop earned later shows up as usual.
func (e *Engine) waitingHide(id string, on bool) {
	e.mu.Lock()
	defer e.mu.Unlock()
	for _, w := range e.waitingAll(time.Now()) {
		if w.d.ID != id && w.c.Game.ID != id {
			continue
		}
		has := slices.Contains(e.set.HiddenDrops, w.d.ID)
		if on && !has {
			e.set.HiddenDrops = append(e.set.HiddenDrops, w.d.ID)
		} else if !on && has {
			e.set.HiddenDrops = slices.DeleteFunc(e.set.HiddenDrops, func(x string) bool { return x == w.d.ID })
		}
	}
	e.saveSettings()
}

func (e *Engine) waitingAll(now time.Time) []waitItem {
	var out []waitItem
	for _, c := range e.drops.camps {
		if now.After(c.End.Add(24 * time.Hour)) { // Twitch keeps an earned drop claimable for a day after the end
			continue
		}
		for _, d := range c.Drops {
			if d.Claimed || d.Req <= 0 || d.Cur < d.Req || (c.Quest && d.ClaimID == "") {
				continue
			}
			if at, ok := e.drops.claimedAt[d.ID]; ok && now.Sub(at) < iv(30*time.Minute) {
				continue // claimed a moment ago; the account has not caught up yet
			}
			why := ""
			switch {
			case !c.Linked:
				why = "link"
			case e.drops.claimFail[d.ID] >= 3:
				why = "failed"
			case !e.set.AutoClaim:
				why = "manual"
			default:
				continue // Loorek claims it at the next reading
			}
			out = append(out, waitItem{c, d, why})
		}
	}
	sort.Slice(out, func(i, j int) bool {
		a, b := out[i], out[j]
		if !a.c.End.Equal(b.c.End) {
			return a.c.End.Before(b.c.End)
		}
		if a.c.ID != b.c.ID {
			return a.c.ID < b.c.ID
		}
		if a.d.Req != b.d.Req {
			return a.d.Req < b.d.Req
		}
		return a.d.ID < b.d.ID
	})
	return out
}

// waitingView is the list for the panel, grouped by game. Call with e.mu held.
func (e *Engine) waitingView(items []waitItem) []map[string]any {
	ntf.mu.Lock()
	defer ntf.mu.Unlock()
	e.ntfLoad()
	out := []map[string]any{}
	at := map[string]int{}
	for _, w := range items {
		g := w.c.Game
		i, ok := at[g.ID]
		if !ok {
			i = len(out)
			at[g.ID] = i
			out = append(out, map[string]any{"id": g.ID, "slug": g.Slug, "name": g.Name, "art": g.Art, "end": ms(w.c.End), "link": "", "unlinked": false, "muted": true, "drops": []map[string]any{}})
		}
		row := out[i]
		if w.why == "link" {
			row["unlinked"] = true
			if row["link"] == "" {
				row["link"] = w.c.LinkURL
			}
		}
		if !ntf.muted[w.d.ID] {
			row["muted"] = false
		}
		row["drops"] = append(row["drops"].([]map[string]any), map[string]any{"id": w.d.ID, "name": w.d.Name, "img": w.d.Img, "req": w.d.Req, "camp": w.c.Name, "why": w.why, "end": ms(w.c.End)})
	}
	return out
}

// waitingMute switches the reminders off (or back on) for the drops of a game that are waiting now. A drop
// earned later reminds again.
func (e *Engine) waitingMute(gameID string, on bool) {
	e.mu.Lock()
	defer e.mu.Unlock()
	ntf.mu.Lock()
	defer ntf.mu.Unlock()
	e.ntfLoad()
	for _, w := range e.waitingDrops(time.Now()) {
		if w.c.Game.ID != gameID {
			continue
		}
		if on {
			ntf.muted[w.d.ID] = true
		} else {
			delete(ntf.muted, w.d.ID)
		}
	}
	e.ntfSave()
}

// claimNow claims one waiting drop because the user asked for it: ok | link (account not linked) | fail.
func (e *Engine) claimNow(dropID string) string {
	now := time.Now()
	e.mu.Lock()
	var hit *waitItem
	for _, w := range e.waitingAll(now) {
		if w.d.ID == dropID {
			w := w
			hit = &w
		}
	}
	e.mu.Unlock()
	switch {
	case hit == nil:
		return "fail"
	case !hit.c.Linked:
		return "link"
	case e.claimDrop(hit.c, hit.d, now):
		return "ok"
	}
	return "fail"
}

// linkPage keeps an account link only when it leads somewhere: campaigns without one carry Twitch's front page.
func linkPage(raw string) string {
	u, err := url.Parse(strings.TrimSpace(raw))
	if err != nil || u.Host == "" || (u.Scheme != "https" && u.Scheme != "http") {
		return ""
	}
	if h := strings.TrimPrefix(strings.ToLower(u.Host), "www."); h == "twitch.tv" && strings.Trim(u.Path, "/") == "" {
		return ""
	}
	return raw
}

// unlinkedCamp finds the running campaign that makes a game "not linked": it has timed rewards still to be
// claimed. One that says where to link comes first. Call with e.mu held.
func (e *Engine) unlinkedCamp(g GameRef, now time.Time) *Campaign {
	var hit *Campaign
	for _, c := range e.gameCamps(g, now) {
		if c.Linked || c.Quest {
			continue
		}
		open := false
		for _, d := range c.Drops {
			open = open || (d.Req > 0 && !d.Claimed)
		}
		if open && (hit == nil || (hit.LinkURL == "" && c.LinkURL != "")) {
			hit = c
		}
	}
	return hit
}

// autoQueue lists the tracked games that take part in the queue by themselves: they have drops to earn now
// (or a daily reward that opens again later) and were not put into the queue by hand. They are farmed after
// the queue, in this order. Call with e.mu held.
func (e *Engine) autoQueue(now time.Time) []GameRef {
	var out []GameRef
	for _, g := range e.candidates()[len(e.set.Queue):] {
		if st := e.gameStatus(g, now); st == "ready" || st == "today" {
			out = append(out, g)
		}
	}
	return out
}
