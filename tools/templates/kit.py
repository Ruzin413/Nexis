"""What the designs in this folder are drawn with: shapes, texts, icons, tables
and charts as the markup of PowerPoint, and the package around them.

Lengths are pixels of a slide of 1280 x 720 (96 to an inch), text sizes points.
A color is a name of the theme, so that everything follows the variants:
"accent1", "accent1~80" (80 % lighter), "accent1!25" (25 % darker),
"accent1@30" (30 % opaque). Only what Nexis draws like PowerPoint is offered:
no patterns, no glow, no capitals by formatting.
"""

import io
import math
import re
import zipfile
from pathlib import Path
from xml.sax.saxutils import escape, quoteattr

ROOT = Path(__file__).resolve().parents[2]
PX = 9525
NS = (
    'xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" '
    'xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" '
    'xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"'
)
DECL = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n'
REL = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/"
CT = "application/vnd.openxmlformats-officedocument."
SLOTS = ["dk1", "lt1", "dk2", "lt2", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6", "hlink", "folHlink"]
# How recipes call them.
CALLED = dict(back="bg1", back2="bg2", text="tx1", text2="tx2")
MAPPED = dict(tx1="dk1", bg1="lt1", tx2="dk2", bg2="lt2")


def emu(v):
    return round(v * PX)


# --------------------------------------------------------------------- colors

SPEC = re.compile(r"([a-z]+\d?)(?:~(\d+))?(?:!(\d+))?(?:@(\d+))?")


def taken_apart(spec):
    m = SPEC.fullmatch(spec)
    assert m, f"not a color: {spec}"
    name, light, dark, alpha = m.groups()
    name = CALLED.get(name, name)
    assert name in SLOTS or name in MAPPED, f"not a color: {spec}"
    return name, int(light or 0), int(dark or 0), int(alpha or 100)


def clr(spec):
    name, light, dark, alpha = taken_apart(spec)
    mods = ""
    if light:
        mods += f'<a:lumMod val="{(100 - light) * 1000}"/><a:lumOff val="{light * 1000}"/>'
    if dark:
        mods += f'<a:lumMod val="{(100 - dark) * 1000}"/>'
    if alpha < 100:
        mods += f'<a:alpha val="{alpha * 1000}"/>'
    return f'<a:schemeClr val="{name}">{mods}</a:schemeClr>' if mods else f'<a:schemeClr val="{name}"/>'


def rgb_of(spec, colors, under="bg1"):
    """0..1 each, as shown on `under`."""
    import colorsys

    name, light, dark, alpha = taken_apart(spec)
    h = colors[SLOTS.index(MAPPED.get(name, name))]
    rgb = [int(h[i : i + 2], 16) / 255 for i in (0, 2, 4)]
    hue, lum, sat = colorsys.rgb_to_hls(*rgb)
    if light:
        lum = lum * (100 - light) / 100 + light / 100
    if dark:
        lum = lum * (100 - dark) / 100
    rgb = colorsys.hls_to_rgb(hue, min(1, lum), sat)
    if alpha < 100:
        below = rgb_of(under, colors) if under != spec else rgb
        rgb = [a * alpha / 100 + b * (1 - alpha / 100) for a, b in zip(rgb, below)]
    return rgb


def contrast(a, b):
    def light(rgb):
        p = [v / 12.92 if v <= 0.03928 else ((v + 0.055) / 1.055) ** 2.4 for v in rgb]
        return 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2] + 0.05

    a, b = light(a), light(b)
    return max(a, b) / min(a, b)


def fill_xml(fill):
    if fill is None:
        return "<a:noFill/>"
    if isinstance(fill, str):
        return f"<a:solidFill>{clr(fill)}</a:solidFill>"
    kind, stops = fill
    gs = "".join(f'<a:gs pos="{p * 1000}">{clr(c)}</a:gs>' for p, c in stops)
    if kind == "circle":
        way = '<a:path path="circle"><a:fillToRect l="50000" t="50000" r="50000" b="50000"/></a:path>'
    else:
        way = f'<a:lin ang="{kind * 60000}" scaled="0"/>'
    return f'<a:gradFill rotWithShape="1"><a:gsLst>{gs}</a:gsLst>{way}</a:gradFill>'


def line_xml(line):
    """(color, width, dash, start, end)"""
    if line is None:
        return "<a:ln><a:noFill/></a:ln>"
    color, width, dash, start, end = (*line, None, None, None)[:5]
    inner = fill_xml(color)
    if dash:
        inner += f'<a:prstDash val="{dash}"/>'
    inner += "<a:round/>"
    if start:
        inner += f'<a:headEnd type="{start}"/>'
    if end:
        inner += f'<a:tailEnd type="{end}"/>'
    return f'<a:ln w="{emu(width)}" cap="rnd">{inner}</a:ln>'


def shadow_xml(shadow):
    """(blur, distance, opacity, direction in degrees)"""
    if not shadow:
        return ""
    blur, dist, alpha, way = (*shadow, 90)[:4]
    return (
        f'<a:effectLst><a:outerShdw blurRad="{emu(blur)}" dist="{emu(dist)}" dir="{way * 60000}" algn="ctr" '
        f'rotWithShape="0"><a:srgbClr val="000000"><a:alpha val="{alpha * 1000}"/></a:srgbClr></a:outerShdw></a:effectLst>'
    )


# ----------------------------------------------------------------------- text


