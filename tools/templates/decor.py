"""The building blocks of decorations. Each draws itself into the box "at"
(left, top, width, height) in "colors"; what else it takes stands at it."""

import math

from kit import Pick, polar, polygon, ring, wave


def box(i):
    return i["at"]


def colors(i, *default):
    c = i.get("colors") or [i["color"]] if i.get("colors") or i.get("color") else list(default)
    return c


def rect(d, i):
    fill = i.get("gradient")
    fill = (fill[0], [tuple(s) for s in fill[1]]) if fill else colors(i, "accent1")[0]
    d.round(*box(i), i["corner"], fill, rot=i.get("turn", 0)) if i.get("corner") else d.rect(*box(i), fill, rot=i.get("turn", 0))


def outline(d, i):
    x, y, w, h = box(i)
    line = (colors(i, "accent1")[0], i.get("width", 2), i.get("dash"))
    d.round(x, y, w, h, i.get("corner", 0.01), None, line, rot=i.get("turn", 0), name="Border")


def circle(d, i):
    x, y, w, h = box(i)
    if i.get("hole"):  # 0 to 1
        r = w / 2
        d.path(x, y, w, w, ring(r, r, r) + ring(r, r, r * i["hole"], True), colors(i, "accent1")[0], name="Ring")
    else:
        d.shape("ellipse", x, y, w, h, colors(i, "accent1")[0], name="Circle")


def glow(d, i):
    """A cloud of light: a color that fades out to its edge."""
    x, y, w, h = box(i)
    c = colors(i, "accent1")[0]
    a = i.get("strength", 80)
    # A gradient ends at the corners of the box: 71 is the edge of the circle.
    d.shape("ellipse", x, y, w, h, ("circle", [(0, f"{c}@{a}"), (28, f"{c}@{round(a * .62)}"), (50, f"{c}@{round(a * .22)}"), (70, f"{c}@0"), (100, f"{c}@0")]), name="Glow")


def line(d, i):
    x, y, w, h = box(i)
    d.line(x, y, x + w, y + h, colors(i, "tx1")[0], i.get("width", 2), i.get("dash"))


def shape(d, i):
    """Any preset of PowerPoint: "form": "triangle"."""
    d.shape(i["form"], *box(i), colors(i, "accent1")[0], adj=i.get("adjust", ()), rot=i.get("turn", 0), flip=i.get("flip", ""))


def area(d, i):
    """A form of its own: "points" in hundredths of the box."""
    x, y, w, h = box(i)
    pts = [(a * w / 100, b * h / 100) for a, b in i["points"]]
    d.path(x, y, w, h, polygon(pts), colors(i, "accent1")[0], name="Area")


def bars(d, i):
    """"count" columns that grow from "low" to all of the height."""
    x, y, w, h = box(i)
    n, low = i.get("count", 6), i.get("low", 0.2)
    c = colors(i, "accent1")
    gap = i.get("gap", 0)
    step = w / n
    for k in range(n):
        high = h * (low + (1 - low) * (k / (n - 1)) ** i.get("bend", 1.25))
        d.rect(x + k * step, y + h - high, step - gap, high, c[k % len(c)], name="Bar")


def tiles(d, i):
    """Squares with quarters and halves of circles. "seed" is another order."""
    x, y, w, h = box(i)
    size = i.get("size", 120)
    c = colors(i, "accent1", "accent2", "accent3", "bg2")
    pick = Pick(i.get("seed", 1))
    before = None
    for row in range(round(h / size)):
        for col in range(round(w / size)):
            a = pick.one([v for v in c if v != before])
            b = pick.one([v for v in c if v != a])
            before = a
            px, py = x + col * size, y + row * size
            d.rect(px, py, size, size, a, name="Tile")
            s, k = size, 0.5523 * size
            kind = pick.number(5)
            corner = f"M0 0L{s} 0C{s} {k} {k} {s} 0 {s}Z"
            if kind < 3:
                d.path(px, py, s, s, corner, b, rot=90 * pick.number(4), name="Quarter")
            elif kind == 3:
                r = s / 2
                d.path(px, py, s, s, ring(r, r, r * .62), b, name="Circle")
            else:
                r, q = s / 2, 0.5523 * s / 2
                d.path(px, py, s, s, f"M0 0C{q} 0 {r} {r - q} {r} {r}C{r} {r + q} {q} {s} 0 {s}ZM{s} 0L{s} {s}C{s - q} {s} {r} {r + q} {r} {r}C{r} {r - q} {s - q} 0 {s} 0Z", b, rot=90 * pick.number(2), name="Halves")


