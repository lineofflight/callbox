# Draws the pictures of the mod's mark into the folder given: a thin ring in the
# colors of the spectrum, and layers of waves, soft glows standing out from the
# ring as an aurora's, for the mod to fade in and out over it. Run it as
# `python3 spectrum.py .`.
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
# Each wave: where on the ring, how far it stands out, and how wide it is.
WAVES = [
    [(318, 5.0, 110)],
    [(150, 4.2, 100), (30, 2.6, 70)],
    [(232, 4.8, 90)],
    [(85, 4.4, 120), (275, 2.4, 70)],
    [(190, 3.4, 90), (355, 3.8, 90)],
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
            tip = max(reach(d + SLICE / 2), 0.05)
            inner, outer = R - 0.4, R + tip
            name = f"g{w}-{round(d * 10)}"
            c = color(d + SLICE / 2)
            defs += (f'    <radialGradient id="{name}" gradientUnits="userSpaceOnUse" cx="12" cy="12" r="{outer:.3f}">'
                     f'<stop offset="{inner / outer:.3f}" stop-color="{c}" stop-opacity="0.9"/>'
                     f'<stop offset="{(R + 0.4 * tip) / outer:.3f}" stop-color="{c}" stop-opacity="0.4"/>'
                     f'<stop offset="1" stop-color="{c}" stop-opacity="0"/></radialGradient>\n')
            (x1, y1), (x2, y2) = point(a, inner), point(b, inner)
            (x3, y3), (x4, y4) = point(b, R + max(reach(b), 0.05)), point(a, R + max(reach(a), 0.05))
            shapes += f'  <path d="M{x1:.3f} {y1:.3f}L{x2:.3f} {y2:.3f}L{x3:.3f} {y3:.3f}L{x4:.3f} {y4:.3f}z" fill="url(#{name})"/>\n'
            d += SLICE
    open(f"{out}/spectrum-wave-{i}.svg", "w").write(HEAD + "  <defs>\n" + defs + "  </defs>\n" + shapes + "</svg>\n")