class Para:
    """A paragraph. In the text **bold** and __in the accent color__ are marked."""

    def __init__(self, text, sz=None, color=None, b=None, i=None, al=None, font=None, before=None, after=None,
                 line=None, lvl=0, bullet=None, spc=None, mark="accent1", field=None):
        self.__dict__.update(locals())
        del self.__dict__["self"]

    def __repr__(self):
        return self.text

    def xml(self, lang, plain=False):
        a = ""
        if self.lvl:
            a += f' lvl="{self.lvl}"'
        if self.al:
            a += f' algn="{self.al}"'
        inner = ""
        if self.line:
            inner += f'<a:lnSpc><a:spcPct val="{self.line * 1000}"/></a:lnSpc>'
        if self.before is not None:
            inner += f'<a:spcBef><a:spcPts val="{round(self.before * 100)}"/></a:spcBef>'
        if self.after is not None:
            inner += f'<a:spcAft><a:spcPts val="{round(self.after * 100)}"/></a:spcAft>'
        if self.bullet == "none":
            a += ' marL="0" indent="0"'
            inner += "<a:buNone/>"
        elif self.bullet:
            if self.sz:
                a += f' marL="{emu(self.sz * 1.45)}" indent="{-emu(self.sz * 1.45)}"'
            inner += f"<a:buClr>{clr(self.mark)}</a:buClr>"
            inner += '<a:buFont typeface="+mj-lt"/><a:buAutoNum type="arabicPeriod"/>' if self.bullet == "1" else (
                f'<a:buFont typeface="Arial"/><a:buChar char="{self.bullet}"/>'
            )
        out = f"<a:pPr{a}>{inner}</a:pPr>" if a or inner else ""
        for piece in re.split(r"(\*\*.+?\*\*|__.+?__|\v)", self.text):
            if not piece:
                continue
            if piece == "\v":
                out += f"<a:br>{self.props(lang)}</a:br>"
                continue
            bold = self.b
            color = self.color
            if piece.startswith("**"):
                piece, bold = piece[2:-2], True
            elif piece.startswith("__"):
                piece, color = piece[2:-2], self.mark
            tag, more = ("a:fld", f' id="{{B6F15528-21DE-4FAA-801E-634DDDAF4B2B}}" type="{self.field}"') if self.field else ("a:r", "")
            out += f"<{tag}{more}>{self.props(lang, bold, color)}<a:t>{escape(piece)}</a:t></{tag}>"
        if not self.text:
            out += self.props(lang, name="a:endParaRPr")
        return f"<a:p>{out}</a:p>"

    def props(self, lang, bold=None, color=None, name="a:rPr"):
        a = f' lang="{lang}"'
        if self.sz:
            a += f' sz="{round(self.sz * 100)}"'
        if bold is not None:
            a += f' b="{int(bold)}"'
        if self.i is not None:
            a += f' i="{int(self.i)}"'
        if self.spc:
            a += f' spc="{round(self.spc * 100)}"'
        a += ' dirty="0"' if name == "a:rPr" else ""
        inner = ""
        if color or self.color:
            inner += fill_xml(color or self.color)
        if self.font == "head":
            inner += '<a:latin typeface="+mj-lt"/><a:ea typeface="+mj-ea"/><a:cs typeface="+mj-cs"/>'
        return f"<{name}{a}>{inner}</{name}>" if inner else f"<{name}{a}/>"


def paras(text, **look):
    """Lines of a string, or Paras; "\\t" in front lowers the level."""
    if isinstance(text, Para):
        return [text]
    if isinstance(text, (list, tuple)):
        return [p for t in text for p in paras(t, **look)]
    out = []
    for t in text.split("\n"):
        level = len(t) - len(t.lstrip("\t"))
        out.append(Para(t.lstrip("\t"), lvl=level, **look))
    return out


# --------------------------------------------------------------------- shapes