def waves(d, i):
    """The area below a wave: "count" of them, "depth" high; one for each color."""
    x, y, w, h = box(i)
    c = colors(i, "accent1")
    for k, color in enumerate(c):
        deep = i.get("depth", 30)
        top = deep + (h - deep) * k / (len(c) + 0.6)
        d.path(x, y, w, h, clipped_wave(w, h, top, deep * (1 - 0.18 * k), i.get("count", 1.5) + 0.35 * k, k % 2), color, name="Wave")


def clipped_wave(w, h, top, deep, count, down):
    """A wave that begins and ends at the edges of its box."""
    n, step = 24, w / 24
    f = 2 * math.pi * count / w
    at = lambda x: top + deep * math.sin(f * x + math.pi * down)
    slope = lambda x: deep * f * math.cos(f * x + math.pi * down)
    out = f"M0 {at(0):.1f}"
    for k in range(n):
        a, b = k * step, (k + 1) * step
        out += f"C{a + step / 3:.1f} {at(a) + slope(a) * step / 3:.1f} {b - step / 3:.1f} {at(b) - slope(b) * step / 3:.1f} {b:.1f} {at(b):.1f}"
    return out + f"L{w} {h}L0 {h}Z"


def dots(d, i):
    """Rows of dots "step" apart, that grow from "small" to "large" along "way"
    (right, left, down, up)."""
    x, y, w, h = box(i)
    step, a, b, way = i.get("step", 24), i.get("small", 3), i.get("large", 3), i.get("way", "right")
    out = ""
    rows, cols = int(h / step), int(w / step)
    for r in range(rows):
        for c in range(cols):
            px, py = (c + 0.5) * step, (r + 0.5) * step
            t = {"right": px / w, "left": 1 - px / w, "down": py / h, "up": 1 - py / h}[way]
            size = a + (b - a) * t
            if size > 0.4:
                out += ring(px, py, size)
    d.path(x, y, w, h, out, colors(i, "accent1")[0], name="Dots")


def rings(d, i):
    """"count" thin circles, one around the other, about the middle."""
    x, y, w, h = box(i)
    n = i.get("count", 8)
    for k in range(n):
        r = w / 2 * (k + 1) / n
        d.dot(x + w / 2, y + h / 2, r, None, (colors(i, "accent1")[0], i.get("width", 1.5)), name="Ring")


def rays(d, i):
    """Beams from the middle."""
    x, y, w, h = box(i)
    n = i.get("count", 16)
    r = w / 2
    out = "".join(polygon([(r, r), polar(r, r, r, 360 * k / n), polar(r, r, r, 360 * (k + 0.5) / n)]) for k in range(n))
    d.path(x, y, w, w, out, colors(i, "accent1@20")[0], name="Beams")


def track(d, i):
    """The line of an underground railway: "stops" are its corners, from the
    left top of the slide; "stations" lie at shares of its way."""
    pts = [tuple(p) for p in i["stops"]]
    x, y = min(p[0] for p in pts), min(p[1] for p in pts)
    w, h = max(p[0] for p in pts) - x or 1, max(p[1] for p in pts) - y or 1
    width, bend = i.get("width", 14), i.get("bend", 46)
    out = f"M{pts[0][0] - x} {pts[0][1] - y}"
    for a, p, b in zip(pts, pts[1:], pts[2:]):
        def toward(q):
            far = math.dist(p, q)
            k = min(bend, far / 2) / far
            return p[0] + (q[0] - p[0]) * k - x, p[1] + (q[1] - p[1]) * k - y
        (ax, ay), (bx, by) = toward(a), toward(b)
        out += f"L{ax:.1f} {ay:.1f}Q{p[0] - x} {p[1] - y} {bx:.1f} {by:.1f}"
    out += f"L{pts[-1][0] - x} {pts[-1][1] - y}"
    c = colors(i, "accent1")[0]
    d.path(x, y, w, h, out, None, (c, width), name="Line")
    long = sum(math.dist(a, b) for a, b in zip(pts, pts[1:]))
    for t in i.get("stations", []):
        left = t * long
        for a, b in zip(pts, pts[1:]):
            far = math.dist(a, b)
            if left <= far or b == pts[-1]:
                k = min(1, left / far)
                d.dot(a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, width * 0.95, "bg1", (c, width * 0.4), name="Station")
                break
            left -= far


