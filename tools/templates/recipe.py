"""Makes a presentation from a recipe: plain data, one JSON file for each
design. See README.md for what a recipe may say.

A recipe that asks for nonsense still gives slides one can use: numbers are
brought into range, letters get a color that can be read on what is below them
in all color sets, and text is set smaller until it fits.
"""

import colorsys
import json
import math

from blocks import BLOCKS
from decor import DECOR, scenery
from kit import *  # noqa: F403
from xml.sax.saxutils import escape, quoteattr

from kit import CT, DECL, NS, PROMPTS_EN, PROMPTS_NE, REL, SLOTS, Draw, Para, clr, contrast, emu, fill_xml, inside, packed, paras, rels, rgb_of, taken_apart

# What a page has, unless the recipe says otherwise. Places are left, top,
# width, height on a slide of 1280 x 720. "mark" is where the title's mark is.
PAGES = {
    "title": dict(kind="title", name="Title Slide", title=dict(at=[90, 210, 760, 170], size=54, anchor="b"),
                  texts=[dict(at=[90, 396, 760, 90], size=22)]),
    "content": dict(kind="obj", name="Title and Content", title={}, texts=[dict(at=[80, 170, 1120, 460], kind="obj")], inner=True),
    "section": dict(kind="secHead", name="Section", title=dict(at=[90, 270, 800, 150], size=46, anchor="b"),
                    texts=[dict(at=[90, 434, 800, 80], size=20)]),
    "two": dict(kind="twoObj", name="Two Contents", title={}, texts=[dict(at=[80, 170, 540, 460], kind="obj"), dict(at=[660, 170, 540, 460], kind="obj")], inner=True),
    "picture": dict(kind="picTx", name="Picture with Text", title=dict(at=[700, 130, 500, 110], anchor="b"), texts=[dict(at=[700, 256, 500, 370], size=18)],
                    frames=[dict(at=[0, 0, 620, 720])]),
    "quote": dict(name="Quote", title=dict(at=[170, 170, 940, 250], size=42, anchor="b", align="ctr", line=100), texts=[dict(at=[170, 440, 940, 50], size=20, align="ctr", color="tx2")]),
    "only": dict(kind="titleOnly", name="Title Only", title={}, texts=[], inner=True),
    "closing": dict(name="Closing", title=dict(at=[90, 230, 760, 140], size=50, anchor="b"), texts=[dict(at=[90, 390, 760, 130], size=20)]),
    "blank": dict(kind="blank", name="Blank", texts=[]),
}
ORDER = ["title", "content", "section", "two", "picture", "quote", "only", "closing", "blank"]
INDEX = [1, 2, 13, 14, 15, 16, 17, 18, 19, 20]
FONTS = {  # width of the letters, height of a line
    "Segoe UI": (1.0, 1.33), "Segoe UI Light": (0.97, 1.33), "Segoe UI Semibold": (1.05, 1.33), "Segoe UI Black": (1.2, 1.33),
    "Georgia": (1.03, 1.14), "Verdana": (1.17, 1.22), "Arial": (1.0, 1.15), "Arial Black": (1.22, 1.41), "Bahnschrift": (1.0, 1.2),
    "Candara": (0.95, 1.22), "Ink Free": (1.02, 1.24), "Palatino Linotype": (1.0, 1.35), "Cambria": (0.98, 1.17), "Calibri": (0.92, 1.22),
    "Constantia": (0.98, 1.22), "Corbel": (0.94, 1.22), "Franklin Gothic Medium": (0.98, 1.13), "Trebuchet MS": (1.02, 1.16),
    "Nirmala UI": (1.0, 1.36), "Nirmala UI Semilight": (1.0, 1.36),
}


def hexed(rgb):
    return "".join(f"{round(max(0, min(1, v)) * 255):02X}" for v in rgb)


def rgb(h):
    return [int(h[i : i + 2], 16) / 255 for i in (0, 2, 4)]


