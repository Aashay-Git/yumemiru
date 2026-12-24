"""Draws the moon and writes moon.ico next to this file. Change the drawing here to change the icon everywhere."""
import os
from PIL import Image, ImageDraw, ImageFilter

def moon(n):
    k = 8 if n < 64 else 4; s = n * k
    # Small sizes: a larger moon and no stars, or it would be a smudge.
    big = n >= 48
    im = Image.new("RGBA", (s, s), (0, 0, 0, 0)); d = ImageDraw.Draw(im)
    c = lambda x, y, r: tuple(v * s for v in (x - r, y - r, x + r, y + r))
    x, y, r = (.46, .53, .30) if big else (.47, .52, .36)
    sky = Image.new("RGBA", (1, s)); [sky.putpixel((0, i), (int(38 + 22 * i / s), int(36 + 14 * i / s), int(66 + 40 * i / s), 255)) for i in range(s)]
    m = Image.new("L", (s, s)); ImageDraw.Draw(m).rounded_rectangle((s * .03, s * .03, s * .97, s * .97), s * .22, fill=255); im.paste(sky.resize((s, s)), (0, 0), m)
    m = Image.new("L", (s, s)); e = ImageDraw.Draw(m); e.ellipse(c(x, y, r), fill=255); e.ellipse(c(x + r * .42, y - r * .28, r * .77), fill=0)
    if big:
        glow = m.filter(ImageFilter.GaussianBlur(s * .035)).point(lambda v: v * 45 // 100); im.alpha_composite(Image.merge("RGBA", [Image.new("L", (s, s), v) for v in (255, 214, 150)] + [glow]))
    im.paste((255, 214, 150, 255), (0, 0), m)
    if big:
        for a, b, q in ((.70, .29, .055), (.79, .52, .034)):
            d.polygon([(a * s, (b - q) * s), ((a + q * .25) * s, (b - q * .25) * s), ((a + q) * s, b * s), ((a + q * .25) * s, (b + q * .25) * s), (a * s, (b + q) * s), ((a - q * .25) * s, (b + q * .25) * s), ((a - q) * s, b * s), ((a - q * .25) * s, (b - q * .25) * s)], fill=(255, 240, 214, 255))
    return im.resize((n, n), Image.LANCZOS)

if __name__ == "__main__":
    sizes = [256, 128, 64, 48, 32, 24, 20, 16]; v = [moon(n) for n in sizes]
    v[0].save(os.path.join(os.path.dirname(os.path.abspath(__file__)), "moon.ico"), sizes=[(n, n) for n in sizes], append_images=v[1:])
