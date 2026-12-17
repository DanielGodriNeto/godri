# -*- coding: utf-8 -*-
import os
from PIL import Image
H = os.path.dirname(os.path.abspath(__file__))
im = Image.open(os.path.join(H,'icon_dark_64.png')).convert('RGBA'); px = im.load(); ok = True
def chk(n,c):
    global ok; ok &= bool(c); print(('OK  ' if c else 'FAIL'), n)
chk('64x64', im.size==(64,64))
chk('alpha 0/255', {px[x,y][3] for x in range(64) for y in range(64)} <= {0,255})
cols = {px[x,y][:3] for x in range(64) for y in range(64) if px[x,y][3]}
chk(f'cores {len(cols)} <= 32', len(cols)<=32)
r = .22*64
def ins(x,y):
    a,b = x+.5,y+.5; dx=max(r-a,a-(64-r),0); dy=max(r-b,b-(64-r),0); return dx*dx+dy*dy<=r*r
chk('mascara quadrado arredondado 22%', all((px[x,y][3]==255)==ins(x,y) for x in range(64) for y in range(64)))
big = Image.open(os.path.join(H,'icon_dark_512.png')); chk('512 = 8x nearest', big.size==(512,512) and big.resize((64,64),Image.NEAREST).tobytes()==im.tobytes())
src = Image.open(os.path.join(H,'..','v3','icon_64_base_noThird.png')).convert('RGBA').load()
chk('alpha igual a A', all((src[x,y][3]>0)==(px[x,y][3]>0) for x in range(64) for y in range(64)))
lum = lambda c:(.2126*c[0]+.7152*c[1]+.0722*c[2])/255
koi_l = lum((172,182,210)); wat_l = lum((24,52,86)); chk(f'contraste koi/agua {koi_l/ (wat_l+.05):.1f}:1 >= 3', (koi_l+.05)/(wat_l+.05)>=3)
print('ALL OK' if ok else 'FALHOU')
