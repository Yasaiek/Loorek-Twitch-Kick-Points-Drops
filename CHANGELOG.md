# Changelog

## 0.11.2
- ⚡ **No more Christmas decorations.** Santa behind the pointer and the fairy lights are gone, on the website too. On the progress bar Loorek rides his skateboard again. Snow stays only as weather you can turn on in Settings → Themes and atmosphere.

## 0.11.1
- 🔧 **The window keeps up after an update.** An open Loorek window could freeze after an update, although the new version was already running. Now it switches to the new version by itself.

## 0.11.0
- 🚀 **Rewritten in Rust.** Loorek looks and works the same, but the program file is several times smaller.
- ⚡ **Kick knows who is asking.** Loorek used to introduce itself to Kick as a browser; now it says plainly that it is Loorek.
- 🔧 **Sound off means silence.** With the notification sound switched off, Windows played its own instead. Now it stays quiet.

## 0.10.3
- ✨ **Sign out of Kick in Settings.** The Kick account has its own row right under the Twitch one: it shows who is signed in, and one click signs you out or in. The "Disconnect" button on the Kick page is now simply "Sign out".

## 0.10.2
- ✨ **Santa follows your pointer.** A sleigh with three reindeer (and Loorek in the sack) flies after the pointer in the panel and leaves golden stars; a click makes sparks. In December it is on by itself – Settings → Themes and atmosphere switches it off, or on at any time of the year.
- ✨ **Hide waiting drops.** The crossed-out eye puts a game (or the × a single drop) into "Hidden" at the bottom of the list: no "!" and no reminders. Bring it back any time.
- ✨ **A ride to the finish.** Santa – Loorek on a skateboard for the rest of the year – travels along the progress bar of the drop being earned, up to the present at its end.
- ⚡ **A readable "what's new".** Every change has an icon that says whether it is new, improved or fixed, a short title and the details under it. Open it any time from Settings → Updates.
- ⚡ **You see which games are waiting.** The "!" in the sidebar shows the games' pictures and the number of drops, with a new look in the list and on the Overview. The number at Points has an eye: it is how many channels are being watched now.
- 🔧 **"Check again" no longer flies around.** Only its icon turns while Twitch is asked.
- 🔧 **Hours in the history are right.** Rewards of one campaign count at the same time, so 2 h, 4 h and 6 h need 6 h, not 12.

## 0.10.1
- ✨ **Notifications wait while you play.** They are shown after you close the game; waiting drops are looked up again first. Settings → Notifications → "Wait while I play" switches this off. Loorek only asks Windows which window is in front and what the program is called – it never opens or touches the game.

## 0.10.0
- ✨ **Drops waiting for you are listed.** What Loorek cannot claim by itself (account not linked, automatic claiming off, Twitch refused) is on top of the Drops tab with what to do about it, and the sidebar shows a "!".
- ✨ **Reminders of waiting drops.** A Windows notification comes back every 30 minutes. Change the interval or switch it off next to the list; the bell silences a single game.
- ✨ **"Check again" at accounts that are not linked.** It asks Twitch once more and says what it answered. Once the account is linked, Loorek claims the waiting drops.
- ✨ **A new tray window.** The right button shows the drop being earned with its progress, what comes next, watched channels with points, switches and the usual actions.
- ⚡ **Tracked games join the queue.** As soon as they have drops to earn, after the games you picked. Drag one higher or press + to keep it there.
- ⚡ **A tidier Drops tab.** The drop being earned is one line at the top and finished campaigns fold away at the bottom.
- 🔧 **"Link account" opens the right page.** It no longer leads to Twitch's front page when the game has a page of its own.

## 0.9.36
- 🔧 **A calm rain puddle.** Raindrops make gentle swells instead of a jagged saw of spikes.

## 0.9.35
- ⚡ **A softer notification sound.** Two gentle rising notes, much quieter than before.

## 0.9.34
- 🔧 **Drops that run on any stream are earned again.** Like Rustmas 2026 in Rust: Loorek turned down every stream and kept saying there were none with drops.

## 0.9.33
- 🔧 **Windows notifications really appear.** Before, only the sound played.

