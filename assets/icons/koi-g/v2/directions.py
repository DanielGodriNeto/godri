# -*- coding: utf-8 -*-
from engine import arc_pts, catmull

# ------------------------------------------------------------ A
PA = dict(deep='#1F4B4A', mid='#2F6F68', shallow='#6FA58E', bank='#8A7B55', land='#4E6B3F', land_d='#3A5233',
          st_hi='#B9B9AE', st='#8D8F8A', st_sh='#5F6663', pad='#4E8B4A', pad_hi='#7DB45E', pad_sh='#2F6A3A',
          flower='#F2A7B8', flower_c='#FBF6EA', reed='#4E8B4A', reed_hi='#7DB45E', cattail='#8A7B55',
          ol='#12302F', ripple='#6FA58E')
WH = ('#FBF6EA', '#E9E1CF', '#A9B2B0')
RD = ('#EE6A45', '#D8452B', '#A52E22')
GD = ('#F7D26B', '#E6B547', '#B8842F')
A = dict(
    pond=dict(seed=3, R0=.53, harm=[(2, .05, .6), (3, .045, 2.0), (5, .025, 1.0)], dither=.05, bank=.04, t1=.05, t2=.15, land_thr=.55),
    pal=PA,
    ripples=[(.80, .30, .055, .028, 190, 330), (.84, .27, .09, .045, 200, 320), (.40, .42, .05, .025, 20, 160), (.20, .88, .06, .03, 200, 340), (.70, .83, .05, .025, 30, 170)],
    stones=[(.10, .10, .045, .8, 4), (.22, .06, .03, .8, 9), (.90, .88, .05, .75, 2), (.92, .12, .035, .8, 6)],
    reeds=[(.07, .24, .20, -.15, 4), (.93, .26, .18, .1, 3), (.16, .95, .14, .1, 3)],
    pads=[(.12, .80, .05, 200, True), (.20, .90, .035, 120), (.86, .70, .04, 300)],
    kinds=dict(
        kohaku=dict(body=WH, patch=RD, fin=(WH[1], WH[2]), eye=PA['ol'], ol=PA['ol']),
        ogon=dict(body=GD, fin=(GD[0], GD[1]), eye=PA['ol'], ol=PA['ol']),
        sanke=dict(body=WH, patch=RD, fin=(WH[1], WH[2]), eye=PA['ol'], ol=PA['ol'])),
    fish=[
        dict(kind='ogon', big=True, path=catmull([(.47, .505), (.57, .49), (.66, .506), (.745, .497)], 30), W=.047,
             tail=dict(L=.11, sp=1.0, bend=-.05), pec=.10, pec_t=.22, eye_t=.12),
        dict(kind='kohaku', big=True, path=lambda S: arc_pts(.5, .5, .30, -14, -262, 300, wob=.03, ph=.5), W=.098,
             tail=dict(L=.17, sp=1.25, bend=0.0), pec=.12, pec_t=.20, pec_ang=55, seed=2,
             patches=[(.06, 0, .05, .85, 0, .2), (.25, .12, .09, .70, .2, .22), (.45, -.2, .075, .55, -.3, .25),
                      (.62, .2, .05, .5, .3, .25), (.78, -.05, .03, .35, 0, .2)]),
        dict(kind='sanke', min_s=64, big=False, g=False, path=catmull([(.55, .33), (.47, .345), (.40, .33), (.35, .315)], 30), W=.03,
             tail=dict(L=.07, sp=1.0, bend=.05), pec=.05, pec_t=.22, seed=5,
             patches=[(.1, 0, .12, .8, 0, .2), (.45, .1, .14, .6, .3, .2)]),
    ])

# ------------------------------------------------------------ B
PB = dict(deep='#0B1B2B', mid='#12324A', shallow='#1B4B66', bank='#0B1B2B', land='#050E18', land_d='#050E18',
          st_hi='#1B4B66', st='#12324A', st_sh='#0B1B2B', pad='#1D5B58', pad_hi='#2A7A72', pad_sh='#12403F',
          flower='#F4A6C0', flower_c='#FFF9EC', reed='#050E18', reed_hi='#050E18', cattail='#12324A',
          ol='#050E18', ripple='#3FB6C9', glow='#3FB6C9', moon='#DDE9F2')
