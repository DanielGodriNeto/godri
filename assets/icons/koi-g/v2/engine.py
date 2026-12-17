# -*- coding: utf-8 -*-
"""Motor v2: carpas koi vistas de cima, pixel art parametrizado por tamanho. Pillow + stdlib."""
import math, random
from PIL import Image, ImageDraw, ImageChops

SS = 4
BAYER = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]]
OFF = ImageChops.offset
AND = ImageChops.multiply
OR = ImageChops.lighter
SUB = ImageChops.subtract


def rgb(h):
    return tuple(int(h[i:i + 2], 16) for i in (1, 3, 5))


# ------------------------------------------------------------ geometria
def catmull(ctrl, n=40):
    P = [ctrl[0]] + list(ctrl) + [ctrl[-1]]
    out = []
    for i in range(1, len(P) - 2):
        p0, p1, p2, p3 = P[i - 1], P[i], P[i + 1], P[i + 2]
        for k in range(n):
            t = k / n
            out.append(tuple(0.5 * (2 * p1[j] + (-p0[j] + p2[j]) * t + (2 * p0[j] - 5 * p1[j] + 4 * p2[j] - p3[j]) * t * t
                                    + (-p0[j] + 3 * p1[j] - 3 * p2[j] + p3[j]) * t ** 3) for j in (0, 1)))
    out.append(tuple(ctrl[-1]))
    return out


def arc_pts(cx, cy, R, a0, a1, n=300, wob=0.0, ph=0.0):
    pts = []
    for i in range(n + 1):
        s = i / n
        a = math.radians(a0 + (a1 - a0) * s)
        r = R * (1 + wob * math.sin(2 * math.pi * s + ph))
        pts.append((cx + r * math.cos(a), cy - r * math.sin(a)))
    return pts


def resample(pts, n=400):
    cum = [0.0]
    for i in range(1, len(pts)):
        cum.append(cum[-1] + math.hypot(pts[i][0] - pts[i - 1][0], pts[i][1] - pts[i - 1][1]))
    tot = cum[-1]
    out, j = [], 0
    for k in range(n + 1):
        s = tot * k / n
        while j < len(cum) - 2 and cum[j + 1] < s:
            j += 1
        seg = (cum[j + 1] - cum[j]) or 1.0
        f = (s - cum[j]) / seg
        out.append((pts[j][0] + (pts[j + 1][0] - pts[j][0]) * f, pts[j][1] + (pts[j + 1][1] - pts[j][1]) * f))
    return out, tot


PROF = [(0, 0.0), (0.012, 0.52), (0.05, 0.80), (0.14, 0.95), (0.27, 1.0), (0.44, 0.86), (0.64, 0.58), (0.84, 0.38), (1.0, 0.32)]


def wprof(t, prof=None):
    prof = prof or PROF
    for i in range(1, len(prof)):
        if t <= prof[i][0]:
            t0, w0 = prof[i - 1]
            t1, w1 = prof[i]
            f = (t - t0) / (t1 - t0)
            f = f * f * (3 - 2 * f)
            return w0 + (w1 - w0) * f
    return prof[-1][1]


def unit(v):
    d = math.hypot(*v) or 1.0
    return (v[0] / d, v[1] / d)


# ------------------------------------------------------------ mascaras
class Ctx:
    def __init__(self, S):
        self.S = S

    def new(self):
        return Image.new('L', (self.S * SS, self.S * SS), 0)

    def poly(self, pts):
        im = self.new()
        d = ImageDraw.Draw(im)
        d.polygon([(x * self.S * SS, y * self.S * SS) for x, y in pts], fill=255)
        return self.fin(im)

    def discs(self, pts, radii):
        im = self.new()
        d = ImageDraw.Draw(im)
        k = self.S * SS
        for (x, y), r in zip(pts, radii):
            if r > 0:
                d.ellipse([(x - r) * k, (y - r) * k, (x + r) * k, (y + r) * k], fill=255)
        return self.fin(im)

    def fin(self, im):
        return im.resize((self.S, self.S), Image.BOX).point(lambda v: 255 if v >= 128 else 0)

    def empty(self):
        return Image.new('L', (self.S, self.S), 0)


