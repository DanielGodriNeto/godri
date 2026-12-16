# -*- coding: utf-8 -*-
"""v5_dark: modo noturno da direcao A (v3/icon_64_base_noThird.png). Remapeia paleta + luar do canto superior esquerdo."""
import os
from PIL import Image
HERE = os.path.dirname(os.path.abspath(__file__))
SRC = os.path.join(HERE, '..', 'v3', 'icon_64_base_noThird.png')
M = {  # original -> noite
 (47,111,104):(24,52,86), (31,75,74):(16,38,64), (18,48,47):(10,24,46), (111,165,142):(50,96,112),
 (233,225,207):(172,182,210), (251,246,234):(212,222,240), (169,178,176):(84,98,124),
 (216,69,43):(166,50,50), (238,106,69):(196,80,64), (165,46,34):(108,34,44),
 (247,210,107):(204,166,86), (230,181,71):(170,132,58), (184,132,47):(120,88,46),
 (138,123,85):(64,74,62), (125,180,94):(54,100,70), (78,139,74):(36,76,58), (78,107,63):(34,58,50),
 (58,82,51):(26,44,42), (47,106,58):(24,64,50), (95,102,99):(46,58,72), (185,185,174):(108,118,140),
 (141,143,138):(76,88,106), (242,167,184):(178,110,140)}
# versao com luar (so nos tons que mais aparecem)
LIT = {(24,52,86):(32,70,106), (16,38,64):(22,50,82), (172,182,210):(196,208,230), (166,50,50):(186,62,58),
       (204,166,86):(224,188,104), (36,76,58):(48,98,72), (54,100,70):(70,126,88)}
SPARK = (150,196,226)
SP = [(14,6),(22,12),(9,17),(30,9),(44,20)]  # brilhos de luar na agua (posicoes sobre agua escura)

def build():
    im = Image.open(SRC).convert('RGBA'); px = im.load(); out = Image.new('RGBA', im.size, (0,0,0,0)); o = out.load()
    B = [[0,8,2,10],[12,4,14,6],[3,11,1,9],[15,7,13,5]]
    for y in range(64):
        for x in range(64):
            r,g,b,a = px[x,y]
            if a == 0: continue
            c = M[(r,g,b)]
            # luar: diagonal superior esquerda, borda tramada em pixels duros
            if (x + y) + (B[y%4][x%4]-8)*.9 < 46 and c in LIT: c = LIT[c]
            o[x,y] = c + (255,)
    for (x,y) in SP:
        if o[x,y][:3] in ((24,52,86),(32,70,106),(16,38,64),(22,50,82)): o[x,y] = SPARK + (255,)
    return out

if __name__ == '__main__':
    d = build(); d.save(os.path.join(HERE,'icon_dark_64.png'))
    d.resize((512,512), Image.NEAREST).save(os.path.join(HERE,'icon_dark_512.png'))
    a = Image.open(SRC).convert('RGBA')
    sizes = (16,24,32,48)
    Wd = 64*4+16*3+ 20; cv = Image.new('RGBA',(64*2*4+30, 64*4+ 160),(40,40,44,255))
    cv.paste(a.resize((256,256),Image.NEAREST),(10,10)); cv.paste(d.resize((256,256),Image.NEAREST),(276,10))
    for row,im in enumerate((a,d)):
        x = 10 + row*266
        for s in sizes:
            t = im.resize((s,s),Image.LANCZOS); cv.paste(t,(x,280),t); x += s+10
    cv.save(os.path.join(HERE,'compare_dark.png'))