def garland(d, i):
    """A string of flowers in "count" swags, with leaves where it is tied."""
    x, y, w, h = box(i)
    n, size = i.get("count", 5), i.get("size", 13)
    c = colors(i, "accent2", "accent3")
    leaf = i.get("leaf", "accent4")
    step = w / n
    many = max(5, round(step / (size * 1.7)))
    paths = {}
    for s in range(n):
        for k in range(many + 1):
            if s and not k:
                continue
            t = k / many
            px, py = (s + t) * step, size + (h - 5 * size) * 4 * t * (1 - t)
            color = c[(k + s) % len(c)]
            paths[color] = paths.get(color, "") + ring(px, py, size)
    for color, p in paths.items():
        d.path(x, y, w, h, p, color, name="Flowers")
    leaves = ""
    for s in range(n + 1):
        px = s * step
        for lean in (-1.1, 0, 1.1):
            tip = (px + lean * size * 1.5, size * 5.4 - abs(lean) * size * 0.7)
            a, b = size * 0.75, size * 2.6
            leaves += f"M{px:.1f} {size:.1f}Q{px - a + lean * size * .8:.1f} {b:.1f} {tip[0]:.1f} {tip[1]:.1f}Q{px + a + lean * size * .8:.1f} {b:.1f} {px:.1f} {size:.1f}Z"
    d.path(x, y, w, h, leaves, leaf, name="Leaves")
    hearts = "".join(ring(s * step, size, size * 1.35) for s in range(n + 1))
    d.path(x, y, w, h, hearts, c[-1], name="Knots")


def rosette(d, i):
    """A flower of petals in rings, one color for each ring from outside in."""
    x, y, w, h = box(i)
    c = colors(i, "accent1", "accent2")
    n = i.get("petals", 16)
    r = w / 2
    for k, color in enumerate(c):
        far, near = r * (1 - k / (len(c) + 0.7)), r * (1 - (k + 1.25) / (len(c) + 0.7))
        out = ""
        for p in range(n):
            a = 360 * (p + 0.5 * (k % 2)) / n
            half = 180 / n * 1.05
            tip, root = polar(r, r, far, a), polar(r, r, max(near, 0), a)
            left, right = polar(r, r, (far * 1.55 + near) / 2.55, a - half), polar(r, r, (far * 1.55 + near) / 2.55, a + half)
            out += f"M{root[0]:.1f} {root[1]:.1f}Q{left[0]:.1f} {left[1]:.1f} {tip[0]:.1f} {tip[1]:.1f}Q{right[0]:.1f} {right[1]:.1f} {root[0]:.1f} {root[1]:.1f}Z"
        d.path(x, y, w, w, out, color, name="Petals")
    d.dot(x + r, y + r, r * 0.5 / (len(c) + 0.7), c[0], name="Middle")


def braid(d, i):
    """A border of two or more waves woven into each other, as on banknotes."""
    x, y, w, h = box(i)
    c = colors(i, "accent1")
    deep, step = i.get("depth", 12), i.get("step", 44)
    nx, ny = round(w / step), round(h / step)
    for k in range(i.get("strands", 3)):
        phase = 2 * math.pi * k / i.get("strands", 3)
        pts = []
        for side, (n, long) in enumerate([(nx, w), (ny, h), (nx, w), (ny, h)]):
            for q in range(n * 4):
                t = q / (n * 4)
                s = deep * math.sin(2 * math.pi * n * t + phase) * min(1, t * n * 1.5, (1 - t) * n * 1.5)
                pts.append([(t * w, s), (w - s, t * h), (w - t * w, h - s), (s, h - t * h)][side])
        d.path(x, y, w, h, polygon(pts), None, (c[k % len(c)], i.get("width", 1.25)), name="Braid")