def dil(m, n=1):
    for _ in range(n):
        m = OR(OR(OR(m, OFF(m, 1, 0)), OR(OFF(m, -1, 0), OFF(m, 0, 1))), OFF(m, 0, -1))
    return m


def tones(B, dh, ds):
    hi_in, sh_in = B, B
    for k in range(1, dh + 1):
        hi_in = AND(hi_in, OFF(B, k, k))
    for k in range(1, ds + 1):
        sh_in = AND(sh_in, OFF(B, -k, -k))
    hi = SUB(B, hi_in)
    sh = SUB(SUB(B, sh_in), hi)
    return hi.load(), sh.load()


def blob(cx, cy, rx, ry, ang, seed, n=22, jit=0.2):
    rnd = random.Random(seed)
    ph = [rnd.random() * 6.28 for _ in range(3)]
    pts = []
    ca, sa = math.cos(ang), math.sin(ang)
    for i in range(n):
        th = 2 * math.pi * i / n
        k = 1 + jit * (math.sin(2 * th + ph[0]) * .6 + math.sin(3 * th + ph[1]) * .5 + math.sin(5 * th + ph[2]) * .3)
        px, py = rx * k * math.cos(th), ry * k * math.sin(th)
        pts.append((cx + px * ca - py * sa, cy + px * sa + py * ca))
    return pts


# ------------------------------------------------------------ peixe
def tail_geom(base, Td, L, sp, bend, b):
    nx, ny = -Td[1], Td[0]

    def pt(u, v):
        v2 = v + bend * u * u
        return (base[0] + Td[0] * u * L + nx * v2 * L, base[1] + Td[1] * u * L + ny * v2 * L)
    side = [(0, b), (0.3, b + .12 * sp), (0.65, .34 * sp), (0.95, .55 * sp), (1.0, .42 * sp), (0.88, .22 * sp), (0.68, .08 * sp), (0.56, 0.0)]
    top = [pt(u, v) for u, v in side]
    bot = [pt(u, -v) for u, v in reversed(side[:-1])]
    return top + bot, pt


def fin_geom(p, T, n, side, w, Lf, ang, wf, base_in=0.62):
    base = (p[0] + n[0] * side * w * base_in, p[1] + n[1] * side * w * base_in)
    back = (T[0], T[1])
    a = math.radians(ang)
    d = unit((back[0] * math.cos(a) + n[0] * side * math.sin(a), back[1] * math.cos(a) + n[1] * side * math.sin(a)))
    dt = T[0] * d[0] + T[1] * d[1]
    f = unit((-T[0] + d[0] * dt, -T[1] + d[1] * dt))

    def at(s, o):
        return (base[0] + d[0] * s * Lf + f[0] * o * Lf, base[1] + d[1] * s * Lf + f[1] * o * Lf)
    pts = [at(0, wf), at(0.35, wf * 0.95 + .05), at(0.75, .22), at(1.0, 0), at(0.62, -.12), at(0.2, -wf * .7), at(0, -wf * .5)]
    return pts, base, at(1.0, 0)


