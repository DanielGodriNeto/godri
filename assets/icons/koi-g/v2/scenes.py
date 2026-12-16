# -*- coding: utf-8 -*-
"""Cenas v2: tres direcoes (A aconchegante, B noturna, C chunky), parametrizadas por tamanho."""
import math, random
from PIL import Image, ImageDraw, ImageChops
from engine import *

RADIUS = 0.22


def cfg_for(S, outline_big=False):
    return dict(
        pec_min=32, pel_min=64, ridge_min=48, eye_min=24, nostril_min=96, trans_min=64,
        outline_w=lambda S: 0 if S <= 16 else (2 if (outline_big and S >= 64) else 1),
        rays=lambda S: 0 if S < 48 else 2 if S < 64 else 3 if S < 96 else 5,
        hi_w=lambda S: 1 if S <= 64 else 2, sh_w=lambda S: 1 if S < 64 else 2,
        eye=lambda S: 2 if S >= 96 else 1, glow=False)


class VNoise:
    def __init__(self, seed, n=7):
        r = random.Random(seed)
        self.n = n
        self.g = [[r.random() for _ in range(n + 2)] for _ in range(n + 2)]

    def __call__(self, x, y):
        fx, fy = x * self.n, y * self.n
        i, j = int(fx), int(fy)
        u, v = fx - i, fy - j
        u, v = u * u * (3 - 2 * u), v * v * (3 - 2 * v)
        g = self.g
        a = g[j][i] + (g[j][i + 1] - g[j][i]) * u
        b = g[j + 1][i] + (g[j + 1][i + 1] - g[j + 1][i]) * u
        return a + (b - a) * v


def inside_rr(S, x, y):
    r = RADIUS * S
    px, py = x + .5, y + .5
    dx = max(r - px, px - (S - r), 0)
    dy = max(r - py, py - (S - r), 0)
    return dx * dx + dy * dy <= r * r


def pond_r(th, P):
    return P['R0'] * (1 + sum(a * math.cos(k * (th - ph)) for k, a, ph in P['harm']))


def draw_background(cv, S, P, pal):
    N = VNoise(P['seed'])
    N2 = VNoise(P['seed'] + 5, 14)
    for y in range(S):
        for x in range(S):
            u, v = (x + .5) / S, (y + .5) / S
            th = math.atan2(-(v - .5), u - .5)
            rho = math.hypot(u - .5, v - .5)
            d = pond_r(th, P) - rho
            b = BAYER[y % 4][x % 4] / 16 - .5
            f = d + b * P['dither']
            if f < -P['bank']:
                nz = N(u, v) * .7 + N2(u, v) * .3
                c = pal['land_d'] if nz + b * .35 > P['land_thr'] else pal['land']
                if (x * 7 + y * 13) % 23 == 0 and pal.get('land_d'):
                    c = pal['land_d']
            elif f < 0:
                c = pal['bank']
            elif f < P['t1']:
                c = pal['shallow']
            elif f < P['t2']:
                c = pal['mid']
            else:
                c = pal['deep']
            cv.px[y][x] = c


def arc_mask(S, cx, cy, rx, ry, a0, a1):
    im = Image.new('L', (S, S), 0)
    ImageDraw.Draw(im).arc([cx * S - rx * S, cy * S - ry * S, cx * S + rx * S, cy * S + ry * S], a0, a1, fill=255)
    return im


def paint_ripples(cv, S, ripples, col):
    if S < 32:
        return
    for (cx, cy, rx, ry, a0, a1) in ripples:
        m = arc_mask(S, cx, cy, rx, ry, a0, a1).load()
        for y in range(S):
            for x in range(S):
                if m[x, y]:
                    cv.put(x, y, col)


def paint_pad(cv, S, cx_, cy_, r, notch, pal, flower=None):
    R = r * S
    if R < 1.6:
        return
    ccx, ccy = cx_ * S, cy_ * S
    for y in range(int(ccy - R - 2), int(ccy + R + 3)):
        for x in range(int(ccx - R - 2), int(ccx + R + 3)):
            dx, dy = x + .5 - ccx, y + .5 - ccy
            dd = math.hypot(dx, dy)
            if dd > R:
                continue
            a = math.degrees(math.atan2(-dy, dx)) % 360
            if abs(((a - notch + 180) % 360) - 180) < 22 and dd > R * .15:
                continue
            c = pal['pad']
            if dx + dy < -R * .55:
                c = pal['pad_hi']
            elif dx + dy > R * .65 or dd > R - .7 and dx + dy > 0:
                c = pal['pad_sh']
            cv.put(x, y, c)
    if flower and R >= 3:
        fx, fy = int(ccx - R * .1), int(ccy - R * .1)
        fl = [(0, 0, pal['flower_c']), (1, 0, pal['flower']), (-1, 0, pal['flower']), (0, 1, pal['flower']), (0, -1, pal['flower'])]
        for dx, dy, c in fl:
            cv.put(fx + dx, fy + dy, c)