class Draw:
    """Collects the shapes of one page."""

    def __init__(self, deck, on="bg1"):
        self.deck = deck
        self.items = []
        self.next = 2
        self.on = on
        self.frames = []
        # What was painted, back to front: (loops of points, fill).
        self.seen = []

    def id(self):
        self.next += 1
        return self.next - 1

    def add(self, xml):
        self.items.append(xml)

    def sp(self, x, y, w, h, geom, fill, line, rot=0, flip="", shadow=None, text=None, name="Shape", box=False,
           pad=(8, 5, 8, 5), anchor="ctr", wrap=True, descr="", outline=None, **look):
        turn = f' rot="{round(rot * 60000)}"' if rot else ""
        turn += ' flipH="1"' if "h" in flip else ""
        turn += ' flipV="1"' if "v" in flip else ""
        body = ""
        if text is not None:
            look.setdefault("sz", 16)
            look.setdefault("color", "tx1")
            look.setdefault("al", "l" if box else "ctr")
            ps = paras(text, **look)
            l, t, r, b = [emu(v) for v in pad]
            body = (
                f'<p:txBody><a:bodyPr wrap="{"square" if wrap else "none"}" lIns="{l}" tIns="{t}" rIns="{r}" bIns="{b}" '
                f'rtlCol="0" anchor="{anchor}"><a:noAutofit/></a:bodyPr><a:lstStyle/>'
                + "".join(p.xml(self.deck.lang) for p in ps)
                + "</p:txBody>"
            )
        if fill is not None and outline:
            c = (x + w / 2, y + h / 2)
            placed = [[turned((x + px, y + py), c, rot, flip, w, x, h, y) for px, py in loop] for loop in outline]
            self.seen.append((placed, fill, (x, y, w, h)))
        n = self.id()
        about = f" descr={quoteattr(descr)}" if descr else ""
        self.add(
            f'<p:sp><p:nvSpPr><p:cNvPr id="{n}" name={quoteattr(f"{name} {n}")}{about}/><p:cNvSpPr{" txBox=" + chr(34) + "1" + chr(34) if box else ""}/>'
            f'<p:nvPr/></p:nvSpPr><p:spPr><a:xfrm{turn}><a:off x="{emu(x)}" y="{emu(y)}"/><a:ext cx="{emu(w)}" cy="{emu(h)}"/></a:xfrm>'
            f"{geom}{fill_xml(fill)}{line_xml(line)}{shadow_xml(shadow)}</p:spPr>{body}</p:sp>"
        )

    def shape(self, kind, x, y, w, h, fill="accent1", line=None, adj=(), **more):
        names = ["adj"] if len(adj) == 1 else [f"adj{i + 1}" for i in range(len(adj))]
        av = "".join(f'<a:gd name="{n}" fmla="val {round(v)}"/>' for n, v in zip(names, adj))
        more.setdefault("name", kind)
        more.setdefault("outline", [box_of(kind, w, h)])
        self.sp(x, y, w, h, f'<a:prstGeom prst="{kind}"><a:avLst>{av}</a:avLst></a:prstGeom>', fill, line, **more)

    def rect(self, x, y, w, h, fill="accent1", line=None, **more):
        more.setdefault("name", "Rectangle")
        self.shape("rect", x, y, w, h, fill, line, **more)

    def round(self, x, y, w, h, r=12, fill="accent1", line=None, **more):
        more.setdefault("name", "Rounded Rectangle")
        self.shape("roundRect", x, y, w, h, fill, line, adj=(min(50000, r / min(w, h) * 100000),), **more)

    def dot(self, cx, cy, r, fill="accent1", line=None, **more):
        more.setdefault("name", "Circle")
        self.shape("ellipse", cx - r, cy - r, 2 * r, 2 * r, fill, line, **more)

    def line(self, x1, y1, x2, y2, color="tx1", width=1, dash=None, start=None, end=None):
        flip = ("h" if x2 < x1 else "") + ("v" if y2 < y1 else "")
        f = "".join(f' flip{c.upper()}="1"' for c in flip)
        n = self.id()
        self.add(
            f'<p:cxnSp><p:nvCxnSpPr><p:cNvPr id="{n}" name="Line {n}"/><p:cNvCxnSpPr/><p:nvPr/></p:nvCxnSpPr><p:spPr>'
            f'<a:xfrm{f}><a:off x="{emu(min(x1, x2))}" y="{emu(min(y1, y2))}"/><a:ext cx="{emu(abs(x2 - x1))}" cy="{emu(abs(y2 - y1))}"/></a:xfrm>'
            f'<a:prstGeom prst="line"><a:avLst/></a:prstGeom>{line_xml((color, width, dash, start, end))}</p:spPr></p:cxnSp>'
        )

    def path(self, x, y, w, h, d, fill="accent1", line=None, unit=1.0, name="Freeform", **more):
        """`d` is SVG with capital letters M L C Q Z, in pixels of the box
        (`unit` of them in one of the box)."""
        out, k = "", 100 / unit
        for m in re.finditer(r"([MLCQZ])([^MLCQZ]*)", d):
            v = [round(float(n) * k) for n in re.findall(r"-?\d*\.?\d+(?:e-?\d+)?", m[2])]
            pts = [f'<a:pt x="{a}" y="{b}"/>' for a, b in zip(v[::2], v[1::2])]
            tag, step = dict(M=("moveTo", 1), L=("lnTo", 1), C=("cubicBezTo", 3), Q=("quadBezTo", 2), Z=("close", 0))[m[1]]
            if not step:
                out += "<a:close/>"
            for i in range(0, len(pts), step or 1):
                out += f'<a:{tag}>{"".join(pts[i : i + step])}</a:{tag}>'
        none = ' fill="none"' if fill is None else ""
        geom = (
            f'<a:custGeom><a:avLst/><a:gdLst/><a:ahLst/><a:cxnLst/><a:rect l="0" t="0" r="r" b="b"/><a:pathLst>'
            f'<a:path w="{round(w * 100)}" h="{round(h * 100)}"{none}>{out}</a:path></a:pathLst></a:custGeom>'
        )
        self.sp(x, y, w, h, geom, fill, line, name=name, outline=flat(d), **more)

    def icon(self, name, cx, cy, size, color="accent1", weight=2.0):
        lines, fills = icon(name)
        k = size / 24
        d = "".join(c + " ".join(f"{v * k:.2f}" for v in p) for c, p in lines)
        x, y = cx - size / 2, cy - size / 2
        if d:
            self.path(x, y, size, size, d, None, (color, weight * k), name=f"Icon {name}", descr=name.replace("-", " "))
        if fills:
            d = "".join(c + " ".join(f"{v * k:.2f}" for v in p) for c, p in fills)
            self.path(x, y, size, size, d, color, None, name=f"Icon {name}")

    def text(self, x, y, w, h, text, sz=16, color="tx1", al="l", anchor="t", pad=(0, 0, 0, 0), rot=0, name="Text", **more):
        self.sp(x, y, w, h, '<a:prstGeom prst="rect"><a:avLst/></a:prstGeom>', None, None, rot=rot, text=text, sz=sz,
                color=color, al=al, anchor=anchor, pad=pad, box=True, name=name, **more)

    def group(self, name, draw, rot=0):
        """What `draw()` adds becomes one object."""
        n, before = self.id(), self.items
        self.items = []
        draw()
        inner, self.items = "".join(self.items), before
        # The box around what is inside, turned shapes as if they were not.
        at = [tuple(map(int, m)) for m in re.findall(r'<a:off x="(-?\d+)" y="(-?\d+)"/><a:ext cx="(\d+)" cy="(\d+)"/>', inner)]
        x, y = min(a[0] for a in at), min(a[1] for a in at)
        w, h = max(a[0] + a[2] for a in at) - x, max(a[1] + a[3] for a in at) - y
        self.add(
            f'<p:grpSp><p:nvGrpSpPr><p:cNvPr id="{n}" name={quoteattr(name)}/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm{f' rot="{round(rot * 60000)}"' if rot else ""}>'
            f'<a:off x="{x}" y="{y}"/><a:ext cx="{w}" cy="{h}"/><a:chOff x="{x}" y="{y}"/><a:chExt cx="{w}" cy="{h}"/></a:xfrm></p:grpSpPr>{inner}</p:grpSp>'
        )

    def table(self, x, y, widths, rows, height=36, sz=14, style="{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}", al=(), last=False,
              first=False, bands=True, pad=10):
        n = self.id()
        thin = style == "{9D7B26C5-4107-4FEC-AEDC-1716B250A1EF}"
        bands = bands and not thin
        grid = "".join(f'<a:gridCol w="{emu(w)}"/>' for w in widths)
        body = ""
        for r in rows:
            cells = ""
            for i, t in enumerate(r):
                rule = f'<a:lnB w="9525"><a:solidFill>{clr("tx1@22")}</a:solidFill></a:lnB>' if thin and r is not rows[0] and r is not rows[-1] else ""
                a = al[i] if i < len(al) else "l"
                ps = "".join(Para(line, sz=sz, al=a).xml(self.deck.lang) for line in t.split("\n"))
                cells += (
                    f"<a:tc><a:txBody><a:bodyPr/><a:lstStyle/>{ps}</a:txBody>"
                    f'<a:tcPr marL="{emu(pad * (3 if i and a == "l" and i <= len(al) and al[i - 1] == "r" else 1))}" marR="{emu(pad)}" marT="{emu(5)}" marB="{emu(5)}" anchor="ctr">{rule}</a:tcPr></a:tc>'
                )
            body += f'<a:tr h="{emu(height)}">{cells}</a:tr>'
        flags = 'firstRow="1"' + (' firstCol="1"' if first else "") + (' lastRow="1"' if last else "") + (' bandRow="1"' if bands else "")
        self.add(
            f'<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="{n}" name="Table {n}"/><p:cNvGraphicFramePr><a:graphicFrameLocks noGrp="1"/>'
            f'</p:cNvGraphicFramePr><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x="{emu(x)}" y="{emu(y)}"/><a:ext cx="{emu(sum(widths))}" cy="{emu(height * len(rows))}"/></p:xfrm>'
            f'<a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/table"><a:tbl><a:tblPr {flags}>'
            f"<a:tableStyleId>{style}</a:tableStyleId></a:tblPr><a:tblGrid>{grid}</a:tblGrid>{body}</a:tbl></a:graphicData></a:graphic></p:graphicFrame>"
        )

    def chart(self, x, y, w, h, kind, names, series, **more):
        """See `chart_xml`."""
        n = self.id()
        rid = self.deck.chart_part(chart_xml(kind, names, series, more_sets=[s for _, s in self.deck.sets], **more), names, series)
        self.add(
            f'<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="{n}" name="Chart {n}" descr="Chart"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>'
            f'<p:xfrm><a:off x="{emu(x)}" y="{emu(y)}"/><a:ext cx="{emu(w)}" cy="{emu(h)}"/></p:xfrm><a:graphic>'
            f'<a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:chart xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" r:id="@@{rid}@@"/>'
            f"</a:graphicData></a:graphic></p:graphicFrame>"
        )

    # Placeholders

    def place(self, kind, idx, x, y, w, h, prompt="", sz=None, color=None, al=None, anchor=None, b=None, i=None, font=None,
              pad=None, bullets=None, line=None, before=None, spc=None, sizes=None, rot=0, fill=None, name=None):
        """One of a master or a layout. `sizes` are those of the levels."""
        n = self.id()
        self.frames.append((kind, idx, (x, y, w, h)))
        names = dict(title="Title", ctrTitle="Title", subTitle="Subtitle", body="Text", pic="Picture", obj="Content",
                     sldNum="Slide Number", dt="Date", ftr="Footer", chart="Chart", tbl="Table")
        attrs = f' type="{kind}"' if kind != "obj" else ""
        attrs += f' idx="{idx}"' if idx else ""
        if kind in ("sldNum", "dt", "ftr"):
            attrs = f' type="{kind}" sz="quarter" idx="{idx}"'
        body = ""
        if anchor:
            body += f' anchor="{anchor}"'
        if pad is not None:
            for k, v in zip(("lIns", "tIns", "rIns", "bIns"), pad):
                body += f' {k}="{emu(v)}"'
        levels = ""
        count = 5 if (sizes or bullets is not None) and kind in ("body", "obj") else 1
        if any(v is not None for v in (sz, color, al, b, i, font, bullets, line, before, spc, sizes)):
            for lvl in range(count):
                size = (sizes[min(lvl, len(sizes) - 1)] if sizes else sz)
                pa = f' algn="{al}"' if al else ""
                inner = f'<a:lnSpc><a:spcPct val="{line * 1000}"/></a:lnSpc>' if line else ""
                inner += f'<a:spcBef><a:spcPts val="{round(before * 100)}"/></a:spcBef>' if before is not None else ""
                if bullets is False:
                    pa += f' marL="{emu(18 * lvl)}" indent="0"'
                    inner += "<a:buNone/>"
                r = f' sz="{round(size * 100)}"' if size else ""
                r += f' b="{int(b)}"' if b is not None else ""
                r += f' i="{int(i)}"' if i is not None else ""
                r += f' spc="{round(spc * 100)}"' if spc is not None else ""
                face = {"head": ("+mj-lt", "+mj-cs"), "body": ("+mn-lt", "+mn-cs")}.get(font)
                ri = fill_xml(color) if color else ""
                ri += f'<a:latin typeface="{face[0]}"/><a:cs typeface="{face[1]}"/>' if face else ""
                levels += f"<a:lvl{lvl + 1}pPr{pa}>{inner}<a:defRPr{r}>{ri}</a:defRPr></a:lvl{lvl + 1}pPr>"
        if kind == "sldNum":
            words = Para("‹#›", field="slidenum").xml(self.deck.lang)
        elif kind == "dt":
            words = Para("").xml(self.deck.lang)
        elif prompt:
            words = "".join(p.xml(self.deck.lang) for p in paras(prompt))
        else:
            words = "".join(p.xml(self.deck.lang) for p in paras(self.deck.prompts[kind]))
        fits = "<a:normAutofit/>" if kind not in ("sldNum", "dt", "ftr") else ""
        turn = f' rot="{round(rot * 60000)}"' if rot else ""
        painted = fill_xml(fill) if fill else ""
        custom = ' hasCustomPrompt="1"' if prompt else ""
        self.add(
            f'<p:sp><p:nvSpPr><p:cNvPr id="{n}" name="{name or names[kind]} {"Placeholder " if kind not in ("title", "ctrTitle", "subTitle") else ""}{n - 1}"/><p:cNvSpPr><a:spLocks noGrp="1"/></p:cNvSpPr>'
            f'<p:nvPr><p:ph{attrs}{custom}/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm{turn}><a:off x="{emu(x)}" y="{emu(y)}"/><a:ext cx="{emu(w)}" cy="{emu(h)}"/></a:xfrm>'
            f'<a:prstGeom prst="rect"><a:avLst/></a:prstGeom>{painted}</p:spPr><p:txBody><a:bodyPr{body}>{fits}</a:bodyPr><a:lstStyle>{levels}</a:lstStyle>{words}</p:txBody></p:sp>'
        )

    def tree(self):
        return (
            '<p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/>'
            '<a:chOff x="0" y="0"/><a:chExt cx="0" cy="0"/></a:xfrm></p:grpSpPr>' + "".join(self.items) + "</p:spTree>"
        )


