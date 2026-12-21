/* santa.js – Santa behind the pointer (shared by the Loorek and Orbek pages, drawn as in Loorek's panel):
   a sleigh pulled by three reindeer, golden stars behind it and sparks on a click.
   From 1 December to 6 January; the effects button in the corner (fx.js) and "reduce motion" switch it off.
   Preview at any time of the year: ?santa=1 */
(() => {
  'use strict';
  const el = (t) => document.createElement(t), rnd = (a, b) => a + Math.random() * (b - a);
  const ORBEK = /orbek/i.test(document.title), force = /[?&]santa=1/.test(location.search);
  const season = () => { const d = new Date(), m = d.getMonth(); return force || m === 11 || (m === 0 && d.getDate() <= 6); };
  const cv = el('canvas'); cv.style.cssText = 'position:fixed;inset:0;width:100%;height:100%;z-index:9000;pointer-events:none;display:none'; document.body.append(cv);
  let c = cv.getContext('2d'); const calm = matchMedia('(prefers-reduced-motion: reduce)');
  const GAP = [0, 31, 31, 39]; // how far each one runs behind the one in front of it; the last is the sleigh
  let team = null, dust = [], px = 0, py = 0, seen = false, hot = false, alpha = 0, last = 0, moved = 0, dpr = 0, dirty = null, raf = 0;
  const root = document.documentElement;
  // the page's effects button (fx.js) switches Santa off too, also inside the live preview (an iframe of the same site)
  const off = () => { if (root.classList.contains('fx-off')) return true; try { return parent !== window && parent.document.documentElement.classList.contains('fx-off'); } catch (e) { return false; } };
  const wanted = () => season() && !calm.matches && !off();
  const fit = () => { dpr = Math.min(2, devicePixelRatio || 1); cv.width = Math.round(innerWidth * dpr); cv.height = Math.round(innerHeight * dpr); dirty = null; };
  const line = (col, w, f) => { c.strokeStyle = col; c.lineWidth = w; c.beginPath(); f(); c.stroke(); };
  const fill = (col, f) => { c.fillStyle = col; c.beginPath(); f(); c.fill(); };
  const oval = (x, y, rx, ry, a = 0) => { c.moveTo(x + rx * Math.cos(a), y + rx * Math.sin(a)); c.ellipse(x, y, rx, ry, a, 0, 6.2832); };
  const poly = (...p) => { c.moveTo(p[0], p[1]); for (let i = 2; i < p.length; i += 2) c.lineTo(p[i], p[i + 1]); };

  // drawn facing right, the middle of the body at 0,0; step = where the legs are, stride = how far they swing
  function deer(step, stride, first) {
    const leg = (x, off, col) => { const a = Math.sin(step + off) * stride, k = x + Math.sin(a) * 5, bend = Math.max(0, Math.cos(step + off)) * stride * 3; line(col, 1.9, () => { c.moveTo(x, 2.5); c.lineTo(k, 7.2); c.lineTo(k - bend + Math.sin(a) * 2, 11.6 - bend * .5); }); };
    leg(-6, 1.2, '#5b3517'); leg(5, 4.2, '#5b3517');
    fill('#a5672f', () => { oval(0, 0, 9.6, 4.9, -.05); });
    fill('#c98f52', () => { oval(.5, 2.6, 6.6, 1.9); });
    fill('#a5672f', () => { poly(4, -1, 8.6, -9.6, 12.4, -8.4, 9.6, 1.6); }); // neck
    fill('#f5e6cf', () => { oval(-9.8, -2.4, 2.3, 1.7, -.7); }); // tail
    leg(-7.4, 0, '#83501f'); leg(6.6, 3, '#83501f');
    fill('#b57638', () => { oval(12.6, -10.4, 4.5, 2.9, .22); oval(8.4, -12.4, 2.3, 1.1, -.7); });
    line('#e2bd84', 1.25, () => { c.moveTo(10.4, -12.6); c.quadraticCurveTo(7.4, -17, 9.4, -21.4); c.moveTo(8.7, -16.4); c.lineTo(5.2, -18.6); c.moveTo(12, -12.9); c.quadraticCurveTo(12.6, -17.4, 15.6, -20.2); c.moveTo(12.9, -16.6); c.lineTo(16.8, -16.9); });
    line('#d92f3d', 1.7, () => { c.moveTo(6.4, -5.2); c.lineTo(10.8, -3.6); });
    line('#ffd45c', 1.1, () => { c.moveTo(-1.6, -4.8); c.quadraticCurveTo(.2, 0, -1.2, 4.7); });
    fill('#20130a', () => oval(12.9, -11.2, .75, .75));
    if (first) { const g = c.createRadialGradient(17, -9.4, 0, 17, -9.4, hot ? 9 : 6); g.addColorStop(0, 'rgba(255,70,70,.75)'); g.addColorStop(1, 'rgba(255,70,70,0)'); c.fillStyle = g; c.fillRect(7, -20, 20, 20); }
    fill(first ? '#ff3b46' : '#2b1a10', () => oval(17, -9.4, first ? 1.7 : 1.2, first ? 1.7 : 1.1));
  }
  function sleigh(t) {
    line('#ffd45c', 1.6, () => { c.moveTo(-17, 10.5); c.lineTo(12, 10.5); c.bezierCurveTo(18.5, 10.5, 20, 4.5, 15.6, 3.6); c.moveTo(-10, 5); c.lineTo(-11.4, 10.5); c.moveTo(6, 5); c.lineTo(7.4, 10.5); });
    // the sack, with presents and Loorek (on Orbek's page: Orbek) looking out
    fill('#3fae6b', () => c.rect(-17.5, -14.4, 6, 7)); line('#ffe9a8', 1.1, () => { c.moveTo(-14.5, -14.4); c.lineTo(-14.5, -8); c.moveTo(-17.5, -11.6); c.lineTo(-11.5, -11.6); });
    const by = -13.4 + Math.sin(t / 420) * .7;
    if (ORBEK) {
      const g = c.createRadialGradient(-9, by - 2, .5, -7.4, by, 5.2); g.addColorStop(0, '#e6d9ff'); g.addColorStop(.4, '#9a75ff'); g.addColorStop(1, '#4a26c4');
      fill(g, () => oval(-7.4, by, 4.8, 4.8)); line('#9beaff', 1.2, () => { c.ellipse(-7.4, by, 7.4, 2.1, -.3, 0, 6.2832); }); fill(g, () => { c.arc(-7.4, by, 4.8, Math.PI - .3, -.3); c.closePath(); });
    } else {
      fill('#59dccb', () => { c.arc(-7.4, by, 4.3, Math.PI, 0); c.lineTo(-3.1, by + 5); c.lineTo(-11.7, by + 5); c.closePath(); });
      fill('#fff', () => { oval(-9, by, 1.35, 1.6); oval(-5.7, by, 1.35, 1.6); }); fill('#0b1220', () => { oval(-8.6, by + .2, .75, .95); oval(-5.3, by + .2, .75, .95); });
    }
    fill('#8a5a33', () => { c.moveTo(-15.6, -4); c.quadraticCurveTo(-16.4, -11, -12, -10.4); c.lineTo(-3, -10.4); c.quadraticCurveTo(.4, -10, -.6, -3); c.closePath(); });
    line('#6d4425', 1, () => { c.moveTo(-12.6, -9); c.quadraticCurveTo(-7.4, -7.4, -2.4, -9); });
    // Santa
    fill('#d92f3d', () => { oval(4.6, -8.2, 5.4, 6.2); });
    fill('#fff', () => { oval(4.9, -3.6, 5.2, 1.3); });
    line('#d92f3d', 3, () => { c.moveTo(5.6, -9.4); c.lineTo(11.6, -7 + Math.sin(t / 160) * .8); });
    fill('#fff', () => oval(12.4, -6.8 + Math.sin(t / 160) * .8, 1.5, 1.5));
    fill('#f3bf95', () => oval(6.4, -16, 3.5, 3.4));
    fill('#fff', () => { c.moveTo(3.2, -16); c.quadraticCurveTo(2.6, -9, 7.6, -9.2); c.quadraticCurveTo(11.2, -10.4, 10, -14.8); c.quadraticCurveTo(7, -12.8, 3.2, -16); });
    fill('#ee8f7f', () => oval(9.7, -15.6, .95, .85)); fill('#20130a', () => oval(8, -16.7, .6, .7));
    fill('#d92f3d', () => { c.moveTo(2.6, -17.8); c.quadraticCurveTo(4, -23.6, -2.4, -23.2 + Math.sin(t / 240) * .8); c.quadraticCurveTo(7, -28, 9.8, -18.8); c.closePath(); });
    fill('#fff', () => { oval(6.2, -18.5, 4.3, 1.35, -.12); oval(-2.8, -22.4 + Math.sin(t / 240) * .8, 1.6, 1.6); });
    // the sleigh itself in front of them
    const g = c.createLinearGradient(0, -8, 0, 7); g.addColorStop(0, '#f0414e'); g.addColorStop(1, '#a3142b');
    fill(g, () => { c.moveTo(-19.6, -9.4); c.bezierCurveTo(-23, -10, -22.8, -14.4, -19.2, -13.8); c.bezierCurveTo(-15.6, -13, -17.6, -4.6, -11, -4.4); c.lineTo(5, -4.2); c.bezierCurveTo(10, -4, 11, -8.6, 15.4, -7.6); c.bezierCurveTo(17.4, 0, 14, 6, 7, 6); c.lineTo(-11, 6); c.bezierCurveTo(-18, 6, -20, -2, -19.6, -9.4); });
    line('#ffd45c', 1.1, () => { c.moveTo(-17.4, -3.4); c.bezierCurveTo(-15.6, .4, -13, -1.4, -10, -1.4); c.lineTo(6, -1.2); c.bezierCurveTo(10.6, -1.2, 12.4, -3, 14.2, -4.8); });
    fill('#ffd45c', () => { for (let i = 0; i < 4; i++) oval(-9 + i * 5, 2.5, .9, .9); });
  }
  const spark = (x, y, v, big) => { const a = rnd(0, 6.2832), s = rnd(.15, 1) * v; dust.push({ x, y, vx: Math.cos(a) * s, vy: Math.sin(a) * s, r: rnd(1.2, big ? 4 : 3), a, k: 1, d: rnd(.7, 1.5), h: rnd(38, 52) }); if (dust.length > 160) dust.shift(); };

  function move(dt, now) {
    const lead = team[0], ox = lead.x, k = 1 - Math.exp(-dt * 9);
    lead.x += (px - lead.dir * 16 - lead.x) * k; lead.y += (py + 13 - lead.y) * k; // the nose is at the pointer, a little under it so that it can be seen
    const vx = (lead.x - ox) / dt; lead.v += (vx - lead.v) * Math.min(1, dt * 7);
    if (Math.abs(lead.v) > 60) lead.want = Math.sign(lead.v);
    team.forEach((u, i) => {
      const bx = u.x, by = u.y;
      if (i) {
        const f = team[i - 1], rest = 1 - Math.min(1, Math.abs(lead.v) / 160); // standing still they line up behind one another
        u.x += (f.x - lead.want * GAP[i] - u.x) * Math.min(1, dt * 3.4 * rest); u.y += (f.y + 1.5 - u.y) * Math.min(1, dt * 3.4 * rest);
        let dx = u.x - f.x, dy = u.y - f.y, n = Math.hypot(dx, dy); if (n < .01) { dx = -lead.want; dy = 0; n = 1; }
        u.x = f.x + dx / n * GAP[i]; u.y = f.y + dy / n * GAP[i];
        if (Math.abs(f.x - u.x) > 5) u.want = Math.sign(f.x - u.x);
      }
      u.dir += (u.want - u.dir) * Math.min(1, dt * 11);
      const f = i ? team[i - 1] : u, slope = i ? Math.atan2(f.y - u.y, Math.abs(f.x - u.x) + 6) : Math.max(-.5, Math.min(.5, (u.y - by) / dt / 700));
      u.tilt += (Math.max(-.6, Math.min(.6, slope)) - u.tilt) * Math.min(1, dt * 9);
      u.speed = Math.hypot(u.x - bx, u.y - by) / dt; u.step += dt * (3 + Math.min(26, u.speed / 22));
    });
    const s = team[3]; s.run = (s.run || 0) + s.speed * dt;
    while (s.run > 11) { s.run -= 11; spark(s.x - s.want * 16 + rnd(-4, 4), s.y + 10 + rnd(-3, 3), 26, Math.random() < .3); }
  }
  function paint(now) {
    if (dirty) c.clearRect(dirty[0], dirty[1], dirty[2] - dirty[0], dirty[3] - dirty[1]);
    let x0 = 1e9, y0 = 1e9, x1 = -1e9, y1 = -1e9; const box = (x, y, r) => { x0 = Math.min(x0, x - r); y0 = Math.min(y0, y - r); x1 = Math.max(x1, x + r); y1 = Math.max(y1, y + r); };
    for (const p of dust) { // four-pointed golden stars that twinkle and sink
      const r = p.r * (.55 + .45 * Math.sin(p.a + p.k * 14)) * Math.min(1, p.k * 2); if (r < .2) continue; box(p.x, p.y, 7);
      c.globalAlpha = Math.min(1, p.k * 1.4); fill(`hsl(${p.h} 100% 68%)`, () => { for (let i = 0; i < 8; i++) { const a = i * .7854 + p.a * .1, q = i % 2 ? r * .34 : r * 1.5; c[i ? 'lineTo' : 'moveTo'](p.x + Math.cos(a) * q, p.y + Math.sin(a) * q); } });
    }
    if (alpha > .01) {
      const bob = (i) => Math.sin(now / 330 - i * .9) * 1.6; c.globalAlpha = alpha;
      const at = (i, x, y) => { const u = team[i], d = u.dir, s = Math.sin(u.tilt * Math.sign(d)), q = Math.cos(u.tilt); return [u.x + x * d * q - y * s, u.y + bob(i) + x * d * s + y * q]; };
      for (let i = 1; i < 4; i++) { const a = at(i, i === 3 ? 12 : 8, i === 3 ? -7 : -4), b = at(i - 1, -5, -1); line('#8a5a33', 1.1, () => { c.moveTo(...a); c.quadraticCurveTo((a[0] + b[0]) / 2, (a[1] + b[1]) / 2 + 4, ...b); }); }
      for (let i = 3; i >= 0; i--) {
        const u = team[i], d = Math.abs(u.dir) < .1 ? .1 * (u.want || 1) : u.dir; box(u.x, u.y, 34);
        c.save(); c.translate(u.x, u.y + bob(i)); c.rotate(u.tilt * Math.sign(d)); c.scale(d, 1);
        c.shadowColor = 'rgba(0,0,0,.45)'; c.shadowBlur = 2 * dpr; if (i === 3) sleigh(now); else deer(u.step, .25 + Math.min(.75, u.speed / 260), !i); c.restore();
      }
    }
    c.globalAlpha = 1; dirty = x1 > x0 ? [x0 - 2, y0 - 2, x1 + 2, y1 + 2] : null;
  }
  function frame(now) {
    raf = 0;
    const on = wanted() && seen && !document.hidden;
    if (now - moved > 2500 && !dust.length && now - last < 45 && on) { raf = requestAnimationFrame(frame); return; } // standing still: a third of the frames is enough
    const dt = Math.max(.001, Math.min(.05, (now - last) / 1000)); last = now;
    alpha += ((on ? 1 : 0) - alpha) * Math.min(1, dt * 9);
    if (team) move(dt, now);
    for (let i = dust.length - 1; i >= 0; i--) { const p = dust[i]; p.k -= dt * p.d; p.x += p.vx * dt; p.y += p.vy * dt; p.vx *= 1 - dt * 1.5; p.vy += 16 * dt; if (p.k <= 0) dust.splice(i, 1); }
    c.setTransform(dpr, 0, 0, dpr, 0, 0); paint(now);
    if (on || alpha > .01 || dust.length) raf = requestAnimationFrame(frame); else { cv.style.display = 'none'; team = null; }
  }
  const go = () => { if (!raf) { last = performance.now(); raf = requestAnimationFrame(frame); } };
  addEventListener('mousemove', (e) => {
    if (e.pointerType === 'touch' || !wanted()) { seen = false; return; }
    if (e.target && e.target.tagName === 'IFRAME') { seen = false; return; }
    px = e.clientX; py = e.clientY; moved = performance.now(); seen = true;
    if (!dpr) fit();
    if (!team) { const d = px > innerWidth / 2 ? 1 : -1; let x = px; team = GAP.map((g) => { x -= d * g; return { x, y: py + 13, dir: d, want: d, tilt: 0, step: rnd(0, 6), speed: 0, v: 0 }; }); alpha = 0; cv.style.display = ''; }
    const n = e.target; hot = !!(n && n.closest && n.closest('button, a, select, input, summary, [role=button], .card, label'));
    go();
  }, { passive: true });
  addEventListener('mousedown', () => { if (team && wanted()) { for (let i = 0; i < 20; i++) spark(px, py, 130, true); moved = performance.now(); go(); } }, { passive: true });
  // over the live preview the page no longer hears the pointer: Santa leaves instead of waiting at its edge
  addEventListener('mouseover', (e) => { if (e.target && e.target.tagName === 'IFRAME') seen = false; }, { passive: true });
  root.addEventListener('mouseleave', () => { seen = false; });
  addEventListener('resize', () => { if (dpr) fit(); });
})();
