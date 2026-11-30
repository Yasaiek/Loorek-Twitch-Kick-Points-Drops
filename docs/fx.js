/* fx.js – the page's atmosphere (shared by the Loorek and Orbek pages)
   • weather by the season (snow in winter, petals in spring, fireflies in summer, leaves and rain in autumn);
     it settles on the tiles and at the bottom – sweep it away with the mouse
   • the sky follows the real sun and moon for the visitor's time zone (stars and the moon at night)
   • fairy lights in December, fireworks on New Year's Eve
   • small joys: confetti from the download button, sparkles after the pointer, a light that follows it over the tiles
   A button in the corner switches it all off (remembered). Off by default for "reduce motion". */
(function () {
  'use strict';
  var KEY = 'fxOff', SEL = window.FX_SEL || '.card, .step, .shot, .feat, .tile';
  var reduce = window.matchMedia && matchMedia('(prefers-reduced-motion: reduce)').matches;
  var off = localStorage.getItem(KEY) != null ? localStorage.getItem(KEY) === '1' : reduce;
  var T = { en: ['Effects on', 'Effects off'], pl: ['Efekty włączone', 'Efekty wyłączone'], de: ['Effekte an', 'Effekte aus'], fr: ['Effets activés', 'Effets désactivés'], es: ['Efectos activados', 'Efectos desactivados'], it: ['Effetti attivi', 'Effetti spenti'], pt: ['Efeitos ligados', 'Efeitos desligados'], ru: ['Эффекты вкл.', 'Эффекты выкл.'], uk: ['Ефекти увімк.', 'Ефекти вимк.'], tr: ['Efektler açık', 'Efektler kapalı'], ja: ['エフェクト オン', 'エフェクト オフ'], zh: ['特效开', '特效关'] };
  var lang = function () { var l = (document.documentElement.lang || 'en').slice(0, 2); return T[l] || T.en; };

  // ---------- styles ----------
  var css = document.createElement('style');
  css.textContent = [
    '#fxsky,#fxrain,#fxwx{position:fixed;inset:0;width:100vw;height:100vh;pointer-events:none}',
    '#fxsky{z-index:-1}#fxrain{z-index:0}#fxwx{z-index:60}',
    '#fxbtn{position:fixed;right:16px;bottom:16px;z-index:61;width:42px;height:42px;border-radius:50%;border:1px solid rgba(255,255,255,.16);background:rgba(20,22,32,.72);backdrop-filter:blur(10px);color:#e8f1ff;cursor:pointer;display:grid;place-items:center;transition:transform .2s,background .2s;box-shadow:0 8px 24px -10px rgba(0,0,0,.6)}',
    '#fxbtn:hover{transform:scale(1.08) rotate(20deg);background:rgba(36,40,58,.85)}#fxbtn svg{width:20px;height:20px}#fxbtn.off{opacity:.55}',
    '.fx-spot{position:relative;isolation:isolate}',
    '.fx-spot::after{content:"";position:absolute;inset:0;border-radius:inherit;pointer-events:none;opacity:0;transition:opacity .3s;background:radial-gradient(260px circle at var(--mx,50%) var(--my,50%),rgba(255,255,255,.09),transparent 60%);z-index:1}',
    '.fx-spot:hover::after{opacity:1}html.fx-off .fx-spot::after{display:none}',
    '.fx-pop{animation:fxpop .5s cubic-bezier(.3,1.7,.5,1)}@keyframes fxpop{0%{transform:scale(1)}40%{transform:scale(.93)}100%{transform:scale(1)}}'
  ].join('');
  document.head.appendChild(css);

  // the sky and the rain go behind the page's content; snow, leaves and the rest over it
  var sky = document.createElement('canvas'), rainc = document.createElement('canvas'), wx = document.createElement('canvas');
  sky.id = 'fxsky'; rainc.id = 'fxrain'; wx.id = 'fxwx';
  var btn = document.createElement('button'); btn.id = 'fxbtn'; btn.type = 'button';
  btn.innerHTML = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="M12 2v20M4.2 6.5l15.6 11M4.2 17.5l15.6-11M9 3.5l3 2.5 3-2.5M9 20.5l3-2.5 3 2.5M3 9.6l3.7.9-1.2 3.5M21 14.4l-3.7-.9 1.2-3.5M3 14.4l3.7-.9-1.2-3.5M21 9.6l-3.7.9 1.2 3.5"/></svg>';
  function ready(f) { if (document.body) f(); else document.addEventListener('DOMContentLoaded', f); }
  function setOff(v) {
    off = v; localStorage.setItem(KEY, v ? '1' : '0'); document.documentElement.classList.toggle('fx-off', v);
    btn.classList.toggle('off', v); btn.title = lang()[v ? 1 : 0]; btn.setAttribute('aria-label', btn.title);
    sky.style.display = rainc.style.display = wx.style.display = v ? 'none' : '';
  }
  btn.addEventListener('click', function () { setOff(!off); if (!off) burst(innerWidth - 37, innerHeight - 37, 40, -1); });

  var sctx = sky.getContext('2d'), rctx = rainc.getContext('2d'), ctx = wx.getContext('2d'), W = 0, H = 0, DPR = 1, RAD = Math.PI / 180;
  var rnd = function (a, b) { return a + Math.random() * (b - a); };

  // ---------- where and when: the visitor's time zone gives the place ----------
  var PLACE = (function () {
    var P = { 'Europe/Warsaw': [52.2, 21], 'Europe/Berlin': [52.5, 13.4], 'Europe/London': [51.5, 0], 'Europe/Paris': [48.9, 2.35], 'Europe/Madrid': [40.4, -3.7], 'Europe/Rome': [41.9, 12.5], 'Europe/Kyiv': [50.45, 30.5], 'Europe/Kiev': [50.45, 30.5], 'Europe/Moscow': [55.75, 37.6], 'Europe/Istanbul': [41, 29], 'America/New_York': [40.7, -74], 'America/Chicago': [41.9, -87.6], 'America/Los_Angeles': [34, -118.2], 'America/Sao_Paulo': [-23.5, -46.6], 'Asia/Tokyo': [35.7, 139.7], 'Asia/Shanghai': [31.2, 121.5], 'Australia/Sydney': [-33.9, 151.2] };
    var tz = ''; try { tz = Intl.DateTimeFormat().resolvedOptions().timeZone || ''; } catch (e) {}
    if (P[tz]) return { lat: P[tz][0], lon: P[tz][1], south: P[tz][0] < 0 };
    var y = new Date().getFullYear(), std = Math.max(new Date(y, 0, 1).getTimezoneOffset(), new Date(y, 6, 1).getTimezoneOffset());
    var south = /^(Australia|Pacific\/Auckland|America\/(Argentina|Santiago|Sao_Paulo|Montevideo)|Africa\/Johannesburg)/.test(tz);
    return { lat: south ? -33 : 48, lon: -std / 4, south: south };
  })();
  function sunAt(t) {
    var d = t / 864e5 - 10957.5, g = (357.529 + .98560028 * d) * RAD, q = 280.459 + .98564736 * d;
    var L = (q + 1.915 * Math.sin(g) + .02 * Math.sin(2 * g)) * RAD, e = (23.439 - .00000036 * d) * RAD;
    var ra = Math.atan2(Math.cos(e) * Math.sin(L), Math.cos(L)), dec = Math.asin(Math.sin(e) * Math.sin(L));
    var gm = ((18.697374558 + 24.06570982441908 * d) % 24 + 24) % 24, h = (gm * 15 + PLACE.lon) * RAD - ra, la = PLACE.lat * RAD;
    return { alt: Math.asin(Math.sin(la) * Math.sin(dec) + Math.cos(la) * Math.cos(dec) * Math.cos(h)) / RAD, ha: Math.atan2(Math.sin(h), Math.cos(h)) / RAD };
  }
  var moonAge = function (t) { return (((t / 864e5 + 2440587.5 - 2451550.1) / 29.530588853) % 1 + 1) % 1; };
  function want() {
    var d = new Date(), m = d.getMonth(); if (PLACE.south) m = (m + 6) % 12;
    var seed = d.getFullYear() * 400 + m * 32 + d.getDate(), r = (((Math.sin(seed * 12.9898) * 43758.5453) % 1) + 1) % 1;
    return m === 11 || m <= 1 ? { snow: 1 } : m <= 4 ? { petals: 1 } : m <= 7 ? (r < .25 ? { rain: .8 } : { summer: 1 }) : m <= 9 ? { leaves: 1 } : { leaves: .6, rain: .6 };
  }
  var force = (location.search.match(/[?&]fx=(snow|rain|leaves|petals|summer)/) || [])[1]; // preview: ?fx=snow
  if (force) { var w0 = want; want = function () { var o = {}; o[force] = 1; return o; }; }
  var WANT = want();

  // ---------- the sky ----------
  var SKY = [[-18, [5, 8, 26], [12, 18, 48], .5], [-10, [12, 16, 50], [46, 34, 88], .45], [-4, [30, 36, 92], [190, 96, 96], .4], [1, [52, 80, 150], [255, 150, 92], .36], [8, [60, 116, 190], [150, 186, 226], .22], [30, [56, 124, 206], [116, 176, 232], .16]];
  var mix = function (a, b, k) { return a.map(function (x, i) { return Math.round(x + (b[i] - x) * k); }); };
  var stars = [], skyAt = 0, shoot = null;
  function drawSky(now) {
    var t = Date.now(), s = sunAt(t), i = 0; while (i < SKY.length - 1 && s.alt > SKY[i + 1][0]) i++;
    var A = SKY[i], B = SKY[Math.min(i + 1, SKY.length - 1)], k = B === A ? 0 : Math.max(0, Math.min(1, (s.alt - A[0]) / (B[0] - A[0])));
    var top = mix(A[1], B[1], k), bot = mix(A[2], B[2], k), a = A[3] + (B[3] - A[3]) * k;
    sctx.clearRect(0, 0, W, H); var g = sctx.createLinearGradient(0, 0, 0, H); g.addColorStop(0, 'rgba(' + top + ',' + a + ')'); g.addColorStop(1, 'rgba(' + bot + ',' + a * .8 + ')'); sctx.fillStyle = g; sctx.fillRect(0, 0, W, H);
    var night = Math.max(0, Math.min(1, (-s.alt - 3) / 8));
    if (night > 0) {
      for (var j = 0; j < stars.length; j++) { var st = stars[j]; sctx.fillStyle = 'rgba(230,236,255,' + night * (.3 + .6 * (.5 + .5 * Math.sin(now / 1000 * st.s + st.p))) + ')'; sctx.fillRect(st.x, st.y, st.r, st.r); }
      if (!shoot && Math.random() < .004) shoot = { x: rnd(W * .1, W * .8), y: rnd(0, H * .3), t: now };
      if (shoot) { var q = (now - shoot.t) / 900; if (q > 1) shoot = null; else { var x = shoot.x + q * 260, y = shoot.y + q * 110, gr = sctx.createLinearGradient(x - 90, y - 38, x, y); gr.addColorStop(0, 'rgba(255,255,255,0)'); gr.addColorStop(1, 'rgba(255,255,255,' + .8 * night * (1 - q) + ')'); sctx.strokeStyle = gr; sctx.lineWidth = 1.4; sctx.beginPath(); sctx.moveTo(x - 90, y - 38); sctx.lineTo(x, y); sctx.stroke(); } }
      var age = moonAge(t), mx = W * .88, my = H * .14, R = 16, wax = age < .5, ph = Math.cos(age * 2 * Math.PI);
      sctx.save(); sctx.globalAlpha = night; sctx.fillStyle = 'rgba(160,170,200,.12)'; sctx.beginPath(); sctx.arc(mx, my, R, 0, 7); sctx.fill();
      sctx.fillStyle = '#f1f3ff'; sctx.shadowColor = 'rgba(220,230,255,.6)'; sctx.shadowBlur = 24; sctx.beginPath(); sctx.arc(mx, my, R, -Math.PI / 2, Math.PI / 2, !wax); sctx.ellipse(mx, my, Math.abs(ph) * R, R, 0, Math.PI / 2, -Math.PI / 2, ph > 0 ? wax : !wax); sctx.fill(); sctx.restore();
    } else if (s.alt > -6) {
      var sx = W * (.5 + Math.max(-1, Math.min(1, s.ha / 110)) * .46), sy = H * (.6 - Math.max(-.1, Math.sin(s.alt * RAD)) * 1.1), kk = Math.min(1, (s.alt + 6) / 8), warm = s.alt < 6;
      var sg = sctx.createRadialGradient(sx, sy, 0, sx, sy, W * (warm ? .5 : .3)); sg.addColorStop(0, warm ? 'rgba(255,170,90,' + .26 * kk + ')' : 'rgba(255,236,190,' + .16 * kk + ')'); sg.addColorStop(1, 'rgba(0,0,0,0)'); sctx.fillStyle = sg; sctx.fillRect(0, 0, W, H);
    }
    skyAt = now;
  }

  // ---------- the weather, the piles and the rake ----------
  var COL = 3, ground = new Float32Array(2), leafH = new Float32Array(2), water = 0, wave = new Float32Array(2), wvel = new Float32Array(2);
  var flakes = [], drops = [], leaves = [], settled = [], bits = [], bugs = [], rockets = [], ripples = [], ledges = new Map();
  var mouse = { x: -999, y: -999, vx: 0, vy: 0, t: 0 };
  var gi = function (x) { return Math.max(0, Math.min(ground.length - 1, Math.round(x / COL))); };
  function size() {
    DPR = Math.min(window.devicePixelRatio || 1, 1.5); var w = innerWidth, h = innerHeight;
    [sky, rainc, wx].forEach(function (c) { c.width = Math.round(w * DPR); c.height = Math.round(h * DPR); });
    sctx.setTransform(DPR, 0, 0, DPR, 0, 0); rctx.setTransform(DPR, 0, 0, DPR, 0, 0); ctx.setTransform(DPR, 0, 0, DPR, 0, 0);
    var n = Math.ceil(w / COL) + 2;
    if (n !== ground.length) { var re = function (a) { var b = new Float32Array(n); for (var i = 0; i < n; i++) b[i] = a[Math.min(a.length - 1, Math.floor(i * a.length / n))] || 0; return b; }; ground = re(ground); leafH = re(leafH); wave = new Float32Array(n); wvel = new Float32Array(n); }
    if (H && h !== H) settled.forEach(function (l) { l.y += h - H; }); // lying leaves stay on the bottom
    W = w; H = h; stars = []; for (var i = 0; i < 120; i++) stars.push({ x: Math.random() * w, y: Math.random() * h * .7, r: Math.random() < .12 ? 1.4 : rnd(.35, 1.1), p: rnd(0, 6.3), s: rnd(.6, 2.2) });
    skyAt = 0;
  }
  addEventListener('resize', function () { size(); scan(); });
  // the tiles the snow settles on, keyed by their place on the page (scrolling moves them with it)
  function scan() {
    var seen = {}, list = document.querySelectorAll(SEL);
    for (var i = 0; i < list.length; i++) {
      var n = list[i]; if (n.parentElement && n.parentElement.closest(SEL)) continue;
      var r = n.getBoundingClientRect(); if (r.width < 70 || r.height < 24) continue;
      var key = Math.round(r.left / 4) + ':' + Math.round(r.width / 4) + ':' + Math.round((r.top + scrollY) / 6); seen[key] = 1;
      var L = ledges.get(key), cols = Math.max(2, Math.floor((r.width - 16) / COL));
      if (!L) { L = { h: new Float32Array(cols) }; ledges.set(key, L); }
      if (L.h.length !== cols) L.h = new Float32Array(cols);
      L.x = r.left + 8; L.y = r.top; L.w = r.width - 16; L.vis = r.bottom > 0 && r.top < H;
    }
    ledges.forEach(function (L, k) { if (!seen[k]) ledges.delete(k); });
  }
  setInterval(scan, 400); addEventListener('scroll', scan, { passive: true });
  addEventListener('pointermove', function (e) {
    var now = performance.now(), dt = Math.max(8, now - mouse.t);
    if (now - mouse.t < 120) { mouse.vx = mouse.vx * .4 + (e.clientX - mouse.x) / dt * 600; mouse.vy = mouse.vy * .4 + (e.clientY - mouse.y) / dt * 600; } else mouse.vx = mouse.vy = 0;
    mouse.x = e.clientX; mouse.y = e.clientY; mouse.t = now;
    // sparkles after a quick pointer
    if (!off && Math.hypot(mouse.vx, mouse.vy) > 700 && bits.length < 300 && Math.random() < .55) bits.push({ x: e.clientX, y: e.clientY, vx: rnd(-30, 30), vy: rnd(-40, 10), r: rnd(1.4, 2.6), c: SPARK[Math.floor(Math.random() * SPARK.length)], life: 1, star: 1, g: 60 });
    // the light that follows the pointer over a tile
    var sp = e.target.closest && e.target.closest('.fx-spot'); if (sp) { var r = sp.getBoundingClientRect(); sp.style.setProperty('--mx', (e.clientX - r.left) + 'px'); sp.style.setProperty('--my', (e.clientY - r.top) + 'px'); }
  }, { passive: true });
  document.documentElement.addEventListener('mouseleave', function () { mouse.x = mouse.y = -999; });
  var SPARK = ['255,214,102', '138,245,214', '143,123,255', '54,180,242', '255,120,200'];
  var CONF = ['#ffd166', '#8af5d6', '#8f7bff', '#36b4f2', '#ff78c8', '#ff8a5c', '#ffffff'];
  function burst(x, y, n, up) {
    for (var i = 0; i < n && bits.length < 420; i++) { var a = (up ? -Math.PI / 2 : 0) + rnd(-1.3, 1.3) + (up ? 0 : rnd(0, 6.3)), v = rnd(220, 560); bits.push({ x: x, y: y, vx: Math.cos(a) * v, vy: Math.sin(a) * v - (up ? 80 : 0), r: rnd(3, 6), c: CONF[Math.floor(Math.random() * CONF.length)], life: 1.6, conf: 1, rot: rnd(0, 6.3), vr: rnd(-12, 12), g: 520 }); }
  }
  // confetti from the download buttons (and every link to a release)
  document.addEventListener('click', function (e) {
    if (off) return; var a = e.target.closest && e.target.closest('a.btn, .btn.primary, a[href*="releases"]');
    if (a) { var r = a.getBoundingClientRect(); burst(r.left + r.width / 2, r.top + r.height / 2, 90, 1); a.classList.remove('fx-pop'); void a.offsetWidth; a.classList.add('fx-pop'); }
    else if (!e.target.closest('a,button,input,select,textarea,summary,label')) burst(e.clientX, e.clientY, 14, 0);
  });
  var LEAF = ['#e8833a', '#d9542b', '#f2b33d', '#b5452a', '#c9772f', '#e0a03a'], PETAL = ['#ffc1dc', '#ffd6e8', '#ffb0cf', '#ffe3ef'];
  var wind = function (t) { return Math.sin(t / 9000) * 18 + Math.sin(t / 3100) * 7; };
  var KER = [.08, .17, .5, .17, .08];
  function deposit(h, c, area, cap) { for (var k = -2; k <= 2; k++) { var i = c + k; if (i < 0 || i >= h.length) continue; var m = cap(i); if (h[i] < m) h[i] = Math.min(m, h[i] + area * KER[k + 2]); } }
  var capG = function () { return 22; }, ledgeMax = function (L, i) { return 6.5 * Math.min(1, (i + 1) / 4, (L.h.length - i) / 4); };
  function newFlake(fill) { return { x: rnd(-20, W + 20), y: fill ? rnd(-20, H) : -8, r: Math.random() < .2 ? rnd(2.2, 3.4) : rnd(.9, 2.1), p: rnd(0, 6.3), s: rnd(.6, 1.6) }; }
  function newDrop(fill) { var z = Math.random(); return { x: rnd(-40, W + 40), y: fill ? rnd(-H, H) : rnd(-60, -10), z: z, l: 7 + z * 15, v: 420 + z * 520 }; }
  function newLeaf(petal) { return { x: rnd(-30, W + 30), y: -16, vx: rnd(-20, 20), vy: rnd(28, 55), a: rnd(0, 6.3), va: rnd(-2.4, 2.4), p: rnd(0, 6.3), s: petal ? rnd(3.2, 4.8) : rnd(5, 8), c: (petal ? PETAL : LEAF)[Math.floor(Math.random() * (petal ? 4 : 6))], petal: petal, air: true }; }
  function powder(x, y, vx, vy, n, col) { for (var i = 0; i < n && bits.length < 420; i++) bits.push({ x: x, y: y, vx: vx + rnd(-40, 40), vy: vy + rnd(-80, 10), r: rnd(.8, 1.8), c: col, life: 1, snow: col === '235,242,255', g: 600 }); }
  function rake(dt) {
    if (performance.now() - mouse.t > 140) return; var sp = Math.hypot(mouse.vx, mouse.vy); if (sp < 30) return;
    var i0 = gi(mouse.x), dir = Math.sign(mouse.vx) || 1, f = Math.min(1.5, sp / 380), i, k;
    if (mouse.y > H - ground[i0] - 14) for (i = Math.max(0, i0 - 6); i <= Math.min(ground.length - 1, i0 + 6); i++) {
      k = 1 - Math.abs(i - i0) / 7; var take = Math.min(ground[i], k * f * 96 * dt); if (take <= 0) continue;
      ground[i] -= take; var to = Math.max(0, Math.min(ground.length - 1, i + dir * (6 + Math.round(Math.abs(mouse.vx) / 160)))); ground[to] = Math.min(26, ground[to] + take * .9);
      if (Math.random() < .35) powder(i * COL, H - ground[i], mouse.vx * .25, -rnd(60, 180) * f, 1, '235,242,255');
    }
    for (i = 0; i < settled.length; i++) { var l = settled[i]; if (Math.abs(l.x - mouse.x) < 22 && mouse.y > l.y - 16) { l.air = true; l.vx = mouse.vx * rnd(.25, .5) + rnd(-30, 30); l.vy = -rnd(90, 240) * Math.min(1.3, f + .3); l.va = rnd(-6, 6); leafH[gi(l.x)] = Math.max(0, leafH[gi(l.x)] - .9); } }
    ledges.forEach(function (L) {
      if (!L.vis || mouse.x < L.x - 6 || mouse.x > L.x + L.w + 6) return; var c = Math.round((mouse.x - L.x) / COL); if (c < 0 || c >= L.h.length || Math.abs(mouse.y - (L.y - L.h[c] / 2)) > 9) return;
      for (var j = Math.max(0, c - 5); j <= Math.min(L.h.length - 1, c + 5); j++) { var tk = L.h[j] * Math.min(1, f * .8); if (tk > .05) { L.h[j] -= tk; powder(L.x + j * COL, L.y - 2, mouse.vx * .2, -rnd(20, 90), tk > 1.5 ? 2 : 1, '235,242,255'); } }
    });
    if (water > .5 && mouse.y > H - water - 16) for (i = Math.max(1, i0 - 3); i <= Math.min(wave.length - 2, i0 + 3); i++) wvel[i] += dir * f * (i === i0 ? 1.2 : .6);
  }
  var last = 0;
  function step(now) {
    var dt = Math.min(.05, (now - last) / 1000 || .016), wd = wind(now), i, l, b; last = now;
    var sc = Math.min(1.3, Math.max(.5, W / 1200)), nf = Math.round((WANT.snow || 0) * 80 * sc), nd = Math.round((WANT.rain || 0) * 90 * sc), nl = Math.round((WANT.leaves || 0) * 22 * sc), np = Math.round((WANT.petals || 0) * 26 * sc), nb = WANT.summer ? 16 : 0;
    var fill = !flakes.length; while (flakes.length < nf) flakes.push(newFlake(fill));
    fill = !drops.length; while (drops.length < nd) drops.push(newDrop(fill));
    var air = leaves.length; if (air < nl + np && Math.random() < .35) leaves.push(newLeaf(np > 0 && (nl === 0 || Math.random() < .5)));
    while (bugs.length < nb) bugs.push({ x: rnd(0, W), y: rnd(H * .35, H), vx: rnd(-20, 20), vy: rnd(-12, 12), p: rnd(0, 6.3) });
    for (i = 0; i < flakes.length; i++) {
      var f = flakes[i]; f.p += dt * f.s; var vy = 22 + f.r * 13, py = f.y; f.y += vy * dt; f.x += (wd * .6 + Math.sin(f.p) * 14) * dt; var landed = false;
      ledges.forEach(function (L) {
        if (landed || !L.vis || f.x < L.x || f.x > L.x + L.w) return; var c = Math.floor((f.x - L.x) / COL), top = L.y - L.h[c];
        if (f.y >= top && py < top + 3 && L.h[c] < ledgeMax(L, c) - .05) { deposit(L.h, c, f.r * 2.2, function (j) { return ledgeMax(L, j); }); landed = true; }
      });
      if (!landed && f.y >= H - ground[gi(f.x)]) { deposit(ground, gi(f.x), f.r * 2.4, capG); landed = true; }
      if (landed || f.x < -40 || f.x > W + 40) flakes[i] = newFlake(false);
    }
    if (flakes.length > nf) flakes.length = nf;
    for (i = 0; i < drops.length; i++) {
      var d = drops[i], pdy = d.y, hit = false; d.y += d.v * dt; d.x += wd * 2.2 * dt;
      if (d.z > .45) ledges.forEach(function (L) { if (!hit && L.vis && d.x > L.x && d.x < L.x + L.w && d.y >= L.y && pdy < L.y) { if (Math.random() < .3) powder(d.x, L.y - 1, rnd(-25, 25), -rnd(30, 80), 1, '190,215,255'); hit = true; } });
      var sy = H - water - (1 - d.z) * 26;
      if (!hit && d.y >= sy) { hit = true; if (d.z > .55) { water = Math.min(12, water + .0013); if (water > .5) wvel[gi(d.x)] -= .7; if (ripples.length < 60) ripples.push({ x: d.x, y: sy, r: 1, m: 6 + d.z * 8, life: 1 }); if (Math.random() < .25) powder(d.x, sy - 1, rnd(-25, 25), -rnd(40, 90), 1, '190,215,255'); } }
      if (hit) drops[i] = newDrop(false);
    }
    if (drops.length > nd) drops.length = nd;
    for (i = ripples.length - 1; i >= 0; i--) { var rp = ripples[i]; rp.r += (rp.m - rp.r) * dt * 6; rp.life -= dt * 2.2; if (rp.life <= 0) ripples.splice(i, 1); }
    if (water > .3) { for (i = 1; i < wave.length - 1; i++) wvel[i] += (wave[i - 1] + wave[i + 1] - 2 * wave[i]) * .45 - wave[i] * .03; for (i = 0; i < wave.length; i++) { wvel[i] *= .975; wave[i] = Math.max(-water, Math.min(6, wave[i] + wvel[i] * dt * 30)); } }
    if (!WANT.rain && water > 0) water = Math.max(0, water - dt * .02);
    for (i = leaves.length - 1; i >= 0; i--) {
      l = leaves[i]; l.p += dt * 2; l.a += l.va * dt;
      if (l.vy < 0 || Math.abs(l.vx) > 60) { l.vy += 520 * dt; l.vx *= Math.pow(.6, dt); } else { l.vy += (40 - l.vy) * dt * 1.5; l.vx += ((wd * .9 + Math.sin(l.p) * 34) - l.vx) * dt * 1.2; }
      l.x += l.vx * dt; l.y += l.vy * dt; var gy = H - Math.max(ground[gi(l.x)], water) - leafH[gi(l.x)];
      if (l.y >= gy && l.vy > 0 && l.x > 0 && l.x < W) { l.air = false; l.y = gy - rnd(0, 1.5); l.va = 0; leafH[gi(l.x)] = Math.min(18, leafH[gi(l.x)] + (l.petal ? .35 : .8)); settled.push(l); leaves.splice(i, 1); }
      else if (l.x < -60 || l.x > W + 60 || l.y > H + 30) leaves.splice(i, 1);
    }
    for (i = settled.length - 1; i >= 0; i--) if (settled[i].air) leaves.push(settled.splice(i, 1)[0]);
    if (settled.length > 240) { var o = settled.splice(0, settled.length - 240); o.forEach(function (x) { leafH[gi(x.x)] = Math.max(0, leafH[gi(x.x)] - .8); }); }
    for (i = 0; i < ground.length - 1; i++) { var dd = ground[i] - ground[i + 1]; if (Math.abs(dd) > 1.4) { var m = (Math.abs(dd) - 1.4) * .22 * Math.sign(dd); ground[i] -= m; ground[i + 1] += m; } }
    ledges.forEach(function (L) { var h = L.h; for (var j = 0; j < h.length - 1; j++) { var q = h[j] - h[j + 1]; if (Math.abs(q) > .9) { var mm = (Math.abs(q) - .9) * .3 * Math.sign(q); h[j] -= mm; h[j + 1] += mm; } } });
    for (i = bits.length - 1; i >= 0; i--) {
      b = bits[i]; b.vy += b.g * dt; if (b.conf) { b.vx *= Math.pow(.25, dt); b.vy = Math.min(b.vy, 160); b.rot += b.vr * dt; } b.x += b.vx * dt; b.y += b.vy * dt; b.life -= dt * (b.conf ? .55 : b.star ? 1.6 : .9);
      if (b.snow && b.vy > 0 && b.y >= H - ground[gi(b.x)]) { deposit(ground, gi(b.x), b.r * 1.2, capG); bits.splice(i, 1); } else if (b.life <= 0 || b.y > H + 20) bits.splice(i, 1);
    }
    for (i = 0; i < bugs.length; i++) { b = bugs[i]; b.p += dt; b.vx += rnd(-40, 40) * dt; b.vy += rnd(-40, 40) * dt; var dx = b.x - mouse.x, dy = b.y - mouse.y, d2 = dx * dx + dy * dy; if (d2 < 9000) { b.vx += dx / Math.sqrt(d2 + 1) * 300 * dt; b.vy += dy / Math.sqrt(d2 + 1) * 300 * dt; } b.vx *= .98; b.vy *= .98; b.x += b.vx * dt; b.y += b.vy * dt; if (b.x < 0 || b.x > W) b.vx *= -1; if (b.y < H * .25 || b.y > H - 4) b.vy *= -1; }
    rake(dt);
  }
  var BULBS = ['255,70,80', '90,230,120', '255,200,70', '90,170,255', '255,120,220'];
  function lights(now) {
    var span = 160, sag = 14, sw = Math.sin(now / 1400) * 2, yAt = function (x) { var k = (x % span) / span; return 3 + sag * 4 * k * (1 - k) + sw * Math.sin(k * Math.PI); };
    ctx.strokeStyle = 'rgba(30,40,30,.9)'; ctx.lineWidth = 1.4; ctx.beginPath(); for (var x = 0; x <= W; x += 4) x ? ctx.lineTo(x, yAt(x)) : ctx.moveTo(0, yAt(0)); ctx.stroke();
    for (var n = 0, bx = 16; bx < W; bx += 32, n++) {
      var by = yAt(bx) + 5, c = BULBS[n % 5], near = Math.hypot(mouse.x - bx, mouse.y - by) < 44, on = near || Math.sin(now / 700 + n * 1.7) > -.55;
      if (on) { var g = ctx.createRadialGradient(bx, by, 0, bx, by, near ? 22 : 14); g.addColorStop(0, 'rgba(' + c + ',' + (near ? .6 : .35) + ')'); g.addColorStop(1, 'rgba(' + c + ',0)'); ctx.fillStyle = g; ctx.fillRect(bx - 22, by - 22, 44, 44); }
      ctx.fillStyle = 'rgba(' + c + ',' + (on ? 1 : .25) + ')'; ctx.beginPath(); ctx.ellipse(bx, by, 2.8, 4.2, 0, 0, 6.29); ctx.fill(); ctx.fillStyle = 'rgba(60,70,60,.95)'; ctx.fillRect(bx - 1.6, by - 6.5, 3.2, 2.6);
    }
  }
  function fireworks(now) {
    if (rockets.length < 3 && Math.random() < .012) rockets.push({ x: rnd(W * .1, W * .9), y: H, top: rnd(H * .1, H * .4), c: BULBS[Math.floor(Math.random() * 5)], sp: null, t: now });
    for (var i = rockets.length - 1; i >= 0; i--) {
      var r = rockets[i]; if (!r.sp) { r.y -= 12; ctx.fillStyle = 'rgba(255,230,180,.9)'; ctx.fillRect(r.x, r.y, 2, 5); if (r.y <= r.top) { r.sp = []; for (var k = 0; k < 48; k++) { var a = k / 48 * 6.29, v = rnd(2, 5); r.sp.push({ x: r.x, y: r.y, vx: Math.cos(a) * v, vy: Math.sin(a) * v }); } r.t = now; } continue; }
      var q = (now - r.t) / 1600; if (q > 1) { rockets.splice(i, 1); continue; }
      ctx.fillStyle = 'rgba(' + r.c + ',' + (1 - q) * .85 + ')'; r.sp.forEach(function (p) { p.x += p.vx; p.y += p.vy; p.vy += .1; p.vx *= .985; ctx.fillRect(p.x, p.y, 2, 2); });
    }
  }
  function draw(now) {
    ctx.clearRect(0, 0, W, H); var i, d = new Date(), m = d.getMonth(), dd = d.getDate(), s = sunAt(Date.now()), night = Math.max(0, Math.min(1, (-s.alt - 2) / 8));
    if (m === 11 || (m === 0 && dd <= 6)) lights(now);
    if ((m === 11 && dd === 31 && d.getHours() >= 20) || (m === 0 && dd === 1 && d.getHours() < 2)) fireworks(now);
    bugs.forEach(function (b) { if (night > .2) { var a = (.45 + .55 * Math.sin(b.p * 3)) * night, g = ctx.createRadialGradient(b.x, b.y, 0, b.x, b.y, 9); g.addColorStop(0, 'rgba(220,255,120,' + a + ')'); g.addColorStop(1, 'rgba(220,255,120,0)'); ctx.fillStyle = g; ctx.fillRect(b.x - 9, b.y - 9, 18, 18); } else { ctx.fillStyle = 'rgba(255,236,170,.45)'; ctx.fillRect(b.x, b.y, 1.6, 1.6); } });
    rctx.clearRect(0, 0, W, H);
    if (drops.length) {
      var sl = wind(now) * 2.2 / 700;
      [[0, .35, .16, .7], [.35, .7, .26, .9], [.7, 1.01, .38, 1.2]].forEach(function (b) {
        rctx.lineWidth = b[3]; rctx.lineCap = 'round';
        rctx.strokeStyle = 'rgba(185,212,255,' + b[2] * .45 + ')'; rctx.beginPath(); drops.forEach(function (r) { if (r.z >= b[0] && r.z < b[1]) { rctx.moveTo(r.x - sl * r.l, r.y - r.l); rctx.lineTo(r.x - sl * r.l * .45, r.y - r.l * .45); } }); rctx.stroke();
        rctx.strokeStyle = 'rgba(205,226,255,' + b[2] + ')'; rctx.beginPath(); drops.forEach(function (r) { if (r.z >= b[0] && r.z < b[1]) { rctx.moveTo(r.x - sl * r.l * .45, r.y - r.l * .45); rctx.lineTo(r.x, r.y); } }); rctx.stroke();
      });
    }
    if (ripples.length) { ctx.lineWidth = 1; ripples.forEach(function (r) { ctx.strokeStyle = 'rgba(200,225,255,' + r.life * .45 + ')'; ctx.beginPath(); ctx.ellipse(r.x, r.y, r.r, r.r * .28, 0, 0, 6.29); ctx.stroke(); }); }
    if (flakes.length) { ctx.fillStyle = 'rgba(240,246,255,.9)'; ctx.beginPath(); flakes.forEach(function (f) { ctx.moveTo(f.x + f.r, f.y); ctx.arc(f.x, f.y, f.r, 0, 6.29); }); ctx.fill(); }
    ledges.forEach(function (L) {
      if (!L.vis) return; var any = false; for (var j = 0; j < L.h.length; j++) if (L.h[j] > .2) { any = true; break; } if (!any) return;
      ctx.beginPath(); ctx.moveTo(L.x, L.y + 1); for (j = 0; j < L.h.length; j++) ctx.lineTo(L.x + j * COL, L.y + 1 - L.h[j]); ctx.lineTo(L.x + (L.h.length - 1) * COL, L.y + 1); ctx.closePath();
      ctx.fillStyle = 'rgba(244,248,255,.95)'; ctx.fill(); ctx.strokeStyle = 'rgba(170,200,240,.35)'; ctx.lineWidth = 1; ctx.stroke();
    });
    var anyG = false; for (i = 0; i < ground.length; i++) if (ground[i] > .3) { anyG = true; break; }
    if (anyG) { var g = ctx.createLinearGradient(0, H - 22, 0, H); g.addColorStop(0, 'rgba(248,251,255,.96)'); g.addColorStop(1, 'rgba(196,214,240,.95)'); ctx.fillStyle = g; ctx.beginPath(); ctx.moveTo(0, H); for (i = 0; i < ground.length; i++) ctx.lineTo(i * COL, H - ground[i]); ctx.lineTo(W, H); ctx.closePath(); ctx.fill(); }
    if (water > .3) { var wg = ctx.createLinearGradient(0, H - water - 4, 0, H); wg.addColorStop(0, 'rgba(120,175,255,.34)'); wg.addColorStop(1, 'rgba(40,90,190,.5)'); ctx.fillStyle = wg; ctx.beginPath(); ctx.moveTo(0, H); for (i = 0; i < wave.length; i++) ctx.lineTo(i * COL, H - water - wave[i]); ctx.lineTo(W, H); ctx.closePath(); ctx.fill(); }
    [settled, leaves].forEach(function (arr) { arr.forEach(function (l) { ctx.save(); ctx.translate(l.x, l.y); ctx.rotate(l.a); if (l.air) ctx.scale(1, .55 + .45 * Math.abs(Math.sin(l.p))); ctx.fillStyle = l.c; ctx.beginPath(); if (l.petal) ctx.ellipse(0, 0, l.s, l.s * .62, 0, 0, 6.29); else { ctx.moveTo(-l.s, 0); ctx.quadraticCurveTo(0, -l.s * .8, l.s, 0); ctx.quadraticCurveTo(0, l.s * .8, -l.s, 0); } ctx.fill(); ctx.restore(); }); });
    bits.forEach(function (b) {
      var a = Math.max(0, Math.min(1, b.life));
      if (b.conf) { ctx.save(); ctx.translate(b.x, b.y); ctx.rotate(b.rot); ctx.globalAlpha = a; ctx.fillStyle = b.c; ctx.fillRect(-b.r / 2, -b.r / 4, b.r, b.r / 2 * (.4 + .6 * Math.abs(Math.sin(b.rot * 2)))); ctx.restore(); }
      else if (b.star) { ctx.fillStyle = 'rgba(' + b.c + ',' + a + ')'; ctx.beginPath(); var r = b.r * (.6 + a * .6); ctx.moveTo(b.x, b.y - r * 2); ctx.lineTo(b.x + r * .5, b.y - r * .5); ctx.lineTo(b.x + r * 2, b.y); ctx.lineTo(b.x + r * .5, b.y + r * .5); ctx.lineTo(b.x, b.y + r * 2); ctx.lineTo(b.x - r * .5, b.y + r * .5); ctx.lineTo(b.x - r * 2, b.y); ctx.lineTo(b.x - r * .5, b.y - r * .5); ctx.fill(); }
      else { ctx.fillStyle = 'rgba(' + b.c + ',' + a * .9 + ')'; ctx.fillRect(b.x, b.y, b.r, b.r); }
    });
  }
  var wxAt = 0;
  function loop(now) {
    requestAnimationFrame(loop);
    if (off || document.hidden) return;
    if (now - skyAt > 125) drawSky(now);
    var gap = drops.length || bits.length || rockets.length ? 1000 / 70 : 1000 / 34; // rain: every frame, or it stutters
    if (now - wxAt >= gap - 2) { wxAt = now; step(now); draw(now); }
  }
  setInterval(function () { WANT = want(); }, 600000);
  ready(function () {
    document.body.appendChild(sky); document.body.appendChild(rainc); document.body.appendChild(wx); document.body.appendChild(btn);
    document.querySelectorAll(SEL).forEach(function (n) { n.classList.add('fx-spot'); });
    setOff(off); size(); scan(); requestAnimationFrame(loop);
  });
})();