# ------------------------------------------------------------ outlines, icons


def turned(p, c, rot, flip, w, x, h, y):
    if "h" in flip:
        p = (2 * x + w - p[0], p[1])
    if "v" in flip:
        p = (p[0], 2 * y + h - p[1])
    if not rot:
        return p
    a = math.radians(rot)
    dx, dy = p[0] - c[0], p[1] - c[1]
    return (c[0] + dx * math.cos(a) - dy * math.sin(a), c[1] + dx * math.sin(a) + dy * math.cos(a))


def box_of(kind, w, h):
    """Roughly what a preset shape covers."""
    if kind == "ellipse":
        return [(w / 2 + w / 2 * math.cos(i * math.pi / 12), h / 2 + h / 2 * math.sin(i * math.pi / 12)) for i in range(24)]
    if kind == "triangle":
        return [(w / 2, 0), (w, h), (0, h)]
    return [(0, 0), (w, 0), (w, h), (0, h)]


def flat(d):
    """The loops of a path as points."""
    loops = []
    for m in re.finditer(r"([MLCQZ])([^MLCQZ]*)", d):
        v = [float(n) for n in re.findall(r"-?\d*\.?\d+(?:e-?\d+)?", m[2])]
        p = list(zip(v[::2], v[1::2]))
        if m[1] == "M":
            loops.append(p[:1])
            p = p[1:]
        if m[1] in "ML":
            loops[-1] += p
        step = dict(C=3, Q=2).get(m[1], 0)
        for i in range(0, len(p), step) if step else []:
            a, q = loops[-1][-1], p[i : i + step]
            for k in range(1, 7):
                t = k / 6
                u = 1 - t
                parts = [(u * u * u, a), (3 * u * u * t, q[0]), (3 * u * t * t, q[1]), (t * t * t, q[-1])] if step == 3 else [(u * u, a), (2 * u * t, q[0]), (t * t, q[1])]
                loops[-1].append((sum(f * z[0] for f, z in parts), sum(f * z[1] for f, z in parts)))
    return loops


