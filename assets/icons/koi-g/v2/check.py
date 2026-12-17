# -*- coding: utf-8 -*-
"""Verifica os icones v2 (direcao A): quadrado arredondado, alpha 0/255, paleta, G em mascara plana, anatomia."""
import json, math, os, sys
from PIL import Image
HERE = os.path.dirname(os.path.abspath(__file__))
RADIUS = 0.22


def inside_rr(S, x, y):
    r = RADIUS * S
    px, py = x + .5, y + .5
    dx = max(r - px, px - (S - r), 0)
    dy = max(r - py, py - (S - r), 0)
    return dx * dx + dy * dy <= r * r


def comps(cells, conn8=True):
    cells = set(cells)
    n = 0
    seen = set()
    nb = [(1, 0), (-1, 0), (0, 1), (0, -1)] + ([(1, 1), (1, -1), (-1, 1), (-1, -1)] if conn8 else [])
    sizes = []
    for c in cells:
        if c in seen:
            continue
        n += 1
        st = [c]
        seen.add(c)
        k = 0
        while st:
            x, y = st.pop()
            k += 1
            for dx, dy in nb:
                q = (x + dx, y + dy)
                if q in cells and q not in seen:
                    seen.add(q)
                    st.append(q)
        sizes.append(k)
    return sizes


def g_skeleton(S):
    pts = []
    for i in range(0, 241):  # arco de 62 a -178+... (do topo ao lado direito)
        a = math.radians(62 + i)
        pts.append((.5 + .30 * math.cos(a), .5 - .30 * math.sin(a)))
    for i in range(0, 9):  # lado direito subindo ate o centro-direita
        a = math.radians(-14 + 14 * i / 8)
        pts.append((.5 + .30 * math.cos(a), .5 - .30 * math.sin(a)))
    for i in range(0, 21):  # barra
        pts.append((.5 + .30 * i / 20 * .85, .5))
    return [(x * S, y * S) for x, y in pts]


def check(S):
    name = 'icon_A_%d.png' % S
    im = Image.open(os.path.join(HERE, name))
    px = im.load()
    res = []
    res.append(('%dx%d RGBA' % (S, S), im.size == (S, S) and im.mode == 'RGBA'))
    bad = sum(1 for y in range(S) for x in range(S) if (px[x, y][3] == 255) != inside_rr(S, x, y) or px[x, y][3] not in (0, 255))
    res.append(('quadrado arredondado r=22%% (%d px errados)' % bad, bad == 0))
    cols = {px[x, y][:3] for x in range(S) for y in range(S) if px[x, y][3]}
    res.append(('paleta %d<=28' % len(cols), len(cols) <= 28))
    parts = Image.open(os.path.join(HERE, 'masks', 'A_%d.png' % S)).load()
    meta = json.load(open(os.path.join(HERE, 'masks', 'A_%d.json' % S), encoding='utf-8'))
    fish = {(x, y) for x in range(S) for y in range(S) if parts[x, y]}
    # G em mascara plana: so os peixes grandes
    gfish = {(x, y) for (x, y) in fish if any(m['id'] == parts[x, y] // 16 and m['big'] for m in meta)}
    sk = g_skeleton(S)
    thick = .10 * S
    def near(p, pts, r):
        return any((p[0] + .5 - q[0]) ** 2 + (p[1] + .5 - q[1]) ** 2 <= r * r for q in pts)
    rec = sum(1 for q in sk if any((x + .5 - q[0]) ** 2 + (y + .5 - q[1]) ** 2 <= (2.2 + .02 * S) ** 2 for (x, y) in gfish)) / len(sk)
    res.append(('esqueleto do G coberto %.0f%%' % (rec * 100), rec >= .90))
    prec = sum(1 for p in gfish if near(p, sk, thick + 2.5)) / max(1, len(gfish))
    res.append(('precisao do G %.0f%%' % (prec * 100), prec >= .85))
    # abertura superior direita vazia
    gap = sum(1 for (x, y) in gfish if .66 * S <= x + .5 <= .86 * S and .18 * S <= y + .5 <= .38 * S)
    res.append(('fenda sup-dir vazia (%d px)' % gap, gap <= .004 * S * S))
    # barra: corrida horizontal central
    best = 0
    for y in range(int(.44 * S), int(.57 * S)):
        run = mx = 0
        for x in range(int(.5 * S), int(.86 * S)):
            run = run + 1 if (x, y) in gfish else 0
            mx = max(mx, run)
        best = max(best, mx)
    res.append(('barra central %d px' % best, best >= .22 * S))
    # abertura angular unica
    cov = []
    for a in range(360):
        t = math.radians(a)
        cov.append(any((int(S * (.5 + r * math.cos(t))), int(S * (.5 - r * math.sin(t)))) in gfish for r in [.24 + .01 * k for k in range(13)]))
    unc = [a for a in range(360) if not cov[a]]
    res.append(('descobertos %d graus (abertura+fendas)' % len(unc), 15 <= len(unc) <= 90))
    if S >= 32:
        for m in meta:
            if not m['big']:
                continue
            f = m['id']
            cells = lambda code: [(x, y) for (x, y) in fish if parts[x, y] == f * 16 + code]
            if S >= 48:
                bx, by = m['tail_base']
                dx, dy = m['tail_dir']
                L = m['tail_L']
                far = [(x, y) for (x, y) in cells(2) if ((x + .5 - bx) * dx + (y + .5 - by) * dy) >= .62 * L]
                lobes = [s for s in comps(far) if s >= 2]
                res.append(('%s: lobulos da cauda=%d' % (m['kind'], len(lobes)), len(lobes) >= 2))
            pl, pr = len(cells(3)), len(cells(4))
            if S >= 48:
                res.append(('%s: peitorais %d/%d px' % (m['kind'], pl, pr), pl >= 4 and pr >= 4))
            if S >= 64:
                pv = len(cells(5)), len(cells(6))
                res.append(('%s: pelvicas %d/%d px' % (m['kind'], *pv), min(pv) >= 1))
            if S >= 48:
                rd = len(cells(7))
                res.append(('%s: crista dorsal %d px' % (m['kind'], rd), rd >= 6))
            eyes = len(cells(9))
            res.append(('%s: olhos %d px' % (m['kind'], eyes), eyes >= 2))
            if m['patches'] and S >= 48:
                pc = cells(8)
                cs = comps(pc, False)
                body = len(cells(1)) + len(pc)
                frac = len(pc) / max(1, body)
                res.append(('%s: manchas %d, vermelho %.0f%%, maior %.0f%%' % (m['kind'], len(cs), frac * 100, 100 * max(cs or [0]) / max(1, len(pc))),
                            len(cs) >= 3 and .2 <= frac <= .6 and max(cs) <= .55 * len(pc)))
    return res


ok_all = True
sizes = [int(a) for a in sys.argv[1:]] or [16, 24, 32, 48, 64, 96]
for S in sizes:
    r = check(S)
    print('A %d: ' % S + ' | '.join('%s:%s' % (n, 'OK' if o else 'FALHA') for n, o in r))
    ok_all &= all(o for _, o in r)
print('TUDO OK' if ok_all else 'HA FALHAS')