## 0.9.32
- ✨ **Windows notifications.** A drop waiting for a linked account, new drops of a tracked game, and updates. Settings → Notifications switches each of them, and the sound.
- ⚡ **Drops are earned without a linked account too.** Twitch keeps the progress, and Loorek claims the reward once the account is linked.
- ⚡ **Campaigns in several parts are one.** Reward campaigns under one name (Pokémon Holiday Collection) are shown together with all their rewards.
- ⚡ **Smooth scrolling with the mouse wheel.** It goes off together with Animations in Performance.

## 0.9.31
- The coffee in the Support banner is animated: the saucer appears, the cup lands on it, coffee is poured in, the crema swirls and steam rises, with a few sparkles and a heart. It plays when the banner comes into view and again on hover; Settings → Performance → "Coffee animation" turns it off (the coffee then just stands there). The same coffee is on the website.

## 0.9.30
- Support the author: a ☕ Support button in the sidebar and a banner at the top of Settings with buycoffee.to, Ko-fi and Buy Me a Coffee – the link opens in your own browser. The same section is on the website and in the README, and GitHub shows a Sponsor button.

## 0.9.29
- The snow lying on a tile moves with the tile at once – opening and closing the settings sections no longer leaves it hanging in the air or jumping.

## 0.9.28
- Settings are sections that open and close – Account, General, Drops, Themes and atmosphere, Window look, Performance, Updates, Discord activity, Data and the program – each with its own icon and colour; the ones you open stay open.
- The Steam-card effect leans the whole drop tile (picture and name) instead of the picture alone – in History, the campaigns and the "farming now" tile.

## 0.9.27
- A drop waiting to be claimed is hard to miss: a glowing bar on the Overview with the games' pictures, "Claim on Twitch" and (when it is off) "Claim automatically"; a pulsing "!" on the Drops tab; the game's card glows amber with a "!" on its picture and a "To claim" label; the drop itself gets a "!" too.
- Settings has a Drops card again, with "Farm drops" and the automatic claiming (they are also next to the Queue).
- History by game: every drop is its picture with its name under it.
- Animations stop only while the window is minimised (or in the tray), not whenever another window is active.

## 0.9.26
- Drop pictures in the Drops tab (the campaigns, the game details and the "farming now" tile) tilt and shine under the pointer like Steam cards, as in History (Settings → Performance switches it off).

## 0.9.25
- History opens at once: it is fetched quietly soon after the panel opens, the loading animation shows straight away when it is not ready yet, and fetching it no longer waits for a full refresh of the panel.

## 0.9.24
- When the panel window is not in use (another window or a game is active, or it is minimised), every animation stops – the weather, the sky and all moving bits – and carries on when you come back. In the tray there is no window at all, so nothing is drawn.

## 0.9.23
- The title bar colour changes again: "Reopen the window" now closes the panel window whichever of Edge's processes owns it and waits until Edge has really let go of the panel's profile, and the theme the profile kept is forgotten before the panel starts, so the chosen colour is the one used.

## 0.9.22
- Window transparency is gone (both the whole-window and the background-only kind); a panel window left see-through by an earlier version becomes solid again by itself. The title bar colour stays.

## 0.9.21
- "Check now" sees a new version right after it is released: Loorek asks GitHub which release is the newest instead of relying on the "latest" link, which GitHub keeps pointing at the previous release for a few minutes.

## 0.9.20
- Settings → Window look → "What is see-through": the whole window (everything fades, text too) or only the background – the background disappears completely (you see the desktop or the game) while the tiles, the menu and the text stay solid; then the slider sets how solid the tiles are.

## 0.9.19
- Themes and atmosphere and the Performance switches are kept in Loorek's settings, so they survive a restart (they were lost before, because the panel's address changes with every start).
- Leaves lying at the bottom stay on the bottom when the window changes size (they could hang in the middle of the window).
- Window transparency works with Edge: Loorek now finds its panel window even when Edge hands it to another of its processes, and a see-through panel is opened in a mode Windows can fade. Changing the transparency shows "Reopen the window".

## 0.9.18
- History: games whose picture is known from any campaign seen before (e.g. Marvel Rivals) show it even when none of their rewards in the inventory came from such a campaign.

## 0.9.17
- Rain (and the sparks and confetti) move at the full frame rate of the screen, so the drops no longer stutter or seem to lag; the slow weather stays at an even 30 frames.

