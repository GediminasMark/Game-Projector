#!/usr/bin/env python3
"""Draws the app icon (a game going from one screen to another) and writes assets/icon.ico and assets/icon.png.
Needs Pillow. Run it from anywhere after changing the drawing; the results are committed."""

from pathlib import Path

from PIL import Image, ImageDraw, ImageFilter

S = 2048  # drawing size; every icon size is scaled down from it
ASSETS = Path(__file__).resolve().parent.parent / "assets"


def lerp(a, b, t):
    return tuple(round(x + (y - x) * t) for x, y in zip(a, b))


def gradient(top, bottom):
    strip = Image.new("RGB", (1, S))
    for y in range(S):
        strip.putpixel((0, y), lerp(top, bottom, y / (S - 1)))
    return strip.resize((S, S))


def mask(draw):
    m = Image.new("L", (S, S), 0)
    draw(ImageDraw.Draw(m))
    return m


def p(*v):
    """Percent of the icon to pixels."""
    return [x * S / 100 for x in v]


def gamepad(d, cx, cy, k):
    """The silhouette: a body, two round shoulders and two grips. `k` is its scale."""
    def at(x, y):
        return p(cx + x * k, cy + y * k)

    def disc(x, y, r):
        d.ellipse(at(x - r, y - r) + at(x + r, y + r), fill=255)

    d.rounded_rectangle(at(-24, -15) + at(24, 9), radius=p(12 * k)[0], fill=255)
    for side in (-1, 1):
        disc(side * 21, -2, 13)
        d.polygon(at(side * 34, -1) + at(side * 38, 15) + at(side * 26, 18) + at(side * 9, 6), fill=255)
        disc(side * 31.5, 16, 6.8)


def icon(small):
    """The game goes from one PC's screen to the other's. `small`: thicker details for 16 to 32 px."""
    img = gradient((0x23, 0x1A, 0x5E), (0x0D, 0x0A, 0x2A))
    white = gradient((0xFF, 0xFF, 0xFF), (0xD5, 0xDB, 0xFF))
    ink, cyan, pink = (0x1A, 0x10, 0x48), (0x00, 0xB8, 0xE6), (0xFF, 0x3D, 0x9A)

    def fill(m, color):
        img.paste(color if isinstance(color, Image.Image) else Image.new("RGB", (S, S), color), mask=m)

    def box(x0, y0, x1, y1, r, color):
        fill(mask(lambda d: d.rounded_rectangle(p(x0, y0, x1, y1), radius=p(r)[0], fill=255)), color)

    # The gaming PC's screen, and the light from it.
    box(9, 16, 63, 54, 7, (0x7B, 0x6B, 0xD8))
    box(12.5, 19.5, 59.5, 50.5, 4.6, gradient((0x3A, 0x2A, 0x8C), (0x2A, 0x1E, 0x6A)))
    beam = mask(lambda d: d.polygon(p(20, 24, 56, 24, 90, 42, 30, 80), fill=128))
    fill(beam.filter(ImageFilter.GaussianBlur(S / 220)), (0x35, 0xE6, 0xFF))

    # The stream PC's screen, in front, with a dark gap around it.
    edge = 4 if small else 2.8
    box(26, 37, 92, 84, 9, (0x0D, 0x0A, 0x2A))
    box(28, 39, 90, 82, 7, white)
    box(28 + edge, 39 + edge, 90 - edge, 82 - edge, 4.6, gradient((0xFF, 0x4F, 0xA3), (0x6A, 0x35, 0xFF)))

    # The game on it.
    cx, cy, k = 59, 60.5, 0.66 if small else 0.62
    fill(mask(lambda d: gamepad(d, cx, cy, k)), white)

    def detail(x, y, rx, ry, r, color):
        box(cx + (x - rx) * k, cy + (y - ry) * k, cx + (x + rx) * k, cy + (y + ry) * k, r * k, color)

    arm, thick = (8.5, 3.4) if small else (7.5, 2.6)
    detail(-19, -3, arm, thick, 1, ink)
    detail(-19, -3, thick, arm, 1, ink)
    if small:
        detail(19, -3, 6, 6, 6, pink)
    else:
        for x, y, color in ((25, -3, pink), (13, -3, cyan), (19, -9, ink), (19, 3, ink)):
            detail(x, y, 3.2, 3.2, 3.2, color)

    img = img.convert("RGBA")
    img.putalpha(mask(lambda d: d.rounded_rectangle(p(3, 3, 97, 97), radius=p(23)[0], fill=255)))
    return img


def main():
    ASSETS.mkdir(exist_ok=True)
    big, small = icon(False), icon(True)
    sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256]
    frames = [(small if s <= 32 else big).resize((s, s), Image.LANCZOS) for s in sizes]
    frames[-1].save(ASSETS / "icon.ico", sizes=[(s, s) for s in sizes], append_images=frames[:-1])
    frames[-1].save(ASSETS / "icon.png", optimize=True)


main()