def inside(loops, px, py):
    """By the rule that a loop inside another one, drawn the other way, cuts
    a hole."""
    turns = 0
    for loop in loops:
        for (x1, y1), (x2, y2) in zip(loop, loop[1:] + loop[:1]):
            if (y1 <= py) != (y2 <= py) and px < x1 + (py - y1) / (y2 - y1) * (x2 - x1):
                turns += 1 if y2 > y1 else -1
    return turns != 0


def ring(cx, cy, r, back=False):
    """A circle as part of a path; `back` runs the other way and cuts a hole."""
    k = 0.5523 * r
    a = [(cx + r, cy), (cx + r, cy + k), (cx + k, cy + r), (cx, cy + r), (cx - k, cy + r), (cx - r, cy + k), (cx - r, cy),
         (cx - r, cy - k), (cx - k, cy - r), (cx, cy - r), (cx + k, cy - r), (cx + r, cy - k), (cx + r, cy)]
    if back:
        a = a[::-1]
    s = [f"{x:.2f} {y:.2f}" for x, y in a]
    return f"M{s[0]}C{' '.join(s[1:])}Z"


def polygon(points):
    return "M" + "L".join(f"{x:.2f} {y:.2f}" for x, y in points) + "Z"


def wave(w, h, top, depth, count, phase=0.0):
    """The area below a wave, `count` of them across."""
    step = w / (count * 2)
    x, up = -phase * step * 2, True
    d = f"M{x:.2f} {top:.2f}"
    while x < w:
        y = top + (-depth if up else depth)
        d += f"C{x + step * 0.36:.2f} {y:.2f} {x + step * 0.64:.2f} {y:.2f} {x + step:.2f} {top:.2f}"
        x, up = x + step, not up
    return d + f"L{x:.2f} {h:.2f}L{-phase * step * 2:.2f} {h:.2f}Z"