def paint_stone(cv, S, cx_, cy_, r, sq, seed, pal):
    cx = Ctx(S)
    m = cx.poly(blob(cx_, cy_, r, r * sq, 0.3, seed, n=14, jit=.16))
    hi, sh = tones(m, 1, 1 if S < 64 else 2)
    ring = SUB(dil(m, 1), m).load()
    mp = m.load()
    for y in range(S):
        for x in range(S):
            if ring[x, y]:
                cv.put(x, y, pal['ol'])
            elif mp[x, y]:
                cv.put(x, y, pal['st_hi'] if hi[x, y] else pal['st_sh'] if sh[x, y] else pal['st'])


def paint_reeds(cv, S, x0, y0, h, lean, n, pal, cattail=True):
    im = Image.new('L', (S, S), 0)
    d = ImageDraw.Draw(im)
    for k in range(n):
        ox = (k - (n - 1) / 2) * 0.022
        hh = h * (0.8 + 0.25 * ((k * 37) % 5) / 4)
        ln = lean + (k - (n - 1) / 2) * 0.05
        pts = [((x0 + ox) * S, y0 * S), ((x0 + ox + ln * hh * .4) * S, (y0 - hh * .5) * S), ((x0 + ox + ln * hh) * S, (y0 - hh) * S)]
        d.line(pts, fill=255 if k % 2 == 0 else 128, width=1)
        if cattail and S >= 64 and k == n // 2:
            ex, ey = pts[2]
            d.ellipse([ex - 1, ey - 1, ex + 1, ey + 2.5], fill=200)
    px = im.load()
    for y in range(S):
        for x in range(S):
            v = px[x, y]
            if v:
                cv.put(x, y, pal['reed_hi'] if v == 255 else pal['reed'] if v == 128 else pal['cattail'])


def finish(cv, S, pal):
    """Mascara de quadrado arredondado + aro escuro de 1px."""
    inside = [[inside_rr(S, x, y) for x in range(S)] for y in range(S)]
    img = Image.new('RGBA', (S, S), (0, 0, 0, 0))
    ip = img.load()
    for y in range(S):
        for x in range(S):
            if not inside[y][x]:
                continue
            edge = False
            for dx, dy in ((1, 0), (-1, 0), (0, 1), (0, -1)):
                xx, yy = x + dx, y + dy
                if not (0 <= xx < S and 0 <= yy < S) or not inside[yy][xx]:
                    edge = True
            c = pal['ol'] if (edge and S >= 24) else cv.px[y][x]
            ip[x, y] = rgb(c) + (255,)
    return img


def render(name, S):
    from directions import DIRS
    D = DIRS[name]
    cv = Canvas(S)
    cv.under = [[None] * S for _ in range(S)]
    cfg = cfg_for(S, D.get('outline_big', False))
    cfg['glow'] = D.get('glow', False)
    pal = D['pal']
    cx = Ctx(S)
    draw_background(cv, S, D['pond'], pal)
    paint_ripples(cv, S, D['ripples'], pal['ripple'])
    for st in D.get('stones', []):
        paint_stone(cv, S, *st, pal)
    for rd in D.get('reeds', []):
        paint_reeds(cv, S, *rd, pal)
    for pd in D.get('pads', []):
        paint_pad(cv, S, *pd[:4], pal, pd[4] if len(pd) > 4 else None)
    fishes = []
    for sp in D['fish']:
        if S < sp.get('min_s', 0):
            continue
        sp2 = dict(sp)
        sp2['path'] = sp['path'](S) if callable(sp['path']) else sp['path']
        F = build_fish(cx, S, cfg, sp2)
        fishes.append(F)
    for F in fishes:
        paint_glow(cv, F, cfg, D['kinds'][F['spec']['kind']])
    meta = []
    for fid, F in enumerate(fishes, 1):
        kd = D['kinds'][F['spec']['kind']]
        paint_fish(cv, F, cfg, kd, fid, F['spec']['kind'])
        meta.append(dict(id=fid, kind=F['spec']['kind'], g=F['spec'].get('g', True), patches=bool(F['spec'].get('patches')),
                         tail_base=[F['tail_base'][0] * S, F['tail_base'][1] * S], tail_dir=list(F['tail_dir']),
                         tail_L=F['tail_L'] * S, big=F['spec'].get('big', True)))
    img = finish(cv, S, pal)
    parts = Image.new('L', (S, S), 0)
    pp = parts.load()
    for y in range(S):
        for x in range(S):
            if cv.parts[y][x]:
                pp[x, y] = cv.parts[y][x]
    return img, parts, meta
