package main

import (
	"net/url"
	"path/filepath"
	"regexp"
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
	Req      int64   `json:"req"` // minutes of watching the drop needed
}

type claimRec struct {
	At       time.Time `json:"at"`
	Drop     string    `json:"drop"`
	Img      string    `json:"img"`
	Game     GameRef   `json:"game"`
	Campaign string    `json:"campaign"`
	Benefits []string  `json:"benefits"`
	Req      int64     `json:"req"` // minutes of watching the drop needed
}

// watched: how long Loorek watched for a game's drops, per day ("2026-11-29" -> seconds)
type watchRec struct {
	Game GameRef          `json:"game"`
	Days map[string]int64 `json:"days"`
}

type history struct {
	mu      sync.Mutex
	dir     string
	inv     []histReward          // the last inventory read
	rewards map[string]rewardInfo // reward id -> its game and campaign
	claims  []claimRec            // what Loorek claimed
	watch   map[string]*watchRec  // game name -> time spent watching for its drops
	arts    map[string]artRec     // game name -> its box art, found with Twitch's category search
	savedAt time.Time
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
	h.watch = map[string]*watchRec{}
	readJSON(filepath.Join(h.dir, "watched.json"), &h.watch)
	h.arts = map[string]artRec{}
	readJSON(filepath.Join(h.dir, "arts.json"), &h.arts)
}

// artRec: a game's box art as Twitch's category search gave it ("" = not found; tried again after a few days).
type artRec struct {
	Art string    `json:"art"`
	At  time.Time `json:"at"`
}

// needArts: the guessed games whose box art is not known yet (lock taken here).
func (h *history) needArts() []string {
	h.mu.Lock()
	defer h.mu.Unlock()
	h.load()
	known := map[string]bool{}
	for _, r := range h.rewards {
		if r.Game.Art != "" {
			known[r.Game.Name] = true
		}
	}
	for _, c := range h.claims {
		if c.Game.Art != "" {
			known[c.Game.Name] = true
		}
	}
	guess, seen, out := h.gameGuesser(map[string]*claimRec{}), map[string]bool{}, []string{}
	for _, r := range h.inv {
		if _, ok := h.rewards[r.ID]; ok {
			continue
		}
		g, tw := guess(r)
		if tw || g.Name == "" || known[g.Name] || seen[g.Name] {
			continue
		}
		seen[g.Name] = true
		if a, ok := h.arts[g.Name]; ok && (a.Art != "" || time.Since(a.At) < 72*time.Hour) {
			continue
		}
		out = append(out, g.Name)
	}
	return out
}

func (h *history) setArt(name, art string) {
	h.mu.Lock()
	defer h.mu.Unlock()
	h.load()
	h.arts[name] = artRec{Art: art, At: time.Now()}
	writeJSON(filepath.Join(h.dir, "arts.json"), h.arts)
}

// watched: Loorek watched for this game's drops for a while (saved at most once a minute).
func (h *history) watched(g GameRef, at time.Time, sec int64) {
	if g.Name == "" || sec <= 0 {
		return
	}
	h.mu.Lock()
	defer h.mu.Unlock()
	h.load()
	w := h.watch[g.Name]
	if w == nil {
		w = &watchRec{Days: map[string]int64{}}
		h.watch[g.Name] = w
	}
	if g.Art != "" || w.Game.Name == "" {
		w.Game = g
	}
	w.Days[at.Format("2006-01-02")] += sec
	if time.Since(h.savedAt) > time.Minute {
		h.savedAt = time.Now()
		writeJSON(filepath.Join(h.dir, "watched.json"), h.watch)
	}
}

func (h *history) save() {
	h.mu.Lock()
	defer h.mu.Unlock()
	if h.loaded {
		writeJSON(filepath.Join(h.dir, "watched.json"), h.watch)
	}
}