_ICONS = {}


def has_icon(name):
    icon("circle")
    return name in _ICONS


def icon(name):
    """Of the set Nexis has: strokes and fills in a square of 24."""
    if not _ICONS:
        data = (ROOT / "crates/shapes/data/icons.bin").read_bytes()
        at = 0

        def number():
            nonlocal at
            v = shift = 0
            while True:
                b = data[at]
                at += 1
                v |= (b & 0x7F) << shift
                shift += 7
                if b < 0x80:
                    return v

        def block():
            nonlocal at
            n = number()
            at += n
            return data[at - n : at]

        for _ in range(number()):
            block()
        for _ in range(number()):
            key = block().decode()
            block()
            block()
            _ICONS[key] = block()
    # One nobody knows is left out.
    data, at = _ICONS.get(name, b"\0\0"), 0

    def number():
        nonlocal at
        v = shift = 0
        while True:
            b = data[at]
            at += 1
            v |= (b & 0x7F) << shift
            shift += 7
            if b < 0x80:
                return v

    def signed():
        v = number()
        return -(v >> 1) if v & 1 else v >> 1

    def commands():
        nonlocal at
        x = y = 0
        start, out = (0, 0), []
        for _ in range(number()):
            kind = data[at]
            at += 1
            pts = []
            for _ in range({0: 1, 1: 1, 2: 3}.get(kind, 0)):
                x += signed()
                y += signed()
                pts += [x / 1000, y / 1000]
            if kind == 0:
                start = (x, y)
            if kind > 2:
                x, y = start
            out.append(("MLCZ"[min(kind, 3)], pts))
        return out

    return commands(), commands()


# --------------------------------------------------------------------- charts


