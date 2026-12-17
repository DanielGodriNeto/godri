# Ícone "G de koi" (pixel art)

Ícone do app Godri: um G formado por uma carpa koi. Base 64x64, ampliada 8x sem suavização (nearest) para 512.

- `v2/icon_A_64.png`: versão clara, 64x64.
- `v2/A_best_512.png`: versão clara, 512x512.
- `v5_dark/icon_dark_64.png` e `icon_dark_512.png`: versão escura (modo noturno).
- `v2/engine.py`, `scenes.py`, `directions.py`: geram a direção A (clara).
- `v2/check.py`: confere o ícone claro (precisa de `masks/`, que não está neste repo).
- `v5_dark/make.py`: gera a versão escura a partir de `v3/icon_64_base_noThird.png` (remapeia a paleta e adiciona luar).
- `v5_dark/check.py`: confere a versão escura.
- `v3/icon_64_base_noThird.png`: base de pixels usada pelo `make.py`.

Requer Python 3 e Pillow. Rascunhos e referências ficaram fora deste repo.