## 0.9.16
- Weather and themes are off on a fresh install (classic Loorek look); turn them on in Settings → Themes and atmosphere. The colour themes now keep night-blue surfaces instead of brown ones.
- Rain redone: it falls behind the tiles, in three depths that fade towards their tails, and leaves small rings where it lands.
- The side menu's glass highlight glides without bouncing.
- Editing the Overview no longer lags: a carried tile moves the others at most a few times a second (it used to re-lay the whole board on every mouse move and could flip between two places), and the tiles stop wiggling while one is carried.
- Overview: the streamers' avatars get a clean spinning ring and a small Twitch badge.
- History: Battlefield 6 (EA) and WARDOGS rewards are named after their games; box art for guessed games is looked up with Twitch's own category search (e.g. Rainbow Six Siege), and a game without a picture gets a neat placeholder.

## 0.9.15
- Settings → Themes and atmosphere: 11 colour themes for the whole panel (Aurora, Sunset, Sakura, Ocean, Forest, Twitch, Kick, Autumn, Winter, Graphite and the classic Loorek), or Auto, which changes with the season.
- Weather in the window: snow, rain, falling leaves, cherry petals or fireflies over the panel (Auto picks by the season and the day). Clicks go through it as usual; it can be switched off.
- It piles up: snow settles on top of the tiles and drifts at the bottom, leaves heap up, rain fills a puddle with waves. Sweep it with the mouse: snow is pushed aside and puffs up, leaves fly, the puddle ripples. The piles are kept for a few hours after closing the window.
- Day and night: the background follows the real sun and moon for your time zone – dawn, day, golden hour, dusk, and night with twinkling stars, shooting stars and the moon in its real phase. "Play a whole day" shows the full cycle in 24 seconds.
- Holiday decorations: fairy lights along the top in December (they light up under the pointer), fireworks on New Year's Eve.

## 0.9.14
- Settings → Window look: make the whole panel window see-through (40–100%), and pick the colour of its title bar (presets or your own colour; "Reopen the window" applies it).

## 0.9.13
- Overview is editable like a phone's home screen: "Edit" makes the tiles wiggle; drag them to a new place, change their width, remove them, and add them back with "Add a tile" (or restore the default layout). The layout is kept in the settings.
- Overview shows the streamers' avatars: on the channel tiles (with a live ring) and on the Kick tile.
- Tabs and the side menu: the chosen one sits under a sliding "liquid glass" drop instead of a plain highlight.
- Settings → Performance: switch off animations, the glass blur, background glows, smooth charts, the card effect on pictures, or the fast panel refresh, if the window is heavy for the PC (the program in the background works the same).
- History: drop pictures tilt and shine like Steam cards under the pointer; groups get game names instead of publishers where they can be worked out (from the reward ids, other rewards of the same publisher, or the account site), Twitch's own rewards are "Twitch drops".
- A cheerful loading animation in History, and a start-up splash in the panel.

## 0.9.12
- History: bigger drop pictures; click one to see it large, with its name, game, date and the watching it needed under it.
- Every drop shows how much watching it needed, and each day and each game shows the total needed (next to the time Loorek actually watched). Known for every reward Loorek has seen in an open campaign.

## 0.9.11
- Drops → History has a "By game" view: every game with its rewards, the days it was dropped on, the date range and how long Loorek watched for it. Open a game to see each day: what came (picture, name, time) and how long it was watched that day – days that were only watched count too.
- Loorek now records how long it watches for each game's drops, per day, and how many minutes each drop it claimed needed.

## 0.9.10
- Drops → History: everything your account got from drops, straight from Twitch's inventory (also what was claimed without Loorek) – picture, name, game, time, and whether Loorek claimed it. Grouped by day; a day folds open and shut with an animation, and there is a search.
- Loorek remembers which game and campaign each reward belongs to, so older rewards keep their game name; for rewards it never saw, the site of the account link is shown.
- Watching: one slow video chunk from Twitch's servers no longer counts as a failure if the others answered, and watch errors no longer carry the whole long address ("no answer in time").

## 0.9.9
- The Discord status test button is gone again (the status works); the status line still says what went wrong, if anything.