def corners(d, i):
    """The same ornament in each corner of a box: a quarter flower."""
    x, y, w, h = box(i)
    s = i.get("size", 90)
    c = colors(i, "accent1")[0]
    leaf = ""
    for a in (0, 22.5, 45, 67.5, 90):
        far = s * (1 if a in (0, 90) else 0.86 if a == 45 else 0.72)
        tip, left, right = polar(0, 0, far, a), polar(0, 0, far * 0.6, a - 10), polar(0, 0, far * 0.6, a + 10)
        clip = lambda p: (max(0, p[0]), max(0, p[1]))
        left, right = clip(left), clip(right)
        leaf += f"M0 0Q{left[0]:.1f} {left[1]:.1f} {tip[0]:.1f} {tip[1]:.1f}Q{right[0]:.1f} {right[1]:.1f} 0 0Z"
    for px, py, flip in [(x, y, ""), (x + w - s, y, "h"), (x + w - s, y + h - s, "hv"), (x, y + h - s, "v")]:
        d.path(px, py, s, s, leaf, c, flip=flip, name="Corner")


def wreath(d, i):
    """Leaves on a ring, "count" of them, "size" long."""
    x, y, w, h = box(i)
    c = colors(i, "accent1")
    n, size, r = i.get("count", 40), i.get("size", 42), w / 2 - i.get("size", 42) * 0.7
    paths = [""] * len(c)
    for k in range(n):
        a = 360 * k / n
        root = polar(w / 2, w / 2, r, a)
        way = a + (55 if k % 2 else 125)
        long = size * (1 if k % 3 else 0.74)
        tip, one, two = polar(*root, long, way), polar(*root, long * 0.6, way - 26), polar(*root, long * 0.6, way + 26)
        paths[k % len(c)] += f"M{root[0]:.1f} {root[1]:.1f}Q{one[0]:.1f} {one[1]:.1f} {tip[0]:.1f} {tip[1]:.1f}Q{two[0]:.1f} {two[1]:.1f} {root[0]:.1f} {root[1]:.1f}Z"
    d.dot(x + w / 2, y + w / 2, r, None, (c[0], 1.5), name="Ring")
    for p, color in zip(paths, c):
        d.path(x, y, w, w, p, color, name="Leaves")


def seal(d, i):
    """A round seal with a toothed edge and two ribbons: edge, ring, ribbons."""
    x, y, w, h = box(i)
    c = colors(i, "accent1", "bg1", "accent2")
    r = w / 2
    for lean in (-1, 1):
        a = [(r + lean * r * k, v) for k, v in ((0.08, r), (0.62, r), (0.8, h * 1.16), (0.5, h * 1.06), (0.28, h * 1.2))]
        d.path(x, y, w, h, polygon(a), c[-1], name="Ribbon")
    teeth = [polar(r, r, r * (1 if k % 2 else 0.9), 360 * k / 48) for k in range(48)]
    d.path(x, y, w, w, polygon(teeth), c[0], name="Seal")
    d.path(x, y, w, w, ring(r, r, r * 0.76) + ring(r, r, r * 0.72, True), c[1 % len(c)], name="Ring")
    star = [polar(r, r, r * (0.5 if k % 2 == 0 else 0.21), 36 * k - 90) for k in range(10)]
    d.path(x, y, w, w, polygon(star), c[1 % len(c)], name="Star")


