/* Fundo "Koi" da página inicial: carpas só com texto monoespaçado (ASCII), no estilo do koi-ascii.
   Cada carpa é uma corrente de círculos desenhada num canvas do tamanho da grade de caracteres; cada célula vira um
   caractere pela cobertura (densidade) e ganha a cor do corpo ou da mancha. Sem imagem e sem rede. Pausa com a aba
   oculta ou desmontada e roda a ~30 quadros por segundo. */
(function (T) {
  "use strict";
  const SEG = 18, FONT = 14, FRAME_MS = 1000 / 30, STEP = 1.7;
  const RAMP = " .:-=+*#%@";
  const RADII = [1.6, 2.4, 2.9, 3.0, 2.8, 2.5, 2.1, 1.7, 1.4, 1.15, .95, .8, .65, .55, .45, .4, .3, .25];
  let canvas = null, ctx = null, mask = null, mctx = null, fish = [], raf = 0, last = 0, cw = 8, ch = FONT, cols = 0, rows = 0, host = null, ro = null, colors = ["#e8e4dc", "#e8412c"];

  const rnd = (a, b) => a + Math.random() * (b - a);
  const css = (n, d) => getComputedStyle(document.documentElement).getPropertyValue(n).trim() || d;

  function makeFish() {
    const x = rnd(0, cols), y = rnd(0, rows), a = rnd(0, Math.PI * 2), s = rnd(.75, 1.15);
    return { s, a, turn: rnd(0, 6.28), rate: rnd(.25, .55), v: rnd(3, 5.5), spots: rnd(0, 6.28),
      pts: Array.from({ length: SEG }, (_, i) => ({ x: x - Math.cos(a) * i * STEP * s, y: y - Math.sin(a) * i * STEP * s / (ch / cw) })) };
  }

  function resize() {
    if (!canvas || !host) return;
    const r = host.getBoundingClientRect(), dpr = devicePixelRatio || 1;
    canvas.width = Math.max(1, r.width * dpr); canvas.height = Math.max(1, r.height * dpr);
    canvas.style.width = r.width + "px"; canvas.style.height = r.height + "px";
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.font = FONT + 'px Consolas,"DejaVu Sans Mono",monospace'; ctx.textBaseline = "top";
    cw = ctx.measureText("M").width;
    cols = Math.max(8, Math.floor(r.width / cw)); rows = Math.max(8, Math.floor(r.height / ch));
    mask.width = cols; mask.height = rows;
    const n = Math.max(4, Math.min(11, Math.round(cols * rows / 2400)));
    fish = Array.from({ length: n }, makeFish);
  }

  /* Posições em "células de largura" nos dois eixos: y é medido em linhas e escalado por ch/cw ao desenhar. */
  function step(dt) {
    const k = ch / cw, H = rows * k;
    for (const f of fish) {
      const p = f.pts, h = p[0];
      f.turn += dt * f.rate;
      f.a += Math.sin(f.turn) * dt * .9;
      h.x += Math.cos(f.a) * f.v * dt; h.y += Math.sin(f.a) * f.v * dt;
      if (h.x < -6 || h.x > cols + 6 || h.y < -6 || h.y > H + 6) f.a = Math.atan2(H / 2 - h.y, cols / 2 - h.x) + rnd(-.4, .4);
      for (let i = 1; i < SEG; i++) {
        const dx = p[i - 1].x - p[i].x, dy = p[i - 1].y - p[i].y, d = Math.hypot(dx, dy) || 1, e = (d - STEP * f.s) / d;
        p[i].x += dx * e; p[i].y += dy * e;
      }
    }
  }

  function draw() {
    const k = ch / cw;
    ctx.clearRect(0, 0, canvas.clientWidth, canvas.clientHeight);
    for (let pass = 0; pass < 2; pass++) {              // 0 = corpo, 1 = manchas
      mctx.clearRect(0, 0, cols, rows);
      mctx.fillStyle = "#fff";
      for (const f of fish) for (let i = SEG - 1; i >= 0; i--) {
        const spotted = i > 1 && i < 14 && Math.sin(i * .8 + f.spots) > .15;
        if ((pass === 1) !== spotted) continue;
        const p = f.pts[i], r = RADII[i] * f.s;
        mctx.beginPath(); mctx.ellipse(p.x, p.y / k, r, r / k, 0, 0, 6.2832); mctx.fill();
      }
      const data = mctx.getImageData(0, 0, cols, rows).data;
      ctx.fillStyle = colors[pass];
      for (let y = 0; y < rows; y++) for (let x = 0; x < cols; x++) {
        const a = data[(y * cols + x) * 4 + 3];
        if (a < 40) continue;
        ctx.fillText(RAMP[Math.min(9, 3 + ((a / 255) * 6.99 | 0))], x * cw, y * ch);
      }
    }
  }

  function loop(now) {
    raf = requestAnimationFrame(loop);
    if (document.hidden || !host || !host.isConnected || now - last < FRAME_MS) return;
    const dt = Math.min(.1, (now - last) / 1000); last = now;
    step(dt); draw();
  }

  function mount(el) {
    if (canvas && host === el) return;
    unmount();
    host = el;
    colors = [css("--text", "#e8e4dc"), css("--servo", "#e8412c")];
    canvas = document.createElement("canvas"); canvas.className = "koi-bg"; canvas.setAttribute("aria-hidden", "true");
    ctx = canvas.getContext("2d");
    mask = document.createElement("canvas"); mctx = mask.getContext("2d", { willReadFrequently: true });
    el.insertBefore(canvas, el.firstChild);
    resize();
    if (typeof ResizeObserver === "function") { ro = new ResizeObserver(resize); ro.observe(el); }
    last = performance.now(); raf = requestAnimationFrame(loop);
  }

  function unmount() {
    cancelAnimationFrame(raf); raf = 0;
    if (ro) ro.disconnect(); ro = null;
    if (canvas) canvas.remove();
    canvas = ctx = mask = mctx = host = null; fish = [];
  }

  T.koi = { mount, unmount };
})((window.T = window.T || {}));
