# Draws the pictures of the mod's mark into the folder given: an uneven ring in the
# colors of the spectrum, and layers of waves, soft glows standing out from the
# ring as an aurora's, for the mod to fade in and out over it. Run it as
# `python3 spectrum.py .`.
import colorsys, math, sys
out = sys.argv[1]
C, R = 12.0, 6.1
def color(deg):
    r, g, b = colorsys.hsv_to_rgb((deg % 360) / 360, 0.78, 1.0)
    return "#%02x%02x%02x" % (round(r * 255), round(g * 255), round(b * 255))
def point(deg, r):
    a = math.radians(deg - 90)
    return C + r * math.cos(a), C + r * math.sin(a)
# The ring is no true circle: its middle wanders in and out as it goes round, and
# it is thicker in places, as something grown, not drawn with a compass.
def middle(deg):
    a = math.radians(deg)
    return R + 0.55 * math.sin(2 * a + 0.6) + 0.35 * math.sin(3 * a + 2.1)
def thick(deg):
    a = math.radians(deg)
    return 2.3 + 0.6 * math.sin(a + 1.0) + 0.4 * math.sin(3 * a + 4.0)
HEAD = '<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24">\n'
def slab(a, b, inner, outer, fill):
    (x1, y1), (x2, y2), (x3, y3), (x4, y4) = point(a, inner(a)), point(b, inner(b)), point(b, outer(b)), point(a, outer(a))
    return f'  <path d="M{x1:.3f} {y1:.3f}L{x2:.3f} {y2:.3f}L{x3:.3f} {y3:.3f}L{x4:.3f} {y4:.3f}z" fill="{fill}"/>\n'
ring = HEAD
STEP = 4
for d in range(0, 360, STEP):
    ring += slab(d - 0.5, d + STEP + 0.5, lambda x: middle(x) - thick(x) / 2, lambda x: middle(x) + thick(x) / 2, color(d + STEP / 2))
open(f"{out}/spectrum-ring.svg", "w").write(ring + "</svg>\n")
# Each wave: where on the ring, how far it stands out, and how wide it is.
WAVES = [
    [(318, 3.3, 110)],
    [(150, 3.0, 100), (30, 2.0, 70)],
    [(232, 3.2, 90)],
    [(85, 3.0, 120), (275, 1.9, 70)],
    [(190, 2.6, 90), (355, 2.8, 90)],
]
SLICE = 5
for i, waves in enumerate(WAVES, 1):
    defs, shapes = "", ""
    for w, (at, far, wide) in enumerate(waves):
        # A smooth rise and fall, with no point to it.
        reach = lambda d: far * math.cos(math.pi * (d - at) / wide) ** 2 if abs(d - at) < wide / 2 else 0.0
        d = at - wide / 2
        while d < at + wide / 2:
            a, b = d - 0.6, d + SLICE + 0.6
            mid = d + SLICE / 2
            tip = max(reach(mid), 0.05)
            inner, edge = middle(mid) - 0.2, middle(mid) + thick(mid) / 2
            outer = edge + tip
            name = f"g{w}-{round(d * 10)}"
            c = color(mid)
            defs += (f'    <radialGradient id="{name}" gradientUnits="userSpaceOnUse" cx="12" cy="12" r="{outer:.3f}">'
                     f'<stop offset="{edge / outer:.3f}" stop-color="{c}" stop-opacity="0.9"/>'
                     f'<stop offset="{(edge + 0.4 * tip) / outer:.3f}" stop-color="{c}" stop-opacity="0.4"/>'
                     f'<stop offset="1" stop-color="{c}" stop-opacity="0"/></radialGradient>\n')
            shapes += slab(a, b, lambda x: middle(x) - 0.2, lambda x: middle(x) + thick(x) / 2 + max(reach(x), 0.05), f"url(#{name})")
            d += SLICE
    open(f"{out}/spectrum-wave-{i}.svg", "w").write(HEAD + "  <defs>\n" + defs + "  </defs>\n" + shapes + "</svg>\n")
