"""Draws poe2-pricer's icon: a bronze coin under a magnifying glass.

python scripts/draw_icon.py <out_dir>
  -> poe2-pricer.ico (every size, PNG-compressed), icon-<size>.png for each
     size, and sheet.png / sheet-light.png to look at them side by side.
Copy poe2-pricer.ico and icon-32.png into crates/pricer-app/assets/.
Sizes up to 24 px are drawn plainer (a bolder ring, no engraving) to stay legible.
"""
import io
import math
import struct
import sys
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw, ImageFilter

S = 2048  # working canvas; every shape is drawn here and scaled down
# Every size Windows asks for at 100% to 250% scaling (small icons 16-40,
# window and taskbar icons 32-80, Explorer's up to 256), so none is stretched.
SIZES = [16, 20, 24, 28, 30, 32, 36, 40, 48, 56, 60, 64, 72, 80, 96, 128, 192, 256]


def px(v):
    return v * S


def disc(cx, cy, r):
    return [px(cx - r), px(cy - r), px(cx + r), px(cy + r)]


def radial(size, center, radius, inner, outer):
    """A radial gradient, inner colour at center fading to outer at radius."""
    img = Image.new("RGBA", (size, size))
    cx, cy = center
    pix = img.load()
    step = 4
    for y in range(0, size, step):
        for x in range(0, size, step):
            t = min(1.0, math.hypot(x - cx, y - cy) / radius)
            t = t ** 1.3
            c = tuple(int(inner[i] + (outer[i] - inner[i]) * t) for i in range(3)) + (255,)
            for dy in range(step):
                for dx in range(step):
                    if x + dx < size and y + dy < size:
                        pix[x + dx, y + dy] = c
    return img.filter(ImageFilter.GaussianBlur(step))


def masked(fill, mask):
    out = Image.new("RGBA", fill.size, (0, 0, 0, 0))
    out.paste(fill, (0, 0), mask)
    return out


def shape(draw_fn):
    m = Image.new("L", (S, S), 0)
    draw_fn(ImageDraw.Draw(m))
    return m