def chart_xml(kind, names, series, colors=None, sz=12, legend=None, labels=False, fmt="General", gap=60, grid=True, axis=True,
              smooth=False, hole=62, many=False, text="tx1", top=None, more_sets=()):
    """kind: col, colstack, bar, line, area, pie, doughnut. `series` are
    (name, numbers); `many` gives every bar of the only series its color."""
    colors = colors or [f"accent{i}" for i in (1, 2, 3, 4, 5, 6)]
    round_ = kind in ("pie", "doughnut")

    def words(size, color=text, bold=0):
        return f'<c:txPr><a:bodyPr/><a:lstStyle/><a:p><a:pPr><a:defRPr sz="{round(size * 100)}" b="{bold}">{fill_xml(color)}</a:defRPr></a:pPr><a:endParaRPr lang="en-US"/></a:p></c:txPr>'

    def paint(c, stroke=False):
        if stroke:
            return f"<c:spPr>{line_xml((c, 3.5))}</c:spPr>"
        edge = line_xml(("bg1", 2)) if round_ else line_xml(None)
        return f"<c:spPr>{fill_xml(c)}{edge}</c:spPr>"

    def labels_xml(on, place=None, percent=False):
        if not on:
            return '<c:dLbls><c:showLegendKey val="0"/><c:showVal val="0"/><c:showCatName val="0"/><c:showSerName val="0"/><c:showPercent val="0"/><c:showBubbleSize val="0"/></c:dLbls>'
        where = f'<c:dLblPos val="{place}"/>' if place else ""
        inside = "bg1" if round_ or kind == "colstack" else text
        return (
            f'<c:dLbls><c:numFmt formatCode={quoteattr("0%" if percent else fmt)} sourceLinked="0"/><c:spPr><a:noFill/><a:ln><a:noFill/></a:ln></c:spPr>{words(sz, inside, 1)}{where}'
            f'<c:showLegendKey val="0"/><c:showVal val="{int(not percent)}"/><c:showCatName val="0"/><c:showSerName val="0"/><c:showPercent val="{int(percent)}"/><c:showBubbleSize val="0"/></c:dLbls>'
        )

    n = len(names)
    cats = "".join(f'<c:pt idx="{i}"><c:v>{escape(v)}</c:v></c:pt>' for i, v in enumerate(names))
    ser = ""
    for i, (name, values) in enumerate(series):
        col = chr(66 + i)
        c = colors[i % len(colors)]
        ser += (
            f'<c:ser><c:idx val="{i}"/><c:order val="{i}"/><c:tx><c:strRef><c:f>Sheet1!${col}$1</c:f><c:strCache><c:ptCount val="1"/>'
            f'<c:pt idx="0"><c:v>{escape(name)}</c:v></c:pt></c:strCache></c:strRef></c:tx>'
        )
        if not round_:
            ser += paint(c, kind == "line")
        if kind in ("col", "colstack", "bar"):
            ser += '<c:invertIfNegative val="0"/>'
        if kind == "line":
            ser += f'<c:marker><c:symbol val="circle"/><c:size val="8"/><c:spPr>{fill_xml("bg1")}{line_xml((c, 2.5))}</c:spPr></c:marker>'
        if round_ or many:
            for k in range(n):
                extra = '<c:invertIfNegative val="0"/>' if not round_ else ""
                ser += f'<c:dPt><c:idx val="{k}"/>{extra}<c:bubble3D val="0"/>{paint(colors[k % len(colors)])}</c:dPt>'
        if labels and round_:
            sets = more_sets
            each = ""
            for k in range(n):
                fill = colors[k % len(colors)]
                ink = max(("bg1", "tx1"), key=lambda v: min(contrast(rgb_of(v, s), rgb_of(fill, s)) for s in sets)) if sets else "bg1"
                spot = '<c:dLblPos val="inEnd"/>' if kind == "pie" else ""
                each += (f'<c:dLbl><c:idx val="{k}"/><c:numFmt formatCode="0%" sourceLinked="0"/><c:spPr><a:noFill/><a:ln><a:noFill/></a:ln></c:spPr>{words(sz, ink, 1)}{spot}<c:showLegendKey val="0"/><c:showVal val="0"/>'
                         '<c:showCatName val="0"/><c:showSerName val="0"/><c:showPercent val="1"/><c:showBubbleSize val="0"/></c:dLbl>')
            ser += labels_xml(True, {"pie": "inEnd"}.get(kind), True).replace("<c:dLbls>", "<c:dLbls>" + each)
        elif labels:
            place = {"col": "outEnd", "bar": "outEnd", "line": "t", "colstack": "ctr", "pie": "inEnd"}.get(kind)
            ser += labels_xml(True, place, round_)
        ser += f'<c:cat><c:strRef><c:f>Sheet1!$A$2:$A${n + 1}</c:f><c:strCache><c:ptCount val="{n}"/>{cats}</c:strCache></c:strRef></c:cat>'
        nums = "".join(f'<c:pt idx="{k}"><c:v>{v}</c:v></c:pt>' for k, v in enumerate(values))
        ser += f'<c:val><c:numRef><c:f>Sheet1!${col}$2:${col}${n + 1}</c:f><c:numCache><c:formatCode>General</c:formatCode><c:ptCount val="{n}"/>{nums}</c:numCache></c:numRef></c:val>'
        if kind == "line":
            ser += f'<c:smooth val="{int(smooth)}"/>'
        ser += "</c:ser>"
    ax = '<c:axId val="111111111"/><c:axId val="222222222"/>'
    if kind in ("col", "bar", "colstack"):
        way = "bar" if kind == "bar" else "col"
        grouping = "stacked" if kind == "colstack" else "clustered"
        lap = '<c:overlap val="100"/>' if kind == "colstack" else '<c:overlap val="-10"/>'
        plot = f'<c:barChart><c:barDir val="{way}"/><c:grouping val="{grouping}"/><c:varyColors val="0"/>{ser}{labels_xml(False)}<c:gapWidth val="{gap}"/>{lap}{ax}</c:barChart>'
    elif kind == "line":
        plot = f'<c:lineChart><c:grouping val="standard"/><c:varyColors val="0"/>{ser}{labels_xml(False)}<c:marker val="1"/>{ax}</c:lineChart>'
    elif kind == "area":
        plot = f'<c:areaChart><c:grouping val="standard"/><c:varyColors val="0"/>{ser}{labels_xml(False)}{ax}</c:areaChart>'
    elif kind == "pie":
        plot = f'<c:pieChart><c:varyColors val="1"/>{ser}{labels_xml(False)}<c:firstSliceAng val="0"/></c:pieChart>'
    else:
        plot = f'<c:doughnutChart><c:varyColors val="1"/>{ser}{labels_xml(False)}<c:firstSliceAng val="0"/><c:holeSize val="{hole}"/></c:doughnutChart>'
    if not round_:
        flat = kind == "bar"
        order = "maxMin" if flat else "minMax"
        rule = f'<c:majorGridlines><c:spPr>{line_xml((text + "@18", 1))}</c:spPr></c:majorGridlines>' if grid else ""
        most = f'<c:max val="{top}"/>' if top else ""
        plot += (
            f'<c:catAx><c:axId val="111111111"/><c:scaling><c:orientation val="{order}"/></c:scaling><c:delete val="0"/><c:axPos val="{"l" if flat else "b"}"/>'
            f'<c:numFmt formatCode="General" sourceLinked="0"/><c:majorTickMark val="none"/><c:minorTickMark val="none"/><c:tickLblPos val="low"/>'
            f'<c:spPr>{line_xml((text + "@50", 1))}</c:spPr>{words(sz)}<c:crossAx val="222222222"/><c:crosses val="autoZero"/><c:auto val="1"/><c:lblAlgn val="ctr"/><c:lblOffset val="100"/><c:noMultiLvlLbl val="0"/></c:catAx>'
            f'<c:valAx><c:axId val="222222222"/><c:scaling><c:orientation val="minMax"/>{most}<c:min val="0"/></c:scaling><c:delete val="{int(not axis)}"/><c:axPos val="{"t" if flat else "l"}"/>{rule}'
            f'<c:numFmt formatCode={quoteattr(fmt)} sourceLinked="0"/><c:majorTickMark val="none"/><c:minorTickMark val="none"/><c:tickLblPos val="nextTo"/><c:spPr><a:ln><a:noFill/></a:ln></c:spPr>{words(sz)}'
            f'<c:crossAx val="111111111"/><c:crosses val="autoZero"/><c:crossBetween val="{"midCat" if kind == "area" else "between"}"/></c:valAx>'
        )
    key = f'<c:legend><c:legendPos val="{legend}"/><c:overlay val="0"/>{words(sz)}</c:legend>' if legend else ""
    return (
        f'{DECL}<c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">'
        f'<c:date1904 val="0"/><c:roundedCorners val="0"/><c:chart><c:autoTitleDeleted val="1"/><c:plotArea><c:layout/>{plot}<c:spPr><a:noFill/></c:spPr></c:plotArea>{key}<c:plotVisOnly val="1"/><c:dispBlanksAs val="gap"/></c:chart>'
        f'<c:spPr><a:noFill/><a:ln><a:noFill/></a:ln></c:spPr><c:txPr><a:bodyPr/><a:lstStyle/><a:p><a:pPr><a:defRPr/></a:pPr><a:endParaRPr lang="en-US"/></a:p></c:txPr><c:externalData r:id="rId1"><c:autoUpdate val="0"/></c:externalData></c:chartSpace>'
    )


