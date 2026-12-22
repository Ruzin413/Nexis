"""Packs the icons of Lucide into icons.bin.

    python -I crates/shapes/data/pack_icons.py lucide.tar.gz

The archive is https://codeload.github.com/lucide-icons/lucide/tar.gz/refs/heads/main,
its licence is in LICENSE-LUCIDE. All shapes become lines and cubic curves with
coordinates in thousandths of the 24 units of an icon.
"""

import json
import math
import pathlib
import re
import sys
import tarfile
import xml.etree.ElementTree as tree

HERE = pathlib.Path(__file__).resolve().parent
SVG = "{http://www.w3.org/2000/svg}"
ARGS = dict(m=2, l=2, h=1, v=1, c=6, s=4, q=4, t=2, a=7, z=0)


def number(v):
    out = bytearray()
    while v > 0x7F:
        out.append(v & 0x7F | 0x80)
        v >>= 7
    out.append(v)
    return bytes(out)


def text(s):
    s = s.encode("utf-8")
    return number(len(s)) + s


def arc(x1, y1, rx, ry, turn, large, sweep, x2, y2):
    """The arc of an SVG path as cubic curves (SVG 1.1, appendix F.6)."""
    if (x1, y1) == (x2, y2):
        return []
    if not rx or not ry:
        return [("L", x2, y2)]
    turn = math.radians(turn)
    c, s = math.cos(turn), math.sin(turn)
    dx, dy = (x1 - x2) / 2, (y1 - y2) / 2
    px, py = c * dx + s * dy, -s * dx + c * dy
    rx, ry = abs(rx), abs(ry)
    big = (px / rx) ** 2 + (py / ry) ** 2
    if big > 1:
        rx, ry = rx * math.sqrt(big), ry * math.sqrt(big)
    d = (rx * py) ** 2 + (ry * px) ** 2
    k = math.sqrt(max(0, ((rx * ry) ** 2 - d) / d)) * (-1 if large == sweep else 1)
    qx, qy = k * rx * py / ry, -k * ry * px / rx
    cx, cy = c * qx - s * qy + (x1 + x2) / 2, s * qx + c * qy + (y1 + y2) / 2
    a = math.atan2((py - qy) / ry, (px - qx) / rx)
    b = math.atan2((-py - qy) / ry, (-px - qx) / rx)
    if sweep and b < a:
        b += math.tau
    if not sweep and b > a:
        b -= math.tau
    count = max(1, math.ceil(abs(b - a) / (math.pi / 2) - 1e-6))
    step = (b - a) / count
    k = 4 / 3 * math.tan(step / 4)

    def on(x, y):
        return cx + c * rx * x - s * ry * y, cy + s * rx * x + c * ry * y

    out = []
    for i in range(count):
        u, v = a + i * step, a + (i + 1) * step
        cu, su, cv, sv = math.cos(u), math.sin(u), math.cos(v), math.sin(v)
        end = on(cv, sv) if i + 1 < count else (x2, y2)
        out.append(("C", *on(cu - k * su, su + k * cu), *on(cv + k * sv, sv - k * cv), *end))
    return out


def path(d):
    out = []
    x = y = sx = sy = 0
    last = None
    command = ""
    words = re.findall(r"[A-Za-z]|[^A-Za-z]+", d)
    for word in words:
        if word.isalpha():
            command = word
            if command in "zZ":
                out.append(("Z",))
                x, y, last = sx, sy, None
            continue
        if command in "aA":
            # The two flags may stand without a space after them.
            f = r"[-+]?(?:\d+\.?\d*|\.\d+)(?:e[-+]?\d+)?"
            s = r"[\s,]*"
            one = "".join(f"({p}){s}" for p in (f, f, f, "[01]", "[01]", f, f))
            groups = [list(map(float, m)) for m in re.findall(s + one, word)]
        else:
            v = [float(m) for m in re.findall(r"[-+]?(?:\d+\.?\d*|\.\d+)(?:e[-+]?\d+)?", word)]
            n = ARGS[command.lower()]
            assert len(v) % n == 0, d
            groups = [v[i : i + n] for i in range(0, len(v), n)]
        for i, v in enumerate(groups):
            kind = command.lower()
            if command.islower():
                if kind == "h":
                    v = [v[0] + x]
                elif kind == "v":
                    v = [v[0] + y]
                elif kind == "a":
                    v = v[:5] + [v[5] + x, v[6] + y]
                else:
                    v = [p + (y if j % 2 else x) for j, p in enumerate(v)]
            turned = None
            if kind == "m" and i == 0:
                out.append(("M", *v))
                sx, sy = v
            elif kind in "ml":
                out.append(("L", *v))
            elif kind == "h":
                v = [v[0], y]
                out.append(("L", *v))
            elif kind == "v":
                v = [x, v[0]]
                out.append(("L", *v))
            elif kind in "cs":
                if kind == "s":
                    v = [*(last[1:] if last and last[0] == "c" else (x, y)), *v]
                out.append(("C", *v))
                turned = ("c", 2 * v[4] - v[2], 2 * v[5] - v[3])
            elif kind in "qt":
                if kind == "t":
                    v = [*(last[1:] if last and last[0] == "q" else (x, y)), *v]
                a, b, ex, ey = v
                out.append(
                    ("C", x + (a - x) * 2 / 3, y + (b - y) * 2 / 3,
                     ex + (a - ex) * 2 / 3, ey + (b - ey) * 2 / 3, ex, ey)
                )
                turned = ("q", 2 * ex - a, 2 * ey - b)
            else:
                out.extend(arc(x, y, *v))
            x, y = v[-2:]
            last = turned
    return out