def draw(simple):
    img = Image.new("RGBA", (S, S), (0, 0, 0, 0))

    # The coin.
    cx, cy, r = (0.42, 0.42, 0.38) if not simple else (0.40, 0.40, 0.38)
    coin = shape(lambda d: d.ellipse(disc(cx, cy, r), fill=255))
    # A soft shadow under everything.
    shadow = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    shadow.paste((0, 0, 0, 110), (int(px(0.015)), int(px(0.025))), coin)
    img.alpha_composite(shadow.filter(ImageFilter.GaussianBlur(px(0.012))))

    rim = radial(S, (px(cx - 0.2), px(cy - 0.22)), px(0.75), (214, 150, 66), (92, 52, 18))
    img.alpha_composite(masked(rim, coin))
    face_r = r - (0.05 if not simple else 0.07)
    face = shape(lambda d: d.ellipse(disc(cx, cy, face_r), fill=255))
    body = radial(S, (px(cx - 0.12), px(cy - 0.14)), px(0.52), (255, 228, 150), (176, 108, 36))
    img.alpha_composite(masked(body, face))

    if not simple:
        # An engraved ring and a raised diamond, like a minted currency.
        ring = shape(lambda d: d.ellipse(disc(cx, cy, face_r - 0.035), outline=255, width=int(px(0.014))))
        img.alpha_composite(masked(Image.new("RGBA", (S, S), (120, 72, 22, 200)), ring))
    k = 0.13 if not simple else 0.15
    diamond = [(cx, cy - k), (cx + k * 0.78, cy), (cx, cy + k), (cx - k * 0.78, cy)]
    gem = shape(lambda d: d.polygon([(px(x), px(y)) for x, y in diamond], fill=255))
    img.alpha_composite(masked(Image.new("RGBA", (S, S), (110, 60, 14, 255)), gem))
    lit = [(cx, cy - k), (cx - k * 0.78, cy), (cx, cy)]
    lit_m = shape(lambda d: d.polygon([(px(x), px(y)) for x, y in lit], fill=255))
    img.alpha_composite(masked(Image.new("RGBA", (S, S), (255, 238, 180, 255)), ImageChops.multiply(lit_m, gem)))
    side = [(cx, cy - k), (cx + k * 0.78, cy), (cx, cy)]
    side_m = shape(lambda d: d.polygon([(px(x), px(y)) for x, y in side], fill=255))
    img.alpha_composite(masked(Image.new("RGBA", (S, S), (214, 150, 60, 255)), side_m))

    # The magnifying glass.
    lx, ly, lr = (0.655, 0.655, 0.205) if not simple else (0.64, 0.64, 0.22)
    ring_w = 0.06 if not simple else 0.085
    ang = math.radians(45)
    hx0, hy0 = lx + (lr + ring_w * 0.3) * math.cos(ang), ly + (lr + ring_w * 0.3) * math.sin(ang)
    hx1, hy1 = 0.935, 0.935
    hw = 0.12 if not simple else 0.14

    def handle(d, width, color):
        d.line([(px(hx0), px(hy0)), (px(hx1), px(hy1))], fill=color, width=int(px(width)))
        d.ellipse(disc(hx1, hy1, width / 2), fill=color)

    under = img.copy()  # what the glass shows, before its own shadow
    sh = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    sd = ImageDraw.Draw(sh)
    handle(sd, hw, (0, 0, 0, 120))
    sd.ellipse(disc(lx, ly, lr + ring_w / 2), fill=(0, 0, 0, 90))
    img.alpha_composite(sh.filter(ImageFilter.GaussianBlur(px(0.015))), (int(px(0.012)), int(px(0.02))))

    hd = ImageDraw.Draw(img)
    handle(hd, hw, (34, 30, 34, 255))
    handle(hd, hw * 0.55, (74, 64, 70, 255))
    # A brass band where the handle meets the ring.
    bx, by = hx0 + 0.045 * math.cos(ang), hy0 + 0.045 * math.sin(ang)
    hd.line(
        [(px(bx - 0.025 * math.cos(ang)), px(by - 0.025 * math.sin(ang))),
         (px(bx + 0.025 * math.cos(ang)), px(by + 0.025 * math.sin(ang)))],
        fill=(200, 150, 70, 255), width=int(px(hw * 1.12)))

    # The glass: tints what's under it, with a glint.
    glass = shape(lambda d: d.ellipse(disc(lx, ly, lr), fill=255))
    zoomed = under.resize((int(S * 1.25), int(S * 1.25)), Image.LANCZOS)
    ox, oy = int(px(lx) * 1.25 - px(lx)), int(px(ly) * 1.25 - px(ly))
    zoomed = zoomed.crop((ox, oy, ox + S, oy + S))
    tint = Image.new("RGBA", (S, S), (190, 225, 255, 255))
    lens = Image.blend(Image.alpha_composite(Image.new("RGBA", (S, S), (118, 146, 170, 255)), zoomed), tint, 0.22)
    lens.putalpha(255)
    img.paste(lens, (0, 0), glass)
    if not simple:
        g = shape(lambda d: d.arc(disc(lx, ly, lr * 0.72), 200, 250, fill=255, width=int(px(0.028))))
        img.alpha_composite(masked(Image.new("RGBA", (S, S), (255, 255, 255, 210)), g))
    else:
        g = shape(lambda d: d.arc(disc(lx, ly, lr * 0.66), 195, 255, fill=255, width=int(px(0.045))))
        img.alpha_composite(masked(Image.new("RGBA", (S, S), (255, 255, 255, 220)), g))

    # The lens ring: dark iron with a lighter inner edge.
    d = ImageDraw.Draw(img)
    d.ellipse(disc(lx, ly, lr + ring_w / 2), outline=(30, 28, 32, 255), width=int(px(ring_w)))
    d.ellipse(disc(lx, ly, lr + ring_w * 0.1), outline=(120, 112, 118, 255), width=int(px(ring_w * 0.28)))
    return img


def write_ico(path, icons):
    """An .ico whose entries are PNGs (Windows reads them since Vista)."""
    blobs = []
    for icon in icons:
        buf = io.BytesIO()
        icon.save(buf, "PNG", optimize=True)
        blobs.append(buf.getvalue())
    head = struct.pack("<HHH", 0, 1, len(icons))
    offset = 6 + 16 * len(icons)
    entries = b""
    for icon, blob in zip(icons, blobs):
        w = icon.width if icon.width < 256 else 0
        entries += struct.pack("<BBBBHHII", w, w, 0, 0, 1, 32, len(blob), offset)
        offset += len(blob)
    path.write_bytes(head + entries + b"".join(blobs))


def main():
    out = Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    big, small = draw(False), draw(True)
    sheet = Image.new("RGBA", (sum(SIZES) + 10 * len(SIZES) + 10, 276), (40, 44, 52, 255))
    x = 10
    for s in SIZES:
        src = small if s <= 24 else big
        icon = src.resize((s, s), Image.LANCZOS)
        icon.save(out / f"icon-{s}.png")
        sheet.alpha_composite(icon, (x, 10))
        x += s + 10
    sheet.save(out / "sheet.png")
    write_ico(out / "poe2-pricer.ico", [Image.open(out / f"icon-{s}.png") for s in SIZES])
    light = Image.new("RGBA", sheet.size, (236, 236, 236, 255))
    x = 10
    for s in SIZES:
        light.alpha_composite(Image.open(out / f"icon-{s}.png"), (x, 10))
        x += s + 10
    light.save(out / "sheet-light.png")


if __name__ == "__main__":
    main()