def workbook(names, series):
    """The smallest workbook Excel opens, behind the numbers of a chart."""
    rows = [["", *[s[0] for s in series]]] + [[n, *[s[1][i] for s in series]] for i, n in enumerate(names)]
    xml = ""
    for r, row in enumerate(rows, 1):
        cells = ""
        for c, v in enumerate(row):
            at = f"{chr(65 + c)}{r}"
            if isinstance(v, str):
                cells += f'<c r="{at}" t="inlineStr"><is><t>{escape(v)}</t></is></c>' if v else ""
            else:
                cells += f'<c r="{at}"><v>{v}</v></c>'
        xml += f'<row r="{r}">{cells}</row>'
    main = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
    return packed({
        "[Content_Types].xml": f'{DECL}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/>'
        f'<Override PartName="/xl/workbook.xml" ContentType="{CT}spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="{CT}spreadsheetml.worksheet+xml"/></Types>',
        "_rels/.rels": rels([("rId1", "officeDocument", "xl/workbook.xml")]),
        "xl/workbook.xml": f'{DECL}<workbook xmlns="{main}" xmlns:r="{REL[:-1]}"><sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/></sheets></workbook>',
        "xl/_rels/workbook.xml.rels": rels([("rId1", "worksheet", "worksheets/sheet1.xml")]),
        "xl/worksheets/sheet1.xml": f'{DECL}<worksheet xmlns="{main}"><sheetData>{xml}</sheetData></worksheet>',
    })


# -------------------------------------------------------------------- package


def rels(all_):
    inner = "".join(
        f'<Relationship Id="{i}" Type="{t if t.startswith("http") else REL + t}" Target="{to}"/>' for i, t, to in all_
    )
    return f'{DECL}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{inner}</Relationships>'


def packed(parts):
    """The same bytes every time: no dates but this one."""
    out = io.BytesIO()
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for name, data in parts.items():
            info = zipfile.ZipInfo(name, (2026, 1, 1, 0, 0, 0))
            info.compress_type = zipfile.ZIP_DEFLATED
            info.create_system = 0
            z.writestr(info, data if isinstance(data, bytes) else data.encode("utf-8"))
    return out.getvalue()


PROMPTS_EN = dict(
    title="Click to add a title", ctrTitle="Click to add a title", subTitle="Click to add a subtitle", body="Click to add text",
    obj="Click to add text\n\tSecond level\n\t\tThird level\n\t\t\tFourth level\n\t\t\t\tFifth level",
    pic="Click the icon to add a picture", ftr="", chart="Click the icon to add a chart", tbl="Click the icon to add a table",
)
PROMPTS_NE = dict(
    title="शीर्षक लेख्नुहोस्", ctrTitle="शीर्षक लेख्नुहोस्", subTitle="उपशीर्षक लेख्नुहोस्", body="यहाँ लेख्नुहोस्",
    obj="यहाँ लेख्नुहोस्\n\tदोस्रो तह\n\t\tतेस्रो तह\n\t\t\tचौथो तह\n\t\t\t\tपाँचौँ तह",
    pic="तस्बिर राख्नुहोस्", ftr="", chart="चार्ट राख्नुहोस्", tbl="तालिका राख्नुहोस्",
)


def polar(cx, cy, r, degrees):
    a = math.radians(degrees)
    return cx + r * math.cos(a), cy + r * math.sin(a)


class Pick:
    """Numbers that look like chance and are the same every time."""

    def __init__(self, seed):
        self.at = seed * 7919 + 1

    def number(self, below):
        self.at = (self.at * 1103515245 + 12345) & 0x7FFFFFFF
        return (self.at >> 12) % below

    def share(self):
        return self.number(1000) / 1000

    def one(self, of):
        return of[self.number(len(of))]