def confetti(d, i):
    """"count" small forms strewn over the box."""
    x, y, w, h = box(i)
    pick = Pick(i.get("seed", 3))
    c = colors(i, "accent1", "accent2", "accent3")
    size = i.get("size", 26)
    n = i.get("count", 24)
    cols = max(1, round(math.sqrt(n * w / max(h, 1))))
    rows = max(1, math.ceil(n / cols))
    for k in range(n):
        px = x + w * (k % cols + 0.15 + 0.7 * pick.share()) / cols
        py = y + h * (k // cols + 0.15 + 0.7 * pick.share()) / rows
        s = size * (0.6 + 0.8 * pick.share())
        color, turn = c[k % len(c)], pick.number(360)
        kind = i.get("forms", ["circle", "ring", "triangle", "zigzag", "cross", "bar"])
        kind = kind[pick.number(len(kind))]
        if kind == "circle":
            d.dot(px, py, s / 2.4, color)
        elif kind == "ring":
            d.dot(px, py, s / 2.2, None, (color, s / 6))
        elif kind == "triangle":
            d.shape("triangle", px - s / 2, py - s / 2, s, s * 0.88, color, rot=turn)
        elif kind == "zigzag":
            d.path(px - s, py - s / 4, 2 * s, s / 2, f"M0 {s / 2}L{s / 3} 0L{s * 2 / 3} {s / 2}L{s} 0L{s * 4 / 3} {s / 2}L{s * 5 / 3} 0L{2 * s} {s / 2}", None, (color, s / 7), rot=turn % 60 - 30, name="Zigzag")
        elif kind == "cross":
            d.shape("mathPlus", px - s / 2, py - s / 2, s, s, color, rot=turn)
        else:
            d.rect(px - s / 2, py - s / 8, s, s / 4, color, rot=turn)


def icons(d, i):
    """Icons as drawn by hand: "names", placed at "places" (left, top, size, turn)."""
    c = colors(i, "tx1")
    for k, (name, place) in enumerate(zip(i["names"], i["places"])):
        x, y, size = place[:3]
        d.icon(name, x + size / 2, y + size / 2, size, c[k % len(c)], i.get("weight", 1.6))


def letters(d, i):
    """Large letters as an ornament, such as a quotation mark."""
    x, y, w, h = box(i)
    d.text(x, y, w, h, i["text"], i.get("size", 200), colors(i, "accent1")[0], font="head", al=i.get("align", "l"), anchor="ctr", rot=i.get("turn", 0), wrap=False)


def picture(d, i):
    x, y, w, h = box(i)
    scenery(d, x, y, w, h, kind=i.get("scene", 0), **i.get("paint", {}))


def scenery(d, x, y, w, h, sky="bg2", far="accent1@45", near="accent1", sun="accent2", kind=0, rot=0):
    """A landscape where a picture is to go, so that its place looks well
    before there is one. The picture covers it."""
    def draw():
        d.rect(x, y, w, h, sky, name="Sky")
        r = min(w, h) * (0.11 if kind != 1 else 0.16)
        cx, cy = [(0.72, 0.3), (0.5, 0.42), (0.25, 0.27)][kind % 3]
        d.dot(x + w * cx, y + h * cy, r, sun, name="Sun")
        a = [
            f"M0 {h * .62}L{w * .24} {h * .38}L{w * .42} {h * .58}L{w * .62} {h * .34}L{w} {h * .66}L{w} {h}L0 {h}Z",
            f"M0 {h * .6}C{w * .2} {h * .5} {w * .35} {h * .48} {w * .5} {h * .56}C{w * .7} {h * .66} {w * .85} {h * .6} {w} {h * .52}L{w} {h}L0 {h}Z",
            f"M0 {h * .7}L{w * .3} {h * .5}L{w * .55} {h * .68}L{w * .8} {h * .36}L{w} {h * .55}L{w} {h}L0 {h}Z",
        ][kind % 3]
        b = [
            f"M0 {h * .8}C{w * .25} {h * .66} {w * .4} {h * .7} {w * .6} {h * .8}C{w * .75} {h * .87} {w * .9} {h * .84} {w} {h * .76}L{w} {h}L0 {h}Z",
            f"M0 {h * .78}C{w * .15} {h * .84} {w * .3} {h * .84} {w * .5} {h * .76}C{w * .7} {h * .68} {w * .85} {h * .7} {w} {h * .78}L{w} {h}L0 {h}Z",
            f"M0 {h * .86}C{w * .3} {h * .74} {w * .6} {h * .78} {w} {h * .88}L{w} {h}L0 {h}Z",
        ][kind % 3]
        d.path(x, y, w, h, a, far, name="Hills")
        d.path(x, y, w, h, b, near, name="Meadow")

    d.group("Picture goes here", draw, rot)


DECOR = dict(rect=rect, outline=outline, circle=circle, glow=glow, line=line, shape=shape, area=area, bars=bars, tiles=tiles, waves=waves, dots=dots,
             rings=rings, rays=rays, track=track, garland=garland, rosette=rosette, braid=braid, corners=corners, confetti=confetti, seal=seal, wreath=wreath, icons=icons,
             letters=letters, picture=picture)