// watchView: the time spent per game and day.
func (h *history) watchView() map[string]any {
	h.mu.Lock()
	defer h.mu.Unlock()
	h.load()
	out := map[string]any{}
	for name, w := range h.watch {
		out[name] = map[string]any{"art": w.Game.Art, "days": w.Days}
	}
	return out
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
				info := rewardInfo{Game: c.Game, Campaign: c.Name, Drop: d.Name, Req: d.Req}
				if old, ok := h.rewards[b]; !ok || old.Game.Name != info.Game.Name || old.Campaign != info.Campaign || old.Req != info.Req {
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
	h.claims = append(h.claims, claimRec{At: at, Drop: d.Name, Img: d.Img, Game: c.Game, Campaign: c.Name, Benefits: d.Benefits, Req: d.Req})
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
	guess := h.gameGuesser(byBenefit)
	var out []map[string]any
	for _, r := range h.inv {
		info, known := h.rewards[r.ID]
		item := map[string]any{"name": r.Name, "img": r.Img, "at": ms(r.At), "count": r.Count, "site": siteOf(r.Link)}
		if known {
			item["game"], item["art"], item["campaign"] = info.Game.Name, info.Game.Art, info.Campaign
			if info.Req > 0 {
				item["req"] = info.Req
			}
		} else if c := byBenefit[r.ID]; c == nil {
			if g, twitch := guess(r); twitch {
				item["twitch"] = true // Twitch's own rewards (Prime, Audible, badges…)
			} else if g.Name != "" {
				item["game"], item["art"] = g.Name, g.Art
			}
		}
		if c := byBenefit[r.ID]; c != nil && absDur(c.At.Sub(r.At)) < 30*time.Minute {
			item["loorek"] = true
			if c.Req > 0 {
				item["req"] = c.Req
			}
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
			out = append(out, map[string]any{"name": c.Drop, "img": c.Img, "at": ms(c.At), "count": 1, "game": c.Game.Name, "art": c.Game.Art, "campaign": c.Campaign, "loorek": true, "req": c.Req})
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

// Twitch's inventory names no game. For a reward never seen in an open campaign, the game is worked
// out in this order: the game written in the reward's own id ("…_CUSTOM_ID_cyberpunk_2077.209"); the
// game of the other rewards from the same publisher (the id starts with the publisher's number) or with
// the same account site, when they nearly all belong to one; or the usual game of the account site.
var siteGames = map[string]string{"gaijin.net": "War Thunder", "ubi.com": "Rainbow Six Siege", "marvelrivals.com": "Marvel Rivals",
	"seaofthieves.com": "Sea of Thieves", "facepunch.com": "Rust", "aniimo.com": "Aniimo", "cdprojektred.com": "Cyberpunk 2077",
	"embark-studios.com": "ARC Raiders", "ea.com": "Battlefield 6", "wardogs.com": "WARDOGS", "rockstargames.com": "GTA Online", "bungie.net": "Destiny 2", "riotgames.com": "VALORANT",
	"warframe.com": "Warframe", "pubg.com": "PUBG: BATTLEGROUNDS", "deltaforce.com": "Delta Force", "hoyoverse.com": "Genshin Impact"}

// an id naming an item rather than a game ("esportspack_2026_stage2")
var reNotGame = regexp.MustCompile(`(pack|stage|bundle|esport|skin|charm|drop|reward|week|day|season|_s\d|livery|emote)`)

var reSlug = regexp.MustCompile(`_CUSTOM_ID_([a-z][a-z0-9]*(?:_[a-z0-9]+)*?)\.\d+$`)

func idPrefix(id string) string {
	if i := strings.Index(id, "_CUSTOM_ID"); i > 0 {
		return id[:i]
	}
	return ""
}

// the way the games named in reward ids are written properly
var slugNames = map[string]string{"the_witcher_3_wild_hunt": "The Witcher 3: Wild Hunt", "the_witcher_3_wild_hunt_remastered": "The Witcher 3: Wild Hunt",
	"cyberpunk_2077": "Cyberpunk 2077", "cyberpunk_2077_phantom_liberty": "Cyberpunk 2077"}

func titleWords(s string) string {
	if n, ok := slugNames[s]; ok {
		return n
	}
	w := strings.Fields(strings.ReplaceAll(s, "_", " "))
	for i, x := range w {
		w[i] = strings.ToUpper(x[:1]) + x[1:]
	}
	return strings.Join(w, " ")
}

func boxArtByName(name string) string {
	return "https://static-cdn.jtvnw.net/ttv-boxart/" + url.PathEscape(name) + "-144x192.jpg"
}

// gameGuesser: learns from the rewards whose game is known, then guesses for the rest (lock held).
func (h *history) gameGuesser(byBenefit map[string]*claimRec) func(r histReward) (GameRef, bool) {
	type tally map[string]int
	byPrefix, bySite := map[string]tally{}, map[string]tally{}
	arts := map[string]string{} // every game's box art known from the campaigns and claims seen so far
	for _, r := range h.rewards {
		if r.Game.Art != "" && r.Game.Name != "" {
			arts[r.Game.Name] = r.Game.Art
		}
	}
	for _, c := range h.claims {
		if c.Game.Art != "" && c.Game.Name != "" && arts[c.Game.Name] == "" {
			arts[c.Game.Name] = c.Game.Art
		}
	}
	add := func(m map[string]tally, k, game string) {
		if k == "" || game == "" {
			return
		}
		if m[k] == nil {
			m[k] = tally{}
		}
		m[k][game]++
	}
	for _, r := range h.inv {
		var g GameRef
		if info, ok := h.rewards[r.ID]; ok {
			g = info.Game
		} else if c := byBenefit[r.ID]; c != nil {
			g = c.Game
		} else if m := reSlug.FindStringSubmatch(r.ID); m != nil && !reNotGame.MatchString(m[1]) {
			g = GameRef{Name: titleWords(m[1])}
		}
		if g.Art != "" {
			arts[g.Name] = g.Art
		}
		add(byPrefix, idPrefix(r.ID), g.Name)
		add(bySite, siteOf(r.Link), g.Name)
	}
	pick := func(t tally) string { // the game when (nearly) all of them are one
		best, n, all := "", 0, 0
		for g, c := range t {
			all += c
			if c > n {
				best, n = g, c
			}
		}
		if all > 0 && n*3 >= all*2 {
			return best
		}
		return ""
	}
	return func(r histReward) (GameRef, bool) {
		site := siteOf(r.Link)
		if site == "twitch.tv" || site == "amazon.com" || site == "audible.com" {
			return GameRef{}, true
		}
		name := ""
		if m := reSlug.FindStringSubmatch(r.ID); m != nil && !reNotGame.MatchString(m[1]) {
			name = titleWords(m[1])
		}
		if name == "" {
			name = pick(byPrefix[idPrefix(r.ID)])
		}
		if name == "" {
			name = pick(bySite[site])
		}
		if name == "" {
			name = siteGames[site]
		}
		if name == "" {
			return GameRef{}, false
		}
		art := arts[name]
		if art == "" {
			if a, ok := h.arts[name]; ok && a.Art != "" {
				art = a.Art
			} else if !ok {
				art = boxArtByName(name) // until the search answers (a name Twitch does not know gets its "no art" picture)
			}
		}
		return GameRef{Name: name, Art: art}, false
	}
}
