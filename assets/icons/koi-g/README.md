# Ícone "G de koi" (pixel art)

Ícone do app Godri: uma carpa koi original desenhada em grade 64x64.

## Fonte canônica atual

- `app/icons/icons.txt`: arte vetorial original dos ícones de UI (grade 24x24, traço 1.6).
- `app/ui/assets/icon-koi-day.svg` e `app/ui/assets/icon-koi-night.svg`: masters vetoriais do logo (retângulos na grade 64x64, gerados por `scripts/make-icon.py`).
- `scripts/make-icon.py`: gera os SVGs acima e `app/assets/godri.ico` com tamanhos 16, 20, 24, 32, 40, 48, 64, 96, 128, 144 e 256 (sem dependência de fontes do Windows).

## Fixtures históricas (mantidas para os scripts de conferência)

- `v2/icon_A_*.png` e `v2/A_best_512.png`: versão clara original em raster.
- `v2/engine.py`, `scenes.py`, `directions.py`: geram a direção A (clara).
- `v2/check.py`: confere o ícone claro usando `v2/masks/` (os 6 PNGs e 6 JSONs de máscara estão versionados neste repo).
- `v5_dark/icon_dark_64.png` e `icon_dark_512.png`: versão escura original.
- `v5_dark/make.py` e `check.py`: geram/conferem a versão escura.
- `v3/icon_64_base_noThird.png`: base usada pelo `make.py`.

Requer Python 3 e Pillow para os scripts auxiliares.
