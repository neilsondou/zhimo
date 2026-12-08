"""从 logo.svg 生成应用图标：PNG（512）+ 多尺寸 ICO。

用法：python scripts/make-icons.py
"""
import io
import os

import cairosvg
from PIL import Image

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SVG = os.path.join(ROOT, "logo.svg")
OUT_DIR = os.path.join(ROOT, "app", "icons")
ICO = os.path.join(OUT_DIR, "icon.ico")
PNG = os.path.join(OUT_DIR, "icon.png")

os.makedirs(OUT_DIR, exist_ok=True)
png_bytes = cairosvg.svg2png(url=SVG, output_width=512, output_height=512)
img = Image.open(io.BytesIO(png_bytes)).convert("RGBA")
img.save(PNG)
img.save(ICO, sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])
print(f"png -> {PNG}")
print(f"ico -> {ICO}")