def until(color, others, need):
    """`color`, lighter or darker until it stands out from all `others`."""
    def worst(c):
        return min(contrast(rgb(c), rgb(o)) for o in others)

    if worst(color) >= need:
        return color
    h, l, s = colorsys.rgb_to_hls(*rgb(color))
    best = color
    for way in (1, -1) if l > 0.5 else (-1, 1):
        at = l
        while 0 < at < 1:
            at = max(0, min(1, at + way * 0.01))
            c = hexed(colorsys.hls_to_rgb(h, at, s))
            if worst(c) >= need:
                return c
            if worst(c) > worst(best):
                best = c
    return best


def mix(a, b, share):
    return hexed([x + (y - x) * share for x, y in zip(rgb(a), rgb(b))])


def clean_sets(sets):
    """The 12 colors of a theme for each set, readable ones."""
    out = []
    for s in sets:
        back = s["back"]
        text = until(s["text"], [back], 7)
        back2 = s["back2"]
        for _ in range(20):
            if contrast(rgb(text), rgb(back2)) >= 6:
                break
            back2 = mix(back2, back, 0.2)
        text2 = until(s["text2"], [back, back2], 4.5)
        accents = (s["accents"] * 6)[:6]
        link = until(accents[0], [back, back2], 4.5)
        out.append([text, back, text2, back2, *accents, link, mix(link, text, 0.4)])
    # On each accent the same letters, dark or light, have to be readable in
    # all sets, for a shape names them once.
    for a in range(4, 10):
        first = out[0]
        t = 1 if contrast(rgb(first[a]), rgb(first[1])) >= 3 else 0
        for c in out:
            c[a] = until(c[a], [c[t]], 4.5)
    return out


# -------------------------------------------------------------- measured text


def wide(text, font, bold=False):
    """How wide it is, in sizes of the letters: a little more than it is."""
    w = 0.0
    for c in text:
        if "\u0900" <= c <= "\u097f":
            w += 0 if c in "\u0901\u0902\u0941\u0942\u0943\u0947\u0948\u094d\u093c" else 0.3 if c in "\u093e\u093f\u0940\u094b\u094c\u0964" else 0.66
        elif c in " iljtfrI.,:;'|!()[]-":
            w += 0.33
        elif c in "mwMW@%":
            w += 0.9
        elif c.isupper():
            w += 0.67
        else:
            w += 0.56
    return w * FONTS.get(font, (1.05, 1.3))[0] * (1.07 if bold else 1)


def lines_of(text, width, size, font, bold=False):
    """How many lines `text` takes in `width` pixels at `size` points."""
    room, n = width / (size * 4 / 3), 0
    for line in text.replace("\v", "\n").replace("**", "").replace("__", "").split("\n"):
        at, n = 0.0, n + 1
        for word in line.strip("\t").split(" "):
            w = wide(word, font, bold)
            if at and at + 0.33 + w > room:
                at, n = 0.0, n + 1
            at += w + (0.33 if at else 0)
            while at > room:
                at, n = at - room, n + 1
    return n


def tall(text, width, size, font, bold=False, line=1.0, gap=0):
    """Its height in pixels; `gap` points stand before every paragraph."""
    if not text:
        return 0
    high = FONTS.get(font, (1.05, 1.3))[1]
    if any("\u0900" <= c <= "\u097f" for c in text):
        high = max(high, 1.42)
    return (lines_of(text, width, size, font, bold) * size * high * line + gap * text.count("\n")) * 4 / 3


