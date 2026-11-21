# Draws the pictures of the mod's mark into the folder given: a thin ring in the
# colors of the spectrum, and layers of flares, lines standing out from the ring,
# for the mod to fade in and out over it. Run it as `python3 spectrum.py .`.
import colorsys, math, sys
out = sys.argv[1]
C, R = 12.0, 6.6
def color(deg):
    r, g, b = colorsys.hsv_to_rgb((deg % 360) / 360, 0.78, 1.0)
    return "#%02x%02x%02x" % (round(r * 255), round(g * 255), round(b * 255))
def point(deg, r):
    a = math.radians(deg - 90)
    return C + r * math.cos(a), C + r * math.sin(a)
HEAD = '<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke-linecap="round">\n'
ring = HEAD
STEP = 10
for d in range(0, 360, STEP):
    (x1, y1), (x2, y2) = point(d, R), point(d + STEP, R)
    ring += f'  <path d="M{x1:.3f} {y1:.3f}A{R} {R} 0 0 1 {x2:.3f} {y2:.3f}" stroke="{color(d + STEP / 2)}" stroke-width="1.3"/>\n'
open(f"{out}/spectrum-ring.svg", "w").write(ring + "</svg>\n")
# Each flare: where on the ring, how far it stands out, and how wide it is.
FLARES = [
    [(318, 5.0, 30)],
    [(150, 3.4, 24), (20, 2.2, 18)],
    [(232, 4.4, 26)],
    [(85, 3.8, 24), (275, 2.0, 16)],
    [(190, 2.8, 20), (350, 3.2, 22)],
]
for i, flares in enumerate(FLARES, 1):
    svg = HEAD
    for at, far, wide in flares:
        n = 8
        for k in range(n):
            t = k / (n - 1)
            d = at - wide / 2 + wide * t
            # A sharp rise and a longer fall, as a note's.
            reach = far * (t / 0.3 if t < 0.3 else (1 - t) / 0.7) ** 1.3
            if reach < 0.15:
                continue
            (x1, y1), (x2, y2) = point(d, R), point(d, R + reach)
            svg += f'  <path d="M{x1:.3f} {y1:.3f}L{x2:.3f} {y2:.3f}" stroke="{color(d)}" stroke-width="0.7"/>\n'
    open(f"{out}/spectrum-flare-{i}.svg", "w").write(svg + "</svg>\n")
