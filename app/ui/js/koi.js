/* Fundo "Koi" da página inicial: carpas desenhadas só com texto monoespaçado (ASCII), no estilo do koi-ascii.
   Canvas 2D atrás do conteúdo, sem imagem e sem rede. Pausa quando a página está oculta ou desmontada. */
(function (T) {
  "use strict";
  const SEG = 16, FONT = 14, FRAME_MS = 1000 / 30;
  const RAMP = "@#%*+=:-.";            // do núcleo para a borda do corpo
  const RADII = [1.5, 2.2, 2.6, 2.7, 2.5, 2.2, 1.8, 1.4, 1.1, .9, .7, .55, .45, .35, .3, .25];
  let canvas = null, ctx = null, fish = [], raf = 0, last = 0, cw = 8, ch = FONT, host = null, ro = null;

  const rnd = (a, b) => a + Math.random() * (b - a);
  const cssVar = (n, d) => getComputedStyle(document.documentElement).getPropertyValue(n).trim() || d;

  function makeFish(w, h) {
    const x = rnd(0, w), y = rnd(0, h), a = rnd(0, Math.PI * 2);
    return { x, y, a, v: rnd(30, 55), turn: rnd(0, 6.28), rate: rnd(.3, .7), spots: rnd(0, 6.28),
      pts: Array.from({ length: SEG }, (_, i) => ({ x: x - Math.cos(a) * i * cw * 4.2, y: y - Math.sin(a) * i * cw * 4.2 })) };
  }

  function resize() {
    if (!canvas || !host) return;
    const r = host.getBoundingClientRect(), dpr = devicePixelRatio || 1;
    canvas.width = Math.max(1, r.width * dpr); canvas.height = Math.max(1, r.height * dpr);
    canvas.style.width = r.width + "px"; canvas.style.height = r.height + "px";
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.font = FONT + 'px Consolas,"DejaVu Sans Mono",monospace'; ctx.textBaseline = "top";
    cw = ctx.measureText("M").width;
    const n = Math.max(4, Math.min(12, Math.round(r.width * r.height / 90000)));
    fish = Array.from({ length: n }, () => makeFish(r.width, r.height));
  }

  function step(dt, w, h) {
    for (const f of fish) {
      f.turn += dt * f.rate;
      f.a += Math.sin(f.turn) * dt * 1.1;
      f.x += Math.cos(f.a) * f.v * dt; f.y += Math.sin(f.a) * f.v * dt;
      const m = 40;                                   // volta suave ao lago nas bordas
      if (f.x < -m || f.x > w + m || f.y < -m || f.y > h + m) f.a = Math.atan2(h / 2 - f.y, w / 2 - f.x) + rnd(-.4, .4);
      const p = f.pts; p[0].x = f.x; p[0].y = f.y;
      for (let i = 1; i < SEG; i++) {                 // cada segmento persegue o anterior a distância fixa
        const dx = p[i - 1].x - p[i].x, dy = p[i - 1].y - p[i].y, d = Math.hypot(dx, dy) || 1, k = (d - cw * 4.2) / d;
        p[i].x += dx * k; p[i].y += dy * k;
      }
    }
  }

  function draw(w, h) {
    ctx.clearRect(0, 0, w, h);
    const body = cssVar("--fg1", "#e8e4dc"), spot = cssVar("--servo", "#e8412c");
    for (const f of fish) {
      for (let i = SEG - 1; i >= 0; i--) {
        const p = f.pts[i], R = RADII[i] * cw * 1.3;
        ctx.fillStyle = Math.sin(i * .9 + f.spots) > .25 && i > 1 && i < 12 ? spot : body;
        ctx.globalAlpha = .7 - i * .02;
        for (let dy = -R; dy <= R; dy += ch * .8) for (let dx = -R; dx <= R; dx += cw) {
          const d = Math.hypot(dx, dy) / R; if (d > 1) continue;
          ctx.fillText(RAMP[Math.min(RAMP.length - 1, (d * RAMP.length) | 0)], Math.round((p.x + dx) / cw) * cw, p.y + dy);
        }
      }
    }
    ctx.globalAlpha = 1;
  }

  function loop(now) {
    raf = requestAnimationFrame(loop);
    if (document.hidden || !host || !host.isConnected) return;
    if (now - last < FRAME_MS) return;
    const dt = Math.min(.1, (now - last) / 1000); last = now;
    const w = canvas.clientWidth, h = canvas.clientHeight;
    step(dt, w, h); draw(w, h);
  }

  function mount(el) {
    if (canvas && host === el) return;
    unmount();
    host = el;
    canvas = document.createElement("canvas"); canvas.className = "koi-bg"; canvas.setAttribute("aria-hidden", "true");
    ctx = canvas.getContext("2d");
    el.insertBefore(canvas, el.firstChild);
    resize();
    if (typeof ResizeObserver === "function") { ro = new ResizeObserver(resize); ro.observe(el); }
    last = performance.now(); raf = requestAnimationFrame(loop);
  }

  function unmount() {
    cancelAnimationFrame(raf); raf = 0;
    if (ro) ro.disconnect(); ro = null;
    if (canvas) canvas.remove();
    canvas = ctx = host = null; fish = [];
  }

  T.koi = { mount, unmount };
})((window.T = window.T || {}));
