"""Packs presetShapeDefinitions.xml into presets.bin, and
presetTextWarpDefinitions.xml into warps.bin.

    python -I crates/shapes/data/pack.py presetShapeDefinitions.xml presetTextWarpDefinitions.xml

Where the files come from is in NOTICE. The names of operators and of the
values that every formula can use are read from ../src/geometry.rs, so both
sides always have the same order.
"""

import pathlib
import re
import sys
import xml.etree.ElementTree as tree

HERE = pathlib.Path(__file__).resolve().parent
A = "{http://schemas.openxmlformats.org/drawingml/2006/main}"
source = (HERE / "../src/geometry.rs").read_text("utf-8")
OPS = [
    (name, int(count))
    for name, count in re.findall(r'\("([^"]+)", Op::\w+, (\d)\)', source)
]
BUILT_IN = re.findall(r'\("(\w+)", From::', source)
FILLS = ["norm", "none", "lighten", "lightenLess", "darken", "darkenLess"]


BUILT_IN_SLOTS = {n: i for i, n in enumerate(BUILT_IN)}


def number(v):
    out = bytearray()
    while v > 0x7F:
        out.append(v & 0x7F | 0x80)
        v >>= 7
    out.append(v)
    return bytes(out)


def text(s):
    return number(len(s)) + s.encode("ascii")


def value(s, slots):
    if s in slots:
        return number(slots[s] << 1 | 1)
    v = int(s)
    return number(abs(v) << 2 | (2 if v < 0 else 0))


def step(formula, slots):
    name, *args = formula.split()
    i = next(i for i, (n, _) in enumerate(OPS) if n == name)
    count = OPS[i][1]
    assert len(args) >= count, formula  # some state one more, which means nothing
    return bytes([i]) + b"".join(value(a, slots) for a in args[:count])


def items(shape, name):
    found = shape.find(A + name)
    return [] if found is None else list(found)


def listed(parts):
    return number(len(parts)) + b"".join(parts)


def pack(shape):
    slots = dict(BUILT_IN_SLOTS)
    adjusts = [g.get("name") for g in items(shape, "avLst")]
    out = listed([text(g.get("name")) + step(g.get("fmla"), BUILT_IN_SLOTS) for g in items(shape, "avLst")])
    for i, n in enumerate(adjusts):
        slots[n] = len(BUILT_IN) + i
    guides = []
    for g in items(shape, "gdLst"):
        guides.append(step(g.get("fmla"), slots))
        slots[g.get("name")] = len(BUILT_IN) + len(adjusts) + len(guides) - 1
    out += listed(guides)

    def point(e):
        return value(e.get("x"), slots) + value(e.get("y"), slots)

    def reach(h, names):
        ref, low, high = (h.get(n) for n in names)
        if ref is None:
            return number(0)
        return number(adjusts.index(ref) + 1) + value(low, slots) + value(high, slots)

    handles = []
    for h in items(shape, "ahLst"):
        polar = h.tag == A + "ahPolar"
        names = (
            [("gdRefR", "minR", "maxR"), ("gdRefAng", "minAng", "maxAng")]
            if polar
            else [("gdRefX", "minX", "maxX"), ("gdRefY", "minY", "maxY")]
        )
        ranges = b"".join(reach(h, n) for n in names)
        handles.append(bytes([polar]) + ranges + point(h.find(A + "pos")))
    out += listed(handles)
    out += listed(
        [value(c.get("ang"), slots) + point(c.find(A + "pos")) for c in items(shape, "cxnLst")]
    )
    rect = shape.find(A + "rect")
    if rect is None or rect.get("l") is None:
        out += bytes([0])
    else:
        out += bytes([1]) + b"".join(value(rect.get(s), slots) for s in "ltrb")

    paths = []
    for p in items(shape, "pathLst"):
        cmds = []
        for c in p:
            kind = c.tag.removeprefix(A)
            code = ["close", "moveTo", "lnTo", "arcTo", "quadBezTo", "cubicBezTo"].index(kind)
            if kind == "arcTo":
                args = b"".join(value(c.get(n), slots) for n in ("wR", "hR", "stAng", "swAng"))
            else:
                args = b"".join(point(q) for q in c)
                assert len(c) == [0, 1, 1, 0, 2, 3][code]
            cmds.append(bytes([code]) + args)
        paths.append(
            number(int(p.get("w", 0)))
            + number(int(p.get("h", 0)))
            + bytes([FILLS.index(p.get("fill", "norm")), p.get("stroke", "true") != "false"])
            + listed(cmds)
        )
    return out + listed(paths)


for source, name in zip(sys.argv[1:], ("presets.bin", "warps.bin")):
    shapes = {s.tag: pack(s) for s in tree.parse(source).getroot()}
    packed = b"".join(text(n) + number(len(shapes[n])) + shapes[n] for n in sorted(shapes))
    (HERE / name).write_bytes(packed)
    print(name, len(shapes), "shapes,", len(packed), "bytes")