def oval(cx, cy, rx, ry):
    half = [cx + rx, cy]
    return [
        ("M", cx - rx, cy),
        *arc(cx - rx, cy, rx, ry, 0, 0, 1, *half),
        *arc(*half, rx, ry, 0, 0, 1, cx - rx, cy),
        ("Z",),
    ]


def rect(x, y, w, h, rx, ry):
    if not rx:
        return [("M", x, y), ("L", x + w, y), ("L", x + w, y + h), ("L", x, y + h), ("Z",)]
    rx, ry = min(rx, w / 2), min(ry, h / 2)
    r, b = x + w, y + h
    corners = [
        ((r - rx, y), (r, y + ry)),
        ((r, b - ry), (r - rx, b)),
        ((x + rx, b), (x, b - ry)),
        ((x, y + ry), (x + rx, y)),
    ]
    out = [("M", x + rx, y)]
    for a, e in corners:
        out.append(("L", *a))
        out.extend(arc(*a, rx, ry, 0, 0, 1, *e))
    return [*out, ("Z",)]


def drawn(e):
    def f(name, other=0.0):
        return float(e.get(name, other))

    kind = e.tag.removeprefix(SVG)
    if kind == "path":
        return path(e.get("d"))
    if kind == "circle":
        return oval(f("cx"), f("cy"), f("r"), f("r"))
    if kind == "ellipse":
        return oval(f("cx"), f("cy"), f("rx"), f("ry"))
    if kind == "line":
        return [("M", f("x1"), f("y1")), ("L", f("x2"), f("y2"))]
    if kind == "rect":
        rx = f("rx", e.get("ry", 0.0))
        return rect(f("x"), f("y"), f("width"), f("height"), rx, f("ry", rx))
    assert kind == "polyline", kind
    v = [float(p) for p in re.findall(r"[-\d.]+", e.get("points"))]
    return [("L" if i else "M", v[i], v[i + 1]) for i in range(0, len(v), 2)]


def packed(cmds):
    """A letter and the steps from the point before, in thousandths."""
    out = bytearray()
    x = y = sx = sy = 0
    for c in cmds:
        out.append("MLCZ".index(c[0]))
        for i in range(1, len(c), 2):
            nx, ny = round(c[i] * 1000), round(c[i + 1] * 1000)
            for d in (nx - x, ny - y):
                out += number(d << 1 if d >= 0 else -d << 1 | 1)
            x, y = nx, ny
        if c[0] == "M":
            sx, sy = x, y
        elif c[0] == "Z":
            x, y = sx, sy
    return number(len(cmds)) + out


files = {}
for member in (archive := tarfile.open(sys.argv[1])):
    name = member.name.split("/", 1)[-1]
    if member.isfile() and (name.startswith(("icons/", "categories/")) or name == "LICENSE"):
        files[name] = archive.extractfile(member).read().decode("utf-8")
icons = sorted(n[6:-4] for n in files if n.endswith(".svg"))
about = {n: json.loads(files[f"icons/{n}.json"]) for n in icons}


def full(n, key, seen=()):
    """The words of an icon, with those of the icons it says it extends."""
    words = []
    for w in about.get(n, {}).get(key, []):
        base = w.removeprefix("$extends:")
        if base == w:
            words.append(w)
        elif base not in seen:
            words += full(base, key, (*seen, n))
    return list(dict.fromkeys(words))


for n in icons:
    about[n]["all"] = {key: full(n, key) for key in ("tags", "categories")}
for n in icons:
    about[n].update(about[n].pop("all"))
groups = sorted({c for a in about.values() for c in a["categories"]})
out = [number(len(groups)), *(text(json.loads(files[f"categories/{g}.json"])["title"]) for g in groups), number(len(icons))]
for n in icons:
    a = about[n]
    names = [i["name"] if isinstance(i, dict) else i for i in a.get("aliases", [])]
    words = dict.fromkeys(w.lower() for w in [*names, *a["tags"]])
    out += [text(n), text(",".join(w.replace("-", " ") for w in words))]
    out += [number(len(a["categories"])), bytes(groups.index(c) for c in a["categories"])]
    parts = {"stroke": [], "fill": []}
    for e in tree.fromstring(files[f"icons/{n}.svg"]):
        parts["fill" if e.get("fill", "none") != "none" else "stroke"].extend(drawn(e))
    body = packed(parts["stroke"]) + packed(parts["fill"])
    out += [number(len(body)), body]
data = b"".join(out)
(HERE / "icons.bin").write_bytes(data)
(HERE / "LICENSE-LUCIDE").write_text(files["LICENSE"], "utf-8", newline="\n")
print(len(icons), "icons,", len(groups), "groups,", len(data), "bytes")