OR_ = ('#FFA05C', '#FF7A3D', '#C9481F')
WB = ('#FFF9EC', '#F1E3CC', '#A9AEC4')
B = dict(
    pond=dict(seed=7, R0=.52, harm=[(1, .05, .9), (2, .05, .3), (3, .04, 2.2), (5, .02, .5)], dither=.05, bank=.035, t1=.04, t2=.13, land_thr=.5),
    pal=PB, glow=True,
    ripples=[(.82, .28, .055, .028, 190, 330), (.85, .25, .09, .045, 200, 320), (.40, .42, .05, .025, 20, 160)],
    stones=[], reeds=[(.07, .22, .22, -.12, 4), (.92, .24, .20, .12, 4), (.90, .93, .16, .0, 3)],
    pads=[(.13, .82, .05, 200, True), (.22, .91, .035, 120), (.86, .74, .04, 300)],
    moon=[(.17, .15, .05)],
    kinds=dict(
        gfish=dict(body=OR_, patch=WB, fin=(OR_[0], OR_[1]), eye=PB['ol'], ol=PB['ol'], glow=PB['glow']),
        bar=dict(body=WB, patch=OR_, fin=(WB[1], WB[2]), eye=PB['ol'], ol=PB['ol'], glow=PB['glow'])),
    fish=[
        dict(kind='bar', big=True, path=catmull([(.47, .505), (.57, .49), (.66, .506), (.745, .497)], 30), W=.047,
             tail=dict(L=.11, sp=1.0, bend=-.05), pec=.09, pec_t=.22, eye_t=.12, seed=3,
             patches=[(.3, .1, .14, .6, 0, .2)]),
        dict(kind='gfish', big=True, path=lambda S: arc_pts(.5, .5, .30, -14, -262, 300, wob=.03, ph=.5), W=.098,
             tail=dict(L=.17, sp=1.0, bend=.10), pec=.15, pec_t=.19, seed=4,
             patches=[(.12, .1, .06, .55, 0, .25), (.33, -.15, .08, .6, .3, .25), (.55, .15, .07, .5, -.3, .25), (.75, -.1, .04, .35, 0, .2)]),
    ])

# ------------------------------------------------------------ C
PC = dict(deep='#1B6E86', mid='#2AA3B8', shallow='#7AD3C8', bank='#F3D9A0', land='#D9B877', land_d='#C9A55F',
          st_hi='#F3D9A0', st='#D9B877', st_sh='#C9A55F', pad='#5FBF5A', pad_hi='#9BE08A', pad_sh='#2F8F4A',
          flower='#FF9DB8', flower_c='#FFFFFF', reed='#5FBF5A', reed_hi='#9BE08A', cattail='#C9A55F',
          ol='#1A1A24', ripple='#FFFFFF')
CW = ('#FFFFFF', '#F0F3F8', '#B9C6DA')
CR = ('#FF6A4D', '#E8392B', '#B02020')
C = dict(
    pond=dict(seed=11, R0=.52, harm=[(3, .07, .5), (2, .035, 2.0), (4, .02, 1.0)], dither=.03, bank=.05, t1=.04, t2=.13, land_thr=.6, shore_ol=.014),
    pal=PC, outline_big=True,
    ripples=[(.78, .28, .06, .03, 190, 330), (.40, .38, .05, .025, 20, 160)],
    stones=[], reeds=[],
    pads=[(.13, .82, .055, 200, True), (.86, .80, .05, 300), (.24, .92, .035, 120)],
    kinds=dict(kohaku=dict(body=CW, patch=CR, fin=(CW[1], CW[2]), eye=PC['ol'], ol=PC['ol'], glint='#FFFFFF')),
    fish=[
        dict(kind='kohaku', big=True,
             path=lambda S: catmull([(.52, .50), (.64, .50), (.74, .50)], 20)[:-1] + arc_pts(.5, .5, .30, 0, -272, 300, wob=.02, ph=.3)[1:] if False else
             (catmull([(.50, .50), (.62, .50), (.72, .50)], 20)[:-1] + arc_pts(.5, .5, .24, 0, -1, 2)[:1] + arc_pts(.5, .5, .30, 0, -262, 300, wob=.02, ph=.3)[1:]),
             W=.095, tail=dict(L=.15, sp=1.0, bend=.10), pec=.14, pec_t=.24, seed=8,
             patches=[(.07, 0, .05, .8, 0, .2), (.25, .15, .07, .65, .2, .2), (.47, -.2, .07, .55, -.3, .25), (.7, .15, .06, .5, .3, .25)]),
    ])
DIRS = dict(A=A, B=B, C=C)
