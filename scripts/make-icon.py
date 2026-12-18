"""Builds the Godri koi icon from the original 64x64 vector master.

The master is a list of rectangles on a 64x64 grid (same artwork as
app/ui/assets/icon-koi-day.svg and icon-koi-night.svg). Writes the day/night
SVG files for the WebView and a multi-DPI app/assets/godri.ico with the sizes
Windows uses at 100%-225% scaling (16, 20, 24, 32, 40, 48, 64, 96, 128, 144, 256).

Usage: python scripts/make-icon.py [repo-root]
"""
import sys
from pathlib import Path
from PIL import Image, ImageDraw

DAY = [
    (4, 4, 56, 56, 0x143546), (8, 8, 48, 6, 0x1d4a5e), (8, 50, 48, 6, 0x1d4a5e),
    (14, 30, 10, 8, 0x3b7f8f), (20, 24, 18, 16, 0xe86a3c), (26, 20, 18, 20, 0xf5b041),
    (34, 22, 14, 16, 0xf7e3c4), (44, 24, 8, 12, 0xe86a3c), (48, 20, 10, 8, 0xd9533f),
    (12, 20, 10, 8, 0xd9533f), (20, 18, 8, 8, 0xf5b041), (30, 38, 12, 8, 0xf5b041),
    (38, 16, 8, 6, 0xf7e3c4), (40, 28, 4, 4, 0x143546), (15, 15, 4, 4, 0x8fd3e8),
    (51, 40, 4, 4, 0x8fd3e8), (46, 46, 3, 3, 0x8fd3e8),
]
NIGHT = [
    (4, 4, 56, 56, 0x0c1824), (8, 8, 48, 6, 0x152c3e), (8, 50, 48, 6, 0x152c3e),
    (14, 30, 10, 8, 0x27566b), (20, 24, 18, 16, 0xc85534), (26, 20, 18, 20, 0xd99a3b),
    (34, 22, 14, 16, 0xe8d7bd), (44, 24, 8, 12, 0xc85534), (48, 20, 10, 8, 0xb24435),
    (12, 20, 10, 8, 0xb24435), (20, 18, 8, 8, 0xd99a3b), (30, 38, 12, 8, 0xd99a3b),
    (38, 16, 8, 6, 0xe8d7bd), (40, 28, 4, 4, 0x0c1824), (15, 15, 4, 4, 0x5aa7c4),
    (51, 40, 4, 4, 0x5aa7c4), (46, 46, 3, 3, 0x5aa7c4),
]
ICO_SIZES = [(s, s) for s in (16, 20, 24, 32, 40, 48, 64, 96, 128, 144, 256)]


def render(rects, size):
    scale = size / 64.0
    img = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    draw = ImageDraw.Draw(img)
    for x, y, w, h, color in rects:
        xy = [round(x * scale), round(y * scale),
              round((x + w) * scale) - 1, round((y + h) * scale) - 1]
        rgba = ((color >> 16) & 255, (color >> 8) & 255, color & 255, 255)
        draw.rectangle(xy, fill=rgba)
    return img


def to_svg(rects, label):
    body = "\n".join(
        f'  <rect x="{x}" y="{y}" width="{w}" height="{h}"'
        + (' rx="4"' if i == 0 else '')
        + f' fill="#{c:06x}"/>'
        for i, (x, y, w, h, c) in enumerate(rects)
    )
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" '
        f'shape-rendering="crispEdges" role="img" aria-label="{label}">\n{body}\n</svg>\n'
    )


root = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).resolve().parent.parent
assets = root / "app" / "assets"
ui_assets = root / "app" / "ui" / "assets"
assets.mkdir(parents=True, exist_ok=True)
ui_assets.mkdir(parents=True, exist_ok=True)
(ui_assets / "icon-koi-day.svg").write_text(to_svg(DAY, "Godri koi"), encoding="utf-8")
(ui_assets / "icon-koi-night.svg").write_text(to_svg(NIGHT, "Godri koi (night)"), encoding="utf-8")
master = render(DAY, 256)
master.save(assets / "godri.ico", format="ICO", sizes=ICO_SIZES)