## 0.9.8
- Settings: a "Test" button for the Discord status shows a test status in Discord for 30 seconds, whatever Loorek is doing, and says what came out (works / Discord not running / Discord refused it, with Discord's reason).
- The status line also tells what went wrong last time.

## 0.9.7
- The "Now dropping" card (overview and Drops) shows the reward being earned right now with its picture, and under it the whole campaign: every drop with its picture, progress and state (claimed, being earned, waiting, to claim), and how many are claimed.
- Works the same whether the game came from the queue or from the tracked games.

## 0.9.6
- New look in the family of Orbek: navy glass background, gradient accents, larger rounded cards, tinted tiles with icons and labels on top, Orbek-style buttons, tabs and switches.
- Smoother CPU and RAM charts: values are averaged and softened, drawn as a rounded curve, and the curve glides to each new shape instead of jumping.
- "Check now" for updates shows that it is checking and what came out ("✓ Up to date"), and the update line says when it last checked.

## 0.9.5
- Update screen like Orbek's: while Loorek downloads a new version the panel shows the versions, a progress bar with megabytes, and "installing and restarting".
- After an update a "What's new" window lists the changes since the version you had.
- During the restart the panel no longer shows the "no connection" hint.

## 0.9.4
- Data now lives in `%LOCALAPPDATA%\Yasaiek\Loorek` (shared Yasaiek folder, each program in its own subfolder). The old `data` folder next to Loorek.exe is moved over on the first start.
- Settings → Data folder: open it, or pick another place; the data is moved and Loorek restarts.
- Quitting from the tray (or the panel) now closes Loorek's windows too, the login window included.
- Loorek only ever looks at its own processes (checked by program name): no other program, game included, is touched.

## 0.9.3
- Settings are now kept in `data\loorek-settings.json`. With Orbek in the same folder both programs used `data\settings.json`, and Orbek's saves wiped Loorek's channels and queue.

## 0.9.2
- Smoother CPU and RAM charts: averaged values drawn as a soft curve with a round marker, never cut off at the edges.

## 0.9.1
- Home page tiles in two even rows in a narrow window; fresh screenshots in the README.

## 0.9.0
- CPU and RAM tiles show a small chart of the last minutes, with min and max chips under it.
- The home page tiles wrap onto the next row in a narrow window instead of being cut off.

## 0.8.9
- Anonymous statistics for the website (on by default, Settings → "Send anonymous statistics"): every 15 minutes a random installation number, the version and the average CPU and RAM use. The site shows how many copies run now and their average use.

## 0.8.8
- CPU and RAM have their own tiles on the home page: now, lowest and highest since start, with a range bar.

## 0.8.7
- The tray menu is dark (with the colourful icons), also when Windows uses the light theme.

## 0.8.6
- The Discord activity shows only while Loorek is doing something (a drop or channel points) – not while it waits.
- Colourful tray menu icons; the state and usage lines are no longer greyed out.
- PC usage shows the lowest and highest since start too.

## 0.8.5
- Right-click menu in the tray: what Loorek is watching, PC usage, open the panel, switches for channel points, Twitch Drops and Kick, updates, website, folder, quit – with icons.
- PC usage (CPU and RAM of Loorek with its window) on the home page and in the tray.

## 0.8.4
- Loorek reads from Twitch what its own inventory page shows about reward campaigns (the badges of daily rewards) and keeps it in data/inventory-debug.json, so the real badge pictures can replace the generic reward icon.

## 0.8.3
- Daily rewards of Twitch's campaigns (the GTA VI badges: an hour a day on six days) show which day is next, how many days are collected (a dot per day), today's minutes with the time the day closes, or "done today" with the time the next day opens.
- A game whose daily reward is done for today is shown as "Done today" with the next round's time in the queue, not as finished.
- The journal says when a day is collected and when the next round opens.
- Fixed: for these rewards Twitch's watching session adds up the minutes of all days (e.g. 1454/60); Loorek took that as finished and kept stopping and restarting the stream every 40 seconds.

## 0.8.2
- Fixed: a daily reward of a Twitch campaign that Twitch grants by itself (GTA DVD Chest) was "claimed" again every ten seconds. Such a reward is now shown as done until its next day opens, and nothing is claimed unless Twitch says there is something to claim.
- Fixed: "drop finished" was written to the journal every minute, and the whole account was re-read every ten seconds, when Twitch counted the minutes on a reward that cannot be earned.
- A Twitch campaign that watching does not move at all is put aside for six hours instead of being watched for nothing.

## 0.8.1
- Discord status: a second button, "GitHub", next to "Get Loorek".

## 0.8.0
- Discord status (Rich Presence): Loorek can show on your Discord profile what it is doing – the drop being farmed with its progress, the queue, the tracked games and the channels points are collected on. It follows the language of the app.
- Settings > Discord status: switch it on or off as a whole, and choose which of those parts are shown. It is off until you switch it on.

## 0.7.2
- Twitch's own reward campaigns have a place of their own at the top of the campaign list: one wide bar per campaign with all its rewards and their progress. Game drops follow below as before.
- While such a campaign is being farmed its progress is re-read every two minutes (it used to move only every ten).

## 0.7.1
- The campaign search also matches campaign names, not only game names: "GTAVI Launch Celebration" sits under the game "Grand Theft Auto VI", so typing "gta" found nothing.
- Reward campaigns that count in many categories (the Pokémon ones count in 21 games) are listed under their own name instead of being hidden under the first game, and are farmed on whichever of those categories has a drops-enabled stream.
- In staged campaigns (evolutions) only the stages Twitch has opened are counted; the later ones are shown as locked.
- If Twitch times out on the very first campaign load, Loorek retries after 20 seconds instead of 2 minutes.

## 0.7.0
- Twitch's own reward campaigns are in the campaign list now: daily chests and badge collections such as "GTAVI Launch Celebration". They can be queued and tracked like any other campaign; a daily one is farmed again by itself when the next day opens.
- For these campaigns Loorek keeps Twitch's last answer in `data/quests-debug.json` (names and progress only), to make problems with this new kind of campaign easy to find.

## 0.6.4
- Fixed Twitch channel points not being earned: the "minute watched" report lacked two fields Twitch's web player sends, so Twitch accepted it but credited nothing.
- The journal now warns when a channel is watched for 25 minutes without a single point.

## 0.6.3
- Updates download their own copy of the program file, so the download count on the site shows real downloads, not every automatic update.

## 0.6.2
- The panel window asks the browser for a dark title bar in the app's own colour (0.6.1 tried the page's theme colour, which browsers ignore for this kind of window).

