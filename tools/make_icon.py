#!/usr/bin/env python3
"""Draws the app's icon. Needs Pillow. The result is kept in assets/, so you rarely need this."""
import math
import random
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw, ImageFilter

S = 2048
OUT = Path(__file__).resolve().parent.parent / "assets"
random.seed(3)

# The rounded square that macOS icons use, with the usual margin.
m, r = int(S * 0.098), int(S * 0.185)
shape = Image.new("L", (S, S), 0)
ImageDraw.Draw(shape).rounded_rectangle((m, m, S - m, S - m), r, fill=255)

img = Image.new("RGB", (S, S), (9, 14, 19))
d = ImageDraw.Draw(img)
for _ in range(150):
    x, y, a = random.random() * S, random.random() * S, random.randint(40, 130)
    q = random.choice([2, 3, 4])
    d.ellipse((x - q, y - q, x + q, y + q), fill=(a, a, int(a * 1.05)))


def light(colour, x, y, size, strength):
    global img
    layer = Image.new("RGB", (S, S))
    ImageDraw.Draw(layer).ellipse((x - size, y - size, x + size, y + size),
                                  fill=tuple(int(c * strength) for c in colour))
    img = ImageChops.add(img, layer.filter(ImageFilter.GaussianBlur(size * 0.55)))


def ball(x, y, size, colour, sun):
    """A shaded ball, lit from the star."""
    global img
    layer = Image.new("RGB", (S, S))
    ld = ImageDraw.Draw(layer)
    ld.ellipse((x - size, y - size, x + size, y + size), fill=tuple(int(c * 0.20) for c in colour))
    dx, dy = sun[0] - x, sun[1] - y
    far = math.hypot(dx, dy) or 1
    for i in range(60):
        t = i / 59
        q = size * (1 - t * 0.92)
        cx, cy = x + dx / far * size * 0.62 * t, y + dy / far * size * 0.62 * t
        ld.ellipse((cx - q, cy - q, cx + q, cy + q),
                   fill=tuple(int(c * (0.20 + 0.85 * t ** 0.8)) for c in colour))
    mask = Image.new("L", (S, S), 0)
    ImageDraw.Draw(mask).ellipse((x - size, y - size, x + size, y + size), fill=255)
    img = Image.composite(layer, img, mask)


c = (S * 0.47, S * 0.55)
tilt = 0.40
for radius in (0.20, 0.325):
    w, h = S * radius, S * radius * tilt
    ImageDraw.Draw(img).ellipse((c[0] - w, c[1] - h, c[0] + w, c[1] + h), outline=(92, 104, 108), width=7)
light((255, 190, 110), *c, S * 0.20, 0.55)
light((255, 225, 180), *c, S * 0.10, 0.9)


def on(radius, angle):
    return c[0] + S * radius * math.cos(angle), c[1] + S * radius * tilt * math.sin(angle)


ball(*on(0.20, 4.0), S * 0.030, (238, 223, 184), c)
ball(*on(0.325, 5.65), S * 0.052, (105, 184, 221), c)
ImageDraw.Draw(img).ellipse((c[0] - S * 0.092, c[1] - S * 0.092, c[0] + S * 0.092, c[1] + S * 0.092),
                            fill=(255, 226, 176))
ball(*on(0.20, 1.1), S * 0.038, (151, 211, 106), c)

# A crate inside the crate: a small star in a bubble.
bx, by = on(0.325, 2.35)
bs = S * 0.105
light((255, 200, 130), bx, by, S * 0.045, 0.8)
ImageDraw.Draw(img).ellipse((bx - bs, by - bs, bx + bs, by + bs), outline=(196, 226, 232), width=11)
ImageDraw.Draw(img).ellipse((bx - bs * .62, by - bs * .27, bx + bs * .62, by + bs * .27),
                            outline=(110, 122, 126), width=5)
q = S * 0.024
ImageDraw.Draw(img).ellipse((bx - q, by - q, bx + q, by + q), fill=(255, 226, 176))

# Identifiers above, joined into a figure.
pts = [(0.30, 0.27), (0.44, 0.20), (0.57, 0.265), (0.71, 0.21)]
pts = [(x * S, y * S) for x, y in pts]
ImageDraw.Draw(img).line(pts, fill=(104, 96, 74), width=6)
for x, y in pts:
    light((255, 212, 120), x, y, S * 0.018, 0.8)
    for w, h in ((0.030, 0.0050), (0.0050, 0.030)):
        ImageDraw.Draw(img).polygon([(x - w * S, y), (x, y - h * S), (x + w * S, y), (x, y + h * S)],
                                    fill=(255, 226, 160))

icon = Image.new("RGBA", (S, S))
icon.paste(img, mask=shape)
icon = icon.resize((1024, 1024), Image.LANCZOS)
icon.save(OUT / "icon.png")
icon.save(OUT / "icon.icns")