class Deck:
    def __init__(self, recipe):
        r = self.recipe = recipe
        self.name = r["name"]
        self.sets = [(s["name"], c) for s, c in zip(r["colors"], clean_sets(r["colors"]))]
        self.head, self.body = r["fonts"]["head"], r["fonts"]["body"]
        self.lang = "ne-NP" if r.get("language") == "ne" else "en-US"
        self.prompts = PROMPTS_NE if self.lang == "ne-NP" else PROMPTS_EN
        self.size = tuple(r.get("size", (1280, 720)))
        look = self.look = dict(title=32, text=20, align="l", title_color="tx1", mark="none", bullet="•", accent="accent1", many=True,
                                corner=10, line=0, fill="soft", shadow=0, icon="circle", steps="path", table="lines", number=[1120, 660, 80, 28], bold=False,
                                spacing=1.0, frame={}) | r.get("look", {})
        look["title"] = max(20, min(54, look["title"]))
        look["text"] = max(14, min(28, look["text"]))
        look["corner"] = max(0, min(40, look["corner"]))
        look["line"] = max(0, min(6, look["line"]))
        t = look["text"]
        self.title, self.sizes = look["title"], (t, t - 2, t - 4, max(12, t - 6), max(12, t - 6))
        self.bullet, self.bullet_color, self.title_color = look["bullet"], look["accent"], look["title_color"]
        self.title_line, self.body_line, self.before = 90, round(100 * look["spacing"]), t * 0.5
        self.title_bold = look["bold"] or None
        self.shadow = (16, 4, 20)
        self.background = r.get("back", {}).get("*", "bg1")
        self.charts, self.layouts, self.slides, self.notes = [], [], [], []
        self.pages = {}
        self.master = Draw(self)
        for name in [n for n in ORDER if n not in r.get("without", [])] + [n for n in r.get("pages", {}) if n not in PAGES]:
            self.lay_out(name)
        self.fill_master()
        for s in r["slides"]:
            self.make_slide(s)

    # Colors

    def below(self, d, x, y, w, h):
        """For each color set, the colors painted below this place."""
        found = [set() for _ in self.sets]
        for i in range(10):
            for k in range(5):
                px, py = x + w * (i + 0.5) / 10, y + h * (k + 0.5) / 5
                over = [f for loops, f, (a, b, c, e) in d.seen if a - 60 <= px <= a + c + 60 and b - 60 <= py <= b + e + 60 and inside(loops, px, py) for f in [self.at(f, (a, b, c, e), px, py)]]
                for n, (_, colors) in enumerate(self.sets):
                    c = rgb_of(self.at(d.on, (0, 0, *self.size), px, py), colors)
                    for f in over:
                        alpha = taken_apart(f)[3] / 100 if isinstance(f, str) else f[1]
                        top = rgb_of(f.split("@")[0], colors) if isinstance(f, str) else f[0](colors)
                        c = [p * alpha + q * (1 - alpha) for p, q in zip(top, c)]
                    found[n].add(tuple(round(v, 2) for v in c))
        return found

    @staticmethod
    def at(fill, box, px, py):
        """The color of a fill at a point; of a gradient its nearest stop."""
        if isinstance(fill, str):
            return fill
        kind, stops = fill
        x, y, w, h = box
        if kind == "circle":
            t = math.hypot(px - x - w / 2, py - y - h / 2) / (math.hypot(w, h) / 2)
        else:
            c, s = math.cos(math.radians(kind)), math.sin(math.radians(kind))
            half = (abs(w * c) + abs(h * s)) / 2
            t = ((px - x - w / 2) * c + (py - y - h / 2) * s) / (2 * half) + 0.5
        return min(stops, key=lambda s: abs(s[0] / 100 - t))[1]

    def ink(self, d, wanted, x, y, w, h, size, bold=False, panel=False):
        """`wanted` or another color of the theme that can be read here."""
        need = 3.0 if size >= 24 or (size >= 18.5 and bold) else 4.5
        below = self.below(d, x, y, w, h)

        def worst(c):
            return min(contrast(rgb_of(c, colors), b) for (_, colors), all_ in zip(self.sets, below) for b in all_)

        rated = [(worst(c), c) for c in (wanted, "tx1", "bg1", "tx2", "bg2")]
        for got, c in rated:
            if got >= need:
                return c
        got, c = max(rated, key=lambda r: r[0])
        if panel and got < min(need, 3.0):
            d.round(x - 16, y - 10, w + 32, h + 20, self.look["corner"], "bg1@88", name="Behind the text")
            return "tx1"
        return c

    # Pages

    def page(self, name):
        base = PAGES.get(name, dict(title={}, texts=[]))
        mine = self.recipe.get("pages", {}).get(name, {})
        p = dict(base) | mine
        size = self.look["title"]
        head = self.recipe.get("pages", {}).get("*", {}).get("title", {})
        if p.get("title") is not None:
            p["title"] = dict(at=[80, 56, 1120, 90], size=size, anchor="ctr", align=self.look["align"]) | (head if base.get("inner") or name not in PAGES else {}) | (base.get("title") or {}) | (mine.get("title") or {})
        inner = self.recipe.get("pages", {}).get("*", {}).get("area")
        texts = p.get("texts", [])
        if "texts" in mine:
            old = base.get("texts", [])
            texts = [(old[i] if i < len(old) else {}) | t for i, t in enumerate(mine["texts"])]
        elif inner and base.get("inner"):
            x, y, w, h = inner
            n = len(texts)
            texts = [t | dict(at=[x + i * (w + 40) / n, y, (w + 40) / n - 40, h]) for i, t in enumerate(texts)]
        p["texts"] = [dict(kind="body", align="l", anchor="t", color="tx1", size=self.look["text"]) | t for t in texts]
        p["area"] = p.get("area") or inner or [80, 170, 1120, 460]
        return p

    def decorate(self, d, name):
        inner = name not in ("title", "section", "closing", "quote")
        for item in self.recipe.get("decor", []):
            on = item.get("on", ["*"])
            if name in on or "*" in on and name not in item.get("not", []) or (inner and "inside" in on and name not in item.get("not", [])):
                DECOR[item["kind"]](d, item)

    def lay_out(self, name):
        p = self.page(name)
        back = self.recipe.get("back", {}).get(name)
        d = Draw(self, self.filled(back or self.background))
        d.name, d.kind, d.background, d.key, d.page = p.get("name", name), p.get("kind"), self.filled(back), name, p
        self.layouts.append(d)
        self.decorate(d, name)
        for i, f in enumerate(p.get("frames", [])):
            x, y, w, h = f["at"]
            look = dict(border=0, color="bg1", bottom=0, shadow=False, turn=0, tape=None) | self.look["frame"] | f
            if look["border"]:
                b = look["border"]
                d.rect(x - b, y - b, w + 2 * b, h + 2 * b + look["bottom"], "bg2" if look["color"] == "white" else look["color"], None, rot=look["turn"], shadow=(18, 5, 28) if look["shadow"] else None, name="Frame")
            # Turned about the middle of the frame, not of the picture.
            a = math.radians(look["turn"])
            off = look["bottom"] / 2
            dx, dy = off * math.sin(a), off - off * math.cos(a)
            x, y = x + dx, y + dy
            scenery(d, x, y, w, h, kind=f.get("scene", i), rot=look["turn"], **f.get("colors", {}))
            if look["tape"]:
                d.rect(x + w / 2 - 55, y - look["border"] - 16, 110, 32, look["tape"], None, rot=look["turn"] + (-4 if i % 2 else 3), name="Tape")
            d.place("pic", 21 + i, x, y, w, h, sz=16, rot=look["turn"], color=self.ink(d, "tx1", x + w * 0.2, y + 8, w * 0.6, 40, 16))
        t = p.get("title")
        if t is not None and p.get("kind") != "blank":
            x, y, w, h = t["at"]
            if p.get("inner") and self.look["mark"] != "none":
                self.mark(d, x, y, w, h, t)
            color = self.ink(d, t.get("color", self.title_color), x, y, w, h, t["size"], panel=True)
            d.place("ctrTitle" if name == "title" else "title", 0, x, y, w, h, sz=t["size"] if t["size"] != self.title else None, color=color if color != self.title_color else None,
                    al=t["align"] if t["align"] != self.look["align"] else None, anchor=t["anchor"], b=t.get("bold"), i=t.get("italic"), line=t.get("line"), pad=(0, 5, 0, 5), prompt=t.get("prompt", ""))
            t["ink"] = color
        for i, t in enumerate(p["texts"]):
            x, y, w, h = t["at"]
            color = self.ink(d, t["color"], x, y, w, h, t["size"], t.get("bold"), panel=True)
            obj = t["kind"] == "obj"
            k = t["size"] / self.look["text"]
            d.place("subTitle" if name == "title" and i == 0 else t["kind"], INDEX[i], x, y, w, h, al=t["align"] if t["align"] != "l" else None, anchor=t["anchor"],
                    color=color if color != "tx1" or not obj else None, sizes=None if obj and k == 1 else [s * k for s in self.sizes], bullets=None if obj or t.get("bullets") else False,
                    font=t.get("font"), i=t.get("italic"), b=t.get("bold"), before=t.get("before"), pad=(0, 5, 0, 5), prompt=t.get("prompt", ""))
            t["ink"] = color
        if name not in ("title", "closing", "section") and p.get("number", True):
            self.small(d)

    def small(self, d):
        """Date, footer and number."""
        x, y, w, h = self.look["number"]
        if self.size != (1280, 720):
            x, y = self.size[0] - 160, self.size[1] - 56
        c = self.ink(d, "tx1@70", x, y, w, h, 11)
        d.place("dt", 10, 80, y, 200, h, sz=11, color=c, anchor="ctr", pad=(0, 2, 0, 2))
        d.place("ftr", 11, 320, y, 640, h, sz=11, color=c, al="ctr", anchor="ctr")
        d.place("sldNum", 12, x, y, w, h, sz=11, color=c, al="r", anchor="ctr", pad=(0, 2, 0, 2))

    def mark(self, d, x, y, w, h, t):
        a, k = self.look["accent"], self.look["mark"]
        if k == "bar":
            d.rect(x if t["align"] == "l" else x + w / 2 - 32, y + h + 2, 64, 5, a, name="Mark")
        elif k == "side":
            d.rect(x - 22, y + 10, 6, h - 20, a, name="Mark")
        elif k == "rule":
            d.line(x, y + h + 4, x + w, y + h + 4, "tx1@30", 1)

    def fill_master(self):
        p = self.page("content")
        self.master.place("title", 0, *p["title"]["at"], anchor=p["title"]["anchor"], pad=(0, 5, 0, 5))
        self.master.place("body", 1, *p["texts"][0]["at"], pad=(0, 5, 0, 5), prompt=self.prompts["obj"])
        self.master.items[-1] = self.master.items[-1].replace(' hasCustomPrompt="1"', "")
        x, y, w, h = self.look["number"] if self.size == (1280, 720) else (self.size[0] - 160, self.size[1] - 56, 80, 28)
        self.master.place("dt", 2, 80, y, 200, h, sz=11, anchor="ctr")
        self.master.place("ftr", 3, 320, y, 640, h, sz=11, al="ctr", anchor="ctr")
        self.master.place("sldNum", 4, x, y, w, h, sz=11, al="r", anchor="ctr")

    @staticmethod
    def filled(f):
        return tuple([f[0], [tuple(s) for s in f[1]]]) if isinstance(f, list) else f

    # Slides

    def make_slide(self, s):
        page = s["page"]
        show = s.get("show")
        if show and page == "content":
            page = "two" if s.get("text") else "only"
        at = next(i for i, l in enumerate(self.layouts) if l.key == page)
        l = self.layouts[at]
        d = Draw(self, l.on)
        d.layout, d.seen = at, list(l.seen)
        p = l.page
        texts = s.get("texts") or ([s["text"]] if s.get("text") else [])
        self.slides.append(d)
        if p.get("title") is not None and s.get("title"):
            t = p["title"]
            size = self.fits(s["title"], t["at"], t["size"], 18, self.head, t.get("bold") or self.look["bold"], 0.9)
            self.write_in(d, "ctrTitle" if page == "title" else "title", 0, s["title"], size if size < t["size"] else None, "Title")
        flip = s.get("side") == "left"
        for i, text in enumerate(texts):
            t = p["texts"][i]
            size = self.fits(text, t["at"], t["size"], 11, self.head if t.get("font") == "head" else self.body, t.get("bold"), self.look["spacing"], 0 if t["kind"] == "body" and "\n" not in text else self.before)
            self.write_in(d, "subTitle" if page == "title" and i == 0 else t["kind"], INDEX[i], text, size if size < t["size"] else None, "Text")
        for i in range(len(p.get("frames", []))):
            self.write_in(d, "pic", 21 + i, None, None, "Picture Placeholder")
        if show:
            x, y, w, h = p["texts"][1]["at"] if page == "two" else show.get("at") or p["area"]
            BLOCKS[show["kind"]](self, d, show, x, y, w, h)
        if any(f[0] == "sldNum" for f in l.frames):
            self.write_in(d, "sldNum", 12, Para(str(len(self.slides)), field="slidenum"), None, "Slide Number Placeholder")

    def fits(self, text, at, size, least, font, bold=False, line=1.0, gap=0):
        """The size, or a smaller one at which the text stays in its box."""
        _, _, w, h = at
        while size > least and tall(text, w - 24, size, font, bold, line, gap * size / self.look["text"]) > h - 10:
            size -= 1
        return size

    def write_in(self, d, kind, idx, text, size, label):
        n = d.id()
        attrs = (f' type="{kind}"' if kind != "obj" else "") + (f' idx="{idx}"' if idx else "")
        if kind == "sldNum":
            attrs = f' type="sldNum" sz="quarter" idx="{idx}"'
        if text is None:
            body = f'<a:p><a:endParaRPr lang="{self.lang}"/></a:p>'
        else:
            body = "".join(p.xml(self.lang) for p in paras(text, sz=size) if True) if not isinstance(text, Para) else text.xml(self.lang)
        d.add(
            f'<p:sp><p:nvSpPr><p:cNvPr id="{n}" name="{label} {n - 1}"/><p:cNvSpPr><a:spLocks noGrp="1"/></p:cNvSpPr><p:nvPr><p:ph{attrs}/></p:nvPr></p:nvSpPr>'
            f"<p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/>{body}</p:txBody></p:sp>"
        )

    def chart_part(self, xml, names, series):
        self.charts.append((xml, workbook(names, series)))  # noqa: F405
        return len(self.charts)

    # Writing

    def theme_xml(self, colors):
        def one(slot, v):
            return f'<a:{slot}><a:srgbClr val="{v}"/></a:{slot}>'

        def font(tag, name):
            cs = "Nirmala UI"
            return f'<a:{tag}><a:latin typeface="{name}"/><a:ea typeface=""/><a:cs typeface="{cs}"/><a:font script="Deva" typeface="{cs}"/></a:{tag}>'

        ph = '<a:schemeClr val="phClr"/>'
        lines = "".join(
            f'<a:ln w="{w}" cap="flat" cmpd="sng" algn="ctr"><a:solidFill>{ph}</a:solidFill><a:prstDash val="solid"/><a:round/></a:ln>' for w in (9525, 19050, 28575)
        )
        blur, dist, alpha = self.shadow
        cast = lambda k: f'<a:effectStyle><a:effectLst><a:outerShdw blurRad="{emu(blur * k)}" dist="{emu(dist * k)}" dir="5400000" algn="ctr" rotWithShape="0"><a:srgbClr val="000000"><a:alpha val="{alpha * 1000}"/></a:srgbClr></a:outerShdw></a:effectLst></a:effectStyle>'
        down = f'<a:gradFill rotWithShape="1"><a:gsLst><a:gs pos="0">{ph}</a:gs><a:gs pos="100000"><a:schemeClr val="phClr"><a:shade val="82000"/></a:schemeClr></a:gs></a:gsLst><a:lin ang="5400000" scaled="0"/></a:gradFill>'
        return (
            f'{DECL}<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name={quoteattr(self.name)}><a:themeElements>'
            f'<a:clrScheme name={quoteattr(self.sets[0][0])}>{"".join(one(s, v) for s, v in zip(SLOTS, colors))}</a:clrScheme>'
            f'<a:fontScheme name={quoteattr(self.name)}>{font("majorFont", self.head)}{font("minorFont", self.body)}</a:fontScheme>'
            f'<a:fmtScheme name={quoteattr(self.name)}><a:fillStyleLst><a:solidFill>{ph}</a:solidFill><a:solidFill>{ph}</a:solidFill>{down}</a:fillStyleLst><a:lnStyleLst>{lines}</a:lnStyleLst>'
            f"<a:effectStyleLst><a:effectStyle><a:effectLst/></a:effectStyle>{cast(0.5)}{cast(1)}</a:effectStyleLst>"
            f"<a:bgFillStyleLst><a:solidFill>{ph}</a:solidFill><a:solidFill>{ph}</a:solidFill>{down}</a:bgFillStyleLst></a:fmtScheme></a:themeElements></a:theme>"
        )

    def styles_xml(self):
        def run(sz, color, face, bold=None):
            b = f' b="{int(bold)}"' if bold is not None else ""
            return f'<a:defRPr sz="{round(sz * 100)}"{b} kern="1200">{fill_xml(color)}<a:latin typeface="+{face}-lt"/><a:ea typeface="+{face}-ea"/><a:cs typeface="+{face}-cs"/></a:defRPr>'

        title = (
            f'<p:titleStyle><a:lvl1pPr algn="{self.look["align"]}" defTabSz="914400" rtl="0" eaLnBrk="1" latinLnBrk="0" hangingPunct="1"><a:lnSpc><a:spcPct val="{self.title_line * 1000}"/></a:lnSpc><a:spcBef><a:spcPct val="0"/></a:spcBef><a:buNone/>'
            f"{run(self.title, self.title_color, 'mj', self.title_bold)}</a:lvl1pPr></p:titleStyle>"
        )
        levels = ""
        for i in range(9):
            sz = self.sizes[min(i, 4)]
            hang = emu(sz * 1.25)
            left = emu(sum(self.sizes[min(k, 4)] * 1.25 for k in range(i + 1)))
            levels += (
                f'<a:lvl{i + 1}pPr marL="{left}" indent="{-hang}" algn="l" defTabSz="914400" rtl="0" eaLnBrk="1" latinLnBrk="0" hangingPunct="1"><a:lnSpc><a:spcPct val="{self.body_line * 1000}"/></a:lnSpc>'
                f'<a:spcBef><a:spcPts val="{round((self.before if i == 0 else self.before * 0.5) * 100)}"/></a:spcBef><a:buClr>{clr(self.bullet_color)}</a:buClr><a:buFont typeface="Arial"/><a:buChar char="{self.bullet}"/>{run(sz, "tx1", "mn")}</a:lvl{i + 1}pPr>'
            )
        other = "".join(f'<a:lvl{i + 1}pPr marL="{457200 * i}" algn="l" defTabSz="914400" rtl="0" eaLnBrk="1" latinLnBrk="0" hangingPunct="1">{run(18, "tx1", "mn")}</a:lvl{i + 1}pPr>' for i in range(9))
        return f"<p:txStyles>{title}<p:bodyStyle>{levels}</p:bodyStyle><p:otherStyle>{other}</p:otherStyle></p:txStyles>", other

    def write(self, variant=0, template=True):
        """The bytes of the file, in one of the color sets."""
        def back(fill):
            return f"<p:bg><p:bgPr>{fill_xml(fill)}<a:effectLst/></p:bgPr></p:bg>" if fill else ""

        parts, over = {}, []
        kind = "template" if template else "presentation"

        def part(name, data, content, links=None):
            parts[name] = data
            over.append((name, content))
            if links:
                folder, leaf = name.rsplit("/", 1)
                parts[f"{folder}/_rels/{leaf}.rels"] = rels(links)

        styles, other = self.styles_xml()
        n = len(self.layouts)
        ids = "".join(f'<p:sldLayoutId id="{2147483649 + i}" r:id="rId{i + 1}"/>' for i in range(n))
        part("ppt/slideMasters/slideMaster1.xml",
             f'{DECL}<p:sldMaster {NS}><p:cSld>{back(self.background)}{self.master.tree()}</p:cSld><p:clrMap bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/>'
             f"<p:sldLayoutIdLst>{ids}</p:sldLayoutIdLst>{styles}</p:sldMaster>", f"{CT}presentationml.slideMaster+xml",
             [(f"rId{i + 1}", "slideLayout", f"../slideLayouts/slideLayout{i + 1}.xml") for i in range(n)] + [(f"rId{n + 1}", "theme", "../theme/theme1.xml")])
        for i, l in enumerate(self.layouts):
            a = f' type="{l.kind}"' if l.kind else ""
    
            part(f"ppt/slideLayouts/slideLayout{i + 1}.xml",
                 f'{DECL}<p:sldLayout {NS}{a} preserve="1"{"" if l.kind else chr(32) + "userDrawn=" + chr(34) + "1" + chr(34)}><p:cSld name={quoteattr(l.name)}>{back(l.background)}{l.tree()}</p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>',
                 f"{CT}presentationml.slideLayout+xml", [("rId1", "slideMaster", "../slideMasters/slideMaster1.xml")])
        for i, s in enumerate(self.slides):
            links = [("rId1", "slideLayout", f"../slideLayouts/slideLayout{s.layout + 1}.xml")]
            tree = s.tree()
            for k, number in enumerate(re.findall(r"@@(\d+)@@", tree)):
                links.append((f"rId{k + 2}", "chart", f"../charts/chart{number}.xml"))
                tree = tree.replace(f"@@{number}@@", f"rId{k + 2}")
            part(f"ppt/slides/slide{i + 1}.xml",
                 f"{DECL}<p:sld {NS}><p:cSld>{tree}</p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>", f"{CT}presentationml.slide+xml", links)
        for i, (xml, book) in enumerate(self.charts):
            part(f"ppt/charts/chart{i + 1}.xml", xml, f"{CT}drawingml.chart+xml", [("rId1", "package", f"../embeddings/Microsoft_Excel_Sheet{i + 1}.xlsx")])
            parts[f"ppt/embeddings/Microsoft_Excel_Sheet{i + 1}.xlsx"] = book
        part("ppt/theme/theme1.xml", self.theme_xml(self.sets[variant][1]), f"{CT}theme+xml")
        count = len(self.slides)
        links = [("rId1", "slideMaster", "slideMasters/slideMaster1.xml")]
        links += [(f"rId{i + 2}", "slide", f"slides/slide{i + 1}.xml") for i in range(count)]
        links += [(f"rId{count + 2}", "presProps", "presProps.xml"), (f"rId{count + 3}", "viewProps", "viewProps.xml"), (f"rId{count + 4}", "theme", "theme/theme1.xml"), (f"rId{count + 5}", "tableStyles", "tableStyles.xml")]
        slides = "".join(f'<p:sldId id="{256 + i}" r:id="rId{i + 2}"/>' for i in range(count))
        w, h = self.size
        part("ppt/presentation.xml",
             f'{DECL}<p:presentation {NS} saveSubsetFonts="1"><p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rId1"/></p:sldMasterIdLst><p:sldIdLst>{slides}</p:sldIdLst><p:sldSz cx="{emu(w)}" cy="{emu(h)}"/><p:notesSz cx="6858000" cy="9144000"/>'
             f'<p:defaultTextStyle><a:defPPr><a:defRPr lang="{self.lang}"/></a:defPPr>{other}</p:defaultTextStyle></p:presentation>', f"{CT}presentationml.{kind}.main+xml", links)
        part("ppt/presProps.xml", f"{DECL}<p:presentationPr {NS}/>", f"{CT}presentationml.presProps+xml")
        part("ppt/viewProps.xml", f'{DECL}<p:viewPr {NS}/>', f"{CT}presentationml.viewProps+xml")
        part("ppt/tableStyles.xml", f'{DECL}<a:tblStyleLst xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" def="{{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}}"/>', f"{CT}presentationml.tableStyles+xml")
        part("docProps/app.xml", f'{DECL}<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties"><Application>Nexis</Application><Slides>{count}</Slides></Properties>', f"{CT}extended-properties+xml")
        part("docProps/core.xml", f'{DECL}<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:dcterms="http://purl.org/dc/terms/" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"><dc:title>{escape(self.name)}</dc:title>'
             '<dcterms:created xsi:type="dcterms:W3CDTF">2026-01-01T00:00:00Z</dcterms:created></cp:coreProperties>', "application/vnd.openxmlformats-package.core-properties+xml")
        types = "".join(f'<Override PartName="/{n}" ContentType="{c}"/>' for n, c in over)
        first = {
            "[Content_Types].xml": f'{DECL}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="xlsx" ContentType="{CT}spreadsheetml.sheet"/>{types}</Types>',
            "_rels/.rels": rels([("rId1", "officeDocument", "ppt/presentation.xml"), ("rId2", "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties", "docProps/core.xml"), ("rId3", "extended-properties", "docProps/app.xml")]),
        }
        return packed(first | parts)




def load(path):
    short = dict(left="l", center="ctr", middle="ctr", right="r", top="t", bottom="b")

    def walk(o):
        if isinstance(o, dict):
            return {k: short.get(v, v) if k in ("align", "anchor") else walk(v) for k, v in o.items()}
        return [walk(v) for v in o] if isinstance(o, list) else o
    return Deck(walk(json.loads(open(path, encoding="utf-8").read())))