## 0.6.1
- Fixed Kick not working at all (search stuck on "Searching…", no channel data) when Loorek was started by a program that passes on the SSLKEYLOGFILE setting. Loorek now ignores that setting.
- The window's title bar takes the colour of the panel instead of the browser's grey.
- The status label in queue and tracked rows is centred; a search that gets no answer says so instead of waiting for ever.

## 0.6.0
- Simpler navigation: two sections, **Drops** (Drop campaigns, Queue, Tracked games) and **Points** (Twitch, Kick).
- Tracked games: search for any game and track it, also one that has no campaign right now.
- Channel avatars on the Twitch and Kick lists.
- Suggestions while typing a channel name (Twitch and Kick), so you pick the right one.
- Games in the queue and on the tracked list start folded; click a row to see its campaigns and rewards.

## 0.5.2
- Fixed: after an update the open panel could stay on "Downloading…" with "No connection" although the app had already updated and restarted. The new version now takes over the address of the old one, so the panel reloads by itself.
- The panel says clearly that the update is done ("Updated to version X") and, while downloading, that the app will restart by itself.
- When the panel loses the app for longer, it tells you to reopen it from the tray icon.
- Starting a newer Loorek.exe by hand while an older one runs keeps the open panel working too.
- Small fixes: a timing race between the panel and the watcher, the panel page is served to local addresses only.

## 0.5.1
- In-app language switch with flags; change language any time, including on the sign-in screen.
- Track a drop game with a visible star button on each campaign card; clearer campaign icons.
- Kick sign-in window opens the login form itself (Kick has no direct login URL).
- Real game covers and the overview now show Kick channels and the drop being farmed.

## 0.5.0
- New name and icon: **Loorek**.
- Sign-in window for Twitch and Kick: sign in like on any website, the app picks up the session and closes the window.
- Automatic updates from GitHub releases (download, SHA-256 check, swap, restart in the tray).
- Interface, journal and tray in 12 languages; follows the system language by default.
- Real game covers in the campaign list.

## 0.3.0
- Kick channel points.

## 0.2.0
- Bigger panel, full campaign and reward details.

## 0.1.0
- First version: Twitch channel points, bonus claiming, chat presence, Twitch Drops queue.