def build_fish(cx, S, cfg, sp):
    """Cria mascaras do peixe. sp: dict com path (unit), W, tail, pec, pel, patches."""
    pts, length = resample(sp['path'], 420)
    n = len(pts) - 1
    T, N = [], []
    for i in range(n + 1):
        a, b = pts[max(i - 2, 0)], pts[min(i + 2, n)]
        t = unit((b[0] - a[0], b[1] - a[1]))
        T.append(t)
        N.append((-t[1], t[0]))
    prof = sp.get('prof')
    W = sp['W']
    wid = [W * wprof(i / n, prof) for i in range(n + 1)]
    body = cx.discs(pts, wid)
    F = dict(pts=pts, T=T, N=N, wid=wid, n=n, body=body, spec=sp, length=length)
    # cauda
    tl = sp['tail']
    base = pts[-1]
    Td = T[-1]
    poly, tpt = tail_geom(base, Td, tl['L'], tl.get('sp', 1.0), tl.get('bend', 0.0), 0.30 * W / tl['L'])
    F['tail'] = cx.poly(poly)
    F['tail_base'] = base
    F['tail_dir'] = Td
    F['tail_L'] = tl['L']
    F['tail_pt'] = tpt
    # peitorais / pelvicas
    F['pec'], F['pel'], F['finrays'] = {}, {}, []
    if S >= cfg['pec_min']:
        i = int(sp.get('pec_t', 0.19) * n)
        for side in (1, -1):
            g, b0, tip = fin_geom(pts[i], T[i], N[i], side, wid[i], sp['pec'], sp.get('pec_ang', 42), 0.16)
            F['pec'][side] = cx.poly(g)
            F['finrays'].append((b0, tip))
    if S >= cfg['pel_min']:
        i = int(sp.get('pel_t', 0.56) * n)
        for side in (1, -1):
            g, b0, tip = fin_geom(pts[i], T[i], N[i], side, wid[i], sp['pec'] * 0.55, 58, 0.14)
            F['pel'][side] = cx.poly(g)
    # manchas
    pm = cx.empty()
    for k, (t, v, rt, rv, ang, jit) in enumerate(sp.get('patches', [])):
        i = max(0, min(n, int(t * n)))
        c = (pts[i][0] + N[i][0] * v * wid[i], pts[i][1] + N[i][1] * v * wid[i])
        a = math.atan2(T[i][1], T[i][0]) + ang
        pm = OR(pm, cx.poly(blob(c[0], c[1], rt * length, rv * W, a, sp.get('seed', 1) * 31 + k, jit=jit)))
    F['patch'] = AND(pm, body)
    U = body
    U = OR(U, F['tail'])
    for m in list(F['pec'].values()) + list(F['pel'].values()):
        U = OR(U, m)
    F['U'] = U
    return F


def paint_glow(cv, F, cfg, kd):
    if not cfg.get('glow'):
        return
    S = cv.S
    r1 = dil(F['U'], 1)
    r2 = dil(F['U'], 2)
    r3 = dil(F['U'], 3 if S >= 64 else 2)
    g1 = SUB(r2, r1).load()
    g2 = SUB(r3, r2).load()
    for y in range(S):
        for x in range(S):
            if g1[x, y] and BAYER[y % 4][x % 4] < 9:
                cv.put(x, y, kd['glow'])
            elif g2[x, y] and BAYER[y % 4][x % 4] < 3:
                cv.put(x, y, kd['glow'])


