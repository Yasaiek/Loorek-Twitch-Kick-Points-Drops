package main

import (
	"net/url"
	"path/filepath"
	"sort"
	"strings"
	"sync"
	"time"
)

// The drops history: everything the account has received from Twitch drops, as Twitch's inventory lists
// it (also what was claimed without Loorek), plus Loorek's own record of what it claimed and for which
// game. Twitch's inventory names no game, so Loorek remembers, for every reward it has seen in an open
// campaign, which game and campaign it belongs to (rewards.json); older rewards fall back to the site
// of the account link.

type histReward struct {
	ID    string    `json:"id"`
	Name  string    `json:"name"`
	Img   string    `json:"img"`
	At    time.Time `json:"at"`
	Count int       `json:"count"`
	Link  string    `json:"link"`
}

type rewardInfo struct {
	Game     GameRef `json:"game"`
	Campaign string  `json:"campaign"`
	Drop     string  `json:"drop"`
}

type claimRec struct {
	At       time.Time `json:"at"`
	Drop     string    `json:"drop"`
	Img      string    `json:"img"`
	Game     GameRef   `json:"game"`
	Campaign string    `json:"campaign"`
	Benefits []string  `json:"benefits"`
}

type history struct {
	mu      sync.Mutex
	dir     string
	inv     []histReward          // the last inventory read
	rewards map[string]rewardInfo // reward id -> its game and campaign
	claims  []claimRec            // what Loorek claimed
	loaded  bool
}

func (h *history) load() {
	if h.loaded {
		return
	}
	h.loaded = true
	h.rewards = map[string]rewardInfo{}
	readJSON(filepath.Join(h.dir, "rewards.json"), &h.rewards)
	readJSON(filepath.Join(h.dir, "claims.json"), &h.claims)
}

// fromInventory: Twitch's list of rewards received, and the open campaigns to learn their games from.
func (h *history) fromInventory(items []any, camps map[string]*Campaign) {
	h.mu.Lock()
	defer h.mu.Unlock()
	h.load()
	inv := make([]histReward, 0, len(items))
	for _, b := range items {
		r := histReward{ID: str(dig(b, "id")), Name: str(dig(b, "name")), Img: str(dig(b, "imageURL")),
			At: parseTime(dig(b, "lastAwardedAt")), Count: int(num(dig(b, "totalCount"))), Link: str(dig(b, "requiredAccountLink"))}
		if r.ID != "" && !r.At.IsZero() {
			inv = append(inv, r)
		}
	}
	h.inv = inv
	changed := false
	for _, c := range camps {
		for _, d := range c.Drops {
			for _, b := range d.Benefits {
				info := rewardInfo{Game: c.Game, Campaign: c.Name, Drop: d.Name}
				if old, ok := h.rewards[b]; !ok || old.Game.Name != info.Game.Name || old.Campaign != info.Campaign {
					h.rewards[b] = info
					changed = true
				}
			}
		}
	}
	if changed {
		writeJSON(filepath.Join(h.dir, "rewards.json"), h.rewards)
	}
}

// claimed: Loorek has just claimed a drop.
func (h *history) claimed(c *Campaign, d *Drop, at time.Time) {
	h.mu.Lock()
	defer h.mu.Unlock()
	h.load()
	h.claims = append(h.claims, claimRec{At: at, Drop: d.Name, Img: d.Img, Game: c.Game, Campaign: c.Name, Benefits: d.Benefits})
	if len(h.claims) > 2000 {
		h.claims = h.claims[len(h.claims)-2000:]
	}
	writeJSON(filepath.Join(h.dir, "claims.json"), h.claims)
}

// view: the whole history, newest first.
func (h *history) view() []map[string]any {
	h.mu.Lock()
	defer h.mu.Unlock()
	h.load()
	byBenefit := map[string]*claimRec{}
	for i := range h.claims {
		for _, b := range h.claims[i].Benefits {
			byBenefit[b] = &h.claims[i]
		}
	}
	used := map[*claimRec]bool{}
	var out []map[string]any
	for _, r := range h.inv {
		info, known := h.rewards[r.ID]
		item := map[string]any{"name": r.Name, "img": r.Img, "at": ms(r.At), "count": r.Count, "site": siteOf(r.Link)}
		if known {
			item["game"], item["art"], item["campaign"] = info.Game.Name, info.Game.Art, info.Campaign
		}
		if c := byBenefit[r.ID]; c != nil && absDur(c.At.Sub(r.At)) < 30*time.Minute {
			item["loorek"] = true
			used[c] = true
			if !known {
				item["game"], item["art"], item["campaign"] = c.Game.Name, c.Game.Art, c.Campaign
			}
		}
		out = append(out, item)
	}
	for i := range h.claims { // claimed by Loorek, but not (yet) in Twitch's list
		c := &h.claims[i]
		if used[c] {
			continue
		}
		dup := false
		for _, b := range c.Benefits {
			for _, r := range h.inv {
				if r.ID == b && !r.At.Before(c.At.Add(-30*time.Minute)) {
					dup = true
				}
			}
		}
		if !dup {
			out = append(out, map[string]any{"name": c.Drop, "img": c.Img, "at": ms(c.At), "count": 1, "game": c.Game.Name, "art": c.Game.Art, "campaign": c.Campaign, "loorek": true})
		}
	}
	sort.SliceStable(out, func(i, j int) bool { return out[i]["at"].(int64) > out[j]["at"].(int64) })
	return out
}

func absDur(d time.Duration) time.Duration {
	if d < 0 {
		return -d
	}
	return d
}

// siteOf: the site of the account link, shown when the game is not known ("ubi.com").
func siteOf(link string) string {
	u, err := url.Parse(link)
	if err != nil || u.Host == "" {
		return ""
	}
	h := strings.TrimPrefix(strings.ToLower(u.Host), "www.")
	if p := strings.Split(h, "."); len(p) > 2 {
		h = strings.Join(p[len(p)-2:], ".")
	}
	return h
}