def paint_fish(cv, F, cfg, kd, fid, fname):
    S = cv.S
    sp = F['spec']
    U = F['U']
    cv.under = [row[:] for row in cv.px]
    ow = cfg['outline_w'](S)
    if ow:
        ring = SUB(dil(U, ow), U).load()
        for y in range(S):
            for x in range(S):
                if ring[x, y]:
                    cv.put(x, y, kd['ol'])
    body = F['body']
    bpx = body.load()
    # barbatanas
    fins = []
    if sp['tail']['L'] > 0:
        fins.append(('tail', F['tail'], 2))
    for side, code in ((1, 3), (-1, 4)):
        if side in F['pec']:
            fins.append(('pec', F['pec'][side], code))
    for side, code in ((1, 5), (-1, 6)):
        if side in F['pel']:
            fins.append(('pel', F['pel'][side], code))
    base_c, ray_c = kd['fin']
    # raios (linhas de 1px)
    rays = Image.new('L', (S, S), 0)
    rd = ImageDraw.Draw(rays)
    nr = cfg['rays'](S)
    bx, by = F['tail_base']
    tpt = F['tail_pt']
    L = F['tail_L']
    if nr and L > 0:
        for k in range(nr):
            v = (k - (nr - 1) / 2) / max(1, (nr - 1) / 2) * 0.46 if nr > 1 else 0.0
            p1 = tpt(0.93, v * sp['tail'].get('sp', 1.0))
            rd.line([(bx * S, by * S), (p1[0] * S, p1[1] * S)], fill=255)
    for b0, tip in F['finrays']:
        rd.line([(b0[0] * S, b0[1] * S), (tip[0] * S, tip[1] * S)], fill=255)
    rpx = rays.load()
    Td = F['tail_dir']
    for name, m, code in fins:
        mp = m.load()
        for y in range(S):
            for x in range(S):
                if not mp[x, y]:
                    continue
                col = base_c
                if rpx[x, y]:
                    col = ray_c
                if name == 'tail' and S >= cfg['trans_min']:
                    u = (((x + .5) / S - bx) * Td[0] + ((y + .5) / S - by) * Td[1]) / L
                    if u > 0.78 and BAYER[y % 4][x % 4] < 3:
                        cv.put(x, y, None, code, fid)
                        continue
                cv.put(x, y, col, code, fid)
    # corpo
    hi, sh = tones(body, cfg['hi_w'](S), cfg['sh_w'](S))
    ppx = F['patch'].load()
    hi_c, ba_c, sh_c = kd['body']
    if kd.get('patch'):
        phi, pba, psh = kd['patch']
    for y in range(S):
        for x in range(S):
            if not bpx[x, y]:
                continue
            inp = ppx[x, y] and kd.get('patch')
            if hi[x, y]:
                c = (phi if inp else hi_c)
            elif sh[x, y]:
                c = (psh if inp else sh_c)
            else:
                c = (pba if inp else ba_c)
            cv.put(x, y, c, 8 if inp else 1, fid)
    # linha de sombra entre barbatana e corpo
    if S >= 48:
        finonly = Image.new('L', (S, S), 0)
        for name, m, code in fins:
            if name != 'tail':
                finonly = OR(finonly, m)
        edge = AND(dil(SUB(finonly, body), 1), body).load()
        for y in range(S):
            for x in range(S):
                if edge[x, y] and not hi[x, y]:
                    inp = ppx[x, y] and kd.get('patch')
                    cv.put(x, y, psh if inp else sh_c, 8 if inp else 1, fid)
    pts, T, N, wid, n = F['pts'], F['T'], F['N'], F['wid'], F['n']
    # crista dorsal
    if S >= cfg['ridge_min']:
        cnt = 0
        for i in range(int(.17 * n), int(.82 * n)):
            x, y = int(pts[i][0] * S), int(pts[i][1] * S)
            if 0 <= x < S and 0 <= y < S and bpx[x, y] and not hi[x, y]:
                cnt += 1
                if cnt % 4 == 0:
                    continue
                inp = ppx[x, y] and kd.get('patch')
                cv.put(x, y, phi if inp else hi_c, 7, fid)
    # olhos e narinas
    if S >= cfg['eye_min']:
        i = int(sp.get('eye_t', 0.105) * n)
        es = cfg['eye'](S)
        for side in (1, -1):
            ex = pts[i][0] + N[i][0] * side * wid[i] * 0.62
            ey = pts[i][1] + N[i][1] * side * wid[i] * 0.62
            x0, y0 = int(ex * S - (es - 1) / 2 + .5 - .5 * (es % 2 == 0)), int(ey * S - (es - 1) / 2 + .5 - .5 * (es % 2 == 0))
            x0, y0 = int(round(ex * S - es / 2)), int(round(ey * S - es / 2))
            for dy in range(es):
                for dx in range(es):
                    x, y = x0 + dx, y0 + dy
                    if 0 <= x < S and 0 <= y < S and bpx[x, y]:
                        cv.put(x, y, kd['eye'], 9, fid)
            if es >= 2 and kd.get('glint'):
                x, y = x0, y0
                if 0 <= x < S and 0 <= y < S and bpx[x, y]:
                    cv.put(x, y, kd['glint'], 9, fid)
    if S >= cfg['nostril_min']:
        i = int(0.035 * n)
        for side in (1, -1):
            x = int((pts[i][0] + N[i][0] * side * wid[i] * 0.3) * S)
            y = int((pts[i][1] + N[i][1] * side * wid[i] * 0.3) * S)
            if 0 <= x < S and 0 <= y < S and bpx[x, y]:
                cv.put(x, y, sh_c, 1, fid)


class Canvas:
    def __init__(self, S):
        self.S = S
        self.px = [[None] * S for _ in range(S)]
        self.parts = [[0] * S for _ in range(S)]

    def put(self, x, y, c, part=None, fid=0):
        if 0 <= x < self.S and 0 <= y < self.S:
            if c is None:
                self.px[y][x] = self.bg_under(x, y)
                self.parts[y][x] = 0
                return
            self.px[y][x] = c
            self.parts[y][x] = (fid * 16 + part) if part else 0

    def bg_under(self, x, y):
        return self.under[y][x]
